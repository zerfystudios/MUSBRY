use anyhow::{Context, Result, ensure};
use openlab_core::Uuid;
use openlab_dsp::{Effect, Insert};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

const MAX_BYTES: u64 = 128 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    schema_version: u32,
    preset_id: Uuid,
    name: String,
    tags: Vec<String>,
    author: Option<String>,
    license: Option<String>,
    routing: Routing,
    nodes: Vec<Node>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Routing {
    SerialStereo,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    version: u32,
    bypass: bool,
    physical: serde_json::Value,
}

pub fn write_preset(path: &Path, inserts: &[Insert]) -> Result<()> {
    ensure!(
        (1..=64).contains(&inserts.len()),
        "Portable racks support 1–64 processors"
    );
    let name = path
        .file_stem()
        .and_then(|v| v.to_str())
        .context("Choose a UTF-8 preset name")?;
    let nodes = inserts
        .iter()
        .map(|insert| {
            insert.settings.validate()?;
            Ok(Node {
                version: 1,
                bypass: !insert.enabled,
                physical: serde_json::to_value(insert.settings)?,
            })
        })
        .collect::<Result<_>>()?;
    let preset = Preset {
        schema_version: 1,
        preset_id: Uuid::new_v4(),
        name: name.into(),
        tags: vec![],
        author: None,
        license: None,
        routing: Routing::SerialStereo,
        nodes,
    };
    validate_metadata(&preset)?;
    let mut stage = NamedTempFile::new_in(path.parent().context("Choose a preset directory")?)?;
    serde_json::to_writer_pretty(&mut stage, &preset)?;
    stage.flush()?;
    stage.as_file().sync_all()?;
    stage
        .persist_noclobber(path)
        .context("Choose a new preset filename")?;
    Ok(())
}

fn validate_metadata(p: &Preset) -> Result<()> {
    let valid = |s: &str| s.chars().count() <= 160 && !s.chars().any(char::is_control);
    ensure!(
        p.schema_version == 1
            && !p.name.trim().is_empty()
            && valid(&p.name)
            && p.tags.len() <= 32
            && p.tags.iter().all(|s| valid(s))
            && p.author.as_deref().is_none_or(valid)
            && p.license.as_deref().is_none_or(valid),
        "Unsupported preset version or metadata"
    );
    ensure!(
        (1..=64).contains(&p.nodes.len()),
        "Portable racks support 1–64 processors"
    );
    Ok(())
}

pub fn read_preset(path: &Path) -> Result<Vec<Insert>> {
    Ok(read_named_preset(path)?.1)
}

pub fn read_named_preset(path: &Path) -> Result<(String, Vec<Insert>)> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "Preset exceeds 128 KiB");
    let preset: Preset = serde_json::from_slice(&bytes)?;
    validate_metadata(&preset)?;
    let inserts = preset
        .nodes
        .into_iter()
        .map(|node| {
            ensure!(node.version == 1, "Unsupported processor version");
            let settings: Effect = serde_json::from_value(node.physical.clone())?;
            settings.validate()?;
            let declared = serde_json::to_value(settings)?;
            let params = node
                .physical
                .as_object()
                .context("Invalid physical parameters")?;
            ensure!(
                params.keys().all(|key| declared.get(key).is_some()),
                "Unsupported processor parameter"
            );
            Ok(Insert {
                enabled: !node.bypass,
                settings,
            })
        })
        .collect::<Result<_>>()?;
    Ok((preset.name, inserts))
}
