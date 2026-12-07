use openlab_engine::extract_melody;
use openlab_project::{RecordingWav, RenderClip};
#[test]
fn trimmed_antiphase_melody_retains_pitch_gaps_and_timeline_position() {
    for rate in [8000u32, 44100, 48000] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Melody.wav");
        let mut audio = RecordingWav::create(&path, rate, 2).unwrap();
        for i in 0..rate * 2 {
            let t = f64::from(i) / f64::from(rate);
            let hz = if t < 0.3 {
                220.
            } else if (0.5..1.).contains(&t) {
                440.
            } else if (1.15..1.7).contains(&t) {
                329.6276
            } else {
                0.
            };
            let phase = std::f64::consts::TAU * hz * t;
            let s = (0.25 * phase.sin() + 0.09 * (2. * phase).sin()) as f32;
            audio.write([s, -s]).unwrap();
        }
        audio.finish().unwrap();
        let clip = || RenderClip {
            path: path.clone(),
            source_start: u64::from(rate) * 4 / 10,
            source_frames: u64::from(rate) * 2,
            start: 100000,
            frames: u64::from(rate) * 14 / 10,
            channels: 2,
            fade_in: 0,
            fade_out: 0,
        };
        assert!(extract_melody(clip(), rate, || true).is_err());
        let notes = extract_melody(clip(), rate, || false).unwrap();
        assert_eq!(notes.iter().map(|n| n.key).collect::<Vec<_>>(), [69, 64]);
        for (note, (on, off)) in notes.iter().zip([(0.1, 0.6), (0.75, 1.3)]) {
            let aligned = |frame: u64| (frame - 100000) as f64 / f64::from(rate);
            assert!((aligned(note.start) - on).abs() < 0.032);
            assert!((aligned(note.start + note.frames) - off).abs() < 0.032);
        }
    }
}
#[test]
fn silence_and_unpitched_noise_do_not_create_notes() {
    let rate = 16000;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Noise.wav");
    let mut audio = RecordingWav::create(&path, rate, 1).unwrap();
    let mut rng = 123_u32;
    for i in 0..rate {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let s = if i < rate / 2 {
            0.0
        } else {
            (rng as f32 / u32::MAX as f32 - 0.5) * 0.4
        };
        audio.write([s, 0.]).unwrap();
    }
    audio.finish().unwrap();
    let clip = RenderClip {
        path,
        start: 0,
        source_start: 0,
        frames: rate.into(),
        source_frames: rate.into(),
        fade_in: 0,
        fade_out: 0,
        channels: 1,
    };
    assert!(extract_melody(clip, rate, || false).unwrap().is_empty());
}
