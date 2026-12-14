use musbry_project::{Project, RecordingWav};
use std::{fs, path::Path, process::Command};

#[test]
fn current_and_older_manifests_save_and_recover_under_their_own_names() {
    let folder = tempfile::tempdir().unwrap();
    for extension in [Project::EXTENSION, "legacy"] {
        let root = folder.path().join(format!("Song.{extension}"));
        let manifest = root.join(format!("Project.{extension}"));
        let autosave = root.join("Recovery").join(format!("Autosave.{extension}"));
        let project = Project::create(&root, "Song".into(), 48_000).unwrap();
        let current_manifest = project.manifest_path();
        assert_eq!(current_manifest.file_name().unwrap(), "Project.musbry");
        let id = project.session().id;
        drop(project);
        if extension != Project::EXTENSION {
            fs::rename(&current_manifest, &manifest).unwrap();
        }
        let mut project = Project::open(&manifest).unwrap().project;
        assert_eq!(project.manifest_path(), manifest.canonicalize().unwrap());
        project
            .edit(|session| {
                session.name = "Recovered Song".into();
                Ok(())
            })
            .unwrap();
        assert!(autosave.is_file());
        drop(project);

        let opened = Project::open(&manifest).unwrap();
        assert!(opened.recovered);
        let mut project = opened.project;
        assert_eq!(project.session().id, id);
        assert_eq!(project.session().name, "Recovered Song");
        project.save().unwrap();
        if extension != Project::EXTENSION {
            assert!(!current_manifest.exists());
        }
        drop(project);
        assert!(!Project::open(&manifest).unwrap().recovered);
    }
}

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
    let root = folder.path().join("Song.musbry");
    let mut project = Project::create(&root, "Song".into(), 48_000).unwrap();
    let target = project.next_asset().unwrap();
    target.import(&source).unwrap();
    assert!(target.import(&source).is_err());
    let clip = project
        .attach(target.id, "Vocal".into(), None, 800)
        .unwrap();
    project.save().unwrap();
    drop(project);
    let project = Project::open(&root.join("Project.musbry")).unwrap().project;
    let rendered_clip = project.source_clip(clip).unwrap();
    let input = musbry_project::WavInput::open(&rendered_clip.path).unwrap();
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
    use musbry_core::{Track, TrackKind};
    let folder = tempfile::tempdir().unwrap();
    let mut project =
        Project::create(&folder.path().join("Song.musbry"), "Song".into(), 48_000).unwrap();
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
    use musbry_core::{Track, TrackKind};
    let folder = tempfile::tempdir().unwrap();
    let mut project =
        Project::create(&folder.path().join("Song.musbry"), "Song".into(), 48_000).unwrap();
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

#[test]
fn pasting_a_clip_keeps_the_trim_and_render_with_independent_undo() {
    use musbry_core::{MAX_TIMELINE_FRAMES, Track, TrackKind};

    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("Clipboard.musbry");
    let mut project = Project::create(&root, "Clipboard".into(), 48_000).unwrap();
    let source = project.next_asset().unwrap();
    sample(&source.path, 48_000);
    project.attach(source.id, "Lead".into(), None, 32).unwrap();
    let source_track = project.session().tracks[0].id;
    let retake = project.next_asset().unwrap();
    let mut wav = RecordingWav::create(&retake.path, 48_000, 1).unwrap();
    for _ in 0..256 {
        wav.write([0.25, 0.]).unwrap();
    }
    wav.finish().unwrap();
    let clip = project
        .attach(retake.id, "Retake".into(), Some(source_track), 32)
        .unwrap();
    let rendered = project.next_asset().unwrap();
    let mut wav = RecordingWav::create(&rendered.path, 48_000, 1).unwrap();
    for _ in 0..256 {
        wav.write([0.125, 0.]).unwrap();
    }
    wav.finish().unwrap();
    project
        .attach_processed(clip, rendered.id, "Tuned".into())
        .unwrap();

    let audio = Track::new("Double".into());
    let destination = audio.id;
    let mut bus = Track::new("Bus".into());
    bus.kind = TrackKind::Bus;
    let bus_id = bus.id;
    project
        .edit(|song| {
            let retake = song.tracks[0]
                .clips
                .iter_mut()
                .find(|item| item.id == clip)
                .unwrap();
            retake.source_start = 16;
            retake.length = Some(128);
            retake.fade_in = 4;
            retake.fade_out = 16;
            retake.processed.as_mut().unwrap().source_start = 12;
            song.tracks.extend([audio, bus]);
            Ok(())
        })
        .unwrap();

    let before = project.session().clone();
    let snapshot = before.tracks[0]
        .clips
        .iter()
        .find(|item| item.id == clip)
        .unwrap();
    for (track, time) in [(bus_id, 1000), (destination, MAX_TIMELINE_FRAMES)] {
        assert!(
            project
                .edit(|song| song.paste_clip(snapshot, track, time))
                .is_err()
        );
        assert_eq!(project.session(), &before);
    }
    let pasted = project
        .edit(|song| song.paste_clip(snapshot, destination, 1024))
        .unwrap();
    assert_ne!(pasted, clip);
    let mut expected = snapshot.clone();
    expected.id = pasted;
    expected.start = 1024;
    expected.take = None;
    assert_eq!(project.session().tracks[1].clips, [expected.clone()]);
    assert_eq!(project.session().tracks[0], before.tracks[0]);
    assert_eq!(project.session().assets, before.assets);
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks, before.tracks);
    project.step_history(false).unwrap();
    project.save().unwrap();
    drop(project);
    let reopened = Project::open(&root.join("Project.musbry")).unwrap().project;
    assert_eq!(reopened.session().tracks[1].clips, [expected]);
}

#[test]
fn clip_groups_preserve_time_and_lane_offsets_and_edit_atomically() {
    use musbry_core::{MAX_TIMELINE_FRAMES, Track, TrackKind};

    let folder = tempfile::tempdir().unwrap();
    let mut project =
        Project::create(&folder.path().join("Group.musbry"), "Group".into(), 48_000).unwrap();
    let lead = project.next_asset().unwrap();
    sample(&lead.path, 48_000);
    let late = project.attach(lead.id, "Lead".into(), None, 610).unwrap();
    let other = Track::new("Other".into());
    let destination = Track::new("Destination".into());
    let last = Track::new("Last".into());
    let mut bus = Track::new("Bus".into());
    bus.kind = TrackKind::Bus;
    let (other_id, dest_id, last_id) = (other.id, destination.id, last.id);
    project
        .edit(|song| {
            song.tracks.extend([other, destination, last, bus]);
            Ok(())
        })
        .unwrap();
    let response = project.next_asset().unwrap();
    sample(&response.path, 48_000);
    let early = project
        .attach(response.id, "Response".into(), Some(other_id), 110)
        .unwrap();
    let before = project.session().clone();
    let group = [early, late];
    let batch = before.copy_clips(&group).unwrap();

    assert!(project.session().copy_clips(&[]).is_err());
    // The first destination is valid, but there is a bus one row below it.
    assert!(
        project
            .edit(|song| song.paste_clips(&batch, last_id, 20))
            .is_err()
    );
    assert!(
        project
            .edit(|song| song.paste_clips(&batch, dest_id, MAX_TIMELINE_FRAMES - 500))
            .is_err()
    );
    assert!(
        project
            .edit(|song| song.move_clips(&group, late, last_id, 0))
            .is_err()
    );
    assert_eq!(project.session(), &before);

    let copies = project
        .edit(|song| song.paste_clips(&batch, dest_id, 20))
        .unwrap();
    let after_paste = project.session().tracks.clone();
    assert_eq!(after_paste[..2], before.tracks[..2]);
    for (row, start, source) in [(2, 520, lead.id), (3, 20, response.id)] {
        let clip = &after_paste[row].clips[0];
        assert_eq!(
            (clip.id, clip.start, clip.asset),
            (copies[row - 2], start, source)
        );
        assert!(!group.contains(&clip.id));
    }
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks, before.tracks);
    project.step_history(false).unwrap();
    assert_eq!(project.session().tracks, after_paste);
    project.step_history(true).unwrap();

    // Drag the later clip before the earliest can fit. The group stops at zero.
    project
        .edit(|song| song.move_clips(&group, late, dest_id, 20))
        .unwrap();
    let moved = &project.session().tracks;
    assert!(moved[0].clips.is_empty() && moved[1].clips.is_empty());
    assert_eq!((moved[2].clips[0].id, moved[2].clips[0].start), (late, 500));
    assert_eq!((moved[3].clips[0].id, moved[3].clips[0].start), (early, 0));
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks, before.tracks);
}

#[test]
fn copying_and_reordering_tracks_preserves_media_and_undo() {
    use musbry_core::{Track, TrackKind};
    let folder = tempfile::tempdir().unwrap();
    let mut project = Project::create(
        &folder.path().join("Arrange.musbry"),
        "Arrange".into(),
        48_000,
    )
    .unwrap();
    let file = project.next_asset().unwrap();
    sample(&file.path, 48_000);
    let first = project.attach(file.id, "Source".into(), None, 32).unwrap();
    let source = project.session().tracks[0].id;
    let other = project.next_asset().unwrap();
    sample(&other.path, 48_000);
    project
        .attach(other.id, "Retake".into(), Some(source), 32)
        .unwrap();
    let mut bus = Track::new("Mix".into());
    bus.kind = TrackKind::Bus;
    let bus_id = bus.id;
    project
        .edit(|song| {
            song.tracks[0].output = Some(bus_id);
            song.tracks[0].gain_db = -4.;
            song.tracks.push(bus);
            Ok(())
        })
        .unwrap();
    let source = project.session().tracks[0].clone();
    let duplicate = project
        .edit(|song| song.duplicate_track(source.id))
        .unwrap();
    let copied = &project.session().tracks[1];
    assert_eq!(copied.id, duplicate);
    assert_eq!(copied.output, Some(bus_id));
    assert_eq!(copied.gain_db, -4.);
    assert_ne!(copied.clips[0].id, first);
    assert_eq!(copied.clips[0].start, 32);
    assert_eq!(copied.clips[0].asset, file.id);
    assert_ne!(
        copied.clips[0].take.unwrap().group,
        source.clips[0].take.unwrap().group
    );
    assert_eq!(
        copied.clips[0].take.unwrap().group,
        copied.clips[1].take.unwrap().group
    );
    project
        .edit(|song| song.reorder_track(duplicate, 0))
        .unwrap();
    assert_eq!(project.session().tracks[0].id, duplicate);
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks[1].id, duplicate);
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks.len(), 2);
}

#[test]
fn painting_uses_the_trimmed_length_and_stops_at_other_audio() {
    let folder = tempfile::tempdir().unwrap();
    let mut project =
        Project::create(&folder.path().join("Loops.musbry"), "Loops".into(), 48_000).unwrap();
    let file = project.next_asset().unwrap();
    let mut wav = RecordingWav::create(&file.path, 48_000, 1).unwrap();
    for _ in 0..100 {
        wav.write([0.25, 0.]).unwrap();
    }
    wav.finish().unwrap();
    let clip = project.attach(file.id, "Loop".into(), None, 10).unwrap();
    let track = project.session().tracks[0].id;
    let obstacle = project.next_asset().unwrap();
    sample(&obstacle.path, 48_000);
    project
        .attach(obstacle.id, "Obstacle".into(), Some(track), 145)
        .unwrap();
    project
        .edit(|song| {
            song.trim(clip, 20, true)?;
            song.trim(clip, 60, false)
        })
        .unwrap();
    project.edit(|song| song.paint_repeats(clip, 250)).unwrap();
    let lane = &project.session().tracks[0];
    let loops: Vec<_> = lane
        .clips
        .iter()
        .filter(|item| item.asset == file.id)
        .collect();
    assert_eq!(
        loops.iter().map(|item| item.start).collect::<Vec<_>>(),
        [20, 60, 100]
    );
    assert!(
        loops
            .iter()
            .all(|item| item.source_start == 10 && item.length == Some(40))
    );
    let revision = project.session().revision;
    project.edit(|song| song.paint_repeats(clip, 250)).unwrap();
    assert_eq!(project.session().revision, revision);
    project.step_history(true).unwrap();
    assert_eq!(project.session().tracks[0].clips.len(), 2);
}

#[test]
fn first_wav_adopts_settings_atomically_and_later_imports_preserve_overrides() {
    use musbry_core::{DEFAULT_BPM, KeyMode, MusicalKey};
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("Session.musbry");
    let mut project = Project::create(&root, "Session".into(), 48_000).unwrap();
    let asset = project.next_asset().unwrap();
    sample(&asset.path, 48_000);
    let minor = MusicalKey {
        root: 9,
        mode: KeyMode::Minor,
    };
    project
        .attach_import(asset.id, "Backing".into(), 250, Some(112), Some(minor))
        .unwrap();
    assert_eq!(project.session().tempo_bpm, 112);
    assert_eq!(project.session().key, Some(minor));
    assert_eq!(project.session().tracks[0].clips[0].start, 250);
    assert!(project.session().first_wav_import_done);
    project.step_history(true).unwrap();
    assert_eq!(project.session().tempo_bpm, DEFAULT_BPM);
    assert!(project.session().key.is_none() && !project.session().first_wav_import_done);
    assert!(project.session().tracks.is_empty());
    project.step_history(false).unwrap();
    project
        .edit(|song| {
            song.tempo_bpm = 117;
            Ok(())
        })
        .unwrap();
    let second = project.next_asset().unwrap();
    sample(&second.path, 48_000);
    let other = MusicalKey {
        root: 2,
        mode: KeyMode::Major,
    };
    project
        .attach_import(second.id, "Vocal".into(), 1000, Some(90), Some(other))
        .unwrap();
    project.save().unwrap();
    drop(project);
    let project = Project::open(&root.join("Project.musbry")).unwrap().project;
    assert_eq!(project.session().tempo_bpm, 117);
    assert_eq!(project.session().key, Some(minor));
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
    let root = folder.path().join("Song.musbry");
    let manifest = root.join("Project.musbry");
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
    let root = folder.path().join("Song.musbry");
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
        Project::create(&folder.path().join("Song.musbry"), "Song".into(), 48_000).unwrap();
    let target = project.next_asset().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "leave_a_checkpoint_for_recovery"])
        .env("MUSBRY_TEST_CHECKPOINT_PATH", &target.path)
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
    let Some(path) = std::env::var_os("MUSBRY_TEST_CHECKPOINT_PATH") else {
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
    let root = folder.path().join("Editing.musbry");
    let manifest = root.join("Project.musbry");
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
        musbry_core::SCHEMA_VERSION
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
