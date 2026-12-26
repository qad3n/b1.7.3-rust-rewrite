use game::resources::{Location, MINECRAFT};
use jvm::warning;
use serde_json::{Map, Value};
use std::path::PathBuf;

const SOUNDS_JSON: &str = "sounds.json";
const SOUNDS: &str = "sounds/";
const OGG: &str = ".ogg";
const MOD_RECORDS: &str = "record.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pool
{
    Sounds,
    Streaming,
    Music,
}

struct Folder
{
    m_pool: Pool,
    m_folder: &'static str,
    m_event: &'static str,
}

// the pool without a prefix must be last
const FOLDERS: &[Folder] = &[
    Folder { m_pool: Pool::Streaming, m_folder: "records/", m_event: "records." },
    Folder { m_pool: Pool::Music, m_folder: "music/", m_event: "music." },
    Folder { m_pool: Pool::Sounds, m_folder: "", m_event: "" },
];

fn folder(pool: Pool) -> &'static Folder
{
    FOLDERS.iter().find(|folder| folder.m_pool == pool).expect("every pool has a folder row")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origin
{
    Resources,
    Mod,
}

// identifier is the sound system cache key
pub struct Install
{
    pub m_pool: Pool,
    pub m_path: String,
    pub m_file: PathBuf,
    pub m_origin: Origin,
}

pub struct Sound
{
    pub m_name: String,
    pub m_file: PathBuf,
}

pub struct Event
{
    pub m_pool: Pool,
    pub m_key: String,
    pub m_replace: bool,
    pub m_sounds: Vec<Sound>,
}

fn place(install: &Install) -> Option<(Location, Option<&str>)>
{
    match install.m_origin
    {
        Origin::Resources =>
        {
            let path: String = format!("{SOUNDS}{}{}", folder(install.m_pool).m_folder, install.m_path);
            Some((Location::minecraft(&path), None))
        }

        Origin::Mod =>
        {
            let (id, relative): (&str, &str) = install.m_path.split_once('/')?;
            Some((Location::new(id, &format!("{SOUNDS}{relative}")), Some(id)))
        }
    }
}

pub fn resolve(install: &Install) -> Sound
{
    let found: Option<(String, PathBuf, Location)> = place(install).and_then(|(location, floor)| {
        game::resources::disk(&location, floor).map(|(pack, file)| (pack, file, location))
    });
    match found
    {
        // new name bypasses the cached vanilla buffer
        Some((pack, file, location)) => Sound { m_name: format!("{pack}/{}", location.m_path), m_file: file },
        None => Sound { m_name: install.m_path.clone(), m_file: install.m_file.clone() },
    }
}

fn sound(home: &str, name: &str) -> Option<Sound>
{
    let (namespace, path): (&str, &str) = name.split_once(':').unwrap_or((home, name));
    let location: Location = Location::new(namespace, &format!("{SOUNDS}{path}{OGG}"));
    let Some((pack, file)) = game::resources::disk(&location, None)
    else
    {
        warning!("Texture pack sound {name} is missing");
        return None;
    };

    Some(Sound { m_name: format!("{pack}/{namespace}/{path}{OGG}"), m_file: file })
}

fn entry(home: &str, value: &Value, sounds: &mut Vec<Sound>)
{
    let (name, weight): (Option<&str>, i64) = match value
    {
        Value::String(name) => (Some(name), 1),
        Value::Object(entry) =>
        {
            if entry.get("type").and_then(Value::as_str) == Some("event")
            {
                warning!("Texture pack sound events that point at other events are not supported");
                return;
            }

            (entry.get("name").and_then(Value::as_str), entry.get("weight").and_then(Value::as_i64).unwrap_or(1))
        }

        _ => (None, 0),
    };

    let Some(found) = name.and_then(|name| sound(home, name))
    else
    {
        return;
    };

    // beta picks entries evenly
    for _ in 1..weight.max(1)
    {
        sounds.push(Sound { m_name: found.m_name.clone(), m_file: found.m_file.clone() });
    }

    sounds.push(found);
}

fn pool(namespace: &str, event: &str) -> (Pool, String)
{
    let row: &Folder = FOLDERS.iter().find(|row| event.starts_with(row.m_event)).expect("the sounds row has no prefix");
    let rest: &str = &event[row.m_event.len()..];

    match (namespace == MINECRAFT, row.m_pool)
    {
        (true, pool) => (pool, rest.to_owned()),
        (false, Pool::Streaming) => (Pool::Streaming, format!("{namespace}.{MOD_RECORDS}{rest}")),
        (false, _) => (Pool::Sounds, format!("{namespace}.{event}")),
    }
}

// lowest first and events add unless replace
pub fn events() -> Vec<Event>
{
    let mut merged: Vec<Event> = Vec::new();

    let namespaces: Vec<String> = game::resources::namespaces();
    let locations: Vec<Location> = namespaces.iter().map(|namespace| Location::new(namespace, SOUNDS_JSON)).collect();

    for (which, bytes) in game::resources::readEach(&locations)
    {
        let home: &str = &namespaces[which];
        let events: Map<String, Value> = match serde_json::from_slice(&bytes)
        {
            Ok(Value::Object(events)) => events,

            Ok(_) | Err(_) =>
            {
                warning!("Skipping a texture pack {SOUNDS_JSON} that is not a json object");
                continue;
            }
        };

        for (name, definition) in &events
        {
            let replace: bool = definition.get("replace").and_then(Value::as_bool).unwrap_or(false);
            let (pool, key): (Pool, String) = pool(home, name);
            let index: usize = match merged.iter().position(|event| event.m_pool == pool && event.m_key == key)
            {
                Some(index) => index,
                None =>
                {
                    merged.push(Event { m_pool: pool, m_key: key, m_replace: false, m_sounds: Vec::new() });
                    merged.len() - 1
                }
            };

            let event: &mut Event = &mut merged[index];
            if replace
            {
                event.m_replace = true;
                event.m_sounds.clear();
            }

            let list: &[Value] = definition.get("sounds").and_then(Value::as_array).map_or(&[], Vec::as_slice);
            for value in list
            {
                entry(home, value, &mut event.m_sounds);
            }
        }
    }

    merged
}
