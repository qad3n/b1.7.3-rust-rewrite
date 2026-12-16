use crate::network::loader::{INPUT, id};
use game::entity::Entity;
use game::entity::entity_living::{self, LivingFields};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

// unchanged input goes again this often so a lost or late message never leaves a stale value for long
const REFRESH: u32 = 20;
// beta movement input never leaves this range
const LIMIT: f32 = 1.0;

// what a remote player presses, which a server cannot read from its copy of the player
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Input
{
    pub strafe: f32,
    pub forward: f32,
    pub jumping: bool,
}

thread_local! {
    // the input of each remote player by entity id on a server
    static HELD: RefCell<HashMap<i32, Input>> = RefCell::new(HashMap::new());
    // what this client last told its server and the ticks since
    static SENT: Cell<Option<Input>> = const { Cell::new(None) };
    static SINCE: Cell<u32> = const { Cell::new(0) };
}

// once a client tick the local player's input goes to a modded server when it changes and now and then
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

// a client that left its server tells the next one from scratch
pub fn reset()
{
    SENT.set(None);
    SINCE.set(0);
}

// a client's input lands where the host reads a player's input while that player is alive in a world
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

// the input a remote player's client sent, none for any other entity
pub fn input(entity: &Entity) -> Option<Input>
{
    HELD.with(|held| held.borrow().get(&entity.m_entityId.get()).copied())
}

pub fn forget(entity: &Entity) { HELD.with(|held| held.borrow_mut().remove(&entity.m_entityId.get())); }
