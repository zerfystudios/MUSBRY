use crate::{
    melody::scan_pitch_at,
    pitch::{MAX_SECONDS, Scale, copy_range, pitch_source, write_rendered_asset},
};
use anyhow::{Result, ensure};
use openlab_core::Frame;
use openlab_project::{RecordingWav, RenderClip, WavInput};
use std::path::Path;

#[derive(Clone, Copy)]
pub struct TuneSettings {
    pub root: u8,
    pub scale: Scale,
    pub amount: f32,
    pub retune_ms: f32,
    pub preserve_formants: bool,
}

pub fn render_tune(
    clip: &RenderClip,
    rate: u32,
    settings: TuneSettings,
    path: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<()> {
    ensure!(
        clip.frames <= Frame::from(rate) * MAX_SECONDS,
        "Pitch tools accept clips up to two minutes"
    );
    ensure!(
        (0.0..=1.0).contains(&settings.amount)
            && (0.0..=160.0).contains(&settings.retune_ms)
            && settings.root < 12,
        "Invalid OpenTune settings"
    );
    let mut input = pitch_source(clip, rate)?;
    let channels = input.info().channels;
    let mut dry = [[0.; 2]; 4096];
    if settings.amount == 0. {
        return write_rendered_asset(path, rate, channels, |output| {
            copy_range(
                &mut input,
                output,
                clip.source_start,
                clip.frames,
                &mut dry,
                &cancelled,
            )
        });
    }

    let mut readings = Vec::new();
    scan_pitch_at(clip, rate, (5, 30), &cancelled, |edge, pitched| {
        readings.push((edge, pitched.map(|(midi, _)| midi)));
    })?;
    let sections = voiced_sections(&readings, clip.frames, rate, settings);
    ensure!(!sections.is_empty(), "No voiced audio found to tune");
    let mut samples = Samples::new(clip, rate)?;
    write_rendered_asset(path, rate, channels, |output| {
        let mut cursor = 0;
        let mut mix = vec![Blend::default(); dry.len()];
        for section in sections {
            ensure!(!cancelled(), "Pitch render cancelled");
            copy_range(
                &mut input,
                output,
                clip.source_start + cursor,
                section.start() - cursor,
                &mut dry,
                &cancelled,
            )?;
            let grains = section.grains(&mut samples, settings.preserve_formants, &cancelled)?;
            for at in (section.start()..section.end).step_by(dry.len()) {
                ensure!(!cancelled(), "Pitch render cancelled");
                let count = (section.end - at).min(dry.len() as Frame) as usize;
                let blend = &mut mix[..count];
                input.read_at(clip.source_start + at, &mut dry[..count])?;
                blend.fill(Blend::default());
                // A grain spans at most one period to either side of its center.
                let radius_limit = f64::from(rate) / 65.;
                let first = grains.partition_point(|grain| grain.center < at as f64 - radius_limit);
                for grain in &grains[first..] {
                    if grain.center > (at as f64 + count as f64 + radius_limit) {
                        break;
                    }
                    grain.add(&mut samples, at, blend)?;
                }
                section.write(output, at, blend, &dry[..count], rate)?;
            }
            cursor = section.end;
        }
        copy_range(
            &mut input,
            output,
            clip.source_start + cursor,
            clip.frames - cursor,
            &mut dry,
            &cancelled,
        )
    })
}

#[derive(Clone, Copy)]
struct Periods {
    input: f64,
    output: f64,
}

struct Voiced {
    end: Frame,
    points: Vec<(Frame, Periods)>,
}

fn voiced_sections(
    readings: &[(Frame, Option<f32>)],
    frames: Frame,
    rate: u32,
    settings: TuneSettings,
) -> Vec<Voiced> {
    let mut result = Vec::new();
    let mut points = Vec::new();
    let mut target = None;
    let mut correction = 0.;
    let factor = if settings.retune_ms == 0. {
        1.
    } else {
        1. - (-5. / settings.retune_ms).exp()
    };
    for (index, &(at, pitch)) in readings.iter().enumerate() {
        if let Some(raw) = pitch {
            // Remove isolated octave errors between two matching observations.
            let pitch = match (readings.get(index.wrapping_sub(1)), readings.get(index + 1)) {
                (Some((_, Some(before))), Some((_, Some(after))))
                    if (before - after).abs() < 0.6 && (raw - before).abs() > 7. =>
                {
                    (before + after) * 0.5
                }
                _ => raw,
            };
            let nearest = settings.scale.target(settings.root, pitch);
            let note = target
                .filter(|old: &f32| (pitch - old).abs() <= (pitch - nearest).abs() + 0.12)
                .unwrap_or(nearest);
            target = Some(note);
            let shift = (note - pitch) * settings.amount;
            correction = if points.is_empty() {
                shift
            } else {
                correction + factor * (shift - correction)
            };
            let period =
                |midi: f32| f64::from(rate) / (440. * 2_f64.powf((f64::from(midi) - 69.) / 12.));
            points.push((
                at,
                Periods {
                    input: period(pitch),
                    output: period(pitch + correction),
                },
            ));
        } else {
            finish_section(&mut result, &mut points, at, rate);
            target = None;
        }
    }
    finish_section(&mut result, &mut points, frames, rate);
    result
}

fn finish_section(
    result: &mut Vec<Voiced>,
    points: &mut Vec<(Frame, Periods)>,
    end: Frame,
    rate: u32,
) {
    if points.len() >= 3 && end.saturating_sub(points[0].0) >= Frame::from(rate) * 14 / 1000 {
        result.push(Voiced {
            end,
            points: std::mem::take(points),
        });
    } else {
        points.clear();
    }
}

impl Voiced {
    fn start(&self) -> Frame {
        self.points[0].0
    }

    fn at(&self, at: f64) -> Periods {
        // Interpolate the source period to predict pulse locations. Hold the
        // output period between decisions so hard retune steps between notes.
        let next = self.points.partition_point(|point| point.0 as f64 <= at);
        let &(time, current) = &self.points[next.saturating_sub(1)];
        let Some(&(end, following)) = self.points.get(next) else {
            return current;
        };
        let width = (end - time).max(1) as f64;
        let weight = ((at - time as f64) / width).clamp(0., 1.);
        Periods {
            input: current.input + (following.input - current.input) * weight,
            output: current.output,
        }
    }

    fn grains(
        &self,
        samples: &mut Samples,
        preserve_formants: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<Grain>> {
        let mut grains = Vec::new();
        let mut center = self.start() as f64;
        let mut source = center;
        let mut next_source = self.next_mark(samples, source)?;
        while center < self.end as f64 {
            if grains.len().is_multiple_of(128) {
                ensure!(!cancelled(), "Pitch render cancelled");
            }
            while (next_source - center).abs() < (source - center).abs() {
                source = next_source;
                next_source = self.next_mark(samples, source)?;
            }
            let periods = self.at(center);
            let source_period = self.at(source).input;
            grains.push(Grain {
                center,
                source,
                radius: source_period.max(periods.output),
                speed: if preserve_formants {
                    1.
                } else {
                    source_period / periods.output
                },
            });
            center += self.at(center + 0.5 * periods.output).output;
        }
        Ok(grains)
    }

    fn next_mark(&self, samples: &mut Samples, previous: f64) -> Result<f64> {
        let period = self.at(previous + self.at(previous).input * 0.5).input;
        let predicted = previous + period;
        if predicted + period * 0.5 >= self.end as f64 {
            return Ok(predicted);
        }
        // Match the phase of the next pulse to the last one. Correlating across
        // both channels also works for doubled mono signals with opposite polarity.
        samples.cover(previous - period * 0.35, predicted + period * 0.62)?;
        let shape: [[f32; 2]; 20] =
            std::array::from_fn(|i| samples.at(previous + (i as f64 - 9.5) * (period / 30.)));
        let similarity = |mark: f64| {
            let (mut shared, mut energy) = (0., 0.);
            for (i, reference) in shape.iter().enumerate() {
                let sample = samples.at(mark + (i as f64 - 9.5) * (period / 30.));
                shared += reference[0] * sample[0] + reference[1] * sample[1];
                energy += sample[0] * sample[0] + sample[1] * sample[1];
            }
            shared / energy.max(1e-12).sqrt()
        };
        let spacing = period / 48.;
        let best = (-11..=11)
            .map(|step| {
                let at = predicted + f64::from(step) * spacing;
                (similarity(at), at)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap()
            .1;
        let a = f64::from(similarity(best - spacing));
        let b = f64::from(similarity(best));
        let c = f64::from(similarity(best + spacing));
        let curve = a - 2. * b + c;
        let refined = if curve < -1e-9 {
            (0.5 * (a - c) / curve).clamp(-0.5, 0.5)
        } else {
            0.
        };
        Ok(best + refined * spacing)
    }

    fn write(
        &self,
        output: &mut RecordingWav,
        at: Frame,
        blend: &[Blend],
        dry: &[[f32; 2]],
        rate: u32,
    ) -> Result<()> {
        let ramp = f64::from(rate) * 0.005;
        for (i, (mix, &raw)) in blend.iter().zip(dry).enumerate() {
            let frame = at + i as Frame;
            let edge = (frame - self.start()).min(self.end - frame - 1);
            let wet = (edge as f64 / ramp).min(1.) as f32;
            let raw = raw.map(crate::finite_sample);
            let sample = if mix.weight > 1e-5 {
                std::array::from_fn(|ch| raw[ch] + (mix.frame[ch] / mix.weight - raw[ch]) * wet)
            } else {
                raw
            };
            output.write(sample)?;
        }
        Ok(())
    }
}

struct Grain {
    center: f64,
    source: f64,
    radius: f64,
    speed: f64,
}

#[derive(Clone, Copy, Default)]
struct Blend {
    frame: [f32; 2],
    weight: f32,
}

impl Grain {
    fn add(&self, source: &mut Samples, at: Frame, block: &mut [Blend]) -> Result<()> {
        let start = (self.center - self.radius).ceil().max(at as f64) as Frame;
        let end = ((self.center + self.radius).ceil() as Frame).min(at + block.len() as Frame);
        if start >= end {
            return Ok(());
        }
        let read = |frame: Frame| self.source + (frame as f64 - self.center) * self.speed;
        source.cover(read(start), read(end))?;
        for frame in start..end {
            let f = ((frame as f64 - self.center).abs() / self.radius) as f32;
            let weight = (1. - f) * (1. - f) * (1. + 2. * f);
            let sample = source.at(read(frame));
            let mix = &mut block[(frame - at) as usize];
            mix.weight += weight;
            for (out, input) in mix.frame.iter_mut().zip(sample) {
                *out += input * weight;
            }
        }
        Ok(())
    }
}

struct Samples {
    input: WavInput,
    offset: Frame,
    frames: Frame,
    buffer: Vec<[f32; 2]>,
    start: Frame,
    count: Frame,
}

impl Samples {
    fn new(clip: &RenderClip, rate: u32) -> Result<Self> {
        Ok(Self {
            input: pitch_source(clip, rate)?,
            offset: clip.source_start,
            frames: clip.frames,
            buffer: vec![[0.; 2]; 16_384],
            start: 0,
            count: 0,
        })
    }

    fn cover(&mut self, from: f64, to: f64) -> Result<()> {
        let from = (from.floor() as Frame).min(self.frames - 1);
        let to = ((to.ceil() as Frame).min(self.frames - 1) + 2).min(self.frames);
        if from < self.start || to > self.start + self.count {
            self.start = from.saturating_sub(1024);
            self.count = (self.frames - self.start).min(self.buffer.len() as Frame);
            self.input.read_at(
                self.offset + self.start,
                &mut self.buffer[..self.count as usize],
            )?;
            for frame in &mut self.buffer[..self.count as usize] {
                *frame = frame.map(crate::finite_sample);
            }
        }
        Ok(())
    }

    fn at(&self, frame: f64) -> [f32; 2] {
        let frame = frame.clamp(0., (self.frames - 1) as f64);
        let floor = frame as Frame;
        let a = self.buffer[(floor - self.start) as usize];
        let b = self.buffer[(floor + 1).min(self.frames - 1).saturating_sub(self.start) as usize];
        let weight = (frame - floor as f64) as f32;
        std::array::from_fn(|ch| a[ch] + (b[ch] - a[ch]) * weight)
    }
}
