use super::{fields, inventory};
use crate::entity::Entity;
use crate::entity::entity_player::PlayerFields;
use crate::inventory::InventoryPlayer;
use crate::item::ItemStack;
use crate::world::World;
use std::rc::Rc;

pub fn isUsingItem(this: &Entity) -> bool { fields(this).m_itemInUse.with(Option::is_some) }

pub fn itemInUseDuration(this: &Entity) -> i32
{
    fields(this)
        .m_itemInUse
        .get()
        .map_or(0, |stack| stack.getItem().getMaxItemUseDuration(&stack) - fields(this).m_itemInUseCount.get())
}

pub fn setItemInUse(this: &Entity, stack: &Rc<ItemStack>, ticks: i32)
{
    let player: &PlayerFields = fields(this);

    if ticks <= 0
    {
        clearItemInUse(this);
        return;
    }

    player.m_itemInUse.set(Some(Rc::clone(stack)));
    player.m_itemInUseCount.set(ticks);
}

pub fn clearItemInUse(this: &Entity)
{
    let player: &PlayerFields = fields(this);
    player.m_itemInUse.set(None);
    player.m_itemInUseCount.set(0);
}

pub fn stopUsingItem(this: &Rc<Entity>)
{
    if let Some(stack) = fields(this).m_itemInUse.get()
    {
        let left: i32 = fields(this).m_itemInUseCount.get();
        stack.getItem().onPlayerStoppedUsing(&stack, &this.world(), this, left);
    }

    clearItemInUse(this);
}

pub(crate) fn tick(this: &Rc<Entity>)
{
    let Some(stack) = fields(this).m_itemInUse.get()
    else
    {
        return;
    };

    let held: Option<Rc<ItemStack>> = inventory(this).getCurrentItem();
    if !held.is_some_and(|held| Rc::ptr_eq(&held, &stack))
    {
        clearItemInUse(this);
        return;
    }
    // forge onUsingTick sees the count before the decrement
    let count: i32 = fields(this).m_itemInUseCount.get();
    stack.getItem().onUsingItemTick(&stack, this, count);

    let left: i32 = count - 1;
    fields(this).m_itemInUseCount.set(left);

    if left > 0
    {
        return;
    }

    // multiplayer clients wait for the server slot
    if this.world().m_multiplayerWorld.get()
    {
        clearItemInUse(this);
        return;
    }

    finish(this, &stack);
}

fn finish(this: &Rc<Entity>, stack: &Rc<ItemStack>)
{
    let world: Rc<World> = this.world();
    let size: i32 = stack.m_stackSize.get();
    let result: Option<Rc<ItemStack>> = stack.getItem().onItemUseFinish(stack, &world, this);
    let changed: bool =
        !result.as_ref().is_some_and(|result| Rc::ptr_eq(result, stack) && result.m_stackSize.get() == size);

    if changed
    {
        let player: Rc<InventoryPlayer> = inventory(this);
        let slot: usize = player.m_currentItem.get() as usize;
        let kept: Option<Rc<ItemStack>> = result.filter(|result| result.m_stackSize.get() > 0);
        player.m_mainInventory.borrow_mut()[slot] = kept;
    }

    clearItemInUse(this);
}
