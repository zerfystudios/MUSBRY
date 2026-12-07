use openlab_core::{DrumChannel, DrumSource, Note, Track, TrackKind};
use openlab_engine::export_wav;
use openlab_project::{Project, RecordingWav, WavInput};
use std::{fs, path::Path};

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
