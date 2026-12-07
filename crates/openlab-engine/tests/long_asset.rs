use openlab_engine::export_wav;
use openlab_project::{Project, WavInput};
use std::{
    fs::File,
    io::{Seek, SeekFrom, Write},
};

/// Large logical file. Run explicitly on a filesystem with at least 700 MB free.
#[test]
#[ignore = "two-hour 48 kHz seek and tail export fixture"]
fn seeks_and_exports_the_last_second_of_a_two_hour_mono_wav() {
    let tmp = tempfile::tempdir().unwrap();
    let rate = 48_000_u32;
    let frames = rate * 7200;
    let payload = frames * 2;
    let mut project =
        Project::create(&tmp.path().join("Long.openlab"), "Long".into(), rate).unwrap();
    let asset = project.next_asset().unwrap();
    let mut file = File::create_new(&asset.path).unwrap();
    file.write_all(b"RIFF").unwrap();
    file.write_all(&(36 + payload).to_le_bytes()).unwrap();
    file.write_all(b"WAVEfmt ").unwrap();
    for field in [
        16_u32.to_le_bytes(),
        [1, 0, 1, 0],
        rate.to_le_bytes(),
        (rate * 2).to_le_bytes(),
        [2, 0, 16, 0],
    ] {
        file.write_all(&field).unwrap();
    }
    file.write_all(b"data").unwrap();
    file.write_all(&payload.to_le_bytes()).unwrap();
    file.set_len(44 + u64::from(payload)).unwrap();
    file.seek(SeekFrom::End(-2)).unwrap();
    file.write_all(&16384_i16.to_le_bytes()).unwrap();
    drop(file);
    project
        .attach(asset.id, "Two hours".into(), None, 0)
        .unwrap();
    project.save().unwrap();
    drop(project);
    let p = Project::open(&tmp.path().join("Long.openlab/Project.openlab"))
        .unwrap()
        .project;
    let start = u64::from(frames - rate);
    let out = tmp.path().join("tail.wav");
    let report = export_wav(p.timeline(start).unwrap(), &out).unwrap();
    assert_eq!(report.frames, u64::from(rate));
    assert_eq!(report.peak, 0.5);
    let mut end = [[0.; 2]; 2];
    WavInput::open(&out)
        .unwrap()
        .read_at(u64::from(rate) - 2, &mut end)
        .unwrap();
    assert_eq!(end, [[0.; 2], [0.5; 2]]);
}
