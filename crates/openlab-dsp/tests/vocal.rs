use openlab_dsp::{Effect, LAROI_PRESET, Processor, VocalFx};
use std::f64::consts::TAU;
const RATE: u32 = 48000;

fn tone(fx: VocalFx, hz: f64, amp: f64) -> f64 {
    let mut p = Processor::new(Effect::Vocal { processor: fx }, RATE).unwrap();
    let mut energy = 0.;
    for i in 0..RATE / 2 {
        let x = amp * (TAU * hz * f64::from(i) / f64::from(RATE)).sin();
        let y = p.process([x, x])[0];
        assert!(y.is_finite());
        if i >= RATE / 4 {
            energy += y * y;
        }
    }
    (energy / (RATE / 4) as f64).sqrt() / (amp / 2f64.sqrt())
}

#[test]
fn vocal_dynamics_and_equalizers_respond_to_expected_signals() {
    let gate = VocalFx::Gate {
        threshold: -30.2,
        attack_ms: 5.,
        release_ms: 200.,
        hold_ms: 0.,
        range_db: 72.0412,
    };
    assert!(tone(gate, 220., 0.01) < 0.002);
    assert!(tone(gate, 220., 0.15) > 0.99);
    let s = VocalFx::DeEsser {
        threshold: -20.4,
        hz: 13982.,
        split_band: false,
        range_db: 18.,
    };
    assert!((tone(s, 1000., 0.5) - 1.).abs() < 0.01);
    assert!(tone(s, 18500., 0.5) < 0.46);
    let soft = VocalFx::KneeComp {
        threshold: -19.,
        ratio: 3.1,
        attack_ms: 5.,
        release_ms: 60.,
        knee: 9.,
        makeup_db: 0.,
        mix: 1.,
    };
    assert!((tone(soft, 1000., 0.015) - 1.).abs() < 0.02);
    assert!(tone(soft, 1000., 0.5) < 0.49);
    let three = VocalFx::ToneEq {
        low: -6.,
        mid: 0.,
        high: 4.,
        mid_hz: 1030.,
    };
    assert!(tone(three, 50., 0.25) < 0.54 && tone(three, 12000., 0.25) > 1.5);
    let graphic = VocalFx::GraphicEq {
        bands: [0., 0., 0., 6., 0., 0., 0.],
        level: 0.,
    };
    assert!((tone(graphic, 800., 0.25) - 1.995).abs() < 0.01);
    assert!((tone(graphic, 80., 0.25) - 1.).abs() < 0.01);
}

#[test]
fn delay_repeats_reverb_decays_and_complete_rack_is_finite() {
    let delay = Effect::Vocal {
        processor: VocalFx::FilterDelay {
            ms: 10.,
            feedback: 0.5,
            high_pass: 70.,
            low_pass: 10000.,
            dry: 0.,
            wet: 1.,
            level: 0.,
        },
    };
    let mut p = Processor::new(delay, RATE).unwrap();
    for i in 0..480 {
        assert_eq!(
            p.process(if i == 0 { [0.8, 0.0] } else { [0., 0.] }),
            [0.; 2]
        );
    }
    let [left, right] = p.process([0., 0.]);
    assert!(left > 0.1);
    assert_eq!(right, 0.);
    let mut repeat = 0.0_f64;
    for i in 481..1030 {
        let x = p.process([0., 0.])[0];
        if i >= 960 {
            repeat = repeat.max(x.abs());
        }
    }
    assert!(repeat > 0.05);

    let room = Effect::Vocal {
        processor: VocalFx::Room {
            mix: 1.,
            size: 0.3,
            tone: 0.4,
            pre_delay_ms: 0.,
        },
    };
    let mut p = Processor::new(room, RATE).unwrap();
    let mut head = 0.;
    let mut tail = 0.;
    let mut stereo_difference = 0.;
    for i in 0..room.tail(RATE) {
        let [l, r] = p.process(if i == 0 { [0.5, 0.5] } else { [0., 0.] });
        stereo_difference += (l - r).abs();
        if i < 24000 {
            head += l * l + r * r;
        } else {
            tail += l * l + r * r;
        }
    }
    assert!(head > 0.007 && tail < head * 0.01 && stereo_difference > 0.05);
    assert_eq!(LAROI_PRESET.len(), 7);
    for rate in [8_000, 44_100, 48_000, 192_000] {
        let mut rack: Vec<_> = LAROI_PRESET
            .iter()
            .map(|e| Processor::new(*e, rate).unwrap())
            .collect();
        for i in 0..(rate / 5) {
            let x = (TAU * 440. * f64::from(i) / f64::from(rate)).sin() * 0.3;
            let output = rack.iter_mut().fold([x, x], |f, p| p.process(f));
            assert!(output.into_iter().all(f64::is_finite));
        }
    }
}

#[test]
fn vocal_controls_preserve_dry_level_and_isolate_sibilance() {
    let compression = |mix, makeup_db| VocalFx::KneeComp {
        threshold: -24.,
        ratio: 4.,
        attack_ms: 1.,
        release_ms: 100.,
        knee: 0.,
        makeup_db,
        mix,
    };
    let level = |mix, makeup| tone(compression(mix, makeup), 440., 0.45);
    let compressed = level(1., 0.);
    assert!(compressed < 0.4);
    assert!((level(0., 12.) - 1.).abs() < 1e-6);
    assert!((level(0.5, 0.) - (1. + compressed) * 0.5).abs() < 1e-6);
    assert!((level(1., 6.) / compressed - 10_f64.powf(0.3)).abs() < 1e-6);

    let response = |split_band, range_db| {
        let mut processor = Processor::new(
            Effect::Vocal {
                processor: VocalFx::DeEsser {
                    threshold: -32.,
                    hz: 6100.,
                    split_band,
                    range_db,
                },
            },
            RATE,
        )
        .unwrap();
        let frames = RATE / 4;
        let mut gains = [0.; 2];
        for i in 0..frames * 2 {
            let theta = TAU * f64::from(i) / f64::from(RATE);
            let vocal = (440. * theta).sin();
            let ess = (11000. * theta).sin();
            let [l, r] = processor.process([0.12 * vocal + 0.18 * ess, 0.12 * vocal]);
            if i >= frames {
                gains[0] += r * vocal * 2. / (0.12 * f64::from(frames));
                gains[1] += l * ess * 2. / (0.18 * f64::from(frames));
            }
        }
        gains
    };
    let [vocal, ess] = response(true, 12.);
    assert!(vocal > 0.97 && ess < 0.57, "{vocal} {ess}");
    let [wideband_vocal, _] = response(false, 12.);
    assert!(wideband_vocal < 0.4);
    let [_, ess_open] = response(true, 0.);
    assert!((ess_open - 1.).abs() < 1e-6);
}

#[test]
fn gate_hold_controls_word_tails_and_reverb_pre_delay_offsets_only_wet_audio() {
    let gate = |hold_ms| {
        let mut p = Processor::new(
            Effect::Vocal {
                processor: VocalFx::Gate {
                    threshold: -24.,
                    attack_ms: 1.,
                    release_ms: 10.,
                    hold_ms,
                    range_db: 20.,
                },
            },
            RATE,
        )
        .unwrap();
        for _ in 0..RATE / 10 {
            p.process([0.3; 2]);
        }
        let mut middle = 0.;
        for i in 0..RATE / 2 {
            let [x, _] = p.process([0.005; 2]);
            if i == RATE * 75 / 1000 {
                middle = x;
            }
        }
        (middle, p.process([0.005; 2])[0])
    };
    let (short, closed) = gate(0.);
    let (held, _) = gate(125.);
    assert!(short < 0.0007 && held > 0.0049);
    assert!((closed - 0.0005).abs() < 1e-5);

    let room = |pre_delay_ms| VocalFx::Room {
        mix: 0.5,
        size: 0.3,
        tone: 0.3,
        pre_delay_ms,
    };
    let impulse = |pre_delay_ms| {
        let effect = Effect::Vocal {
            processor: room(pre_delay_ms),
        };
        let mut p = Processor::new(effect, RATE).unwrap();
        let dry = p.process([1.; 2]);
        let first_reflection = (1..RATE / 4).find(|_| p.process([0.; 2])[0].abs() > 0.001);
        (dry, first_reflection.unwrap(), effect.tail(RATE))
    };
    let (dry, first, tail) = impulse(0.);
    let (pre_delayed_dry, offset, longer) = impulse(30.);
    assert_eq!(dry, pre_delayed_dry);
    assert_eq!(offset - first, 1440);
    assert_eq!(longer - tail, 1440);
}
