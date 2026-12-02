//! Windows gives the main thread 1 MB of stack, and the window's layout and paint recurse through the element
//! tree, deeply in a debug build. The programs and the acceptance tests of this crate ask the linker for 8 MB, as
//! Linux gives by default.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        for kind in ["bins", "tests"] {
            println!("cargo:rustc-link-arg-{kind}=/STACK:8388608");
        }
    }
}
