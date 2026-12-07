#![forbid(unsafe_code)]

mod analysis;
mod music;
pub use analysis::{MixMetrics, analyze_reference, analyze_timeline};
pub use music::{AudioIdentity, TempoEstimate, TrackKeyEstimate, analyze_audio_identity};
mod capture;
mod drums;
pub use drums::stock_drum_waveform;
mod instrument;
mod key;
pub use key::{VocalKey, VocalKeyEstimate};
mod melody;
pub use melody::extract_melody;
mod live;
pub use live::LivePlayback;
mod mix;
mod monitor;
pub use monitor::{InputMonitor, MonitorStatus};
mod pitch;
mod tune;
pub use tune::{TuneSettings, render_tune};
mod playback;
pub use pitch::{
    PitchAnalysis, PitchEdit, PitchRegion, PitchSettings, Scale, analyze_pitch,
    analyze_vocal_pitch, render_pitch,
};

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait};
pub use mix::{ExportReport, export_wav, export_wav_with_gain};
use openlab_project::Timeline;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub const MAX_SECONDS: u32 = openlab_project::MAX_SECONDS;
pub const WORKER_POLL: Duration = Duration::from_millis(3);
const STALL: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Default,
    OutputLoopback,
}

#[derive(Clone, Copy, Debug)]
pub struct CaptureOptions {
    pub duration: Duration,
    pub input: Input,
}

#[derive(Debug)]
pub struct Report {
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
    pub peak: f32,
    pub callbacks: u64,
    pub min_block: u64,
    pub max_block: u64,
    pub first_frame_ns: u64,
    pub first_callback_ns: u64,
    pub path: PathBuf,
}

#[derive(Default)]
struct StreamStats {
    failed: AtomicBool,
    frames: AtomicU64,
    peak_bits: AtomicU64,
    live_peaks: [std::sync::atomic::AtomicU32; 2],
    callbacks: AtomicU64,
    min_block: AtomicU64,
    max_block: AtomicU64,
    first_frame_ns: AtomicU64,
    first_callback_ns: AtomicU64,
}

impl StreamStats {
    fn publish_levels(&self, levels: [f32; 2]) {
        for (slot, value) in self.live_peaks.iter().zip(levels) {
            slot.fetch_max(value.to_bits(), Relaxed);
        }
    }

    fn observe_block(&self, frames: usize, frame_ns: u128, callback_ns: u128) {
        if frames == 0 {
            return;
        }
        if self.callbacks.fetch_add(1, Relaxed) == 0 {
            self.first_frame_ns.store(frame_ns as u64, Relaxed);
            self.first_callback_ns.store(callback_ns as u64, Relaxed);
            self.min_block.store(frames as u64, Relaxed);
        }
        self.min_block.fetch_min(frames as u64, Relaxed);
        self.max_block.fetch_max(frames as u64, Relaxed);
    }

    fn report(&self, device: String, format: &cpal::StreamConfig, path: PathBuf) -> Report {
        Report {
            device,
            sample_rate: format.sample_rate,
            channels: format.channels,
            frames: self.frames.load(Relaxed),
            peak: f32::from_bits(self.peak_bits.load(Relaxed) as u32),
            callbacks: self.callbacks.load(Relaxed),
            min_block: self.min_block.load(Relaxed),
            max_block: self.max_block.load(Relaxed),
            first_frame_ns: self.first_frame_ns.load(Relaxed),
            first_callback_ns: self.first_callback_ns.load(Relaxed),
            path,
        }
    }
}

pub struct Operation {
    stop: Arc<AtomicBool>,
    stats: Arc<StreamStats>,
    worker: Option<JoinHandle<Result<Report>>>,
}

impl Operation {
    fn start(
        job: impl FnOnce(Arc<AtomicBool>, Arc<StreamStats>) -> Result<Report> + Send + 'static,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(StreamStats::default());
        let worker_stop = Arc::clone(&stop);
        let worker_stats = Arc::clone(&stats);
        let worker = thread::Builder::new()
            .name("openlab-audio-control".into())
            .spawn(move || job(worker_stop, worker_stats))?;
        Ok(Self {
            stop,
            stats,
            worker: Some(worker),
        })
    }

    pub fn record(path: PathBuf, options: CaptureOptions) -> Result<Self> {
        Self::start(move |stop, stats| {
            capture::record(path, options, None, stop, stats, capture::Route::default())
        })
    }

    pub fn record_at_rate(path: PathBuf, options: CaptureOptions, rate: u32) -> Result<Self> {
        Self::start(move |stop, stats| {
            capture::record(
                path,
                options,
                Some(rate),
                stop,
                stats,
                capture::Route::default(),
            )
        })
    }

    pub fn play(path: PathBuf) -> Result<Self> {
        Self::audition_file(path, 1.0)
    }

    pub fn audition_file(path: PathBuf, gain: f32) -> Result<Self> {
        Self::start(move |stop, stats| playback::play_file(path, gain, stop, stats))
    }

    pub fn play_timeline(path: PathBuf, timeline: Timeline) -> Result<Self> {
        Self::audition_mix(path, timeline, 1.0)
    }

    pub fn audition_mix(path: PathBuf, timeline: Timeline, gain: f32) -> Result<Self> {
        Self::start(move |stop, stats| playback::play(path, timeline, gain, stop, stats))
    }

    /// Channel peaks observed by the native stream since the previous meter read.
    pub fn take_levels(&self) -> [f32; 2] {
        self.stats
            .live_peaks
            .each_ref()
            .map(|v| f32::from_bits(v.swap(0, Relaxed)))
    }

    pub fn frames(&self) -> u64 {
        self.stats.frames.load(Relaxed)
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub fn wait(mut self) -> Result<Report> {
        Self::join(
            self.worker
                .take()
                .context("The audio job has already ended")?,
        )
    }

    fn join(worker: JoinHandle<Result<Report>>) -> Result<Report> {
        worker
            .join()
            .map_err(|_| anyhow::anyhow!("Audio worker panicked"))?
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take() {
            let _ = Self::join(worker);
        }
    }
}

pub fn device_names() -> Result<(Vec<String>, Vec<String>)> {
    let host = cpal::default_host();
    let inputs = host.input_devices()?.map(|device| name(&device)).collect();
    let outputs = host.output_devices()?.map(|device| name(&device)).collect();
    Ok((inputs, outputs))
}

pub fn default_format(input: Input) -> Result<(String, u32, u16)> {
    let (device, spec) = input_device(input)?;
    Ok((name(&device), spec.sample_rate(), spec.channels()))
}

fn input_device(input: Input) -> Result<(cpal::Device, cpal::SupportedStreamConfig)> {
    let host = cpal::default_host();
    match input {
        Input::Default => {
            let device = host
                .default_input_device()
                .context("No default audio input")?;
            let spec = device.default_input_config()?;
            Ok((device, spec))
        }
        Input::OutputLoopback => {
            let device = host
                .default_output_device()
                .context("No default audio output")?;
            let spec = device.default_output_config()?;
            Ok((device, spec))
        }
    }
}

fn name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|description| description.name().to_owned())
        .unwrap_or_else(|_| "Unnamed audio endpoint".into())
}

fn retained_at(path: &Path) -> String {
    format!("Check for a partial WAV at {}", path.display())
}

fn finite_sample(sample: f32) -> f32 {
    if sample.is_normal() { sample } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::finite_sample;

    #[test]
    fn meter_collects_separate_channel_peaks_between_reads() {
        let stats = super::StreamStats::default();
        stats.publish_levels([0.6, 0.1]);
        stats.publish_levels([0.2, 0.8]);
        let values = stats
            .live_peaks
            .each_ref()
            .map(|a| f32::from_bits(a.swap(0, std::sync::atomic::Ordering::Relaxed)));
        assert_eq!(values, [0.6, 0.8]);
        stats.publish_levels([0.0, 0.0]);
        assert!(
            stats
                .live_peaks
                .iter()
                .all(|p| p.load(std::sync::atomic::Ordering::Relaxed) == 0)
        );
    }
    #[test]
    fn preserves_float_headroom_and_removes_non_finite_and_subnormal_samples() {
        assert_eq!(finite_sample(1.25), 1.25);
        assert_eq!(finite_sample(-0.25), -0.25);
        assert_eq!(finite_sample(f32::NAN), 0.0);
        assert_eq!(finite_sample(f32::INFINITY), 0.0);
        assert_eq!(finite_sample(f32::from_bits(1)), 0.0);
    }
}
