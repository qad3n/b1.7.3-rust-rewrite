use crate::block::Block;
use crate::world::{Chunk, EnumSkyBlock, World};
use common::world::NibbleArray;
use std::collections::HashMap;
use std::rc::Rc;

const FULL: i32 = 15;
const LEVELS: usize = 16;
// above every stored light so a seed clears each lit cell beside it
const SEED: i32 = 16;
const SIDES: [(i32, i32, i32); 6] = [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)];
const SHIFT: i32 = 4;
const EDGE: i32 = 15;
const COLUMNS: usize = 256;
const NEAR: usize = 9;

type Key = (i32, i32);

#[derive(Clone, Copy)]
struct Spot
{
    m_x: i32,
    m_y: i32,
    m_z: i32,
}

// the y range left unsettled in each column of one chunk, empty while low is above high
struct Ranges
{
    m_key: Key,
    m_low: [i16; COLUMNS],
    m_high: [i16; COLUMNS],
}

// the sky light updates a run of block changes asked for, kept back to settle in one pass
#[derive(Default)]
pub struct SkyBatch
{
    m_index: HashMap<Key, usize>,
    m_chunks: Vec<Ranges>,
    m_last: usize,
}

impl SkyBatch
{
    fn ranges(&mut self, key: Key) -> &mut Ranges
    {
        if self.m_chunks.get(self.m_last).is_none_or(|ranges| ranges.m_key != key)
        {
            let next: usize = self.m_chunks.len();
            self.m_last = *self.m_index.entry(key).or_insert(next);

            if self.m_last == next
            {
                self.m_chunks.push(Ranges { m_key: key, m_low: [i16::MAX; COLUMNS], m_high: [i16::MIN; COLUMNS] });
            }
        }

        &mut self.m_chunks[self.m_last]
    }

    fn add(&mut self, minX: i32, minY: i32, minZ: i32, maxX: i32, maxY: i32, maxZ: i32)
    {
        for x in minX..=maxX
        {
            for z in minZ..=maxZ
            {
                let ranges: &mut Ranges = self.ranges((x >> SHIFT, z >> SHIFT));
                let column: usize = ((z & EDGE) << SHIFT | x & EDGE) as usize;

                ranges.m_low[column] = ranges.m_low[column].min(minY as i16);
                ranges.m_high[column] = ranges.m_high[column].max(maxY as i16);
            }
        }
    }
}

struct Slot
{
    m_chunk: Rc<Chunk>,
    m_sky: Rc<NibbleArray>,
    // which of the nine chunks around this one exist, by row from the low corner
    m_near: [bool; NEAR],
    // one more than the sky light a cell held before the settle, zero while untouched
    m_before: Vec<u8>,
    m_touched: Vec<Spot>,
}

struct Grid<'a>
{
    m_world: &'a World,
    m_height: i32,
    m_index: HashMap<Key, Option<usize>>,
    m_slots: Vec<Slot>,
    m_last: Option<(Key, Option<usize>)>,
}

impl<'a> Grid<'a>
{
    fn new(world: &'a World) -> Self
    {
        Self { m_world: world, m_height: world.height(), m_index: HashMap::new(), m_slots: Vec::new(), m_last: None }
    }

    fn load(&mut self, key: Key) -> Option<usize>
    {
        let chunk: Rc<Chunk> = self.m_world.loadedChunk(key.0, key.1).filter(|chunk| !chunk.isEmpty())?;
        let mut near: [bool; NEAR] = [false; NEAR];

        for (index, exists) in near.iter_mut().enumerate()
        {
            let (stepX, stepZ): (i32, i32) = (index as i32 % 3 - 1, index as i32 / 3 - 1);
            *exists = self.m_world.chunkExists(key.0 + stepX, key.1 + stepZ);
        }

        let volume: usize = COLUMNS * chunk.height() as usize;
        let sky: Rc<NibbleArray> = chunk.skylight();
        self.m_slots.push(Slot {
            m_chunk: chunk,
            m_sky: sky,
            m_near: near,
            m_before: vec![0; volume],
            m_touched: Vec::new(),
        });
        Some(self.m_slots.len() - 1)
    }

    // the chunk a cell is in, none where it is not loaded or the cell is outside the world's height
    fn slot(&mut self, spot: Spot) -> Option<usize>
    {
        if spot.m_y < 0 || spot.m_y >= self.m_height
        {
            return None;
        }

        let key: Key = (spot.m_x >> SHIFT, spot.m_z >> SHIFT);
        if let Some((last, slot)) = self.m_last
            && last == key
        {
            return slot;
        }

        let slot: Option<usize> = match self.m_index.get(&key)
        {
            Some(slot) => *slot,
            None =>
            {
                let slot: Option<usize> = self.load(key);
                self.m_index.insert(key, slot);
                slot
            }
        };
        self.m_last = Some((key, slot));
        slot
    }

    fn sky(&self, slot: usize, spot: Spot) -> i32
    {
        self.m_slots[slot].m_sky.getNibble(spot.m_x & EDGE, spot.m_y, spot.m_z & EDGE)
    }

    fn set(&mut self, slot: usize, spot: Spot, light: i32)
    {
        let slot: &mut Slot = &mut self.m_slots[slot];
        let (x, z): (i32, i32) = (spot.m_x & EDGE, spot.m_z & EDGE);
        let cell: usize = slot.m_chunk.index(x, spot.m_y, z) as usize;

        if slot.m_before[cell] == 0
        {
            slot.m_before[cell] = slot.m_sky.getNibble(x, spot.m_y, z) as u8 + 1;
            slot.m_touched.push(spot);
        }

        slot.m_sky.setNibble(x, spot.m_y, z, light);
    }

    fn open(&self, slot: usize, spot: Spot) -> bool
    {
        self.m_slots[slot].m_chunk.canBlockSeeTheSky(spot.m_x & EDGE, spot.m_y, spot.m_z & EDGE)
    }

    // the queue relights a column only while every chunk within a block of it exists
    fn whole(&self, slot: usize, spot: Spot) -> bool
    {
        let near: &[bool; NEAR] = &self.m_slots[slot].m_near;
        let (x, z): (i32, i32) = (spot.m_x & EDGE, spot.m_z & EDGE);
        let reach = |local: i32| (if local == 0 { 0 } else { 1 })..=(if local == EDGE { 2 } else { 1 });

        reach(z).all(|row| reach(x).all(|column| near[row * 3 + column]))
    }

    fn opacity(&self, slot: usize, spot: Spot) -> i32
    {
        let chunk: &Rc<Chunk> = &self.m_slots[slot].m_chunk;
        Block::lightOpacity(chunk.blockAt(chunk.index(spot.m_x & EDGE, spot.m_y, spot.m_z & EDGE))).max(1)
    }

    // a cell the settle may write, one under its column's top in a whole column
    fn free(&mut self, spot: Spot) -> Option<usize>
    {
        let slot: usize = self.slot(spot)?;
        (self.whole(slot, spot) && !self.open(slot, spot)).then_some(slot)
    }

    fn finish(self)
    {
        for slot in &self.m_slots
        {
            let mut changed: bool = false;

            for spot in &slot.m_touched
            {
                let (x, z): (i32, i32) = (spot.m_x & EDGE, spot.m_z & EDGE);
                let before: i32 = slot.m_before[slot.m_chunk.index(x, spot.m_y, z) as usize] as i32 - 1;
                if before == slot.m_sky.getNibble(x, spot.m_y, z)
                {
                    continue;
                }

                changed = true;
                self.m_world.lightChanged(spot.m_x, spot.m_y, spot.m_z);
            }

            if changed
            {
                slot.m_chunk.m_isModified.set(true);
            }
        }
    }
}

fn beside(spot: Spot) -> impl Iterator<Item = Spot>
{
    SIDES.iter().map(move |(x, y, z)| Spot { m_x: spot.m_x + x, m_y: spot.m_y + y, m_z: spot.m_z + z })
}

fn keep(lit: &mut [Vec<Spot>; LEVELS], spot: Spot, light: i32)
{
    if light > 1
    {
        lit[light as usize].push(spot);
    }
}

// every unsettled cell under its column's top goes dark and the open ones are full sources
fn seed(grid: &mut Grid, ranges: &Ranges, cleared: &mut Vec<(Spot, i32)>, lit: &mut [Vec<Spot>; LEVELS])
{
    let top: i32 = grid.m_height - 1;

    for column in 0..COLUMNS
    {
        let (low, high): (i32, i32) = (ranges.m_low[column] as i32, ranges.m_high[column] as i32);
        let x: i32 = ranges.m_key.0 << SHIFT | column as i32 & EDGE;
        let z: i32 = ranges.m_key.1 << SHIFT | column as i32 >> SHIFT;

        for y in low.max(0)..=high.min(top)
        {
            let spot: Spot = Spot { m_x: x, m_y: y, m_z: z };
            let Some(slot) = grid.slot(spot).filter(|slot| grid.whole(*slot, spot))
            else
            {
                break;
            };

            if grid.open(slot, spot)
            {
                grid.set(slot, spot, FULL);
                keep(lit, spot, FULL);
                continue;
            }

            grid.set(slot, spot, 0);
            cleared.push((spot, SEED));
        }
    }
}

// a lit cell beside a cleared one goes dark too when the cleared one could have lit it, else it stays a source
fn clear(grid: &mut Grid, cleared: &mut Vec<(Spot, i32)>, lit: &mut [Vec<Spot>; LEVELS])
{
    while let Some((spot, was)) = cleared.pop()
    {
        for side in beside(spot)
        {
            let Some(slot) = grid.slot(side)
            else
            {
                continue;
            };

            let light: i32 = grid.sky(slot, side);
            if light == 0
            {
                continue;
            }

            if light < was && grid.whole(slot, side) && !grid.open(slot, side)
            {
                grid.set(slot, side, 0);
                cleared.push((side, light));
                continue;
            }

            keep(lit, side, light);
        }
    }
}

// brightest first so each cell is written once with the most light that reaches it
fn spread(grid: &mut Grid, lit: &mut [Vec<Spot>; LEVELS])
{
    for level in (2..LEVELS).rev()
    {
        while let Some(spot) = lit[level].pop()
        {
            let light: i32 = level as i32;
            if grid.slot(spot).is_none_or(|slot| grid.sky(slot, spot) != light)
            {
                continue;
            }

            for side in beside(spot)
            {
                let Some(slot) = grid.free(side)
                else
                {
                    continue;
                };

                let reach: i32 = light - grid.opacity(slot, side);
                if reach <= grid.sky(slot, side)
                {
                    continue;
                }

                grid.set(slot, side, reach);
                keep(lit, side, reach);
            }
        }
    }
}

fn settle(world: &World, batch: &SkyBatch)
{
    let mut grid: Grid = Grid::new(world);
    let mut cleared: Vec<(Spot, i32)> = Vec::new();
    let mut lit: [Vec<Spot>; LEVELS] = Default::default();

    for ranges in &batch.m_chunks
    {
        seed(&mut grid, ranges, &mut cleared, &mut lit);
    }

    clear(&mut grid, &mut cleared, &mut lit);
    spread(&mut grid, &mut lit);
    grid.finish();
}

struct Scope<'a>
{
    m_world: &'a World,
}

impl Drop for Scope<'_>
{
    fn drop(&mut self)
    {
        let Some(batch) = self.m_world.m_skyBatches.update(Vec::pop)
        else
        {
            return;
        };

        if !std::thread::panicking()
        {
            settle(self.m_world, &batch);
            return;
        }

        // a body that threw hands its updates to the queue so the unwind does no heavy work
        for ranges in &batch.m_chunks
        {
            for column in 0..COLUMNS
            {
                let (low, high): (i32, i32) = (ranges.m_low[column] as i32, ranges.m_high[column] as i32);
                if low > high
                {
                    continue;
                }

                let x: i32 = ranges.m_key.0 << SHIFT | column as i32 & EDGE;
                let z: i32 = ranges.m_key.1 << SHIFT | column as i32 >> SHIFT;
                self.m_world.scheduleLightingUpdate(EnumSkyBlock::Sky, x, low, z, x, high, z);
            }
        }
    }
}

impl World
{
    // the queue darkens under a new roof one step an update, so sky light changes made by body are kept back and
    // settled in one pass when it ends; the settled light is what the queue reaches when it runs to its end
    pub fn skyBatch<R>(&self, body: impl FnOnce() -> R) -> R
    {
        if self.worldProvider().m_hasNoSky.get()
        {
            return body();
        }

        self.m_skyBatches.update(|batches| batches.push(SkyBatch::default()));
        let _scope: Scope = Scope { m_world: self };
        body()
    }

    // true when a batch took the update in place of the queue
    pub(crate) fn batched(&self, minX: i32, minY: i32, minZ: i32, maxX: i32, maxY: i32, maxZ: i32) -> bool
    {
        self.m_skyBatches.update(|batches| match batches.last_mut()
        {
            Some(batch) =>
            {
                batch.add(minX, minY, minZ, maxX, maxY, maxZ);
                true
            }

            None => false,
        })
    }
}
