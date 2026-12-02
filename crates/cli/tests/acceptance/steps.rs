//! The step library. Given steps prepare the machine and the feed, When steps run `taco-installer`, Then steps
//! look at its output, at `state.json` and at the folders and system entries on this operating system.
//!
//! Inside quotes `\"` is a quote. Steps that name system entries check the entries of the platform they
//! run on: `.desktop` file, launcher and systemd unit on Linux; Start menu shortcut, `Run` key and `Uninstall`
//! key on Windows.

use cucumber::step::{Collection, Context};
use futures::future::LocalBoxFuture;
use regex::Regex;
use taco_installer_engine::testkit::{PackageSpec, TestKey};

use crate::world::{InstallerWorld, read};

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

// ---- When ----

step!(run_command, |w, a| {
    let args: Vec<String> = a[0].split_whitespace().map(str::to_string).collect();
    w.run(&args);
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
        (r#"^the editor shortcut is deleted$"#.into(), delete_editor_shortcut),
        (r#"^a clean machine$"#.into(), clean_machine),
    ];
    for (pattern, run) in actions {
        c = c.given(None, re(&pattern), run).when(None, re(&pattern), run);
    }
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
        (format!(r#"^the file {Q} lists the (workload|package) {Q}$"#), config_lists),
        (format!(r#"^the file {Q} does not list the package {Q}$"#), config_lacks),
    ];
    for (pattern, run) in thens {
        c = c.then(None, re(&pattern), run);
    }
    c
}
