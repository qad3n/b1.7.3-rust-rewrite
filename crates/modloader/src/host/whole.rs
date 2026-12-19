use super::context;
use game::container::{Container, slot_crafting};
use game::entity::{Entity, entity_item, entity_player};
use game::inventory::IInventory;
use game::item::ItemStack;
use game::tileentity::TileEntity;
use mod_protocol::Identifier;
use mod_protocol::abi::{StackRef, WholeStack};
use std::rc::Rc;

// where a stack sits, read and written as the stack itself so its components travel with it
pub(crate) enum Place
{
    Slot(Rc<dyn IInventory>, i32),
    Cursor(Rc<Entity>),
    Item(Rc<Entity>),
    Hooked,
}

impl Place
{
    pub(crate) fn at(at: StackRef) -> Result<Self, String>
    {
        let place: Self = match at
        {
            StackRef::Held { player } =>
            {
                let inventory: Rc<game::inventory::InventoryPlayer> =
                    entity_player::inventory(&*super::world::player(player)?);
                let current: i32 = inventory.m_currentItem.get();
                Self::Slot(inventory, current)
            }

            StackRef::Inventory { player, slot } =>
            {
                Self::Slot(entity_player::inventory(&*super::world::player(player)?), slot)
            }

            StackRef::Tile { world, pos, slot } =>
            {
                let tile: Rc<TileEntity> = super::world::inventoryTile(world, pos)?;
                Self::Slot(tile, slot)
            }

            StackRef::Hooked => Self::Hooked,
            StackRef::Cursor { player } => Self::Cursor(super::world::player(player)?),
            StackRef::Entity { world, id, slot } => Self::Slot(crate::tech::entityInventory(world, id)?, slot),
            StackRef::Item { world, id } => Self::Item(droppedItem(world, id)?),
            StackRef::Grid { player, slot } => Self::Slot(
                grid(&*super::world::player(player)?)
                    .ok_or_else(|| "the open window has no crafting grid".to_owned())?,
                slot,
            ),
        };

        if let Self::Slot(inventory, slot) = &place
            && !(0..inventory.getSizeInventory()).contains(slot)
        {
            return Err(format!("{at:?} names no slot"));
        }

        Ok(place)
    }

    pub(crate) fn get(&self) -> Option<Rc<ItemStack>>
    {
        match self
        {
            Self::Slot(inventory, slot) => inventory.getStackInSlot(*slot),
            Self::Cursor(player) => entity_player::inventory(player).getItemStack(),
            Self::Item(item) => entity_item::fields(item).m_item.get(),
            Self::Hooked => crate::behavior::hooked(),
        }
    }

    fn set(&self, stack: Option<Rc<ItemStack>>) -> Result<(), String>
    {
        match self
        {
            Self::Slot(inventory, slot) => inventory.setInventorySlotContents(*slot, stack),

            Self::Cursor(player) =>
            {
                entity_player::inventory(player).setItemStack(stack);
                crate::netplay::syncCursor(player);
            }

            Self::Item(item) => match stack
            {
                Some(stack) => entity_item::fields(item).m_item.set(Some(stack)),
                None => item.setEntityDead(),
            },

            Self::Hooked => return Err("the hooked stack is read only".to_owned()),
        }
        Ok(())
    }

    fn limit(&self, stack: &ItemStack) -> i32
    {
        match self
        {
            Self::Slot(inventory, _) => stack.getMaxStackSize().min(inventory.getInventoryStackLimit()),
            Self::Cursor(_) | Self::Item(_) | Self::Hooked => stack.getMaxStackSize(),
        }
    }

    fn writable(&self) -> Result<(), String>
    {
        match self
        {
            Self::Hooked => Err("the hooked stack is read only".to_owned()),
            _ => Ok(()),
        }
    }
}

// the crafting grid the result slot of a player's open window takes from
pub(crate) fn grid(player: &Entity) -> Option<Rc<dyn IInventory>>
{
    let open: Rc<Container> = entity_player::fields(player).m_craftingInventory.get()?;
    (0..open.m_slots.size()).find_map(|index| slot_crafting::grid(&open.m_slots.get(index)))
}

pub(crate) fn toWhole(stack: &ItemStack, count: i32) -> Result<WholeStack, String>
{
    let id: i32 = stack.m_itemID.get();
    let item: Identifier =
        crate::registry::with(|registries| registries.m_items.byNumeric(id).map(|row| row.m_id.clone()))
            .ok_or_else(|| format!("item {id} has no name"))?;
    Ok(WholeStack { item, count, damage: stack.getItemDamage(), components: stack.m_components.borrow().clone() })
}

pub(crate) fn fromWhole(whole: &WholeStack) -> Result<Rc<ItemStack>, String>
{
    if whole.count <= 0
    {
        return Err(format!("cannot make a stack of {} {}", whole.count, whole.item));
    }

    let stack: Rc<ItemStack> =
        ItemStack::withDamage(crate::content::recipes::itemId(&whole.item)?, whole.count, whole.damage);
    stack.m_components.borrow_mut().clone_from(&whole.components);
    Ok(stack)
}

pub(crate) fn take(at: StackRef, count: i32, simulate: bool) -> Result<Option<WholeStack>, String>
{
    let place: Place = Place::at(at)?;
    if !simulate
    {
        place.writable()?;
    }

    let Some(stack) = place.get()
    else
    {
        return Ok(None);
    };

    let taken: i32 = count.min(stack.m_stackSize.get());
    if taken <= 0
    {
        return Ok(None);
    }

    let whole: WholeStack = toWhole(&stack, taken)?;
    if !simulate
    {
        shrink(&place, &stack, taken)?;
    }
    Ok(Some(whole))
}

// answers what did not fit
pub(crate) fn put(at: StackRef, whole: &WholeStack, simulate: bool) -> Result<i32, String>
{
    let place: Place = Place::at(at)?;
    place.writable()?;

    let incoming: Rc<ItemStack> = fromWhole(whole)?;
    let current: Option<Rc<ItemStack>> = place.get();
    let room: i32 = match &current
    {
        None => place.limit(&incoming),
        Some(current) if current.isItemEqual(&incoming) => place.limit(current) - current.m_stackSize.get(),
        Some(_) => 0,
    };

    let moved: i32 = whole.count.min(room.max(0));
    if moved <= 0 || simulate
    {
        return Ok(whole.count - moved);
    }

    match current
    {
        Some(current) =>
        {
            current.m_stackSize.set(current.m_stackSize.get() + moved);
            place.set(Some(current))?;
        }

        None =>
        {
            incoming.m_stackSize.set(moved);
            place.set(Some(incoming))?;
        }
    }
    Ok(whole.count - moved)
}

// answers how many moved, only what the target takes leaves the source
pub(crate) fn moveStack(from: StackRef, to: StackRef, count: i32) -> Result<i32, String>
{
    let Some(offered) = take(from, count, true)?
    else
    {
        return Ok(0);
    };

    let fits: i32 = offered.count - put(to, &offered, true)?;
    if fits <= 0
    {
        return Ok(0);
    }

    let Some(taken) = take(from, fits, false)?
    else
    {
        return Ok(0);
    };

    let left: i32 = put(to, &taken, false)?;
    if left > 0
    {
        // a target that takes less than its simulation said sends the rest back
        let back: WholeStack = WholeStack { count: left, ..taken.clone() };
        put(from, &back, false)?;
    }
    Ok(taken.count - left)
}

pub(crate) fn give(player: &Rc<Entity>, stack: &Rc<ItemStack>)
{
    entity_player::inventory(player).addItemStackToInventory(stack);

    // a partial fit leaves the rest in the stack
    if stack.m_stackSize.get() > 0
    {
        entity_player::dropPlayerItem(player, Some(Rc::clone(stack)));
    }
}

fn shrink(place: &Place, stack: &Rc<ItemStack>, taken: i32) -> Result<(), String>
{
    let left: i32 = stack.m_stackSize.get() - taken;
    if left <= 0
    {
        return place.set(None);
    }

    stack.m_stackSize.set(left);
    place.set(Some(Rc::clone(stack)))
}

fn droppedItem(world: i32, id: i32) -> Result<Rc<Entity>, String>
{
    let entity: Rc<Entity> =
        context::entityIn(world, id).ok_or_else(|| format!("no entity {id} in dimension {world}"))?;
    let dropped: bool = entity.m_ext.asAny().downcast_ref::<entity_item::ItemFields>().is_some();
    if !dropped || entity.m_isDead.get()
    {
        return Err(format!("entity {id} is no dropped item"));
    }

    Ok(entity)
}
