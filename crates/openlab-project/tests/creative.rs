use openlab_core::{night_drive, song_sheet};
use openlab_project::{Project, RecordingWav};
use std::fs;
#[test]
fn peaks_cache_is_regenerable_bounded_and_includes_partial_last_bin_and_both_channels() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("song.openlab");
    let mut p = Project::create(&root, "Song".into(), 48000).unwrap();
    let target = p.next_asset().unwrap();
    let mut w = RecordingWav::create(&target.path, 48000, 2).unwrap();
    for i in 0..300003 {
        w.write(if i == 300002 { [-0.8, 0.55] } else { [0., 0.] })
            .unwrap();
    }
    w.finish().unwrap();
    p.attach(target.id, "Stereo".into(), None, 0).unwrap();
    let source = p.peak_source(target.id).unwrap();
    assert!(source.load(|| true).is_err());
    let peak_file = root.join("Peaks").join(format!("{}.peaks", target.id));
    for attempt in 0..3 {
        let peaks = source.load(|| false).unwrap();
        assert_eq!(peaks.range(0, 32), [0., 0.]);
        assert_eq!(peaks.range(300002, 300003), [-0.8, 0.55]);
        assert!(fs::metadata(&peak_file).unwrap().len() < 66000);
        if attempt == 1 {
            fs::write(&peak_file, b"broken").unwrap();
        }
    }
}
#[test]
fn schema_two_songbook_migrates_edits_undo_and_round_trips_unicode() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("song.openlab");
    let p = Project::create(&root, "Song".into(), 44100).unwrap();
    drop(p);
    let path = root.join("Project.openlab");
    let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    legacy["schema_version"] = 2.into();
    legacy.as_object_mut().unwrap().remove("sections");
    fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let mut p = Project::open(&path).unwrap().project;
    assert!(p.session().sections.is_empty());
    p.edit(|s| {
        (s.tracks, s.sections) = night_drive(s.sample_rate);
        s.sections[1].lyrics = "Lumière\nOtra vez".into();
        Ok(())
    })
    .unwrap();
    assert!(
        p.edit(|s| {
            s.sections[1].frame = 0;
            Ok(())
        })
        .is_err()
    );
    p.step_history(true).unwrap();
    assert!(p.session().sections.is_empty());
    p.step_history(false).unwrap();
    p.save().unwrap();
    drop(p);
    let p = Project::open(&path).unwrap().project;
    let s = p.session();
    assert_eq!(s.tracks.len(), 4);
    assert!(s.tracks.iter().all(|t| !t.notes.is_empty()));
    assert!(
        song_sheet(&s.name, &s.sections, s.sample_rate)
            .contains("[00:04.000] Lift\nFmaj9  |  Cmaj9\nLumière\nOtra vez")
    );
}
