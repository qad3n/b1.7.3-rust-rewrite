use crate::persist;
use game::entity::Entity;
use game::world::World;
use std::cell::{RefCell, RefMut};
use std::path::PathBuf;

const FILE: &str = "entity_ids.dat";
// ids set aside on disk ahead of the counter, a crash skips at most this many
const BLOCK: i32 = 1 << 14;
// a save that ever reaches this starts over, a session hands out a few ids a second
const WRAP: i32 = 1 << 30;

thread_local! {
    // the save folder ids are reserved in and the first id not reserved there yet
    static RESERVED: RefCell<Option<(PathBuf, i32)>> = const { RefCell::new(None) };
}

// beta numbers entities from 0 every session, so an id a mod saved would name another entity after a reload, each
// session of a save now starts past the ids its earlier sessions handed out and such an id names nothing
pub fn load(world: &World)
{
    let Some(dir) = persist::loaderDir(world)
    else
    {
        return;
    };

    // another dimension of the save already open keeps its reservation
    if RESERVED.with(|reserved| reserved.borrow().as_ref().is_some_and(|(open, _)| *open == dir))
    {
        return;
    }

    let saved: i32 = persist::loadFrom(&dir, FILE).unwrap_or(0);
    if saved >= WRAP
    {
        crate::log::warn(crate::log::LOADER, "this save used up its entity ids, they start over");
    }
    else
    {
        Entity::raiseNextId(saved);
    }

    RESERVED.with(|reserved| *reserved.borrow_mut() = Some((dir, 0)));
    reserve();
}

// a server's world numbers its own entities, so a client there reserves nothing
pub fn release()
{
    RESERVED.with(|reserved| *reserved.borrow_mut() = None);
    Entity::setReserved(i32::MAX);
}

// sets the next block of ids aside on disk, the game asks before it hands out an id past the last block
pub fn reserve()
{
    RESERVED.with(|reserved| {
        let mut reserved: RefMut<'_, Option<(PathBuf, i32)>> = reserved.borrow_mut();
        let Some((dir, until)) = reserved.as_mut()
        else
        {
            return;
        };

        *until = Entity::nextId().saturating_add(BLOCK);
        Entity::setReserved(*until);

        if let Err(error) = persist::saveTo(dir, FILE, until)
        {
            crate::log::error(crate::log::LOADER, &format!("could not reserve entity ids: {error}"));
        }
    });
}
