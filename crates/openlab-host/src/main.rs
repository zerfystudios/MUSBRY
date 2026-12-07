#![cfg(all(target_os = "windows", target_arch = "x86_64"))]

mod clap;
mod render;
mod vst3;
mod vst3_params;

use anyhow::{Context, Result, bail, ensure};
use libloading::os::windows::{
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, Library,
};
use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug)]
enum Format {
    Clap,
    Vst3,
}

impl Format {
    fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("clap") {
            Some(Self::Clap)
        } else if extension.eq_ignore_ascii_case("vst3") {
            Some(Self::Vst3)
        } else {
            None
        }
    }
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mode = args.next();
    match mode.as_deref().and_then(|s| s.to_str()) {
        Some("probe") => supervise(&one_path(args)?),
        Some("--worker") => worker(&one_path(args)?),
        Some("render") | Some("--render-worker") => {
            let plugin = PathBuf::from(args.next().context("Provide a plugin module")?);
            let input = PathBuf::from(args.next().context("Provide an input WAV")?);
            let output = PathBuf::from(args.next().context("Provide a new output WAV")?);
            ensure!(args.next().is_none(), "Too many render arguments");
            if mode.as_deref() == Some(std::ffi::OsStr::new("render")) {
                render::supervise(&plugin, &input, &output)
            } else {
                render::worker(&plugin, &input, &output)
            }
        }
        Some("scan") => scan(args.map(PathBuf::from).collect()),
        _ => bail!(
            "Usage: openlab-plugin-probe probe PLUGIN | scan [DIRECTORY ...] | render PLUGIN INPUT.wav NEW.wav"
        ),
    }
}

fn one_path(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<PathBuf> {
    let path = args.next().context("Provide exactly one plugin path")?;
    ensure!(args.next().is_none(), "Provide exactly one plugin path");
    Ok(path.into())
}

fn supervise(path: &Path) -> Result<()> {
    let mut command = Command::new(env::current_exe()?);
    command.arg("--worker").arg(path);
    supervise_worker(command, path)
}

fn supervise_worker(mut command: Command, path: &Path) -> Result<()> {
    let mut child = command
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(
                status.success(),
                "Plugin worker failed for {} ({status})",
                path.display()
            );
            return Ok(());
        }
        if start.elapsed() >= TIMEOUT {
            let _ = child.kill();
            child.wait()?;
            bail!(
                "Plugin timed out after {} seconds: {}",
                TIMEOUT.as_secs(),
                path.display()
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn scan(mut roots: Vec<PathBuf>) -> Result<()> {
    if roots.is_empty() {
        for (variable, directory) in [
            ("CommonProgramFiles", ""),
            ("LOCALAPPDATA", "Programs/Common"),
        ] {
            if let Some(root) = env::var_os(variable) {
                let root = PathBuf::from(root).join(directory);
                roots.extend([root.join("VST3"), root.join("CLAP")]);
            }
        }
        roots.retain(|root| root.is_dir());
    }
    let mut paths = Vec::new();
    for root in roots {
        discover(&root, &mut paths)?;
    }
    paths.sort_unstable();
    paths.dedup();
    let mut failures = 0;
    for path in &paths {
        if let Err(error) = supervise(path) {
            eprintln!("{error:#}");
            failures += 1;
        }
    }
    println!(
        "Probed {} modules, {} passed, {failures} failed",
        paths.len(),
        paths.len() - failures
    );
    ensure!(failures == 0, "{failures} plugin modules failed the probe");
    Ok(())
}

fn discover(root: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    let mut pending = vec![root.to_owned()];
    while let Some(path) = pending.pop() {
        let metadata = fs::symlink_metadata(&path)?;
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            // FILE_ATTRIBUTE_REPARSE_POINT
            continue;
        }
        if Format::from_path(&path).is_some() {
            paths.push(path.canonicalize()?);
        } else if metadata.is_dir() {
            for entry in fs::read_dir(&path)? {
                pending.push(entry?.path());
            }
        }
    }
    Ok(())
}

fn worker(path: &Path) -> Result<()> {
    let format = Format::from_path(path).context("Expected a .clap or .vst3 module")?;
    let path = path.canonicalize()?;
    let module = module_file(format, &path)?;
    check_x64_dll(&module)?;
    println!("{format:?} {}", path.display());
    match format {
        Format::Clap => clap::probe(&module),
        Format::Vst3 => vst3::probe(&module),
    }
}

fn module_file(format: Format, path: &Path) -> Result<PathBuf> {
    if path.is_file() {
        return Ok(path.to_owned());
    }
    ensure!(path.is_dir(), "Expected a Windows module file or bundle");
    let filename = path
        .file_name()
        .context("The plugin bundle has no file name")?;
    let module = match format {
        Format::Vst3 => path.join("Contents/x86_64-win").join(filename),
        // Some Windows CLAP distributions put resources beside a same-name module.
        Format::Clap => path.join(filename),
    };
    let binary = module.canonicalize().with_context(|| {
        format!(
            "The {format:?} bundle has no module at {}",
            module.display()
        )
    })?;
    ensure!(
        binary.starts_with(path),
        "Plugin module resolves outside the bundle"
    );
    Ok(binary)
}

fn check_x64_dll(path: &Path) -> Result<()> {
    let mut file = File::open(path)?;
    let mut dos = [0; 64];
    file.read_exact(&mut dos)
        .context("Truncated module header")?;
    ensure!(&dos[..2] == b"MZ", "Module has no DOS header");
    let pe_offset = u32::from_le_bytes(dos[60..64].try_into()?);
    file.seek(SeekFrom::Start(u64::from(pe_offset)))?;
    let mut pe = [0; 24];
    file.read_exact(&mut pe).context("Truncated PE header")?;
    ensure!(&pe[..4] == b"PE\0\0", "Module has no PE header");
    ensure!(
        u16::from_le_bytes([pe[4], pe[5]]) == 0x8664,
        "Module is not Windows x64"
    );
    ensure!(
        u16::from_le_bytes([pe[22], pe[23]]) & 0x2000 != 0,
        "Module is not a DLL"
    );
    Ok(())
}

fn library(path: &Path) -> Result<Library> {
    // The worker was explicitly launched for this x64 module. DLL entry code runs in this worker.
    unsafe {
        Library::load_with_flags(
            path,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    }
    .with_context(|| format!("Load {}", path.display()))
}
