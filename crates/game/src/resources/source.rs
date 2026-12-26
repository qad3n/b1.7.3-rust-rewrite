use jvm::warning;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

const ENTRY_LIMIT: u64 = 256 << 20;

pub enum Source
{
    Archive(PathBuf, ZipArchive<File>),
    Folder(PathBuf),
}

impl Source
{
    pub fn open(path: &Path) -> Result<Self, String>
    {
        if path.is_dir()
        {
            return Ok(Self::Folder(path.to_path_buf()));
        }

        let file: File = File::open(path).map_err(|error| error.to_string())?;
        Ok(Self::Archive(path.to_path_buf(), ZipArchive::new(file).map_err(|error| error.to_string())?))
    }

    pub fn path(&self) -> &Path
    {
        match self
        {
            Self::Archive(path, _) | Self::Folder(path) => path,
        }
    }

    pub fn read(&mut self, name: &str) -> Option<Vec<u8>>
    {
        match self
        {
            Self::Archive(path, archive) =>
            {
                let entry: zip::read::ZipFile<'_, File> = archive.by_name(name).ok()?;
                let mut bytes: Vec<u8> = Vec::new();
                // the declared size is not trusted
                entry.take(ENTRY_LIMIT + 1).read_to_end(&mut bytes).ok()?;

                if bytes.len() as u64 > ENTRY_LIMIT
                {
                    warning!("{name} in {} is over the {ENTRY_LIMIT} byte entry limit", path.display());
                    return None;
                }

                Some(bytes)
            }

            Self::Folder(root) => std::fs::read(root.join(name)).ok(),
        }
    }

    pub fn contains(&self, name: &str) -> bool
    {
        match self
        {
            Self::Archive(_, archive) => archive.index_for_name(name).is_some(),
            Self::Folder(root) => root.join(name).is_file(),
        }
    }

    // sorted for the same order on both sides
    pub fn list(&self, prefix: &str) -> Vec<String>
    {
        let mut names: Vec<String> = match self
        {
            Self::Archive(path, archive) => archive
                .file_names()
                .filter_map(|name| match name
                {
                    Ok(name) => Some(name.into_owned()),

                    Err(error) =>
                    {
                        warning!("Skipped an unreadable entry name in {}: {error}", path.display());
                        None
                    }
                })
                .filter(|name| name.starts_with(prefix) && !name.ends_with('/'))
                .filter(|name| contained(path, name))
                .collect(),
            Self::Folder(root) =>
            {
                let mut found: Vec<String> = Vec::new();
                collect(root, &root.join(prefix), &mut found);
                found
            }
        };
        names.sort();
        names
    }
}

fn contained(path: &Path, name: &str) -> bool
{
    let plain: bool = Path::new(name).components().all(|part| matches!(part, std::path::Component::Normal(_)));
    if !plain
    {
        warning!("Skipped the entry {name} in {}, it points outside the archive", path.display());
    }
    plain
}

fn collect(root: &Path, directory: &Path, found: &mut Vec<String>)
{
    let Ok(entries) = std::fs::read_dir(directory)
    else
    {
        return;
    };

    for entry in entries.flatten()
    {
        let path: PathBuf = entry.path();
        if path.is_dir()
        {
            collect(root, &path, found);
        }
        else if let Ok(relative) = path.strip_prefix(root)
        {
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}
