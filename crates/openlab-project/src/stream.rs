use crate::validate_format;
use anyhow::{Context, Result, ensure};
use hound::{Sample, SampleFormat, WavReader};
use openlab_core::{Frame, MAX_TIMELINE_FRAMES};
use std::{fs::File, io::BufReader, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WavInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: Frame,
}

pub struct WavInput {
    reader: WavReader<BufReader<File>>,
    info: WavInfo,
    position: Frame,
}

impl WavInput {
    pub fn open(path: &Path) -> Result<Self> {
        let reader =
            WavReader::open(path).with_context(|| format!("Open WAV {}", path.display()))?;
        let spec = reader.spec();
        validate_format(spec.sample_rate, spec.channels)?;
        ensure!(
            (spec.sample_format == SampleFormat::Float && spec.bits_per_sample == 32)
                || (spec.sample_format == SampleFormat::Int
                    && matches!(spec.bits_per_sample, 8 | 16 | 24 | 32)),
            "Unsupported WAV sample format"
        );
        let frames = Frame::from(reader.duration());
        ensure!(
            (1..=MAX_TIMELINE_FRAMES).contains(&frames),
            "WAV frame count outside the timeline limit"
        );
        let mut input = Self {
            reader,
            info: WavInfo {
                sample_rate: spec.sample_rate,
                channels: spec.channels,
                frames,
            },
            position: 0,
        };
        // Validate the declared data length without reading a long source into memory.
        let mut tail = [[0.0; 2]];
        input
            .read_at(frames - 1, &mut tail)
            .with_context(|| format!("Truncated WAV {}", path.display()))?;
        Ok(input)
    }

    pub fn info(&self) -> WavInfo {
        self.info
    }

    pub fn read_at(&mut self, start: Frame, into: &mut [[f32; 2]]) -> Result<()> {
        ensure!(
            start <= self.info.frames && into.len() as Frame <= self.info.frames - start,
            "WAV read exceeds the source media"
        );
        if into.is_empty() {
            return Ok(());
        }
        if start != self.position {
            self.reader.seek(u32::try_from(start)?)?;
        }
        let spec = self.reader.spec();
        match spec.sample_format {
            SampleFormat::Float => self.decode(into, |sample: f32| sample)?,
            SampleFormat::Int => {
                let scale = (1_u32 << (spec.bits_per_sample - 1)) as f32;
                self.decode(into, |sample: i32| sample as f32 / scale)?;
            }
        }
        self.position = start + into.len() as Frame;
        Ok(())
    }

    fn decode<S: Sample>(
        &mut self,
        into: &mut [[f32; 2]],
        as_float: impl Fn(S) -> f32,
    ) -> Result<()> {
        let mut samples = self.reader.samples();
        for frame in into {
            let left = as_float(samples.next().context("Missing WAV sample")??);
            let right = if self.info.channels == 2 {
                as_float(samples.next().context("Missing WAV sample")??)
            } else {
                left
            };
            *frame = [left, right];
        }
        Ok(())
    }
}
