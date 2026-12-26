use jvm::warning;

const VERSION: &str = "2.4.2";

const OPENERS: &[Opener] =
    &[Opener { m_os: "windows", m_command: "explorer" }, Opener { m_os: "macos", m_command: "open" }];
const DEFAULT_OPENER: &str = "xdg-open";

struct Opener
{
    m_os: &'static str,
    m_command: &'static str,
}

pub struct Sys;

impl Sys
{
    pub fn getVersion() -> &'static str { VERSION }

    pub fn openURL(url: &str) -> bool
    {
        let command: &str = OPENERS
            .iter()
            .find(|opener| opener.m_os == std::env::consts::OS)
            .map_or(DEFAULT_OPENER, |opener| opener.m_command);
        std::process::Command::new(command).arg(url).spawn().is_ok()
    }

    pub fn getClipboard() -> Option<String>
    {
        let read: Result<String, String> =
            crate::platform::with(|platform| platform.m_video.clipboard().clipboard_text())
                .map_err(|error| error.to_string())
                .and_then(|text| text);
        match read
        {
            Ok(text) => Some(text).filter(|text| !text.is_empty()),
            Err(error) =>
            {
                warning!("Clipboard could not be read: {error}");
                None
            }
        }
    }
}
