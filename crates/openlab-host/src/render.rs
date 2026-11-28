use crate::{Format, check_x64_dll, clap, module_file, supervise_worker, vst3};
use anyhow::{Context, Result, ensure};
use openlab_project::{RecordingWav, WavInput};
use std::{fs::OpenOptions, path::Path, process::Command};
use tempfile::NamedTempFile;

pub const BLOCK: usize = 512;

pub fn supervise(plugin: &Path, input: &Path, output: &Path) -> Result<()> {
    ensure!(!output.exists(), "Choose a new output WAV path");
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let staged = NamedTempFile::new_in(parent)?.into_temp_path();
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--render-worker")
        .arg(plugin)
        .arg(input)
        .arg(&staged);
    supervise_worker(command, plugin)?;
    let info = WavInput::open(&staged)?.info();
    staged
        .persist_noclobber(output)
        .with_context(|| format!("Publish {}", output.display()))?;
    println!(
        "Rendered {} stereo frames at {} Hz to {}",
        info.frames,
        info.sample_rate,
        output.display()
    );
    Ok(())
}

pub fn worker(plugin: &Path, input: &Path, output: &Path) -> Result<()> {
    let format = Format::from_path(plugin).context("Expected a .clap or .vst3 module")?;
    let module = module_file(format, &plugin.canonicalize()?)?;
    check_x64_dll(&module)?;
    let input = WavInput::open(input)?;
    ensure!(
        input.info().frames <= u64::from(input.info().sample_rate) * 30,
        "The offline plugin diagnostic accepts up to 30 seconds of audio"
    );
    match format {
        Format::Clap => clap::render(&module, input, output),
        Format::Vst3 => vst3::render(&module, input, output),
    }
}

pub fn process_wav(
    mut input: WavInput,
    output: &Path,
    mut process: impl FnMut(&mut [[f32; BLOCK]; 2], &mut [[f32; BLOCK]; 2], usize, u64) -> Result<()>,
) -> Result<()> {
    let file = OpenOptions::new().write(true).open(output)?;
    ensure!(
        file.metadata()?.len() == 0,
        "Plugin render staging WAV is not empty"
    );
    let info = input.info();
    let mut writer = RecordingWav::from_file(file, info.sample_rate, 2)?;
    let mut frames = [[0.0; 2]; BLOCK];
    let mut left_right = [[0.0; BLOCK]; 2];
    let mut processed = [[0.0; BLOCK]; 2];
    let mut position = 0;
    let mut difference = 0.0_f64;
    while position < info.frames {
        let count = (info.frames - position).min(BLOCK as u64) as usize;
        input.read_at(position, &mut frames[..count])?;
        for (index, frame) in frames[..count].iter_mut().enumerate() {
            for ch in 0..2 {
                if !frame[ch].is_finite() {
                    frame[ch] = 0.0;
                }
                left_right[ch][index] = frame[ch];
                processed[ch][index] = 0.0;
            }
        }
        process(&mut left_right, &mut processed, count, position)?;
        for (index, dry) in frames[..count].iter().enumerate() {
            let frame = [processed[0][index], processed[1][index]];
            ensure!(
                frame.iter().all(|sample| sample.is_finite()),
                "Plugin produced a non-finite sample"
            );
            difference += (f64::from(frame[0]) - f64::from(dry[0])).abs()
                + (f64::from(frame[1]) - f64::from(dry[1])).abs();
            writer.write(frame)?;
        }
        position += count as u64;
    }
    println!(
        "Mean absolute input/output difference: {:.8}",
        difference / (2.0 * info.frames as f64)
    );
    writer.finish()
}
