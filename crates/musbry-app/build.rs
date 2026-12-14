fn main() {
    println!("cargo:rerun-if-changed=../../assets/brand/musbry.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("../../assets/brand/musbry.ico")
            .set("ProductName", "MUSBRY")
            .set("FileDescription", "MUSBRY recording studio")
            .set("OriginalFilename", "musbry.exe")
            .compile()
            .expect("Compile MUSBRY Windows icon with the Windows SDK");
    }
}
