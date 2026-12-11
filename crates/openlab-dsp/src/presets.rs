use crate::Effect::{self, *};

use crate::VocalFx;

pub const LAROI_PRESET: &[Effect] = &vocal_chain(0.12, 0.12);
const MIDWXST_PRESET: &[Effect] = &vocal_chain(0.31, 0.21);
pub const VOCAL_STOCK: &[Effect] = &[
    Vocal {
        processor: VocalFx::KneeComp {
            threshold: -18.,
            ratio: 3.,
            attack_ms: 15.,
            release_ms: 100.,
            knee: 6.,
            makeup_db: 0.,
            mix: 1.,
        },
    },
    Vocal {
        processor: VocalFx::Gate {
            threshold: -45.,
            attack_ms: 4.,
            release_ms: 150.,
            hold_ms: 50.,
            range_db: 22.,
        },
    },
    Vocal {
        processor: VocalFx::DeEsser {
            threshold: -29.,
            hz: 6400.,
            split_band: true,
            range_db: 9.,
        },
    },
    Vocal {
        processor: VocalFx::ToneEq {
            low: 0.,
            mid: 0.,
            high: 0.,
            mid_hz: 1200.,
        },
    },
    Vocal {
        processor: VocalFx::FilterDelay {
            ms: 180.,
            feedback: 0.18,
            high_pass: 180.,
            low_pass: 6200.,
            dry: 1.,
            wet: 0.12,
            level: 0.,
        },
    },
    LAROI_PRESET[5],
    Vocal {
        processor: VocalFx::Room {
            mix: 0.12,
            size: 0.25,
            tone: 0.32,
            pre_delay_ms: 22.,
        },
    },
];

const fn vocal_chain(reverb_mix: f32, reverb_size: f32) -> [Effect; 7] {
    [
        Vocal {
            processor: VocalFx::KneeComp {
                threshold: -19.,
                ratio: 3.1,
                attack_ms: 22.,
                release_ms: 90.,
                knee: 6.,
                makeup_db: 0.,
                mix: 1.,
            },
        },
        Vocal {
            processor: VocalFx::Gate {
                threshold: -30.2,
                attack_ms: 5.,
                release_ms: 200.,
                hold_ms: 0.,
                range_db: 72.0412,
            },
        },
        Vocal {
            processor: VocalFx::DeEsser {
                threshold: -20.4,
                hz: 13982.,
                split_band: false,
                range_db: 18.,
            },
        },
        Vocal {
            processor: VocalFx::ToneEq {
                low: -2.5,
                mid: 0.,
                high: 3.,
                mid_hz: 1030.,
            },
        },
        Vocal {
            processor: VocalFx::FilterDelay {
                ms: 225.,
                feedback: 0.20,
                high_pass: 310.,
                low_pass: 5400.,
                dry: 1.,
                wet: 0.15,
                level: 0.,
            },
        },
        Vocal {
            processor: VocalFx::GraphicEq {
                bands: [0.; 7],
                level: 0.,
            },
        },
        Vocal {
            processor: VocalFx::Room {
                mix: reverb_mix,
                size: reverb_size,
                tone: 0.10,
                pre_delay_ms: 0.,
            },
        },
    ]
}

pub const FACTORY_CHAINS: &[(&str, &[Effect])] = &[
    ("Laroi Preset", LAROI_PRESET),
    ("midwxst", MIDWXST_PRESET),
    (
        "Vocal • Clear Lead",
        &[
            HighPass { hz: 82., q: 0.707 },
            PeakEq {
                hz: 280.,
                q: 1.2,
                db: -2.6,
            },
            Compressor {
                threshold: -21.,
                ratio: 3.,
                attack_ms: 14.,
                release_ms: 95.,
                makeup: 2.5,
            },
            PeakEq {
                hz: 3800.,
                q: 0.9,
                db: 2.1,
            },
        ],
    ),
    (
        "Vocal • Late Night",
        &[
            HighPass { hz: 110., q: 0.707 },
            Compressor {
                threshold: -23.,
                ratio: 3.7,
                attack_ms: 8.,
                release_ms: 135.,
                makeup: 2.,
            },
            LowPass {
                hz: 8200.,
                q: 0.707,
            },
            Delay {
                ms: 375.,
                feedback: 0.34,
                mix: 0.21,
            },
        ],
    ),
    (
        "Vocal • Close & Warm",
        &[
            HighPass { hz: 66., q: 0.707 },
            PeakEq {
                hz: 220.,
                q: 0.8,
                db: 1.6,
            },
            PeakEq {
                hz: 5500.,
                q: 1.1,
                db: -2.5,
            },
            Compressor {
                threshold: -18.,
                ratio: 2.3,
                attack_ms: 25.,
                release_ms: 150.,
                makeup: 1.5,
            },
        ],
    ),
    (
        "Drums • Pocket Punch",
        &[
            HighPass { hz: 30., q: 0.707 },
            PeakEq {
                hz: 95.,
                q: 1.0,
                db: 2.5,
            },
            Compressor {
                threshold: -13.,
                ratio: 4.,
                attack_ms: 27.,
                release_ms: 75.,
                makeup: 1.,
            },
            SoftClip {
                drive_db: 3.,
                mix: 0.24,
            },
        ],
    ),
    (
        "Bass • Low & Locked",
        &[
            HighPass { hz: 31., q: 0.707 },
            PeakEq {
                hz: 130.,
                q: 1.05,
                db: 1.7,
            },
            Compressor {
                threshold: -20.,
                ratio: 4.5,
                attack_ms: 18.,
                release_ms: 115.,
                makeup: 1.,
            },
            LowPass {
                hz: 4100.,
                q: 0.707,
            },
        ],
    ),
    (
        "Keys • Tape Echo",
        &[
            HighPass { hz: 145., q: 0.707 },
            LowPass {
                hz: 6900.,
                q: 0.707,
            },
            SoftClip {
                drive_db: 5.,
                mix: 0.18,
            },
            Delay {
                ms: 188.,
                feedback: 0.42,
                mix: 0.29,
            },
        ],
    ),
    (
        "Guitar • Slap Room",
        &[
            HighPass { hz: 110., q: 0.707 },
            PeakEq {
                hz: 2900.,
                q: 1.1,
                db: 1.9,
            },
            SoftClip {
                drive_db: 4.,
                mix: 0.15,
            },
            Delay {
                ms: 101.,
                feedback: 0.13,
                mix: 0.20,
            },
        ],
    ),
    (
        "Mix • Gentle Glue",
        &[
            HighPass { hz: 30., q: 0.707 },
            PeakEq {
                hz: 310.,
                q: 1.,
                db: -0.7,
            },
            Compressor {
                threshold: -12.,
                ratio: 1.6,
                attack_ms: 33.,
                release_ms: 175.,
                makeup: 0.7,
            },
        ],
    ),
];

#[cfg(test)]
mod tests {
    #[test]
    fn every_factory_chain_validates_and_changes_a_stereo_signal() {
        use super::*;
        use crate::Processor;
        for (name, effects) in FACTORY_CHAINS {
            let mut processors: Vec<_> = effects
                .iter()
                .map(|e| Processor::new(*e, 48000).unwrap())
                .collect();
            let mut difference = 0.;
            for i in 0..4800 {
                let x = 0.43 * (i as f64 * 0.07).sin() + 0.18 * (i as f64 * 1.5).sin();
                let mut output = [x, -x];
                for p in &mut processors {
                    output = p.process(output);
                }
                assert!(output.iter().all(|s| s.is_finite()), "{name}");
                difference += (output[0] - x).abs();
            }
            assert!(difference > 0.1, "{name}");
        }
    }
}
