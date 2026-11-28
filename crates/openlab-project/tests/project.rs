use openlab_project::{Project, RecordingWav};
use std::{fs, path::Path, process::Command};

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
fn mismatched_import_and_failed_edit_leave_the_project_unchanged() {
    let folder = tempfile::TempDir::new().unwrap();
    let source = folder.path().join("mismatch.wav");
    sample(&source, 44_100);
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
