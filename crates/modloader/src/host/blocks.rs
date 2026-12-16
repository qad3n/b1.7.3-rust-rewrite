use game::world::World;
use mod_protocol::abi::{BLOCKS_LIMIT, BlockPos};

// a state is id * 16 + meta
const META_BITS: u32 = 4;

// a box, x fastest then z then y, read cell by cell as GetBlock and GetMeta read so an unloaded chunk loads
pub(crate) fn read(world: &World, min: BlockPos, max: BlockPos) -> Result<Vec<u32>, String>
{
    let low: BlockPos = BlockPos::new(min.x.min(max.x), min.y.min(max.y), min.z.min(max.z));
    let high: BlockPos = BlockPos::new(min.x.max(max.x), min.y.max(max.y), min.z.max(max.z));
    let cells: i64 = span(low.x, high.x) * span(low.y, high.y) * span(low.z, high.z);
    check(cells)?;

    let mut states: Vec<u32> = Vec::with_capacity(cells as usize);
    for y in low.y..=high.y
    {
        for z in low.z..=high.z
        {
            for x in low.x..=high.x
            {
                states.push(state(world, x, y, z));
            }
        }
    }
    Ok(states)
}

pub(crate) fn readAt(world: &World, positions: &[BlockPos]) -> Result<Vec<u32>, String>
{
    check(positions.len() as i64)?;
    Ok(positions.iter().map(|pos| state(world, pos.x, pos.y, pos.z)).collect())
}

fn span(from: i32, to: i32) -> i64 { i64::from(to) - i64::from(from) + 1 }

fn check(cells: i64) -> Result<(), String>
{
    if cells > BLOCKS_LIMIT as i64
    {
        return Err(format!("a read of {cells} cells is past the limit of {BLOCKS_LIMIT} a call"));
    }

    Ok(())
}

fn state(world: &World, x: i32, y: i32, z: i32) -> u32
{
    let id: u32 = world.getBlockId(x, y, z) as u32;
    let meta: u32 = world.getBlockMetadata(x, y, z) as u32;
    id << META_BITS | meta
}
