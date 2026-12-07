use openlab_core::{GainPoint, Note, Track, TrackKind};
use openlab_dsp::{Effect, Insert};
use openlab_engine::export_wav;
use openlab_project::{Project, RecordingWav, WavInput};

#[test]
fn stereo_mix_preserves_offsets_gaps_gain_and_headroom_across_blocks() {
    let folder = tempfile::TempDir::new().unwrap();
    let mut project =
        Project::create(&folder.path().join("Mix.openlab"), "Mix".into(), 48_000).unwrap();
    let mono = project.next_asset().unwrap();
    let stereo = project.next_asset().unwrap();
    let mut wav = RecordingWav::create(&mono.path, 48_000, 1).unwrap();
    for _ in 0..6 {
        wav.write([0.75, 0.0]).unwrap();
    }
    wav.finish().unwrap();
    let mut wav = RecordingWav::create(&stereo.path, 48_000, 2).unwrap();
    for _ in 0..4 {
        wav.write([0.75, -0.5]).unwrap();
    }
    wav.finish().unwrap();
    project.attach(mono.id, "Mono".into(), None, 1021).unwrap();
    project
        .attach(stereo.id, "Stereo".into(), None, 1023)
        .unwrap();

    let destination = folder.path().join("Mix.wav");
    let report = export_wav(project.timeline(0).unwrap(), &destination).unwrap();
    assert_eq!(
        (report.frames, report.sample_rate, report.peak),
        (1027, 48_000, 1.5)
    );
    let mut input = WavInput::open(&destination).unwrap();
    let mut frames = [[0.0; 2]; 1027];
    input.read_at(0, &mut frames).unwrap();
    assert!(frames[..1021].iter().all(|frame| *frame == [0.0, 0.0]));
    assert_eq!(frames[1021..1023], [[0.75, 0.75]; 2]);
    assert_eq!(frames[1023..], [[1.5, 0.25]; 4]);
    drop(input);
    assert!(export_wav(project.timeline(0).unwrap(), &destination).is_err());

    project
        .edit(|session| {
            session.tracks[0].muted = true;
            session.tracks[1].gain_db = -6.0;
            Ok(())
        })
        .unwrap();
    let muted = folder.path().join("Muted.wav");
    export_wav(project.timeline(1022).unwrap(), &muted).unwrap();
    let mut frames = [[0.0; 2]; 5];
    WavInput::open(&muted)
        .unwrap()
        .read_at(0, &mut frames)
        .unwrap();
    let gain = 10_f32.powf(-6.0 / 20.0);
    assert_eq!(frames[0], [0.0; 2]);
    for [left, right] in &frames[1..] {
        assert!((left - 0.75 * gain).abs() < 1.0e-6);
        assert!((right + 0.5 * gain).abs() < 1.0e-6);
    }
}

#[test]
fn render_streams_past_the_old_thirty_second_audition_limit() {
    let folder = tempfile::TempDir::new().unwrap();
    let mut project =
        Project::create(&folder.path().join("Long.openlab"), "Long".into(), 8_000).unwrap();
    let target = project.next_asset().unwrap();
    let mut wav = RecordingWav::create(&target.path, 8_000, 1).unwrap();
    for _ in 0..(31 * 8000 - 1) {
        wav.write([0.0; 2]).unwrap();
    }
    wav.write([0.5, 0.0]).unwrap();
    wav.finish().unwrap();
    project.attach(target.id, "Long".into(), None, 0).unwrap();
    let path = folder.path().join("Long.wav");
    let report = export_wav(project.timeline(0).unwrap(), &path).unwrap();
    let mut tail = [[0.0; 2]];
    WavInput::open(&path)
        .unwrap()
        .read_at(report.frames - 1, &mut tail)
        .unwrap();
    assert_eq!(report.frames, 248_000);
    assert_eq!(tail, [[0.5, 0.5]]);
}

#[test]
fn routes_trimmed_audio_through_nested_buses_with_solo_pan_and_automation() {
    let folder = tempfile::TempDir::new().unwrap();
    let mut project = Project::create(
        &folder.path().join("Routing.openlab"),
        "Routing".into(),
        48_000,
    )
    .unwrap();
    let a = project.next_asset().unwrap();
    let b = project.next_asset().unwrap();
    for target in [&a, &b] {
        let mut wav = RecordingWav::create(&target.path, 48_000, 1).unwrap();
        for value in [0.125, 0.25, 0.5, 0.75, 1.0] {
            wav.write([value, 0.0]).unwrap();
        }
        wav.finish().unwrap();
    }
    let clip = project.attach(a.id, "A".into(), None, 0).unwrap();
    project.attach(b.id, "B".into(), None, 0).unwrap();
    project
        .edit(|session| {
            session.trim(clip, 1, true)?;
            let mut group = Track::new("Group".into());
            group.kind = TrackKind::Bus;
            let mut parent = Track::new("Parent".into());
            parent.kind = TrackKind::Bus;
            group.output = Some(parent.id);
            parent.gain_points = vec![
                GainPoint { frame: 1, db: -6.0 },
                GainPoint { frame: 3, db: 0.0 },
            ];
            session.tracks[0].output = Some(group.id);
            session.tracks[0].solo = true;
            session.tracks[0].pan = 1.0;
            session.tracks[0].clips[0].fade_out = 2;
            session.tracks[1].output = Some(group.id);
            session.tracks.push(group);
            session.tracks.push(parent);
            Ok(())
        })
        .unwrap();
    assert!(
        project
            .edit(|session| {
                session.tracks[3].output = Some(session.tracks[2].id);
                Ok(())
            })
            .is_err()
    );
    let mix = folder.path().join("Routing.wav");
    export_wav(project.timeline(0).unwrap(), &mix).unwrap();
    let mut out = [[0.0; 2]; 5];
    WavInput::open(&mix).unwrap().read_at(0, &mut out).unwrap();
    for (sample, expected) in out.into_iter().zip([
        0.0,
        0.25 * 10_f32.powf(-6.0 / 20.0),
        0.5 * 10_f32.powf(-3.0 / 20.0),
        0.375,
        0.0,
    ]) {
        assert_eq!(sample[0], 0.0);
        assert!((sample[1] - expected).abs() < 1.0e-6);
    }
}

#[test]
fn stock_delay_tail_and_seek_render_match_the_full_mix() {
    let folder = tempfile::TempDir::new().unwrap();
    let mut project =
        Project::create(&folder.path().join("Echo.openlab"), "Echo".into(), 48_000).unwrap();
    let target = project.next_asset().unwrap();
    let mut wav = RecordingWav::create(&target.path, 48_000, 2).unwrap();
    wav.write([0.8, -0.4]).unwrap();
    for _ in 0..7 {
        wav.write([0.0; 2]).unwrap();
    }
    wav.finish().unwrap();
    project
        .attach(target.id, "Impulse".into(), None, 0)
        .unwrap();
    project
        .edit(|session| {
            session.tracks[0].inserts.push(Insert {
                enabled: true,
                settings: Effect::Delay {
                    ms: 10.0,
                    feedback: 0.0,
                    mix: 1.0,
                },
            });
            Ok(())
        })
        .unwrap();
    let path = folder.path().join("Echo.wav");
    let report = export_wav(project.timeline(0).unwrap(), &path).unwrap();
    assert_eq!(report.frames, 488);
    let mut full = [[0.0; 2]; 488];
    WavInput::open(&path)
        .unwrap()
        .read_at(0, &mut full)
        .unwrap();
    assert_eq!(full[0], [0.0; 2]);
    assert_eq!(full[480], [0.8, -0.4]);
    let seeked = folder.path().join("Seeked.wav");
    export_wav(project.timeline(3).unwrap(), &seeked).unwrap();
    let mut part = [[0.0; 2]; 485];
    WavInput::open(&seeked)
        .unwrap()
        .read_at(0, &mut part)
        .unwrap();
    assert_eq!(full[3..], part);
}

#[test]
fn synth_and_drum_notes_render_distinct_audio_on_the_timeline() {
    let folder = tempfile::TempDir::new().unwrap();
    let mut project =
        Project::create(&folder.path().join("Keys.openlab"), "Keys".into(), 48_000).unwrap();
    project
        .edit(|session| {
            let mut synth = Track::new("Synth".into());
            synth.kind = TrackKind::Synth;
            synth.notes.push(Note {
                start: 480,
                frames: 9_600,
                key: 69,
                velocity: 100,
                drum_pitch: None,
            });
            let mut drums = Track::new("Drums".into());
            drums.kind = TrackKind::Drums;
            drums.notes.push(Note {
                start: 14_000,
                frames: 6_000,
                key: 36,
                velocity: 100,
                drum_pitch: None,
            });
            session.tracks.extend([synth, drums]);
            Ok(())
        })
        .unwrap();
    let path = folder.path().join("Keys.wav");
    let report = export_wav(project.timeline(0).unwrap(), &path).unwrap();
    let mut frames = vec![[0.0; 2]; report.frames as usize];
    WavInput::open(&path)
        .unwrap()
        .read_at(0, &mut frames)
        .unwrap();
    assert!(frames[..480].iter().all(|&frame| frame == [0.0; 2]));
    let crossings = frames[1_000..5_800]
        .windows(2)
        .filter(|pair| pair[0][0] <= 0.0 && pair[1][0] > 0.0)
        .count();
    assert!(
        (43..=45).contains(&crossings),
        "Expected approximately 440 Hz"
    );
    assert!(
        frames[13_200..14_000]
            .iter()
            .all(|&frame| frame == [0.0; 2])
    );
    assert!(
        frames[14_000..15_000]
            .iter()
            .any(|frame| frame[0].abs() > 0.1)
    );
}

#[test]
fn chooses_one_take_and_freezes_it_without_baking_the_fader() {
    let folder = tempfile::TempDir::new().unwrap();
    let mut project =
        Project::create(&folder.path().join("Takes.openlab"), "Takes".into(), 48_000).unwrap();
    let first = project.next_asset().unwrap();
    let second = project.next_asset().unwrap();
    let ice = project.next_asset().unwrap();
    for (asset, level) in [(&first, 0.2), (&second, 0.8)] {
        let mut writer = RecordingWav::create(&asset.path, 48_000, 1).unwrap();
        writer.write([level, 0.0]).unwrap();
        writer.finish().unwrap();
    }
    let first_clip = project.attach(first.id, "Take 1".into(), None, 0).unwrap();
    let track = project.session().tracks[0].id;
    project
        .attach(second.id, "Take 2".into(), Some(track), 0)
        .unwrap();
    assert!(!project.session().tracks[0].clips[0].audible());
    let before = folder.path().join("Second.wav");
    export_wav(project.timeline(0).unwrap(), &before).unwrap();
    let mut sample = [[0.0; 2]];
    WavInput::open(&before)
        .unwrap()
        .read_at(0, &mut sample)
        .unwrap();
    assert_eq!(sample, [[0.8, 0.8]]);
    project
        .edit(|session| session.select_take(track, first_clip))
        .unwrap();
    project
        .edit(|session| {
            session.tracks[0].pan = -1.0;
            session.tracks[0].inserts.push(Insert {
                enabled: true,
                settings: Effect::SoftClip {
                    drive_db: 6.0,
                    mix: 1.0,
                },
            });
            Ok(())
        })
        .unwrap();
    let path = folder.path().join("First.wav");
    export_wav(project.timeline(0).unwrap(), &path).unwrap();
    export_wav(project.freeze_timeline(track).unwrap(), &ice.path).unwrap();
    project.complete_freeze(track, ice.id).unwrap();
    let frozen = folder.path().join("Frozen.wav");
    export_wav(project.timeline(0).unwrap(), &frozen).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), std::fs::read(frozen).unwrap());
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks[0].frozen, None);
    assert_eq!(project.session().tracks[0].clips.len(), 2);
    assert!(project.recovery_takes().unwrap().is_empty());
    assert!(first.path.exists() && second.path.exists());
}
