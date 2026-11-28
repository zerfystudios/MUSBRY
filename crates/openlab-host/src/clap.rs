use anyhow::{Context, Result, ensure};
use clack_extensions::audio_ports::{AudioPortInfoBuffer, PluginAudioPorts};
use clack_host::{
    entry::{LibraryEntry, PluginEntry},
    factory::plugin::PluginFactory,
    prelude::{HostHandlers, HostInfo, PluginInstance},
};
use openlab_project::WavInput;
use std::{
    ffi::{CStr, CString},
    path::Path,
};

struct ProbeHost;

impl HostHandlers for ProbeHost {
    type Shared<'a> = ();
    type MainThread<'a> = ();
    type AudioProcessor<'a> = ();
}

fn text(value: Option<&CStr>) -> String {
    value.map_or_else(String::new, |value| value.to_string_lossy().into_owned())
}

fn entry(path: &Path) -> Result<PluginEntry> {
    let bundle_path = CString::new(path.to_str().context("CLAP path is not valid Unicode")?)?;
    // Native entry lifetime and instance destruction are managed by Clack inside the worker.
    let provider = unsafe { LibraryEntry::load_from_library(super::library(path)?.into()) }?;
    Ok(unsafe { PluginEntry::load_from(provider, &bundle_path) }?)
}

pub fn probe(path: &Path) -> Result<()> {
    let entry = entry(path)?;
    let factory = entry
        .get_factory::<PluginFactory>()
        .context("No CLAP plugin factory")?;
    let host = HostInfo::new(
        "OpenLab Audio Check",
        "OpenLab",
        "",
        env!("CARGO_PKG_VERSION"),
    )?;
    let mut total = 0;
    let mut failures = 0;
    for descriptor in factory.plugin_descriptors().take(4097) {
        total += 1;
        ensure!(total <= 4096, "Too many CLAP descriptors for the probe");
        let Some(id) = descriptor.id() else {
            failures += 1;
            eprintln!("CLAP descriptor {total} has no ID");
            continue;
        };
        let details = format!(
            "{:?}  {}  {}  {}",
            id,
            text(descriptor.name()),
            text(descriptor.vendor()),
            text(descriptor.version())
        );
        match PluginInstance::<ProbeHost>::new(|_| (), |_| (), &entry, id, &host) {
            Ok(instance) => {
                drop(instance);
                println!("Initialized and destroyed {details}");
            }
            Err(error) => {
                failures += 1;
                eprintln!("Could not initialize {details}: {error}");
            }
        }
    }
    ensure!(total > 0, "CLAP factory returned no descriptors");
    ensure!(failures == 0, "{failures} CLAP instances failed");
    Ok(())
}

pub fn render(path: &Path, input: WavInput, output: &Path) -> Result<()> {
    use crate::render::{BLOCK, process_wav};
    use clack_host::{
        events::io::{EventBuffer, InputEvents, OutputEvents},
        prelude::{
            AudioPortBuffer, AudioPortBufferType, AudioPorts, InputChannel,
            PluginAudioConfiguration,
        },
    };
    let entry = entry(path)?;
    let factory = entry
        .get_factory::<PluginFactory>()
        .context("No CLAP plugin factory")?;
    let mut descriptors = factory.plugin_descriptors();
    let desc = descriptors
        .next()
        .context("CLAP module has no audio descriptor")?;
    ensure!(
        descriptors.next().is_none(),
        "Choose a CLAP module with one descriptor for this diagnostic"
    );
    let id = desc.id().context("CLAP descriptor has no ID")?;
    let host = HostInfo::new(
        "OpenLab Offline Check",
        "OpenLab",
        "",
        env!("CARGO_PKG_VERSION"),
    )?;
    let mut instance = PluginInstance::<ProbeHost>::new(|_| (), |_| (), &entry, id, &host)?;
    let handle = instance.plugin_handle();
    let ports = handle
        .get_extension::<PluginAudioPorts>()
        .context("CLAP plugin has no audio ports")?;
    let mut port = AudioPortInfoBuffer::new();
    for is_input in [true, false] {
        ensure!(
            ports.count(&handle, is_input) == 1
                && ports
                    .get(&handle, 0, is_input, &mut port)
                    .is_some_and(|p| p.channel_count == 2),
            "This diagnostic requires one stereo input and one stereo output"
        );
    }
    let stopped = instance.activate(
        |_, _| (),
        PluginAudioConfiguration {
            sample_rate: f64::from(input.info().sample_rate),
            min_frames_count: 1,
            max_frames_count: BLOCK as u32,
        },
    )?;
    let (result, stopped) = std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let mut processor = stopped
                    .start_processing()
                    .map_err(|_| anyhow::anyhow!("CLAP start_processing failed"))?;
                let mut in_ports = AudioPorts::with_capacity(2, 1);
                let mut out_ports = AudioPorts::with_capacity(2, 1);
                let empty = EventBuffer::new();
                let in_events = InputEvents::from_buffer(&empty);
                let mut events = EventBuffer::new();
                let result = process_wav(input, output, |input, output, count, frame| {
                    let ins = in_ports.with_input_buffers([AudioPortBuffer {
                        latency: 0,
                        channels: AudioPortBufferType::f32_input_only(
                            input
                                .iter_mut()
                                .map(|channel| InputChannel::variable(&mut channel[..count])),
                        ),
                    }]);
                    let mut outs = out_ports.with_output_buffers([AudioPortBuffer {
                        latency: 0,
                        channels: AudioPortBufferType::f32_output_only(
                            output.iter_mut().map(|channel| &mut channel[..count]),
                        ),
                    }]);
                    events.clear();
                    let mut out_events = OutputEvents::from_buffer(&mut events);
                    processor.process(
                        &ins,
                        &mut outs,
                        &in_events,
                        &mut out_events,
                        Some(frame),
                        None,
                    )?;
                    Ok(())
                });
                Ok::<_, anyhow::Error>((result, processor.stop_processing()))
            })
            .join()
            .map_err(|_| anyhow::anyhow!("CLAP processing thread panicked"))?
    })?;
    instance.deactivate(stopped);
    result
}
