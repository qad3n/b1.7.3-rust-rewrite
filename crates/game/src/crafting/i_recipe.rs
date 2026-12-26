use crate::item::ItemStack;
use std::rc::Rc;

pub type Choice = Vec<Rc<ItemStack>>;

// damage -1 takes every damage value
pub fn accepts(choice: &[Rc<ItemStack>], held: &ItemStack) -> bool
{
    choice.iter().any(|wanted| {
        wanted.m_itemID.get() == held.m_itemID.get()
            && (wanted.getItemDamage() == -1 || wanted.getItemDamage() == held.getItemDamage())
    })
}

pub trait CraftingGrid
{
    fn getItem(&self, column: i32, row: i32) -> Option<Rc<ItemStack>>;
}

pub trait IRecipe
{
    fn matches(&self, inventory: &dyn CraftingGrid) -> bool;

    fn getCraftingResult(&self, inventory: &dyn CraftingGrid) -> Rc<ItemStack>;

    fn getRecipeSize(&self) -> i32;

    fn getRecipeOutput(&self) -> Rc<ItemStack>;

    fn instanceOf(&self, name: &str) -> bool;

    // width 0 means shapeless
    fn getRecipeGrid(&self) -> (i32, Vec<Option<Rc<ItemStack>>>);
}
