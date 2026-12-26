use crate::dimensions::{self, ModDimension};
use game::world::{Chunk, World};
use game::worldgen::{BiomeGenBase, WORLD_CHUNK_MANAGER_HELL, WorldChunkManager, WorldChunkManagerClass};
use mod_protocol::Identifier;
use mod_protocol::abi::{ChunkInfo, GuestCall, GuestReply, Handle, SpawnEntry};
use std::cell::{RefCell, RefMut};
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};

const COLUMNS: usize = 256;
const CHUNK_SHIFT: i32 = 4;
const CHUNK_WIDTH: i32 = 16;
const CACHE_LIMIT: usize = 4096;

// x fastest
struct Columns
{
    m_biomes: Vec<u32>,
}

struct Source
{
    m_mod: usize,
    m_handler: Handle,
    m_dimension: i32,
    m_id: Identifier,
    m_world: Weak<World>,
    m_ids: Vec<Identifier>,
    m_biomes: Vec<Rc<BiomeGenBase>>,
    m_climates: Vec<(f64, f64)>,
    m_chunks: RefCell<HashMap<(i32, i32), Rc<Columns>>>,
}

type Column = (Identifier, i32, i32);

thread_local! {
    static SOURCES: RefCell<HashMap<usize, Rc<Source>>> = RefCell::new(HashMap::new());
    static OVERRIDES: RefCell<BTreeMap<Column, Identifier>> = const { RefCell::new(BTreeMap::new()) };
}

const OVERRIDES_FILE: &str = "biomes.dat";

fn key(manager: &WorldChunkManager) -> usize { std::ptr::from_ref(manager) as usize }

fn source(manager: &WorldChunkManager) -> Option<Rc<Source>>
{
    SOURCES.with(|sources| sources.borrow().get(&key(manager)).cloned())
}

fn fallback() -> Columns { Columns { m_biomes: vec![0; COLUMNS] } }

impl Source
{
    fn ask(&self, chunkX: i32, chunkZ: i32) -> Columns
    {
        let Some((world, runtime)) = self.m_world.upgrade().zip(crate::state::modAt(self.m_mod))
        else
        {
            return fallback();
        };

        let chunk: ChunkInfo = ChunkInfo { world: self.m_dimension, x: chunkX, z: chunkZ, seed: world.getRandomSeed() };

        let reply: Option<GuestReply> = crate::host::context::withWorld(&world, || {
            runtime.call(&GuestCall::BiomeSource { handler: self.m_handler, chunk })
        });
        match reply
        {
            Some(GuestReply::Biomes { biomes }) if biomes.len() == COLUMNS =>
            {
                Columns { m_biomes: biomes.into_iter().map(u32::from).collect() }
            }

            Some(GuestReply::BiomesWide { biomes }) if biomes.len() == COLUMNS => Columns { m_biomes: biomes },

            _ =>
            {
                crate::log::warn(runtime.id(), &format!("biome source gave no columns for chunk {chunkX} {chunkZ}"));
                fallback()
            }
        }
    }

    fn chunk(&self, chunkX: i32, chunkZ: i32) -> Rc<Columns>
    {
        if let Some(columns) = self.m_chunks.borrow().get(&(chunkX, chunkZ))
        {
            return Rc::clone(columns);
        }

        let mut asked: Columns = self.ask(chunkX, chunkZ);
        self.overlay(chunkX, chunkZ, &mut asked);

        let columns: Rc<Columns> = Rc::new(asked);
        let mut chunks: RefMut<HashMap<(i32, i32), Rc<Columns>>> = self.m_chunks.borrow_mut();
        if chunks.len() >= CACHE_LIMIT
        {
            chunks.clear();
        }

        chunks.insert((chunkX, chunkZ), Rc::clone(&columns));
        columns
    }

    fn overlay(&self, chunkX: i32, chunkZ: i32, columns: &mut Columns)
    {
        let (x0, z0): (i32, i32) = (chunkX * 16, chunkZ * 16);
        let from: Column = (self.m_id.clone(), x0, i32::MIN);
        let to: Column = (self.m_id.clone(), x0 + 15, i32::MAX);

        OVERRIDES.with(|overrides| {
            for ((_, x, z), biome) in overrides.borrow().range(from..=to)
            {
                let index: Option<usize> = self.m_ids.iter().position(|id| id == biome);
                let Some(index) =
                    index.and_then(|index| u32::try_from(index).ok()).filter(|_| (z0..z0 + 16).contains(z))
                else
                {
                    continue;
                };

                columns.m_biomes[((z - z0) * 16 + (x - x0)) as usize] = index;
            }
        });
    }

    fn index(&self, x: i32, z: i32) -> usize
    {
        let columns: Rc<Columns> = self.chunk(x >> 4, z >> 4);
        let biome: usize = columns.m_biomes[((z & 15) * 16 + (x & 15)) as usize] as usize;
        biome.min(self.m_biomes.len() - 1)
    }

    fn biome(&self, x: i32, z: i32) -> Rc<BiomeGenBase> { Rc::clone(&self.m_biomes[self.index(x, z)]) }

    fn climate(&self, x: i32, z: i32) -> (f64, f64) { self.m_climates[self.index(x, z)] }
}

fn with<T>(this: &Rc<WorldChunkManager>, run: impl FnOnce(&Source) -> T, otherwise: impl FnOnce() -> T) -> T
{
    match source(this)
    {
        Some(source) => run(&source),
        None => otherwise(),
    }
}

fn loadBlockGeneratorData(
    this: &Rc<WorldChunkManager>,
    biomes: Option<Vec<Option<Rc<BiomeGenBase>>>>,
    x: i32,
    z: i32,
    sizeX: i32,
    sizeZ: i32,
) -> Vec<Option<Rc<BiomeGenBase>>>
{
    let Some(source) = source(this)
    else
    {
        return (WORLD_CHUNK_MANAGER_HELL.loadBlockGeneratorData)(this, biomes, x, z, sizeX, sizeZ);
    };

    let n: usize = (sizeX * sizeZ) as usize;

    let mut biomes: Vec<Option<Rc<BiomeGenBase>>> = match biomes
    {
        Some(values) if values.len() >= n => values,
        _ => vec![None; n],
    };

    let mut temperature: Vec<f64> = vec![0.0; n];
    let mut humidity: Vec<f64> = vec![0.0; n];
    let mut index: usize = 0;

    for dx in 0..sizeX
    {
        for dz in 0..sizeZ
        {
            let (heat, rain): (f64, f64) = source.climate(x + dx, z + dz);

            biomes[index] = Some(source.biome(x + dx, z + dz));
            temperature[index] = heat;
            humidity[index] = rain;
            index += 1;
        }
    }

    this.m_temperature.set(Some(temperature));
    this.m_humidity.set(Some(humidity));
    biomes
}

pub const MOD_BIOME_SOURCE: WorldChunkManagerClass = WorldChunkManagerClass {
    m_name: "WorldChunkManagerMod",
    m_parent: Some(&WORLD_CHUNK_MANAGER_HELL),
    getBiomeGenAtChunkCoord: |this, pos| {
        with(
            this,
            |source| source.biome(pos.m_chunkXPos << 4, pos.m_chunkZPos << 4),
            || (WORLD_CHUNK_MANAGER_HELL.getBiomeGenAtChunkCoord)(this, pos),
        )
    },

    getBiomeGenAt: |this, x, z| {
        with(this, |source| source.biome(x, z), || (WORLD_CHUNK_MANAGER_HELL.getBiomeGenAt)(this, x, z))
    },

    getTemperature: |this, x, z| {
        with(this, |source| source.climate(x, z).0, || (WORLD_CHUNK_MANAGER_HELL.getTemperature)(this, x, z))
    },

    getTemperatures: |this, temperatures, x, z, sizeX, sizeZ| {
        with(
            this,
            |source| {
                let mut values: Vec<f64> = Vec::with_capacity((sizeX * sizeZ) as usize);

                for dx in 0..sizeX
                {
                    for dz in 0..sizeZ
                    {
                        values.push(source.climate(x + dx, z + dz).0);
                    }
                }

                values
            },
            || (WORLD_CHUNK_MANAGER_HELL.getTemperatures)(this, temperatures, x, z, sizeX, sizeZ),
        )
    },
    loadBlockGeneratorData,
    ..WORLD_CHUNK_MANAGER_HELL
};

pub fn manager(
    world: &Rc<World>,
    dimension: &ModDimension,
    makeBiome: impl Fn(&Identifier) -> Rc<BiomeGenBase>,
) -> Option<Rc<WorldChunkManager>>
{
    let (modIndex, handler, ids): (usize, Handle, Vec<Identifier>) = dimensions::biomeSource(&dimension.m_id)?;
    if ids.is_empty()
    {
        return None;
    }

    let specs: Vec<dimensions::ModBiome> = dimensions::biomes();
    let climates: Vec<(f64, f64)> = ids
        .iter()
        .map(|id| {
            specs
                .iter()
                .find(|biome| biome.m_id == *id)
                .map_or((0.5, 0.5), |biome| (f64::from(biome.m_spec.temperature), f64::from(biome.m_spec.rainfall)))
        })
        .collect();
    let biomes: Vec<Rc<BiomeGenBase>> = ids.iter().map(makeBiome).collect();
    let (temperature, rainfall): (f64, f64) = climates[0];
    // must be patched before anything shares it
    let mut manager: Rc<WorldChunkManager> = WorldChunkManager::newHell(Rc::clone(&biomes[0]), temperature, rainfall);
    Rc::get_mut(&mut manager).expect("a new chunk manager has one owner").m_class = &MOD_BIOME_SOURCE;

    let source: Source = Source {
        m_mod: modIndex,
        m_handler: handler,
        m_dimension: dimension.m_numeric,
        m_id: dimension.m_id.clone(),
        m_world: Rc::downgrade(world),
        m_ids: ids,
        m_biomes: biomes,
        m_climates: climates,
        m_chunks: RefCell::new(HashMap::new()),
    };
    SOURCES.with(|sources| sources.borrow_mut().insert(key(&manager), Rc::new(source)));
    Some(manager)
}

pub fn biomeAt(world: &World, x: i32, z: i32) -> Option<Identifier>
{
    let manager: Rc<WorldChunkManager> = world.getWorldChunkManager();
    let biome: Rc<BiomeGenBase> = manager.getBiomeGenAt(x, z);

    if let Some(source) = source(&manager)
    {
        let index: usize = source.m_biomes.iter().position(|known| Rc::ptr_eq(known, &biome))?;
        return source.m_ids.get(index).cloned();
    }

    BiomeGenBase::NAMED
        .iter()
        .find(|(_, vanilla)| Rc::ptr_eq(&vanilla(), &biome))
        .map(|(name, _)| Identifier::minecraft(name))
}

pub fn spawns(biome: &Identifier, kind: mod_protocol::spec::CreatureKind) -> Result<Vec<SpawnEntry>, String>
{
    let object: Rc<BiomeGenBase> = if biome.isVanilla()
    {
        BiomeGenBase::NAMED.iter().find(|(name, _)| *name == biome.path()).map(|(_, vanilla)| vanilla())
    }
    else
    {
        crate::worlds::modBiome(biome)
    }
    .ok_or_else(|| format!("{biome} is not a registered biome"))?;

    let entries: Vec<SpawnEntry> = crate::entities::spawnList(&object, kind)
        .toVec()
        .iter()
        .filter_map(|entry| {
            let entity: Identifier = crate::modify::spawnEntity(entry.m_entityClass)?;
            Some(SpawnEntry { entity, weight: entry.m_spawnRarityRate })
        })
        .collect();
    Ok(entries)
}

pub fn setBiome(world: &Rc<World>, x: i32, z: i32, biome: Identifier) -> Result<(), String>
{
    let numeric: i32 = crate::host::context::dimension(world);
    let dimension: ModDimension =
        dimensions::dimension(numeric).ok_or_else(|| format!("dimension {numeric} has no biome source"))?;
    let listed: bool = dimensions::biomeSource(&dimension.m_id).is_some_and(|(_, _, ids)| ids.contains(&biome));
    if !listed
    {
        return Err(format!("{biome} is not a biome of {}", dimension.m_id));
    }

    turn(dimension.m_id.clone(), x, z, biome.clone());

    let message =
        crate::network::loader::BiomeColumn { dimension: dimension.m_id.to_string(), x, z, biome: biome.to_string() };

    for player in world.m_playerEntities.toVec()
    {
        crate::network::loader::send(crate::network::loader::BIOME, &player, &message);
    }

    Ok(())
}

pub fn turn(dimension: Identifier, x: i32, z: i32, biome: Identifier)
{
    OVERRIDES.with(|overrides| overrides.borrow_mut().insert((dimension.clone(), x, z), biome));
    crate::persist::changed();

    let sources: Vec<Rc<Source>> =
        SOURCES.with(|sources| sources.borrow().values().filter(|source| source.m_id == dimension).cloned().collect());

    for source in sources
    {
        source.m_chunks.borrow_mut().remove(&(x >> 4, z >> 4));

        if let Some(world) = source.m_world.upgrade()
        {
            world.markBlocksDirty(x, 0, z, x, world.m_height.get() - 1, z);
        }
    }
}

pub fn columns() -> Vec<crate::network::loader::BiomeColumn>
{
    OVERRIDES.with(|overrides| {
        overrides
            .borrow()
            .iter()
            .map(|((dimension, x, z), biome)| crate::network::loader::BiomeColumn {
                dimension: dimension.to_string(),
                x: *x,
                z: *z,
                biome: biome.to_string(),
            })
            .collect()
    })
}

pub fn load(world: &World)
{
    let rows: Vec<(String, i32, i32, String)> = crate::persist::load(world, OVERRIDES_FILE).unwrap_or_default();
    let loaded: BTreeMap<Column, Identifier> = rows
        .into_iter()
        .filter_map(|(dimension, x, z, biome)| {
            Some(((Identifier::parse(&dimension).ok()?, x, z), Identifier::parse(&biome).ok()?))
        })
        .collect();
    OVERRIDES.with(|overrides| *overrides.borrow_mut() = loaded);
}

pub fn save(world: &World)
{
    let rows: Vec<(String, i32, i32, String)> = OVERRIDES.with(|overrides| {
        overrides
            .borrow()
            .iter()
            .map(|((dimension, x, z), biome)| (dimension.to_string(), *x, *z, biome.to_string()))
            .collect()
    });
    if let Err(error) = crate::persist::save(world, OVERRIDES_FILE, &rows)
    {
        crate::log::error(crate::log::LOADER, &format!("could not save turned biome columns: {error}"));
    }
}

pub fn reset() { OVERRIDES.with(|overrides| overrides.borrow_mut().clear()); }

// must run when its world goes away
pub fn forget(manager: &WorldChunkManager) { SOURCES.with(|sources| sources.borrow_mut().remove(&key(manager))); }

struct Placed
{
    m_climate: (f64, f64),
    m_reach: f64,
    m_biome: Rc<BiomeGenBase>,
    m_swaps: Vec<(i32, Identifier)>,
}

thread_local! {
    static OVERWORLD: RefCell<Option<Rc<Vec<Placed>>>> = const { RefCell::new(None) };
}

const OVERWORLD_TAG: &str = "is_overworld";
const CLIMATE_REACH: f64 = 0.1;
const BASE_WEIGHT: f64 = 10.0;

pub fn hasOverworld() -> bool { !placed().is_empty() }

pub fn invalidateOverworld() { OVERWORLD.with(|slot| slot.borrow_mut().take()); }

fn placed() -> Rc<Vec<Placed>>
{
    if let Some(list) = OVERWORLD.with(|slot| slot.borrow().clone())
    {
        return list;
    }

    let tagged: Vec<Identifier> =
        crate::content::tags::values(mod_protocol::abi::RegistryKind::Biome, &Identifier::minecraft(OVERWORLD_TAG));
    let list: Vec<Placed> = dimensions::biomes()
        .into_iter()
        .filter(|biome| !biome.m_id.isVanilla() && tagged.contains(&biome.m_id))
        .filter_map(|biome| {
            let reach: f64 = CLIMATE_REACH * (f64::from(biome.m_spec.weight.max(1)) / BASE_WEIGHT).sqrt();
            let climate: (f64, f64) = (f64::from(biome.m_spec.temperature), f64::from(biome.m_spec.rainfall));
            Some(Placed {
                m_climate: climate,
                m_reach: reach,
                m_biome: crate::worlds::modBiome(&biome.m_id)?,
                m_swaps: crate::worlds::surface(&biome.m_spec).m_swaps,
            })
        })
        .collect();
    let list: Rc<Vec<Placed>> = Rc::new(list);
    OVERWORLD.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&list)));
    list
}

// blocks are found by name here
pub(crate) fn surface(world: &Rc<World>, chunkX: i32, chunkZ: i32)
{
    let list: Rc<Vec<Placed>> = placed();
    if list.iter().all(|placed| placed.m_swaps.is_empty())
        || dimensions::isModded(crate::host::context::dimension(world))
    {
        return;
    }

    let columns: Vec<Option<Rc<BiomeGenBase>>> =
        world.getWorldChunkManager().getBiomes(chunkX << CHUNK_SHIFT, chunkZ << CHUNK_SHIFT, CHUNK_WIDTH, CHUNK_WIDTH);
    let chunk: Rc<Chunk> = world.getChunkFromChunkCoords(chunkX, chunkZ);
    let height: i32 = chunk.height();
    let mut swapped: bool = false;

    for (column, biome) in columns.iter().enumerate()
    {
        let Some(placed) =
            biome.as_ref().and_then(|biome| list.iter().find(|placed| Rc::ptr_eq(&placed.m_biome, biome)))
        else
        {
            continue;
        };

        for (shown, id) in &placed.m_swaps
        {
            let Some(block) = crate::registry::with(|registries| registries.blockId(id))
            else
            {
                continue;
            };

            let base: i32 = column as i32 * height;
            for index in base..base + height
            {
                if chunk.blockAt(index) != *shown
                {
                    continue;
                }

                chunk.m_blocks.update(|blocks| blocks[index as usize] = block as i8);
                chunk.setBlockHigh(index, block);
                swapped = true;
            }
        }
    }

    // the light map was already finished
    if swapped
    {
        chunk.populateHeightMap();
    }
}

pub fn overworld(temperature: f64, downfall: f64) -> Option<Rc<BiomeGenBase>>
{
    let list: Rc<Vec<Placed>> = placed();
    list.iter()
        .map(|placed| (placed.m_climate.0 - temperature).hypot(placed.m_climate.1 - downfall) / placed.m_reach)
        .zip(list.iter())
        .filter(|(distance, _)| *distance <= 1.0)
        .min_by(|left, right| left.0.total_cmp(&right.0))
        .map(|(_, placed)| Rc::clone(&placed.m_biome))
}
