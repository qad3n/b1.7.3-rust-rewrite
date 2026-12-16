use game::entity::Entity;
use mod_protocol::abi::{EntityRequest, HostCall, StackRef, StoredRequest};
use std::rc::Rc;

// a mirroring client writes server owned fields only on its own player and the entity it rides
// entity data stays allowed because a client keeps its own unsaved copy that never reaches the server
pub fn refused(call: &HostCall) -> bool
{
    match call
    {
        HostCall::Entity(EntityRequest::SetEntityField { id, field, .. }) => field.owned() && !local(*id),
        _ => false,
    }
}

fn own(id: i32) -> bool { crate::network::localPlayer().is_some_and(|player| player.m_entityId.get() == id) }

fn local(id: i32) -> bool
{
    let Some(player) = crate::network::localPlayer()
    else
    {
        return false;
    };

    let vehicle: Option<Rc<Entity>> = player.m_ridingEntity.get();
    player.m_entityId.get() == id || vehicle.is_some_and(|vehicle| vehicle.m_entityId.get() == id)
}
