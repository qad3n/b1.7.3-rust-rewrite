use super::{USAGE, namedPlayer, number};
use crate::host::context;
use game::block::Block;
use game::damage::{DamageKind, DamageSource};
use game::entity::Entity;
use game::inventory::{IInventory, InventoryPlayer};
use game::item::ItemStack;
use game::world::World;
use mod_protocol::Identifier;
use mod_protocol::abi::RegistryKind;
use mod_protocol::spec::{IngredientSpec, RecipeSpec, StackSpec, ToolClass};
use std::collections::BTreeSet;
use std::rc::Rc;

// console probes for row by row checks of mod content, each answers one line
const SCREENS: &str = "screens";
const COMMANDS: &str = "commands";
const NONE: &str = "none";
const EVERY: &str = "all";
const AIR: [&str; 2] = ["air", "minecraft:air"];
// the vanilla item that stands for each tool class
const TOOLS: [(ToolClass, &str); 6] = [
    (ToolClass::Pickaxe, "minecraft:diamond_pickaxe"),
    (ToolClass::Axe, "minecraft:diamond_axe"),
    (ToolClass::Shovel, "minecraft:diamond_shovel"),
    (ToolClass::Sword, "minecraft:diamond_sword"),
    (ToolClass::Hoe, "minecraft:diamond_hoe"),
    (ToolClass::Shears, "minecraft:shears"),
];

// every row of one kind a mod owns, or every mod row when no mod is named
pub fn rows(args: &[String]) -> Result<String, String>
{
    let kind: &String = args.get(1).ok_or(USAGE)?;
    let owner: Option<&String> = args.get(2);
    let ids: Vec<String> = match kind.as_str()
    {
        SCREENS => crate::screens::ids().iter().map(ToString::to_string).collect(),
        COMMANDS => crate::commands::owned().into_iter().map(|(name, owner)| format!("{owner}:{name}")).collect(),
        _ =>
        {
            let registry: RegistryKind = RegistryKind::byFolder(kind).ok_or_else(|| format!("no registry {kind}"))?;
            listed(registry)
        }
    };

    let owned: Vec<String> = ids
        .into_iter()
        .filter(|id| owner.map_or(!id.starts_with("minecraft:"), |owner| id.starts_with(&format!("{owner}:"))))
        .collect();

    let shown: String = if owned.is_empty()
    {
        NONE.to_owned()
    }
    else
    {
        owned.join(" ")
    };
    Ok(format!("rows {kind}: {shown}"))
}

// block rows leave out the hidden extra ids of blocks with many states, a dimension carries its number
fn listed(kind: RegistryKind) -> Vec<String>
{
    crate::registry::with(|registries| {
        registries
            .list(kind)
            .into_iter()
            .filter(|id| {
                kind != RegistryKind::Block
                    || registries.m_blocks.get(id).is_none_or(|row| row.m_value.m_page.is_none())
            })
            .map(|id| match kind
            {
                RegistryKind::Dimension => format!("{id}={}", registries.m_dimensions.numeric(&id).unwrap_or_default()),
                _ => id.to_string(),
            })
            .collect()
    })
}

// each state of a block in the syntax fill takes
pub fn states(args: &[String]) -> Result<String, String>
{
    let name: &String = args.get(1).ok_or(USAGE)?;
    let block: Identifier = Identifier::parse(name).map_err(|error| error.to_string())?;
    let Some(table) = crate::states::table(&block)
    else
    {
        return Ok(format!("states {block}: {block}"));
    };

    let listed: Vec<String> = (0..table.count())
        .map(|index| {
            let values: Vec<String> =
                table.properties(index).iter().map(|(key, value)| format!("{key}={value}")).collect();
            format!("{block}[{}]", values.join(","))
        })
        .collect();
    Ok(format!("states {block}: {}", listed.join(" ")))
}

// which mods still take calls on this side, a trapped one carries its reason
pub fn mods() -> String
{
    let listed: Vec<String> = crate::state::mods()
        .iter()
        .map(|runtime| match runtime.failure()
        {
            // only the first line so the answer stays one line on both consoles
            Some(reason) => format!("{} failed: {}", runtime.id(), reason.lines().next().unwrap_or_default()),
            None => format!("{} active", runtime.id()),
        })
        .collect();
    format!("mods: {}", listed.join(" | "))
}

// puts a stack in one slot of a player's inventory, which the container sync sends to the player's client
pub fn give(args: &[String]) -> Result<String, String>
{
    let name: &String = args.get(1).ok_or(USAGE)?;
    let player: Rc<Entity> = namedPlayer(name)?;
    let item: &String = args.get(2).ok_or(USAGE)?;
    let slot: i32 = number(args, 3)?;
    let count: i32 = number(args, 4).unwrap_or(1);
    let damage: i32 = number(args, 5).unwrap_or(0);

    let inventory: Rc<InventoryPlayer> = game::entity::entity_player::inventory(&player);
    let stack: Option<Rc<ItemStack>> = if AIR.contains(&item.as_str())
    {
        None
    }
    else
    {
        Some(ItemStack::withDamage(super::itemId(item)?, count, damage))
    };
    inventory.setInventorySlotContents(slot, stack);
    Ok(format!("gave {name} {count} {item} in slot {slot}"))
}

// the block's own tick or its neighbour callback, as the world's tick list and a changed neighbour call them
pub fn tick(world: &Rc<World>, args: &[String]) -> Result<String, String>
{
    let [x, y, z]: [i32; 3] = [number(args, 2)?, number(args, 3)?, number(args, 4)?];
    let id: i32 = world.getBlockId(x, y, z);
    let block: Rc<Block> = Block::byId(id).ok_or_else(|| format!("no block at {x} {y} {z}"))?;

    match args.get(5).map(String::as_str)
    {
        Some("update") => block.updateTick(world, x, y, z, &world.m_rand),
        Some("neighbour") => block.onNeighborBlockChange(world, x, y, z, 0),
        Some("display") => block.randomDisplayTick(world, x, y, z, &world.m_rand),
        _ => return Err(USAGE.to_owned()),
    }

    Ok(format!("ticked {x} {y} {z}: {}", super::stateName(world.getBlockId(x, y, z), world.getBlockMetadata(x, y, z))))
}

// lists the item entities near a point and removes them with every other non player entity when asked
pub fn drops(world: &Rc<World>, args: &[String]) -> Result<String, String>
{
    let [x, y, z, radius]: [i32; 4] = [number(args, 2)?, number(args, 3)?, number(args, 4)?, number(args, 5)?];
    let center: [f64; 3] = [x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5];
    let reach: f64 = radius as f64;
    let every: bool = args.get(6).is_some_and(|word| word == EVERY);

    let mut found: Vec<String> = Vec::new();
    for entity in world.m_loadedEntityList.toVec()
    {
        let near: bool = (entity.m_posX.get() - center[0]).abs() <= reach
            && (entity.m_posY.get() - center[1]).abs() <= reach
            && (entity.m_posZ.get() - center[2]).abs() <= reach;
        if !near || entity.m_isDead.get() || entity.instanceOf("EntityPlayer")
        {
            continue;
        }

        if !entity.instanceOf("EntityItem")
        {
            if every
            {
                entity.setEntityDead();
            }

            continue;
        }

        if let Some(stack) = game::entity::entity_item::fields(&entity).m_item.get()
        {
            found.push(format!("{} {}", stack.m_stackSize.get(), super::itemName(stack.m_itemID.get())));
        }

        entity.setEntityDead();
    }

    let shown: String = if found.is_empty()
    {
        NONE.to_owned()
    }
    else
    {
        found.join(", ")
    };
    Ok(format!("drops: {shown}"))
}

// damage as a player's attack deals it, through the entity's own damage callback
pub fn hurt(world: &Rc<World>, args: &[String]) -> Result<String, String>
{
    let id: i32 = number(args, 2)?;
    let amount: i32 = number(args, 3)?;
    let entity: Rc<Entity> = context::entityById(world, id).ok_or_else(|| format!("no entity {id}"))?;
    let attacker: Option<Rc<Entity>> = args.get(4).map(|name| namedPlayer(name)).transpose()?;

    let source: DamageSource = DamageSource::withAttacker(DamageKind::Player, attacker.as_ref());
    let hit: bool = entity.attackEntityFrom(&source, amount);
    Ok(format!("hurt {id} by {amount}: {hit}, {}", describe(&entity)))
}

// one entity by id, alive or dead and where
pub fn entity(world: &Rc<World>, args: &[String]) -> Result<String, String>
{
    let id: i32 = number(args, 2)?;
    Ok(match context::entityById(world, id)
    {
        Some(entity) => format!("entity {id}: {}", describe(&entity)),
        None => format!("entity {id}: gone"),
    })
}

fn describe(entity: &Rc<Entity>) -> String
{
    let info: mod_protocol::abi::EntityInfo = context::entityInfo(entity);
    let state: &str = if info.alive { "alive" } else { "dead" };
    let health: String = info.health.map_or_else(String::new, |health| format!(" health {health}"));
    let rider: String =
        entity.m_riddenByEntity.get().map_or_else(String::new, |rider| format!(" rider {}", rider.m_entityId.get()));
    let riding: String =
        entity.m_ridingEntity.get().map_or_else(String::new, |mount| format!(" riding {}", mount.m_entityId.get()));
    format!(
        "{} {state}{health}{rider}{riding} at {:.1},{:.1},{:.1}",
        info.kind.map_or("?".to_owned(), |kind| kind.to_string()),
        info.pos[0],
        info.pos[1],
        info.pos[2]
    )
}

// the vanilla tool that mines a block best, none when no class does
pub fn tool(args: &[String]) -> Result<String, String>
{
    let name: Identifier = Identifier::parse(args.get(1).ok_or(USAGE)?).map_err(|error| error.to_string())?;
    let id: i32 =
        crate::registry::with(|registries| registries.blockId(&name)).ok_or_else(|| format!("no block {name}"))?;
    let block: Rc<Block> = Block::byId(id).ok_or_else(|| format!("no block {name}"))?;
    let class: Option<ToolClass> = crate::content::harvest::toolClass(&block);
    let item: &str = class.and_then(|class| TOOLS.iter().find(|(row, _)| *row == class)).map_or(NONE, |(_, item)| item);
    Ok(format!("tool {name}: {item}"))
}

// the filled slots of a player's inventory and the stack on its cursor, as this side holds them
pub fn inventory(args: &[String]) -> Result<String, String>
{
    let player: Rc<Entity> = namedPlayer(args.get(1).ok_or(USAGE)?)?;
    let inventory: Rc<InventoryPlayer> = game::entity::entity_player::inventory(&player);
    let filled: Vec<String> = (0..inventory.getSizeInventory())
        .filter_map(|slot| inventory.getStackInSlot(slot).map(|stack| (slot, stack)))
        .map(|(slot, stack)| format!("{slot} {} {}", stack.m_stackSize.get(), super::itemName(stack.m_itemID.get())))
        .collect();
    let cursor: String =
        inventory.getItemStack().map_or(NONE.to_owned(), |stack| super::itemName(stack.m_itemID.get()));

    Ok(format!("inventory [{}] cursor {cursor}", filled.join(", ")))
}

// health back to full through the living heal call, so one row's hits never carry into the next
pub fn heal(args: &[String]) -> Result<String, String>
{
    const FULL: i32 = 20;

    let name: &String = args.get(1).ok_or(USAGE)?;
    namedPlayer(name)?.heal(FULL);
    Ok(format!("healed {name}"))
}

// every member of a tag in one registry, nested tags resolved
pub fn tag(args: &[String]) -> Result<String, String>
{
    let kind: &String = args.get(1).ok_or(USAGE)?;
    let registry: RegistryKind = RegistryKind::byFolder(kind).ok_or_else(|| format!("no registry {kind}"))?;
    let tag: Identifier =
        Identifier::parse(args.get(2).ok_or(USAGE)?.trim_start_matches('#')).map_err(|error| error.to_string())?;
    let members: BTreeSet<String> =
        crate::content::tags::values(registry, &tag).iter().map(Identifier::to_string).collect();
    let listed: String = if members.is_empty()
    {
        NONE.to_owned()
    }
    else
    {
        members.into_iter().collect::<Vec<String>>().join(" ")
    };
    Ok(format!("tag {tag}: {listed}"))
}

// how long a player can hold use on an item, zero for items with no held use
pub fn item(args: &[String]) -> Result<String, String>
{
    let name: &String = args.get(1).ok_or(USAGE)?;
    let id: i32 = super::itemId(name)?;
    let stack: Rc<ItemStack> = ItemStack::withDamage(id, 1, 0);
    Ok(format!("item {name}: use {}", stack.getItem().getMaxItemUseDuration(&stack)))
}

// recipe rows whose inputs or outputs name no live item, or a tag that holds none
pub fn recipes() -> String
{
    let mut problems: Vec<String> = Vec::new();

    let specs: Vec<(Identifier, RecipeSpec)> = crate::registry::with(|registries| {
        [&registries.m_recipes, &registries.m_smelting]
            .iter()
            .flat_map(|registry| registry.modded())
            .filter_map(|row| row.m_value.m_spec.clone().map(|spec| (row.m_id.clone(), spec)))
            .collect()
    });
    for (id, spec) in specs
    {
        for name in names(&spec)
        {
            if let Some(problem) = dead(&name)
            {
                problems.push(format!("{id} {problem}"));
            }
        }
    }

    for (machine, _, recipes, _, fuels) in crate::content::machines::snapshot()
    {
        let named: Vec<String> = recipes
            .iter()
            .flat_map(|recipe| recipe.inputs.iter().chain(recipe.outputs.iter()))
            .map(|slot| reference(slot.item.as_ref(), slot.tag.as_ref()))
            .chain(fuels.iter().map(|fuel| reference(fuel.item.as_ref(), fuel.tag.as_ref())))
            .collect();
        for name in named
        {
            if let Some(problem) = dead(&name)
            {
                problems.push(format!("machine {machine} {problem}"));
            }
        }
    }

    let unique: BTreeSet<String> = problems.into_iter().collect();
    if unique.is_empty()
    {
        return "recipes: ok".to_owned();
    }

    format!("recipes: {}", unique.into_iter().collect::<Vec<String>>().join(" | "))
}

// item names as written, a tag as #name
fn names(spec: &RecipeSpec) -> Vec<String>
{
    let stack = |spec: &StackSpec| spec.item.to_string();
    let ingredient = |spec: &IngredientSpec| reference(spec.item.as_ref(), spec.tag.as_ref());

    match spec
    {
        RecipeSpec::Shaped(spec) => spec.key.values().map(stack).chain([stack(&spec.result)]).collect(),
        RecipeSpec::Shapeless(spec) => spec.ingredients.iter().map(stack).chain([stack(&spec.result)]).collect(),
        RecipeSpec::ShapedTagged(spec) => spec.key.values().map(ingredient).chain([stack(&spec.result)]).collect(),
        RecipeSpec::ShapelessTagged(spec) =>
        {
            spec.ingredients.iter().map(ingredient).chain([stack(&spec.result)]).collect()
        }
        RecipeSpec::Smelting(spec) => vec![spec.input.to_string(), stack(&spec.result)],
        RecipeSpec::Fuel(spec) => vec![spec.item.to_string()],
    }
}

fn reference(item: Option<&Identifier>, tag: Option<&Identifier>) -> String
{
    match (item, tag)
    {
        (_, Some(tag)) => format!("#{tag}"),
        (Some(item), None) => item.to_string(),
        (None, None) => String::new(),
    }
}

fn dead(name: &str) -> Option<String>
{
    if name.is_empty()
    {
        return Some("names neither an item nor a tag".to_owned());
    }

    if let Some(tag) = name.strip_prefix('#')
    {
        let tag: Identifier = Identifier::parse(tag).ok()?;
        let empty: bool = crate::content::tags::values(RegistryKind::Item, &tag).is_empty()
            && crate::content::tags::values(RegistryKind::Block, &tag).is_empty();
        return empty.then(|| format!("tag #{tag} holds no item"));
    }

    let id: Identifier = Identifier::parse(name).ok()?;
    let live: bool = crate::registry::with(|registries| registries.itemId(&id).is_some());
    (!live).then(|| format!("names {id}, which is not an item"))
}

// mod item rows whose stack has no translated name, which shows an empty tooltip in game
pub fn assets() -> String
{
    let items: Vec<(Identifier, i32)> = crate::registry::with(|registries| {
        registries.m_items.modded().map(|row| (row.m_id.clone(), row.m_numeric)).collect()
    });
    let table: Rc<game::locale::StringTranslate> = game::locale::StringTranslate::getInstance();

    let missing: Vec<String> = items
        .into_iter()
        .filter(|(_, numeric)| game::item::Item::byId(*numeric).is_some())
        .filter(|(_, numeric)| {
            let name: Option<String> = ItemStack::withDamage(*numeric, 1, 0).getItemName();
            table.translateNamedKey(name.as_deref().unwrap_or("null")).is_empty()
        })
        .map(|(id, _)| format!("{id} has no name"))
        .collect();

    if missing.is_empty()
    {
        return "assets: ok".to_owned();
    }

    format!("assets: {}", missing.join(" | "))
}
