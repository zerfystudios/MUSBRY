use anyhow::{Context, Result};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub fn directory() -> Option<PathBuf> {
    std::env::var_os("MUSBRY_PREFERENCES_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("MUSBRY")))
}

pub fn open(name: &str) -> io::Result<fs::File> {
    let directory =
        directory().ok_or_else(|| io::Error::other("Windows preferences folder is unavailable"))?;
    fs::File::open(directory.join(name))
}

pub fn recent() -> Vec<PathBuf> {
    let read = || -> Option<Vec<PathBuf>> {
        let file = open("recent-projects.json").ok()?;
        let mut bytes = Vec::new();
        file.take(65537).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 65536 {
            return None;
        }
        let mut entries: Vec<PathBuf> = serde_json::from_slice(&bytes).ok()?;
        entries
            .retain(|path| path.is_absolute() && musbry_project::Project::is_manifest_path(path));
        entries.truncate(5);
        Some(entries)
    };
    read().unwrap_or_default()
}

pub fn store_recent(list: &[PathBuf]) -> Result<()> {
    let dir = directory().context("Windows preferences folder is unavailable")?;
    fs::create_dir_all(&dir)?;
    let mut stage = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer(&mut stage, &list)?;
    stage.flush()?;
    stage.persist(dir.join("recent-projects.json"))?;
    Ok(())
}

pub fn remember(list: &mut Vec<PathBuf>, manifest: &Path) {
    list.retain(|p| p != manifest);
    list.insert(0, manifest.to_owned());
    list.truncate(5);
}
