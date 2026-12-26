use game::tileentity::TileEntity;
use mod_protocol::Identifier;
use mod_protocol::abi::BlockPos;
use serde::{Deserialize, Serialize};
use std::rc::Rc;

pub const TILE_DATA: &str = "loader:tile_data";

#[derive(Serialize, Deserialize)]
pub struct TileData
{
    pub world: i32,
    pub pos: BlockPos,
    pub data: Vec<u8>,
}

pub fn tileChannel() -> Identifier { Identifier::parse(TILE_DATA).expect("the loader channel name is valid") }

fn message(tile: &TileEntity) -> Option<TileData>
{
    let ext: &crate::tiles::ModTileExt = tile.tryExt::<crate::tiles::ModTileExt>()?;
    let world: Rc<game::world::World> = tile.m_worldObj.get().filter(|_| ext.m_type.m_spec.sync)?;
    Some(TileData {
        world: crate::host::context::dimension(&world),
        pos: BlockPos::new(tile.m_xCoord.get(), tile.m_yCoord.get(), tile.m_zCoord.get()),
        data: ext.m_data.borrow().clone(),
    })
}

pub fn tileChanged(tile: &Rc<TileEntity>)
{
    if !crate::side::isServer()
    {
        return;
    }
    let (Some(message), Some(world)) = (message(tile), tile.m_worldObj.get())
    else
    {
        return;
    };

    let bytes: Vec<u8> = mod_protocol::wire::encode(&message);
    if !crate::tiles::screenSynced(tile)
    {
        super::reach::tile(&tileChannel(), &world, message.pos, &bytes);
        return;
    }

    for player in world.m_playerEntities.toVec()
    {
        if crate::containers::viewing(&player, tile)
        {
            super::sendToPlayer(&tileChannel(), &player, bytes.clone());
        }
    }
}

pub fn opened(player: &Rc<game::entity::Entity>, tile: &TileEntity)
{
    if !crate::tiles::screenSynced(tile) || !crate::side::isServer()
    {
        return;
    }

    if let Some(message) = message(tile)
    {
        super::sendToPlayer(&tileChannel(), player, mod_protocol::wire::encode(&message));
    }
}

pub fn chunkTiles(player: &Rc<game::entity::Entity>, chunk: &game::world::Chunk)
{
    for tile in chunk.m_chunkTileEntityMap.get().values()
    {
        if let Some(message) = message(&tile)
        {
            super::sendToPlayer(&tileChannel(), player, mod_protocol::wire::encode(&message));
        }
    }
}
