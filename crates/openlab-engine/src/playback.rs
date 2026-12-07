use super::*;
use anyhow::{bail, ensure};
use cpal::{FromSample, SizedSample, traits::StreamTrait};
use mix::{BLOCK, Mixer};
use openlab_core::TrackKind;
use openlab_project::{RenderClip, RenderTrack, WavInput};
use rtrb::{Consumer, Producer, RingBuffer};
use std::time::Instant;

pub(super) fn play_file(
    path: PathBuf,
    gain: f32,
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
            inserts: Vec::new(),
            gain_points: Vec::new(),
            gain_db: 0.0,
            pan: 0.0,
            output: None,
            end: info.frames,
        }],
    };
    play(path, timeline, gain, stop, stats)
}

pub(super) fn play(
    path: PathBuf,
    timeline: Timeline,
    gain: f32,
    stop: Arc<AtomicBool>,
    stats: Arc<StreamStats>,
) -> Result<Report> {
    ensure!(
        (0.0..=1.0).contains(&gain),
        "Monitor gain must be within 0–1"
    );
    let device = cpal::default_host()
        .default_output_device()
        .context("No default audio output")?;
    let spec = device.default_output_config()?;
    ensure!(
        timeline.sample_rate == spec.sample_rate(),
        "Audio is {} Hz and the Windows output is {} Hz. Choose a matching Windows output format.",
        timeline.sample_rate,
        spec.sample_rate()
    );
    let mut mixer = Mixer::open(timeline)?;
    mixer.preroll(|| stop.load(Relaxed))?;
    if stop.load(Relaxed) {
        return Ok(stats.report(name(&device), &spec.config(), path));
    }
    let (mut producer, consumer) = RingBuffer::new((mixer.rate as usize / 4).max(2 * BLOCK));
    let drain_ns = Arc::new(AtomicU64::new(0));
    let underrun = Arc::new(AtomicBool::new(false));
    let config = spec.config();
    let source = OutputFeed {
        consumer,
        length: mixer.length(),
        stats: Arc::clone(&stats),
        underrun: Arc::clone(&underrun),
        drain_ns: Arc::clone(&drain_ns),
    };
    let mut ready = false;
    refill(&mut mixer, &mut producer, &mut ready, gain)?;
    let stream = open_output(&device, &spec, source)?;
    stream.play()?;

    let mut last_progress = Instant::now();
    let mut last_frames = 0;
    let mut drain_deadline = None;
    while !stop.load(Relaxed) && !stats.failed.load(Relaxed) && !underrun.load(Relaxed) {
        refill(&mut mixer, &mut producer, &mut ready, gain)?;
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
    finished: &mut bool,
    gain: f32,
) -> Result<()> {
    let mut block = [[0.0; 2]; BLOCK];
    while !*finished && queue.slots() >= BLOCK {
        let count = mixer.read(&mut block)?;
        for &frame in &block[..count] {
            // This thread is the single producer, and the callback can only free slots.
            debug_assert!(queue.slots() > 0);
            let _ = queue.push(frame.map(|s| s * gain));
        }
        *finished = count < BLOCK;
    }
    Ok(())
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
    spec: &cpal::SupportedStreamConfig,
    feed: impl OutputSource,
) -> Result<cpal::Stream> {
    macro_rules! stream {
        ($sample:ty) => {
            output_stream::<$sample, _>(device, spec.config(), feed)
        };
    }
    use cpal::SampleFormat::*;
    match spec.sample_format() {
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
