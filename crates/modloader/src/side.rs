pub use game::port::Side;
use game::world::World;

pub fn physical() -> Side { game::port::side() }

pub fn isClient() -> bool { physical() == Side::Client }

pub fn isServer() -> bool { physical() == Side::Server }

pub fn isAuthority(world: &World) -> bool { !world.m_multiplayerWorld.get() }

pub fn isLoopback(world: &World) -> bool { isClient() && isAuthority(world) }
