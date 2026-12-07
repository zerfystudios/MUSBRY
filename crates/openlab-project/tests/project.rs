use openlab_project::{Project, RecordingWav};
use std::{fs, path::Path, process::Command};

#[test]
fn imports_a_lower_rate_wav_as_project_rate_media_without_mutating_the_source() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("Vocal 44k.wav");
    let mut wav = RecordingWav::create(&source, 44_100, 1).unwrap();
    for i in 0..4410 {
        let sample = 0.5 * (std::f32::consts::TAU * 440. * i as f32 / 44_100.).sin();
        wav.write([sample, 0.]).unwrap();
    }
    wav.finish().unwrap();
    let original = std::fs::read(&source).unwrap();
    let root = folder.path().join("Song.openlab");
    let mut project = Project::create(&root, "Song".into(), 48_000).unwrap();
    let target = project.next_asset().unwrap();
    target.import(&source).unwrap();
    assert!(target.import(&source).is_err());
    let clip = project
        .attach(target.id, "Vocal".into(), None, 800)
        .unwrap();
    project.save().unwrap();
    drop(project);
    let project = Project::open(&root.join("Project.openlab"))
        .unwrap()
        .project;
    let rendered_clip = project.source_clip(clip).unwrap();
    let input = openlab_project::WavInput::open(&rendered_clip.path).unwrap();
    let info = input.info();
    assert_eq!(
        (info.sample_rate, info.channels, info.frames),
        (48_000, 1, 4800)
    );
    assert_eq!((rendered_clip.start, rendered_clip.frames), (800, 4800));
    assert_eq!(std::fs::read(source).unwrap(), original);
}

#[test]
fn moving_a_clip_across_tracks_keeps_edits_and_take_history() {
    use openlab_core::{Track, TrackKind};
    let folder = tempfile::tempdir().unwrap();
    let mut project =
        Project::create(&folder.path().join("Song.openlab"), "Song".into(), 48_000).unwrap();
    let first = project.next_asset().unwrap();
    sample(&first.path, 48_000);
    let alternate = project.next_asset().unwrap();
    sample(&alternate.path, 48_000);
    let clip = project
        .attach(first.id, "Original".into(), None, 100)
        .unwrap();
    let source = project.session().tracks[0].id;
    let active = project
        .attach(alternate.id, "Alternate".into(), Some(source), 100)
        .unwrap();
    let processed = project.next_asset().unwrap();
    sample(&processed.path, 48_000);
    project
        .attach_processed(active, processed.id, "Tuned".into())
        .unwrap();

    let destination = Track::new("Lead".into());
    let id = destination.id;
    let mut bus = Track::new("Bus".into());
    bus.kind = TrackKind::Bus;
    let bus_id = bus.id;
    project
        .edit(|s| {
            s.tracks[0].clips[1].fade_out = 1;
            s.tracks.extend([destination, bus]);
            Ok(())
        })
        .unwrap();

    let before = project.session().clone();
    assert!(project.edit(|s| s.move_clip(active, bus_id, 200)).is_err());
    assert_eq!(project.session(), &before);
    project.edit(|s| s.move_clip(active, id, 240)).unwrap();
    let after = project.session().tracks.clone();
    assert!(after[0].clips.is_empty());
    assert_eq!(after[1].clips.len(), 2);
    assert_eq!(after[1].clips[0].id, clip);
    assert_eq!(after[1].clips[1].id, active);
    for (old, moved) in before.tracks[0].clips.iter().zip(&after[1].clips) {
        let mut expected = old.clone();
        expected.start = 240;
        assert_eq!(*moved, expected);
    }
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks, before.tracks);
    project.step_history(false).unwrap();
    assert_eq!(project.session().tracks, after);
}

#[test]
fn deleting_a_track_reconnects_bus_routes_and_undo_restores_the_track() {
    use openlab_core::{Track, TrackKind};
    let folder = tempfile::tempdir().unwrap();
    let mut project =
        Project::create(&folder.path().join("Song.openlab"), "Song".into(), 48_000).unwrap();
    let asset = project.next_asset().unwrap();
    sample(&asset.path, 48_000);
    let clip = project.attach(asset.id, "Lead".into(), None, 0).unwrap();
    let lead = project.session().tracks[0].id;
    let mut bus = Track::new("Vocals".into());
    bus.kind = TrackKind::Bus;
    let bus_id = bus.id;
    let mut parent = Track::new("Mix".into());
    parent.kind = TrackKind::Bus;
    let parent_id = parent.id;
    bus.output = Some(parent_id);
    project
        .edit(|s| {
            s.tracks[0].output = Some(bus_id);
            s.tracks[0].gain_db = -3.;
            s.tracks.extend([bus, parent]);
            Ok(())
        })
        .unwrap();
    let original_tracks = project.session().tracks.clone();

    project.edit(|s| s.remove_track(bus_id)).unwrap();
    assert_eq!(project.session().tracks[0].output, Some(parent_id));
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks, original_tracks);

    project.edit(|s| s.remove_track(lead)).unwrap();
    assert_eq!(project.session().tracks.len(), 2);
    assert!(project.session().assets.contains_key(&asset.id));
    assert!(asset.path.is_file());
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks, original_tracks);
    assert_eq!(project.source_clip(clip).unwrap().path, asset.path);
    project.step_history(false).unwrap();
    assert_eq!(project.session().tracks.len(), 2);
}

fn sample(path: &Path, rate: u32) {
    let mut wav = RecordingWav::create(path, rate, 1).unwrap();
    wav.write([0.25, 0.0]).unwrap();
    wav.finish().unwrap();
}

#[test]
fn imported_media_is_portable_and_autosave_does_not_overwrite_the_saved_manifest() {
    let folder = tempfile::TempDir::new().unwrap();
    let source = folder.path().join("α.wav");
    sample(&source, 48_000);
    let root = folder.path().join("Song.openlab");
    let manifest = root.join("Project.openlab");
    let mut project = Project::create(&root, "Song".into(), 48_000).unwrap();
    assert!(Project::open(&manifest).is_err());
    let target = project.next_asset().unwrap();
    target.import(&source).unwrap();
    assert_eq!(fs::read(&source).unwrap(), fs::read(&target.path).unwrap());
    fs::remove_file(source).unwrap();
    project.attach(target.id, "Intro".into(), None, 10).unwrap();
    project.save().unwrap();
    let saved = fs::read(&manifest).unwrap();
    project
        .edit(|session| {
            session.tracks[0].clips[0].start = 24_000;
            Ok(())
        })
        .unwrap();
    assert!(project.is_dirty());
    assert_eq!(fs::read(&manifest).unwrap(), saved);
    drop(project);

    let reopened = Project::open(&manifest).unwrap();
    assert!(reopened.recovered && reopened.project.is_dirty());
    assert_eq!(reopened.project.timeline(0).unwrap().end, 24_001);
    drop(reopened);
    fs::write(&manifest, b"interrupted save").unwrap();
    let mut project = Project::open(&manifest).unwrap().project;
    assert!(project.is_dirty());
    project.save().unwrap();
    drop(project);
    let reopened = Project::open(&manifest).unwrap();
    assert!(!reopened.recovered);
    assert_eq!(reopened.project.session().tracks[0].clips[0].start, 24_000);
}

#[test]
fn truncated_import_and_failed_edit_leave_the_project_unchanged() {
    let folder = tempfile::TempDir::new().unwrap();
    let source = folder.path().join("truncated.wav");
    sample(&source, 44_100);
    let mut contents = fs::read(&source).unwrap();
    contents.pop();
    fs::write(&source, contents).unwrap();
    let root = folder.path().join("Song.openlab");
    let mut project = Project::create(&root, "Song".into(), 48_000).unwrap();
    let target = project.next_asset().unwrap();
    assert!(target.import(&source).is_err());
    assert!(!target.path.exists());
    assert!(
        project
            .edit(|session| {
                session.sample_rate = 0;
                Ok(())
            })
            .is_err()
    );
    assert!(!project.is_dirty());
    assert!(project.session().assets.is_empty());
}

#[test]
fn recovery_finds_checkpointed_audio_after_an_abrupt_process_exit() {
    let folder = tempfile::TempDir::new().unwrap();
    let mut project =
        Project::create(&folder.path().join("Song.openlab"), "Song".into(), 48_000).unwrap();
    let target = project.next_asset().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "leave_a_checkpoint_for_recovery"])
        .env("OPENLAB_TEST_CHECKPOINT_PATH", &target.path)
        .output()
        .unwrap()
        .status;
    assert_eq!(status.code(), Some(73));
    assert_eq!(project.recovery_takes().unwrap(), [target.id]);
    project
        .attach(target.id, "Recovered take".into(), None, 0)
        .unwrap();
    assert!(project.recovery_takes().unwrap().is_empty());
    assert_eq!(project.session().end(), 2);
}

#[test]
fn leave_a_checkpoint_for_recovery() {
    let Some(path) = std::env::var_os("OPENLAB_TEST_CHECKPOINT_PATH") else {
        return;
    };
    let mut wav = RecordingWav::create(Path::new(&path), 48_000, 1).unwrap();
    wav.write([0.125, 0.0]).unwrap();
    wav.write([0.25, 0.0]).unwrap();
    wav.checkpoint().unwrap();
    wav.write([0.5, 0.0]).unwrap();
    std::process::exit(73);
}

#[test]
fn schema_one_reopens_and_undo_redo_keep_original_media_owned() {
    let folder = tempfile::TempDir::new().unwrap();
    let root = folder.path().join("Editing.openlab");
    let manifest = root.join("Project.openlab");
    let mut project = Project::create(&root, "Editing".into(), 48_000).unwrap();
    let target = project.next_asset().unwrap();
    let mut audio = RecordingWav::create(&target.path, 48_000, 1).unwrap();
    for i in 0..8 {
        audio.write([i as f32 / 10.0, 0.0]).unwrap();
    }
    audio.finish().unwrap();
    let clip = project.attach(target.id, "Take".into(), None, 100).unwrap();
    project.step_history(true).unwrap();
    assert!(project.session().tracks.is_empty());
    assert!(project.recovery_takes().unwrap().is_empty());
    assert!(target.path.exists());
    project.step_history(false).unwrap();
    project.save().unwrap();
    drop(project);
    let mut legacy: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    legacy["schema_version"] = 1.into();
    let track = legacy["tracks"][0].as_object_mut().unwrap();
    for field in [
        "kind",
        "pan",
        "solo",
        "output",
        "gain_points",
        "inserts",
        "notes",
        "frozen",
    ] {
        track.remove(field);
    }
    let old_clip = track["clips"][0].as_object_mut().unwrap();
    for field in ["source_start", "length", "fade_in", "fade_out", "take"] {
        old_clip.remove(field);
    }
    fs::write(&manifest, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let mut project = Project::open(&manifest).unwrap().project;
    assert_eq!(
        project.session().schema_version,
        openlab_core::SCHEMA_VERSION
    );
    let right = project.edit(|session| session.split(clip, 103)).unwrap();
    project
        .edit(|session| session.trim(right, 105, true))
        .unwrap();
    let clips = &project.session().tracks[0].clips;
    assert_eq!(clips[0].length, Some(3));
    assert_eq!(
        (clips[1].source_start, clips[1].length, clips[1].start),
        (5, Some(3), 105)
    );
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks[0].clips[1].source_start, 3);
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks[0].clips.len(), 1);
    project.step_history(false).unwrap();
    assert_eq!(project.session().tracks[0].clips[1].id, right);
    project
        .edit(|session| session.trim(right, 104, false))
        .unwrap();
    assert!(!project.can_redo());
}
