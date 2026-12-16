use crate::network::NetServerHandler;
use crate::player::entity_player_mp;
use crate::server::{MinecraftServer, PropertyManager};
use crate::world::{ChunkProviderServer, world_server};
use game::container::Container;
use game::entity::{Entity, entity_player};
use game::inventory::IInventory;
use game::tileentity::TileEntity;
use modloader::network::loader;
use modloader::screens::OpenRequest;
use std::path::Path;
use std::rc::Rc;

// what only the dedicated server can do for mods: open containers over the network and move players
struct ServerPlatform;

impl modloader::netplay::Platform for ServerPlatform
{
    fn openScreen(&self, player: &Rc<Entity>, request: OpenRequest) -> Result<(), String>
    {
        entity_player_mp::getNextWidowId(player);

        let window: i32 = entity_player_mp::currentWindowId(player);

        let mut container: Option<Rc<Container>> = None;

        if !request.m_screen.m_spec.slots.is_empty()
        {
            let world: Rc<game::world::World> = player.m_worldObj.get().ok_or("the player is in no world")?;

            let tile: Option<Rc<TileEntity>> = match request.m_pos
            {
                Some(pos) => Some(
                    modloader::containers::tile(&world, pos).ok_or("no mod tile entity inventory at that position")?,
                ),
                None => None,
            };
            let playerInventory: Rc<dyn IInventory> = entity_player::inventory(player);
            let scratch: bool = request.m_pos.is_none();
            container = Some(modloader::containers::create(&request.m_screen, player, playerInventory, tile, scratch));
        }

        // the client makes the window from the screen message so it must arrive before the slot packets
        loader::sendScreen(player, request, window)?;

        if let Some(container) = container
        {
            entity_player_mp::openContainer(player, container);
        }

        Ok(())
    }

    fn teleport(&self, player: &Rc<Entity>, dimension: i32, pos: [f64; 3]) -> Result<(), String>
    {
        crate::modded::teleport(player, dimension, pos)
    }

    fn syncCursor(&self, player: &Rc<Entity>) { entity_player_mp::updateHeldItem(player); }

    fn watchers(&self, world: &game::world::World, x: i32, z: i32) -> Option<Vec<Rc<Entity>>>
    {
        Some(world_server::watchers(world, x, z))
    }

    fn trackers(&self, entity: &Entity) -> Option<Vec<Rc<Entity>>>
    {
        let world: Rc<game::world::World> = entity.m_worldObj.get()?;
        Some(world_server::trackers(&world, entity))
    }

    fn isOp(&self, player: &Rc<Entity>) -> bool
    {
        entity_player_mp::mcServer(player).configManager().isOp(entity_player::fields(player).m_username.get().as_ref())
    }
}

mod properties
{
    pub const MODS_LOADED: &str = "modsloaded";
    pub const STRICT_MODS: &str = "strictmods";
}

// modsloaded=false keeps the server vanilla, strictmods=true makes clients match the server mod list exactly
pub fn start(propertyManager: &PropertyManager)
{
    if !propertyManager.getBooleanProperty(properties::MODS_LOADED, true)
    {
        modloader::log::info(modloader::log::LOADER, "mods are off, modsloaded=false in server.properties");
        return;
    }

    modloader::netplay::install(Rc::new(ServerPlatform));
    modloader::commands::reserve(&crate::server::COMMANDS);
    modloader::bootstrap(Path::new("."));
    modloader::netsync::setStrictMods(propertyManager.getBooleanProperty(properties::STRICT_MODS, false));
    modloader::netsync::logServerMods();
    modloader::play::lifecycle(modloader::EventKind::ServerStarting);
}

pub fn teleport(player: &Rc<Entity>, dimension: i32, pos: [f64; 3]) -> Result<(), String>
{
    let current: i32 = entity_player::fields(player).m_dimension.get();
    let handler: Rc<NetServerHandler> = entity_player_mp::netServerHandler(player);

    if current != dimension
    {
        travel(player, current, dimension, pos)?;
    }

    player.setLocationAndAngles(pos[0], pos[1], pos[2], player.m_rotationYaw.get(), player.m_rotationPitch.get());
    handler.teleportTo(pos[0], pos[1], pos[2], player.m_rotationYaw.get(), player.m_rotationPitch.get());

    if current != dimension
    {
        arrived(player, current, dimension);
    }

    Ok(())
}

// listeners run after the final move so their own teleport sticks, with chunks loading on demand as Teleporter has
fn arrived(player: &Rc<Entity>, from: i32, to: i32)
{
    let world: Rc<game::world::World> = entity_player_mp::mcServer(player).getWorldManager(to);
    let chunks: Rc<ChunkProviderServer> = world_server::chunkProviderServer(&world);

    chunks.m_chunkLoadOverride.set(true);
    modloader::play::dimensionChanged(player, from, to);
    chunks.m_chunkLoadOverride.set(false);
}

// sendPlayerToOtherDimension for any pair of dimensions and an exact target point
fn travel(player: &Rc<Entity>, from: i32, to: i32, pos: [f64; 3]) -> Result<(), String>
{
    let server: Rc<MinecraftServer> = entity_player_mp::mcServer(player);

    if !modloader::dimensions::serverDimensions().contains(&to)
    {
        return Err(format!("dimension {to} does not exist on this server"));
    }

    let source: Rc<game::world::World> = server.getWorldManager(from);
    let target: Rc<game::world::World> = server.getWorldManager(to);

    entity_player::fields(player).m_dimension.set(to);
    entity_player_mp::netServerHandler(player)
        .sendPacket(Box::new(game::network::packets::Packet9Respawn::new(to as i8)));
    source.removePlayer(player);
    player.m_isDead.set(false);
    player.setLocationAndAngles(pos[0], pos[1], pos[2], player.m_rotationYaw.get(), player.m_rotationPitch.get());
    target.entityJoinedWorld(player);
    target.updateEntityWithOptionalForce(player, false);
    server.configManager().onChangedDimension(player);
    player.setWorld(Some(Rc::clone(&target)));
    Ok(())
}
