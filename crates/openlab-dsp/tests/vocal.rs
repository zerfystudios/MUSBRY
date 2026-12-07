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
    };
    assert!(tone(gate, 220., 0.01) < 0.002);
    assert!(tone(gate, 220., 0.15) > 0.99);
    let s = VocalFx::DeEsser {
        threshold: -20.4,
        hz: 13982.,
    };
    assert!((tone(s, 1000., 0.5) - 1.).abs() < 0.01);
    assert!(tone(s, 18500., 0.5) < 0.46);
    let soft = VocalFx::KneeComp {
        threshold: -19.,
        ratio: 3.1,
        attack_ms: 5.,
        release_ms: 60.,
        knee: 9.,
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
