use crate::network::loader::{INPUT, id};
use game::entity::Entity;
use game::entity::entity_living::{self, LivingFields};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const REFRESH: u32 = 20;
const LIMIT: f32 = 1.0;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Input
{
    pub strafe: f32,
    pub forward: f32,
    pub jumping: bool,
}

thread_local! {
    static HELD: RefCell<HashMap<i32, Input>> = RefCell::new(HashMap::new());
    static SENT: Cell<Option<Input>> = const { Cell::new(None) };
    static SINCE: Cell<u32> = const { Cell::new(0) };
}

pub fn send()
{
    let Some(player) = crate::network::localPlayer()
    else
    {
        return;
    };

    let remote: bool = player.m_worldObj.get().is_some_and(|world| world.m_multiplayerWorld.get());
    if !remote || !crate::netsync::serverHasChannel(&id(INPUT))
    {
        return;
    }

    let fields: &LivingFields = entity_living::fields(&player);
    let input: Input = Input {
        strafe: fields.m_moveStrafing.get(),
        forward: fields.m_moveForward.get(),
        jumping: fields.m_isJumping.get(),
    };
    let since: u32 = SINCE.get() + 1;
    if SENT.get() == Some(input) && since < REFRESH
    {
        SINCE.set(since);
        return;
    }

    SENT.set(Some(input));
    SINCE.set(0);
    crate::network::sendToServer(&id(INPUT), mod_protocol::wire::encode(&input));
}

pub fn reset()
{
    SENT.set(None);
    SINCE.set(0);
}

pub fn received(player: &Rc<Entity>, bytes: &[u8])
{
    let input: Input = match mod_protocol::wire::decode(bytes)
    {
        Ok(input) => input,
        Err(error) =>
        {
            crate::log::warn(crate::log::LOADER, &format!("bad movement input: {error}"));
            return;
        }
    };

    if !input.strafe.is_finite() || !input.forward.is_finite()
    {
        crate::log::warn(
            crate::log::LOADER,
            &format!("movement input of player {} is not finite", player.m_entityId.get()),
        );
        return;
    }

    let alive: bool = player.m_worldObj.get().is_some()
        && !player.m_isDead.get()
        && player.m_ext.living().is_some_and(|living| living.m_health.get() > 0);
    if !alive
    {
        forget(player);
        return;
    }

    let clamped: Input = Input {
        strafe: input.strafe.clamp(-LIMIT, LIMIT),
        forward: input.forward.clamp(-LIMIT, LIMIT),
        jumping: input.jumping,
    };
    HELD.with(|held| held.borrow_mut().insert(player.m_entityId.get(), clamped));
}

pub fn input(entity: &Entity) -> Option<Input>
{
    HELD.with(|held| held.borrow().get(&entity.m_entityId.get()).copied())
}

pub fn forget(entity: &Entity) { HELD.with(|held| held.borrow_mut().remove(&entity.m_entityId.get())); }
