//! Build script: compiles voidtools' Everything SDK (MIT, vendored in `vendor/everything-sdk`)
//! into a static library that `src/everything.rs` links against.

fn main() {
    println!("cargo:rerun-if-changed=vendor/everything-sdk");
    cc::Build::new().file("vendor/everything-sdk/src/Everything.c").compile("everything-sdk");
}
