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
