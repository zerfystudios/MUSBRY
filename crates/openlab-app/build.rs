fn main() {
    println!("cargo:rerun-if-changed=../../assets/brand/openlab.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("../../assets/brand/openlab.ico")
            .set("ProductName", "OpenLab")
            .set("FileDescription", "OpenLab recording studio")
            .compile()
            .expect("Compile OpenLab Windows icon with the Windows SDK");
    }
}
