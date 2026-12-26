mod animation;
mod export;
mod legacy;
mod location;
mod pack;
mod sheet;
mod source;
mod sprites;
mod stack;

pub use animation::{Frame, animate, painted, timeline};
pub use export::export;
use jvm::image::BufferedImage;
pub use location::{Location, MINECRAFT};
pub use pack::{Layout, Pack};
pub use source::Source;
pub(crate) use stack::Stack;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

const VANILLA_NAME: &str = "Default";
const VANILLA_DESCRIPTION: &str = "The default look of Minecraft";

thread_local! {
    static VANILLA: Rc<Pack> = Rc::new(Pack::new(
        VANILLA_NAME,
        &[VANILLA_DESCRIPTION],
        Layout::Jar,
        Source::Folder(crate::port::assetRoot()),
    ));
    static MODS: RefCell<Vec<Rc<Pack>>> = const { RefCell::new(Vec::new()) };
    static USER: RefCell<Vec<Rc<Pack>>> = const { RefCell::new(Vec::new()) };
    static STACK: RefCell<Stack> = RefCell::new(Stack::new(vec![vanilla()], 1));
}

pub fn vanilla() -> Rc<Pack> { VANILLA.with(Rc::clone) }

pub fn terrainSlot(name: &str) -> Option<i32> { slot(sprites::TERRAIN, name) }

pub fn itemSlot(name: &str) -> Option<i32> { slot(sprites::ITEMS, name) }

fn slot(sheet: &[sprites::Sprite], name: &str) -> Option<i32>
{
    sheet.iter().find(|sprite| sprite.m_name == name).map(|sprite| sprite.m_slot as i32)
}

fn rebuild()
{
    let mods: Vec<Rc<Pack>> = MODS.with(|mods| mods.borrow().clone());
    let user: Vec<Rc<Pack>> = USER.with(|user| user.borrow().clone());
    let first: usize = 1 + mods.len();
    let stack: Vec<Rc<Pack>> = std::iter::once(vanilla()).chain(mods).chain(user).collect();
    STACK.with(|current| *current.borrow_mut() = Stack::new(stack, first));
}

pub fn setMods(packs: Vec<Rc<Pack>>)
{
    MODS.with(|mods| *mods.borrow_mut() = packs);
    rebuild();
}

// lowest first
pub fn install(packs: &[Rc<Pack>])
{
    USER.with(|user| *user.borrow_mut() = packs.to_vec());
    rebuild();
}

pub fn read(location: &Location) -> Option<Vec<u8>> { STACK.with(|stack| stack.borrow().read(location)) }

pub fn readBeta(path: &str) -> Option<Vec<u8>> { read(&legacy::location(path)) }

// beta ignores texture packs for some files
pub fn readJar(path: &str) -> Option<Vec<u8>> { vanilla().read(&legacy::location(path)) }

pub fn overlay(path: &str, image: Rc<BufferedImage>) -> Rc<BufferedImage>
{
    STACK.with(|stack| sheet::overlay(&stack.borrow(), path, image))
}

// lowest first
pub fn readAll(location: &Location) -> Vec<Vec<u8>>
{
    readEach(std::slice::from_ref(location)).into_iter().map(|(_, bytes)| bytes).collect()
}

pub fn readEach(locations: &[Location]) -> Vec<(usize, Vec<u8>)>
{
    STACK.with(|stack| stack.borrow().readEach(locations, false))
}

pub fn readUser(locations: &[Location]) -> Vec<(usize, Vec<u8>)>
{
    STACK.with(|stack| stack.borrow().readEach(locations, true))
}

pub fn owner(location: &Location) -> Option<usize> { STACK.with(|stack| stack.borrow().owner(location)) }

pub fn namespaces() -> Vec<String> { STACK.with(|stack| stack.borrow().namespaces()) }

pub fn betaLocation(path: &str) -> Location { legacy::location(path) }

pub fn disk(location: &Location, floor: Option<&str>) -> Option<(String, PathBuf)>
{
    STACK.with(|stack| stack.borrow().disk(location, floor))
}
