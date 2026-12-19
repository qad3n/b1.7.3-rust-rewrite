use crate::block::{BLOCK_IDS, Block};
use std::cell::RefCell;
use std::rc::Rc;

const NIBBLE: u8 = 0xF;
const NIBBLE_BITS: usize = 4;
const BYTE_BITS: usize = 8;

thread_local! {
    // rebuilt whenever the block list changes, mods register and remap blocks after the first chunk loads
    static TABLE: RefCell<Option<(u32, Rc<Vec<bool>>)>> = const { RefCell::new(None) };
}

// air has no block object and always stays
fn build() -> Vec<bool> { (0..BLOCK_IDS as i32).map(|id| id == 0 || Block::exists(id)).collect() }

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
    // a 12-bit id is judged whole since its low byte alone names another block
    pub fn fill(blocks: &mut [i8], add: Option<&mut [u8]>)
    {
        let known: Rc<Vec<bool>> = table();

        let Some(add) = add
        else
        {
            for value in blocks.iter_mut().filter(|value| !known[**value as u8 as usize])
            {
                *value = 0;
            }

            return;
        };

        for (index, value) in blocks.iter_mut().enumerate()
        {
            let shift: usize = (index & 1) * NIBBLE_BITS;
            let high: usize = (add[index >> 1] >> shift & NIBBLE) as usize;
            if known[high << BYTE_BITS | *value as u8 as usize]
            {
                continue;
            }

            *value = 0;
            add[index >> 1] &= !(NIBBLE << shift);
        }
    }
}
