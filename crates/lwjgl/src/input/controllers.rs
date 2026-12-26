use crate::LWJGLException;

// joysticks are ignored
pub struct Controllers;

impl Controllers
{
    pub fn create() -> Result<(), LWJGLException> { Ok(()) }

    pub fn getControllerCount() -> i32 { 0 }

    pub fn destroy() {}
}
