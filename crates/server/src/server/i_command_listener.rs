pub trait ICommandListener
{
    fn log(&self, message: &str);

    fn getUsername(&self) -> String;

    // player may register name console
    fn console(&self) -> bool { false }
}
