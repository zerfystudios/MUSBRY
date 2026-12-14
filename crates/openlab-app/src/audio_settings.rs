use anyhow::{Context, Result, ensure};
use eframe::egui;
use openlab_engine::{AudioEndpoints, AudioRouting, Endpoint, MonitorStatus};
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::PathBuf,
};

fn path() -> Result<PathBuf> {
    Ok(crate::preferences::directory()
        .context("Windows preferences folder is unavailable")?
        .join("audio-devices.json"))
}

pub fn load() -> Result<AudioRouting> {
    let file = match crate::preferences::open("audio-devices.json") {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(AudioRouting::default()),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(16385).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= 16384,
        "Audio device preferences exceed 16 KiB"
    );
    Ok(serde_json::from_slice(&bytes)?)
}

fn save(routing: &AudioRouting) -> Result<()> {
    let path = path()?;
    let dir = path.parent().context("Missing preferences directory")?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut file, routing)?;
    file.flush()?;
    file.persist(path)?;
    Ok(())
}

pub enum Decision {
    Cancel,
    Apply(AudioRouting),
}

pub struct Panel {
    draft: AudioRouting,
    devices: Result<AudioEndpoints>,
    error: Option<String>,
}

impl Panel {
    pub fn new(routing: &AudioRouting) -> Self {
        Self {
            draft: routing.clone(),
            devices: AudioEndpoints::scan(),
            error: None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, live: Option<MonitorStatus>) -> Option<Decision> {
        let mut decision = None;
        let modal = egui::Modal::new(egui::Id::new("audio_settings")).show(ctx, |ui| {
            ui.set_min_width(340.);
            ui.heading("Audio settings");
            ui.add_space(6.);
            let valid = match &self.devices {
                Ok(devices) => {
                    let before = self.draft.input_id.clone();
                    let input = device_picker(
                        ui,
                        "Recording input",
                        &mut self.draft.input_id,
                        &devices.inputs,
                    );
                    if self.draft.input_id != before {
                        self.draft.mono_channel = None;
                    }
                    let count = input.map_or(0, |device| device.channels);
                    let channel_valid = channel_picker(ui, &mut self.draft.mono_channel, count);
                    buffer_picker(ui, "Input buffer", &mut self.draft.input_buffer, input);
                    ui.separator();
                    let output = device_picker(
                        ui,
                        "Playback output",
                        &mut self.draft.output_id,
                        &devices.outputs,
                    );
                    buffer_picker(ui, "Output buffer", &mut self.draft.output_buffer, output);
                    ui.add_space(4.);
                    ui.small("Lowest available requests the smallest period each driver supports.");
                    if let Some(live) = live.filter(|s| s.ready) {
                        ui.small(live_buffers(live));
                    } else {
                        ui.small("Enable Live OpenTune to see the active device periods.");
                    }
                    (self.draft.input_id.is_none() || input.is_some())
                        && (self.draft.output_id.is_none() || output.is_some())
                        && channel_valid
                }
                Err(error) => {
                    ui.colored_label(
                        crate::ERROR,
                        format!("Could not list audio devices. {error:#}"),
                    );
                    false
                }
            };
            if let Some(message) = &self.error {
                ui.colored_label(crate::ERROR, message);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Refresh devices").clicked() {
                    self.devices = AudioEndpoints::scan();
                }
                if ui.button("Cancel").clicked() {
                    decision = Some(Decision::Cancel);
                }
                if ui
                    .add_enabled(valid, egui::Button::new("Apply devices"))
                    .clicked()
                {
                    match save(&self.draft) {
                        Ok(()) => decision = Some(Decision::Apply(self.draft.clone())),
                        Err(error) => {
                            self.error = Some(format!("Could not save audio settings. {error:#}"))
                        }
                    }
                }
            });
        });
        decision.or_else(|| modal.should_close().then_some(Decision::Cancel))
    }
}

fn buffer_picker(
    ui: &mut egui::Ui,
    label: &str,
    buffer: &mut Option<u32>,
    device: Option<&Endpoint>,
) {
    let caption = |value| match value {
        None => "Automatic".into(),
        Some(1) => "Lowest available".into(),
        Some(frames) => format!("{frames} frames"),
    };
    let range = device.and_then(|device| device.buffer_range);
    let mut sizes = vec![64, 128, 256, 512, 1024];
    if let Some((min, max)) = range {
        sizes.retain(|frames| (min..=max).contains(frames));
        sizes.extend(
            [min, max]
                .into_iter()
                .filter(|frames| (2..=4096).contains(frames)),
        );
        sizes.sort_unstable();
        sizes.dedup();
    }
    egui::ComboBox::from_label(label)
        .selected_text(caption(*buffer))
        .show_ui(ui, |ui| {
            for choice in [None, Some(1)]
                .into_iter()
                .chain(sizes.into_iter().map(Some))
            {
                ui.selectable_value(buffer, choice, caption(choice));
            }
        });
    if let Some((min, max)) = range {
        ui.small(if min == max {
            format!("Driver offers one period: {min} frames.")
        } else {
            format!("Driver range: {min}–{max} frames.")
        });
    }
}

pub fn live_buffers(live: MonitorStatus) -> String {
    let period = |frames, rate| {
        if rate == 0 || frames == 0 {
            return "unavailable".into();
        }
        format!(
            "{frames} fr ({:.1} ms)",
            1000. * f64::from(frames) / f64::from(rate)
        )
    };
    format!(
        "Live buffers · in {} · out {}",
        period(live.input_period, live.input_rate),
        period(live.output_period, live.output_rate)
    )
}

fn channel_picker(ui: &mut egui::Ui, channel: &mut Option<u16>, count: u16) -> bool {
    ui.add_enabled_ui(count > 0 || channel.is_some(), |ui| {
        egui::ComboBox::from_label("Recording channels")
            .selected_text(channel_label(*channel, count))
            .show_ui(ui, |ui| {
                ui.selectable_value(channel, None, channel_label(None, count));
                for n in 1..=count {
                    ui.selectable_value(channel, Some(n), channel_label(Some(n), count));
                }
            });
    });
    let valid = channel.is_none_or(|n| (1..=count).contains(&n));
    if valid && count > 0 {
        ui.small(format!(
            "Live OpenTune listens to input channel {}.",
            channel.unwrap_or(1)
        ));
    } else if !valid {
        ui.colored_label(
            crate::ERROR,
            "The saved input channel is unavailable. Choose a recording channel.",
        );
    }
    valid
}

fn channel_label(channel: Option<u16>, count: u16) -> String {
    match channel {
        Some(n) => format!("Mono · channel {n}"),
        None if count >= 2 => "Automatic · stereo 1 + 2".into(),
        None if count == 1 => "Automatic · mono 1".into(),
        None => "Automatic".into(),
    }
}

fn selected<'a>(id: Option<&str>, devices: &'a [Endpoint]) -> Option<&'a Endpoint> {
    devices
        .iter()
        .find(|d| id.map_or(d.is_default, |id| d.id == id))
}

fn device_picker<'a>(
    ui: &mut egui::Ui,
    label: &str,
    id: &mut Option<String>,
    devices: &'a [Endpoint],
) -> Option<&'a Endpoint> {
    let caption = if id.is_none() {
        "Windows default"
    } else {
        selected(id.as_deref(), devices).map_or("Unavailable device", |d| d.name.as_str())
    };
    let label_id = ui.label(egui::RichText::new(label).strong()).id;
    egui::ComboBox::from_id_salt(label)
        .width(325.)
        .truncate()
        .selected_text(caption)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(id.is_none(), "Windows default")
                .clicked()
            {
                *id = None;
            }
            for d in devices {
                ui.push_id(&d.id, |ui| {
                    if ui
                        .selectable_label(id.as_ref() == Some(&d.id), &d.name)
                        .clicked()
                    {
                        *id = Some(d.id.clone());
                    }
                });
            }
        })
        .response
        .labelled_by(label_id);
    let device = selected(id.as_deref(), devices);
    if let Some(d) = device {
        let format = format!("{} Hz · {} ch", d.rate, d.channels);
        ui.small(if id.is_none() {
            format!("{} · {format}", d.name)
        } else {
            format
        });
    } else {
        ui.colored_label(
            crate::ERROR,
            format!("{label} unavailable. Choose a device or refresh after reconnecting."),
        );
    }
    device
}
