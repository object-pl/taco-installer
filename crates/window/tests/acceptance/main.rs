//! Acceptance tests of the installer window: Gherkin features tagged `@window` in `tests/features/`, run against the
//! window without a GPU or a screen. The steps press buttons, tick switches and type through the accessibility
//! tree, the way the acceptance tests of Taco drive the editor, and read the tree, `state.json` and the saved
//! settings.
//!
//! `cargo test -p taco-installer-window --test acceptance` runs them. Scenarios tagged `@screenshots` run only when
//! `TACO_SCREENSHOTS` names a folder, and write a PNG of each screen there; that needs a GPU (WARP on the Windows
//! VM). The folders of a scenario are in a temporary folder; on Windows the registry entries are real (HKCU) and
//! are removed again when the scenario ends.

mod steps;
mod world;

use std::path::PathBuf;

use cucumber::{Cucumber, gherkin};

fn features_dir() -> PathBuf {
    std::env::var_os("TACO_FEATURES").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("features")
    })
}

fn runs_here(feature: &gherkin::Feature, rule: Option<&gherkin::Rule>, scenario: &gherkin::Scenario) -> bool {
    let mut tags = feature.tags.clone();
    if let Some(r) = rule {
        tags.extend(r.tags.iter().cloned());
    }
    tags.extend(scenario.tags.iter().cloned());
    let has = |t: &str| tags.iter().any(|x| x == t);
    let here = if cfg!(windows) { "windows" } else { "linux" };
    let other = if cfg!(windows) { "linux" } else { "windows" };
    has("window")
        && !has("pending")
        && !has(other)
        && (!has("windows") && !has("linux") || has(here))
        && (!has("screenshots") || world::screenshot_dir().is_some())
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
    // One machine for the whole run: the settings and the system entries go below this folder. The variables are set
    // before any thread starts.
    let home = tempfile::tempdir().expect("a temporary folder").keep();
    // SAFETY: nothing else runs yet, so no thread reads the environment while it is changed.
    unsafe {
        std::env::set_var("TACO_CONFIG_DIR", home.join("config"));
        std::env::set_var("TACO_INSTALLER_NO_OPEN", "1");
        std::env::set_var("FAKE_ADB_DIR", home.join("fake-adb"));
        if cfg!(windows) {
            std::env::set_var("LOCALAPPDATA", home.join("local"));
            std::env::set_var("APPDATA", home.join("roaming"));
        } else {
            std::env::set_var("HOME", &home);
            std::env::remove_var("XDG_DATA_HOME");
            std::env::remove_var("XDG_CONFIG_HOME");
        }
    }
    let cucumber = Cucumber::new().steps(steps::collection()).max_concurrent_scenarios(1).fail_on_skipped();
    futures::executor::block_on(cucumber.filter_run_and_exit(features_dir(), runs_here));
}
