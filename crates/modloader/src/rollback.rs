use crate::content::{
    accessories, blocks, custom, data, deferred, features, fluids, lang, loot, machines, particles, progress,
    structure_templates, tags,
};
use crate::state::ModRuntime;
use crate::{
    atlas, attach, commands, configtasks, containers, dimensions, energy, entities, events, keybinds, lifecycle,
    modify, network, registry, screens, services, states, structures, tiles,
};

// the tables mods merge into, kept before each mod loads so one that fails leaves no trace in them
pub(crate) struct Checkpoint
{
    m_restores: Vec<Box<dyn FnOnce()>>,
}

impl Checkpoint
{
    pub(crate) fn new() -> Self
    {
        let restores: Vec<Box<dyn FnOnce()>> = vec![
            Box::new(tags::checkpoint()),
            Box::new(loot::checkpoint()),
            Box::new(machines::checkpoint()),
            Box::new(fluids::checkpoint()),
            Box::new(lifecycle::checkpoint()),
            Box::new(custom::checkpoint()),
            Box::new(features::checkpoint()),
            Box::new(lang::checkpoint()),
            Box::new(atlas::checkpoint()),
        ];
        Self { m_restores: restores }
    }
}

// a mod that failed while loading loses everything it registered, so later mods may take its names
pub(crate) fn run(runtime: &ModRuntime, checkpoint: Checkpoint)
{
    remove(runtime.id(), Some(runtime.m_index));

    for restore in checkpoint.m_restores
    {
        restore();
    }

    // the engine tag and loot tables were pushed while the mod loaded and still hold its entries
    tags::push();
    loot::push(false);

    crate::log::info(runtime.id(), "everything it registered was taken back, the other mods load without it");
}

// the rows of a mod failed at freeze, its additions to shared tables stay and resolve as missing names
pub(crate) fn forget(owner: &str)
{
    remove(owner, crate::state::byId(owner).map(|runtime| runtime.m_index));
    crate::log::info(owner, "everything it registered was taken back, the other mods load without it");
}

// owner removal from every table that knows which mod wrote a row
fn remove(owner: &str, index: Option<usize>)
{
    registry::with(|registries| registries.rollback(owner));
    game::effect::removeNamespace(owner);
    game::attribute::removeNamespace(owner);
    game::gamerule::removeNamespace(owner);
    game::damage::removeNamespace(owner);

    states::forget(owner);
    energy::forget(owner);
    attach::forget(owner);
    modify::forget(owner);
    events::forget(owner);
    network::forget(owner);
    network::stacks::forget(owner);
    containers::forget(owner);
    fluids::forget(owner);
    structure_templates::forget(owner);
    progress::forget(owner);
    particles::forget(owner);
    accessories::forget(owner);
    blocks::forget(owner);
    deferred::forget(owner);
    data::forget(owner);
    features::forget(owner);
    loot::forget(owner);

    let Some(index) = index
    else
    {
        return;
    };

    entities::removeMod(index);
    commands::forget(index);
    keybinds::forget(index);
    services::forget(index);
    configtasks::forget(index);
    structures::forget(index);
    screens::forget(index);
    events::removeMod(index);
    tiles::forget(owner, index);
    dimensions::forget(owner, index);
    lifecycle::forget(owner, index);
}
