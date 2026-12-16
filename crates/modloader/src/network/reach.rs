use game::entity::Entity;
use game::world::World;
use mod_protocol::Identifier;
use mod_protocol::abi::BlockPos;
use std::rc::Rc;

// how far vanilla's sendPacketToPlayersAroundPoint reaches
const NEAR_RANGE: f64 = 64.0;
const CHUNK_SHIFT: i32 = 4;
const CHUNK: i32 = 1 << CHUNK_SHIFT;

enum Near
{
    // a point in space, as vanilla sounds and effects measure it
    Sphere,
    // every player near the chunk column, whatever their height
    Column,
}

// players within 64 blocks of a point for sounds particles and block effects
pub fn sphere(channel: &Identifier, world: &World, pos: [f64; 3], data: &[u8])
{
    near(channel, world, pos, Near::Sphere, data);
}

// the players holding a chunk which is the set a Packet53 for it reaches
pub fn chunk(channel: &Identifier, world: &World, x: i32, z: i32, data: &[u8])
{
    match crate::netplay::watchers(world, x, z)
    {
        Some(players) => send(channel, &players, data),

        // single player tracks no chunks per player
        None =>
        {
            let middle: [f64; 3] = [f64::from(x * CHUNK + CHUNK / 2), 0.0, f64::from(z * CHUNK + CHUNK / 2)];
            near(channel, world, middle, Near::Column, data);
        }
    }
}

pub fn tile(channel: &Identifier, world: &World, pos: BlockPos, data: &[u8])
{
    chunk(channel, world, pos.x >> CHUNK_SHIFT, pos.z >> CHUNK_SHIFT, data);
}

// the players tracking an entity and the entity itself when it is a player
pub fn entity(channel: &Identifier, entity: &Entity, data: &[u8])
{
    match crate::netplay::trackers(entity)
    {
        Some(players) => send(channel, &players, data),

        // single player has no entity tracker
        None =>
        {
            if let Some(world) = entity.m_worldObj.get()
            {
                let pos: [f64; 3] = [entity.m_posX.get(), entity.m_posY.get(), entity.m_posZ.get()];
                near(channel, &world, pos, Near::Sphere, data);
            }
        }
    }
}

// every player of every world, for data a whole save shares
pub fn all(channel: &Identifier, data: &[u8])
{
    for world in crate::host::context::worlds()
    {
        send(channel, &world.m_playerEntities.toVec(), data);
    }
}

fn send(channel: &Identifier, players: &[Rc<Entity>], data: &[u8])
{
    for player in players
    {
        super::sendToPlayer(channel, player, data.to_vec());
    }
}

fn near(channel: &Identifier, world: &World, pos: [f64; 3], reach: Near, data: &[u8])
{
    for player in world.m_playerEntities.toVec()
    {
        let dx: f64 = player.m_posX.get() - pos[0];
        let dz: f64 = player.m_posZ.get() - pos[2];

        let dy: f64 = match reach
        {
            Near::Sphere => player.m_posY.get() - pos[1],
            Near::Column => 0.0,
        };

        if dx * dx + dy * dy + dz * dz <= NEAR_RANGE * NEAR_RANGE
        {
            super::sendToPlayer(channel, &player, data.to_vec());
        }
    }
}
