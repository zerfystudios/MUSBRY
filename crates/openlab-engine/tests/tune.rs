use openlab_engine::{Scale, TuneSettings, render_tune};
use openlab_project::{RecordingWav, RenderClip, WavInput};
use std::{f64::consts::TAU, path::Path};

const TRIM: f64 = 0.08;
const DURATION: f64 = 1.75;

fn midi_hz(midi: f64) -> f64 {
    440. * 2_f64.powf((midi - 69.) / 12.)
}

fn fixture(path: &Path, rate: u32) -> RenderClip {
    let mut wav = RecordingWav::create(path, rate, 2).unwrap();
    let trim = (TRIM * f64::from(rate)).round() as u64;
    let frames = (DURATION * f64::from(rate)).round() as u64;
    let mut phase = 0.;
    let mut seed = 0x42d8_aad7_u32;
    for i in 0..(trim + frames) {
        let t = (i as f64 - trim as f64) / f64::from(rate);
        let sample = if (0.12..1.50).contains(&t) && !(1.28..1.36).contains(&t) {
            let midi = if t < 1.02 {
                56.73 + 0.48 * (TAU * 5. * (t - 0.12)).sin()
            } else if t < 1.075 {
                59.79
            } else {
                64.36
            };
            phase += TAU * midi_hz(midi) / f64::from(rate);
            let amp = ((t - 0.12).min(1.50 - t) * 170.).min(1.);
            amp * (0.22 * phase.sin()
                + 0.09 * (2. * phase).sin()
                + 0.06 * (3. * phase).sin()
                + 0.03 * (4. * phase).sin())
        } else {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            0.08 * (f64::from(seed) / f64::from(u32::MAX) - 0.5)
        };
        wav.write([sample as f32, -0.73 * sample as f32]).unwrap();
    }
    wav.finish().unwrap();
    RenderClip {
        path: path.into(),
        channels: 2,
        start: 600,
        source_start: trim,
        source_frames: trim + frames,
        frames,
        fade_in: 0,
        fade_out: 0,
    }
}

fn read(path: &Path, offset: u64, count: u64) -> Vec<[f32; 2]> {
    let mut wav = WavInput::open(path).unwrap();
    let mut frames = vec![[0.; 2]; count as usize];
    wav.read_at(offset, &mut frames).unwrap();
    frames
}

fn measure(frames: &[[f32; 2]], rate: u32, at: f64, length: f64, expected: f64) -> f64 {
    let samples = |seconds: f64| (f64::from(rate) * seconds).round() as usize;
    let start = samples(at);
    let end = start + samples(length);
    let period = f64::from(rate) / expected;
    let score = |lag: usize| {
        let (mut sum, mut energy_a, mut energy_b) = (0., 0., 0.);
        for (a, b) in frames[start..end]
            .iter()
            .zip(&frames[start + lag..end + lag])
        {
            sum += f64::from(a[0]) * f64::from(b[0]);
            energy_a += f64::from(a[0]).powi(2);
            energy_b += f64::from(b[0]).powi(2);
        }
        sum / (energy_a * energy_b).sqrt()
    };
    let best = ((period * 0.83) as usize..(period * 1.18) as usize)
        .max_by(|&a, &b| score(a).total_cmp(&score(b)))
        .unwrap();
    let (a, b, c) = (score(best - 1), score(best), score(best + 1));
    let correction = (0.5 * (a - c) / (a - 2. * b + c)).clamp(-0.5, 0.5);
    let hz = f64::from(rate) / (best as f64 + correction);
    1200. * (hz / expected).log2()
}

#[test]
fn hard_tune_holds_notes_through_vibrato_and_snaps_short_notes_in_place() {
    let temp = tempfile::tempdir().unwrap();
    for rate in [8_000, 32_000, 48_000, 192_000] {
        let clip = fixture(&temp.path().join(format!("Voice {rate}.wav")), rate);
        let hard_path = temp.path().join(format!("Hard {rate}.wav"));
        let natural_path = temp.path().join(format!("Natural {rate}.wav"));
        let settings = TuneSettings {
            root: 9,
            scale: Scale::Minor,
            amount: 1.,
            retune_ms: 0.,
            preserve_formants: true,
        };
        assert!(render_tune(&clip, rate, settings, &hard_path, || true).is_err());
        assert!(!hard_path.exists());
        render_tune(&clip, rate, settings, &hard_path, || false).unwrap();
        render_tune(
            &clip,
            rate,
            TuneSettings {
                amount: 0.6,
                retune_ms: 110.,
                ..settings
            },
            &natural_path,
            || false,
        )
        .unwrap();
        let info = WavInput::open(&hard_path).unwrap().info();
        assert_eq!(
            (info.frames, info.channels, info.sample_rate),
            (clip.frames, 2, rate)
        );
        let hard = read(&hard_path, 0, clip.frames);
        let natural = read(&natural_path, 0, clip.frames);
        let dry = read(&clip.path, clip.source_start, clip.frames);
        let consonant = (f64::from(rate) * 0.08) as usize;
        assert_eq!(&hard[..consonant], &dry[..consonant]);
        let outro = (f64::from(rate) * 1.58) as usize;
        assert_eq!(&hard[outro..], &dry[outro..]);
        let frame = |seconds: f64| (f64::from(rate) * seconds) as usize;
        let gap = frame(1.31)..frame(1.33);
        assert_eq!(&hard[gap.clone()], &dry[gap]);
        let rms = |audio: &[[f32; 2]]| {
            let vowel = &audio[frame(0.20)..frame(0.68)];
            (vowel.iter().map(|s| s[0].powi(2)).sum::<f32>() / vowel.len() as f32).sqrt()
        };
        assert!((0.90..=1.10).contains(&(rms(&hard) / rms(&dry))));
        assert!(
            hard.iter()
                .all(|&[a, b]| a.is_finite() && (a * 0.73 + b).abs() < 1e-5)
        );
        let windows = [0.27, 0.36, 0.47, 0.56, 0.67, 0.76, 0.87, 0.96];
        let a3 = midi_hz(57.);
        let error = |frames: &[[f32; 2]]| {
            windows
                .iter()
                .map(|&at| measure(frames, rate, at, 0.028, a3).abs())
                .sum::<f64>()
                / windows.len() as f64
        };
        let (hard_error, dry_error, natural_error) = (error(&hard), error(&dry), error(&natural));
        println!(
            "{rate}: mean abs pitch error {hard_error:.2}¢ hard, {natural_error:.2}¢ gentle, {dry_error:.2}¢ dry"
        );
        assert!(hard_error < 7. && natural_error > hard_error + 12. && dry_error > 24.);
        let short = measure(&hard, rate, 1.043, 0.022, midi_hz(60.));
        let e4 = measure(&hard, rate, 1.13, 0.025, midi_hz(64.));
        assert!(
            short.abs() < 15. && e4.abs() < 10.,
            "{rate}: short {short:.2}¢, E4 {e4:.2}¢"
        );
    }
}

#[test]
fn open_tune_keeps_zero_amount_dry_and_rejects_unvoiced_material() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Silence.wav");
    let mut wav = RecordingWav::create(&path, 44100, 1).unwrap();
    for _ in 0..44_100 {
        wav.write([0.; 2]).unwrap();
    }
    wav.finish().unwrap();
    let clip = RenderClip {
        path,
        channels: 1,
        start: 0,
        source_start: 100,
        source_frames: 44_100,
        frames: 44_000,
        fade_in: 0,
        fade_out: 0,
    };
    let out = temp.path().join("Corrected.wav");
    let settings = TuneSettings {
        root: 0,
        scale: Scale::Chromatic,
        amount: 1.,
        retune_ms: 0.,
        preserve_formants: false,
    };
    assert!(render_tune(&clip, 44100, settings, &out, || false).is_err());
    assert!(!out.exists());
    render_tune(
        &clip,
        44100,
        TuneSettings {
            amount: 0.,
            ..settings
        },
        &out,
        || false,
    )
    .unwrap();
    assert_eq!(WavInput::open(&out).unwrap().info().frames, clip.frames);
    assert_eq!(
        read(&out, 0, clip.frames),
        read(&clip.path, clip.source_start, clip.frames)
    );
}
