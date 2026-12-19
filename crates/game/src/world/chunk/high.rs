const NIBBLE: i32 = 0xF;
const NIBBLE_BITS: usize = 4;
const BYTE_BITS: i32 = 8;

// the bits of block ids above the low byte, a nibble a cell until the chunk holds an id past 4095
#[derive(Clone, Default, PartialEq)]
pub enum High
{
    #[default]
    Empty,
    Narrow(Vec<u8>),
    Wide(Vec<u16>),
}

impl High
{
    pub fn of(block: i32) -> i32 { block >> BYTE_BITS }

    pub fn empty(&self) -> bool { matches!(self, Self::Empty) }

    pub fn get(&self, index: usize) -> i32
    {
        match self
        {
            Self::Empty => 0,
            Self::Narrow(cells) => (cells[index >> 1] >> shift(index)) as i32 & NIBBLE,
            Self::Wide(cells) => cells[index] as i32,
        }
    }

    // storage appears with the first id past 255 and widens with the first past 4095, cells is the chunk's block count
    pub fn set(&mut self, index: usize, high: i32, cells: usize)
    {
        if high == 0 && self.empty()
        {
            return;
        }

        if high > NIBBLE
        {
            self.widen(cells);
        }
        else if self.empty()
        {
            *self = Self::Narrow(vec![0; cells / 2]);
        }

        match self
        {
            Self::Empty =>
            {}

            Self::Narrow(list) =>
            {
                let slot: &mut u8 = &mut list[index >> 1];
                *slot = (*slot & !((NIBBLE as u8) << shift(index))) | ((high as u8) << shift(index));
            }

            Self::Wide(list) => list[index] = high as u16,
        }
    }

    fn widen(&mut self, cells: usize)
    {
        if matches!(self, Self::Wide(_))
        {
            return;
        }

        let wide: Vec<u16> = (0..cells).map(|index| self.get(index) as u16).collect();
        *self = Self::Wide(wide);
    }
}

// two cells share a byte, the even index in the low nibble as NibbleArray stores them
fn shift(index: usize) -> usize { (index & 1) * NIBBLE_BITS }
