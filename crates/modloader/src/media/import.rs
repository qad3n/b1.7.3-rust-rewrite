use mod_protocol::abi::{MediaInfo, MediaLimit, MediaStatus};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

// yt-dlp takes this prefix as a search, the first hit short enough is kept
const SEARCH: &str = "ytsearch5:";
// youtube's stereo aac track that the game decodes itself so no ffmpeg is needed
const FORMATS: &str = "140/bestaudio[acodec^=mp4a.40.2][audio_channels<=2]";
// yt-dlp exits with this once it reached max downloads
const ENOUGH_DOWNLOADED: i32 = 101;
// most sites give an artist or uploader with a title even when their audio is locked
const YT_DLP_FAILED: &str = "yt-dlp failed: ";
const NAME_TEMPLATE: &str = "%(artist,uploader|)s %(track,title)s";
// the generic extractor fetches any page so only sites yt-dlp knows by name are opened
const EXTRACTORS: &str = "default,-generic";

const WORK_PREFIX: &str = ".import-";
const SOURCE: &str = "source.%(ext)s";
const SONG: &str = "song.ogg";
const SECONDS_PER_MINUTE: i32 = 60;
const STDOUT: &str = "stdout.txt";
const STDERR: &str = "stderr.txt";
// a whole import with every download attempt and the encode
const JOB_TIME: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(100);

struct Job
{
    m_id: i32,
    m_result: Receiver<Result<MediaInfo, String>>,
    m_control: Arc<Control>,
    m_work: PathBuf,
}

// what the game thread shares with an import to stop it, the helper process included
pub struct Control
{
    m_cancelled: AtomicBool,
    m_deadline: Instant,
    m_child: Mutex<Option<Child>>,
}

impl Control
{
    pub fn new(time: Duration) -> Self
    {
        Self { m_cancelled: AtomicBool::new(false), m_deadline: Instant::now() + time, m_child: Mutex::new(None) }
    }

    // kills the helper at once so it stops even when the game exits right after
    pub fn cancel(&self)
    {
        self.m_cancelled.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child().take()
        {
            kill(&mut child);
        }
    }

    // why the import must stop, asked between its stages
    pub fn check(&self) -> Result<(), String>
    {
        if self.m_cancelled.load(Ordering::Relaxed)
        {
            return Err("the import was cancelled".to_owned());
        }

        if Instant::now() >= self.m_deadline
        {
            return Err("the import ran out of time".to_owned());
        }

        Ok(())
    }

    // the helper's exit, or the reason it was killed first
    pub fn wait(&self, child: Child) -> Result<ExitStatus, String>
    {
        *self.child() = Some(child);
        loop
        {
            {
                let mut slot: MutexGuard<Option<Child>> = self.child();
                let Some(child) = slot.as_mut()
                else
                {
                    return self.check().and(Err("the import was stopped".to_owned()));
                };

                if let Some(status) = child.try_wait().map_err(|error| format!("lost the helper: {error}"))?
                {
                    slot.take();
                    return Ok(status);
                }

                if let Err(reason) = self.check()
                {
                    kill(child);
                    slot.take();
                    return Err(reason);
                }
            }

            std::thread::sleep(POLL);
        }
    }

    fn child(&self) -> MutexGuard<'_, Option<Child>> { self.m_child.lock().unwrap_or_else(PoisonError::into_inner) }
}

fn kill(child: &mut Child)
{
    if let Err(error) = child.kill()
    {
        crate::log::debug(crate::log::LOADER, &format!("helper {} was already gone: {error}", child.id()));
    }

    if let Err(error) = child.wait()
    {
        crate::log::warn(crate::log::LOADER, &format!("helper {} was not reaped: {error}", child.id()));
    }
}

thread_local! {
    static JOBS: RefCell<Vec<Job>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<i32> = const { Cell::new(1) };
}

// the download and the encode run off the game thread and the game thread polls the result
pub fn start(dir: PathBuf, cache: PathBuf, text: String, limit: MediaLimit) -> i32
{
    let id: i32 = NEXT.with(|next| next.replace(next.get() + 1));
    sweep(&dir);

    let (sender, receiver) = mpsc::channel();
    let control: Arc<Control> = Arc::new(Control::new(JOB_TIME));
    let work: PathBuf = dir.join(format!("{WORK_PREFIX}{id}"));
    let shared: Arc<Control> = Arc::clone(&control);
    let folder: PathBuf = work.clone();

    std::thread::spawn(move || {
        if sender.send(run(&dir, &cache, &folder, &text, limit, &shared)).is_err()
        {
            crate::log::debug(crate::log::LOADER, &format!("song import {id} finished after its world closed"));
        }
    });

    JOBS.with(|jobs| jobs.borrow_mut().push(Job { m_id: id, m_result: receiver, m_control: control, m_work: work }));
    id
}

// true when the import was running, its helper is dead once this returns
pub fn cancel(id: i32) -> bool
{
    let job: Option<Job> = JOBS.with(|jobs| {
        let mut jobs: std::cell::RefMut<Vec<Job>> = jobs.borrow_mut();
        let index: usize = jobs.iter().position(|job| job.m_id == id)?;
        Some(jobs.remove(index))
    });
    let Some(job) = job
    else
    {
        return false;
    };

    stop(&job);
    true
}

// the world closed or the game quits, so no helper outlives it and no work folder stays behind
pub fn reset()
{
    let jobs: Vec<Job> = JOBS.with(|jobs| std::mem::take(&mut *jobs.borrow_mut()));
    for job in &jobs
    {
        stop(job);
    }
}

fn stop(job: &Job)
{
    job.m_control.cancel();
    clean(&job.m_work);
    crate::log::info(crate::log::LOADER, &format!("song import {} stopped", job.m_id));
}

// work folders of imports that no longer run, left by a crash or a kill
fn sweep(dir: &Path)
{
    let Ok(entries) = std::fs::read_dir(dir)
    else
    {
        return;
    };

    let live: Vec<PathBuf> = JOBS.with(|jobs| jobs.borrow().iter().map(|job| job.m_work.clone()).collect());
    for entry in entries.flatten()
    {
        let path: PathBuf = entry.path();
        let stale: bool = entry.file_name().to_string_lossy().starts_with(WORK_PREFIX) && !live.contains(&path);
        if stale
        {
            clean(&path);
        }
    }
}

fn clean(work: &Path)
{
    match std::fs::remove_dir_all(work)
    {
        Ok(()) => (),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => crate::log::warn(crate::log::LOADER, &format!("could not remove {}: {error}", work.display())),
    }
}

pub fn status(id: i32) -> MediaStatus
{
    JOBS.with(|jobs| {
        let mut jobs: std::cell::RefMut<Vec<Job>> = jobs.borrow_mut();
        let Some(index) = jobs.iter().position(|job| job.m_id == id)
        else
        {
            return MediaStatus::Unknown;
        };

        let status: MediaStatus = match jobs[index].m_result.try_recv()
        {
            Ok(Ok(info)) => MediaStatus::Done(info),
            Ok(Err(reason)) => MediaStatus::Failed(reason),
            Err(TryRecvError::Empty) => return MediaStatus::Running,
            Err(TryRecvError::Disconnected) => MediaStatus::Failed("the import stopped".to_owned()),
        };

        jobs.remove(index);
        status
    })
}

fn run(
    dir: &Path,
    cache: &Path,
    work: &Path,
    text: &str,
    limit: MediaLimit,
    control: &Control,
) -> Result<MediaInfo, String>
{
    std::fs::create_dir_all(work).map_err(|error| format!("could not make {}: {error}", work.display()))?;

    let result: Result<MediaInfo, String> = fetch(dir, cache, work, text, limit, control);

    clean(work);
    result
}

fn fetch(
    dir: &Path,
    cache: &Path,
    work: &Path,
    text: &str,
    limit: MediaLimit,
    control: &Control,
) -> Result<MediaInfo, String>
{
    let program: PathBuf = super::tool::ytDlp(cache)?;
    let target: String = target(&program, work, text, control)?;
    let (title, seconds, downloaded): (String, i32, PathBuf) = retried(&program, work, &target, limit, control)?;
    let song: PathBuf = work.join(SONG);
    super::encode::compress(&downloaded, &song)?;
    control.check()?;

    let bytes: Vec<u8> = std::fs::read(&song).map_err(|error| format!("could not read the song: {error}"))?;
    let size: i64 = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    if size > limit.bytes
    {
        return Err(format!("the song is {} KB, more than the {} KB allowed", size / 1024, limit.bytes / 1024));
    }

    let hash: String = super::hashOf(&bytes);
    let stored: PathBuf = super::songPath(dir, &hash);
    std::fs::rename(&song, &stored).map_err(|error| format!("could not keep the song: {error}"))?;

    Ok(MediaInfo { hash, title, seconds, bytes: size })
}

// a youtube link downloads as is, any other link becomes a search for the song it names and plain text is a search
fn target(program: &Path, work: &Path, text: &str, control: &Control) -> Result<String, String>
{
    if !super::page::isLink(text)
    {
        return Ok(format!("{SEARCH}{text}"));
    }

    // the name lookup runs here and not on the game thread
    super::page::check(text)?;

    if super::page::youtube(text)
    {
        return Ok(text.to_owned());
    }

    let named: String = match named(program, work, text, control)
    {
        Ok(named) => named,
        Err(reason) =>
        {
            crate::log::debug(crate::log::LOADER, &format!("yt-dlp could not name {text}: {reason}"));
            super::page::title(text)?
        }
    };
    Ok(format!("{SEARCH}{named}"))
}

fn named(program: &Path, work: &Path, link: &str, control: &Control) -> Result<String, String>
{
    let mut command: Command = super::tool::command(program);
    command
        .args(["--no-playlist", "--no-warnings", "--quiet", "--skip-download", "--encoding", "utf-8"])
        .args(["--use-extractors", EXTRACTORS])
        .args(["--playlist-items", "1", "--print", NAME_TEMPLATE, "--", link]);
    let stdout: String = output(&mut command, work, control)?;

    let name: String = stdout.lines().next().unwrap_or_default().trim().to_owned();
    if name.is_empty()
    {
        return Err("no title".to_owned());
    }

    Ok(name)
}

// youtube refuses a download now and then and lets the same one through a moment later
fn retried(
    program: &Path,
    work: &Path,
    target: &str,
    limit: MediaLimit,
    control: &Control,
) -> Result<(String, i32, PathBuf), String>
{
    const ATTEMPTS: u32 = 3;
    const PAUSE: std::time::Duration = std::time::Duration::from_secs(2);

    let mut attempt: u32 = 1;
    loop
    {
        match download(program, work, target, limit, control)
        {
            Err(reason) if attempt < ATTEMPTS && reason.starts_with(YT_DLP_FAILED) =>
            {
                crate::log::debug(crate::log::LOADER, &format!("download attempt {attempt} failed: {reason}"));
                std::thread::sleep(PAUSE);
                control.check()?;
                attempt += 1;
            }
            result => return result,
        }
    }
}

// yt-dlp prints the title and length before the download and the file path after it
fn download(
    program: &Path,
    work: &Path,
    target: &str,
    limit: MediaLimit,
    control: &Control,
) -> Result<(String, i32, PathBuf), String>
{
    let filter: String = format!("duration <= {}", limit.seconds);
    let mut command: Command = super::tool::command(program);
    command
        .args(["--no-playlist", "--no-warnings", "--quiet", "--no-simulate", "--fixup", "never", "--encoding", "utf-8"])
        .args(["--use-extractors", EXTRACTORS, "-f", FORMATS])
        .args(["--match-filter", &filter, "--max-downloads", "1"])
        .args(["--print", "title", "--print", "duration", "--print", "after_move:filepath", "-o"])
        .arg(work.join(SOURCE))
        .arg("--")
        .arg(target);
    let text: String = output(&mut command, work, control)?;

    let mut lines: std::str::Lines = text.lines();
    let (Some(title), Some(duration), Some(path)) = (lines.next(), lines.next(), lines.next())
    else
    {
        let minutes: i32 = limit.seconds / SECONDS_PER_MINUTE;
        return Err(format!("nothing was downloaded, the song may be longer than {minutes} minutes"));
    };

    let seconds: i32 = duration.trim().parse::<f64>().map_or(0, |seconds| seconds.ceil() as i32);
    Ok((title.trim().to_owned(), seconds, PathBuf::from(path.trim())))
}

// the helper writes to files so a full pipe never stalls it, the answer is its standard output
fn output(command: &mut Command, work: &Path, control: &Control) -> Result<String, String>
{
    let stdout: PathBuf = work.join(STDOUT);
    let stderr: PathBuf = work.join(STDERR);
    let child: Child = command
        .stdin(Stdio::null())
        .stdout(created(&stdout)?)
        .stderr(created(&stderr)?)
        .spawn()
        .map_err(|error| format!("yt-dlp could not start: {error}"))?;
    let status: ExitStatus = control.wait(child)?;

    if status.success() || status.code() == Some(ENOUGH_DOWNLOADED)
    {
        return Ok(written(&stdout));
    }

    let reason: String = written(&stderr).lines().last().unwrap_or_default().trim().to_owned();
    Err(format!("{YT_DLP_FAILED}{reason}"))
}

fn created(path: &Path) -> Result<File, String>
{
    File::create(path).map_err(|error| format!("could not make {}: {error}", path.display()))
}

fn written(path: &Path) -> String
{
    match std::fs::read(path)
    {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) =>
        {
            crate::log::warn(crate::log::LOADER, &format!("could not read {}: {error}", path.display()));
            String::new()
        }
    }
}
