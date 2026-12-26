use super::items::{materialOf, toolOf};
use game::block::Block;
use game::item::{Item, ItemStack};
use game::tags::Tag;
use mod_protocol::spec::{ToolClass, ToolSpec};
use std::rc::Rc;

const MINEABLE: [(ToolClass, Tag); 3] = [
    (ToolClass::Pickaxe, Tag::MineablePickaxe),
    (ToolClass::Axe, Tag::MineableAxe),
    (ToolClass::Shovel, Tag::MineableShovel),
];

// vanilla tools answer tagged blocks themselves
fn taggedSpeed(block: &Rc<Block>, stack: &Rc<ItemStack>) -> Option<f32>
{
    let item: Rc<Item> = stack.getItem();
    let (class, _) = toolOf(&item)?;
    let (_, tag) = MINEABLE.iter().find(|(row, _)| *row == class)?;
    if !game::tags::has(*tag, block.m_blockID)
    {
        return None;
    }

    super::itemData(item.m_shiftedIndex).and_then(|data| data.m_tool.as_ref().map(|tool| tool.speed))
}

pub fn toolClass(block: &Rc<Block>) -> Option<ToolClass>
{
    if let Some(tool) = toolFor(block)
    {
        return Some(tool.class);
    }

    MINEABLE.iter().find(|(_, tag)| game::tags::has(*tag, block.m_blockID)).map(|(class, _)| *class)
}

fn toolFor(block: &Rc<Block>) -> Option<ToolSpec>
{
    crate::modify::tool(block.m_blockID).or_else(|| super::blockData(block.m_blockID)?.m_tool.clone())
}

// gates only materials that need a tool
pub fn canHarvest(block: &Rc<Block>, stack: Option<&Rc<ItemStack>>) -> Option<bool>
{
    if block.m_blockMaterial.getIsHarvestable()
    {
        return None;
    }

    let tool: ToolSpec = toolFor(block)?;
    let held: Option<(ToolClass, i32)> = stack.and_then(|stack| toolOf(&stack.getItem()));
    Some(held.is_some_and(|(class, level)| class == tool.class && level >= tool.level))
}

pub fn strVsBlock(block: &Rc<Block>, stack: Option<&Rc<ItemStack>>) -> Option<f32>
{
    let Some(tool) = toolFor(block)
    else
    {
        return taggedSpeed(block, stack?);
    };
    let stack: &Rc<ItemStack> = stack?;
    let item: Rc<game::item::Item> = stack.getItem();
    let (class, _) = toolOf(&item)?;
    if class != tool.class
    {
        return None;
    }
    if let Some(modTool) = super::itemData(item.m_shiftedIndex).and_then(|data| data.m_tool.clone())
    {
        return Some(modTool.speed);
    }

    toolSpeed(&item)
}

fn toolSpeed(item: &Item) -> Option<f32> { materialOf(item).map(|material| material.getEfficiencyOnProperMaterial()) }
