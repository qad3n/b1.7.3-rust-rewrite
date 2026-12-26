use crate::config::ModConfig;
use crate::content::{self, data};
use crate::discovery::{self, Discovered};
use crate::manifest::{SideSpec, WASM_FILE};
use crate::paths::LoaderPaths;
use crate::registry::{self, BlockEntry, ItemEntry, RecipeEntry, Registries, Registry, Row};
use crate::resolver::{self, Candidate, Problem, Resolution};
use crate::state::{self, ModRuntime, Phase};
use crate::unify::{OreRow, Unified};
use crate::wasm::ModInstance;
use crate::{atlas, dimensions, events, log, rollback, services, side, tiles};
use game::resources::{Layout, Location, Pack, Source};
use jvm::logging::took;
use mod_protocol::Identifier;
use mod_protocol::abi::{EventData, EventKind, GuestCall, Handle, Lifecycle};
use mod_protocol::spec::{WorldgenKind, WorldgenSpec};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

pub mod ids
{
    // the first 256 ids fit vanilla chunk bytes, the rest keep their upper bits beside them up to 24 bits
    pub const BLOCK_FIRST_FREE: i32 = 97;
    pub const BLOCK_LIMIT: i32 = game::block::BLOCK_LIMIT;
    // blocks and items share one number space since a block's item form takes the block's id, items only start
    // here so small packs keep the ids older saves hold
    pub const ITEM_FIRST: i32 = 4096;
    pub const ENTITY_FIRST: i32 = 1000;
    pub const TILE_ENTITY_FIRST: i32 = 100;
    pub const RECIPE_FIRST: i32 = 10000;
    pub const DIMENSION_FIRST: i32 = 2;
    pub const BIOME_FIRST: i32 = 13;

    // where fresh ids of a numbered registry start and the first id past them, freeze and remap share it
    pub struct Range
    {
        pub m_registry: &'static str,
        pub m_first: i32,
        pub m_limit: i32,
    }

    pub const RANGES: [Range; 8] = [
        Range { m_registry: "block", m_first: BLOCK_FIRST_FREE, m_limit: BLOCK_LIMIT },
        Range { m_registry: "item", m_first: ITEM_FIRST, m_limit: i32::MAX },
        Range { m_registry: "entity", m_first: ENTITY_FIRST, m_limit: i32::MAX },
        Range { m_registry: "tile_entity", m_first: TILE_ENTITY_FIRST, m_limit: i32::MAX },
        Range { m_registry: "recipe", m_first: RECIPE_FIRST, m_limit: i32::MAX },
        Range { m_registry: "smelting", m_first: RECIPE_FIRST, m_limit: i32::MAX },
        Range { m_registry: "dimension", m_first: DIMENSION_FIRST, m_limit: i32::MAX },
        Range { m_registry: "biome", m_first: BIOME_FIRST, m_limit: i32::MAX },
    ];
}

thread_local! {
    static RECIPE_REMOVALS: RefCell<Vec<Identifier>> = const { RefCell::new(Vec::new()) };
    // mod recipes a data file removed, every rebuild leaves them out again
    static REMOVED_RECIPES: RefCell<BTreeSet<Identifier>> = const { RefCell::new(BTreeSet::new()) };
    // kept by name because a remap moves block ids, every rebuild binds them again
    static LOOKUPS: RefCell<Vec<(usize, Identifier, Identifier, Handle)>> = const { RefCell::new(Vec::new()) };
    static WORLDGEN: RefCell<Vec<(String, Identifier, mod_protocol::spec::WorldgenSpec)>> = const { RefCell::new(Vec::new()) };
}

pub fn queueRecipeRemoval(id: &Identifier) -> Result<(), String>
{
    RECIPE_REMOVALS.with(|list| list.borrow_mut().push(id.clone()));
    Ok(())
}

// one mod answers an api at a block, a second one is refused as a second provider of a service is
pub fn addLookup(modIndex: usize, api: Identifier, block: Identifier, handler: Handle) -> Result<(), String>
{
    let owner: Option<usize> = LOOKUPS.with(|list| {
        list.borrow().iter().find(|row| row.0 != modIndex && row.1 == api && row.2 == block).map(|row| row.0)
    });
    if let Some(owner) = owner
    {
        return Err(format!("lookup {api} at {block} is already answered by {}", state::modId(owner)));
    }

    LOOKUPS.with(|list| list.borrow_mut().push((modIndex, api, block, handler)));

    if state::phase() >= Phase::Frozen
    {
        bindLookups();
    }

    Ok(())
}

fn bindLookups()
{
    services::clearLookups();

    for (modIndex, api, block, handler) in LOOKUPS.with(|list| list.borrow().clone())
    {
        if !state::modAt(modIndex).is_some_and(|runtime| runtime.isActive())
        {
            continue;
        }

        let ids: Vec<i32> = registry::with(|registries| crate::states::blockIds(registries, &block));
        if ids.is_empty()
        {
            fail(&state::modId(modIndex), format!("lookup {api} names unknown block {block}"));
            continue;
        }

        for numeric in ids
        {
            services::registerLookup(modIndex, api.clone(), numeric, handler);
        }
    }
}

// the first fresh id and the first id past the end of a numbered registry, None for one without numbers
pub fn range(registry: &str) -> Option<(i32, i32)>
{
    let row: &ids::Range = ids::RANGES.iter().find(|row| row.m_registry == registry)?;
    Some((row.m_first, row.m_limit))
}

fn physicalSide() -> SideSpec
{
    if side::isClient()
    {
        SideSpec::Client
    }
    else
    {
        SideSpec::Server
    }
}

fn fileName(discovered: &Discovered) -> String
{
    discovered.m_source.path().file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn logReport(problems: &[Problem], skipped: &[(String, String)])
{
    for (id, reason) in skipped
    {
        log::info(log::LOADER, &format!("skipped {id}: {reason}"));
    }

    if problems.is_empty()
    {
        return;
    }

    let mut report: String = format!("{} mod loading problems:", problems.len());

    for problem in problems
    {
        report.push_str(&format!("\n  {} ({}): {}", problem.m_mod, problem.m_file, problem.m_reason));
    }

    log::error(log::LOADER, &report);
}

fn instantiate(runtime: &mut ModRuntime, paths: &LoaderPaths) -> Result<(), String>
{
    let Some(wasm) = runtime.m_source.borrow_mut().read(WASM_FILE)
    else
    {
        log::debug(runtime.id(), "data only mod, no mod.wasm");
        return Ok(());
    };

    let started: Instant = Instant::now();

    runtime.m_instance = Some(ModInstance::load(runtime.m_index, &wasm, &paths.m_cache)?);
    log::debug(runtime.id(), &format!("mod.wasm ({} KiB) instantiated in {}", wasm.len() / 1024, took(started)));
    Ok(())
}

// ids are only ever taken during a freeze, so the lowest free one never moves back and a big pack stays linear
fn allocate(
    first: i32,
    limit: i32,
    skip: impl Fn(i32) -> bool,
) -> impl FnMut(&Identifier, &dyn Fn(i32) -> bool) -> Option<i32>
{
    let mut next: i32 = first;

    move |_, taken| {
        while next < limit && (skip(next) || taken(next))
        {
            next += 1;
        }

        if next >= limit
        {
            return None;
        }

        next += 1;
        Some(next - 1)
    }
}

// a mod with rows that do not fit below a registry's limit is failed and rolled back, then freeze starts over
fn freezeRegistries() -> bool
{
    let mut failed: bool = false;

    loop
    {
        let unplaced: Vec<(&'static str, String)> = registry::with(freezeAll);
        if unplaced.is_empty()
        {
            return failed;
        }

        registry::with(Registries::thaw);
        failed = true;

        let mut owners: BTreeMap<String, &'static str> = BTreeMap::new();
        for (name, owner) in unplaced
        {
            owners.entry(owner).or_insert(name);
        }

        for (owner, name) in owners
        {
            fail(&owner, format!("ran out of {name} ids"));
            rollback::forget(&owner);
        }
    }
}

// one freeze of every registry, the registry and owner of each row left without an id
fn freezeAll(registries: &mut Registries) -> Vec<(&'static str, String)>
{
    let vanillaItems: std::collections::HashSet<i32> =
        registries.m_items.rows().filter(|row| row.m_id.isVanilla()).map(|row| row.m_numeric).collect();
    let mut unplaced: Vec<(&'static str, String)> = Vec::new();

    // block ids above 255 must not land on a vanilla item id, the item form shares the number
    let blocks: Vec<Identifier> = registries.m_blocks.freeze(fresh("block", |id| vanillaItems.contains(&id)));
    unplaced.extend(owners(&registries.m_blocks, blocks));

    let numbered: BTreeMap<Identifier, i32> = registries.m_blocks.snapshot();
    // an item that is no block takes no number a block holds, whose item form may only get its number later
    let held: std::collections::HashSet<i32> = numbered.values().copied().collect();
    let mut items = fresh("item", move |id| held.contains(&id));
    let rows: Vec<Identifier> =
        registries.m_items.freeze(|id, taken| numbered.get(id).copied().or_else(|| items(id, taken)));
    unplaced.extend(owners(&registries.m_items, rows));

    let rows: Vec<Identifier> = registries.m_entities.freeze(fresh("entity", |_| false));
    unplaced.extend(owners(&registries.m_entities, rows));
    let rows: Vec<Identifier> = registries.m_tileEntities.freeze(fresh("tile_entity", |_| false));
    unplaced.extend(owners(&registries.m_tileEntities, rows));
    let rows: Vec<Identifier> = registries.m_recipes.freeze(fresh("recipe", |_| false));
    unplaced.extend(owners(&registries.m_recipes, rows));
    let rows: Vec<Identifier> = registries.m_smelting.freeze(fresh("smelting", |_| false));
    unplaced.extend(owners(&registries.m_smelting, rows));
    let rows: Vec<Identifier> = registries.m_dimensions.freeze(fresh("dimension", |_| false));
    unplaced.extend(owners(&registries.m_dimensions, rows));
    let rows: Vec<Identifier> = registries.m_biomes.freeze(fresh("biome", |_| false));
    unplaced.extend(owners(&registries.m_biomes, rows));
    registries.freezeNamed();
    unplaced
}

fn fresh(registry: &str, skip: impl Fn(i32) -> bool) -> impl FnMut(&Identifier, &dyn Fn(i32) -> bool) -> Option<i32>
{
    let (first, limit): (i32, i32) = range(registry).expect("every numbered registry has a row in ids::RANGES");
    allocate(first, limit, skip)
}

fn owners<T>(registry: &Registry<T>, ids: Vec<Identifier>) -> Vec<(&'static str, String)>
{
    ids.iter().filter_map(|id| registry.get(id)).map(|row| (registry.name(), row.m_owner.clone())).collect()
}

fn ownerIndex(owner: &str) -> usize { state::byId(owner).map_or(usize::MAX, |runtime| runtime.m_index) }

fn fail(owner: &str, reason: String)
{
    match state::byId(owner)
    {
        Some(runtime) => runtime.fail(reason),
        None => state::problem(owner, "", &reason),
    }
}

fn rebuildBlock(id: &Identifier, owner: &str)
{
    let row: Row<BlockEntry> =
        registry::with(|registries| clone(registries.m_blocks.get(id).expect("the id was just listed")));
    let tile: Option<Identifier> = row.m_value.m_spec.as_ref().and_then(|spec| spec.tile_entity.clone());
    let bound: Result<(), String> = match &tile
    {
        Some(tile) => tiles::bindBlock(row.m_numeric, tile),
        None => Ok(()),
    };

    if row.m_id.isVanilla()
    {
        game::block::Block::unregister(row.m_numeric);
        game::item::Item::unregister(row.m_numeric);
    }

    if let Err(reason) = bound.and_then(|()| content::blocks::build(&row, ownerIndex(owner)))
    {
        fail(owner, format!("block {id}: {reason}"));
    }
}

// modded rows and vanilla rows a mod replaced are built from their specs, in registry order
pub fn buildContent()
{
    buildRegistered();
    crate::modify::apply();
    crate::unify::infer();
    content::tags::push();
    content::tags::report();
    crate::unify::build();
    content::loot::push(true);
    content::fluids::push();
    content::progress::push();
}

fn buildRegistered()
{
    let blocks: Vec<(Identifier, String)> = registry::with(|registries| {
        registries
            .m_blocks
            .rows()
            .filter(|row| !row.m_id.isVanilla() || row.m_replacedBy.is_some())
            .filter(|row| row.m_numeric != registry::UNASSIGNED)
            .map(|row| (row.m_id.clone(), row.m_replacedBy.clone().unwrap_or_else(|| row.m_owner.clone())))
            .collect()
    });
    for (id, owner) in blocks
    {
        rebuildBlock(&id, &owner);
    }

    let itemIds: Vec<(Identifier, String)> = registry::with(|registries| {
        registries
            .m_items
            .modded()
            .filter(|row| row.m_numeric != registry::UNASSIGNED)
            .map(|row| (row.m_id.clone(), row.m_owner.clone()))
            .collect()
    });
    let items: Vec<(Row<ItemEntry>, String)> = registry::with(|registries| {
        itemIds
            .into_iter()
            .map(|(id, owner)| (cloneItem(registries.m_items.get(&id).expect("listed")), owner))
            .collect()
    });
    for (row, owner) in &items
    {
        if let Err(reason) = content::items::build(row, ownerIndex(owner))
        {
            fail(owner, format!("item {}: {reason}", row.m_id));
        }
    }

    // an item may leave a container that registers after it, so containers link once every item exists
    for (row, owner) in &items
    {
        if let Err(reason) = content::items::link(row)
        {
            fail(owner, format!("item {}: {reason}", row.m_id));
        }
    }
}

fn clone(row: &registry::Row<registry::BlockEntry>) -> registry::Row<registry::BlockEntry>
{
    registry::Row {
        m_id: row.m_id.clone(),
        m_numeric: row.m_numeric,
        m_owner: row.m_owner.clone(),
        m_replacedBy: row.m_replacedBy.clone(),
        m_value: registry::BlockEntry { m_spec: row.m_value.m_spec.clone(), m_page: row.m_value.m_page.clone() },
    }
}

fn cloneItem(row: &registry::Row<registry::ItemEntry>) -> registry::Row<registry::ItemEntry>
{
    registry::Row {
        m_id: row.m_id.clone(),
        m_numeric: row.m_numeric,
        m_owner: row.m_owner.clone(),
        m_replacedBy: row.m_replacedBy.clone(),
        m_value: registry::ItemEntry { m_spec: row.m_value.m_spec.clone(), m_block: row.m_value.m_block.clone() },
    }
}

// abi 2 named vanilla recipes by list index, crafting/<index> still resolves
fn legacyRecipe(id: &Identifier) -> Option<i32>
{
    id.path().strip_prefix("crafting/")?.parse().ok().filter(|_| id.isVanilla())
}

fn removeRecipes()
{
    let queued: Vec<Identifier> = RECIPE_REMOVALS.with(|list| list.borrow_mut().drain(..).collect());
    let mut vanilla: Vec<i32> = Vec::new();

    for id in queued
    {
        let found: Option<(bool, i32)> = registry::with(|registries| {
            let crafting: Option<&Row<RecipeEntry>> = registries
                .m_recipes
                .get(&id)
                .or_else(|| legacyRecipe(&id).and_then(|n| registries.m_recipes.byNumeric(n)));
            crafting.map(|row| (row.m_id.isVanilla(), row.m_numeric)).or_else(|| {
                registries.m_smelting.get(&id).filter(|row| !row.m_id.isVanilla()).map(|row| (false, row.m_numeric))
            })
        });

        match found
        {
            Some((true, numeric)) => vanilla.push(numeric),
            Some((false, _)) =>
            {
                log::debug(log::LOADER, &format!("recipe {id} removed by a data file"));
                REMOVED_RECIPES.with(|removed| removed.borrow_mut().insert(id));
            }

            None => log::warn(log::LOADER, &format!("recipe removal names no recipe {id}")),
        }
    }

    content::recipes::removeVanilla(&mut vanilla);
}

// owner, name and unified spec of every mod recipe in play, the ones a data file removed left out
pub(crate) fn recipes() -> Vec<(String, Identifier, mod_protocol::spec::RecipeSpec)>
{
    let rows: Vec<(String, Identifier, mod_protocol::spec::RecipeSpec)> = registry::with(|registries| {
        registries
            .m_recipes
            .modded()
            .chain(registries.m_smelting.modded())
            .filter_map(|row| row.m_value.m_spec.clone().map(|spec| (row.m_owner.clone(), row.m_id.clone(), spec)))
            .collect()
    });
    let removed: BTreeSet<Identifier> = REMOVED_RECIPES.with(|removed| removed.borrow().clone());
    rows.into_iter()
        .filter(|(_, id, _)| !removed.contains(id))
        .map(|(owner, id, spec)| (owner, id, crate::unify::recipe(spec)))
        .collect()
}

fn applyRecipes()
{
    for (owner, id, spec) in recipes()
    {
        if let Err(reason) = content::recipes::apply(&id, &spec)
        {
            fail(&owner, format!("recipe {id}: {reason}"));
        }
    }

    content::recipes::finish();
    content::custom::applyBuiltins();
}

fn applyWorldgen()
{
    let list: Vec<(String, Identifier, WorldgenSpec)> = WORLDGEN.with(|list| list.borrow().clone());
    let mut rows: Vec<OreRow> = list
        .iter()
        .map(|(owner, id, spec)| OreRow {
            m_owner: owner.clone(),
            m_id: id.clone(),
            m_block: spec.block.clone(),
            m_dimension: spec.dimension.clone(),
            m_ore: spec.kind == WorldgenKind::Ore,
        })
        .collect();
    rows.extend(content::features::oreRows());
    let decisions: BTreeMap<Identifier, Unified> = crate::unify::worldgen(&rows);

    for (owner, id, mut spec) in list
    {
        match decisions.get(&id)
        {
            Some(Unified::Skip) => continue,
            Some(Unified::Place(target)) => spec.block = target.clone(),
            None => (),
        }

        if let Err(reason) = content::worldgen::add(&id, &spec)
        {
            fail(&owner, format!("worldgen for {}: {reason}", spec.block));
        }
    }

    for (owner, reason) in content::features::resolve(&decisions)
    {
        fail(&owner, reason);
    }
}

fn applyLate()
{
    WORLDGEN.with(|list| *list.borrow_mut() = data::takeWorldgen());
    applyWorldgen();

    bindLookups();
    dimensions::finish();
    crate::entities::registerSpawns();
    crate::modify::applySpawns();
}

fn sprite(id: &Identifier) -> Location { Location::new(id.namespace(), &format!("textures/{}.png", id.path())) }

// each mod is a texture pack layer above the jar so the player's packs can retexture it
// art converted from the player's download sits just below the mod's own files
fn installPacks()
{
    let mut packs: Vec<Rc<Pack>> = Vec::new();

    // a mod that failed while loading shows none of its textures or sounds
    for runtime in state::mods().iter().filter(|runtime| runtime.isActive())
    {
        if let Some(cache) = crate::supplied::pack(runtime.id())
        {
            packs.push(Rc::new(Pack::new(runtime.id(), &[], Layout::Modern, Source::Folder(cache))));
        }

        let path: PathBuf = runtime.m_source.borrow().path().to_path_buf();
        match Source::open(&path)
        {
            Ok(source) => packs.push(Rc::new(Pack::new(runtime.id(), &[], Layout::Modern, source))),
            Err(reason) => log::warn(runtime.id(), &format!("assets could not be opened: {reason}")),
        }
    }

    game::resources::setMods(packs);
}

pub(crate) fn loadSprites()
{
    if !side::isClient()
    {
        return;
    }

    let problems: Vec<String> =
        atlas::loadSprites(&|id: &Identifier| game::resources::read(&sprite(id)), &|id: &Identifier| {
            // a .mcmeta only counts from the pack serving the png or one above it
            let meta: Location = Location::new(id.namespace(), &format!("textures/{}.png.mcmeta", id.path()));
            let current: bool = game::resources::owner(&meta) >= game::resources::owner(&sprite(id));
            game::resources::read(&meta).filter(|_| current).and_then(|bytes| String::from_utf8(bytes).ok())
        });

    for problem in problems
    {
        log::warn(log::LOADER, &problem);
    }
}

fn callAll(call: GuestCall)
{
    for runtime in state::mods()
    {
        runtime.call(&call);
    }
}

// mods drop their cached ids and tag members when the id map or the tags change
pub fn notifyRemapped() { callAll(GuestCall::Lifecycle(Lifecycle::Remapped)); }

pub fn post(kind: EventKind) { events::post(kind, EventData::Empty); }

// discovery to load_complete, the steps of design section 3.4
pub fn load(paths: &LoaderPaths)
{
    if !discovery::hasMods(&paths.m_mods)
    {
        log::info(log::LOADER, &format!("no mods in {}, playing vanilla", paths.m_mods.display()));
        return;
    }

    start(paths);
}

fn registryCounts() -> String
{
    registry::with(|registries| {
        format!(
            "{} blocks, {} items, {} entities, {} tile entities, {} recipes, {} dimensions, {} biomes",
            registries.m_blocks.modded().count(),
            registries.m_items.modded().count(),
            registries.m_entities.modded().count(),
            registries.m_tileEntities.modded().count(),
            registries.m_recipes.modded().count() + registries.m_smelting.modded().count(),
            registries.m_dimensions.modded().count(),
            registries.m_biomes.modded().count()
        )
    })
}

// a world saved with mods opens in a game without any, the loader starts with no mods so placeholders keep that
// world's mod blocks, items, tile entities and entities instead of the vanilla code dropping them
pub fn keep()
{
    let Some(paths) = crate::paths()
    else
    {
        return;
    };

    log::warn(log::LOADER, "this world was saved with mods that are not installed, keeping their content");

    let started: bool = state::phase() != Phase::Bootstrap;

    state::setKeeper(true);

    if !started
    {
        start(&paths);
    }
}

fn start(paths: &LoaderPaths)
{
    let started: Instant = Instant::now();

    // a keeper start after a vanilla start finds the same files again
    state::clearProblems();

    log::info(log::LOADER, &format!("loading mods from {}", paths.m_mods.display()));

    let (found, errors) = discovery::discover(&paths.m_mods);
    for discovered in &found
    {
        log::debug(
            log::LOADER,
            &format!(
                "found {} {} in {}",
                discovered.m_manifest.id,
                discovered.m_manifest.version,
                fileName(discovered)
            ),
        );
    }

    for error in errors
    {
        state::problem(state::UNKNOWN_MOD, &error.m_path.display().to_string(), &error.m_reason);
    }

    let candidates: Vec<Candidate> = found
        .iter()
        .map(|discovered| Candidate { m_manifest: discovered.m_manifest.clone(), m_file: fileName(discovered) })
        .collect();
    let resolution: Resolution = resolver::resolve(&candidates, physicalSide());
    let order: Vec<&str> = resolution.m_order.iter().map(|index| candidates[*index].m_manifest.id.as_str()).collect();
    log::debug(log::LOADER, &format!("load order: {}", order.join(", ")));

    state::addProblems(resolution.m_problems.clone());
    state::setSkipped(resolution.m_skipped.clone());
    state::setUnmatched(resolution.m_unmatched.clone());

    // a folder of mods that all failed to resolve plays vanilla, the mods screen still lists why
    if resolution.m_order.is_empty() && !state::isKeeper()
    {
        log::info(log::LOADER, &format!("no mod in {} could load, playing vanilla", paths.m_mods.display()));
        return;
    }

    crate::energy::declareStore();
    crate::tank::declareStore();

    let mut found: Vec<Option<Discovered>> = found.into_iter().map(Some).collect();
    let mut runtimes: Vec<ModRuntime> = Vec::new();

    for (index, candidateIndex) in resolution.m_order.iter().enumerate()
    {
        let discovered: Discovered = found[*candidateIndex].take().expect("each candidate is ordered once");
        let file: String = fileName(&discovered);
        let config: ModConfig = crate::config::ModConfig::new(&paths.m_config, &discovered.m_manifest.id);
        runtimes.push(ModRuntime::new(
            index,
            discovered.m_manifest,
            file,
            discovered.m_sha256,
            discovered.m_source,
            config,
        ));
    }

    crate::hooks::install();
    crate::network::loader::register();
    crate::network::blocks::register();
    game::block::Block::byId(1);
    game::item::Item::byId(256);
    registry::with(|_| ());
    state::setPhase(Phase::Register);

    let stage: Instant = Instant::now();

    content::tags::seed();

    for runtime in &mut runtimes
    {
        if side::isClient()
            && let Err(reason) = crate::supplied::prepare(paths, runtime.id(), &mut runtime.m_source.borrow_mut())
        {
            state::problem(runtime.id(), &runtime.m_file, &reason);
        }

        // a mod whose code cannot run is disabled before its data loads, so it leaves nothing behind
        if let Err(reason) = instantiate(runtime, paths)
        {
            runtime.fail(reason);
        }
    }

    state::setMods(runtimes.into_iter().map(Rc::new).collect());

    if side::isClient()
    {
        installPacks();
    }

    let mods: Vec<Rc<ModRuntime>> = state::mods();
    let mut failed: bool = false;
    for runtime in &mods
    {
        failed |= window(&mods, runtime);
    }

    if failed && side::isClient()
    {
        installPacks();
    }

    let overrides: Vec<(String, String)> = content::deferred::loadOverrides(&paths.m_config);
    let settled: Vec<(String, String)> = content::deferred::settle();

    for (owner, reason) in
        overrides.into_iter().chain(settled).chain(crate::states::registerPages()).chain(content::custom::settle())
    {
        state::problem(&owner, "", &reason);
    }

    if side::isClient()
    {
        content::particles::requestTextures();
    }

    atlas::assign();
    log::debug(log::LOADER, &format!("register phase took {}", took(stage)));

    if freezeRegistries() && side::isClient()
    {
        installPacks();
    }

    state::setPhase(Phase::Frozen);
    log::debug(log::LOADER, &format!("registries frozen with {}", registryCounts()));

    registry::with(|registries| {
        for runtime in state::mods()
        {
            registry::report(registries, runtime.id());
        }
    });

    let stage: Instant = Instant::now();

    crate::netsync::checkSides();
    buildContent();
    // lookups a mod made while registering ran before numeric ids were assigned
    notifyRemapped();
    removeRecipes();
    applyRecipes();
    applyLate();
    loadSprites();
    log::debug(log::LOADER, &format!("content, recipes and sprites built in {}", took(stage)));
    post(EventKind::Setup);
    post(
        if side::isClient()
        {
            EventKind::ClientSetup
        }
        else
        {
            EventKind::ServerSetup
        },
    );
    services::deliverInterMod();
    callAll(GuestCall::Lifecycle(Lifecycle::InterMod));
    post(EventKind::LoadComplete);
    state::setPhase(Phase::Running);
    crate::netsync::rememberLocalSnapshot();

    for runtime in state::mods().iter().filter(|runtime| runtime.isActive())
    {
        log::info(log::LOADER, &format!("loaded {} {} ({})", runtime.id(), runtime.m_manifest.version, runtime.m_file));
    }

    logReport(&state::problems(), &resolution.m_skipped);

    let active: usize = state::mods().iter().filter(|runtime| runtime.isActive()).count();
    log::info(log::LOADER, &format!("{active} of {} mods loaded in {}", found.len(), took(started)));
}

// one mod's data files and register step, a mod that fails here is rolled back before the next one loads
fn window(mods: &[Rc<ModRuntime>], runtime: &Rc<ModRuntime>) -> bool
{
    if !runtime.isActive()
    {
        return false;
    }

    if let Some(missing) = failedDependency(mods, runtime)
    {
        runtime.fail(format!("needs {missing}, which failed to load"));
        return true;
    }

    let checkpoint: rollback::Checkpoint = rollback::Checkpoint::new();

    let owner: data::Owner = data::Owner { m_id: runtime.id().to_owned(), m_index: Some(runtime.m_index) };
    for problem in data::load(&owner, &mut runtime.m_source.borrow_mut())
    {
        state::problem(runtime.id(), &runtime.m_file, &problem);
    }

    runtime.register();
    if runtime.isActive()
    {
        if let Err(reason) = runtime.m_config.borrow_mut().settle()
        {
            state::problem(runtime.id(), &runtime.m_file, &reason);
        }

        return false;
    }

    rollback::run(runtime, checkpoint);
    true
}

// a required dependency that loaded earlier and then failed, matched by id or by an id it provides
fn failedDependency(mods: &[Rc<ModRuntime>], runtime: &ModRuntime) -> Option<String>
{
    runtime.m_manifest.depends.keys().find_map(|dependency| {
        mods.iter()
            .find(|other| {
                !other.isActive() && (other.id() == dependency || other.m_manifest.provides.contains(dependency))
            })
            .map(|other| other.id().to_owned())
    })
}

// a new id map from a world or a server, every mod object is built again at its new id
pub fn rebuild()
{
    let started: Instant = Instant::now();

    tiles::clearBindings();
    buildContent();
    applyRecipes();
    applyWorldgen();
    bindLookups();
    dimensions::finish();
    notifyRemapped();
    log::info(log::LOADER, &format!("rebuilt mod content for the new id map in {}", took(started)));
}

pub fn shutdown()
{
    if state::hasMods()
    {
        log::debug(log::LOADER, "posting shutdown to mods");
        post(EventKind::Shutdown);
    }
}

// drops what a mod that failed while loading added here
pub(crate) fn forget(owner: &str, modIndex: usize)
{
    LOOKUPS.with(|lookups| lookups.borrow_mut().retain(|(index, ..)| *index != modIndex));
    WORLDGEN.with(|list| list.borrow_mut().retain(|(queued, ..)| queued != owner));
}

// puts the queued recipe removals back as they were, for a mod that fails while loading
pub(crate) fn checkpoint() -> impl FnOnce()
{
    let len: usize = RECIPE_REMOVALS.with(|removals| removals.borrow().len());
    move || RECIPE_REMOVALS.with(|removals| removals.borrow_mut().truncate(len))
}
