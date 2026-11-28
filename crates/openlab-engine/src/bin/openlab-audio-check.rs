use anyhow::{Context, Result, bail, ensure};
use openlab_engine::{CaptureOptions, Input, Operation, Report, default_format, device_names};
use openlab_project::{RecordingWav, Wave};
use openlab_testkit::{chirp, locate_chirp};
use std::{
    env,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let path = args.next().map(PathBuf::from);
    let seconds = args.next();
    ensure!(args.next().is_none(), "Too many arguments");
    match (command.as_deref().and_then(|s| s.to_str()), path, seconds) {
        (Some("devices"), None, None) => {
            let (inputs, outputs) = device_names()?;
            println!("Inputs\n{}", inputs.join("\n"));
            println!("Outputs\n{}", outputs.join("\n"));
        }
        (Some("record"), Some(path), seconds) => {
            let seconds = match seconds {
                Some(number) => number.to_str().context("Invalid duration")?.parse()?,
                None => 5,
            };
            report(
                &Operation::record(
                    path,
                    CaptureOptions {
                        duration: Duration::from_secs(seconds),
                        input: Input::Default,
                    },
                )?
                .wait()?,
            );
        }
        (Some("play"), Some(path), None) => report(&Operation::play(path)?.wait()?),
        (Some("loopback"), Some(path), None) => loopback(path, Input::OutputLoopback)?,
        (Some("physical-loopback"), Some(path), None) => loopback(path, Input::Default)?,
        _ => bail!(
            "Usage: openlab-audio-check devices | record NEW.wav [seconds] | play FILE.wav | loopback NEW.wav | physical-loopback NEW.wav"
        ),
    }
    Ok(())
}

fn report(result: &Report) {
    println!(
        "{} | {} Hz | {} ch | {} frames | peak {:.6} | {} callbacks | blocks {}–{} frames\n{}",
        result.device,
        result.sample_rate,
        result.channels,
        result.frames,
        result.peak,
        result.callbacks,
        result.min_block,
        result.max_block,
        result.path.display(),
    );
}

fn loopback(path: PathBuf, input: Input) -> Result<()> {
    let (_, rate, _) = default_format(Input::OutputLoopback)?;
    let (_, input_rate, _) = default_format(input)?;
    ensure!(
        input_rate == rate,
        "Set Windows input and output to the same sample rate"
    );
    let signal = chirp(rate);
    let preroll = rate as usize / 8;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let stimulus = env::temp_dir().join(format!(
        "openlab-stimulus-{}-{nonce}.wav",
        std::process::id()
    ));
    let mut file = RecordingWav::create(&stimulus, rate, 1)?;
    let result = (|| -> Result<()> {
        for frame in 0..rate as usize {
            let sample = frame
                .checked_sub(preroll)
                .and_then(|index| signal.get(index))
                .copied()
                .unwrap_or(0.0);
            file.write([sample, 0.0])?;
        }
        file.finish()?;
        measure_loopback(&path, stimulus.clone(), input, &signal, preroll)
    })();
    let _ = std::fs::remove_file(stimulus);
    result
}

fn measure_loopback(
    path: &Path,
    stimulus: PathBuf,
    input: Input,
    signal: &[f32],
    preroll: usize,
) -> Result<()> {
    let capture = Operation::record(
        path.to_owned(),
        CaptureOptions {
            duration: Duration::from_millis(800),
            input,
        },
    )?;
    thread::sleep(Duration::from_millis(150));
    let output = Operation::play(stimulus)?.wait()?;
    let captured = capture.wait()?;
    report(&output);
    report(&captured);

    let wave = Wave::read(path)?;
    let channels = usize::from(wave.channels);
    let (channel, frame, correlation) = (0..channels)
        .filter_map(|channel| {
            let samples: Vec<_> = wave.samples.iter().skip(channel).step_by(channels).copied().collect();
            locate_chirp(&samples, signal).map(|(frame, score)| (channel, frame, score))
        })
        .max_by(|left, right| left.2.total_cmp(&right.2))
        .context("No correlated test signal was captured. Check routing, level and Windows endpoint selection.")?;
    let sample_ns = 1_000_000_000.0 / f64::from(wave.sample_rate);
    let capture_ns = captured.first_frame_ns as f64 + frame as f64 * sample_ns;
    let output_ns = output.first_frame_ns as f64 + preroll as f64 * sample_ns;
    let dispatch_ns = output.first_callback_ns as f64 + preroll as f64 * sample_ns;
    println!(
        "{input:?} | channel {} | frame {frame} | correlation {correlation:.5}\nCapture timestamp minus scheduled render timestamp {:.3} ms\nCapture timestamp minus render dispatch estimate {:.3} ms",
        channel + 1,
        (capture_ns - output_ns) / 1.0e6,
        (capture_ns - dispatch_ns) / 1.0e6
    );
    Ok(())
}
