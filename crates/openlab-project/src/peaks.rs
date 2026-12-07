use crate::{WavInput, session::safe_entry};
use anyhow::{Context, Result, ensure};
use openlab_core::{Frame, Uuid};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use tempfile::NamedTempFile;

const MAX_BINS: u64 = 8192;

pub struct WavePeaks {
    stride: Frame,
    bins: Vec<[f32; 2]>,
}

impl WavePeaks {
    /// Includes boundary bins so a one-sample transient remains visible at overview zoom.
    pub fn range(&self, from: Frame, until: Frame) -> [f32; 2] {
        let end = until.div_ceil(self.stride).min(self.bins.len() as u64) as usize;
        let start = (from / self.stride).min(end as u64) as usize;
        self.bins[start..end]
            .iter()
            .fold([0.0, 0.0], |[lo, hi], p| [lo.min(p[0]), hi.max(p[1])])
    }
}

pub struct PeakSource {
    pub(crate) root: PathBuf,
    pub(crate) id: Uuid,
}

impl PeakSource {
    pub fn load(&self, cancelled: impl Fn() -> bool) -> Result<WavePeaks> {
        let media = self.root.join("Media");
        safe_entry(&media, true)?;
        let file = media.join(format!("{}.wav", self.id));
        safe_entry(&file, false)?;
        let mut input = WavInput::open(&file)?;
        let frames = input.info().frames;
        let stride = frames.div_ceil(MAX_BINS).max(32);
        let count = frames.div_ceil(stride) as usize;
        let meta = fs::metadata(&file)?;
        let mut header = b"OLPK0001".to_vec();
        header.extend_from_slice(self.id.as_bytes());
        header.extend_from_slice(&meta.len().to_le_bytes());
        header.extend_from_slice(
            &meta
                .modified()?
                .duration_since(UNIX_EPOCH)?
                .as_nanos()
                .to_le_bytes(),
        );
        header.extend_from_slice(&frames.to_le_bytes());
        header.extend_from_slice(&stride.to_le_bytes());
        let directory = self.root.join("Peaks");
        let path = directory.join(format!("{}.peaks", self.id));
        let can_cache = safe_entry(&directory, true).is_ok();
        if can_cache && let Some(bins) = read_cache(&path, &header, count) {
            return Ok(WavePeaks { stride, bins });
        }
        let mut bins = vec![[0.0_f32; 2]; count];
        let mut block = [[0.0; 2]; 2048];
        let mut position = 0;
        while position < frames {
            ensure!(!cancelled(), "Waveform build cancelled");
            let size = (frames - position).min(block.len() as u64) as usize;
            input.read_at(position, &mut block[..size])?;
            for frame in &block[..size] {
                let bin = &mut bins[(position / stride) as usize];
                for &value in frame {
                    if value.is_finite() {
                        let sample = value.clamp(-1.0, 1.0);
                        bin[0] = bin[0].min(sample);
                        bin[1] = bin[1].max(sample);
                    }
                }
                position += 1;
            }
        }
        if can_cache && !cancelled() {
            let _ = write_cache(&directory, &path, &header, &bins);
        }
        Ok(WavePeaks { stride, bins })
    }
}

fn read_cache(path: &Path, header: &[u8], count: usize) -> Option<Vec<[f32; 2]>> {
    safe_entry(path, false).ok()?;
    let file = fs::File::open(path).ok()?;
    let expected = header.len() + 8 * count;
    if file.metadata().ok()?.len() != expected as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(expected);
    file.take(expected as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() != expected {
        return None;
    }
    bytes
        .strip_prefix(header)?
        .as_chunks::<8>()
        .0
        .iter()
        .map(|b| {
            let lo = f32::from_le_bytes(b[..4].try_into().ok()?);
            let hi = f32::from_le_bytes(b[4..].try_into().ok()?);
            ((-1.0..=0.0).contains(&lo) && (0.0..=1.0).contains(&hi)).then_some([lo, hi])
        })
        .collect()
}

fn write_cache(directory: &Path, path: &Path, header: &[u8], bins: &[[f32; 2]]) -> Result<()> {
    let mut stage = NamedTempFile::new_in(directory)?;
    let mut bytes = Vec::with_capacity(header.len() + 8 * bins.len());
    bytes.extend_from_slice(header);
    for pair in bins {
        for v in pair {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    stage.write_all(&bytes)?;
    stage.persist(path).context("Save waveform cache")?;
    Ok(())
}
