#![forbid(unsafe_code)]

mod preset;
pub use preset::{read_named_preset, read_preset, write_preset};
mod peaks;
pub use peaks::{PeakSource, WavePeaks};
mod session;
mod stream;

pub use session::{
    AssetTarget, LiveTimeline, OpenedProject, Project, RenderClip, RenderDrum, RenderTrack,
    Timeline,
};
pub use stream::{WavInfo, WavInput};

use anyhow::{Context, Result, ensure};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use std::{
    fs::{File, OpenOptions},
    io::BufWriter,
    path::Path,
};

/// The M0 recorder and audition buffer share this bound. Long assets need streaming in M1.
pub const MAX_SECONDS: u32 = 30;
pub const MAX_CHANNELS: u16 = 2;

pub struct Wave {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl Wave {
    pub fn read(path: &Path) -> Result<Self> {
        let mut reader =
            WavReader::open(path).with_context(|| format!("Open WAV {}", path.display()))?;
        let spec = reader.spec();
        validate_format(spec.sample_rate, spec.channels)?;
        ensure!(reader.duration() > 0, "The WAV contains no audio frames");
        ensure!(
            reader.duration() <= spec.sample_rate * MAX_SECONDS,
            "The audition window supports WAV files up to {MAX_SECONDS} seconds"
        );

        let samples: Vec<_> = match spec.sample_format {
            SampleFormat::Float => reader.samples::<f32>().collect::<hound::Result<_>>()?,
            SampleFormat::Int => {
                let scale = (1_u32 << (spec.bits_per_sample - 1)) as f32;
                reader
                    .samples::<i32>()
                    .map(|result| result.map(|sample| sample as f32 / scale))
                    .collect::<hound::Result<_>>()?
            }
        };
        Ok(Self {
            sample_rate: spec.sample_rate,
            channels: spec.channels,
            samples,
        })
    }
}

pub fn validate_format(sample_rate: u32, channels: u16) -> Result<()> {
    ensure!(
        (8_000..=192_000).contains(&sample_rate) && (1..=MAX_CHANNELS).contains(&channels),
        "Expected mono or stereo audio at 8–192 kHz, got {channels} channels at {sample_rate} Hz"
    );
    Ok(())
}

pub struct RecordingWav {
    writer: WavWriter<BufWriter<File>>,
    sync_handle: File,
    channels: u16,
}

impl RecordingWav {
    pub fn create(path: &Path, sample_rate: u32, channels: u16) -> Result<Self> {
        validate_format(sample_rate, channels)?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .with_context(|| format!("Create a new WAV at {}", path.display()))?;
        Self::from_file(file, sample_rate, channels)
    }

    pub fn from_file(file: File, sample_rate: u32, channels: u16) -> Result<Self> {
        validate_format(sample_rate, channels)?;
        let sync_handle = file.try_clone()?;
        let writer = WavWriter::new(
            BufWriter::new(file),
            WavSpec {
                channels,
                sample_rate,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            },
        )?;
        Ok(Self {
            writer,
            sync_handle,
            channels,
        })
    }

    pub fn write(&mut self, frame: [f32; 2]) -> Result<()> {
        for sample in &frame[..usize::from(self.channels)] {
            self.writer.write_sample(*sample)?;
        }
        Ok(())
    }

    pub fn checkpoint(&mut self) -> Result<()> {
        self.writer.flush()?;
        self.sync_handle.sync_all()?;
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        self.writer.finalize()?;
        self.sync_handle.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_wav(label: &str) -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "openlab-{label}-{}-{nonce}.wav",
            std::process::id()
        ))
    }

    #[test]
    fn preserves_float_samples_channel_order_and_existing_files() {
        let path = temp_wav("stereo");
        let mut writer = RecordingWav::create(&path, 48_000, 2).unwrap();
        writer.write([0.25, -0.5]).unwrap();
        writer.checkpoint().unwrap();
        assert_eq!(Wave::read(&path).unwrap().samples, [0.25, -0.5]);
        assert!(RecordingWav::create(&path, 48_000, 2).is_err());
        writer.write([-0.125, 1.25]).unwrap();
        writer.finish().unwrap();
        let wave = Wave::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!((wave.sample_rate, wave.channels), (48_000, 2));
        assert_eq!(wave.samples, [0.25, -0.5, -0.125, 1.25]);
    }

    #[test]
    fn malformed_and_empty_files_report_errors() {
        let path = temp_wav("invalid");
        std::fs::write(&path, b"truncated").unwrap();
        assert!(Wave::read(&path).is_err());
        std::fs::remove_file(&path).unwrap();
        RecordingWav::create(&path, 44_100, 1)
            .unwrap()
            .finish()
            .unwrap();
        assert!(Wave::read(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
