use crate::block::Block;
use crate::world::chunk::High;
use std::cell::RefCell;
use std::rc::Rc;

const BYTE_BITS: usize = 8;
const VANILLA_IDS: usize = 256;

thread_local! {
    // rebuilt whenever the block list changes, mods register and remap blocks after the first chunk loads
    static TABLE: RefCell<Option<(u32, Rc<Vec<bool>>)>> = const { RefCell::new(None) };
}

// air has no block object and always stays, every low byte has a row so an id below 256 never misses the table
fn build() -> Vec<bool> { (0..Block::count().max(VANILLA_IDS) as i32).map(|id| id == 0 || Block::exists(id)).collect() }

fn table() -> Rc<Vec<bool>>
{
    let generation: u32 = Block::generation();

    TABLE.with(|table| {
        let mut table: std::cell::RefMut<Option<(u32, Rc<Vec<bool>>)>> = table.borrow_mut();
        if let Some((built, known)) = table.as_ref()
            && *built == generation
        {
            return Rc::clone(known);
        }

        let known: Rc<Vec<bool>> = Rc::new(build());
        *table = Some((generation, Rc::clone(&known)));
        known
    })
}

pub struct ChunkBlockMap;

impl ChunkBlockMap
{
    // an id is judged whole since its low byte alone names another block
    pub fn fill(blocks: &mut [i8], high: &mut High)
    {
        let known: Rc<Vec<bool>> = table();

        if high.empty()
        {
            for value in blocks.iter_mut().filter(|value| !known[**value as u8 as usize])
            {
                *value = 0;
            }

            return;
        }

        let cells: usize = blocks.len();

        for (index, value) in blocks.iter_mut().enumerate()
        {
            let id: usize = (high.get(index) as usize) << BYTE_BITS | *value as u8 as usize;
            if known.get(id).copied().unwrap_or(false)
            {
                continue;
            }

            *value = 0;
            high.set(index, 0, cells);
        }
    }
}
