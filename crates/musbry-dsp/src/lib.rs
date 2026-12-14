#![forbid(unsafe_code)]

mod presets;
mod resample;
pub use resample::{Resampler, resampled_frames};
mod vocal;
pub use presets::{FACTORY_CHAINS, LAROI_PRESET, VOCAL_STOCK};
use vocal::VocalProcessor;
pub use vocal::{GRAPHIC_BANDS, VocalFx};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Insert {
    pub enabled: bool,
    pub settings: Effect,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    Vocal {
        #[serde(flatten)]
        processor: VocalFx,
    },
    HighPass {
        hz: f32,
        q: f32,
    },
    LowPass {
        hz: f32,
        q: f32,
    },
    PeakEq {
        hz: f32,
        q: f32,
        db: f32,
    },
    Compressor {
        threshold: f32,
        ratio: f32,
        attack_ms: f32,
        release_ms: f32,
        makeup: f32,
    },
    SoftClip {
        drive_db: f32,
        mix: f32,
    },
    Delay {
        ms: f32,
        feedback: f32,
        mix: f32,
    },
}

pub const PRESETS: [(&str, Effect); 8] = [
    ("Vocal rumble cut", Effect::HighPass { hz: 85.0, q: 0.707 }),
    (
        "Warm low-pass",
        Effect::LowPass {
            hz: 6_000.0,
            q: 0.707,
        },
    ),
    (
        "Vocal presence",
        Effect::PeakEq {
            hz: 3_200.0,
            q: 0.85,
            db: 2.5,
        },
    ),
    (
        "Boxiness cut",
        Effect::PeakEq {
            hz: 420.0,
            q: 1.25,
            db: -3.0,
        },
    ),
    (
        "Vocal leveling",
        Effect::Compressor {
            threshold: -18.0,
            ratio: 3.0,
            attack_ms: 12.0,
            release_ms: 110.0,
            makeup: 2.0,
        },
    ),
    (
        "Parallel soft clip",
        Effect::SoftClip {
            drive_db: 7.0,
            mix: 0.40,
        },
    ),
    (
        "Short slap echo",
        Effect::Delay {
            ms: 92.0,
            feedback: 0.0,
            mix: 0.23,
        },
    ),
    (
        "Quarter-second echo",
        Effect::Delay {
            ms: 250.0,
            feedback: 0.36,
            mix: 0.22,
        },
    ),
];

impl Effect {
    pub fn name(self) -> &'static str {
        match self {
            Self::Vocal { processor } => processor.name(),
            Self::HighPass { .. } => "High-pass filter",
            Self::LowPass { .. } => "Low-pass filter",
            Self::PeakEq { .. } => "Parametric EQ",
            Self::Compressor { .. } => "Compressor",
            Self::SoftClip { .. } => "Soft clip",
            Self::Delay { .. } => "Feedback delay",
        }
    }

    pub fn validate(self) -> Result<()> {
        let frequency = |hz, q| (30.0..=16_000.0).contains(&hz) && (0.35..=10.0).contains(&q);
        let wet = |mix| (0.0..=1.0).contains(&mix);
        let valid = match self {
            Self::Vocal { processor } => processor.valid(),
            Self::HighPass { hz, q } | Self::LowPass { hz, q } => frequency(hz, q),
            Self::PeakEq { hz, q, db } => frequency(hz, q) && (-18.0..=18.0).contains(&db),
            Self::Compressor {
                threshold,
                ratio,
                attack_ms,
                release_ms,
                makeup,
            } => {
                (-60.0..=0.0).contains(&threshold)
                    && (1.0..=20.0).contains(&ratio)
                    && (0.1..=100.0).contains(&attack_ms)
                    && (5.0..=1000.0).contains(&release_ms)
                    && (0.0..=18.0).contains(&makeup)
            }
            Self::SoftClip { drive_db, mix } => (0.0..=24.0).contains(&drive_db) && wet(mix),
            Self::Delay { ms, feedback, mix } => {
                (1.0..=1200.0).contains(&ms) && (0.0..=0.8).contains(&feedback) && wet(mix)
            }
        };
        ensure!(valid, "{} contains an invalid parameter", self.name());
        Ok(())
    }

    pub fn tail(self, rate: u32) -> u64 {
        match self {
            Self::Vocal { processor } => processor.tail(rate),
            Self::Delay { ms, feedback, mix } if mix > 0.0 => {
                let taps = if feedback == 0.0 {
                    1
                } else {
                    (0.0001_f64.ln() / f64::from(feedback).ln()).ceil() as u64 + 1
                };
                delay_frames(ms, rate) as u64 * taps
            }
            Self::HighPass { hz, q } | Self::LowPass { hz, q } | Self::PeakEq { hz, q, .. } => {
                if matches!(self, Self::PeakEq { db: 0.0, .. }) {
                    return 0;
                }
                let [_, _, _, a1, a2] = biquad(self, rate, hz, q);
                let discriminant = a1 * a1 - 4.0 * a2;
                let radius = if discriminant < 0.0 {
                    a2.sqrt()
                } else {
                    (a1.abs() + discriminant.sqrt()) * 0.5
                };
                // Decay to -120 dB, with extra room for gain and near-repeated poles.
                if radius > 0.0 && radius < 1.0 {
                    (1.25 * 1.0e-6_f64.ln() / radius.ln()).ceil() as u64 + 2
                } else {
                    2
                }
            }
            _ => 0,
        }
    }
}

pub struct Processor(State);

enum State {
    Vocal(Box<VocalProcessor>),
    Filter {
        coefficients: [f64; 5],
        memory: [[f64; 2]; 2],
    },
    Compressor {
        threshold: f64,
        slope: f64,
        attack: f64,
        release: f64,
        makeup: f64,
        level: f64,
    },
    SoftClip {
        drive: f64,
        wet: f64,
    },
    Delay {
        ring: Vec<[f64; 2]>,
        cursor: usize,
        feedback: f64,
        wet: f64,
    },
}

impl Processor {
    pub fn new(effect: Effect, rate: u32) -> Result<Self> {
        ensure!(
            (8_000..=192_000).contains(&rate),
            "Invalid processor sample rate"
        );
        effect.validate()?;
        let smooth = |ms: f32| (-1.0 / (f64::from(ms) * 0.001 * f64::from(rate))).exp();
        let state = match effect {
            Effect::Vocal { processor } => {
                State::Vocal(Box::new(VocalProcessor::new(processor, rate)))
            }
            Effect::HighPass { hz, q }
            | Effect::LowPass { hz, q }
            | Effect::PeakEq { hz, q, .. } => State::Filter {
                coefficients: biquad(effect, rate, hz, q),
                memory: [[0.0; 2]; 2],
            },
            Effect::Compressor {
                threshold,
                ratio,
                attack_ms,
                release_ms,
                makeup,
            } => State::Compressor {
                threshold: f64::from(threshold),
                slope: 1.0 / f64::from(ratio) - 1.0,
                attack: smooth(attack_ms),
                release: smooth(release_ms),
                makeup: db_gain(f64::from(makeup)),
                level: 0.0,
            },
            Effect::SoftClip { drive_db, mix } => State::SoftClip {
                drive: db_gain(f64::from(drive_db)),
                wet: f64::from(mix),
            },
            Effect::Delay { ms, feedback, mix } => State::Delay {
                ring: vec![[0.0; 2]; delay_frames(ms, rate)],
                cursor: 0,
                feedback: f64::from(feedback),
                wet: f64::from(mix),
            },
        };
        Ok(Self(state))
    }

    pub fn process(&mut self, frame: [f64; 2]) -> [f64; 2] {
        let frame = frame.map(finite);
        match &mut self.0 {
            State::Vocal(fx) => fx.process(frame),
            State::Filter {
                coefficients: [b0, b1, b2, a1, a2],
                memory,
            } => std::array::from_fn(|ch| {
                let x = frame[ch];
                let [z1, z2] = memory[ch];
                let y = finite(*b0 * x + z1);
                memory[ch] = [finite(*b1 * x - *a1 * y + z2), finite(*b2 * x - *a2 * y)];
                y
            }),
            State::Compressor {
                threshold,
                slope,
                attack,
                release,
                makeup,
                level,
            } => {
                let peak = frame[0].abs().max(frame[1].abs());
                let coeff = if peak > *level { *attack } else { *release };
                *level = finite(peak + coeff * (*level - peak));
                let above = (20.0 * level.max(1.0e-20).log10() - *threshold).max(0.0);
                let gain = db_gain(above * *slope) * *makeup;
                frame.map(|sample| sample * gain)
            }
            State::SoftClip { drive, wet } => {
                frame.map(|sample| sample * (1.0 - *wet) + (sample * *drive).tanh() * *wet)
            }
            State::Delay {
                ring,
                cursor,
                feedback,
                wet,
            } => {
                let old = ring[*cursor];
                ring[*cursor] = std::array::from_fn(|ch| finite(frame[ch] + old[ch] * *feedback));
                *cursor = (*cursor + 1) % ring.len();
                std::array::from_fn(|ch| frame[ch] * (1.0 - *wet) + old[ch] * *wet)
            }
        }
    }
}

pub fn db_gain(db: f64) -> f64 {
    10_f64.powf(db / 20.0)
}

fn finite(value: f64) -> f64 {
    if value.is_normal() { value } else { 0.0 }
}

fn delay_frames(ms: f32, rate: u32) -> usize {
    (f64::from(ms) * 0.001 * f64::from(rate)).round().max(1.0) as usize
}

fn biquad(effect: Effect, rate: u32, hz: f32, q: f32) -> [f64; 5] {
    let rate = f64::from(rate);
    let omega = TAU * f64::from(hz).min(rate * 0.45) / rate;
    let (sin, c) = omega.sin_cos();
    let alpha = sin / (2.0 * f64::from(q));
    let (b0, b1, b2, a0, a1, a2) = match effect {
        Effect::HighPass { .. } => (
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        ),
        Effect::LowPass { .. } => (
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        ),
        Effect::PeakEq { db, .. } => {
            let a = db_gain(f64::from(db) / 2.0);
            (
                1.0 + alpha * a,
                -2.0 * c,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * c,
                1.0 - alpha / a,
            )
        }
        _ => unreachable!(),
    };
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone_gain(effect: Effect, rate: u32, hz: f64) -> f64 {
        let mut processor = Processor::new(effect, rate).unwrap();
        let mut input = 0.0;
        let mut output = 0.0;
        for frame in 0..(rate / 2) {
            let signal = (TAU * hz * f64::from(frame) / f64::from(rate)).sin() * 0.25;
            let [result, silent] = processor.process([signal, 0.0]);
            assert_eq!(silent, 0.0);
            if frame >= rate / 4 {
                input += signal * signal;
                output += result * result;
            }
        }
        (output / input).sqrt()
    }

    #[test]
    fn filters_have_distinct_and_correct_frequency_responses_at_supported_rates() {
        for rate in [44_100, 48_000, 96_000] {
            let high = Effect::HighPass {
                hz: 1000.0,
                q: 0.707,
            };
            let low = Effect::LowPass {
                hz: 1000.0,
                q: 0.707,
            };
            let eq = Effect::PeakEq {
                hz: 1000.0,
                q: 1.0,
                db: 6.0,
            };
            assert!(tone_gain(high, rate, 100.0) < 0.011);
            assert!(tone_gain(low, rate, 5000.0) < 0.045);
            assert!((tone_gain(high, rate, 1000.0) - 0.707).abs() < 0.001);
            assert!((tone_gain(low, rate, 1000.0) - 0.707).abs() < 0.001);
            assert!((tone_gain(eq, rate, 1000.0) - db_gain(6.0)).abs() < 0.001);
        }
    }

    #[test]
    fn compressor_reduces_linked_peaks_and_soft_clip_is_odd_and_bounded() {
        let mut comp = Processor::new(
            Effect::Compressor {
                threshold: -20.0,
                ratio: 4.0,
                attack_ms: 3.0,
                release_ms: 120.0,
                makeup: 0.0,
            },
            48_000,
        )
        .unwrap();
        let mut linked = [0.0; 2];
        for _ in 0..4_800 {
            linked = comp.process([1.0, -0.5]);
        }
        assert!((linked[0] - db_gain(-15.0)).abs() < 1.0e-10);
        assert_eq!(linked[0], -linked[1] * 2.0);
        let mut soft = Processor::new(
            Effect::SoftClip {
                drive_db: 24.0,
                mix: 1.0,
            },
            96_000,
        )
        .unwrap();
        let shaped = soft.process([-0.5, 0.5]);
        assert_eq!(shaped[0], -shaped[1]);
        assert!((0.95..=1.0).contains(&shaped[1]));
        assert_eq!(soft.process([f64::NAN, f64::INFINITY]), [0.0; 2]);
    }

    #[test]
    fn feedback_delay_returns_impulses_at_exact_requested_frames() {
        let effect = Effect::Delay {
            ms: 10.0,
            feedback: 0.5,
            mix: 1.0,
        };
        let mut delay = Processor::new(effect, 48_000).unwrap();
        for frame in 0..1441 {
            let input = if frame == 0 { [0.8, -0.4] } else { [0.0; 2] };
            let expected = match frame {
                480 => [0.8, -0.4],
                960 => [0.4, -0.2],
                1440 => [0.2, -0.1],
                _ => [0.0; 2],
            };
            assert_eq!(delay.process(input), expected);
        }
        assert!(effect.tail(48_000) > 1440);
        assert!(
            Processor::new(
                Effect::Delay {
                    ms: 10.0,
                    feedback: 1.0,
                    mix: 1.0
                },
                48_000
            )
            .is_err()
        );
        for (_, preset) in PRESETS {
            preset.validate().unwrap();
        }
    }
}
