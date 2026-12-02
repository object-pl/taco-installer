//! Acceptance tests of the Taco Installer: Gherkin features in `tests/features/` run against the real
//! `taco-installer` binary, a feed signed with a test key and a local HTTP server.
//!
//! `cargo test -p taco-installer --test acceptance` runs them. Extra arguments after `--` are cucumber's
//! (`--name`, `--tags`). A scenario tagged `@linux` or `@windows` runs on that system only. The folders of a
//! scenario are in a temporary folder; on Windows the registry entries are real (HKCU) and are removed again
//! when the scenario ends.

mod steps;
mod world;

use std::path::PathBuf;

use cucumber::{Cucumber, gherkin};

/// The features folder: `TACO_FEATURES`, or `tests/features` of the repository.
fn features_dir() -> PathBuf {
    std::env::var_os("TACO_FEATURES").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("features")
    })
}

fn systemd_user_available() -> bool {
    !cfg!(windows)
        && std::process::Command::new("systemctl")
            .args(["--user", "show-environment"])
            .output()
            .is_ok_and(|o| o.status.success())
}

fn runs_here(feature: &gherkin::Feature, rule: Option<&gherkin::Rule>, scenario: &gherkin::Scenario) -> bool {
    let mut tags = feature.tags.clone();
    if let Some(r) = rule {
        tags.extend(r.tags.iter().cloned());
    }
    tags.extend(scenario.tags.iter().cloned());
    // Scenarios that need the user's systemd (activation on Linux) are left out where there is none, as on CI.
    if tags.iter().any(|t| t == "systemd") && !systemd_user_available() {
        return false;
    }
    let here = if cfg!(windows) { "windows" } else { "linux" };
    let other = if cfg!(windows) { "linux" } else { "windows" };
    !tags.iter().any(|t| t == other || t == "pending" || t == "window")
        && (!tags.iter().any(|t| t == "windows" || t == "linux") || tags.iter().any(|t| t == here))
}

fn main() {
    // A copy of this program started with this argument is the stand-in for a program that keeps running (the
    // editor, the node). `sleep` would do on most systems, but a multi-call `coreutils` copied under another name
    // does not run.
    if std::env::args().nth(1).as_deref() == Some("--taco-test-hold") {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    let cucumber = Cucumber::new().steps(steps::collection()).max_concurrent_scenarios(1).fail_on_skipped();
    futures::executor::block_on(cucumber.filter_run_and_exit(features_dir(), runs_here));
}
