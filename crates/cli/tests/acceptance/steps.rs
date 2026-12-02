//! The step library. Given steps prepare the machine and the feed, When steps run `taco-installer`, Then steps
//! look at its output, at `state.json` and at the folders and system entries on this operating system.
//!
//! Inside quotes `\"` is a quote. Steps that name system entries check the entries of the platform they
//! run on: `.desktop` file, launcher and systemd unit on Linux; Start menu shortcut, `Run` key and `Uninstall`
//! key on Windows.

use cucumber::step::{Collection, Context};
use futures::future::LocalBoxFuture;
use regex::Regex;
use taco_installer_engine::testkit::{InstallerSpec, PackageSpec, TestKey};

use crate::world::{InstallerWorld, long_program, read};

type Run = for<'a> fn(&'a mut InstallerWorld, Context) -> LocalBoxFuture<'a, ()>;

struct Args(Vec<String>);

impl Args {
    fn of(ctx: &Context) -> Args {
        Args(ctx.matches.iter().skip(1).map(|(_, m)| m.replace("\\\"", "\"")).collect())
    }
}

impl std::ops::Index<usize> for Args {
    type Output = str;
    fn index(&self, i: usize) -> &str {
        &self.0[i]
    }
}

macro_rules! step {
    ($name:ident, |$w:ident, $a:ident| $body:block) => {
        fn $name<'a>($w: &'a mut InstallerWorld, ctx: Context) -> LocalBoxFuture<'a, ()> {
            Box::pin(async move {
                let $a = Args::of(&ctx);
                let _ = &$a;
                $body
            })
        }
    };
}

const Q: &str = r#""((?:[^"\\]|\\.)*)""#;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("{pattern}: {e}"))
}

fn last(w: &InstallerWorld) -> &crate::world::Output {
    w.last.as_ref().expect("a command was run before this step")
}

// ---- Given ----

step!(feed_with_editor, |w, a| {
    w.channel = a[0].to_string();
    w.spec = None;
    w.publish_editor(&a[1], 0);
});

step!(feed_also_offers, |w, a| {
    let mut p = PackageSpec::new(&a[0], &a[1]);
    if !a[2].is_empty() {
        p = p.depends(&[&a[2]]);
    }
    w.republish(None, |s| s.packages.push(p));
});

step!(clean_machine, |w, _a| {
    let _ = &w;
});

step!(feed_replaced_newer, |w, a| {
    let day = w.next_day();
    w.publish_editor(&a[0], day);
});

step!(feed_replaced_older, |w, a| {
    let day = w.earlier_day();
    w.publish_editor(&a[0], day);
});

step!(feed_other_key, |w, _a| {
    let other = TestKey::new(9);
    w.republish(Some(&other), |_| {});
});

step!(feed_expired, |w, _a| {
    let day = w.next_day();
    let published = w.published(day);
    w.republish(None, |s| {
        s.published = published;
        s.expires = "2020-01-01T00:00:00Z".into();
    });
});

step!(feed_wrong_checksum, |w, a| {
    let id = a[0].to_string();
    w.republish(None, |s| {
        let p = s.packages.iter_mut().find(|p| p.id == id).expect("the package is in the feed");
        p.wrong_sha256 = true;
    });
});

step!(settings_exist, |w, _a| {
    let dir = w.config_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("machine.toml"), "[lsp]\nrust = \"off\"\n").unwrap();
});

step!(tamper_file, |w, a| {
    let path = w.package_dir(&a[1], &a[2]).join(&a[0]);
    std::fs::write(&path, b"tampered").unwrap_or_else(|e| panic!("{}: {e}", path.display()));
});

step!(delete_file, |w, a| {
    let path = w.package_dir(&a[1], &a[2]).join(&a[0]);
    std::fs::remove_file(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
});

step!(delete_editor_shortcut, |w, _a| {
    let path = w.shortcut_dir().join(shortcut_file());
    std::fs::remove_file(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
});

step!(editor_running, |w, a| {
    w.start_editor(&a[0]);
});

step!(editor_closed, |w, _a| {
    w.stop_children();
});

// A feed with a node that keeps running: its autostart entry has a name of its own, so the test never touches
// the real `taco-node` of the machine.
step!(feed_with_running_node, |w, a| {
    let entry = format!(
        "taco-installer-test-{}-{}",
        std::process::id(),
        w.tmp.path().file_name().unwrap().to_string_lossy().replace('.', "")
    );
    let (bytes, args) = long_program();
    let file: &'static str = if cfg!(windows) { "taco-installer-test-node.exe" } else { "taco-installer-test-node" };
    // On Windows the entry name is the Run value and the image name is what is stopped, so it names the program too.
    let entry = if cfg!(windows) { "taco-installer-test-node".to_string() } else { entry };
    let mut p = PackageSpec::new("taco-node", &a[0]);
    p.files.push((file, bytes, true));
    p.entries = Some(serde_json::json!([{
        "kind": "autostart", "name": entry, "exe": file, "title": "Taco node (test)", "args": args,
    }]));
    w.node_entry = Some(entry);
    w.channel = "stable".into();
    w.spec = None;
    w.publish_editor("1.0.0", 0);
    w.republish(None, |s| {
        s.packages.retain(|x| x.id != "taco-node");
        s.packages.push(p);
    });
    w.activate = true;
    // The user's systemd reads units from the real home; the unit name above is unique to this scenario.
    w.real_home = !cfg!(windows);
});

step!(feed_replaced_running_node, |w, a| {
    let entry = w.node_entry.clone().expect("a running-node feed was published first");
    let (bytes, args) = long_program();
    let file: &'static str = if cfg!(windows) { "taco-installer-test-node.exe" } else { "taco-installer-test-node" };
    let mut p = PackageSpec::new("taco-node", &a[0]);
    p.files.push((file, bytes, true));
    p.entries = Some(serde_json::json!([{
        "kind": "autostart", "name": entry, "exe": file, "title": "Taco node (test)", "args": args,
    }]));
    let day = w.next_day();
    let published = w.published(day);
    w.republish(None, |s| {
        s.published = published;
        s.packages.retain(|x| x.id != "taco-node");
        s.packages.push(p);
    });
});

/// The program files the installer package would hold: the real command line program, and a window program that
/// is only a file (on Linux a script that records how it was started).
fn installer_files() -> Vec<(&'static str, Vec<u8>, bool)> {
    let cli = std::fs::read(InstallerWorld::installer_exe()).expect("the installer program can be read");
    let window: Vec<u8> = if cfg!(windows) {
        b"MZ fake window".to_vec()
    } else {
        b"#!/bin/sh\nprintf '%s\\n' \"$*\" > \"$TACO_TEST_MARKER\"\n".to_vec()
    };
    let (cli_name, window_name) = if cfg!(windows) {
        ("taco-installer.exe", "taco-installer-window.exe")
    } else {
        ("taco-installer", "taco-installer-window")
    };
    vec![(cli_name, cli, true), (window_name, window, true)]
}

step!(feed_with_installer, |w, a| {
    let spec = InstallerSpec::new(&a[0], installer_files());
    w.republish(None, |s| s.installer = Some(spec));
});

step!(marker_set, |w, _a| {
    let marker = w.tmp.path().join("window-started.txt");
    w.env.push(("TACO_TEST_MARKER".into(), marker.to_string_lossy().into_owned()));
});

// ---- When ----

step!(run_setup, |w, a| {
    let args: Vec<String> = a[0].split_whitespace().map(str::to_string).collect();
    w.run_exe(InstallerWorld::setup_exe(), &args);
});

step!(run_command, |w, a| {
    let args: Vec<String> = a[0].split_whitespace().map(str::to_string).collect();
    w.run(&args);
});

step!(run_installed, |w, a| {
    let args: Vec<String> = a[0].split_whitespace().map(str::to_string).collect();
    let name = if cfg!(windows) { "taco-installer.exe" } else { "taco-installer" };
    let dir = std::fs::read_dir(w.root().join("installer"))
        .expect("the installer package is installed")
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .expect("a version folder of the installer package");
    w.run_exe(dir.join(name), &args);
});

// ---- Then: the command ----

step!(succeeds, |w, _a| {
    let l = last(w);
    assert!(l.success, "the command failed.\nstdout:\n{}\nstderr:\n{}", l.stdout, l.stderr);
});

step!(fails, |w, _a| {
    let l = last(w);
    assert!(!l.success, "the command succeeded.\nstdout:\n{}\nstderr:\n{}", l.stdout, l.stderr);
});

step!(output_contains, |w, a| {
    let l = last(w);
    assert!(l.stdout.contains(&a[0]), "stdout lacks {:?}:\n{}\nstderr:\n{}", &a[0], l.stdout, l.stderr);
});

step!(output_lacks, |w, a| {
    let l = last(w);
    assert!(!l.stdout.contains(&a[0]), "stdout has {:?}:\n{}", &a[0], l.stdout);
});

step!(error_contains, |w, a| {
    let l = last(w);
    assert!(l.stderr.contains(&a[0]), "stderr lacks {:?}:\n{}\nstdout:\n{}", &a[0], l.stderr, l.stdout);
});

step!(node_runs, |w, a| {
    use taco_installer_engine::process::running_in;
    // The program may need a moment: the unit or the detached start returns before the process is listed.
    let dir = w.root().join("packages").join("taco-node");
    let mut found = Vec::new();
    for _ in 0..50 {
        found = running_in(&dir);
        if !found.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!found.is_empty(), "no program runs from {}", dir.display());
    if let Some(v) = a.0.first() {
        let want = format!("taco-node{}{v}", std::path::MAIN_SEPARATOR);
        assert!(
            found.iter().all(|r| r.exe.to_string_lossy().contains(&want)),
            "running: {found:?}, wanted version {v}"
        );
    }
});

step!(node_stopped, |w, _a| {
    use taco_installer_engine::process::running_in;
    let dir = w.root().join("packages").join("taco-node");
    let mut found = running_in(&dir);
    for _ in 0..50 {
        if found.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        found = running_in(&dir);
    }
    assert!(found.is_empty(), "still running: {found:?}");
});

#[cfg(not(windows))]
fn unit_state(w: &InstallerWorld) -> String {
    let name = w.node_entry.clone().expect("a running-node feed was published first");
    let out = std::process::Command::new("systemctl")
        .args(["--user", "is-active", &format!("{name}.service")])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

step!(unit_is, |w, a| {
    #[cfg(not(windows))]
    {
        let mut state = unit_state(w);
        for _ in 0..50 {
            if state == a[0] {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            state = unit_state(w);
        }
        assert_eq!(state, a[0], "systemctl --user is-active");
    }
    #[cfg(windows)]
    {
        let _ = (&w, &a);
        panic!("systemd units are Linux; tag the scenario @linux");
    }
});

step!(unit_file_is, |w, a| {
    #[cfg(not(windows))]
    {
        let name = w.node_entry.clone().expect("a running-node feed was published first");
        let path = std::path::PathBuf::from(std::env::var_os("HOME").unwrap())
            .join(".config/systemd/user")
            .join(format!("{name}.service"));
        assert_eq!(path.is_file(), &a[0] == "exists", "{}", path.display());
    }
    #[cfg(windows)]
    {
        let _ = (&w, &a);
        panic!("systemd units are Linux; tag the scenario @linux");
    }
});

step!(installer_pkg_at, |w, a| {
    let state = w.state();
    assert_eq!(state["installer"]["current"]["version"].as_str(), Some(&a[0]), "state.json: {state}");
    let name = if cfg!(windows) { "taco-installer.exe" } else { "taco-installer" };
    let exe = w.root().join("installer").join(&a[0]).join(name);
    assert!(exe.is_file(), "{} is missing", exe.display());
});

step!(root_removed, |w, _a| {
    // On Windows the program that runs lives in the folder, so a detached command removes it a few seconds later.
    let root = w.root();
    for _ in 0..40 {
        if !root.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    panic!("{} is still there", root.display());
});

step!(installer_pkg_absent, |w, _a| {
    assert!(w.state()["installer"].is_null(), "state.json: {}", w.state());
});

step!(installer_entries, |w, a| {
    let want = &a[0] == "exist";
    #[cfg(windows)]
    {
        let path = w.shortcut_dir().join("Taco Installer.lnk");
        assert_eq!(path.is_file(), want, "{}", path.display());
    }
    #[cfg(not(windows))]
    {
        let link = w.bin_dir().join("taco-installer");
        assert_eq!(std::fs::symlink_metadata(&link).is_ok(), want, "{}", link.display());
        let desktop = w.shortcut_dir().join("taco-installer.desktop");
        assert_eq!(desktop.is_file(), want, "{}", desktop.display());
    }
});

step!(window_started, |w, a| {
    let marker = w.tmp.path().join("window-started.txt");
    let mut text = String::new();
    for _ in 0..50 {
        text = read(&marker);
        if !text.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(text.contains(&a[0]), "the window program was started with {text:?}, wanted {:?}", &a[0]);
});

step!(window_not_started, |w, _a| {
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(read(&w.tmp.path().join("window-started.txt")).is_empty());
});

#[cfg(windows)]
fn user_path() -> String {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Environment")
        .and_then(|k| k.get_value::<String, _>("Path"))
        .unwrap_or_default()
}

step!(path_has_launchers, |w, a| {
    let want = &a[0] == "contains";
    #[cfg(windows)]
    {
        let bin = w.root().join("bin").to_string_lossy().to_lowercase();
        let has = user_path().split(';').any(|p| p.trim_end_matches('\\').to_lowercase() == bin);
        assert_eq!(has, want, "the user's Path is {}", user_path());
    }
    #[cfg(not(windows))]
    {
        let _ = (&w, want);
        panic!("the Path entry is Windows; tag the scenario @windows");
    }
});

step!(shim_exists, |w, a| {
    let path = w.root().join("bin").join(format!("{}.cmd", &a[0]));
    assert_eq!(path.is_file(), &a[1] == "exists", "{}", path.display());
});

step!(shim_runs, |w, a| {
    let path = w.root().join("bin").join(format!("{}.cmd", &a[0]));
    let text = read(&path);
    assert!(text.contains(&a[1]), "{} says:\n{text}", path.display());
});

// ---- Then: packages ----

fn installed_version(w: &InstallerWorld, id: &str) -> Option<String> {
    w.state()["packages"][id]["current"]["version"].as_str().map(str::to_string)
}

step!(installed_at, |w, a| {
    let have = installed_version(w, &a[0]);
    assert_eq!(have.as_deref(), Some(&a[1]), "state.json: {}", w.state());
    let dir = w.package_dir(&a[0], &a[1]);
    assert!(dir.is_dir(), "{} is missing", dir.display());
});

step!(not_installed, |w, a| {
    assert_eq!(installed_version(w, &a[0]), None, "state.json: {}", w.state());
});

step!(has_previous, |w, a| {
    let prev = w.state()["packages"][&a[0]]["previous"]["version"].as_str().map(str::to_string);
    assert_eq!(prev.as_deref(), Some(&a[1]), "state.json: {}", w.state());
});

step!(folder_exists, |w, a| {
    let want = &a[2] == "exists";
    assert_eq!(w.package_dir(&a[0], &a[1]).exists(), want, "{}", w.package_dir(&a[0], &a[1]).display());
});

step!(file_is, |w, a| {
    // `the file "x" of "id" "ver" is the original|changed|missing`
    let path = w.package_dir(&a[1], &a[2]).join(&a[0]);
    match &a[3] {
        "missing" => assert!(!path.exists(), "{} exists", path.display()),
        "changed" => assert_eq!(std::fs::read(&path).unwrap(), b"tampered"),
        _ => assert_ne!(std::fs::read(&path).unwrap_or_default(), b"tampered", "{}", path.display()),
    }
});

// ---- Then: system entries ----

fn shortcut_file() -> &'static str {
    if cfg!(windows) { "Taco.lnk" } else { "taco.desktop" }
}

step!(editor_shortcut, |w, a| {
    let path = w.shortcut_dir().join(shortcut_file());
    assert_eq!(path.is_file(), &a[0] == "exists", "{}", path.display());
});

/// The text of the registry value `name` under `key` in HKCU, or None.
#[cfg(windows)]
fn registry_text(key: &str, name: &str) -> Option<String> {
    let out = std::process::Command::new("reg").args(["query", &format!(r"HKCU\{key}"), "/v", name]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Taco";

step!(node_autostart, |w, a| {
    let want = &a[0] == "exists";
    #[cfg(windows)]
    {
        let _ = &w;
        assert_eq!(registry_text(RUN_KEY, "TacoNode").is_some(), want, "the Run key value TacoNode");
    }
    #[cfg(not(windows))]
    {
        let path = w.unit_dir().join("taco-node.service");
        assert_eq!(path.is_file(), want, "{}", path.display());
    }
});

step!(uninstall_entry, |w, a| {
    let _ = &w;
    let want = &a[0] == "exists";
    #[cfg(windows)]
    {
        let text = registry_text(UNINSTALL_KEY, "DisplayName");
        assert_eq!(text.is_some(), want, "the Uninstall key of Taco");
        if want {
            assert!(registry_text(UNINSTALL_KEY, "UninstallString").unwrap().contains("uninstall --all"));
            assert!(registry_text(UNINSTALL_KEY, "InstallLocation").unwrap().contains("root"));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = want;
        panic!("the uninstall entry exists on Windows only; tag the scenario @windows");
    }
});

step!(entries_point_to, |w, a| {
    // `the editor entries point to version "x"`
    let want = format!("taco-editor{}{}", std::path::MAIN_SEPARATOR, &a[0]);
    #[cfg(windows)]
    {
        let path = w.shortcut_dir().join("Taco.lnk");
        let script = format!("(New-Object -ComObject WScript.Shell).CreateShortcut('{}').TargetPath", path.display());
        let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).output().unwrap();
        let target = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(target.contains(&want), "the shortcut points to {target}");
        let _ = &w;
    }
    #[cfg(not(windows))]
    {
        let link = std::fs::read_link(w.bin_dir().join("taco")).expect("the launcher is a link");
        assert!(link.to_string_lossy().contains(&want), "the launcher points to {}", link.display());
        let desktop = read(&w.shortcut_dir().join("taco.desktop"));
        assert!(desktop.contains(&want), "the .desktop file says:\n{desktop}");
    }
});

step!(node_entry_points_to, |w, a| {
    let want = format!("taco-node{}{}", std::path::MAIN_SEPARATOR, &a[0]);
    #[cfg(windows)]
    {
        let text = registry_text(RUN_KEY, "TacoNode").expect("the Run key value");
        assert!(text.contains(&want), "the Run key says {text}");
        let _ = &w;
    }
    #[cfg(not(windows))]
    {
        let unit = read(&w.unit_dir().join("taco-node.service"));
        assert!(unit.contains(&want) && unit.contains("ExecStart="), "the unit says:\n{unit}");
    }
});

step!(launcher_prints, |w, a| {
    let launcher = w.bin_dir().join(&a[0]);
    let out = std::process::Command::new(&launcher).output().unwrap_or_else(|e| panic!("{}: {e}", launcher.display()));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), &a[1]);
});

step!(launcher_gone, |w, a| {
    assert!(std::fs::symlink_metadata(w.bin_dir().join(&a[0])).is_err(), "the launcher {} is still there", &a[0]);
});

step!(desktop_file_says, |w, a| {
    let text = read(&w.shortcut_dir().join("taco.desktop"));
    assert!(text.contains(&a[0]), "the .desktop file says:\n{text}");
});

step!(unit_file_says, |w, a| {
    let text = read(&w.unit_dir().join("taco-node.service"));
    assert!(text.contains(&a[0]), "the unit says:\n{text}");
});

// ---- Then: settings and the config file ----

step!(settings_file, |w, a| {
    let path = w.config_dir().join("machine.toml");
    assert_eq!(path.exists(), &a[0] == "still exists", "{}", path.display());
});

step!(root_is_gone, |w, _a| {
    assert!(!w.root().join("state.json").exists());
    assert!(!w.root().join("packages").exists());
});

step!(config_lists, |w, a| {
    // `the file "x" lists the workload|package "id"`
    let text = read(&w.work_dir().join(&a[0]));
    let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    let key = if &a[1] == "workload" { "workloads" } else { "packages" };
    let listed = json[key].as_array().is_some_and(|l| l.iter().any(|v| v.as_str() == Some(&a[2])));
    assert!(listed, "{key} of {} lacks {:?}: {text}", &a[0], &a[2]);
});

step!(config_lacks, |w, a| {
    let text = read(&w.work_dir().join(&a[0]));
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let listed = json["packages"].as_array().is_some_and(|l| l.iter().any(|v| v.as_str() == Some(&a[1])));
    assert!(!listed, "packages of {} has {:?}: {text}", &a[0], &a[1]);
});

pub fn collection() -> Collection<InstallerWorld> {
    let mut c = Collection::new();
    // Preparations are Given steps and also work after When or And, so they are registered for both.
    let actions: Vec<(String, Run)> = vec![
        (format!(r#"^a signed (stable|preview) feed with the editor workload at version {Q}$"#), feed_with_editor),
        (format!(r#"^the feed also offers {Q} at version {Q}(?: depending on {Q})?$"#), feed_also_offers),
        (format!(r#"^the feed is replaced by one at version {Q}$"#), feed_replaced_newer),
        (format!(r#"^the feed is replaced by an older one at version {Q}$"#), feed_replaced_older),
        (r#"^the feed is signed with another key$"#.into(), feed_other_key),
        (r#"^the feed has expired$"#.into(), feed_expired),
        (format!(r#"^the checksum of {Q} in the feed is wrong$"#), feed_wrong_checksum),
        (r#"^settings exist in the configuration folder$"#.into(), settings_exist),
        (format!(r#"^the file {Q} of {Q} {Q} is changed$"#), tamper_file),
        (format!(r#"^the file {Q} of {Q} {Q} is deleted$"#), delete_file),
        (format!(r#"^the editor of version {Q} is running$"#), editor_running),
        (r#"^the editor is closed$"#.into(), editor_closed),
        (format!(r#"^a signed stable feed with a node that keeps running at version {Q}$"#), feed_with_running_node),
        (format!(r#"^the feed is replaced by one with the node at version {Q}$"#), feed_replaced_running_node),
        (format!(r#"^the feed offers the installer at version {Q}$"#), feed_with_installer),
        (r#"^the window program records how it is started$"#.into(), marker_set),
        (r#"^the editor shortcut is deleted$"#.into(), delete_editor_shortcut),
        (r#"^a clean machine$"#.into(), clean_machine),
    ];
    for (pattern, run) in actions {
        c = c.given(None, re(&pattern), run).when(None, re(&pattern), run);
    }
    let setup_pattern = re(&format!(r#"^I run the bootstrapper with {Q}$"#));
    c = c.given(None, setup_pattern.clone(), run_setup as Run).when(None, setup_pattern, run_setup as Run);
    let installed_pattern = re(&format!(r#"^I run the installed installer with {Q}$"#));
    c = c.given(None, installed_pattern.clone(), run_installed as Run).when(
        None,
        installed_pattern,
        run_installed as Run,
    );
    let run_pattern = re(&format!(r#"^I run {Q}$"#));
    c = c.given(None, run_pattern.clone(), run_command as Run).when(None, run_pattern, run_command as Run);
    let thens: Vec<(String, Run)> = vec![
        (r#"^the command succeeds$"#.into(), succeeds),
        (r#"^the command fails$"#.into(), fails),
        (format!(r#"^the output contains {Q}$"#), output_contains),
        (format!(r#"^the output does not contain {Q}$"#), output_lacks),
        (format!(r#"^the error contains {Q}$"#), error_contains),
        (format!(r#"^the package {Q} is installed at version {Q}$"#), installed_at),
        (format!(r#"^the package {Q} is not installed$"#), not_installed),
        (format!(r#"^the package {Q} has the previous version {Q}$"#), has_previous),
        (format!(r#"^the folder of {Q} {Q} (exists|does not exist)$"#), folder_exists),
        (format!(r#"^the file {Q} of {Q} {Q} is (the original|changed|missing)$"#), file_is),
        (r#"^the editor shortcut (exists|does not exist)$"#.into(), editor_shortcut),
        (r#"^the node autostart entry (exists|does not exist)$"#.into(), node_autostart),
        (r#"^the uninstall entry (exists|does not exist)$"#.into(), uninstall_entry),
        (format!(r#"^the editor entries point to version {Q}$"#), entries_point_to),
        (format!(r#"^the node entries point to version {Q}$"#), node_entry_points_to),
        (format!(r#"^the launcher {Q} prints {Q}$"#), launcher_prints),
        (format!(r#"^the launcher {Q} is gone$"#), launcher_gone),
        (format!(r#"^the desktop file says {Q}$"#), desktop_file_says),
        (format!(r#"^the unit file says {Q}$"#), unit_file_says),
        (r#"^the settings file (still exists|is gone)$"#.into(), settings_file),
        (r#"^the install folder holds no packages and no state$"#.into(), root_is_gone),
        (r#"^the node runs from the installed version$"#.into(), node_runs),
        (format!(r#"^the node runs from version {Q}$"#), node_runs),
        (r#"^the node does not run$"#.into(), node_stopped),
        (r#"^the node unit is (active|inactive)$"#.into(), unit_is),
        (r#"^the node unit file (exists|does not exist)$"#.into(), unit_file_is),
        (format!(r#"^the installer package is installed at version {Q}$"#), installer_pkg_at),
        (r#"^the installer package is not installed$"#.into(), installer_pkg_absent),
        (r#"^the install folder is removed within a few seconds$"#.into(), root_removed),
        (r#"^the installer entries (exist|do not exist)$"#.into(), installer_entries),
        (format!(r#"^the window program was started with {Q}$"#), window_started),
        (r#"^the window program was not started$"#.into(), window_not_started),
        (r#"^the user's Path (contains|does not contain) the launcher folder$"#.into(), path_has_launchers),
        (format!(r#"^the command shim {Q} (exists|does not exist)$"#), shim_exists),
        (format!(r#"^the command shim {Q} calls {Q}$"#), shim_runs),
        (format!(r#"^the file {Q} lists the (workload|package) {Q}$"#), config_lists),
        (format!(r#"^the file {Q} does not list the package {Q}$"#), config_lacks),
    ];
    for (pattern, run) in thens {
        c = c.then(None, re(&pattern), run);
    }
    c
}
