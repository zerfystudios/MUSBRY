use super::*;
use anyhow::{bail, ensure};
use cpal::{FromSample, SizedSample, traits::StreamTrait};
use openlab_project::Wave;
use std::time::Instant;

pub(super) fn play(path: PathBuf, stop: Arc<AtomicBool>) -> Result<Report> {
    let wave = Arc::new(Wave::read(&path)?);
    let device = cpal::default_host()
        .default_output_device()
        .context("No default audio output")?;
    let spec = device.default_output_config()?;
    ensure!(
        wave.sample_rate == spec.sample_rate(),
        "WAV is {} Hz and the Windows output is {} Hz. Choose a matching Windows output format.",
        wave.sample_rate,
        spec.sample_rate()
    );
    let stats = Arc::new(StreamStats::default());
    let drain_ns = Arc::new(AtomicU64::new(0));
    let config = spec.config();
    let stream = open_output(&device, &spec, &wave, &stats, &drain_ns)?;
    stream.play()?;

    let mut last_progress = Instant::now();
    let mut last_frames = 0;
    let mut drain_deadline = None;
    while !stop.load(Relaxed) && !stats.failed.load(Relaxed) {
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
        !stats.failed.load(Relaxed),
        "The audio output stream failed"
    );
    Ok(stats.report(name(&device), &config, path))
}

fn open_output(
    device: &cpal::Device,
    spec: &cpal::SupportedStreamConfig,
    wave: &Arc<Wave>,
    stats: &Arc<StreamStats>,
    drain_ns: &Arc<AtomicU64>,
) -> Result<cpal::Stream> {
    macro_rules! stream {
        ($sample:ty) => {
            output_stream::<$sample>(device, spec.config(), wave, stats, drain_ns)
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

fn output_stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    wave: &Arc<Wave>,
    stats: &Arc<StreamStats>,
    drain_ns: &Arc<AtomicU64>,
) -> Result<cpal::Stream> {
    let channels = usize::from(config.channels);
    let rate = u64::from(config.sample_rate);
    let (wave, stats, errors, drain_ns) = (
        Arc::clone(wave),
        Arc::clone(stats),
        Arc::clone(stats),
        Arc::clone(drain_ns),
    );
    let mut source = 0;
    let mut played = 0;
    let mut peak = 0.0_f32;
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], info| {
            let block_frames = data.len() / channels;
            let timestamp = info.timestamp();
            stats.observe_block(
                block_frames,
                timestamp.playback.as_nanos(),
                timestamp.callback.as_nanos(),
            );
            data.fill(T::from_sample_(0.0));
            if drain_ns.load(Relaxed) != 0 {
                return;
            }
            for frame in data.chunks_exact_mut(channels) {
                let width = usize::from(wave.channels);
                let Some(input) = wave.samples.get(source..source + width) else {
                    break;
                };
                let (left, right) = stereo(input);
                if channels == 1 {
                    let mono = left * 0.5 + right * 0.5;
                    let mono = mono.clamp(-1.0, 1.0);
                    frame[0] = T::from_sample_(mono);
                    peak = peak.max(mono.abs());
                } else {
                    let left = left.clamp(-1.0, 1.0);
                    let right = right.clamp(-1.0, 1.0);
                    frame[0] = T::from_sample_(left);
                    frame[1] = T::from_sample_(right);
                    peak = peak.max(left.abs()).max(right.abs());
                }
                source += width;
                played += 1;
            }
            stats.frames.store(played, Relaxed);
            stats.peak_bits.store(u64::from(peak.to_bits()), Relaxed);
            if source == wave.samples.len() && block_frames > 0 {
                let lead = timestamp.playback.duration_since(timestamp.callback);
                let block_ns = block_frames as u64 * 1_000_000_000 / rate;
                let lead_ns = lead.as_nanos().min(STALL.as_nanos()) as u64;
                drain_ns.store(lead_ns + block_ns, Relaxed);
            }
        },
        move |_| errors.failed.store(true, Relaxed),
        Some(STALL),
    )?)
}

fn stereo(frame: &[f32]) -> (f32, f32) {
    let left = finite_sample(frame[0]);
    let right = frame.get(1).map_or(left, |&sample| finite_sample(sample));
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::stereo;

    #[test]
    fn duplicates_mono_and_preserves_stereo_with_finite_output() {
        assert_eq!(stereo(&[0.25]), (0.25, 0.25));
        assert_eq!(stereo(&[-0.5, 0.25]), (-0.5, 0.25));
        assert_eq!(stereo(&[f32::NAN, 1.25]), (0.0, 1.25));
    }
}
