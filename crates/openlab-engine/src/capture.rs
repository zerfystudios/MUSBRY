use super::*;
use anyhow::{bail, ensure};
use cpal::{FromSample, SizedSample, traits::StreamTrait};
use live::RecordClock;
use openlab_core::MAX_TIMELINE_FRAMES;
use openlab_project::{MAX_CHANNELS, RecordingWav, validate_format};
use rtrb::{Producer, RingBuffer};
use std::time::Instant;

pub(super) fn record(
    path: PathBuf,
    options: CaptureOptions,
    expected_rate: Option<u32>,
    stop: Arc<AtomicBool>,
    stats: Arc<StreamStats>,
    clock: Option<Arc<RecordClock>>,
) -> Result<Report> {
    let (device, spec) = input_device(options.input)?;
    let mut format = spec.config();
    format.channels = format.channels.min(MAX_CHANNELS);
    validate_format(format.sample_rate, format.channels)?;
    if let Some(rate) = expected_rate {
        ensure!(
            format.sample_rate == rate,
            "The Windows input is {} Hz. This project needs {rate} Hz. Change the Windows input format before recording.",
            format.sample_rate
        );
    }
    let target = options.duration.as_nanos() * u128::from(format.sample_rate) / 1_000_000_000;
    ensure!(
        (1..=u128::from(MAX_TIMELINE_FRAMES)).contains(&target),
        "Capture length is outside the supported RIFF WAV frame range"
    );
    let target = target as u64;
    let (producer, mut consumer) = RingBuffer::new(format.sample_rate as usize);
    let stream = open_input(&device, &spec, producer, target, &stats, &stop, clock)?;
    let mut writer = RecordingWav::create(&path, format.sample_rate, format.channels)?;
    stream.play().with_context(|| retained_at(&path))?;

    let mut written = 0;
    let mut last_progress = Instant::now();
    let mut checkpoint_at = Instant::now();
    let write_result = (|| -> Result<()> {
        while written < target && !stop.load(Relaxed) && !stats.failed.load(Relaxed) {
            // Bound each drain so stop and checkpoint processing get time on a fast producer.
            let before = written;
            for _ in 0..4096 {
                let Ok(frame) = consumer.pop() else { break };
                writer.write(frame)?;
                written += 1;
            }
            if written != before {
                last_progress = Instant::now();
            }
            ensure!(
                last_progress.elapsed() < STALL,
                "The audio input stopped delivering frames"
            );
            if checkpoint_at.elapsed() >= Duration::from_secs(1) {
                writer.checkpoint()?;
                checkpoint_at = Instant::now();
            }
            if written < target {
                thread::sleep(WORKER_POLL);
            }
        }
        Ok(())
    })();

    // WASAPI joins its callback thread at stream drop. The remaining complete frames are now stable.
    drop(stream);
    let result = write_result.and_then(|()| {
        while let Ok(frame) = consumer.pop() {
            writer.write(frame)?;
            written += 1;
        }
        Ok(())
    });
    let finish = writer.finish();
    result.and(finish).with_context(|| retained_at(&path))?;
    if stats.failed.load(Relaxed) {
        bail!(
            "Audio input failed or the recording queue filled after {written} frames. {}",
            retained_at(&path)
        );
    }
    ensure!(
        written > 0,
        "No audio frames were captured. {}",
        retained_at(&path)
    );
    Ok(stats.report(name(&device), &format, path))
}

fn open_input(
    device: &cpal::Device,
    spec: &cpal::SupportedStreamConfig,
    producer: Producer<[f32; 2]>,
    target: u64,
    stats: &Arc<StreamStats>,
    stop: &Arc<AtomicBool>,
    clock: Option<Arc<RecordClock>>,
) -> Result<cpal::Stream> {
    macro_rules! stream {
        ($sample:ty) => {
            input_stream::<$sample>(device, spec.config(), producer, target, stats, stop, clock)
        };
    }
    use cpal::SampleFormat::*;
    match spec.sample_format() {
        F32 => stream!(f32),
        I16 => stream!(i16),
        I24 => stream!(cpal::I24),
        I32 => stream!(i32),
        U8 => stream!(u8),
        format => bail!("Unsupported capture sample format {format}"),
    }
}

fn input_stream<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut producer: Producer<[f32; 2]>,
    target: u64,
    stats: &Arc<StreamStats>,
    stop: &Arc<AtomicBool>,
    clock: Option<Arc<RecordClock>>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let rate = u128::from(config.sample_rate);
    let (stats, errors, stop) = (Arc::clone(stats), Arc::clone(stats), Arc::clone(stop));
    let mut frames = 0;
    let mut peak = 0.0_f32;
    Ok(device.build_input_stream(
        config,
        move |data: &[T], info| {
            if stop.load(Relaxed) || stats.failed.load(Relaxed) || frames == target {
                return;
            }
            let timestamp = info.timestamp();
            let time = timestamp.capture.as_nanos();
            let block = data.len() / channels;
            let skip = if frames == 0
                && let Some(clock) = &clock
            {
                clock.input_ready.store(true, Relaxed);
                match clock.playback_ns.load(Relaxed) {
                    0 => return,
                    u64::MAX => 0,
                    starts => ((u128::from(starts).saturating_sub(time) * rate)
                        .div_ceil(1_000_000_000))
                    .min(block as u128) as usize,
                }
            } else {
                0
            };
            stats.observe_block(
                block - skip,
                time + skip as u128 * 1_000_000_000 / rate,
                timestamp.callback.as_nanos(),
            );
            let mut levels = [0.0_f32; 2];
            for input in data
                .chunks_exact(channels)
                .skip(skip)
                .take((target - frames) as usize)
            {
                let frame = [
                    finite_sample(f32::from_sample_(input[0])),
                    input
                        .get(1)
                        .map_or(0.0, |&sample| finite_sample(f32::from_sample_(sample))),
                ];
                if producer.push(frame).is_err() {
                    stats.failed.store(true, Relaxed);
                    break;
                }
                levels[0] = levels[0].max(frame[0].abs());
                levels[1] = levels[1].max(frame[1].abs());
                frames += 1;
            }
            stats.publish_levels(levels);
            peak = peak.max(levels[0]).max(levels[1]);
            stats.frames.store(frames, Relaxed);
            stats.peak_bits.store(u64::from(peak.to_bits()), Relaxed);
        },
        move |_| errors.failed.store(true, Relaxed),
        Some(STALL),
    )?)
}
