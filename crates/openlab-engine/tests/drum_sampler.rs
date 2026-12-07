use openlab_core::{DrumChannel, DrumSource, Note, Track, TrackKind};
use openlab_engine::export_wav;
use openlab_project::{Project, RecordingWav, WavInput};
use std::{fs, path::Path};

#[test]
fn piano_roll_notes_keep_their_channel_and_render_pitch_gate_and_velocity() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("Pitched.openlab");
    let mut project = Project::create(&root, "Pitched".into(), 48_000).unwrap();
    let mut track = Track::new("Pitched kit".into());
    let id = track.id;
    track.kind = TrackKind::Drums;
    track.drum_channels = Some(DrumChannel::defaults(&[]));
    track.notes = vec![
        Note {
            start: 0,
            frames: 2400,
            key: 36,
            velocity: 127,
            drum_pitch: Some(openlab_core::DRUM_ROOT),
        },
        Note {
            start: 6000,
            frames: 2400,
            key: 36,
            velocity: 64,
            drum_pitch: Some(openlab_core::DRUM_ROOT + 12),
        },
    ];
    project
        .edit(|song| {
            song.tracks.push(track);
            Ok(())
        })
        .unwrap();
    let sample = project.next_asset().unwrap();
    let mut wav = RecordingWav::create(&sample.path, 48_000, 1).unwrap();
    for frame in 0..24_000 {
        let signal = (std::f64::consts::TAU * 440. * f64::from(frame) / 48_000.).sin() as f32 * 0.5;
        wav.write([signal, 0.]).unwrap();
    }
    wav.finish().unwrap();
    project
        .attach_drum_sample(id, Some(36), sample.id, "Tone".into())
        .unwrap();
    project.save().unwrap();
    drop(project);
    let project = Project::open(&root.join("Project.openlab"))
        .unwrap()
        .project;
    assert_eq!(
        project.session().tracks[0].notes[1].drum_pitch,
        Some(openlab_core::DRUM_ROOT + 12)
    );
    let exported = folder.path().join("Pitched.wav");
    let report = export_wav(project.timeline(0).unwrap(), &exported).unwrap();
    assert_eq!(report.frames, 8640);
    let mut frames = vec![[0.; 2]; report.frames as usize];
    WavInput::open(&exported)
        .unwrap()
        .read_at(0, &mut frames)
        .unwrap();
    let crossings = |slice: &[[f32; 2]]| {
        slice
            .windows(2)
            .filter(|w| w[0][0] <= 0. && w[1][0] > 0.)
            .count()
    };
    let first = &frames[..2400];
    let octave = &frames[6000..8400];
    assert_eq!(crossings(first), 22);
    assert_eq!(crossings(octave), 44);
    let peak = |samples: &[[f32; 2]]| samples.iter().map(|s| s[0].abs()).fold(0_f32, f32::max);
    assert!((peak(octave) / peak(first) - 64. / 127.).abs() < 0.002);
    assert!(frames[2640..6000].iter().all(|&frame| frame == [0.; 2]));
    assert_eq!(frames[8639], [0.; 2]);
}

fn make_sample(path: &Path, value: impl Fn(u32) -> [f32; 2]) {
    let mut wav = RecordingWav::create(path, 48_000, 2).unwrap();
    for frame in 0..4_800 {
        wav.write(value(frame)).unwrap();
    }
    wav.finish().unwrap();
}

#[test]
fn drum_wavs_round_trip_trigger_at_steps_and_follow_sampler_controls() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("Beat.openlab");
    let mut project = Project::create(&root, "Beat".into(), 48_000).unwrap();
    let mut track = Track::new("Drums".into());
    track.kind = TrackKind::Drums;
    track.drum_channels = Some(DrumChannel::defaults(&[]));
    let track_id = track.id;
    project
        .edit(|session| {
            track.notes.push(Note {
                start: 128,
                frames: 1,
                key: 36,
                velocity: 127,
                drum_pitch: None,
            });
            session.tracks.push(track);
            Ok(())
        })
        .unwrap();

    let sample = folder.path().join("Custom.wav");
    make_sample(&sample, |i| [i as f32 / 10_000., 0.2]);
    let imported = project.next_asset().unwrap();
    imported.import_drum(&sample).unwrap();
    assert_eq!(
        project
            .attach_drum_sample(track_id, Some(36), imported.id, "Custom".into())
            .unwrap(),
        36
    );

    let other = project.next_asset().unwrap();
    make_sample(&other.path, |_| [0.2, 0.4]);
    let added = project
        .attach_drum_sample(track_id, None, other.id, "Other".into())
        .unwrap();
    assert_ne!(added, 36);
    assert_eq!(project.session().tracks[0].notes[0].key, 36);
    project.save().unwrap();
    drop(project);
    fs::remove_file(sample).unwrap();
    let mut project = Project::open(&root.join("Project.openlab"))
        .unwrap()
        .project;
    let straight = folder.path().join("Straight.wav");
    let rendered = export_wav(project.timeline(0).unwrap(), &straight).unwrap();
    assert_eq!(rendered.frames, 4_928);
    let mut frames = [[0.; 2]; 2];
    WavInput::open(&straight)
        .unwrap()
        .read_at(127, &mut frames)
        .unwrap();
    assert_eq!(frames, [[0.; 2], [0., 0.2]]);
    let before = project.session().tracks.clone();
    project
        .edit(|session| {
            let channels = session.tracks[0].edit_drum_channels();
            let voice = channels.iter_mut().find(|c| c.key == 36).unwrap();
            voice.start = 0.25;
            voice.end = 0.75;
            voice.reverse = true;
            voice.swap_stereo = true;
            voice.invert = true;
            voice.pitch = 12.;
            voice.pan = 1.;
            voice.fade_out = 0.1;
            Ok(())
        })
        .unwrap();
    let edited = folder.path().join("Edited.wav");
    export_wav(project.timeline(0).unwrap(), &edited).unwrap();
    let mut frames = [[0.; 2]; 2];
    let mut reader = WavInput::open(&edited).unwrap();
    reader.read_at(128, &mut frames).unwrap();
    assert_eq!(frames, [[0., -0.3599], [0., -0.3597]]);
    reader.read_at(1327, &mut frames).unwrap();
    assert_eq!(frames, [[0.; 2]; 2]);

    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks, before);
    let preview = project.drum_preview(track_id, added).unwrap();
    assert_eq!(preview.end, 4800);
    let path = folder.path().join("Preview.wav");
    export_wav(preview, &path).unwrap();
    let mut first = [[0.; 2]];
    WavInput::open(&path)
        .unwrap()
        .read_at(0, &mut first)
        .unwrap();
    assert!((first[0][0] - 0.2 * 100. / 127.).abs() < 1e-6);
    assert_eq!(
        project.session().tracks[0].drum_channels()[0].source,
        DrumSource::Sample(imported.id)
    );
}
