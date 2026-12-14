//! Build script:
//! - compiles voidtools' Everything SDK (MIT, vendored in `vendor/everything-sdk`) into a static
//!   library that `src/everything.rs` links against;
//! - writes the version, product name and icon into the exe's file properties. The version
//!   comes from Cargo.toml, the only place it is written.

fn main() {
    println!("cargo:rerun-if-changed=vendor/everything-sdk");
    cc::Build::new().file("vendor/everything-sdk/src/Everything.c").compile("everything-sdk");

    println!("cargo:rerun-if-changed=assets/kitje.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/kitje.ico")
            .set("ProductName", "kitje")
            .set("FileDescription", "kitje")
            .set("CompanyName", "Seanwanq")
            .set("LegalCopyright", "Copyright (C) Seanwanq. GPL-3.0-or-later.")
            .set("OriginalFilename", "kitje.exe");
        if let Err(e) = res.compile() {
            panic!("could not write the exe's resources: {e}");
        }
    }
}