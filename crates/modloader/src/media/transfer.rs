use crate::host::context;
use crate::network;
use game::block::Block;
use game::entity::Entity;
use game::world::{Stream, World};
use mod_protocol::abi::{BlockPos, Song};
use mod_protocol::handshake::ChannelDirection;
use mod_protocol::{Identifier, wire};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

pub const REQUEST: &str = "loader:song_request";
pub const CHUNK: &str = "loader:song_chunk";

mod limits
{
    pub const CHUNK_BYTES: usize = 32768;
    // about 2.6 MB a second so a song arrives in seconds without starving the game's own packets
    pub const CHUNKS_PER_TICK: usize = 4;
    // more than the largest song a mod may import so a server cannot grow a download without end
    pub const SONG_BYTES: usize = 128 << 20;
    pub const UPLOADS_PER_PLAYER: usize = 2;
    pub const UPLOADS: usize = 16;
    // a download with no chunk for this long is asked for again by the next jukebox
    pub const STALL: std::time::Duration = std::time::Duration::from_secs(30);
}

const TICKS_PER_SECOND: f32 = 20.0;
const RECORD_IN: i32 = 1;

#[derive(Serialize, Deserialize)]
pub struct Chunk
{
    pub hash: String,
    pub index: u32,
    pub total: u32,
    pub data: Vec<u8>,
}

struct Upload
{
    m_player: Rc<Entity>,
    m_hash: String,
    m_bytes: Rc<[u8]>,
    m_next: usize,
}

// what a player's song request turns into on the server
#[derive(Debug)]
pub enum Admit
{
    // the player already gets this song, its upload starts over so a client that lost track catches up
    Restart(usize),
    Share(Rc<[u8]>),
    Read,
    Refuse,
}

// a jukebox on this client waiting for its song
pub struct Waiter
{
    pub m_dimension: i32,
    pub m_pos: BlockPos,
    pub m_song: Song,
}

struct Download
{
    m_bytes: Vec<u8>,
    m_next: u32,
    m_total: u32,
    m_heard: Instant,
}

// what a chunk from the server did to its download
pub enum Arrival
{
    Partial,
    // a chunk of a song not asked for or of an upload this client already gave up
    Ignored,
    Complete(Vec<u8>, Vec<Waiter>),
    Dropped(String, Vec<Waiter>),
}

// the songs this client is fetching and the jukeboxes waiting on them, cleared when it leaves a server or world
#[derive(Default)]
pub struct Downloads
{
    m_active: HashMap<String, Download>,
    m_waiting: Vec<Waiter>,
}

thread_local! {
    static UPLOADS: RefCell<Vec<Upload>> = const { RefCell::new(Vec::new()) };
    static DOWNLOADS: RefCell<Downloads> = RefCell::new(Downloads::default());
}

pub fn register()
{
    network::registerChannel(network::Channel {
        m_id: id(REQUEST),
        m_version: "1".to_owned(),
        m_direction: ChannelDirection::ToServer,
        m_onServer: Some(Rc::new(requested)),
        m_onClient: None,
    });

    network::registerChannel(network::Channel {
        m_id: id(CHUNK),
        m_version: "1".to_owned(),
        m_direction: ChannelDirection::ToClient,
        m_onServer: None,
        m_onClient: Some(network::loader::clientHandler(received)),
    });
}

fn id(name: &str) -> Identifier { Identifier::parse(name).expect("loader channel names are valid identifiers") }

// a client lacking the song asks the server for it and starts it once the last chunk is in
pub fn play(world: &Rc<World>, pos: BlockPos, song: Song) -> Result<(), String>
{
    if let Some(file) = local(world, &song.hash)
    {
        start(world, pos, &song, &file);
        return Ok(());
    }

    if crate::side::isAuthority(world)
    {
        return Err(format!("song {} is not in this world", song.hash));
    }

    let ask: bool = DOWNLOADS.with(|downloads| downloads.borrow_mut().ask(&song.hash, Instant::now()));
    if ask && !network::sendToServer(&id(REQUEST), wire::encode(&song.hash))
    {
        DOWNLOADS.with(|downloads| downloads.borrow_mut().fail(&song.hash));
        return Err("the server does not send songs".to_owned());
    }

    let waiter: Waiter = Waiter { m_dimension: context::dimension(world), m_pos: pos, m_song: song };
    DOWNLOADS.with(|downloads| downloads.borrow_mut().wait(waiter));
    Ok(())
}

// the client left its server or world, or the game quits, so every song is asked for afresh next time
pub fn reset()
{
    DOWNLOADS.with(|downloads| *downloads.borrow_mut() = Downloads::default());
    UPLOADS.with(|uploads| uploads.borrow_mut().clear());
}

impl Downloads
{
    // true when the song must be asked for, false while a download that still hears from the server brings it
    pub fn ask(&mut self, hash: &str, now: Instant) -> bool
    {
        let live: bool = self.m_active.get(hash).is_some_and(|download| now - download.m_heard < limits::STALL);
        if live
        {
            return false;
        }

        let download: Download = Download { m_bytes: Vec::new(), m_next: 0, m_total: 0, m_heard: now };
        self.m_active.insert(hash.to_owned(), download);
        true
    }

    // one wait per jukebox, a disc put in again replaces only its own
    pub fn wait(&mut self, waiter: Waiter)
    {
        self.m_waiting.retain(|waiting| waiting.m_dimension != waiter.m_dimension || waiting.m_pos != waiter.m_pos);
        self.m_waiting.push(waiter);
    }

    // drops the download and hands back the jukeboxes that waited on it
    pub fn fail(&mut self, hash: &str) -> Vec<Waiter>
    {
        self.m_active.remove(hash);
        let (waiters, kept): (Vec<Waiter>, Vec<Waiter>) =
            std::mem::take(&mut self.m_waiting).into_iter().partition(|waiter| waiter.m_song.hash == hash);
        self.m_waiting = kept;
        waiters
    }

    pub fn receive(&mut self, chunk: &Chunk, now: Instant) -> Arrival
    {
        let Some(download) = self.m_active.get_mut(&chunk.hash)
        else
        {
            return Arrival::Ignored;
        };

        // chunk zero starts a download over and later chunks must follow in order
        if chunk.index == 0
        {
            download.m_bytes.clear();
            download.m_next = 0;
            download.m_total = chunk.total;
        }
        else if download.m_next == 0
        {
            return Arrival::Ignored;
        }

        let reason: Option<String> = download.refused(chunk);
        if let Some(reason) = reason
        {
            return Arrival::Dropped(reason, self.fail(&chunk.hash));
        }

        download.m_bytes.extend_from_slice(&chunk.data);
        download.m_next += 1;
        download.m_heard = now;
        if download.m_next < download.m_total
        {
            return Arrival::Partial;
        }

        let bytes: Vec<u8> = std::mem::take(&mut download.m_bytes);
        Arrival::Complete(bytes, self.fail(&chunk.hash))
    }
}

impl Download
{
    fn refused(&self, chunk: &Chunk) -> Option<String>
    {
        let most: usize = limits::SONG_BYTES.div_ceil(limits::CHUNK_BYTES);
        let reason: &str = if chunk.index != self.m_next || chunk.total != self.m_total
        {
            "a chunk came out of order"
        }
        else if chunk.total as usize > most || chunk.data.len() > limits::CHUNK_BYTES
        {
            "the song is larger than any song may be"
        }
        else if self.m_bytes.len() + chunk.data.len() > limits::SONG_BYTES
        {
            "the song grew past its size"
        }
        else
        {
            return None;
        };
        Some(reason.to_owned())
    }
}

// one upload per player and song, a few per player and in all, and the bytes of a song read once for everyone
pub fn admit<'a>(active: impl Iterator<Item = (i32, &'a str, &'a Rc<[u8]>)>, player: i32, hash: &str) -> Admit
{
    let mut mine: usize = 0;
    let mut total: usize = 0;
    let mut shared: Option<Rc<[u8]>> = None;
    for (index, (owner, sending, bytes)) in active.enumerate()
    {
        total += 1;
        if owner == player && sending == hash
        {
            return Admit::Restart(index);
        }

        if owner == player
        {
            mine += 1;
        }

        if sending == hash
        {
            shared = Some(Rc::clone(bytes));
        }
    }

    if mine >= limits::UPLOADS_PER_PLAYER || total >= limits::UPLOADS
    {
        return Admit::Refuse;
    }

    shared.map_or(Admit::Read, Admit::Share)
}

fn local(world: &World, hash: &str) -> Option<PathBuf>
{
    let dir: PathBuf = if crate::side::isAuthority(world)
    {
        super::worldSongs(world)
    }
    else
    {
        super::cacheSongs()
    }?;
    Some(super::songPath(&dir, hash)).filter(|path| path.is_file())
}

// every listener counts from the same world time so all hear the same moment
fn start(world: &World, pos: BlockPos, song: &Song, file: &Path)
{
    let offset: f32 = (world.getWorldTime() - song.start) as f32 / TICKS_PER_SECOND;
    let stream: Stream = Stream { m_file: file, m_title: &song.title, m_offset: offset };
    world.playStream(&stream, pos.x, pos.y, pos.z);
}

fn requested(player: &Rc<Entity>, bytes: &[u8])
{
    let hash: String = match wire::decode::<String>(bytes)
    {
        Ok(hash) if super::validHash(&hash) => hash,
        Ok(hash) => return crate::log::warn(crate::log::LOADER, &format!("song request for a bad name {hash}")),
        Err(error) => return crate::log::warn(crate::log::LOADER, &format!("bad song request: {error}")),
    };

    let Some(dir) = super::worldSongs(&player.world())
    else
    {
        return;
    };

    UPLOADS.with(|uploads| {
        let mut uploads: std::cell::RefMut<Vec<Upload>> = uploads.borrow_mut();
        let active =
            uploads.iter().map(|upload| (upload.m_player.m_entityId.get(), upload.m_hash.as_str(), &upload.m_bytes));
        let bytes: Rc<[u8]> = match admit(active, player.m_entityId.get(), &hash)
        {
            Admit::Restart(index) =>
            {
                uploads[index].m_next = 0;
                return;
            }
            Admit::Refuse =>
            {
                crate::log::debug(crate::log::LOADER, &format!("song {hash} refused, too many uploads"));
                return;
            }
            Admit::Share(bytes) => bytes,
            Admit::Read => match std::fs::read(super::songPath(&dir, &hash))
            {
                Ok(bytes) => bytes.into(),
                Err(error) =>
                {
                    crate::log::warn(crate::log::LOADER, &format!("song {hash} could not be sent: {error}"));
                    return;
                }
            },
        };
        uploads.push(Upload { m_player: Rc::clone(player), m_hash: hash, m_bytes: bytes, m_next: 0 });
    });
}

pub fn sendChunks() { UPLOADS.with(|uploads| uploads.borrow_mut().retain_mut(Upload::send)); }

impl Upload
{
    // false once every chunk went out or the player left
    fn send(&mut self) -> bool
    {
        let total: u32 = u32::try_from(self.m_bytes.len().div_ceil(limits::CHUNK_BYTES)).unwrap_or(u32::MAX);

        for _ in 0..limits::CHUNKS_PER_TICK
        {
            let begin: usize = self.m_next * limits::CHUNK_BYTES;
            if begin >= self.m_bytes.len()
            {
                return false;
            }

            let end: usize = (begin + limits::CHUNK_BYTES).min(self.m_bytes.len());
            let chunk: Chunk = Chunk {
                hash: self.m_hash.clone(),
                index: u32::try_from(self.m_next).unwrap_or(u32::MAX),
                total,
                data: self.m_bytes[begin..end].to_vec(),
            };

            if !network::loader::send(CHUNK, &self.m_player, &chunk)
            {
                return false;
            }

            self.m_next += 1;
        }

        true
    }
}

fn received(chunk: Chunk)
{
    let arrival: Arrival = DOWNLOADS.with(|downloads| downloads.borrow_mut().receive(&chunk, Instant::now()));
    let (bytes, waiters): (Vec<u8>, Vec<Waiter>) = match arrival
    {
        Arrival::Partial | Arrival::Ignored => return,
        Arrival::Dropped(reason, waiters) =>
        {
            let message: String =
                format!("song {} dropped as {reason}, {} jukeboxes wait again", chunk.hash, waiters.len());
            return crate::log::warn(crate::log::LOADER, &message);
        }
        Arrival::Complete(bytes, waiters) => (bytes, waiters),
    };

    if super::hashOf(&bytes) != chunk.hash
    {
        return crate::log::warn(crate::log::LOADER, &format!("song {} arrived damaged", chunk.hash));
    }

    let Some(dir) = super::cacheSongs()
    else
    {
        return;
    };

    let path: PathBuf = super::songPath(&dir, &chunk.hash);
    let written: std::io::Result<()> = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, &bytes));
    if let Err(error) = written
    {
        return crate::log::warn(crate::log::LOADER, &format!("song {} could not be kept: {error}", chunk.hash));
    }

    for waiter in waiters
    {
        resume(&waiter, &path);
    }
}

// the disc may have come out while the song was on its way
fn resume(waiter: &Waiter, path: &Path)
{
    let Some(world) = context::world(waiter.m_dimension)
    else
    {
        return;
    };

    let pos: BlockPos = waiter.m_pos;
    let playing: bool = world.getBlockId(pos.x, pos.y, pos.z) == Block::JUKEBOX
        && world.getBlockMetadata(pos.x, pos.y, pos.z) == RECORD_IN;
    if playing
    {
        start(&world, pos, &waiter.m_song, path);
    }
}
