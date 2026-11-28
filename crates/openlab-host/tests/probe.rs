use std::{
    fs,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn rejects_non_pe_and_32_bit_modules_in_the_worker() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("openlab-bad-{}-{nonce}.clap", std::process::id()));
    let binary = env!("CARGO_BIN_EXE_openlab-plugin-probe");
    let probe = || {
        Command::new(binary)
            .arg("probe")
            .arg(&path)
            .output()
            .unwrap()
    };

    fs::write(&path, b"Invalid binary").unwrap();
    let malformed = probe();
    let mut x86_dll = [0_u8; 88];
    x86_dll[..2].copy_from_slice(b"MZ");
    x86_dll[60..64].copy_from_slice(&64_u32.to_le_bytes());
    x86_dll[64..68].copy_from_slice(b"PE\0\0");
    x86_dll[68..70].copy_from_slice(&0x014c_u16.to_le_bytes());
    x86_dll[86..88].copy_from_slice(&0x2000_u16.to_le_bytes());
    fs::write(&path, x86_dll).unwrap();
    let wrong_arch = probe();
    fs::remove_file(path).unwrap();

    assert!(!malformed.status.success());
    assert!(String::from_utf8_lossy(&malformed.stderr).contains("Truncated module header"));
    assert!(!wrong_arch.status.success());
    assert!(String::from_utf8_lossy(&wrong_arch.stderr).contains("not Windows x64"));
}

#[test]
fn failed_render_publishes_no_wav_and_preserves_existing_output() {
    let directory = tempfile::TempDir::new().unwrap();
    let plugin = directory.path().join("Invalid.clap");
    let input = directory.path().join("Source.wav");
    let output = directory.path().join("Output.wav");
    fs::write(&plugin, b"invalid module").unwrap();
    let mut source = openlab_project::RecordingWav::create(&input, 48_000, 2).unwrap();
    source.write([0.2, 0.1]).unwrap();
    source.finish().unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_openlab-plugin-probe"))
            .arg("render")
            .arg(&plugin)
            .arg(&input)
            .arg(&output)
            .output()
            .unwrap()
    };
    assert!(!run().status.success());
    assert!(!output.exists());
    fs::write(&output, b"existing").unwrap();
    assert!(!run().status.success());
    assert_eq!(fs::read(&output).unwrap(), b"existing");
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 3);
}
