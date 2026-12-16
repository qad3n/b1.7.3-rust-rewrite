pub(crate) mod area;
mod blocks;
pub mod context;
mod mirror;
mod register;
pub(crate) mod whole;
mod world;

use crate::state::{self, Phase};
use mod_protocol::abi::{HostCall, HostReply};
use mod_protocol::rules::{CallPhase, CallSide};
use std::rc::Rc;

pub fn ok<T>(result: Result<T, String>, wrap: impl FnOnce(T) -> HostReply) -> HostReply
{
    match result
    {
        Ok(value) => wrap(value),
        Err(reason) => HostReply::Error(reason),
    }
}

pub fn unit(result: Result<(), String>) -> HostReply { ok(result, |()| HostReply::Unit) }

// every guest request lands here on the main thread, named by the mod that made it
pub fn handle(modIndex: usize, call: HostCall) -> HostReply
{
    let Some(runtime) = state::modAt(modIndex)
    else
    {
        return HostReply::Error(format!("unknown mod index {modIndex}"));
    };

    // a frame still running after a nested call failed its mod must not keep changing the world
    if let Some(reason) = runtime.failure()
    {
        return HostReply::Error(format!("mod {} is disabled: {reason}", runtime.id()));
    }

    let phase: CallPhase = call.phase();
    if !open(phase)
    {
        return HostReply::Error(late(&call, phase));
    }

    let mirrored: bool = (call.side() == CallSide::Authority || mirror::refused(&call)) && context::mirroring();
    if mirrored
    {
        return HostReply::Error(refusal(&call));
    }

    match register::handle(&runtime, call)
    {
        Ok(reply) => reply,
        Err(call) => world::handle(&runtime, *call),
    }
}

fn open(phase: CallPhase) -> bool
{
    match phase
    {
        CallPhase::Any => true,
        CallPhase::Register => state::phase() == Phase::Register,
        CallPhase::Loading => matches!(state::phase(), Phase::Register | Phase::Frozen),
    }
}

// the call's name is the request variant, the second word of its debug form
fn name(call: &HostCall) -> String
{
    let debug: String = format!("{call:?}");
    let word: Option<&str> =
        debug.split(|character: char| !character.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).nth(1);
    word.unwrap_or("this call").to_owned()
}

fn late(call: &HostCall, phase: CallPhase) -> String
{
    let window: &str = match phase
    {
        CallPhase::Register => "while mods register",
        CallPhase::Any | CallPhase::Loading => "while mods load",
    };

    let stage: &str = match state::phase()
    {
        Phase::Bootstrap => "starting",
        Phase::Register => "registering",
        Phase::Frozen => "setting up",
        Phase::Running => "running",
    };

    format!("{} only runs {window}, the loader is now {stage}", name(call))
}

fn refusal(call: &HostCall) -> String
{
    format!(
        "{} changes the world and only runs where the world is owned: this client mirrors a server's world, \
         so send a payload to the server and make the change there",
        name(call)
    )
}

pub fn worldPlayer(id: i32) -> Result<Rc<game::entity::Entity>, String> { world::player(id) }
