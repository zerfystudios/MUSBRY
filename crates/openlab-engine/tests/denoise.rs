use openlab_engine::render_denoise;
use openlab_project::{Project, RecordingWav, RenderClip, WavInput};
use std::{f32::consts::TAU, path::Path};

fn noisy_vocal(path: &Path, rate: u32, channels: u16) -> (RenderClip, Vec<f32>) {
    let mut wav = RecordingWav::create(path, rate, channels).unwrap();
    let frames = u64::from(rate) * 3 / 2 + 31;
    let mut clean = Vec::new();
    let mut seed = 23_u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((seed >> 8) as f32 / 8_388_608. - 1.) * 0.022
    };
    let mut phase = 0.;
    for i in 0..frames {
        let t = i as f32 / rate as f32;
        phase += TAU * (174. + 5. * (TAU * 4.8 * t).sin()) / rate as f32;
        let phrase = if (0.61..1.28).contains(&t) {
            let attack = ((t - 0.61) * 30.).clamp(0., 1.);
            let release = ((1.28 - t) * 16.).clamp(0., 1.);
            let level = if t < 0.89 { 0.38 } else { 1. };
            level * attack * release * (0.65 + 0.35 * (TAU * 3.1 * t).cos().abs())
        } else {
            0.
        };
        // A voiced test signal with moving pitch, harmonics and syllable envelopes.
        let voice = phrase
            * (0.15 * phase.sin()
                + 0.13 * (phase * 2.).sin()
                + 0.08 * (phase * 3.).sin()
                + 0.035 * (phase * 6.).sin());
        let hum = 0.008 * (TAU * 120. * t).sin();
        wav.write([voice + noise() + hum, noise() + hum]).unwrap();
        clean.push(voice);
    }
    wav.finish().unwrap();
    (
        RenderClip {
            path: path.into(),
            start: 1284,
            frames: frames - 201,
            source_start: 201,
            source_frames: frames,
            fade_in: 700,
            fade_out: 850,
            channels,
        },
        clean,
    )
}

#[test]
fn suppresses_noise_and_keeps_voicing_alignment_and_layout() {
    let dir = tempfile::tempdir().unwrap();
    for (rate, channels) in [(48_000, 1), (44_100, 2), (96_000, 2)] {
        let source = dir.path().join(format!("noisy-{rate}.wav"));
        let output = dir.path().join(format!("clean-{rate}.wav"));
        let (clip, clean_voice) = noisy_vocal(&source, rate, channels);
        let original = std::fs::read(&source).unwrap();
        render_denoise(&clip, rate, &output, || false).unwrap();
        let mut cleaned = WavInput::open(&output).unwrap();
        let mut dry = WavInput::open(&source).unwrap();
        let info = cleaned.info();
        assert_eq!(
            (info.sample_rate, info.channels, info.frames),
            (rate, channels, clip.frames)
        );
        assert_eq!(std::fs::read(source).unwrap(), original);
        let mut input = vec![[0.; 2]; clip.frames as usize];
        let mut actual = input.clone();
        dry.read_at(clip.source_start, &mut input).unwrap();
        cleaned.read_at(0, &mut actual).unwrap();
        assert!(actual.iter().flatten().all(|n| n.is_finite()));

        let range = |from: f32, to: f32| (rate as f32 * from) as usize..(rate as f32 * to) as usize;
        let energy = |x: &[[f32; 2]], channel| {
            x.iter()
                .map(|frame| frame[channel] * frame[channel])
                .sum::<f32>()
        };
        let noise = range(0.24, 0.52);
        for ch in 0..channels as usize {
            let reduction = energy(&actual[noise.clone()], ch) / energy(&input[noise.clone()], ch);
            assert!(
                reduction < 0.13,
                "{rate} Hz, channel {ch}, noise power ratio {reduction}"
            );
        }
        let phrase = range(0.75, 1.18);
        let expected = &clean_voice
            [phrase.start + clip.source_start as usize..phrase.end + clip.source_start as usize];
        let projection = expected
            .iter()
            .zip(&actual[phrase.clone()])
            .map(|(a, b)| a * b[0])
            .sum::<f32>();
        let original_energy = expected.iter().map(|x| x * x).sum::<f32>();
        let retained = projection / original_energy;
        assert!(retained > 0.55, "{rate} Hz, aligned voice ratio {retained}");
        let quiet_phrase = range(0.71, 0.87);
        let expected = &clean_voice[quiet_phrase.start + clip.source_start as usize
            ..quiet_phrase.end + clip.source_start as usize];
        let retained = expected
            .iter()
            .zip(&actual[quiet_phrase])
            .map(|(a, b)| a * b[0])
            .sum::<f32>()
            / expected.iter().map(|x| x * x).sum::<f32>();
        assert!(
            retained > 0.42,
            "{rate} Hz, aligned quiet voice ratio {retained}"
        );
        if channels == 2 {
            assert!(energy(&actual[phrase.clone()], 1) < energy(&actual[phrase], 0) * 0.01);
        }
    }
}

#[test]
fn denoise_layers_with_existing_processing_and_survives_edit_history() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("Voice.openlab");
    let rate = 48_000;
    let mut project = Project::create(&root, "Voice".into(), rate).unwrap();
    let raw = project.next_asset().unwrap();
    let clip = noisy_vocal(&raw.path, rate, 1).0;
    let id = project
        .attach(raw.id, "Original".into(), None, clip.start)
        .unwrap();
    let end = clip.start + clip.source_frames;
    let processed = project.next_asset().unwrap();
    noisy_vocal(&processed.path, rate, 1);
    project
        .attach_processed(id, processed.id, "Tuned".into())
        .unwrap();
    project
        .edit(|s| s.trim(id, clip.start + 201, true))
        .unwrap();
    let track_before = project.session().tracks[0].clone();
    let (dry, tuned) = project.denoise_sources(id).unwrap();
    let clean = project.next_asset().unwrap();
    let clean_tuned = project.next_asset().unwrap();

    assert!(render_denoise(&dry, rate, &clean.path, || true).is_err());
    assert!(!clean.path.exists());
    render_denoise(&dry, rate, &clean.path, || false).unwrap();
    render_denoise(&tuned.unwrap(), rate, &clean_tuned.path, || false).unwrap();
    assert!(project.attach_denoised(id, clean.id, None).is_err());
    project
        .attach_denoised(id, clean.id, Some(clean_tuned.id))
        .unwrap();
    assert!(project.denoise_sources(id).is_err());
    assert_eq!(project.source_clip(id).unwrap().path, clean.path);
    assert_eq!(
        project.audible_clip_source(id).unwrap().path,
        clean_tuned.path
    );
    assert!(raw.path.exists() && processed.path.exists());
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks[0], track_before);
    project.step_history(false).unwrap();
    project
        .edit(|s| {
            s.tracks[0].clips[0].processed.as_mut().unwrap().bypass = true;
            Ok(())
        })
        .unwrap();
    assert_eq!(project.audible_clip_source(id).unwrap().path, clean.path);
    let split_at = end - 1133;
    let right = project.edit(|s| s.split(id, split_at)).unwrap();
    project.save().unwrap();
    drop(project);
    let reopened = Project::open(&root.join("Project.openlab"))
        .unwrap()
        .project;
    let source = reopened.audible_clip_source(right).unwrap();
    assert_eq!(
        (source.start, source.frames, source.source_start),
        (split_at, 1133, split_at - dry.start)
    );
    assert_eq!(source.path, clean.path);
}
