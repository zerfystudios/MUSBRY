use super::*;
use anyhow::{bail, ensure};
use cpal::{FromSample, SizedSample, traits::StreamTrait};
use devices::{CaptureChannels, stream_config};
use live::RecordClock;
use monitor::MonitorSend;
use openlab_core::MAX_TIMELINE_FRAMES;
use openlab_dsp::Resampler;
use openlab_project::{RecordingWav, validate_format};
use rtrb::{Consumer, Producer, RingBuffer};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Route {
    pub routing: AudioRouting,
    pub clock: Option<Arc<RecordClock>>,
    pub monitor: Option<MonitorSend>,
}

pub(super) fn record(
    path: PathBuf,
    options: CaptureOptions,
    project_rate: Option<u32>,
    stop: Arc<AtomicBool>,
    stats: Arc<StreamStats>,
    route: Route,
) -> Result<Report> {
    let (device, spec) = route.routing.device(options.input)?;
    let buffer = match options.input {
        Input::Default => route.routing.input_buffer,
        Input::OutputLoopback => None,
    };
    let mut format = spec.config();
    let channels = CaptureChannels::new(format.channels, route.routing.mono_channel)?;
    format.channels = channels.count();
    let native_rate = format.sample_rate;
    validate_format(native_rate, format.channels)?;
    format.sample_rate = project_rate.unwrap_or(native_rate);
    validate_format(format.sample_rate, format.channels)?;
    let target = options.duration.as_nanos() * u128::from(format.sample_rate) / 1_000_000_000;
    ensure!(
        (1..=u128::from(MAX_TIMELINE_FRAMES)).contains(&target),
        "Capture length is outside the supported RIFF WAV frame range"
    );
    let length = CaptureLength {
        channels,
        buffer,
        input_frames: (target as u64 * u64::from(native_rate))
            .div_ceil(u64::from(format.sample_rate)),
        file_frames: target as u64,
        file_rate: format.sample_rate,
    };
    let converter = (native_rate != format.sample_rate)
        .then(|| Resampler::new(native_rate, format.sample_rate))
        .transpose()?;
    let (producer, mut consumer) = RingBuffer::new(native_rate as usize);
    let stream = open_input(&device, &spec, Some(producer), length, &stats, &stop, route)?;
    stats.set_period(&stream);
    let mut output = CaptureFile {
        writer: RecordingWav::create(&path, format.sample_rate, format.channels)?,
        converter,
        written: 0,
        limit: length.file_frames,
    };
    stream.play().with_context(|| retained_at(&path))?;

    let mut received = 0;
    let mut buffer = [[0.; 2]; 4096];
    let mut last_progress = Instant::now();
    let mut checkpoint_at = Instant::now();
    let write_result = (|| -> Result<()> {
        while received < length.input_frames && !stop.load(Relaxed) && !stats.failed.load(Relaxed) {
            // Bound each drain so stop and checkpoint processing get time on a fast producer.
            let count = output.drain(&mut consumer, &mut buffer)?;
            received += count as u64;
            if count > 0 {
                last_progress = Instant::now();
            }
            ensure!(
                last_progress.elapsed() < STALL,
                "The audio input stopped delivering frames"
            );
            if checkpoint_at.elapsed() >= Duration::from_secs(1) {
                output.writer.checkpoint()?;
                checkpoint_at = Instant::now();
            }
            if received < length.input_frames {
                thread::sleep(WORKER_POLL);
            }
        }
        Ok(())
    })();

    // WASAPI joins its callback thread at stream drop. The remaining complete frames are now stable.
    drop(stream);
    let result = write_result.and_then(|()| {
        while output.drain(&mut consumer, &mut buffer)? > 0 {}
        Ok(())
    });
    let finish = output.finish(result.is_ok());
    let written = result.and(finish).with_context(|| retained_at(&path))?;
    stats.frames.store(written, Relaxed);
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

#[derive(Clone, Copy)]
struct CaptureLength {
    channels: CaptureChannels,
    buffer: Option<u32>,
    input_frames: u64,
    file_frames: u64,
    file_rate: u32,
}

struct CaptureFile {
    writer: RecordingWav,
    converter: Option<Resampler>,
    written: u64,
    limit: u64,
}

impl CaptureFile {
    fn drain(&mut self, input: &mut Consumer<[f32; 2]>, buffer: &mut [[f32; 2]]) -> Result<usize> {
        let mut count = 0;
        for frame in buffer.iter_mut() {
            let Ok(sample) = input.pop() else { break };
            *frame = sample;
            count += 1;
        }
        if count > 0 {
            let Self {
                writer,
                converter,
                written,
                limit,
            } = self;
            let mut write = |frame| write_frame(writer, frame, written, *limit);
            if let Some(converter) = converter {
                converter.process(&buffer[..count], write)?;
            } else {
                for &frame in &buffer[..count] {
                    write(frame)?;
                }
            }
        }
        Ok(count)
    }

    fn finish(mut self, flush: bool) -> Result<u64> {
        let resampled = if flush && let Some(converter) = &mut self.converter {
            converter
                .finish(|frame| write_frame(&mut self.writer, frame, &mut self.written, self.limit))
        } else {
            Ok(())
        };
        let finalized = self.writer.finish();
        resampled.and(finalized).map(|()| self.written)
    }
}

fn write_frame(
    writer: &mut RecordingWav,
    frame: [f32; 2],
    written: &mut u64,
    limit: u64,
) -> Result<()> {
    if *written < limit {
        writer.write(frame)?;
        *written += 1;
    }
    Ok(())
}

pub(super) fn open_monitor_input(
    device: &cpal::Device,
    spec: &cpal::SupportedStreamConfig,
    channels: CaptureChannels,
    buffer: Option<u32>,
    monitor: MonitorSend,
    stats: &Arc<StreamStats>,
    stop: &Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    let length = CaptureLength {
        channels,
        buffer,
        input_frames: u64::MAX,
        file_frames: u64::MAX,
        file_rate: spec.sample_rate(),
    };
    let stream = open_input(
        device,
        spec,
        None,
        length,
        stats,
        stop,
        Route {
            routing: AudioRouting::default(),
            clock: None,
            monitor: Some(monitor),
        },
    )?;
    stats.set_period(&stream);
    Ok(stream)
}

fn open_input(
    device: &cpal::Device,
    spec: &cpal::SupportedStreamConfig,
    producer: Option<Producer<[f32; 2]>>,
    length: CaptureLength,
    stats: &Arc<StreamStats>,
    stop: &Arc<AtomicBool>,
    route: Route,
) -> Result<cpal::Stream> {
    let monitor_control = route
        .monitor
        .as_ref()
        .map(|monitor| Arc::clone(&monitor.control));
    macro_rules! stream {
        ($sample:ty) => {
            input_stream::<$sample>(
                device,
                stream_config(spec, length.buffer),
                producer,
                length,
                stats,
                stop,
                route,
            )
        };
    }
    use cpal::SampleFormat::*;
    let stream = match spec.sample_format() {
        F32 => stream!(f32),
        I16 => stream!(i16),
        I24 => stream!(cpal::I24),
        I32 => stream!(i32),
        U8 => stream!(u8),
        format => bail!("Unsupported capture sample format {format}"),
    }?;
    if let Some(control) = monitor_control {
        control.set_input_period(&stream);
    }
    Ok(stream)
}

fn input_stream<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut producer: Option<Producer<[f32; 2]>>,
    length: CaptureLength,
    stats: &Arc<StreamStats>,
    stop: &Arc<AtomicBool>,
    Route {
        clock, mut monitor, ..
    }: Route,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let rate = u128::from(config.sample_rate);
    let native_rate = u64::from(config.sample_rate);
    let (stats, errors, stop) = (Arc::clone(stats), Arc::clone(stats), Arc::clone(stop));
    if let Some(sender) = &monitor {
        sender.begin(config.sample_rate);
    }
    let mut frames = 0;
    let mut peak = 0.0_f32;
    Ok(device.build_input_stream(
        config,
        move |data: &[T], info| {
            if stop.load(Relaxed) || stats.failed.load(Relaxed) || frames == length.input_frames {
                return;
            }
            let timestamp = info.timestamp();
            let time = timestamp.capture.as_nanos();
            let block = data.len() / channels;
            if let Some(sender) = &monitor {
                sender.block(block);
            }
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
                .take((length.input_frames - frames) as usize)
            {
                let frame = length.channels.read(input);
                if let Some(producer) = &mut producer
                    && producer.push(frame).is_err()
                {
                    stats.failed.store(true, Relaxed);
                    break;
                }
                if let Some(sender) = &mut monitor {
                    // In pair mode the tuner uses the first channel of the dry take.
                    sender.push(frame[0]);
                }
                levels[0] = levels[0].max(frame[0].abs());
                levels[1] = levels[1].max(frame[1].abs());
                frames += 1;
            }
            stats.publish_levels(levels);
            peak = peak.max(levels[0]).max(levels[1]);
            let file_frames = if native_rate == u64::from(length.file_rate) {
                frames.min(length.file_frames)
            } else {
                (frames * u64::from(length.file_rate) / native_rate).min(length.file_frames)
            };
            stats.frames.store(file_frames, Relaxed);
            stats.peak_bits.store(u64::from(peak.to_bits()), Relaxed);
        },
        move |_| errors.failed.store(true, Relaxed),
        Some(STALL),
    )?)
}
