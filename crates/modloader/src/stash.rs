use std::cell::RefCell;

pub struct Stash<T>(RefCell<Option<T>>);

impl<T> Stash<T>
{
    pub const fn new() -> Self { Stash(RefCell::new(None)) }

    // never keep server copy
    pub fn keep(&self, own: T) { self.0.borrow_mut().get_or_insert(own); }

    pub fn take(&self) -> Option<T> { self.0.borrow_mut().take() }
}
