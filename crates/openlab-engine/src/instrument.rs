use openlab_core::{Frame, Note, TrackKind, release_frames};
use std::f64::consts::TAU;

pub struct Voice {
    note: Note,
    rate: f64,
    hz: f64,
    kind: TrackKind,
    end: Frame,
}

impl Voice {
    pub fn new(note: Note, kind: TrackKind, rate: u32) -> Self {
        Self {
            note,
            kind,
            rate: f64::from(rate),
            hz: 440.0 * 2_f64.powf((f64::from(note.key) - 69.0) / 12.0),
            end: note.start + note.frames + release_frames(rate),
        }
    }

    pub fn start(&self) -> Frame {
        self.note.start
    }
    pub fn end(&self) -> Frame {
        self.end
    }

    pub fn sample(&self, frame: Frame) -> f64 {
        let offset = frame - self.note.start;
        let t = offset as f64 / self.rate;
        let gate = self.note.frames as f64 / self.rate;
        let release = ((self.end - frame) as f64
            / (self.end - self.start() - self.note.frames) as f64)
            .min(1.0);
        let velocity = f64::from(self.note.velocity) / 127.0;
        let signal = if self.kind == TrackKind::Drums {
            self.drum(offset, t) * (t / 0.001).min(1.0)
        } else if self.hz < self.rate * 0.48 {
            let phase = TAU * self.hz * t;
            let mut tone = phase.sin();
            if self.hz * 3.0 < self.rate * 0.48 {
                tone += (3.0 * phase).sin() * 0.13;
            }
            if self.hz * 5.0 < self.rate * 0.48 {
                tone += (5.0 * phase).sin() * 0.045;
            }
            let attack = (t / 0.007).min(1.0);
            tone * 0.24 * attack * (0.72 + 0.28 * (-t.min(gate) * 6.0).exp())
        } else {
            0.0
        };
        signal * release * velocity
    }

    fn drum(&self, frame: Frame, t: f64) -> f64 {
        let noise = noise_at(frame, self.note.start, self.note.key);
        let bright =
            (noise - noise_at(frame.wrapping_sub(1), self.note.start, self.note.key)) * 0.5;
        match self.note.key {
            35 | 36 => {
                let phase = TAU * (48.0 * t + 2.6 * (1.0 - (-42.0 * t).exp()));
                0.63 * phase.sin() * (-22.0 * t).exp() + 0.10 * bright * (-280.0 * t).exp()
            }
            38 | 40 => 0.35 * (0.78 * noise + 0.22 * (TAU * 178.0 * t).sin()) * (-34.0 * t).exp(),
            39 => {
                let bursts = [0.0, 0.011, 0.023]
                    .iter()
                    .filter(|&&start| start <= t)
                    .map(|&start| (-(t - start) * 125.0).exp())
                    .sum::<f64>();
                0.24 * bright * bursts
            }
            42 | 44 | 46 => {
                let decay = if self.note.key == 46 { 16.0 } else { 63.0 };
                0.29 * bright * (-decay * t).exp()
            }
            _ => 0.32 * (TAU * self.hz.clamp(60.0, 480.0) * t).sin() * (-27.0 * t).exp(),
        }
    }
}

fn noise_at(frame: Frame, start: Frame, key: u8) -> f64 {
    let mut value = frame
        .wrapping_add(start.rotate_left(13))
        .wrapping_add(u64::from(key) * 7919);
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^= value >> 31;
    f64::from((value >> 32) as u32) * (2.0 / f64::from(u32::MAX)) - 1.0
}
