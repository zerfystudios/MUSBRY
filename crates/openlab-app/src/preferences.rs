use anyhow::{Context, Result};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub fn directory() -> Option<PathBuf> {
    std::env::var_os("OPENLAB_PREFERENCES_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("OpenLab")))
}

pub fn recent() -> Vec<PathBuf> {
    let read = || -> Option<Vec<PathBuf>> {
        let file = fs::File::open(directory()?.join("recent-projects.json")).ok()?;
        let mut bytes = Vec::new();
        file.take(65537).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 65536 {
            return None;
        }
        let mut entries: Vec<PathBuf> = serde_json::from_slice(&bytes).ok()?;
        entries
            .retain(|p| p.is_absolute() && p.file_name().is_some_and(|s| s == "Project.openlab"));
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
