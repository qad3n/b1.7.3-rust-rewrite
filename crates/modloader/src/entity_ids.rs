use crate::persist;
use game::entity::Entity;
use game::world::World;
use std::cell::{RefCell, RefMut};
use std::path::PathBuf;

const FILE: &str = "entity_ids.dat";
const UID_FILE: &str = "entity_uids.dat";
// a crash skips at most this many
const BLOCK: i32 = 1 << 14;
const UID_BLOCK: u64 = 1 << 14;

struct Uids
{
    m_dir: PathBuf,
    m_next: u64,
    m_until: u64,
}

thread_local! {
    static RESERVED: RefCell<Option<(PathBuf, i32)>> = const { RefCell::new(None) };
    static UIDS: RefCell<Option<Uids>> = const { RefCell::new(None) };
}

// starts past ids used by earlier sessions
pub fn load(world: &World)
{
    let Some(dir) = persist::loaderDir(world)
    else
    {
        return;
    };

    if RESERVED.with(|reserved| reserved.borrow().as_ref().is_some_and(|(open, _)| *open == dir))
    {
        return;
    }

    let saved: i32 = persist::loadFrom(&dir, FILE).unwrap_or(0);
    Entity::raiseNextId(saved);

    let next: u64 = persist::loadFrom(&dir, UID_FILE).unwrap_or(0);
    UIDS.with(|uids| *uids.borrow_mut() = Some(Uids { m_dir: dir.clone(), m_next: next, m_until: next }));
    crate::entities::clearUids();

    RESERVED.with(|reserved| *reserved.borrow_mut() = Some((dir, 0)));
    reserve();
}

pub fn release()
{
    RESERVED.with(|reserved| *reserved.borrow_mut() = None);
    UIDS.with(|uids| *uids.borrow_mut() = None);
    Entity::setReserved(i32::MAX);
}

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

pub fn uid() -> Option<u64>
{
    UIDS.with(|uids| {
        let mut uids: RefMut<'_, Option<Uids>> = uids.borrow_mut();
        let uids: &mut Uids = uids.as_mut()?;

        if uids.m_next >= uids.m_until
        {
            let until: u64 = uids.m_next.checked_add(UID_BLOCK)?;
            if let Err(error) = persist::saveTo(&uids.m_dir, UID_FILE, &until)
            {
                crate::log::error(crate::log::LOADER, &format!("could not reserve entity uids: {error}"));
                return None;
            }

            uids.m_until = until;
        }

        let uid: u64 = uids.m_next;
        uids.m_next += 1;
        Some(uid)
    })
}

pub fn seen(uid: u64)
{
    UIDS.with(|uids| {
        if let Some(uids) = uids.borrow_mut().as_mut()
        {
            uids.m_next = uids.m_next.max(uid.saturating_add(1));
        }
    });
}
