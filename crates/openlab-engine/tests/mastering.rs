use openlab_core::night_drive;
use openlab_engine::{analyze_reference, analyze_timeline, export_wav, export_wav_with_gain};
use openlab_project::{Project, RecordingWav};

#[test]
fn calibrated_stereo_and_mono_tones_silence_and_cancel() {
    let folder = tempfile::tempdir().unwrap();
    for (channels, volume, lufs) in [(2, 0.1, Some(-20.0)), (1, 0.1, Some(-23.0)), (2, 0.0, None)] {
        let path = folder.path().join(format!("{channels}-{volume}.wav"));
        let mut wav = RecordingWav::create(&path, 48000, channels).unwrap();
        for i in 0..96000 {
            let v = (std::f32::consts::TAU * (i % 48) as f32 / 48.).sin() * volume;
            wav.write([v, v]).unwrap();
        }
        wav.finish().unwrap();
        let m = analyze_reference(&path, || false).unwrap();
        assert_eq!(m.seconds, 2.0);
        match lufs {
            Some(expected) => {
                assert!((m.lufs.unwrap() - expected).abs() < 0.12);
                assert!((m.true_peak_db.unwrap() + 20.).abs() < 0.15);
                assert!((m.sample_peak_db.unwrap() + 20.).abs() < 0.001);
            }
            None => {
                assert!(
                    m.lufs.is_none()
                        && m.true_peak_db.is_none()
                        && m.target_gain(-14., -1.).is_none()
                );
            }
        }
        assert!(analyze_reference(&path, || true).is_err());
    }
}

#[test]
fn starter_audio_and_leveled_exports_match_measurements_and_peak_ceiling() {
    let folder = tempfile::tempdir().unwrap();
    let mut project = Project::create(
        &folder.path().join("Night Drive.openlab"),
        "Night Drive".into(),
        48000,
    )
    .unwrap();
    project
        .edit(|song| {
            (song.tracks, song.sections) = night_drive(song.sample_rate);
            Ok(())
        })
        .unwrap();
    let metrics = analyze_timeline(project.timeline(0).unwrap(), || false).unwrap();
    assert!((8.0..8.2).contains(&metrics.seconds));
    let raw = folder.path().join("raw.wav");
    export_wav(project.timeline(0).unwrap(), &raw).unwrap();
    let reference = analyze_reference(&raw, || false).unwrap();
    assert_eq!(reference.lufs, metrics.lufs);
    assert_eq!(reference.true_peak_db, metrics.true_peak_db);
    assert_eq!(metrics.matched_monitor_gains(reference), Some([1., 1.]));
    let mut louder = metrics;
    louder.lufs = louder.lufs.map(|l| l + 6.);
    louder.true_peak_db = Some(-1.);
    let gains = metrics.matched_monitor_gains(louder).unwrap();
    assert_eq!(gains[0], 1.0);
    assert!((20. * gains[1].log10() + 6.0).abs() < 0.001);
    let mut mono = metrics;
    mono.channels = 1;
    mono.lufs = mono.lufs.map(|l| l - 10. * 2.0_f64.log10());
    assert_eq!(metrics.matched_monitor_gains(mono), Some([1., 1.]));
    for (target, ceiling) in [(-22.0, -1.0), (-6.0, -6.0)] {
        let gain = metrics.target_gain(target, ceiling).unwrap();
        let out = folder.path().join(format!("leveled{target}.wav"));
        export_wav_with_gain(project.timeline(0).unwrap(), &out, gain).unwrap();
        assert!(export_wav_with_gain(project.timeline(0).unwrap(), &out, gain).is_err());
        let printed = analyze_reference(&out, || false).unwrap();
        assert!((printed.lufs.unwrap() - (metrics.lufs.unwrap() + gain)).abs() < 0.15);
        assert!(printed.true_peak_db.unwrap() <= ceiling + 0.01);
        if target == -6.0 {
            assert!((printed.true_peak_db.unwrap() - (ceiling - 0.2)).abs() < 0.01);
        } else {
            assert!((printed.lufs.unwrap() - target).abs() < 0.15);
        }
    }
}

#[test]
fn true_peak_detects_inter_sample_overs_and_short_clip_has_no_integrated_reading() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("overs.wav");
    let mut w = RecordingWav::create(&path, 48000, 2).unwrap();
    for i in 0..9600 {
        let s = [0.7, 0.7, -0.7, -0.7][i % 4];
        w.write([s, -s]).unwrap();
    }
    w.finish().unwrap();
    let m = analyze_reference(&path, || false).unwrap();
    assert!(m.true_peak_db.unwrap() > m.sample_peak_db.unwrap() + 2.5);
    assert!(m.lufs.is_none());
}
