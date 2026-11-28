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
