use crate::block::{Block, Material};
use crate::gamerule::GameRule;
use crate::world::World;
use std::cell::{Cell, RefCell, RefMut};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FluidStyle
{
    Water,
    Lava,
}

pub struct Fluid
{
    pub m_name: String,
    pub m_material: Rc<Material>,
    pub m_style: FluidStyle,
    // worlds may remap these ids
    pub m_flowing: Cell<i32>,
    pub m_still: Cell<i32>,
    pub m_bucket: Cell<i32>,
    pub m_tickRate: i32,
    pub m_decay: i32,
    pub m_netherDecay: i32,
    pub m_infinite: bool,
    pub m_sourceRule: Option<GameRule>,
    // beta flowing sprite sits one slot later
    pub m_sprite: Cell<i32>,
    pub m_flowSprite: Cell<i32>,
    pub m_fog: Cell<Option<u32>>,
}

mod beta
{
    pub const WATER_TICKS: i32 = 5;
    pub const LAVA_TICKS: i32 = 30;
    pub const LAVA_DECAY: i32 = 2;
    pub const DECAY: i32 = 1;
    pub const WATER_SPRITE: i32 = 12 * 16 + 13;
    pub const LAVA_SPRITE: i32 = 14 * 16 + 13;
    pub const BUCKET_WATER: i32 = 256 + 70;
    pub const BUCKET_LAVA: i32 = 256 + 71;
}

thread_local! {
    static FLUIDS: RefCell<Vec<Rc<Fluid>>> = RefCell::new(vanilla());
}

fn vanilla() -> Vec<Rc<Fluid>>
{
    vec![
        Rc::new(Fluid {
            m_name: "minecraft:water".to_owned(),
            m_material: Material::water(),
            m_style: FluidStyle::Water,
            m_flowing: Cell::new(Block::WATER_MOVING),
            m_still: Cell::new(Block::WATER_STILL),
            m_bucket: Cell::new(beta::BUCKET_WATER),
            m_tickRate: beta::WATER_TICKS,
            m_decay: beta::DECAY,
            m_netherDecay: beta::DECAY,
            m_infinite: true,
            m_sourceRule: Some(GameRule::WATER_SOURCE_CONVERSION),
            m_sprite: Cell::new(beta::WATER_SPRITE),
            m_flowSprite: Cell::new(beta::WATER_SPRITE + 1),
            m_fog: Cell::new(None),
        }),
        Rc::new(Fluid {
            m_name: "minecraft:lava".to_owned(),
            m_material: Material::lava(),
            m_style: FluidStyle::Lava,
            m_flowing: Cell::new(Block::LAVA_MOVING),
            m_still: Cell::new(Block::LAVA_STILL),
            m_bucket: Cell::new(beta::BUCKET_LAVA),
            m_tickRate: beta::LAVA_TICKS,
            m_decay: beta::LAVA_DECAY,
            m_netherDecay: beta::DECAY,
            m_infinite: false,
            m_sourceRule: Some(GameRule::LAVA_SOURCE_CONVERSION),
            m_sprite: Cell::new(beta::LAVA_SPRITE),
            m_flowSprite: Cell::new(beta::LAVA_SPRITE + 1),
            m_fog: Cell::new(None),
        }),
    ]
}

impl Fluid
{
    pub fn vanilla(&self) -> bool { self.m_name.starts_with("minecraft:") }

    pub fn infinite(&self, world: &World) -> bool { self.m_sourceRule.map_or(self.m_infinite, |rule| world.rule(rule)) }
}

pub fn of(material: &Rc<Material>) -> Option<Rc<Fluid>>
{
    FLUIDS.with(|fluids| fluids.borrow().iter().find(|fluid| Rc::ptr_eq(&fluid.m_material, material)).cloned())
}

pub fn byName(name: &str) -> Option<Rc<Fluid>>
{
    FLUIDS.with(|fluids| fluids.borrow().iter().find(|fluid| fluid.m_name == name).cloned())
}

pub fn alike(material: &Rc<Material>, liquid: &Rc<Material>) -> bool
{
    let (Some(fluid), Some(wanted)) = (of(material), of(liquid))
    else
    {
        return false;
    };

    !fluid.vanilla() && fluid.m_style == wanted.m_style
}

pub fn add(fluid: Fluid)
{
    FLUIDS.with(|fluids| {
        let mut fluids: RefMut<Vec<Rc<Fluid>>> = fluids.borrow_mut();
        fluids.retain(|old| old.m_name != fluid.m_name);
        fluids.push(Rc::new(fluid));
    });
}

// unknown liquids draw as water like beta
pub fn sprite(material: &Rc<Material>) -> i32 { of(material).map_or(beta::WATER_SPRITE, |fluid| fluid.m_sprite.get()) }

pub fn faceSprite(material: &Rc<Material>, face: i32, still: i32) -> i32
{
    match of(material).filter(|fluid| !fluid.vanilla())
    {
        Some(fluid) if face <= 1 => fluid.m_sprite.get(),
        Some(fluid) => fluid.m_flowSprite.get(),
        None if face <= 1 => still,
        None => still + 1,
    }
}

pub fn fogAround(entity: &Rc<crate::entity::Entity>) -> Option<u32>
{
    let world: Rc<crate::world::World> = entity.m_worldObj.get()?;
    let x: i32 = crate::math::math_helper::floor_double(entity.posX());
    let y: i32 = crate::math::math_helper::floor_double(entity.posY() + f64::from(entity.getEyeHeight()));
    let z: i32 = crate::math::math_helper::floor_double(entity.posZ());
    of(&world.getBlockMaterial(x, y, z)).filter(|fluid| !fluid.vanilla()).and_then(|fluid| fluid.m_fog.get())
}

pub fn eachModded(style: FluidStyle, mut body: impl FnMut(&Fluid))
{
    FLUIDS.with(|fluids| {
        for fluid in fluids.borrow().iter().filter(|fluid| fluid.m_style == style && !fluid.vanilla())
        {
            body(fluid);
        }
    });
}

pub fn names() -> Vec<String>
{
    FLUIDS.with(|fluids| fluids.borrow().iter().map(|fluid| fluid.m_name.clone()).collect())
}

pub fn removeNamespace(namespace: &str)
{
    let prefix: String = format!("{namespace}:");
    FLUIDS.with(|fluids| fluids.borrow_mut().retain(|fluid| !fluid.m_name.starts_with(&prefix)));
}

pub fn removeModded() { FLUIDS.with(|fluids| fluids.borrow_mut().retain(|fluid| fluid.vanilla())); }
