//! The Rust workload: rust-analyzer is installed, rustup and cargo are not. This only looks for them and says
//! how to get them when they are missing.

use std::path::{Path, PathBuf};

pub const RUSTUP_URL: &str = "https://rustup.rs";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Toolchain {
    pub cargo: bool,
    pub rustup: bool,
}

fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The folders searched: the `PATH`, and the `bin` of `CARGO_HOME` (or `~/.cargo`), where rustup puts its
/// programs and where a terminal that was opened before the installation does not look yet.
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let home = env_path("CARGO_HOME")
        .or_else(|| env_path(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|h| h.join(".cargo")));
    dirs.extend(home.map(|h| h.join("bin")));
    dirs
}

fn found(dirs: &[PathBuf], name: &str) -> bool {
    let file = exe(name);
    dirs.iter().any(|d| Path::new(d).join(&file).is_file())
}

pub fn detect() -> Toolchain {
    let dirs = search_dirs();
    Toolchain { cargo: found(&dirs, "cargo"), rustup: found(&dirs, "rustup") }
}

/// What to tell the person after rust-analyzer is installed; `None` when there is a toolchain.
pub fn advice(t: Toolchain) -> Option<String> {
    match (t.cargo, t.rustup) {
        (true, _) => None,
        (false, true) => Some(
            "cargo was not found, but rustup is: run `rustup default stable` to install a toolchain. rust-analyzer \
             needs one to analyse Rust projects."
                .into(),
        ),
        (false, false) => Some(format!(
            "cargo was not found. rust-analyzer is installed, but it needs a Rust toolchain to analyse projects, and \
             the installer does not install one. Get rustup from {RUSTUP_URL} (Windows: `winget install \
             Rustlang.Rustup`), then open a new terminal."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advice_depends_on_what_is_there() {
        assert!(advice(Toolchain { cargo: true, rustup: false }).is_none());
        assert!(advice(Toolchain { cargo: false, rustup: true }).unwrap().contains("rustup default stable"));
        assert!(advice(Toolchain { cargo: false, rustup: false }).unwrap().contains("https://rustup.rs"));
    }
}
