mod kinds;
mod report;
mod tables;

pub use kinds::{addClientName, byFolder, singular};
use mod_protocol::Identifier;
pub use report::report;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
pub use tables::{
    BiomeEntry, BlockEntry, DimensionEntry, EntityEntry, ItemEntry, PacketEntry, RecipeEntry, Registries, SYNCED_ORDER,
    TileEntityEntry,
};

#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum RegistryError
{
    #[error("{0} registry is frozen, {1} was registered too late")]
    Frozen(&'static str, Identifier),
    #[error("{0} is already registered in the {1} registry by {2}")]
    Duplicate(Identifier, &'static str, String),
    #[error("{0} is not in the {1} registry")]
    Missing(Identifier, &'static str),
    #[error("{0} in the {1} registry was already replaced by {2}, {3} cannot replace it again")]
    DoubleReplace(Identifier, &'static str, String, String),
}

pub const UNASSIGNED: i32 = -1;

pub struct Row<T>
{
    pub m_id: Identifier,
    pub m_numeric: i32,
    pub m_owner: String,
    pub m_replacedBy: Option<String>,
    pub m_value: T,
}

pub struct Registry<T>
{
    m_name: &'static str,
    m_rows: Vec<Row<T>>,
    m_byId: HashMap<Identifier, usize>,
    m_byNumeric: HashMap<i32, usize>,
    m_frozen: bool,
    // the values replace overwrote, given back when the replacing mod fails while loading
    m_originals: Vec<(Identifier, T)>,
    // the rows the last freeze numbered, unnumbered again when a freeze has to start over
    m_fresh: Vec<Identifier>,
}

impl<T> Registry<T>
{
    pub fn new(name: &'static str) -> Self
    {
        Self {
            m_name: name,
            m_rows: Vec::new(),
            m_byId: HashMap::new(),
            m_byNumeric: HashMap::new(),
            m_frozen: false,
            m_originals: Vec::new(),
            m_fresh: Vec::new(),
        }
    }

    pub fn name(&self) -> &'static str { self.m_name }

    pub fn seed(&mut self, id: Identifier, numeric: i32, value: T)
    {
        let owner: String = id.namespace().to_owned();
        self.insert(Row { m_id: id, m_numeric: numeric, m_owner: owner, m_replacedBy: None, m_value: value });
    }

    fn insert(&mut self, row: Row<T>)
    {
        let index: usize = self.m_rows.len();
        self.m_byId.insert(row.m_id.clone(), index);

        if row.m_numeric != UNASSIGNED
        {
            self.m_byNumeric.insert(row.m_numeric, index);
        }

        self.m_rows.push(row);
    }

    pub fn register(&mut self, id: Identifier, owner: &str, value: T) -> Result<(), RegistryError>
    {
        if self.m_frozen
        {
            return Err(RegistryError::Frozen(self.m_name, id));
        }
        if let Some(existing) = self.get(&id)
        {
            return Err(RegistryError::Duplicate(id, self.m_name, existing.m_owner.clone()));
        }

        self.insert(Row {
            m_id: id,
            m_numeric: UNASSIGNED,
            m_owner: owner.to_owned(),
            m_replacedBy: None,
            m_value: value,
        });

        Ok(())
    }

    // one mod may replace an entry it does not own, a second replacement is a load error naming both
    pub fn replace(&mut self, id: &Identifier, owner: &str, value: T) -> Result<(), RegistryError>
    {
        if self.m_frozen
        {
            return Err(RegistryError::Frozen(self.m_name, id.clone()));
        }
        let name: &'static str = self.m_name;
        let row: &mut Row<T> = self.getMut(id).ok_or_else(|| RegistryError::Missing(id.clone(), name))?;
        if let Some(previous) = &row.m_replacedBy
        {
            return Err(RegistryError::DoubleReplace(id.clone(), name, previous.clone(), owner.to_owned()));
        }

        row.m_replacedBy = Some(owner.to_owned());
        let original: T = std::mem::replace(&mut row.m_value, value);
        self.m_originals.push((id.clone(), original));
        Ok(())
    }

    // drops the rows a mod added and gives back the ones it replaced, only before freeze
    pub fn rollback(&mut self, owner: &str)
    {
        for row in self.m_rows.iter_mut().filter(|row| row.m_replacedBy.as_deref() == Some(owner))
        {
            if let Some(index) = self.m_originals.iter().position(|(id, _)| *id == row.m_id)
            {
                row.m_value = self.m_originals.swap_remove(index).1;
            }

            row.m_replacedBy = None;
        }

        self.m_rows.retain(|row| row.m_owner != owner);
        self.m_byId = self.m_rows.iter().enumerate().map(|(index, row)| (row.m_id.clone(), index)).collect();
        self.m_byNumeric = self
            .m_rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.m_numeric != UNASSIGNED)
            .map(|(index, row)| (row.m_numeric, index))
            .collect();
    }

    pub fn get(&self, id: &Identifier) -> Option<&Row<T>> { self.m_byId.get(id).map(|index| &self.m_rows[*index]) }

    pub fn getMut(&mut self, id: &Identifier) -> Option<&mut Row<T>>
    {
        self.m_byId.get(id).map(|index| &mut self.m_rows[*index])
    }

    pub fn byNumeric(&self, numeric: i32) -> Option<&Row<T>>
    {
        self.m_byNumeric.get(&numeric).map(|index| &self.m_rows[*index])
    }

    pub fn numeric(&self, id: &Identifier) -> Option<i32>
    {
        self.get(id).map(|row| row.m_numeric).filter(|numeric| *numeric != UNASSIGNED)
    }

    pub fn rows(&self) -> impl Iterator<Item = &Row<T>> { self.m_rows.iter() }

    pub fn rowCount(&self) -> usize { self.m_rows.len() }

    pub fn isFrozen(&self) -> bool { self.m_frozen }

    pub fn modded(&self) -> impl Iterator<Item = &Row<T>> { self.m_rows.iter().filter(|row| !row.m_id.isVanilla()) }

    // fresh numeric ids go to unassigned rows in sorted identifier order so load order never changes them
    // the rows left without an id sort last and are returned so their owners can be failed
    pub fn freeze(
        &mut self,
        mut allocate: impl FnMut(&Identifier, &dyn Fn(i32) -> bool) -> Option<i32>,
    ) -> Vec<Identifier>
    {
        let mut pending: Vec<usize> =
            (0..self.m_rows.len()).filter(|index| self.m_rows[*index].m_numeric == UNASSIGNED).collect();
        pending.sort_by(|left, right| self.m_rows[*left].m_id.cmp(&self.m_rows[*right].m_id));

        let mut unplaced: Vec<Identifier> = Vec::new();
        for index in pending
        {
            let taken: &HashMap<i32, usize> = &self.m_byNumeric;
            let Some(numeric) = allocate(&self.m_rows[index].m_id, &|candidate| taken.contains_key(&candidate))
            else
            {
                unplaced.push(self.m_rows[index].m_id.clone());
                continue;
            };

            self.m_rows[index].m_numeric = numeric;
            self.m_byNumeric.insert(numeric, index);
            self.m_fresh.push(self.m_rows[index].m_id.clone());
        }

        self.m_frozen = true;
        unplaced
    }

    // undoes the last freeze so it can run again once the rows that did not fit are gone
    pub fn thaw(&mut self)
    {
        for id in std::mem::take(&mut self.m_fresh)
        {
            if let Some(index) = self.m_byId.get(&id).copied()
            {
                self.m_byNumeric.remove(&self.m_rows[index].m_numeric);
                self.m_rows[index].m_numeric = UNASSIGNED;
            }
        }

        self.m_frozen = false;
    }

    // rows without numbers only need the registry closed
    pub fn close(&mut self) { self.m_frozen = true; }

    pub fn snapshot(&self) -> BTreeMap<Identifier, i32>
    {
        self.m_rows
            .iter()
            .filter(|row| row.m_numeric != UNASSIGNED)
            .map(|row| (row.m_id.clone(), row.m_numeric))
            .collect()
    }

    // applies a saved or received id map to modded rows, rows the map lacks keep their ids when free
    pub fn remap(&mut self, map: &BTreeMap<Identifier, i32>) -> Vec<(Identifier, i32, i32)>
    {
        let mut changes: Vec<(Identifier, i32, i32)> = Vec::new();

        for row in self.m_rows.iter_mut().filter(|row| !row.m_id.isVanilla())
        {
            if let Some(numeric) = map.get(&row.m_id)
                && *numeric != row.m_numeric
            {
                changes.push((row.m_id.clone(), row.m_numeric, *numeric));
                row.m_numeric = *numeric;
            }
        }

        self.m_byNumeric = self
            .m_rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.m_numeric != UNASSIGNED)
            .map(|(index, row)| (row.m_numeric, index))
            .collect();
        changes
    }
}

// type-erased access so bookkeeping can walk every synced registry from one list
pub trait SyncedRegistry
{
    fn name(&self) -> &'static str;
    fn snapshot(&self) -> BTreeMap<Identifier, i32>;
    fn contains(&self, id: &Identifier) -> bool;
    fn ownsAny(&self, owner: &str) -> bool;
    fn reassign(&mut self, saved: &BTreeMap<Identifier, i32>, reserved: &BTreeSet<i32>, limit: i32) -> Vec<Identifier>;
}

impl<T> SyncedRegistry for Registry<T>
{
    fn name(&self) -> &'static str { self.m_name }

    fn snapshot(&self) -> BTreeMap<Identifier, i32> { Self::snapshot(self) }

    fn contains(&self, id: &Identifier) -> bool { self.get(id).is_some() }

    fn ownsAny(&self, owner: &str) -> bool { self.modded().any(|row| row.m_owner == owner) }

    // saved ids win, modded rows whose id a saved row reserves move to the lowest free ids below limit
    // a row with no free id left stays unassigned and is returned so it is reported and never built
    fn reassign(&mut self, saved: &BTreeMap<Identifier, i32>, reserved: &BTreeSet<i32>, limit: i32) -> Vec<Identifier>
    {
        let free: Vec<(Identifier, i32)> = self
            .modded()
            .filter(|row| !saved.contains_key(&row.m_id))
            .filter(|row| reserved.contains(&row.m_numeric))
            .map(|row| (row.m_id.clone(), row.m_numeric))
            .collect();
        let mut map: BTreeMap<Identifier, i32> = saved.clone();
        let moved: BTreeSet<&Identifier> = free.iter().map(|(id, _)| id).collect();
        let used: BTreeSet<i32> = self
            .rows()
            .filter(|row| !moved.contains(&row.m_id))
            .map(|row| row.m_numeric)
            .chain(reserved.iter().copied())
            .collect();
        let mut next: i32 = free.iter().map(|(_, numeric)| *numeric).min().unwrap_or(0);
        let mut unplaced: Vec<Identifier> = Vec::new();

        for (id, _) in free
        {
            while used.contains(&next)
            {
                next += 1;
            }

            if next >= limit
            {
                map.insert(id.clone(), UNASSIGNED);
                unplaced.push(id);
                continue;
            }

            map.insert(id, next);
            next += 1;
        }

        self.remap(&map);
        unplaced
    }
}

thread_local! {
    static REGISTRIES: RefCell<Option<Registries>> = const { RefCell::new(None) };
}

// claims a mod entry of a named registry, the one duplicate and freeze check every such registry shares
pub fn claim(kind: mod_protocol::abi::RegistryKind, id: &Identifier) -> Result<(), String>
{
    with(|registries| registries.claim(kind, id))
}

// vanilla rows are seeded on first use so a game without mods touches nothing early
pub fn with<R>(body: impl FnOnce(&mut Registries) -> R) -> R
{
    REGISTRIES.with(|cell| {
        let mut slot: std::cell::RefMut<'_, Option<Registries>> = cell.borrow_mut();
        let registries: &mut Registries = slot.get_or_insert_with(Registries::seeded);
        body(registries)
    })
}
