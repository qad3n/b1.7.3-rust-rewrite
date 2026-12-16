// beta facts the viewer shows that live in game code rather than a table, each row names the code it mirrors so a
// game change has one place to update here
use super::ANY_DAMAGE;

// block items nobody holds: flowing liquids, fire, technical blocks and the blocks a separate item places
pub(crate) const HIDDEN: [&str; 22] = [
    "flowing_water",
    "flowing_lava",
    "bed_block",
    "piston_head",
    "piston_extension",
    "double_stone_slab",
    "fire",
    "redstone_wire",
    "wheat_block",
    "lit_furnace",
    "standing_sign",
    "wooden_door_block",
    "wall_sign",
    "iron_door_block",
    "lit_redstone_ore",
    "unlit_redstone_torch",
    "reeds_block",
    "portal",
    "cake_block",
    "unpowered_repeater",
    "powered_repeater",
    "locked_chest",
];

pub(crate) struct Variants
{
    pub(crate) m_name: &'static str,
    pub(crate) m_count: i32,
    // one name per damage where beta shares one name or has no lang line, empty where vanilla names each damage
    pub(crate) m_labels: &'static [&'static str],
}

// vanilla items whose damage values are distinct items or whose name beta never translated
pub(crate) const VARIANTS: [Variants; 9] = [
    Variants { m_name: "sapling", m_count: 3, m_labels: &["Oak Sapling", "Spruce Sapling", "Birch Sapling"] },
    Variants { m_name: "log", m_count: 3, m_labels: &["Oak Wood", "Spruce Wood", "Birch Wood"] },
    Variants { m_name: "leaves", m_count: 3, m_labels: &["Oak Leaves", "Spruce Leaves", "Birch Leaves"] },
    Variants { m_name: "tallgrass", m_count: 3, m_labels: &["Shrub", "Tall Grass", "Fern"] },
    Variants { m_name: "deadbush", m_count: 1, m_labels: &["Dead Bush"] },
    Variants { m_name: "wool", m_count: 16, m_labels: &[] },
    Variants { m_name: "stone_slab", m_count: 4, m_labels: &[] },
    Variants { m_name: "coal", m_count: 2, m_labels: &[] },
    Variants { m_name: "dye", m_count: 16, m_labels: &[] },
];

// the vanilla spawner keys of living entities, the rest of EntityList are projectiles, drops and vehicles
pub(crate) const VANILLA_MOBS: [&str; 15] = [
    "Monster",
    "Creeper",
    "Skeleton",
    "Spider",
    "Giant",
    "Zombie",
    "Slime",
    "Ghast",
    "PigZombie",
    "Pig",
    "Sheep",
    "Cow",
    "Chicken",
    "Squid",
    "Wolf",
];

// WorldGenDungeons.generate makes 8 picks for each chest
pub(crate) const DUNGEON_PICKS: i32 = 8;
// pickCheckLootItem rolls one of 11 outcomes per pick
const PICK: f32 = 1.0 / 11.0;

mod note
{
    pub const BURNING: &str = "When it dies burning";
    pub const SKELETON: &str = "When a skeleton's arrow kills it";
    pub const SMALLEST: &str = "Only the smallest size";
    pub const UNSHEARED: &str = "Only unsheared, in its color";
}

// a drop beta rolls in code, written out as the viewer shows it
pub(crate) struct Drop
{
    pub(crate) m_item: &'static str,
    pub(crate) m_damage: i32,
    pub(crate) m_min: i32,
    pub(crate) m_max: i32,
    pub(crate) m_chance: f32,
    pub(crate) m_note: Option<&'static str>,
}

impl Drop
{
    // EntityLiving.dropFewItems drops nextInt(3) of getDropItemId
    const fn few(item: &'static str) -> Self { Self::new(item, 0, 2, 1.0) }

    const fn new(item: &'static str, min: i32, max: i32, chance: f32) -> Self
    {
        Self { m_item: item, m_damage: 0, m_min: min, m_max: max, m_chance: chance, m_note: None }
    }

    const fn damage(self, damage: i32) -> Self { Self { m_damage: damage, ..self } }

    const fn note(self, note: &'static str) -> Self { Self { m_note: Some(note), ..self } }
}

pub(crate) struct Mob
{
    pub(crate) m_key: &'static str,
    pub(crate) m_drops: &'static [Drop],
}

// getDropItemId and the dropFewItems overrides of every vanilla mob that drops anything
pub(crate) const MOBS: [Mob; 12] = [
    Mob {
        m_key: "Creeper",
        m_drops: &[
            Drop::few("gunpowder"),
            Drop::new("record_13", 1, 1, 0.5).note(note::SKELETON),
            Drop::new("record_cat", 1, 1, 0.5).note(note::SKELETON),
        ],
    },
    Mob { m_key: "Skeleton", m_drops: &[Drop::few("arrow"), Drop::few("bone")] },
    Mob { m_key: "Spider", m_drops: &[Drop::few("string")] },
    Mob { m_key: "Zombie", m_drops: &[Drop::few("feather")] },
    Mob { m_key: "Slime", m_drops: &[Drop::few("slime_ball").note(note::SMALLEST)] },
    Mob { m_key: "Ghast", m_drops: &[Drop::few("gunpowder")] },
    Mob { m_key: "PigZombie", m_drops: &[Drop::few("cooked_porkchop")] },
    Mob { m_key: "Pig", m_drops: &[Drop::few("porkchop"), Drop::few("cooked_porkchop").note(note::BURNING)] },
    Mob { m_key: "Sheep", m_drops: &[Drop::new("wool", 1, 1, 1.0).damage(ANY_DAMAGE).note(note::UNSHEARED)] },
    Mob { m_key: "Cow", m_drops: &[Drop::few("leather")] },
    Mob { m_key: "Chicken", m_drops: &[Drop::few("feather")] },
    Mob { m_key: "Squid", m_drops: &[Drop::new("dye", 1, 3, 1.0)] },
];

// WorldGenDungeons.pickCheckLootItem, the chance of each outcome in one pick
pub(crate) const DUNGEON_LOOT: [Drop; 12] = [
    Drop::new("saddle", 1, 1, PICK),
    Drop::new("iron_ingot", 1, 4, PICK),
    Drop::new("bread", 1, 1, PICK),
    Drop::new("wheat", 1, 4, PICK),
    Drop::new("gunpowder", 1, 4, PICK),
    Drop::new("string", 1, 4, PICK),
    Drop::new("bucket", 1, 1, PICK),
    Drop::new("golden_apple", 1, 1, PICK / 100.0),
    Drop::new("redstone", 1, 4, PICK / 2.0),
    Drop::new("record_13", 1, 1, PICK / 20.0),
    Drop::new("record_cat", 1, 1, PICK / 20.0),
    Drop::new("dye", 1, 1, PICK).damage(3),
];
