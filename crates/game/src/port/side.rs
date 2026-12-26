use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side
{
    Client,
    Server,
}

static SIDE: OnceLock<Side> = OnceLock::new();

// call once before any game code runs
pub fn setSide(side: Side)
{
    if SIDE.set(side).is_err() && SIDE.get() != Some(&side)
    {
        panic!("the side was already set to {:?}", SIDE.get());
    }
}

pub fn side() -> Side { *SIDE.get().expect("the binary sets the side before game code runs") }
