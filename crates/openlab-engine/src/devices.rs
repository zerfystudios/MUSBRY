use super::{Input, name};
use anyhow::{Context, Result, ensure};
use cpal::{
    FromSample,
    traits::{DeviceTrait, HostTrait},
};
use serde::{Deserialize, Serialize};

/// Local hardware preferences. Absent IDs follow the Windows default at stream open.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioRouting {
    pub input_id: Option<String>,
    pub output_id: Option<String>,
    /// One-based physical input. None preserves the first stereo pair (mono on a mono device).
    pub mono_channel: Option<u16>,
    /// Requested frames per native stream period. One requests the driver minimum.
    pub input_buffer: Option<u32>,
    pub output_buffer: Option<u32>,
}

pub(super) fn stream_config(
    spec: &cpal::SupportedStreamConfig,
    frames: Option<u32>,
) -> cpal::StreamConfig {
    let mut config = spec.config();
    if let Some(frames) = frames.filter(|n| (1..=4096).contains(n)) {
        config.buffer_size = cpal::BufferSize::Fixed(frames);
    }
    config
}

pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub rate: u32,
    pub is_default: bool,
    pub buffer_range: Option<(u32, u32)>,
}

pub struct AudioEndpoints {
    pub inputs: Vec<Endpoint>,
    pub outputs: Vec<Endpoint>,
}

impl AudioEndpoints {
    pub fn scan() -> Result<Self> {
        let host = cpal::default_host();
        let inputs = endpoints(
            host.input_devices()?,
            host.default_input_device(),
            Input::Default,
        );
        let outputs = endpoints(
            host.output_devices()?,
            host.default_output_device(),
            Input::OutputLoopback,
        );
        Ok(Self { inputs, outputs })
    }
}

fn endpoints(
    devices: impl Iterator<Item = cpal::Device>,
    default: Option<cpal::Device>,
    direction: Input,
) -> Vec<Endpoint> {
    let default_id = default.and_then(|d| d.id().ok());
    devices
        .filter_map(|d| {
            let id = d.id().ok()?;
            let spec = match direction {
                Input::Default => d.default_input_config(),
                Input::OutputLoopback => d.default_output_config(),
            }
            .ok()?;
            Some(Endpoint {
                is_default: default_id.as_ref() == Some(&id),
                id: id.to_string(),
                name: name(&d),
                channels: spec.channels(),
                rate: spec.sample_rate(),
                buffer_range: match *spec.buffer_size() {
                    cpal::SupportedBufferSize::Range { min, max } => Some((min, max)),
                    cpal::SupportedBufferSize::Unknown => None,
                },
            })
        })
        .collect()
}

impl AudioRouting {
    pub fn format(&self, source: Input) -> Result<(String, u32, u16)> {
        let (device, spec) = self.device(source)?;
        Ok((name(&device), spec.sample_rate(), spec.channels()))
    }

    pub(super) fn device(
        &self,
        source: Input,
    ) -> Result<(cpal::Device, cpal::SupportedStreamConfig)> {
        let host = cpal::default_host();
        let (id, kind) = match source {
            Input::Default => (&self.input_id, "input"),
            Input::OutputLoopback => (&self.output_id, "output"),
        };
        let device = if let Some(id) = id {
            let id = id.parse().with_context(|| {
                format!("Invalid saved {kind} device ID. Open Audio settings to choose a device")
            })?;
            host.device_by_id(&id).filter(|d| match source {
                Input::Default => d.supports_input(),
                Input::OutputLoopback => d.supports_output(),
            }).with_context(|| format!("Selected audio {kind} is unavailable. Reconnect it or choose another device in Audio settings"))?
        } else {
            match source {
                Input::Default => host.default_input_device(),
                Input::OutputLoopback => host.default_output_device(),
            }
            .with_context(|| {
                format!("No Windows default audio {kind}. Choose a device in Audio settings")
            })?
        };
        let spec = match source {
            Input::Default => device.default_input_config(),
            Input::OutputLoopback => device.default_output_config(),
        }
        .with_context(|| format!("Could not read the {kind} format for {}", name(&device)))?;
        Ok((device, spec))
    }
}

/// Resolve channel indices once, before opening the native callback.
#[derive(Clone, Copy)]
pub(super) struct CaptureChannels {
    pub left: usize,
    pub right: Option<usize>,
}

impl CaptureChannels {
    pub fn new(channels: u16, mono: Option<u16>) -> Result<Self> {
        ensure!(channels > 0, "Audio input has no channels");
        if let Some(channel) = mono {
            ensure!(
                (1..=channels).contains(&channel),
                "Input channel {channel} is unavailable on this {channels}-channel device. Choose a channel in Audio settings"
            );
            Ok(Self {
                left: usize::from(channel - 1),
                right: None,
            })
        } else {
            Ok(Self {
                left: 0,
                right: (channels >= 2).then_some(1),
            })
        }
    }

    pub fn count(self) -> u16 {
        1 + u16::from(self.right.is_some())
    }

    pub fn read<T: cpal::SizedSample>(self, frame: &[T]) -> [f32; 2]
    where
        f32: FromSample<T>,
    {
        let sample = |i: usize| super::finite_sample(f32::from_sample_(frame[i]));
        [sample(self.left), self.right.map_or(0., sample)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    #[ignore = "plays a short test chirp on the named stereo output"]
    fn selected_output_loopback_records_right_channel_as_mono() -> Result<()> {
        use crate::{CaptureOptions, Operation, capture};
        use openlab_project::{RecordingWav, Wave};
        use openlab_testkit::{chirp, locate_chirp};
        use std::{thread, time::Duration};

        let requested = std::env::var("OPENLAB_TEST_OUTPUT")
            .context("Set OPENLAB_TEST_OUTPUT to a stereo endpoint name")?;
        let endpoint = AudioEndpoints::scan()?
            .outputs
            .into_iter()
            .find(|d| d.name == requested)
            .context("Test output is unavailable")?;
        ensure!(endpoint.channels >= 2, "Test requires stereo output");
        let routing = AudioRouting {
            output_id: Some(endpoint.id),
            mono_channel: Some(2),
            ..Default::default()
        };
        let rate = endpoint.rate;
        let dir = tempfile::tempdir()?;
        let stimulus = dir.path().join("right.wav");
        let captured = dir.path().join("return.wav");
        let signal = chirp(rate);
        let mut file = RecordingWav::create(&stimulus, rate, 2)?;
        let preroll = rate as usize / 4;
        for i in 0..rate as usize {
            let right = i
                .checked_sub(preroll)
                .and_then(|n| signal.get(n))
                .copied()
                .unwrap_or_default();
            file.write([0., right])?;
        }
        file.finish()?;
        let route = capture::Route {
            routing: routing.clone(),
            ..Default::default()
        };
        let capture = Operation::start(move |stop, stats| {
            capture::record(
                captured,
                CaptureOptions {
                    duration: Duration::from_millis(800),
                    input: Input::OutputLoopback,
                },
                None,
                stop,
                stats,
                route,
            )
        })?;
        thread::sleep(Duration::from_millis(150));
        let output = routing.audition_file(stimulus, 1.)?.wait()?;
        let input = capture.wait()?;
        assert_eq!(output.device, requested);
        assert_eq!(input.device, requested);
        let result = Wave::read(&input.path)?;
        assert_eq!(result.channels, 1);
        assert_eq!(result.sample_rate, rate);
        let (_, score) = locate_chirp(&result.samples, &signal)
            .context("Right-channel chirp missing from mono return")?;
        println!("Selected endpoint {requested}: right-channel correlation {score:.4}");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn disconnected_explicit_endpoints_do_not_open_a_default_device() {
        let missing = Some("wasapi:openlab-deliberately-absent-endpoint".into());
        let routing = AudioRouting {
            input_id: missing.clone(),
            output_id: missing,
            ..Default::default()
        };
        for (source, kind) in [(Input::Default, "input"), (Input::OutputLoopback, "output")] {
            let error = routing.format(source).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("Selected audio {kind} is unavailable"))
            );
        }
    }

    #[test]
    fn routes_native_channels_into_the_recording_and_monitor_frame() {
        let source = [0.1, -0.2, 0.3, -0.4];
        for (native, mono, expected, width) in [
            (1, None, [0.1, 0.], 1),
            (4, None, [0.1, -0.2], 2),
            (4, Some(2), [-0.2, 0.], 1),
            (4, Some(4), [-0.4, 0.], 1),
        ] {
            let route = CaptureChannels::new(native, mono).unwrap();
            assert_eq!(route.count(), width);
            assert_eq!(route.read(&source[..usize::from(native)]), expected);
        }
        assert!(CaptureChannels::new(0, None).is_err());
        assert!(CaptureChannels::new(2, Some(0)).is_err());
        assert!(CaptureChannels::new(2, Some(3)).is_err());
    }
}
