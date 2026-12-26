use crate::host::context::restack;
use crate::host::whole::{fromWhole, toWhole};
use game::entity::{Entity, entity_player};
use game::inventory::InventoryPlayer;
use game::item::ItemStack;
use mod_protocol::Identifier;
use mod_protocol::abi::{RegistryKind, StackData, WholeStack, Worn};
use mod_protocol::spec::AccessorySlotSpec;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::rc::Rc;

// loader namespace is reserved
const OWNER: &str = "loader:accessories";
// whole stacks from api 2.6 on
const WHOLE_OWNER: &str = "loader:accessories_whole";

struct Slot
{
    m_id: Identifier,
    m_spec: AccessorySlotSpec,
}

// rows from before api 2.6 by name
#[derive(Serialize, Deserialize, Clone)]
struct Saved
{
    m_slot: Identifier,
    m_item: Identifier,
    m_count: i32,
    m_damage: i32,
}

#[derive(Serialize, Deserialize, Clone)]
struct Kept
{
    m_slot: Identifier,
    m_whole: WholeStack,
}

thread_local! {
    static SLOTS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
}

pub fn register(id: Identifier, spec: AccessorySlotSpec) -> Result<(), String>
{
    crate::registry::claim(RegistryKind::AccessorySlot, &id)?;
    SLOTS.with(|slots| slots.borrow_mut().push(Slot { m_id: id, m_spec: spec }));
    Ok(())
}

fn load(entity: &Entity) -> Vec<Kept>
{
    let bytes: Vec<u8> = crate::entities::synced(entity, WHOLE_OWNER);
    if !bytes.is_empty()
    {
        return decode::<Kept>(entity, &bytes).into_iter().map(renamed).collect();
    }

    let old: Vec<u8> = crate::entities::synced(entity, OWNER);
    decode::<Saved>(entity, &old).into_iter().map(Kept::from).map(renamed).collect()
}

fn decode<T: DeserializeOwned>(entity: &Entity, bytes: &[u8]) -> Vec<T>
{
    if bytes.is_empty()
    {
        return Vec::new();
    }

    mod_protocol::wire::decode(bytes).unwrap_or_else(|error| {
        crate::log::warn(
            crate::log::LOADER,
            &format!("accessories of entity {} unreadable: {error}", entity.m_entityId.get()),
        );
        Vec::new()
    })
}

impl From<Saved> for Kept
{
    fn from(saved: Saved) -> Self
    {
        let whole: WholeStack = WholeStack {
            item: saved.m_item,
            count: saved.m_count,
            damage: saved.m_damage,
            components: Default::default(),
        };
        Self { m_slot: saved.m_slot, m_whole: whole }
    }
}

fn renamed(kept: Kept) -> Kept
{
    let whole: WholeStack = WholeStack { item: crate::remap::rename(&kept.m_whole.item), ..kept.m_whole };
    Kept { m_slot: crate::remap::rename(&kept.m_slot), m_whole: whole }
}

// unknown slots keep their item
fn store(entity: &Rc<Entity>, kept: &[Kept])
{
    crate::entities::publishSynced(entity, WHOLE_OWNER, mod_protocol::wire::encode(&kept));

    // old rows go once the new ones exist
    if !crate::entities::synced(entity, OWNER).is_empty()
    {
        crate::entities::publishSynced(entity, OWNER, Vec::new());
    }
}

pub fn worn(entity: &Entity) -> Vec<Worn>
{
    let kept: Vec<Kept> = load(entity);
    SLOTS.with(|slots| {
        crate::registry::with(|registries| {
            slots
                .borrow()
                .iter()
                .map(|slot| {
                    let stack: Option<StackData> = kept.iter().find(|row| row.m_slot == slot.m_id).and_then(|row| {
                        let id: i32 = registries.itemId(&row.m_whole.item)?;
                        Some(StackData { id, count: row.m_whole.count, damage: row.m_whole.damage })
                    });
                    Worn { slot: slot.m_id.clone(), icon: slot.m_spec.icon.clone(), stack }
                })
                .collect()
        })
    })
}

pub fn wornWhole(entity: &Entity, slot: &Identifier) -> Result<Option<WholeStack>, String>
{
    known(slot)?;
    Ok(load(entity).into_iter().find(|row| row.m_slot == *slot).map(|row| row.m_whole))
}

fn known(slot: &Identifier) -> Result<(), String>
{
    if !SLOTS.with(|slots| slots.borrow().iter().any(|row| row.m_id == *slot))
    {
        return Err(format!("no accessory slot {slot}"));
    }

    Ok(())
}

fn accepts(slot: &Identifier, whole: &WholeStack) -> Result<(), String>
{
    let tag: Identifier = SLOTS
        .with(|slots| slots.borrow().iter().find(|row| row.m_id == *slot).map(|row| row.m_spec.tag.clone()))
        .ok_or_else(|| format!("no accessory slot {slot}"))?;

    if whole.count != 1 || !crate::content::tags::contains(RegistryKind::Item, &tag, &whole.item)
    {
        return Err(format!("accessory slot {slot} does not take {} of {}", whole.count, whole.item));
    }

    Ok(())
}

// same item changes in place and keeps components
pub fn set(entity: &Rc<Entity>, slot: &Identifier, stack: Option<&StackData>) -> Result<(), String>
{
    let Some(data) = stack
    else
    {
        return setWhole(entity, slot, None);
    };

    let current: Option<Rc<ItemStack>> = wornWhole(entity, slot)?.and_then(|whole| fromWhole(&whole).ok());
    let stack: Rc<ItemStack> = restack(current, Some(data)).ok_or("cannot wear an empty or unknown stack")?;
    setWhole(entity, slot, Some(toWhole(&stack, stack.m_stackSize.get())?))
}

pub fn setWhole(entity: &Rc<Entity>, slot: &Identifier, whole: Option<WholeStack>) -> Result<(), String>
{
    match &whole
    {
        Some(whole) => accepts(slot, whole)?,
        None => known(slot)?,
    }

    let mut kept: Vec<Kept> = load(entity);
    kept.retain(|row| row.m_slot != *slot);

    if let Some(whole) = whole
    {
        kept.push(Kept { m_slot: slot.clone(), m_whole: whole });
    }

    store(entity, &kept);
    Ok(())
}

pub fn swap(player: &Rc<Entity>, slot: &Identifier) -> Result<bool, String>
{
    let inventory: Rc<InventoryPlayer> = entity_player::inventory(player);
    let cursor: Option<WholeStack> =
        inventory.getItemStack().map(|stack| toWhole(&stack, stack.m_stackSize.get())).transpose()?;
    if let Some(whole) = &cursor
        && accepts(slot, whole).is_err()
    {
        return Ok(false);
    }

    // must come before anything moves
    let taken: Option<Rc<ItemStack>> = wornWhole(player, slot)?.map(|whole| fromWhole(&whole)).transpose()?;
    setWhole(player, slot, cursor)?;
    inventory.setItemStack(taken);
    crate::netplay::syncCursor(player);
    Ok(true)
}

pub(crate) fn forget(owner: &str)
{
    SLOTS.with(|slots| slots.borrow_mut().retain(|slot| slot.m_id.namespace() != owner));
}
