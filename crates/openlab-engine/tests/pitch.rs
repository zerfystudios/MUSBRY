use openlab_engine::{
    PitchEdit, PitchSettings, Scale, VocalKey, analyze_pitch, analyze_vocal_pitch, export_wav,
    render_pitch,
};
use openlab_project::{Project, RecordingWav, RenderClip, WavInput};
use std::{f64::consts::TAU, path::Path};

fn frequency(path: &Path, start: u64, n: usize) -> f64 {
    let mut wave = WavInput::open(path).unwrap();
    let mut audio = vec![[0.; 2]; n];
    wave.read_at(start, &mut audio).unwrap();
    let crossings: Vec<_> = audio
        .windows(2)
        .enumerate()
        .filter_map(|(i, s)| {
            let (a, b) = (f64::from(s[0][0]), f64::from(s[1][0]));
            (a <= 0. && b > 0.).then(|| i as f64 - a / (b - a))
        })
        .collect();
    f64::from(wave.info().sample_rate) * (crossings.len() - 1) as f64
        / (crossings.last().unwrap() - crossings[0])
}

#[test]
fn pitch_correction_and_manual_shift_change_audio_and_keep_frame_alignment() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Vocal.openlab");
    let mut project = Project::create(&root, "Vocal".into(), 48000).unwrap();
    let source = project.next_asset().unwrap();
    let mut writer = RecordingWav::create(&source.path, 48000, 1).unwrap();
    for i in 0..96000 {
        let tone = if (12000..84000).contains(&i) {
            (TAU * 429. * i as f64 / 48000.).sin() as f32 * 0.3
        } else {
            0.
        };
        writer.write([tone, 0.]).unwrap();
    }
    writer.finish().unwrap();
    let id = project
        .attach(source.id, "Vocal".into(), None, 4800)
        .unwrap();
    let dry = project.source_clip(id).unwrap();
    let regions = analyze_pitch(&dry, 48000, || false).unwrap();
    assert_eq!(regions.len(), 1);
    let region = regions[0];
    assert!((region.midi - 68.56).abs() < 0.08);
    let settings = PitchSettings {
        transition_ms: 9.,
        preserve_formants: true,
    };
    assert_eq!(Scale::Major.target(0, 68.6), 69.);
    assert_eq!(Scale::Minor.target(9, 61.1), 62.);
    for (shift, expected) in [(69. - region.midi, 440.), (3., 429. * 2_f64.powf(3. / 12.))] {
        let target = project.next_asset().unwrap();
        let edit = PitchEdit { region, shift };
        assert!(render_pitch(&dry, 48000, &[edit], settings, &target.path, || true).is_err());
        assert!(!target.path.exists());
        render_pitch(&dry, 48000, &[edit], settings, &target.path, || false).unwrap();
        assert_eq!(WavInput::open(&target.path).unwrap().info().frames, 96000);
        assert!((frequency(&target.path, 32000, 15000) - expected).abs() < 1.6);
        project
            .attach_processed(id, target.id, "Pitch print".into())
            .unwrap();
    }
    assert_eq!(project.source_clip(id).unwrap().path, dry.path);
    let original = project.session().tracks[0].clips[0].processed.unwrap();
    project
        .edit(|s| {
            s.split(id, 52800)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        project.session().tracks[0].clips[1]
            .processed
            .unwrap()
            .source_start,
        48000
    );
    let second = project.session().tracks[0].clips[1].id;
    project.edit(|s| s.trim(second, 54000, true)).unwrap();
    assert_eq!(
        project.session().tracks[0].clips[1]
            .processed
            .unwrap()
            .source_start,
        49200
    );
    project.save().unwrap();
    drop(project);
    let mut project = Project::open(&root.join("Project.openlab"))
        .unwrap()
        .project;
    assert_eq!(
        project.session().tracks[0].clips[0].processed,
        Some(original)
    );
    let wet = dir.path().join("wet.wav");
    export_wav(project.timeline(0).unwrap(), &wet).unwrap();
    assert!((frequency(&wet, 36000, 10000) - 429. * 2_f64.powf(3. / 12.)).abs() < 1.6);
    project
        .edit(|s| {
            s.tracks[0].clips[0].processed.as_mut().unwrap().bypass = true;
            Ok(())
        })
        .unwrap();
    let out = dir.path().join("bypass.wav");
    export_wav(project.timeline(0).unwrap(), &out).unwrap();
    assert!((frequency(&out, 36000, 10000) - 429.).abs() < 0.1);
    project.step_history(true).unwrap();
    assert!(
        !project.session().tracks[0].clips[0]
            .processed
            .unwrap()
            .bypass
    );
}

#[test]
fn analyzes_only_the_selected_wav_range_and_detects_minor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Trimmed phrase.wav");
    let rate = 48_000;
    let mut writer = RecordingWav::create(&path, rate, 1).unwrap();
    let mut write_note = |midi: u8, ms: u64| {
        let hz = 440. * 2_f64.powf((f64::from(midi) - 69.18) / 12.);
        let count = u64::from(rate) * ms / 1000;
        for frame in 0..count {
            let phase = TAU * hz * frame as f64 / f64::from(rate);
            let sample = (0.25 * phase.sin() + 0.05 * (2. * phase).sin()) as f32;
            writer.write([sample, 0.]).unwrap();
        }
        for _ in 0..1440 {
            writer.write([0.; 2]).unwrap();
        }
        count + 1440
    };
    let trim = write_note(61, 700);
    let notes = [
        (74, 300),
        (76, 150),
        (77, 240),
        (79, 170),
        (81, 260),
        (82, 120),
        (81, 180),
        (79, 160),
        (77, 130),
        (76, 160),
        (72, 90),
        (74, 610),
    ];
    let frames = notes
        .into_iter()
        .map(|(midi, ms)| write_note(midi, ms))
        .sum();
    writer.finish().unwrap();
    let clip = RenderClip {
        path,
        start: 6000,
        frames,
        source_start: trim,
        source_frames: trim + frames,
        fade_in: 0,
        fade_out: 0,
        channels: 1,
    };
    let analysis = analyze_vocal_pitch(&clip, rate, || false).unwrap();
    assert_eq!(analysis.regions.first().unwrap().midi.round(), 74.);
    assert_eq!(
        analysis.key.map(|estimate| estimate.primary),
        Some(VocalKey {
            root: 2,
            scale: Scale::Minor
        })
    );
}
