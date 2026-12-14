use anyhow::{Context, Result, ensure};
use eframe::egui;
use openlab_core::Frame;
use openlab_project::{RecordingWav, RenderClip, WavInput};
use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub fn module_format(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?;
    if ext.eq_ignore_ascii_case("vst3") {
        Some("VST3")
    } else if ext.eq_ignore_ascii_case("clap") {
        Some("CLAP")
    } else {
        None
    }
}

fn invoke(args: &[&std::ffi::OsStr]) -> Result<String> {
    let binary = std::env::current_exe()?.with_file_name("musbry-plugin-probe.exe");
    let mut log = tempfile::tempfile()?;
    let mut process = Command::new(&binary);
    let status = process
        .args(args)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?)
        .status()
        .with_context(|| format!("Start plugin worker {}", binary.display()))?;
    use std::io::{Seek, SeekFrom};
    log.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    log.take(16384).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    ensure!(status.success(), "Plugin worker failed ({status})\n{text}");
    Ok(text)
}

pub fn probe(path: &Path) -> Result<String> {
    module_format(path).context("Choose an x64 .vst3 file or bundle, or a .clap file")?;
    invoke(&["probe".as_ref(), path.as_os_str()])
}

pub fn render(plugin: &Path, clip: &RenderClip, path: &Path, rate: u32) -> Result<()> {
    ensure!(
        clip.frames <= Frame::from(rate) * 30,
        "Plugin renders support up to 30 seconds per clip"
    );
    let mut input = WavInput::open(&clip.path)?;
    let meta = input.info();
    ensure!(
        meta.sample_rate == rate
            && meta.frames == clip.source_frames
            && clip.source_start <= meta.frames
            && clip.frames <= meta.frames - clip.source_start,
        "Source media changed"
    );
    let staging = tempfile::tempdir()?;
    let dry = staging.path().join("source.wav");
    let mut writer = RecordingWav::create(&dry, rate, 2)?;
    let mut frames = [[0.; 2]; 2048];
    let mut position = 0;
    while position < clip.frames {
        let size = (clip.frames - position).min(frames.len() as Frame) as usize;
        input.read_at(clip.source_start + position, &mut frames[..size])?;
        for &frame in &frames[..size] {
            writer.write(frame)?;
        }
        position += size as Frame;
    }
    writer.finish()?;
    invoke(&[
        "render".as_ref(),
        plugin.as_os_str(),
        dry.as_os_str(),
        path.as_os_str(),
    ])?;
    Ok(())
}

#[derive(serde::Deserialize, serde::Serialize)]
pub struct Plugin {
    pub path: PathBuf,
    pub details: String,
}
#[derive(Default)]
pub struct Catalog {
    pub list: Vec<Plugin>,
    selected: usize,
}

pub enum Request {
    ImportFile,
    ImportBundle,
    Render(PathBuf),
    Remove(usize),
}

impl Catalog {
    fn path() -> Result<PathBuf> {
        Ok(crate::preferences::directory()
            .context("Preferences directory unavailable")?
            .join("plugins.json"))
    }
    pub fn load() -> Self {
        let read = || -> Result<Self> {
            let file = crate::preferences::open("plugins.json")?;
            let mut bytes = Vec::new();
            file.take(512 * 1024 + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 512 * 1024, "Plugin catalog too large");
            let mut list: Vec<Plugin> = serde_json::from_slice(&bytes)?;
            list.retain(|p| p.path.is_absolute() && module_format(&p.path).is_some());
            list.truncate(64);
            Ok(Self { list, selected: 0 })
        };
        read().unwrap_or_default()
    }
    pub fn store(&self) -> Result<()> {
        let path = Self::path()?;
        let directory = path.parent().unwrap();
        std::fs::create_dir_all(directory)?;
        let mut stage = tempfile::NamedTempFile::new_in(directory)?;
        let bytes = serde_json::to_vec(&self.list)?;
        ensure!(bytes.len() <= 512 * 1024, "Plugin catalog is full");
        stage.write_all(&bytes)?;
        stage.persist(path)?;
        Ok(())
    }
    pub fn add(&mut self, plugin: Plugin) -> Result<()> {
        if let Some(i) = self.list.iter().position(|p| p.path == plugin.path) {
            self.list[i] = plugin;
            self.selected = i;
        } else {
            ensure!(
                self.list.len() < 64,
                "Remove a plugin before importing more"
            );
            self.selected = self.list.len();
            self.list.push(plugin);
        }
        self.store()
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, clip_available: bool, busy: bool) -> Option<Request> {
        let mut request = None;
        ui.add_enabled_ui(!busy,|ui|{
            ui.horizontal_wrapped(|ui|{
                if ui.button("Import plugin file").clicked(){request=Some(Request::ImportFile);}
                if ui.button("Import VST3 bundle").clicked(){request=Some(Request::ImportBundle);}
            });
            ui.label("Windows x64 VST3 / CLAP · isolated clip rendering");
            if self.list.is_empty(){ui.label("Choose a plugin you installed locally.");return;}
            self.selected=self.selected.min(self.list.len()-1);
            let name=|p:&Plugin|p.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            egui::ComboBox::from_id_salt("plugin_catalog").selected_text(name(&self.list[self.selected])).show_ui(ui,|ui|{
                for (i,plug) in self.list.iter().enumerate(){
                    ui.selectable_value(&mut self.selected,i,name(plug));
                }
            });
            let plug=&self.list[self.selected];
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(clip_available,egui::Button::new("Render plugin to clip")).on_hover_text("Use the plugin's default settings on the currently audible clip. Maximum 30 seconds.").clicked(){
                    request=Some(Request::Render(plug.path.clone()));
                }
                if ui.button("Remove from browser").clicked(){request=Some(Request::Remove(self.selected));}
            });
            ui.collapsing("Plugin scan details",|ui|{ui.monospace(&plug.details);});
        });
        request
    }
}
