use anyhow::{Context, Result, ensure};
use clack_host::{
    entry::{LibraryEntry, PluginEntry},
    factory::plugin::PluginFactory,
    prelude::{HostHandlers, HostInfo, PluginInstance},
};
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

pub fn probe(path: &Path) -> Result<()> {
    let bundle_path = CString::new(path.to_str().context("CLAP path is not valid Unicode")?)?;
    // Native entry lifetime and instance destruction are managed by Clack inside the worker.
    let provider = unsafe { LibraryEntry::load_from_library(super::library(path)?.into()) }?;
    let entry = unsafe { PluginEntry::load_from(provider, &bundle_path) }?;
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
