//! Embeds the installer icon (`assets/taco-installer.ico`) in the programs of this crate on Windows.

#[path = "../../assets/icon_res.rs"]
mod icon_res;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    icon_res::embed_icon();
}
