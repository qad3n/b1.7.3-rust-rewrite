use std::io::Write;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub fn nanoTime() -> i64
{
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as i64
}

pub fn currentTimeMillis() -> i64
{
    match SystemTime::now().duration_since(UNIX_EPOCH)
    {
        Ok(elapsed) => elapsed.as_millis() as i64,
        Err(error) => -(error.duration().as_millis() as i64),
    }
}

pub fn println(line: &str)
{
    let mut out: std::io::StdoutLock = std::io::stdout().lock();
    if let Err(error) = writeln!(out, "{line}")
    {
        eprintln!("System.out write failed: {error}");
    }

    crate::log_files::write(&format!("{line}\n"));
}

pub fn errPrintln(line: &str)
{
    eprintln!("{}", crate::logging::paint(crate::logging::colors::RED, line));
    crate::log_files::write(&format!("{line}\n"));
}

pub fn printStackTrace(throwable: &crate::throwable::Throwable) { throwable.printStackTrace(); }

// prints no stack frames
pub fn dumpStack() { errPrintln("java.lang.Exception: Stack trace"); }
