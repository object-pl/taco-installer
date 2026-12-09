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
    let (bytes, args) = long_program();
    let file: &'static str = if cfg!(windows) { "taco-installer-test-node.exe" } else { "taco-installer-test-node" };
    // The entry name is the Run value (Windows) or the autostart file (Linux); the program is what is stopped.
    let entry = "taco-installer-test-node".to_string();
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

/// Where a running node can be found: the version folders of the package and, on Windows, the stable folder
/// that the autostart program is started from.
fn node_dirs(w: &InstallerWorld) -> Vec<std::path::PathBuf> {
    let mut dirs = vec![w.root().join("packages").join("taco-node")];
    if cfg!(windows) {
        dirs.push(w.root().join("stable"));
    }
    dirs
}

fn node_processes(w: &InstallerWorld) -> Vec<taco_installer_engine::process::Running> {
    node_dirs(w).iter().flat_map(|d| taco_installer_engine::process::running_in(d)).collect()
}

step!(node_runs, |w, a| {
    // The program may need a moment: the detached start returns before the process is listed.
    let mut found = Vec::new();
    for _ in 0..50 {
        found = node_processes(w);
        if !found.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!found.is_empty(), "no program runs from {:?}", node_dirs(w));
    if let Some(v) = a.0.first() {
        let want = format!("taco-node{}{v}", std::path::MAIN_SEPARATOR);
        let from_version = |r: &taco_installer_engine::process::Running| {
            if r.exe.to_string_lossy().contains(&want) {
                return true;
            }
            // On Windows the program runs from the stable folder: it has to be the file of that version.
            let theirs = w.root().join("packages").join("taco-node").join(v).join(r.exe.file_name().unwrap());
            cfg!(windows)
                && r.exe.starts_with(w.root().join("stable"))
                && std::fs::read(&r.exe).ok() == std::fs::read(theirs).ok()
        };
        assert!(found.iter().all(from_version), "running: {found:?}, wanted version {v}");
    }
});

step!(node_stopped, |w, _a| {
    let mut found = node_processes(w);
    for _ in 0..50 {
        if found.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        found = node_processes(w);
    }
    assert!(found.is_empty(), "still running: {found:?}");
});

step!(node_autostart_file_is, |w, a| {
    #[cfg(not(windows))]
    {
        let name = w.node_entry.clone().expect("a running-node feed was published first");
        let path = w.autostart_dir().join(format!("{name}.desktop"));
        assert_eq!(path.is_file(), &a[0] == "exists", "{}", path.display());
    }
    #[cfg(windows)]
    {
        let _ = (&w, &a);
        panic!("autostart files are Linux; tag the scenario @linux");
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
    if cfg!(windows) { "Taco.lnk" } else { "pl.taco.editor.desktop" }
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
        let path = w.autostart_dir().join("taco-tray.desktop");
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

/// The shortcut of the editor, read or written with the shell's own `WScript.Shell`.
#[cfg(windows)]
fn shortcut_script(w: &InstallerWorld, body: &str) -> String {
    let path = w.shortcut_dir().join("Taco.lnk");
    let script = format!("$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{}'); {body}", path.display());
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

// The shortcut of an installer before this change: it starts in the program's folder.
step!(editor_shortcut_starts_in_program_folder, |w, _a| {
    #[cfg(windows)]
    {
        let target = shortcut_script(w, "$s.TargetPath");
        let dir = std::path::Path::new(&target).parent().unwrap().display().to_string();
        shortcut_script(w, &format!("$s.WorkingDirectory = '{dir}'; $s.Save()"));
        assert_eq!(shortcut_script(w, "$s.WorkingDirectory"), dir);
    }
    #[cfg(not(windows))]
    {
        let _ = w;
        panic!("a Start menu shortcut exists on Windows only; tag the scenario @windows");
    }
});

step!(editor_shortcut_starts_in_desktop, |w, _a| {
    #[cfg(windows)]
    {
        // The Desktop as the shell resolves it (OneDrive may have moved it), asked the other way round than the
        // installer asks it.
        let desktop = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "[Environment]::GetFolderPath('Desktop')"])
            .output()
            .unwrap();
        let desktop = String::from_utf8_lossy(&desktop.stdout).trim().to_string();
        assert!(!desktop.is_empty(), "the Desktop folder");
        assert_eq!(shortcut_script(w, "$s.WorkingDirectory"), desktop);
        assert_eq!(shortcut_script(w, "$s.Arguments"), "", "the Taco shortcut has no arguments");
    }
    #[cfg(not(windows))]
    {
        let _ = w;
        panic!("a Start menu shortcut exists on Windows only; tag the scenario @windows");
    }
});

step!(entries_point_to, |w, a| {
    // `the editor entries point to version "x"`
    let want = format!("taco-editor{}{}", std::path::MAIN_SEPARATOR, &a[0]);
    #[cfg(windows)]
    {
        // The shortcut points into the stable folder (the same path for every version), and the file there is
        // the one of this version.
        let target = shortcut_script(w, "$s.TargetPath");
        let stable = w.root().join("stable");
        assert!(
            target.to_lowercase().starts_with(&stable.to_string_lossy().to_lowercase()),
            "the shortcut does not point into {}: {target}",
            stable.display()
        );
        assert!(!target.contains(&want), "the shortcut still names the version folder: {target}");
        let program = std::path::PathBuf::from(&target);
        let theirs = w.package_dir("taco-editor", &a[0]).join(program.file_name().unwrap());
        assert_eq!(
            std::fs::read(&program).unwrap_or_else(|e| panic!("{}: {e}", program.display())),
            std::fs::read(&theirs).unwrap_or_else(|e| panic!("{}: {e}", theirs.display())),
            "the stable editor is not the file of version {}",
            &a[0]
        );
    }
    #[cfg(not(windows))]
    {
        let link = std::fs::read_link(w.bin_dir().join("taco")).expect("the launcher is a link");
        assert!(link.to_string_lossy().contains(&want), "the launcher points to {}", link.display());
        let desktop = read(&w.shortcut_dir().join("pl.taco.editor.desktop"));
        let stable = w.root().join("stable").join("taco");
        assert!(
            desktop.contains("Exec=") && desktop.contains(&*stable.to_string_lossy()),
            "the .desktop file does not point to {}:\n{desktop}",
            stable.display()
        );
        assert!(!desktop.contains(&want), "the .desktop file still names the version folder:\n{desktop}");
        let theirs = w.package_dir("taco-editor", &a[0]).join("taco");
        assert_eq!(
            std::fs::read(&stable).unwrap_or_else(|e| panic!("{}: {e}", stable.display())),
            std::fs::read(&theirs).unwrap_or_else(|e| panic!("{}: {e}", theirs.display())),
            "the stable editor is not the file of version {}",
            &a[0]
        );
    }
});

step!(node_entry_points_to, |w, a| {
    let want = format!("taco-node{}{}", std::path::MAIN_SEPARATOR, &a[0]);
    #[cfg(windows)]
    {
        // The Run value names a program in the stable folder, the same path for every version, and the file
        // there is the one of this version.
        let text = registry_text(RUN_KEY, "TacoNode").expect("the Run key value");
        let stable = w.root().join("stable");
        let lower = text.to_lowercase();
        let start = lower
            .find(&stable.to_string_lossy().to_lowercase())
            .unwrap_or_else(|| panic!("the Run key does not start the program from {}: {text}", stable.display()));
        let end = lower[start..].find(".exe").expect("the Run value names an .exe") + start + 4;
        let program = std::path::PathBuf::from(&text[start..end]);
        let theirs = w.root().join("packages").join("taco-node").join(&a[0]).join(program.file_name().unwrap());
        assert_eq!(
            std::fs::read(&program).unwrap_or_else(|e| panic!("{}: {e}", program.display())),
            std::fs::read(&theirs).unwrap_or_else(|e| panic!("{}: {e}", theirs.display())),
            "the stable program is not the file of version {}",
            &a[0]
        );
        assert!(!text.contains(&want), "the Run key still names the version folder: {text}");
    }
    #[cfg(not(windows))]
    {
        let unit = read(&w.autostart_dir().join("taco-tray.desktop"));
        assert!(unit.contains(&want) && unit.contains("Exec="), "the autostart file says:\n{unit}");
    }
});

step!(run_value_remembered, |w, _a| {
    #[cfg(windows)]
    {
        let text = registry_text(RUN_KEY, "TacoNode").expect("the Run key value");
        std::fs::write(w.tmp.path().join("run-value.txt"), text).unwrap();
    }
    #[cfg(not(windows))]
    {
        let _ = &w;
        panic!("the Run key is Windows; tag the scenario @windows");
    }
});

step!(run_value_unchanged, |w, _a| {
    #[cfg(windows)]
    {
        let before = std::fs::read_to_string(w.tmp.path().join("run-value.txt")).expect("the value was remembered");
        let now = registry_text(RUN_KEY, "TacoNode").expect("the Run key value");
        assert_eq!(now, before, "the program the node starts at login changed with the update");
    }
    #[cfg(not(windows))]
    {
        let _ = &w;
        panic!("the Run key is Windows; tag the scenario @windows");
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
    let text = read(&w.shortcut_dir().join("pl.taco.editor.desktop"));
    assert!(text.contains(&a[0]), "the .desktop file says:\n{text}");
});

step!(autostart_file_says, |w, a| {
    let text = read(&w.autostart_dir().join("taco-tray.desktop"));
    assert!(text.contains(&a[0]), "the autostart file says:\n{text}");
});

step!(desktop_file_gone, |w, _a| {
    let path = w.shortcut_dir().join("pl.taco.editor.desktop");
    assert!(!path.exists(), "{} is still there", path.display());
});

step!(node_service_is, |w, a| {
    w.node_service = a[0].to_string();
});

fn node_unit_path(w: &InstallerWorld) -> std::path::PathBuf {
    w.home().join(".config").join("systemd").join("user").join("taco-node.service")
}

step!(node_unit_exists, |w, a| {
    let path = node_unit_path(w);
    assert_eq!(path.is_file(), &a[0] == "exists", "{}", path.display());
});

step!(node_unit_says, |w, a| {
    let text = read(&node_unit_path(w));
    assert!(text.contains(&a[0]), "the unit says:\n{text}");
});

step!(tray_autostart_file_exists, |w, a| {
    let path = w.autostart_dir().join("taco-tray.desktop");
    assert_eq!(path.is_file(), &a[0] == "exists", "{}", path.display());
});

step!(autostart_file_gone, |w, _a| {
    let path = w.autostart_dir().join("taco-tray.desktop");
    assert!(!path.exists(), "{} is still there", path.display());
});

step!(icon_installed, |w, a| {
    let path = w.home().join(".local").join("share").join("icons").join(&a[0]);
    assert_eq!(path.is_file(), &a[1] == "installed", "{}", path.display());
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

step!(stable_folder_gone, |w, _a| {
    assert!(!w.root().join("stable").exists(), "{} is still there", w.root().join("stable").display());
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

// ---- Packages: rust-analyzer, the agents, the Android app ----

// An install left by an installer from before 2026-12-03: agent-kilo with the node-runtime it needed (a dependency),
// the Kilo entry in both settings files (appended to what the scenario put there), `kilo.json`, and state.json.
// The feed of the scenario does not list either package.
step!(older_install_with_kilo, |w, a| {
    use std::collections::BTreeMap;
    use taco_installer_engine::feed::{Entry, EntryKind};
    use taco_installer_engine::state::{Applied, Installed, State, Version};

    let (kilo_version, node_version) = (a[0].to_string(), a[1].to_string());
    let node_dir = w.package_dir("node-runtime", &node_version);
    let kilo_dir = w.package_dir("agent-kilo", &kilo_version);
    let node = node_dir.join(if cfg!(windows) { "node.exe" } else { "node" });
    let script = kilo_dir.join("node_modules").join("@kilocode").join("cli").join("bin").join("kilo");
    write_text(&node, "node");
    write_text(&script, "kilo");
    let kilo_json = w.config_dir().join("agents").join("kilo").join("kilo.json");
    write_text(&kilo_json, "{}");

    let slash = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
    let entry = format!(
        "\n[agents.kinds.kilo]\nprogram = \"{}\"\nargs = [\"{}\", \"acp\"]\n\n[agents.kinds.kilo.env]\nKILO_CONFIG = \"{}\"\n",
        slash(&node),
        slash(&script),
        slash(&kilo_json)
    );
    let mut applied =
        vec![Applied { kind: "file".into(), location: kilo_json.to_string_lossy().into_owned(), unit: None }];
    for file in [node_settings(w), editor_settings(w)] {
        let mut text = read(&file);
        text.push_str(&entry);
        write_text(&file, &text);
        applied.push(Applied {
            kind: "toml".into(),
            location: format!("{}|agents.kinds.kilo", file.display()),
            unit: None,
        });
    }

    let version = |version: &str, depends: Vec<String>, entries: Vec<Entry>, applied: Vec<Applied>| Version {
        version: version.into(),
        title: String::new(),
        depends,
        url: "https://example.com/gone.tar.zst".into(),
        sha256: "0".repeat(64),
        size: 1,
        archive: None,
        files: BTreeMap::new(),
        entries,
        applied,
        notes: None,
    };
    let kilo_entry = Entry {
        kind: EntryKind::Agent,
        name: "kilo".into(),
        exe: "node_modules/@kilocode/cli/bin/kilo".into(),
        title: None,
        args: vec!["acp".into()],
        when_exists: None,
        direct: false,
        wm_class: None,
        mime: vec![],
    };
    let mut state = State { format: 1, ..Default::default() };
    state.packages.insert(
        "agent-kilo".into(),
        Installed {
            current: version(&kilo_version, vec!["node-runtime".into()], vec![kilo_entry], applied),
            previous: None,
            explicit: true,
        },
    );
    state.packages.insert(
        "node-runtime".into(),
        Installed {
            current: version(&node_version, Vec::new(), Vec::new(), Vec::new()),
            previous: None,
            explicit: false,
        },
    );
    std::fs::create_dir_all(w.root()).unwrap();
    state.save(&w.root().join("state.json")).unwrap();
});

// Taco's agent: one program that needs no runtime, added to the agents workload.
step!(feed_offers_taco_agent, |w, a| {
    let version = a[0].to_string();
    w.republish(None, |s| {
        s.packages.retain(|p| p.id != "taco-agent");
        s.packages.push(PackageSpec::taco_agent(&version));
        match s.workloads.iter_mut().find(|(id, _)| id == "agents") {
            Some((_, packages)) => packages.push("taco-agent".into()),
            None => s.workloads.push(("agents".into(), vec!["taco-agent".into()])),
        }
    });
});

step!(feed_offers_rust, |w, a| {
    let p = PackageSpec::rust_analyzer(&a[0]);
    w.republish(None, |s| {
        s.packages.retain(|p| p.id != "rust-analyzer");
        s.packages.push(p);
        s.workloads.retain(|(id, _)| id != "rust");
        s.workloads.push(("rust".into(), vec!["rust-analyzer".into()]));
    });
});

step!(feed_offers_android, |w, a| {
    let p = PackageSpec::android(&a[0], &a[1]);
    w.republish(None, |s| {
        s.packages.retain(|p| p.id != "taco-android");
        s.packages.push(p);
    });
});

fn write_text(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text.replace("\\n", "\n")).unwrap();
}

fn node_settings(w: &InstallerWorld) -> std::path::PathBuf {
    w.config_dir().join("node").join("machine.toml")
}

fn editor_settings(w: &InstallerWorld) -> std::path::PathBuf {
    w.config_dir().join("machine.toml")
}

step!(node_settings_hold, |w, a| {
    write_text(&node_settings(w), &a[0]);
});

step!(editor_settings_hold, |w, a| {
    write_text(&editor_settings(w), &a[0]);
});

// A machine with no Rust toolchain: an empty PATH and an empty CARGO_HOME.
step!(no_rust_toolchain, |w, _a| {
    let empty = w.tmp.path().join("empty-path");
    let cargo_home = w.tmp.path().join("cargo-home");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::create_dir_all(&cargo_home).unwrap();
    w.env.push(("PATH".into(), empty.to_string_lossy().into_owned()));
    w.env.push(("CARGO_HOME".into(), cargo_home.to_string_lossy().into_owned()));
});

step!(rust_toolchain, |w, _a| {
    let bin = w.tmp.path().join("cargo-home").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for name in ["cargo", "rustup"] {
        std::fs::write(bin.join(if cfg!(windows) { format!("{name}.exe") } else { name.into() }), b"x").unwrap();
    }
    let empty = w.tmp.path().join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    w.env.push(("PATH".into(), empty.to_string_lossy().into_owned()));
    w.env.push(("CARGO_HOME".into(), w.tmp.path().join("cargo-home").to_string_lossy().into_owned()));
});

/// The stand-in adb of `crates/cli/examples/fake_adb.rs`.
fn fake_adb_exe() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("TACO_FAKE_ADB") {
        return p.into();
    }
    let name = if cfg!(windows) { "fake_adb.exe" } else { "fake_adb" };
    let profile = InstallerWorld::installer_exe().parent().expect("the installer is in target/<profile>").to_path_buf();
    let path = profile.join("examples").join(name);
    if !path.is_file() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut build = std::process::Command::new(cargo);
        build.args(["build", "-p", "taco-installer", "--example", "fake_adb"]);
        if !cfg!(debug_assertions) {
            build.arg("--release");
        }
        let status = build.status().expect("cargo runs");
        assert!(status.success(), "cargo build --example fake_adb failed");
    }
    path
}

fn fake_adb_dir(w: &InstallerWorld) -> std::path::PathBuf {
    w.tmp.path().join("fake-adb")
}

step!(fake_adb_with_device, |w, a| {
    let dir = fake_adb_dir(w);
    std::fs::create_dir_all(&dir).unwrap();
    let mut devices = read(&dir.join("devices.txt"));
    devices.push_str(&format!("{} {} {}\n", &a[0], &a[1], &a[2]));
    std::fs::write(dir.join("devices.txt"), devices).unwrap();
    w.env.retain(|(k, _)| k != "TACO_ADB" && k != "FAKE_ADB_DIR");
    w.env.push(("TACO_ADB".into(), fake_adb_exe().to_string_lossy().into_owned()));
    w.env.push(("FAKE_ADB_DIR".into(), dir.to_string_lossy().into_owned()));
});

step!(device_has_app, |w, a| {
    let dir = fake_adb_dir(w);
    std::fs::write(dir.join(format!("{}.app", &a[0])), format!("signer={} version={}", &a[2], &a[1])).unwrap();
});

// No adb anywhere: not in TACO_ADB, not on the PATH, not in an SDK folder.
step!(no_adb, |w, _a| {
    let empty = w.tmp.path().join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    w.env.retain(|(k, _)| k != "TACO_ADB");
    w.env.push(("PATH".into(), empty.to_string_lossy().into_owned()));
    w.env.push(("ANDROID_HOME".into(), empty.to_string_lossy().into_owned()));
    w.env.push(("ANDROID_SDK_ROOT".into(), empty.to_string_lossy().into_owned()));
});

fn parse_toml(path: &std::path::Path) -> toml_edit::DocumentMut {
    let text = read(path);
    text.parse().unwrap_or_else(|e| panic!("{} is not TOML ({e}):\n{text}", path.display()))
}

fn kind_of<'a>(doc: &'a toml_edit::DocumentMut, name: &str) -> Option<&'a toml_edit::Item> {
    doc.get("agents")?.get("kinds")?.get(name)
}

fn settings_path(w: &InstallerWorld, which: &str) -> std::path::PathBuf {
    if which == "node" { node_settings(w) } else { editor_settings(w) }
}

step!(settings_have_taco_kind, |w, a| {
    let path = settings_path(w, &a[0]);
    let doc = parse_toml(&path);
    let Some(kind) = kind_of(&doc, "taco") else {
        panic!(
            "no [agents.kinds.taco] in {}:
{}",
            path.display(),
            read(&path)
        );
    };
    let program = kind["program"].as_str().unwrap_or("");
    let exe = if cfg!(windows) { "taco-agent.exe" } else { "taco-agent" };
    assert!(program.ends_with(exe) && program.contains("taco-agent"), "program is {program:?}");
    assert!(std::path::Path::new(program).is_file(), "{program} does not exist");
    let args: Vec<&str> = kind["args"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
    assert_eq!(args.join(" "), a[1], "the arguments of the entry");
});

step!(settings_lack_kind, |w, a| {
    let path = settings_path(w, &a[0]);
    let doc = parse_toml(&path);
    assert!(kind_of(&doc, &a[1]).is_none(), "{} still has {}:\n{}", path.display(), &a[1], read(&path));
});

step!(settings_contain, |w, a| {
    let path = settings_path(w, &a[0]);
    let text = read(&path);
    assert!(text.contains(&a[1]), "{} lacks {:?}:\n{text}", path.display(), &a[1]);
});

step!(settings_file_exists, |w, a| {
    let path = settings_path(w, &a[0]);
    assert_eq!(path.exists(), &a[1] == "exists", "{}", path.display());
});

fn env_value(w: &InstallerWorld, which: &str, kind: &str, var: &str) -> Option<String> {
    let doc = parse_toml(&settings_path(w, which));
    kind_of(&doc, kind)?.get("env")?.get(var)?.as_str().map(str::to_string)
}

step!(kind_has_env, |w, a| {
    assert!(env_value(w, &a[0], &a[1], &a[2]).is_some(), "no variable {} in the entry {}", &a[2], &a[1]);
});

step!(kind_lacks_env, |w, a| {
    assert!(env_value(w, &a[0], &a[1], &a[2]).is_none(), "variable {} is in the entry {}", &a[2], &a[1]);
});

step!(kilo_config_gone, |w, _a| {
    assert!(!w.config_dir().join("agents").join("kilo").join("kilo.json").exists());
});

// The key text is in the machine settings and in no other file of the machine, nor in the output.
step!(key_stored_only_in_settings, |w, a| {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push(p);
                }
            }
        }
    }
    let mut files = vec![w.root().join("state.json")];
    walk(&w.config_dir(), &mut files);
    let holders: Vec<_> = files.iter().filter(|p| read(p).contains(&a[0])).collect();
    let allowed = [node_settings(w), editor_settings(w)];
    assert!(
        !holders.is_empty() && holders.iter().all(|p| allowed.contains(p)),
        "the key is in: {holders:?} (allowed: {allowed:?})"
    );
    let l = last(w);
    assert!(!l.stdout.contains(&a[0]) && !l.stderr.contains(&a[0]), "the key appears in the output");
});

step!(rust_launcher, |w, a| {
    let path =
        if cfg!(windows) { w.root().join("bin").join("rust-analyzer.exe") } else { w.bin_dir().join("rust-analyzer") };
    let exists = std::fs::symlink_metadata(&path).is_ok();
    assert_eq!(exists, &a[0] == "exists", "{}", path.display());
});

step!(device_has_version, |w, a| {
    let text = read(&fake_adb_dir(w).join(format!("{}.app", &a[0])));
    assert!(text.contains(&format!("version={}", &a[1])), "the app on {} says {text:?}", &a[0]);
});

step!(device_has_signer, |w, a| {
    let text = read(&fake_adb_dir(w).join(format!("{}.app", &a[0])));
    assert!(text.contains(&format!("signer={}", &a[1])), "the app on {} says {text:?}", &a[0]);
});

step!(device_has_no_app, |w, a| {
    assert!(!fake_adb_dir(w).join(format!("{}.app", &a[0])).exists(), "the app is on {}", &a[0]);
});

// Every command that adb was given about packages names the Taco app and nothing else.
step!(only_taco_app_touched, |w, _a| {
    let log = read(&fake_adb_dir(w).join("log.txt"));
    for line in log.lines().filter(|l| l.contains("uninstall") || l.contains(" pm ") || l.contains("dumpsys")) {
        assert!(line.ends_with(" pl.taco.editor"), "adb was asked: {line}");
    }
    assert!(!log.contains("clear"), "adb was asked to clear data");
});

step!(env_is_set, |w, a| {
    w.env.retain(|(k, _)| k != &a[0]);
    w.env.push((a[0].to_string(), a[1].to_string()));
});

step!(error_lacks, |w, a| {
    let l = last(w);
    assert!(!l.stderr.contains(&a[0]), "stderr has {:?}:\n{}", &a[0], l.stderr);
});

step!(adb_not_asked_to_uninstall, |w, _a| {
    let log = read(&fake_adb_dir(w).join("log.txt"));
    assert!(!log.contains("uninstall"), "adb was asked to uninstall:\n{log}");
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
        (r#"^the editor shortcut starts in the program's folder$"#.into(), editor_shortcut_starts_in_program_folder),
        (format!(r#"^the file {Q} of {Q} {Q} is changed$"#), tamper_file),
        (format!(r#"^the file {Q} of {Q} {Q} is deleted$"#), delete_file),
        (format!(r#"^the editor of version {Q} is running$"#), editor_running),
        (r#"^the editor is closed$"#.into(), editor_closed),
        (format!(r#"^a signed stable feed with a node that keeps running at version {Q}$"#), feed_with_running_node),
        (format!(r#"^the feed is replaced by one with the node at version {Q}$"#), feed_replaced_running_node),
        (format!(r#"^the feed offers the installer at version {Q}$"#), feed_with_installer),
        (r#"^the window program records how it is started$"#.into(), marker_set),
        (r#"^the editor shortcut is deleted$"#.into(), delete_editor_shortcut),
        (r#"^the Run value of the node is remembered$"#.into(), run_value_remembered),
        (r#"^a clean machine$"#.into(), clean_machine),
        (
            format!(r#"^an older installer left agent-kilo at version {Q} and node-runtime at version {Q} installed$"#),
            older_install_with_kilo,
        ),
        (format!(r#"^the feed also offers the Taco agent at version {Q}$"#), feed_offers_taco_agent),
        (format!(r#"^the feed also offers the rust workload at version {Q}$"#), feed_offers_rust),
        (format!(r#"^the feed also offers the Android app at version {Q} signed by {Q}$"#), feed_offers_android),
        (format!(r#"^the settings of the node hold {Q}$"#), node_settings_hold),
        (format!(r#"^the settings of the editor hold {Q}$"#), editor_settings_hold),
        (r#"^no Rust toolchain is installed$"#.into(), no_rust_toolchain),
        (r#"^a Rust toolchain is installed$"#.into(), rust_toolchain),
        (format!(r#"^a fake adb sees the device {Q} in the state {Q} named {Q}$"#), fake_adb_with_device),
        (format!(r#"^the device {Q} has the app {Q} signed by {Q}$"#), device_has_app),
        (r#"^adb is not installed$"#.into(), no_adb),
        (format!(r#"^the environment variable {Q} is set to {Q}$"#), env_is_set),
        (format!(r#"^the node service is {Q}$"#), node_service_is),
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
        (
            r#"^the editor shortcut starts in the Desktop folder with no arguments$"#.into(),
            editor_shortcut_starts_in_desktop,
        ),
        (r#"^the node autostart entry (exists|does not exist)$"#.into(), node_autostart),
        (r#"^the uninstall entry (exists|does not exist)$"#.into(), uninstall_entry),
        (format!(r#"^the editor entries point to version {Q}$"#), entries_point_to),
        (format!(r#"^the node entries point to version {Q}$"#), node_entry_points_to),
        (r#"^the Run value of the node is unchanged$"#.into(), run_value_unchanged),
        (r#"^the stable folder is gone$"#.into(), stable_folder_gone),
        (format!(r#"^the launcher {Q} prints {Q}$"#), launcher_prints),
        (format!(r#"^the launcher {Q} is gone$"#), launcher_gone),
        (format!(r#"^the desktop file says {Q}$"#), desktop_file_says),
        (format!(r#"^the autostart file says {Q}$"#), autostart_file_says),
        (r#"^the desktop file is gone$"#.into(), desktop_file_gone),
        (r#"^the autostart file is gone$"#.into(), autostart_file_gone),
        (r#"^the node unit (exists|does not exist)$"#.into(), node_unit_exists),
        (format!(r#"^the node unit says {Q}$"#), node_unit_says),
        (r#"^the tray autostart file (exists|does not exist)$"#.into(), tray_autostart_file_exists),
        (format!(r#"^the icon {Q} is (installed|not installed)$"#), icon_installed),
        (r#"^the settings file (still exists|is gone)$"#.into(), settings_file),
        (r#"^the install folder holds no packages and no state$"#.into(), root_is_gone),
        (r#"^the node runs from the installed version$"#.into(), node_runs),
        (format!(r#"^the node runs from version {Q}$"#), node_runs),
        (r#"^the node does not run$"#.into(), node_stopped),
        (r#"^the node autostart file (exists|does not exist)$"#.into(), node_autostart_file_is),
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
        (
            format!(r#"^the (node|editor) settings have the Taco agent kind with the arguments {Q}$"#),
            settings_have_taco_kind,
        ),
        (format!(r#"^the (node|editor) settings do not have the agent kind {Q}$"#), settings_lack_kind),
        (format!(r#"^the (node|editor) settings contain {Q}$"#), settings_contain),
        (r#"^the (node|editor) settings file (exists|does not exist)$"#.into(), settings_file_exists),
        (format!(r#"^in the (node|editor) settings the agent kind {Q} has the variable {Q}$"#), kind_has_env),
        (
            format!(r#"^in the (node|editor) settings the agent kind {Q} does not have the variable {Q}$"#),
            kind_lacks_env,
        ),
        (r#"^the Kilo configuration is gone$"#.into(), kilo_config_gone),
        (format!(r#"^the key {Q} is stored only in the machine settings$"#), key_stored_only_in_settings),
        (r#"^the rust-analyzer launcher (exists|does not exist)$"#.into(), rust_launcher),
        (format!(r#"^the device {Q} has the app version {Q}$"#), device_has_version),
        (format!(r#"^the device {Q} has the app signed by {Q}$"#), device_has_signer),
        (format!(r#"^the device {Q} has no app$"#), device_has_no_app),
        (r#"^adb was asked only about the Taco app$"#.into(), only_taco_app_touched),
        (r#"^adb was not asked to uninstall anything$"#.into(), adb_not_asked_to_uninstall),
        (format!(r#"^the error does not contain {Q}$"#), error_lacks),
    ];
    for (pattern, run) in thens {
        c = c.then(None, re(&pattern), run);
    }
    c
}
