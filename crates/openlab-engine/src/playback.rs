use super::*;
use anyhow::{bail, ensure};
use cpal::{FromSample, SizedSample, traits::StreamTrait};
use mix::{BLOCK, Mixer};
use openlab_core::TrackKind;
use openlab_dsp::{Resampler, resampled_frames};
use openlab_project::{RenderClip, RenderTrack, WavInput};
use rtrb::{Consumer, Producer, RingBuffer};
use std::time::Instant;

impl AudioRouting {
    pub fn audition_file(&self, path: PathBuf, gain: f32) -> Result<Operation> {
        let routing = self.clone();
        Operation::start(move |stop, stats| play_file(path, gain, &routing, stop, stats))
    }

    pub fn audition_mix(&self, path: PathBuf, timeline: Timeline, gain: f32) -> Result<Operation> {
        let routing = self.clone();
        Operation::start(move |stop, stats| play(path, timeline, gain, &routing, stop, stats))
    }
}

pub(super) fn play_file(
    path: PathBuf,
    gain: f32,
    routing: &AudioRouting,
    stop: Arc<AtomicBool>,
    stats: Arc<StreamStats>,
) -> Result<Report> {
    let info = WavInput::open(&path)?.info();
    let timeline = Timeline {
        sample_rate: info.sample_rate,
        start: 0,
        end: info.frames,
        tracks: vec![RenderTrack {
            kind: TrackKind::Audio,
            clips: vec![RenderClip {
                path: path.clone(),
                start: 0,
                frames: info.frames,
                source_start: 0,
                source_frames: info.frames,
                fade_in: 0,
                fade_out: 0,
                channels: info.channels,
            }],
            notes: Vec::new(),
            drums: None,
            inserts: Vec::new(),
            gain_points: Vec::new(),
            gain_db: 0.0,
            pan: 0.0,
            output: None,
            end: info.frames,
        }],
    };
    play(path, timeline, gain, routing, stop, stats)
}

pub(super) fn play(
    path: PathBuf,
    timeline: Timeline,
    gain: f32,
    routing: &AudioRouting,
    stop: Arc<AtomicBool>,
    stats: Arc<StreamStats>,
) -> Result<Report> {
    ensure!(
        (0.0..=1.0).contains(&gain),
        "Monitor gain must be within 0–1"
    );
    let (device, spec) = routing.device(Input::OutputLoopback)?;
    let device_rate = spec.sample_rate();
    let mut mixer = Mixer::open(timeline)?;
    mixer.preroll(|| stop.load(Relaxed))?;
    if stop.load(Relaxed) {
        return Ok(stats.report(name(&device), &spec.config(), path));
    }
    let (mut producer, consumer) = RingBuffer::new((device_rate as usize / 4).max(2 * BLOCK));
    let drain_ns = Arc::new(AtomicU64::new(0));
    let underrun = Arc::new(AtomicBool::new(false));
    let config = devices::stream_config(&spec, routing.output_buffer);
    let source = OutputFeed {
        consumer,
        length: resampled_frames(mixer.length(), mixer.rate, device_rate),
        stats: Arc::clone(&stats),
        underrun: Arc::clone(&underrun),
        drain_ns: Arc::clone(&drain_ns),
    };
    let mut output = RateBuffer::new(mixer.rate, device_rate)?;
    refill(&mut mixer, &mut producer, &mut output, gain)?;
    let stream = open_output(&device, config, spec.sample_format(), source)?;
    stats.set_period(&stream);
    stream.play()?;

    let mut last_progress = Instant::now();
    let mut last_frames = 0;
    let mut drain_deadline = None;
    while !stop.load(Relaxed) && !stats.failed.load(Relaxed) && !underrun.load(Relaxed) {
        refill(&mut mixer, &mut producer, &mut output, gain)?;
        let frames = stats.frames.load(Relaxed);
        if frames != last_frames {
            last_frames = frames;
            last_progress = Instant::now();
        }
        let remaining = drain_ns.load(Relaxed);
        if remaining != 0 {
            let deadline = drain_deadline
                .get_or_insert_with(|| Instant::now() + Duration::from_nanos(remaining));
            if Instant::now() >= *deadline {
                break;
            }
        } else {
            ensure!(
                last_progress.elapsed() < STALL,
                "The audio output stopped requesting frames"
            );
        }
        thread::sleep(WORKER_POLL);
    }
    drop(stream);
    ensure!(
        !underrun.load(Relaxed),
        "Playback stopped because the disk read-ahead queue ran dry"
    );
    ensure!(
        !stats.failed.load(Relaxed),
        "The audio output stream failed"
    );
    Ok(stats.report(name(&device), &config, path))
}

fn refill(
    mixer: &mut Mixer,
    queue: &mut Producer<[f32; 2]>,
    output: &mut RateBuffer,
    gain: f32,
) -> Result<()> {
    let mut block = [[0.0; 2]; BLOCK];
    while queue.slots() > 0 {
        if let Some(frame) = output.next() {
            let _ = queue.push(frame.map(|s| s * gain));
        } else if output.finished() {
            break;
        } else {
            let count = mixer.read(&mut block)?;
            output.submit(&block[..count], count < BLOCK)?;
        }
    }
    Ok(())
}

/// A worker-side block buffer that passes native-rate frames through without filtering.
pub(super) struct RateBuffer {
    converter: Option<Resampler>,
    frames: Vec<[f32; 2]>,
    next: usize,
    finished: bool,
}

impl RateBuffer {
    pub(super) fn new(source_rate: u32, device_rate: u32) -> Result<Self> {
        let converter = (source_rate != device_rate)
            .then(|| Resampler::new(source_rate, device_rate))
            .transpose()?;
        Ok(Self {
            converter,
            frames: Vec::new(),
            next: 0,
            finished: false,
        })
    }

    pub(super) fn reset(&mut self) {
        self.frames.clear();
        self.next = 0;
        self.finished = false;
        if let Some(converter) = &mut self.converter {
            converter.reset();
        }
    }

    pub(super) fn next(&mut self) -> Option<[f32; 2]> {
        let frame = *self.frames.get(self.next)?;
        self.next += 1;
        Some(frame)
    }

    pub(super) fn finished(&self) -> bool {
        self.finished && self.next == self.frames.len()
    }

    pub(super) fn submit(&mut self, frames: &[[f32; 2]], finish: bool) -> Result<()> {
        debug_assert_eq!(self.next, self.frames.len());
        self.frames.clear();
        self.next = 0;
        self.finished = finish;
        if let Some(converter) = &mut self.converter {
            let mut emit = |frame| {
                self.frames.push(frame);
                Ok(())
            };
            converter.process(frames, &mut emit)?;
            if finish {
                converter.finish(emit)?;
            }
        } else {
            self.frames.extend_from_slice(frames);
        }
        Ok(())
    }
}

struct OutputFeed {
    consumer: Consumer<[f32; 2]>,
    length: u64,
    stats: Arc<StreamStats>,
    underrun: Arc<AtomicBool>,
    drain_ns: Arc<AtomicU64>,
}

pub(super) fn open_output(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    format: cpal::SampleFormat,
    feed: impl OutputSource,
) -> Result<cpal::Stream> {
    macro_rules! stream {
        ($sample:ty) => {
            output_stream::<$sample, _>(device, config, feed)
        };
    }
    use cpal::SampleFormat::*;
    match format {
        F32 => stream!(f32),
        I16 => stream!(i16),
        I24 => stream!(cpal::I24),
        I32 => stream!(i32),
        U8 => stream!(u8),
        format => bail!("Unsupported playback sample format {format}"),
    }
}

pub(super) fn write_frame<T: SizedSample + FromSample<f32>>(
    output: &mut [T],
    [left, right]: [f32; 2],
    levels: &mut [f32; 2],
) {
    if output.len() == 1 {
        let mono = (left * 0.5 + right * 0.5).clamp(-1.0, 1.0);
        output[0] = T::from_sample_(mono);
        levels[0] = levels[0].max(mono.abs());
    } else {
        for ((sample, level), value) in output.iter_mut().zip(levels).zip([left, right]) {
            let value = value.clamp(-1.0, 1.0);
            *sample = T::from_sample_(value);
            *level = level.max(value.abs());
        }
    }
}

pub(super) trait OutputSource: Send + 'static {
    fn stats(&self) -> &Arc<StreamStats>;

    fn render<T: SizedSample + FromSample<f32>>(
        &mut self,
        data: &mut [T],
        channels: usize,
        rate: u64,
        info: &cpal::OutputCallbackInfo,
    );
}

fn output_stream<T: SizedSample + FromSample<f32>, S: OutputSource>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut feed: S,
) -> Result<cpal::Stream> {
    let channels = usize::from(config.channels);
    let rate = u64::from(config.sample_rate);
    let errors = Arc::clone(feed.stats());
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], info| feed.render(data, channels, rate, info),
        move |_| errors.failed.store(true, Relaxed),
        Some(STALL),
    )?)
}

impl OutputSource for OutputFeed {
    fn stats(&self) -> &Arc<StreamStats> {
        &self.stats
    }

    fn render<T: SizedSample + FromSample<f32>>(
        &mut self,
        data: &mut [T],
        channels: usize,
        rate: u64,
        info: &cpal::OutputCallbackInfo,
    ) {
        let feed = self;
        let mut played = feed.stats.frames.load(Relaxed);
        let mut peak = f32::from_bits(feed.stats.peak_bits.load(Relaxed) as u32);

        let block_frames = data.len() / channels;
        let timestamp = info.timestamp();
        feed.stats.observe_block(
            block_frames,
            timestamp.playback.as_nanos(),
            timestamp.callback.as_nanos(),
        );
        data.fill(T::from_sample_(0.0));
        if feed.drain_ns.load(Relaxed) != 0 || feed.underrun.load(Relaxed) {
            return;
        }
        let mut levels = [0.0_f32; 2];
        for output in data
            .chunks_exact_mut(channels)
            .take((feed.length - played) as usize)
        {
            let Ok([left, right]) = feed.consumer.pop() else {
                feed.underrun.store(true, Relaxed);
                break;
            };
            write_frame(output, [left, right], &mut levels);
            played += 1;
        }
        peak = peak.max(levels[0]).max(levels[1]);
        feed.stats.publish_levels(levels);
        feed.stats.frames.store(played, Relaxed);
        feed.stats
            .peak_bits
            .store(u64::from(peak.to_bits()), Relaxed);
        if played == feed.length && block_frames > 0 {
            let lead = timestamp.playback.duration_since(timestamp.callback);
            let block_ns = block_frames as u64 * 1_000_000_000 / rate;
            let lead_ns = lead.as_nanos().min(STALL.as_nanos()) as u64;
            feed.drain_ns.store(lead_ns + block_ns, Relaxed);
        }
    }
}
