use crate::host::context::{self, dimension, withWorld};
use crate::{events, state};
use game::entity::{Entity, entity_player};
use game::world::World;
use mod_protocol::abi::{BlockPos, EventData, EventKind, Sender};
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    // mods turned off while the game ran, by id with the chat line players get
    static STOPPED: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

// the client and server binaries call these at their own lifecycle points, all are no-ops without mods
pub fn active() -> bool { state::hasMods() || state::isKeeper() }

// a mod turned off in play tells the players of this side once, its blocks and data stay in the world
pub fn stopped(runtime: &state::ModRuntime)
{
    let name: &str = &runtime.m_manifest.name;
    let line: String =
        format!("{name} stopped working and was turned off. Your world is safe. Restart to use it again.");
    let first: bool = STOPPED.with(|list| {
        let mut list: std::cell::RefMut<Vec<(String, String)>> = list.borrow_mut();
        let known: bool = list.iter().any(|(id, _)| id == runtime.id());
        if !known
        {
            list.push((runtime.id().to_owned(), line.clone()));
        }
        !known
    });
    if !first
    {
        return;
    }

    for player in audience()
    {
        player.addChatMessage(&line);
    }
}

pub fn wasStopped(id: &str) -> bool { STOPPED.with(|list| list.borrow().iter().any(|(stopped, _)| stopped == id)) }

// a dedicated server tells everyone online, single player and a multiplayer client tell their own player
fn audience() -> Vec<Rc<Entity>>
{
    if crate::side::isServer()
    {
        context::worlds().iter().flat_map(|world| world.m_playerEntities.toVec()).collect()
    }
    else
    {
        crate::network::localPlayer().into_iter().collect()
    }
}

// a player joining a server after a mod stopped there hears about it at login
fn tellStopped(player: &Rc<Entity>)
{
    if !crate::side::isServer()
    {
        return;
    }

    STOPPED.with(|list| {
        for (_, line) in list.borrow().iter()
        {
            player.addChatMessage(line);
        }
    });
}

pub fn worldChanged(previous: Option<&Rc<World>>, world: Option<&Rc<World>>)
{
    if !active()
    {
        return;
    }

    if let Some(previous) = previous
    {
        withWorld(previous, || events::post(EventKind::WorldUnload, EventData::World { world: dimension(previous) }));
        context::forgetWorld(previous);

        // a single player world owns its entity tables and only a server's copy is thrown away
        if previous.m_multiplayerWorld.get()
        {
            crate::entities::reset();
            // the server forgets a player's input when its client makes a new player object
            crate::movement::reset();
        }
    }

    let Some(world) = world
    else
    {
        crate::network::setLocalPlayer(None);
        crate::media::reset();
        return;
    };
    worldLoaded(world);
}

// an authoritative world applies its saved id map before its chunks are read
pub fn worldLoaded(world: &Rc<World>)
{
    if !active()
    {
        return;
    }

    context::rememberWorld(world);

    if crate::side::isAuthority(world)
    {
        crate::remap::onWorldLoad(world);

        // the dimensions of a save share the global files so only the first one open reads them
        let first: bool =
            !context::worlds().iter().any(|other| !Rc::ptr_eq(other, world) && crate::side::isAuthority(other));
        if first
        {
            crate::persist::loadWorld(world);
            crate::entity_ids::load(world);
        }
    }
    else
    {
        crate::entity_ids::release();
    }

    withWorld(world, || events::post(EventKind::WorldLoad, EventData::World { world: dimension(world) }));
}

pub fn playerChanged(player: Option<Rc<Entity>>)
{
    if active()
    {
        crate::network::setLocalPlayer(player);
    }
}

// true when the watchdog asks the game to stop
pub fn tick(pre: bool) -> bool
{
    if !active()
    {
        return false;
    }

    if pre
    {
        crate::behavior::clearAnswers();
        crate::unify::tick();
    }
    else
    {
        crate::netplay::flushTeleports();
    }

    events::post(
        if pre
        {
            EventKind::TickPre
        }
        else
        {
            EventKind::TickPost
        },
        EventData::Empty,
    );

    // after the tick's listeners so each synced value goes out once, as the tick left it
    if !pre
    {
        crate::attach::flush();
        crate::media::tick();
    }

    !pre && crate::profiler::tick()
}

pub fn clientTick()
{
    if active()
    {
        crate::behavior::clearAnswers();
        crate::network::loader::flushPendingSpawns();
        crate::movement::send();
        events::post(EventKind::ClientTick, EventData::Empty);
    }
}

pub fn key(key: i32, down: bool)
{
    if !active()
    {
        return;
    }

    crate::keybinds::pressed(key, down);

    if events::hasListeners(EventKind::KeyInput)
    {
        events::post(EventKind::KeyInput, EventData::Key { key, pressed: down });
    }
}

fn sender(player: Option<&Rc<Entity>>, op: bool) -> Sender
{
    match player
    {
        Some(player) => Sender {
            player: Some(player.m_entityId.get()),
            name: entity_player::fields(player).m_username.get().map(|name| name.to_string()).unwrap_or_default(),
            world: player.m_worldObj.get().map_or(0, |world| dimension(&world)),
            op,
        },
        None => Sender { player: None, name: "CONSOLE".to_owned(), world: 0, op: true },
    }
}

// a slash line without its slash, Some(reply) when a mod command took it
pub fn command(line: &str, player: Option<&Rc<Entity>>, op: bool) -> Option<String>
{
    if !active()
    {
        return None;
    }

    let source: String = player.map_or_else(|| String::from("console"), crate::gamelog::name);
    crate::log::debug(crate::log::GAME, &format!("{source} ran command {line}"));

    let world: Option<Rc<World>> = player.and_then(|player| player.m_worldObj.get());
    let run = || crate::commands::execute(line, sender(player, op));

    match world
    {
        Some(world) => withWorld(&world, run),
        None => run(),
    }
}

// chat listeners may cancel a line or rewrite it, None means the line is dropped
pub fn chat(player: &Rc<Entity>, message: &str) -> Option<String>
{
    if !active() || !events::hasListeners(EventKind::PlayerChat)
    {
        return Some(message.to_owned());
    }
    let envelope = events::post(
        EventKind::PlayerChat,
        EventData::Chat { player: player.m_entityId.get(), message: message.to_owned() },
    );

    if envelope.canceled
    {
        return None;
    }

    match envelope.data
    {
        EventData::Chat { message, .. } => Some(message),
        _ => Some(message.to_owned()),
    }
}

pub fn lifecycle(kind: EventKind)
{
    if !active()
    {
        return;
    }

    events::post(kind, EventData::Empty);
    if kind == EventKind::ServerStopping
    {
        crate::media::reset();
    }
}

pub fn player(kind: EventKind, player: &Rc<Entity>)
{
    if !active()
    {
        return;
    }

    if kind == EventKind::PlayerLogin
    {
        resync(player);
        tellStopped(player);
    }

    let action: &str = match kind
    {
        EventKind::PlayerLogin => "logged in",
        EventKind::PlayerLogout => "logged out",
        EventKind::PlayerRespawn => "respawned",
        _ => "changed",
    };
    crate::log::debug(crate::log::GAME, &format!("{} {action}", crate::gamelog::name(player)));

    if !events::hasListeners(kind)
    {
        return;
    }

    let world: i32 = player.m_worldObj.get().map_or(0, |world| dimension(&world));
    let name: String = entity_player::fields(player).m_username.get().map(|name| name.to_string()).unwrap_or_default();
    events::post(kind, EventData::Player { player: player.m_entityId.get(), world, name });
}

// a player who logged out is written to disk by now and the next login gets a new entity id
pub fn loggedOut(player: &Rc<Entity>)
{
    if active()
    {
        crate::entities::release(player);
        crate::movement::forget(player);
    }
}

// a player's own client keeps a copy of its attributes, effects and progress, sent again whenever it makes a new
// player object: on login, respawn and dimension change
pub fn resync(player: &Rc<Entity>)
{
    if !active()
    {
        return;
    }

    // the new player object holds nothing until its client sends input again
    crate::movement::forget(player);

    crate::attributes::syncOwn(player);
    crate::content::effects::syncOwn(player);
    crate::content::progress::syncOwn(player);
    crate::attach::playerSight(player);
    crate::gamerules::syncAll(player);
    crate::network::loader::sendDifficulty(player);
}

pub fn dimensionChanged(player: &Rc<Entity>, from: i32, to: i32)
{
    resync(player);

    if active()
    {
        let name: String = crate::gamelog::name(player);
        crate::log::debug(crate::log::GAME, &format!("{name} moved from dimension {from} to {to}"));
        events::post(
            EventKind::PlayerChangeDimension,
            EventData::Dimension { player: player.m_entityId.get(), from, to },
        );
    }
}

// true when a listener canceled the break or the activation
pub fn blockBreak(world: &Rc<World>, x: i32, y: i32, z: i32, player: &Rc<Entity>) -> bool
{
    if !active()
    {
        return false;
    }

    game::hooks::fire(game::hooks::GameEvent::BlockBreak {
        world,
        x,
        y,
        z,
        block: world.getBlockId(x, y, z),
        meta: world.getBlockMetadata(x, y, z),
        player: Some(player),
    })
}

pub fn blockActivate(world: &Rc<World>, x: i32, y: i32, z: i32, player: &Rc<Entity>) -> bool
{
    if !active()
    {
        return false;
    }

    game::hooks::fire(game::hooks::GameEvent::BlockActivate {
        world,
        x,
        y,
        z,
        block: world.getBlockId(x, y, z),
        player,
    })
}

pub fn interact(player: &Rc<Entity>, pos: BlockPos, face: i32) -> bool
{
    if !active() || !events::hasListeners(EventKind::PlayerInteract)
    {
        return false;
    }

    let world: i32 = player.m_worldObj.get().map_or(0, |world| dimension(&world));
    let data: EventData =
        EventData::ItemUse { world, player: player.m_entityId.get(), stack: None, pos: Some(pos), face };
    events::post(EventKind::PlayerInteract, data).canceled
}

// /mods/<namespace>/<path> textures come from the top texture pack layer holding them which is the mod unless a pack replaces it
pub fn modAsset(path: &str) -> Option<Vec<u8>>
{
    let rest: &str = path.strip_prefix("/mods/")?;
    let (namespace, file) = rest.split_once('/')?;
    game::resources::read(&game::resources::Location::new(namespace, file))
}

// texture packs changed so mod sprites are read again before the sheets reload
pub fn reloadAssets()
{
    crate::lifecycle::loadSprites();
    // lang keys may have changed so views like recipe viewers rebuild their names
    crate::content::recipes::bump();
}

pub fn shutdown()
{
    crate::lifecycle::shutdown();
    crate::media::reset();
}

pub fn hud(partial: f32, width: i32, height: i32) -> Vec<mod_protocol::abi::DrawList>
{
    if events::hasListeners(EventKind::RenderHud)
    {
        events::post(EventKind::RenderHud, EventData::Render { partial, width, height });
    }

    crate::screens::drawHuds(partial, width, height)
}

// true cancels opening the screen
pub fn screenOpen(name: &str) -> bool
{
    active()
        && events::hasListeners(EventKind::ScreenOpen)
        && events::post(EventKind::ScreenOpen, EventData::Screen { name: name.to_owned() }).canceled
}

pub fn renderWorldLast(partial: f32)
{
    if !active()
    {
        return;
    }

    if events::hasListeners(EventKind::RenderWorldLast)
    {
        events::post(EventKind::RenderWorldLast, EventData::Render { partial, width: 0, height: 0 });
    }

    crate::screens::drawWorld(partial);
}

pub fn blockHighlight(world: &Rc<World>, x: i32, y: i32, z: i32) -> bool
{
    if !active() || !events::hasListeners(EventKind::RenderBlockHighlight)
    {
        return false;
    }

    let data: EventData = EventData::Block {
        world: dimension(world),
        pos: BlockPos::new(x, y, z),
        block: world.getBlockId(x, y, z),
        meta: 0,
        player: None,
    };
    events::post(EventKind::RenderBlockHighlight, data).canceled
}

pub fn itemUseFirst(
    world: &Rc<World>,
    player: &Rc<Entity>,
    stack: Option<&Rc<game::item::ItemStack>>,
    pos: BlockPos,
    face: i32,
) -> bool
{
    if !active() || !events::hasListeners(EventKind::ItemUseFirst)
    {
        return false;
    }

    let data: EventData = EventData::ItemUse {
        world: dimension(world),
        player: player.m_entityId.get(),
        stack: stack.map(|stack| crate::host::context::stackData(stack)),
        pos: Some(pos),
        face,
    };
    withWorld(world, || events::post(EventKind::ItemUseFirst, data)).canceled
}

pub fn present() -> bool { active() || !state::problems().is_empty() || !state::skipped().is_empty() }
