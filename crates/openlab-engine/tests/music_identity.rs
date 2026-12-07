use openlab_core::{KeyMode, MusicalKey};
use openlab_engine::{AudioIdentity, analyze_audio_identity};
use openlab_project::RecordingWav;
use std::f64::consts::TAU;

fn freq(midi: u8) -> f64 {
    440. * 2_f64.powf((f64::from(midi) - 69.) / 12.)
}

fn fixture(rate: u32, bpm: u32, root: u8, minor: bool, harmony: bool) -> AudioIdentity {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("First import.wav");
    let mut wav = RecordingWav::create(&path, rate, 2).unwrap();
    let period = 60. / f64::from(bpm);
    let chords = if minor {
        [[0, 3, 7], [8, 12, 15], [5, 8, 12], [7, 10, 14], [0, 3, 7]]
    } else {
        [[0, 4, 7], [5, 9, 12], [2, 5, 9], [7, 11, 14], [0, 4, 7]]
    };
    let mut seed = 0x66fa_ab32u32;
    for frame in 0..((period * 20. + 0.27) * f64::from(rate)) as u64 {
        let time = frame as f64 / f64::from(rate) - 0.27;
        let sample = if time < 0. {
            [0.; 2]
        } else {
            let beat = (time / period).floor() as usize;
            let offset = time - beat as f64 * period;
            let bass = (TAU * freq(36 + root + chords[beat / 4][0]) * time).sin() * 0.19;
            let pad = chords[beat / 4]
                .iter()
                .map(|&interval| {
                    let phase = TAU * freq(48 + root + interval) * time;
                    (phase.sin() + (phase * 2.).sin() * 0.25 + (phase * 3.).sin() * 0.12) * 0.08
                })
                .sum::<f64>()
                * (offset / 0.02).clamp(0., 1.);
            let kick = (TAU * (51. * offset + 1.4 * (1. - (-95. * offset).exp()))).sin()
                * (-42. * offset).exp()
                * 0.46;
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let hat = (f64::from(seed) / f64::from(u32::MAX) - 0.5)
                * (-110. * (offset % (period / 2.))).exp()
                * 0.32;
            let (bass, pad) = if harmony { (bass, pad) } else { (0., 0.) };
            // Keep some harmony out of phase to ensure key detection reads both channels.
            [
                (bass + pad + kick + hat) as f32,
                (bass - pad + kick - 0.35 * hat) as f32,
            ]
        };
        wav.write(sample).unwrap();
    }
    wav.finish().unwrap();
    analyze_audio_identity(&path).unwrap()
}

#[test]
fn detects_tempo_and_key_from_stereo_music_at_two_project_rates() {
    for (rate, bpm, root, mode) in [
        (48_000, 112, 9, KeyMode::Minor),
        (44_100, 146, 6, KeyMode::Major),
    ] {
        let result = fixture(rate, bpm, root, mode == KeyMode::Minor, true);
        assert!(
            result
                .tempo
                .is_some_and(|estimate| estimate.bpm.abs_diff(bpm) <= 1),
            "{result:?} (expected {bpm})"
        );
        assert_eq!(
            result.key.map(|estimate| estimate.key),
            Some(MusicalKey { root, mode }),
            "{result:?}"
        );
    }
}

#[test]
fn measures_a_drum_only_beat_without_inventing_a_key() {
    let result = fixture(48_000, 112, 0, false, false);
    assert!(
        result
            .tempo
            .is_some_and(|estimate| estimate.bpm.abs_diff(112) <= 1),
        "{result:?}"
    );
    assert_eq!(result.key, None);
}

#[test]
fn silence_and_a_sustained_tone_do_not_supply_project_settings() {
    let folder = tempfile::tempdir().unwrap();
    for (name, gain) in [("Silence", 0.), ("Tone", 0.22)] {
        let path = folder.path().join(format!("{name}.wav"));
        let mut wav = RecordingWav::create(&path, 22_050, 1).unwrap();
        for i in 0..22_050 * 6 {
            let time = f64::from(i) / 22_050.;
            wav.write([(gain * (TAU * 440. * time).sin()) as f32, 0.])
                .unwrap();
        }
        wav.finish().unwrap();
        assert_eq!(
            analyze_audio_identity(&path).unwrap(),
            AudioIdentity::default(),
            "{name}"
        );
    }
}
