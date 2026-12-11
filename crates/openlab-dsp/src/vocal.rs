use crate::{Effect, biquad, db_gain, delay_frames, finite};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

pub const GRAPHIC_BANDS: [f32; 7] = [100., 200., 400., 800., 1600., 3200., 6400.];

const fn full_mix() -> f32 {
    1.
}
const fn gate_range() -> f32 {
    72.0412
}
const fn de_esser_range() -> f32 {
    18.
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VocalFx {
    KneeComp {
        threshold: f32,
        ratio: f32,
        attack_ms: f32,
        release_ms: f32,
        knee: f32,
        #[serde(default)]
        makeup_db: f32,
        #[serde(default = "full_mix")]
        mix: f32,
    },
    Gate {
        threshold: f32,
        attack_ms: f32,
        release_ms: f32,
        #[serde(default)]
        hold_ms: f32,
        #[serde(default = "gate_range")]
        range_db: f32,
    },
    DeEsser {
        threshold: f32,
        hz: f32,
        #[serde(default)]
        split_band: bool,
        #[serde(default = "de_esser_range")]
        range_db: f32,
    },
    ToneEq {
        low: f32,
        mid: f32,
        high: f32,
        mid_hz: f32,
    },
    FilterDelay {
        ms: f32,
        feedback: f32,
        high_pass: f32,
        low_pass: f32,
        dry: f32,
        wet: f32,
        level: f32,
    },
    GraphicEq {
        bands: [f32; 7],
        level: f32,
    },
    Room {
        mix: f32,
        size: f32,
        tone: f32,
        #[serde(default)]
        pre_delay_ms: f32,
    },
}
impl VocalFx {
    pub fn name(self) -> &'static str {
        match self {
            Self::KneeComp { .. } => "Digital Compressor",
            Self::Gate { .. } => "Noise Gate",
            Self::DeEsser { .. } => "De-Esser",
            Self::ToneEq { .. } => "Three-Band EQ",
            Self::FilterDelay { .. } => "Filtered Delay",
            Self::GraphicEq { .. } => "Graphic EQ",
            Self::Room { .. } => "Room Reverb",
        }
    }
    pub(crate) fn valid(self) -> bool {
        let unit = |v| (0.0..=1.0).contains(&v);
        let db = |v| (-15.0..=15.0).contains(&v);
        let threshold_ok = |v| (-80.0..=0.0).contains(&v);
        match self {
            Self::KneeComp {
                threshold,
                ratio,
                attack_ms,
                release_ms,
                knee,
                makeup_db,
                mix,
            } => {
                threshold_ok(threshold)
                    && (1.0..=20.0).contains(&ratio)
                    && (0.1..=150.0).contains(&attack_ms)
                    && (5.0..=1000.0).contains(&release_ms)
                    && (0.0..=24.0).contains(&knee)
                    && (-12.0..=24.0).contains(&makeup_db)
                    && unit(mix)
            }
            Self::Gate {
                threshold,
                attack_ms,
                release_ms,
                hold_ms,
                range_db,
            } => {
                threshold_ok(threshold)
                    && (0.1..=100.0).contains(&attack_ms)
                    && (10.0..=1000.0).contains(&release_ms)
                    && (0.0..=500.0).contains(&hold_ms)
                    && (0.0..=80.0).contains(&range_db)
            }
            Self::DeEsser {
                threshold,
                hz,
                range_db,
                ..
            } => {
                threshold_ok(threshold)
                    && (2_000.0..=16_000.0).contains(&hz)
                    && (0.0..=24.0).contains(&range_db)
            }
            Self::ToneEq {
                low,
                mid,
                high,
                mid_hz,
            } => [low, mid, high].into_iter().all(db) && (200.0..=7000.0).contains(&mid_hz),
            Self::FilterDelay {
                ms,
                feedback,
                high_pass,
                low_pass,
                dry,
                wet,
                level,
            } => {
                (1.0..=1200.0).contains(&ms)
                    && (0.0..=0.8).contains(&feedback)
                    && (30.0..=2000.0).contains(&high_pass)
                    && (2000.0..=16000.0).contains(&low_pass)
                    && unit(dry)
                    && unit(wet)
                    && db(level)
            }
            Self::GraphicEq { bands, level } => bands.into_iter().all(db) && db(level),
            Self::Room {
                mix,
                size,
                tone,
                pre_delay_ms,
            } => [mix, size, tone].into_iter().all(unit) && (0.0..=200.0).contains(&pre_delay_ms),
        }
    }
    pub(crate) fn tail(self, rate: u32) -> u64 {
        match self {
            Self::FilterDelay {
                ms, feedback, wet, ..
            } if wet > 0.0 => {
                let turns = if feedback == 0. {
                    1
                } else {
                    (0.000001_f64.ln() / f64::from(feedback).ln()).ceil() as u64 + 1
                };
                delay_frames(ms, rate) as u64 * turns + u64::from(rate) / 2
            }
            Self::Room {
                mix,
                size,
                pre_delay_ms,
                ..
            } if mix > 0. => {
                (f64::from(rate) * (room_decay(size) * 2.0 + 0.25)).ceil() as u64
                    + if pre_delay_ms > 0. {
                        delay_frames(pre_delay_ms, rate) as u64
                    } else {
                        0
                    }
            }
            Self::ToneEq { low, mid, high, .. } if low != 0. || mid != 0. || high != 0. => {
                u64::from(rate) / 4
            }
            Self::GraphicEq { bands, .. } if bands.iter().any(|&gain| gain != 0.) => {
                u64::from(rate) / 4
            }
            _ => 0,
        }
    }
}

pub(crate) enum VocalProcessor {
    Comp {
        threshold: f64,
        slope: f64,
        knee: f64,
        follower: Follower,
        makeup: f64,
        mix: f64,
    },
    Gate {
        open: f64,
        follower: Follower,
        gain: Follower,
        is_open: bool,
        floor: f64,
        hold: usize,
        remaining: usize,
    },
    DeEss {
        high: Biquad,
        follower: Follower,
        threshold: f64,
        range: f64,
        split: Option<Biquad>,
    },
    Eq {
        filters: Vec<Biquad>,
        level: f64,
    },
    Delay {
        tap: DelayLine,
        high: Biquad,
        low: Biquad,
        feedback: f64,
        dry: f64,
        wet: f64,
        level: f64,
    },
    Reverb(Room),
}

impl VocalProcessor {
    pub(crate) fn new(effect: VocalFx, rate: u32) -> Self {
        let q = 0.707;
        let hp = |hz| Biquad::new(biquad(Effect::HighPass { hz, q }, rate, hz, q));
        let lp = |hz| Biquad::new(biquad(Effect::LowPass { hz, q }, rate, hz, q));
        let bell = |hz, db, q| Biquad::new(biquad(Effect::PeakEq { hz, q, db }, rate, hz, q));
        match effect {
            VocalFx::KneeComp {
                threshold,
                ratio,
                attack_ms,
                release_ms,
                knee,
                makeup_db,
                mix,
            } => Self::Comp {
                threshold: threshold.into(),
                slope: 1. / f64::from(ratio) - 1.,
                knee: knee.into(),
                follower: Follower::new(rate, attack_ms, release_ms),
                makeup: db_gain(makeup_db.into()),
                mix: mix.into(),
            },
            VocalFx::Gate {
                threshold,
                attack_ms,
                release_ms,
                hold_ms,
                range_db,
            } => Self::Gate {
                open: db_gain(threshold.into()),
                follower: Follower::new(rate, 0.25, 14.),
                gain: Follower::new(rate, attack_ms, release_ms),
                is_open: false,
                floor: db_gain(-f64::from(range_db)),
                hold: (f64::from(hold_ms) * f64::from(rate) / 1000.).round() as usize,
                remaining: 0,
            },
            VocalFx::DeEsser {
                threshold,
                hz,
                range_db,
                split_band,
            } => Self::DeEss {
                high: hp(hz),
                follower: Follower::new(rate, 0.65, 45.),
                threshold: threshold.into(),
                range: range_db.into(),
                split: split_band.then(|| {
                    let g = (PI * (f64::from(hz) / f64::from(rate)).min(0.45)).tan();
                    let b = 1. / (1. + g);
                    Biquad::new([b, -b, 0., (g - 1.) * b, 0.])
                }),
            },
            VocalFx::ToneEq {
                low,
                mid,
                high,
                mid_hz,
            } => {
                let mut filters = Vec::new();
                if low != 0. {
                    filters.push(Biquad::new(shelf(rate, 200., low, false)));
                }
                if mid != 0. {
                    filters.push(bell(mid_hz, mid, 1.0));
                }
                if high != 0. {
                    filters.push(Biquad::new(shelf(rate, 5000., high, true)));
                }
                Self::Eq { filters, level: 1. }
            }
            VocalFx::GraphicEq { bands, level } => Self::Eq {
                filters: GRAPHIC_BANDS
                    .into_iter()
                    .zip(bands)
                    .filter(|&(_, db)| db != 0.)
                    .map(|(hz, db)| bell(hz, db, 1.414))
                    .collect(),
                level: db_gain(level.into()),
            },
            VocalFx::FilterDelay {
                ms,
                feedback,
                high_pass,
                low_pass,
                dry,
                wet,
                level,
            } => Self::Delay {
                tap: DelayLine::new(delay_frames(ms, rate)),
                high: hp(high_pass),
                low: lp(low_pass),
                feedback: feedback.into(),
                dry: dry.into(),
                wet: wet.into(),
                level: db_gain(level.into()),
            },
            VocalFx::Room {
                mix,
                size,
                tone,
                pre_delay_ms,
            } => Self::Reverb(Room::new(rate, mix, size, tone, pre_delay_ms)),
        }
    }

    pub(crate) fn process(&mut self, frame: [f64; 2]) -> [f64; 2] {
        match self {
            Self::Comp {
                threshold,
                slope,
                knee,
                follower,
                makeup,
                mix,
            } => {
                let excess = to_db(follower.follow(peak(frame))) - *threshold;
                let above = if *knee > 0. && excess.abs() < *knee * 0.5 {
                    (excess + *knee * 0.5).powi(2) / (2. * *knee)
                } else {
                    excess.max(0.)
                };
                let wet = *makeup * db_gain(above * *slope);
                frame.map(|s| s * (1. + *mix * (wet - 1.)))
            }
            Self::Gate {
                open,
                follower,
                gain,
                is_open,
                floor,
                hold,
                remaining,
            } => {
                let level = follower.follow(peak(frame));
                let detected = level >= if *is_open { *open * 0.71 } else { *open };
                *is_open = detected || *remaining > 0;
                *remaining = if detected {
                    *hold
                } else {
                    remaining.saturating_sub(1)
                };
                let multiplier = if *floor == 1. {
                    1.
                } else {
                    gain.follow(if *is_open { 1. } else { *floor })
                };
                frame.map(|s| s * multiplier)
            }
            Self::DeEss {
                high,
                follower,
                threshold,
                range,
                split,
            } => {
                let band = high.process(frame);
                let above = (to_db(follower.follow(peak(band))) - *threshold).max(0.);
                let gain = db_gain((-0.74 * above).max(-*range));
                if let Some(filter) = split {
                    // The complementary low band and the attenuated high band sum
                    // to the input when no sibilance is detected.
                    let high = filter.process(frame);
                    std::array::from_fn(|ch| frame[ch] + high[ch] * (gain - 1.))
                } else {
                    frame.map(|sample| sample * gain)
                }
            }
            Self::Eq { filters, level } => filters
                .iter_mut()
                .fold(frame, |f, b| b.process(f))
                .map(|s| s * *level),
            Self::Delay {
                tap,
                high,
                low,
                feedback,
                dry,
                wet,
                level,
            } => {
                let old = low.process(high.process(tap.read()));
                tap.push([frame[0] + old[0] * *feedback, frame[1] + old[1] * *feedback]);
                [
                    (frame[0] * *dry + old[0] * *wet) * *level,
                    (frame[1] * *dry + old[1] * *wet) * *level,
                ]
            }
            Self::Reverb(room) => room.process(frame),
        }
    }
}
fn peak([l, r]: [f64; 2]) -> f64 {
    l.abs().max(r.abs())
}
fn to_db(x: f64) -> f64 {
    20. * x.max(1e-20).log10()
}

pub(crate) struct Follower {
    attack: f64,
    release: f64,
    value: f64,
}
impl Follower {
    fn new(rate: u32, attack: f32, release: f32) -> Self {
        let factor = |ms: f32| (-1000. / (f64::from(rate) * f64::from(ms))).exp();
        Self {
            attack: factor(attack),
            release: factor(release),
            value: 0.,
        }
    }
    fn follow(&mut self, x: f64) -> f64 {
        let factor = if x > self.value {
            self.attack
        } else {
            self.release
        };
        self.value = finite(x + factor * (self.value - x));
        self.value
    }
}

pub(crate) struct Biquad {
    coefficients: [f64; 5],
    delay: [[f64; 2]; 2],
}
impl Biquad {
    fn new(coefficients: [f64; 5]) -> Self {
        Self {
            coefficients,
            delay: [[0.; 2]; 2],
        }
    }
    fn process(&mut self, frame: [f64; 2]) -> [f64; 2] {
        let [b0, b1, b2, a1, a2] = self.coefficients;
        std::array::from_fn(|i| {
            let x = frame[i];
            let [z1, z2] = self.delay[i];
            let y = finite(b0 * x + z1);
            self.delay[i] = [finite(b1 * x - a1 * y + z2), finite(b2 * x - a2 * y)];
            y
        })
    }
}
fn shelf(rate: u32, hz: f64, db: f32, high: bool) -> [f64; 5] {
    let a = db_gain(f64::from(db) * 0.5);
    let (s, c) = (TAU * (hz / f64::from(rate)).min(0.45)).sin_cos();
    let plus = a + 1.;
    let minus = a - 1.;
    let beta = (2. * a).sqrt() * s;
    let (b0, b1, b2, a0, a1, a2) = if high {
        (
            a * (plus + minus * c + beta),
            -2. * a * (minus + plus * c),
            a * (plus + minus * c - beta),
            plus - minus * c + beta,
            2. * (minus - plus * c),
            plus - minus * c - beta,
        )
    } else {
        (
            a * (plus - minus * c + beta),
            2. * a * (minus - plus * c),
            a * (plus - minus * c - beta),
            plus + minus * c + beta,
            -2. * (minus + plus * c),
            plus + minus * c - beta,
        )
    };
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

pub(crate) struct DelayLine {
    frames: Vec<[f64; 2]>,
    index: usize,
}
impl DelayLine {
    fn new(len: usize) -> Self {
        Self {
            frames: vec![[0.; 2]; len],
            index: 0,
        }
    }
    fn read(&self) -> [f64; 2] {
        self.frames[self.index]
    }
    fn push(&mut self, v: [f64; 2]) {
        self.frames[self.index] = v.map(finite);
        self.index += 1;
        if self.index == self.frames.len() {
            self.index = 0;
        }
    }
}

struct Comb {
    line: DelayLine,
    damped: [f64; 2],
    feedback: f64,
}
pub(crate) struct Room {
    combs: [Comb; 4],
    diffusers: [DelayLine; 2],
    mix: f64,
    damp: f64,
    pre_delay: Option<DelayLine>,
}
fn room_decay(size: f32) -> f64 {
    0.24 + 2.35 * f64::from(size)
}
impl Room {
    fn new(rate: u32, mix: f32, size: f32, tone: f32, pre_delay_ms: f32) -> Self {
        let scale = 0.85 + 0.65 * size;
        let decay = room_decay(size);
        let combs = [27.7, 33.3, 39.9, 43.5].map(|ms| {
            let n = delay_frames(ms * scale, rate);
            Comb {
                line: DelayLine::new(n),
                damped: [0.; 2],
                feedback: 10_f64.powf(-3. * n as f64 / (decay * f64::from(rate))),
            }
        });
        let filter_hz = 1500. + 10000. * f64::from(tone);
        Self {
            combs,
            diffusers: [5.1, 2.3].map(|ms| DelayLine::new(delay_frames(ms * scale, rate))),
            mix: mix.into(),
            damp: (-TAU * filter_hz / f64::from(rate)).exp(),
            pre_delay: (pre_delay_ms > 0.)
                .then(|| DelayLine::new(delay_frames(pre_delay_ms, rate))),
        }
    }
    fn process(&mut self, x: [f64; 2]) -> [f64; 2] {
        let excitation = if let Some(delay) = &mut self.pre_delay {
            let delayed = delay.read();
            delay.push(x);
            delayed
        } else {
            x
        };
        let mut wet = [0.; 2];
        for (i, c) in self.combs.iter_mut().enumerate() {
            let seen = c.line.read();
            c.damped = std::array::from_fn(|ch| {
                finite(seen[ch] * (1. - self.damp) + self.damp * c.damped[ch])
            });
            // Each comb has a different time. Crossfeed pairs for a stereo room from mono input.
            let feed = if i % 2 == 0 {
                excitation
            } else {
                [excitation[1], excitation[0]]
            };
            c.line.push(std::array::from_fn(|ch| {
                feed[ch] * 0.25 + c.feedback * c.damped[ch]
            }));
            wet[0] += seen[0];
            wet[1] += if i % 2 == 0 { seen[1] } else { -seen[1] };
        }
        for diffuser in &mut self.diffusers {
            let stored = diffuser.read();
            let out = std::array::from_fn(|ch| stored[ch] - 0.53 * wet[ch]);
            diffuser.push(std::array::from_fn(|ch| wet[ch] + 0.53 * out[ch]));
            wet = out;
        }
        std::array::from_fn(|ch| x[ch] * (1. - self.mix) + wet[ch] * self.mix)
    }
}
