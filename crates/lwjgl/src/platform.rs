use crate::LWJGLException;
use jvm::{debug, info};
use sdl2::{EventPump, Sdl, VideoSubsystem};
use std::cell::{RefCell, RefMut};

// compositor rules and desktop files match this
const APP_ID: &str = "beta173";

const HINTS: &[Hint] = &[
    Hint { m_name: "SDL_APP_ID", m_value: APP_ID },
    Hint { m_name: "SDL_VIDEO_X11_WMCLASS", m_value: APP_ID },
    Hint { m_name: "SDL_VIDEO_WAYLAND_WMCLASS", m_value: APP_ID },
    // window points like on other desktops
    Hint { m_name: "SDL_WINDOWS_DPI_SCALING", m_value: "1" },
    Hint { m_name: "SDL_VIDEO_MINIMIZE_ON_FOCUS_LOSS", m_value: "0" },
];

// sdl2 and sdl3 spell the hint differently
const DRIVER_HINTS: [&str; 2] = ["SDL_VIDEODRIVER", "SDL_VIDEO_DRIVER"];
const WAYLAND_DRIVERS: &str = "wayland,x11";

struct Hint
{
    m_name: &'static str,
    m_value: &'static str,
}

// main thread only
pub(crate) struct Platform
{
    pub m_sdl: Sdl,
    pub m_video: VideoSubsystem,
    pub m_events: EventPump,
}

thread_local! {
    static PLATFORM: RefCell<Option<Platform>> = const { RefCell::new(None) };
}

fn hint(name: &str, value: &str)
{
    if !sdl2::hint::set(name, value)
    {
        debug!("SDL hint {name} left to the environment");
    }
}

fn preferWayland()
{
    if std::env::var_os("WAYLAND_DISPLAY").is_none()
    {
        return;
    }

    for name in DRIVER_HINTS
    {
        hint(name, WAYLAND_DRIVERS);
    }
}

fn start() -> Result<Platform, LWJGLException>
{
    for row in HINTS
    {
        hint(row.m_name, row.m_value);
    }

    preferWayland();

    let sdl: Sdl = sdl2::init().map_err(LWJGLException::new)?;
    let video: VideoSubsystem = sdl.video().map_err(LWJGLException::new)?;
    info!("Video driver {}", video.current_video_driver());

    let events: EventPump = sdl.event_pump().map_err(LWJGLException::new)?;
    Ok(Platform { m_sdl: sdl, m_video: video, m_events: events })
}

pub(crate) fn with<R>(body: impl FnOnce(&mut Platform) -> R) -> Result<R, LWJGLException>
{
    PLATFORM.with(|platform| {
        let mut platform: RefMut<Option<Platform>> = platform.borrow_mut();
        if platform.is_none()
        {
            *platform = Some(start()?);
        }

        Ok(body(platform.as_mut().expect("platform started above")))
    })
}
