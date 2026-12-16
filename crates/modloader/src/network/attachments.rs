use game::entity::Entity;
use game::world::Chunk;
use std::rc::Rc;

// a player who is sent a chunk for the first time gets its synced attachments and the data of synced mod tiles in it
pub fn chunkSent(player: &Rc<Entity>, x: i32, z: i32)
{
    let Some(world) = player.m_worldObj.get()
    else
    {
        return;
    };

    super::behindChunks(|| {
        let chunk: Rc<Chunk> = world.getChunkFromChunkCoords(x, z);
        crate::attach::chunkSight(player, &world, &chunk);
        super::sync::chunkTiles(player, &chunk);
    });
}
