pub trait ICommandListener
{
    fn log(&self, message: &str);

    fn getUsername(&self) -> String;

    // a player may register the name console
    fn console(&self) -> bool { false }
}
