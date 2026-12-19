use crate::block::block_pressure_plate::EnumMobType;
use crate::block::{BLOCK, Block, Material, StepSound};
use crate::tileentity::TileEntityKind;
use std::cell::{Cell, RefCell, RefMut};
use std::rc::Rc;
use std::thread::LocalKey;

// block ids are 24 bit, a chunk keeps the low byte and the 16 bits above it apart
pub const BLOCK_LIMIT: i32 = 1 << BREAK_META_SHIFT;

pub const BREAK_EVENT: i32 = 2001;
// the break event packs metadata above the 24-bit block id where vanilla shifted by 8
const BREAK_META_SHIFT: i32 = 24;
const META_MASK: i32 = 0xF;

type Table<T> = LocalKey<RefCell<Vec<T>>>;

pub fn packBreak(id: i32, meta: i32) -> i32 { id | (meta & META_MASK) << BREAK_META_SHIFT }

pub fn unpackBreak(data: i32) -> (i32, i32) { (data & (BLOCK_LIMIT - 1), data >> BREAK_META_SHIFT & META_MASK) }

thread_local! {
    static INIT: Cell<u8> = const { Cell::new(0) };
    // bumped on every register and unregister so tables derived from the list know when to rebuild
    static GENERATION: Cell<u32> = const { Cell::new(0) };
    // every table grows to the highest id written, an id past its end reads as no block
    static BLOCKS_LIST: RefCell<Vec<Option<Rc<Block>>>> = const { RefCell::new(Vec::new()) };
    static TICK_ON_LOAD: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    static OPAQUE_CUBE_LOOKUP: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    static IS_BLOCK_CONTAINER: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    static LIGHT_OPACITY: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
    static CAN_BLOCK_GRASS: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    static LIGHT_VALUE: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
    static UPDATE_CLIENTS: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn ensureInit()
{
    if INIT.with(Cell::get) != 0
    {
        return;
    }

    INIT.with(|state| state.set(1));
    initBlocks();
    INIT.with(|state| state.set(2));
}

fn index(id: i32) -> usize
{
    if !(0..BLOCK_LIMIT).contains(&id)
    {
        jvm::throwable::throw(&jvm::throwable::ARRAY_INDEX, &id.to_string());
    }

    id as usize
}

fn read<T: Clone + Default>(table: &'static Table<T>, id: i32) -> T
{
    let slot: usize = index(id);
    table.with(|table| table.borrow().get(slot).cloned().unwrap_or_default())
}

fn write<T: Clone + Default>(table: &'static Table<T>, id: i32, value: T)
{
    let slot: usize = index(id);

    table.with(|table| {
        let mut table: RefMut<'_, Vec<T>> = table.borrow_mut();
        if table.len() <= slot
        {
            table.resize(slot + 1, T::default());
        }

        table[slot] = value;
    });
}

fn reset<T: Default>(table: &'static Table<T>, id: i32)
{
    let slot: usize = index(id);

    table.with(|table| {
        if let Some(slot) = table.borrow_mut().get_mut(slot)
        {
            *slot = T::default();
        }
    });
}

pub(crate) fn register(id: i32, block: &Rc<Block>)
{
    write(&BLOCKS_LIST, id, Some(Rc::clone(block)));
    GENERATION.with(|generation| generation.update(|value| value.wrapping_add(1)));
}

pub(crate) fn setOpaqueCubeLookup(id: i32, value: bool) { write(&OPAQUE_CUBE_LOOKUP, id, value); }

pub(crate) fn setLightOpacityValue(id: i32, value: i32) { write(&LIGHT_OPACITY, id, value); }

pub(crate) fn setCanBlockGrass(id: i32, value: bool) { write(&CAN_BLOCK_GRASS, id, value); }

pub(crate) fn setIsBlockContainer(id: i32, value: bool) { write(&IS_BLOCK_CONTAINER, id, value); }

pub(crate) fn setUpdateClients(id: i32, value: bool) { write(&UPDATE_CLIENTS, id, value); }

pub(crate) fn setLightValueEntry(id: i32, value: i32) { write(&LIGHT_VALUE, id, value); }

pub(crate) fn setTickOnLoadEntry(id: i32, value: bool) { write(&TICK_ON_LOAD, id, value); }

macro_rules! named_blocks
{
    ($($name:ident $constant:ident = $id:literal $key:literal,)*) =>
    {
        impl Block
        {
            $(pub const $constant: i32 = $id;)*

            // the registry name of every vanilla block beside its numeric id, in id order
            pub const NAMES: &'static [(i32, &'static str)] = &[$(($id, $key),)*];

            $(pub fn $name() -> Rc<Block> { Block::named($id) })*
        }
    };
}

named_blocks! {
    stone STONE = 1 "stone",
    grass GRASS = 2 "grass",
    dirt DIRT = 3 "dirt",
    cobblestone COBBLESTONE = 4 "cobblestone",
    planks PLANKS = 5 "planks",
    sapling SAPLING = 6 "sapling",
    bedrock BEDROCK = 7 "bedrock",
    waterMoving WATER_MOVING = 8 "flowing_water",
    waterStill WATER_STILL = 9 "water",
    lavaMoving LAVA_MOVING = 10 "flowing_lava",
    lavaStill LAVA_STILL = 11 "lava",
    sand SAND = 12 "sand",
    gravel GRAVEL = 13 "gravel",
    oreGold ORE_GOLD = 14 "gold_ore",
    oreIron ORE_IRON = 15 "iron_ore",
    oreCoal ORE_COAL = 16 "coal_ore",
    wood WOOD = 17 "log",
    leaves LEAVES = 18 "leaves",
    sponge SPONGE = 19 "sponge",
    glass GLASS = 20 "glass",
    oreLapis ORE_LAPIS = 21 "lapis_ore",
    blockLapis BLOCK_LAPIS = 22 "lapis_block",
    dispenser DISPENSER = 23 "dispenser",
    sandStone SAND_STONE = 24 "sandstone",
    musicBlock MUSIC_BLOCK = 25 "noteblock",
    blockBed BLOCK_BED = 26 "bed",
    railPowered RAIL_POWERED = 27 "golden_rail",
    railDetector RAIL_DETECTOR = 28 "detector_rail",
    pistonStickyBase PISTON_STICKY_BASE = 29 "sticky_piston",
    web WEB = 30 "web",
    tallGrass TALL_GRASS = 31 "tallgrass",
    deadBush DEAD_BUSH = 32 "deadbush",
    pistonBase PISTON_BASE = 33 "piston",
    pistonExtension PISTON_EXTENSION = 34 "piston_head",
    cloth CLOTH = 35 "wool",
    pistonMoving PISTON_MOVING = 36 "piston_extension",
    plantYellow PLANT_YELLOW = 37 "yellow_flower",
    plantRed PLANT_RED = 38 "red_flower",
    mushroomBrown MUSHROOM_BROWN = 39 "brown_mushroom",
    mushroomRed MUSHROOM_RED = 40 "red_mushroom",
    blockGold BLOCK_GOLD = 41 "gold_block",
    blockSteel BLOCK_STEEL = 42 "iron_block",
    stairDouble STAIR_DOUBLE = 43 "double_stone_slab",
    stairSingle STAIR_SINGLE = 44 "stone_slab",
    brick BRICK = 45 "brick_block",
    tnt TNT = 46 "tnt",
    bookShelf BOOK_SHELF = 47 "bookshelf",
    cobblestoneMossy COBBLESTONE_MOSSY = 48 "mossy_cobblestone",
    obsidian OBSIDIAN = 49 "obsidian",
    torchWood TORCH_WOOD = 50 "torch",
    fire FIRE = 51 "fire",
    mobSpawner MOB_SPAWNER = 52 "mob_spawner",
    stairCompactPlanks STAIR_COMPACT_PLANKS = 53 "oak_stairs",
    chest CHEST = 54 "chest",
    redstoneWire REDSTONE_WIRE = 55 "redstone_wire",
    oreDiamond ORE_DIAMOND = 56 "diamond_ore",
    blockDiamond BLOCK_DIAMOND = 57 "diamond_block",
    workbench WORKBENCH = 58 "crafting_table",
    crops CROPS = 59 "wheat",
    tilledField TILLED_FIELD = 60 "farmland",
    stoneOvenIdle STONE_OVEN_IDLE = 61 "furnace",
    stoneOvenActive STONE_OVEN_ACTIVE = 62 "lit_furnace",
    signPost SIGN_POST = 63 "standing_sign",
    doorWood DOOR_WOOD = 64 "wooden_door",
    ladder LADDER = 65 "ladder",
    rail RAIL = 66 "rail",
    stairCompactCobblestone STAIR_COMPACT_COBBLESTONE = 67 "stone_stairs",
    signWall SIGN_WALL = 68 "wall_sign",
    lever LEVER = 69 "lever",
    pressurePlateStone PRESSURE_PLATE_STONE = 70 "stone_pressure_plate",
    doorSteel DOOR_STEEL = 71 "iron_door",
    pressurePlatePlanks PRESSURE_PLATE_PLANKS = 72 "wooden_pressure_plate",
    oreRedstone ORE_REDSTONE = 73 "redstone_ore",
    oreRedstoneGlowing ORE_REDSTONE_GLOWING = 74 "lit_redstone_ore",
    torchRedstoneIdle TORCH_REDSTONE_IDLE = 75 "unlit_redstone_torch",
    torchRedstoneActive TORCH_REDSTONE_ACTIVE = 76 "redstone_torch",
    button BUTTON = 77 "stone_button",
    snow SNOW = 78 "snow_layer",
    ice ICE = 79 "ice",
    blockSnow BLOCK_SNOW = 80 "snow",
    cactus CACTUS = 81 "cactus",
    blockClay BLOCK_CLAY = 82 "clay",
    reed REED = 83 "reeds",
    jukebox JUKEBOX = 84 "jukebox",
    fence FENCE = 85 "fence",
    pumpkin PUMPKIN = 86 "pumpkin",
    netherrack NETHERRACK = 87 "netherrack",
    slowSand SLOW_SAND = 88 "soul_sand",
    glowStone GLOW_STONE = 89 "glowstone",
    portal PORTAL = 90 "portal",
    pumpkinLantern PUMPKIN_LANTERN = 91 "lit_pumpkin",
    cake CAKE = 92 "cake",
    redstoneRepeaterIdle REDSTONE_REPEATER_IDLE = 93 "unpowered_repeater",
    redstoneRepeaterActive REDSTONE_REPEATER_ACTIVE = 94 "powered_repeater",
    lockedChest LOCKED_CHEST = 95 "locked_chest",
    trapdoor TRAPDOOR = 96 "trapdoor",
}

impl Block
{
    pub fn basic(id: i32, sprite: i32, material: Rc<Material>) -> Rc<Self>
    {
        Self::constructWithSprite(&BLOCK, Box::new(()), id, sprite, material)
    }

    pub fn byId(id: i32) -> Option<Rc<Self>>
    {
        ensureInit();
        read(&BLOCKS_LIST, id)
    }

    fn named(id: i32) -> Rc<Self>
    {
        match Self::byId(id)
        {
            Some(block) => block,
            None => jvm::throwable::npe(),
        }
    }

    // an item id that names a block, vanilla ones are below 256 and mod blocks take any id below the limit
    pub fn isBlockItem(id: i32) -> bool { (0..BLOCK_LIMIT).contains(&id) && Self::byId(id).is_some() }

    // one past the highest id a table holds, the size of a table indexed by block id
    pub fn count() -> usize
    {
        ensureInit();
        BLOCKS_LIST.with(|list| list.borrow().len())
    }

    pub fn generation() -> u32 { GENERATION.with(Cell::get) }

    pub fn exists(id: i32) -> bool { read(&BLOCKS_LIST, id).is_some() }

    pub fn tickOnLoad(id: i32) -> bool
    {
        ensureInit();
        read(&TICK_ON_LOAD, id)
    }

    pub fn opaqueCubeLookup(id: i32) -> bool
    {
        ensureInit();
        read(&OPAQUE_CUBE_LOOKUP, id)
    }

    pub fn isBlockContainer(id: i32) -> bool
    {
        ensureInit();
        read(&IS_BLOCK_CONTAINER, id)
    }

    pub fn lightOpacity(id: i32) -> i32
    {
        ensureInit();
        read(&LIGHT_OPACITY, id)
    }

    pub fn canBlockGrass(id: i32) -> bool
    {
        ensureInit();
        read(&CAN_BLOCK_GRASS, id)
    }

    pub fn lightValue(id: i32) -> i32
    {
        ensureInit();
        read(&LIGHT_VALUE, id)
    }

    // the raw light table entries, for the loader to put a block's lighting back exactly
    pub fn setLightEntries(id: i32, light: i32, opacity: i32)
    {
        setLightValueEntry(id, light);
        setLightOpacityValue(id, opacity);
    }

    pub fn updateClients(id: i32) -> bool
    {
        ensureInit();
        read(&UPDATE_CLIENTS, id)
    }

    pub fn setIsBlockContainerEntry(id: i32, value: bool) { setIsBlockContainer(id, value); }

    // the mod loader rebuilds mod blocks when a world or server maps them to other ids
    pub fn unregister(id: i32)
    {
        reset(&BLOCKS_LIST, id);
        GENERATION.with(|generation| generation.update(|value| value.wrapping_add(1)));

        for table in [&TICK_ON_LOAD, &OPAQUE_CUBE_LOOKUP, &IS_BLOCK_CONTAINER, &CAN_BLOCK_GRASS, &UPDATE_CLIENTS]
        {
            reset(table, id);
        }

        reset(&LIGHT_OPACITY, id);
        reset(&LIGHT_VALUE, id);
    }

    pub fn setTickOnLoadFlag(id: i32, value: bool) { setTickOnLoadEntry(id, value); }

    pub fn setLightOpacityEntry(id: i32, value: i32) { setLightOpacityValue(id, value); }
}

fn stone() -> Rc<Block> { Block::named(1) }

fn planks() -> Rc<Block> { Block::named(5) }

fn cobblestone() -> Rc<Block> { Block::named(4) }

fn initBlocks()
{
    crate::block::block_stone::create(1, 1)
        .setHardness(1.5)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("stone");
    crate::block::block_grass::create(2)
        .setHardness(0.6)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("grass");
    crate::block::block_dirt::create(3, 2)
        .setHardness(0.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_gravel)))
        .setBlockName("dirt");
    Block::basic(4, 16, Material::rock())
        .setHardness(2.0)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("stonebrick");
    Block::basic(5, 4, Material::wood())
        .setHardness(2.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("wood")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_sapling::create(6, 15)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("sapling")
        .disableNeighborNotifyOnMetadataChange();
    Block::basic(7, 17, Material::rock())
        .setBlockUnbreakable()
        .setResistance(6000000.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("bedrock")
        .disableStats();
    crate::block::block_flowing::create(8, Material::water())
        .setHardness(100.0)
        .setLightOpacity(3)
        .setBlockName("water")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_stationary::create(9, Material::water())
        .setHardness(100.0)
        .setLightOpacity(3)
        .setBlockName("water")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_flowing::create(10, Material::lava())
        .setHardness(0.0)
        .setLightValue(1.0)
        .setLightOpacity(255)
        .setBlockName("lava")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_stationary::create(11, Material::lava())
        .setHardness(100.0)
        .setLightValue(1.0)
        .setLightOpacity(255)
        .setBlockName("lava")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_sand::create(12, 18)
        .setHardness(0.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_sand)))
        .setBlockName("sand");
    crate::block::block_gravel::create(13, 19)
        .setHardness(0.6)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_gravel)))
        .setBlockName("gravel");
    crate::block::block_ore::create(14, 32)
        .setHardness(3.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("oreGold");
    crate::block::block_ore::create(15, 33)
        .setHardness(3.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("oreIron");
    crate::block::block_ore::create(16, 34)
        .setHardness(3.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("oreCoal");
    crate::block::block_log::create(17)
        .setHardness(2.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("log")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_leaves::create(18, 52)
        .setHardness(0.2)
        .setLightOpacity(1)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("leaves")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_sponge::create(19)
        .setHardness(0.6)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("sponge");
    crate::block::block_glass::create(20, 49, Material::glass(), false)
        .setHardness(0.3)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_glass)))
        .setBlockName("glass");
    crate::block::block_ore::create(21, 160)
        .setHardness(3.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("oreLapis");
    Block::basic(22, 144, Material::rock())
        .setHardness(3.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("blockLapis");
    crate::block::block_dispenser::create(23)
        .setHardness(3.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("dispenser")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_sand_stone::create(24)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setHardness(0.8)
        .setBlockName("sandStone");
    crate::block::block_note::create(25)
        .setHardness(0.8)
        .setBlockName("musicBlock")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_bed::create(26)
        .setHardness(0.2)
        .setBlockName("bed")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_rail::create(27, 179, true)
        .setHardness(0.7)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_metal)))
        .setBlockName("goldenRail")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_detector_rail::create(28, 195)
        .setHardness(0.7)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_metal)))
        .setBlockName("detectorRail")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_piston_base::create(29, 106, true)
        .setBlockName("pistonStickyBase")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_web::create(30, 11).setLightOpacity(1).setHardness(4.0).setBlockName("web");
    crate::block::block_tall_grass::create(31, 39)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("tallgrass");
    crate::block::block_dead_bush::create(32, 55)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("deadbush");
    crate::block::block_piston_base::create(33, 107, false)
        .setBlockName("pistonBase")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_piston_extension::create(34, 107).disableNeighborNotifyOnMetadataChange();
    crate::block::block_cloth::create()
        .setHardness(0.8)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_cloth)))
        .setBlockName("cloth")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_piston_moving::create(36);
    crate::block::block_flower::create(37, 13)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("flower");
    crate::block::block_flower::create(38, 12)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("rose");
    crate::block::block_mushroom::create(39, 29)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setLightValue(0.125)
        .setBlockName("mushroom");
    crate::block::block_mushroom::create(40, 28)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("mushroom");
    crate::block::block_ore_storage::create(41, 23)
        .setHardness(3.0)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_metal)))
        .setBlockName("blockGold");
    crate::block::block_ore_storage::create(42, 22)
        .setHardness(5.0)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_metal)))
        .setBlockName("blockIron");
    crate::block::block_step::create(43, true)
        .setHardness(2.0)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("stoneSlab");
    crate::block::block_step::create(44, false)
        .setHardness(2.0)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("stoneSlab");
    Block::basic(45, 7, Material::rock())
        .setHardness(2.0)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("brick");
    crate::block::block_tnt::create(46, 8)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("tnt");
    crate::block::block_bookshelf::create(47, 35)
        .setHardness(1.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("bookshelf");
    Block::basic(48, 36, Material::rock())
        .setHardness(2.0)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("stoneMoss");
    crate::block::block_obsidian::create(49, 37)
        .setHardness(10.0)
        .setResistance(2000.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("obsidian");
    crate::block::block_torch::create(50, 80)
        .setHardness(0.0)
        .setLightValue(0.9375)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("torch")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_fire::create(51, 31)
        .setHardness(0.0)
        .setLightValue(1.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("fire")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_mob_spawner::create(52, 65)
        .setHardness(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_metal)))
        .setBlockName("mobSpawner")
        .disableStats();
    crate::block::block_stairs::create(53, planks()).setBlockName("stairsWood").disableNeighborNotifyOnMetadataChange();
    crate::block::block_chest::create(54)
        .setHardness(2.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("chest")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_redstone_wire::create(55, 164)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_powder)))
        .setBlockName("redstoneDust")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_ore::create(56, 50)
        .setHardness(3.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("oreDiamond");
    crate::block::block_ore_storage::create(57, 24)
        .setHardness(5.0)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_metal)))
        .setBlockName("blockDiamond");
    crate::block::block_workbench::create(58)
        .setHardness(2.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("workbench");
    crate::block::block_crops::create(59, 88)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("crops")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_farmland::create(60)
        .setHardness(0.6)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_gravel)))
        .setBlockName("farmland");
    crate::block::block_furnace::create(61, false)
        .setHardness(3.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("furnace")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_furnace::create(62, true)
        .setHardness(3.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setLightValue(0.875)
        .setBlockName("furnace")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_sign::create(63, TileEntityKind::Sign, true)
        .setHardness(1.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("sign")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_door::create(64, Material::wood())
        .setHardness(3.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("doorWood")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_ladder::create(65, 83)
        .setHardness(0.4)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("ladder")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_rail::create(66, 128, false)
        .setHardness(0.7)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_metal)))
        .setBlockName("rail")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_stairs::create(67, cobblestone())
        .setBlockName("stairsStone")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_sign::create(68, TileEntityKind::Sign, false)
        .setHardness(1.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("sign")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_lever::create(69, 96)
        .setHardness(0.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("lever")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_pressure_plate::create(
        70,
        stone().m_blockIndexInTexture.get(),
        EnumMobType::Mobs,
        Material::rock(),
    )
    .setHardness(0.5)
    .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
    .setBlockName("pressurePlate")
    .disableNeighborNotifyOnMetadataChange();
    crate::block::block_door::create(71, Material::iron())
        .setHardness(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_metal)))
        .setBlockName("doorIron")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_pressure_plate::create(
        72,
        planks().m_blockIndexInTexture.get(),
        EnumMobType::Everything,
        Material::wood(),
    )
    .setHardness(0.5)
    .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
    .setBlockName("pressurePlate")
    .disableNeighborNotifyOnMetadataChange();
    crate::block::block_redstone_ore::create(73, 51, false)
        .setHardness(3.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("oreRedstone")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_redstone_ore::create(74, 51, true)
        .setLightValue(0.625)
        .setHardness(3.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("oreRedstone")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_redstone_torch::create(75, 115, false)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("notGate")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_redstone_torch::create(76, 99, true)
        .setHardness(0.0)
        .setLightValue(0.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("notGate")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_button::create(77, stone().m_blockIndexInTexture.get())
        .setHardness(0.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("button")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_snow::create(78, 66)
        .setHardness(0.1)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_cloth)))
        .setBlockName("snow");
    crate::block::block_ice::create(79, 67)
        .setHardness(0.5)
        .setLightOpacity(3)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_glass)))
        .setBlockName("ice");
    crate::block::block_snow_block::create(80, 66)
        .setHardness(0.2)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_cloth)))
        .setBlockName("snow");
    crate::block::block_cactus::create(81, 70)
        .setHardness(0.4)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_cloth)))
        .setBlockName("cactus");
    crate::block::block_clay::create(82, 72)
        .setHardness(0.6)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_gravel)))
        .setBlockName("clay");
    crate::block::block_reed::create(83, 73)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_grass)))
        .setBlockName("reeds")
        .disableStats();
    crate::block::block_juke_box::create(84, 74)
        .setHardness(2.0)
        .setResistance(10.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("jukebox")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_fence::create(85, 4)
        .setHardness(2.0)
        .setResistance(5.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("fence")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_pumpkin::create(86, 102, false)
        .setHardness(1.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("pumpkin")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_netherrack::create(87, 103)
        .setHardness(0.4)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_stone)))
        .setBlockName("hellrock");
    crate::block::block_soul_sand::create(88, 104)
        .setHardness(0.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_sand)))
        .setBlockName("hellsand");
    crate::block::block_glow_stone::create(89, 105, Material::rock())
        .setHardness(0.3)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_glass)))
        .setLightValue(1.0)
        .setBlockName("lightgem");
    crate::block::block_portal::create(90, 14)
        .setHardness(-1.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_glass)))
        .setLightValue(0.75)
        .setBlockName("portal");
    crate::block::block_pumpkin::create(91, 102, true)
        .setHardness(1.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setLightValue(1.0)
        .setBlockName("litpumpkin")
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_cake::create(92, 121)
        .setHardness(0.5)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_cloth)))
        .setBlockName("cake")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_redstone_repeater::create(93, false)
        .setHardness(0.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("diode")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_redstone_repeater::create(94, true)
        .setHardness(0.0)
        .setLightValue(0.625)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("diode")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_locked_chest::create(95)
        .setHardness(0.0)
        .setLightValue(1.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("lockedchest")
        .setTickOnLoad(true)
        .disableNeighborNotifyOnMetadataChange();
    crate::block::block_trap_door::create(96, Material::wood())
        .setHardness(3.0)
        .setStepSound(StepSound::sounds(|s| Rc::clone(&s.m_wood)))
        .setBlockName("trapdoor")
        .disableStats()
        .disableNeighborNotifyOnMetadataChange();
    crate::item::Item::registerBlockItems();
    write(&CAN_BLOCK_GRASS, 0, true);
    crate::stats::StatList::initBlockStats();
}
