//! The system entries a package may ask for, from a fixed list (`EntryKind`): a shortcut, a launcher on the
//! PATH, the autostart of a program, and the uninstall entry of the whole product. The installer makes them
//! itself from the feed's declaration; no program of a package runs for this.
//!
//! Windows: Start menu shortcut (`.lnk`), `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, and
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Taco`.
//! Linux: a `.desktop` file, a link in `~/.local/bin`, a systemd user unit.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::error::{Error, IoContext, Result};
use crate::feed::{Entry, EntryKind};
use crate::paths::Layout;
use crate::state::Applied;

/// What the entries need from the surroundings.
pub struct Context<'a> {
    pub layout: &'a Layout,
    /// Start and stop programs and run `systemctl --user`. Off in tests that only look at the files.
    pub activate: bool,
    /// Where problems that do not stop the install go (a `systemctl` that failed, a launcher the platform lacks).
    pub warn: &'a dyn Fn(&str),
}

/// The entries of the packages the installer knows, for feeds that do not declare any.
pub fn default_entries(id: &str) -> Vec<Entry> {
    let entry = |kind, name: &str, exe: &str, title: Option<&str>| Entry {
        kind,
        name: name.into(),
        exe: exe.into(),
        title: title.map(Into::into),
        args: vec![],
    };
    match (id, cfg!(windows)) {
        ("taco-editor", true) => vec![entry(EntryKind::Shortcut, "Taco", "taco.exe", Some("Taco"))],
        ("taco-editor", false) => vec![
            entry(EntryKind::Launcher, "taco", "taco", None),
            entry(EntryKind::Shortcut, "taco", "taco", Some("Taco")),
        ],
        ("taco-node", true) => vec![entry(EntryKind::Autostart, "TacoNode", "taco-tray.exe", Some("Taco node"))],
        ("taco-node", false) => vec![
            entry(EntryKind::Launcher, "taco-node", "taco-node", None),
            entry(EntryKind::Autostart, "taco-node", "taco-node", Some("Taco node")),
        ],
        _ => vec![],
    }
}

fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
        && !name.starts_with('.');
    if ok { Ok(()) } else { Err(Error::Feed(format!("entry name {name:?} may hold letters, digits, space and . _ -"))) }
}

/// The program of an entry inside the package folder; it must exist.
fn program(pkg_dir: &Path, exe: &str) -> Result<PathBuf> {
    let rel = Path::new(exe);
    if rel.is_absolute() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(Error::Feed(format!("entry program {exe:?} must be a path inside the package")));
    }
    let full = pkg_dir.join(rel);
    if !full.is_file() {
        return Err(Error::Feed(format!("entry program {exe:?} is not in the package")));
    }
    Ok(full)
}

/// Makes the entries of one package version. Replaces entries of the same name, so a switch to another version
/// only repoints them.
pub fn apply(ctx: &Context, pkg_dir: &Path, entries: &[Entry]) -> Result<Vec<Applied>> {
    let mut out = Vec::new();
    for e in entries {
        check_name(&e.name)?;
        let exe = program(pkg_dir, &e.exe)?;
        platform::apply_one(ctx, e, &exe, &mut out)?;
    }
    Ok(out)
}

/// Removes what `apply` made. Missing items are not an error.
pub fn remove(ctx: &Context, applied: &[Applied]) -> Result<()> {
    for a in applied {
        platform::remove_one(ctx, a)?;
    }
    Ok(())
}

/// Starts the programs that autostart, after an install or a switch. Stops the running one first.
pub fn restart_autostart(ctx: &Context, pkg_dir: &Path, entries: &[Entry]) {
    if !ctx.activate {
        return;
    }
    for e in entries.iter().filter(|e| e.kind == EntryKind::Autostart) {
        if let Ok(exe) = program(pkg_dir, &e.exe) {
            platform::restart(ctx, e, &exe);
        }
    }
}

/// Stops an autostart program before its package is removed.
pub fn stop_autostart(ctx: &Context, entries: &[Entry]) {
    if !ctx.activate {
        return;
    }
    for e in entries.iter().filter(|e| e.kind == EntryKind::Autostart) {
        platform::stop(ctx, e);
    }
}

/// The entry of the whole product in "Apps and features" (Windows only; nothing on Linux).
pub fn set_product(ctx: &Context, version: &str, installer_exe: Option<&Path>) -> Result<()> {
    platform::set_product(ctx, version, installer_exe)
}

pub fn clear_product(ctx: &Context) -> Result<()> {
    platform::clear_product(ctx)
}

/// Writes a file next to its place and renames it, so that nobody reads half of it.
#[cfg(not(windows))]
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).ctx(|| format!("create {}", dir.display()))?;
    }
    let tmp = path.with_extension("tmp-taco");
    fs::write(&tmp, text).ctx(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, path).ctx(|| format!("replace {}", path.display()))
}

#[cfg(not(windows))]
mod platform {
    use std::process::{Command, Stdio};

    use super::*;

    fn quote(arg: &str) -> String {
        if arg.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\\' | '$' | '`')) {
            format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('`', "\\`"))
        } else {
            arg.to_string()
        }
    }

    fn command_line(exe: &Path, args: &[String]) -> String {
        let mut parts = vec![quote(&exe.to_string_lossy())];
        parts.extend(args.iter().map(|a| quote(a)));
        parts.join(" ")
    }

    fn systemctl(ctx: &Context, args: &[&str]) {
        let result = Command::new("systemctl")
            .arg("--user")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output();
        match result {
            Ok(o) if o.status.success() => {}
            Ok(o) => (ctx.warn)(&format!(
                "systemctl --user {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(e) => (ctx.warn)(&format!("systemctl is not available: {e}")),
        }
    }

    pub fn apply_one(ctx: &Context, e: &Entry, exe: &Path, out: &mut Vec<Applied>) -> Result<()> {
        let layout = ctx.layout;
        match e.kind {
            EntryKind::Launcher => {
                let link = layout.bin_dir.join(&e.name);
                fs::create_dir_all(&layout.bin_dir).ctx(|| format!("create {}", layout.bin_dir.display()))?;
                if let Ok(meta) = fs::symlink_metadata(&link)
                    && !meta.file_type().is_symlink()
                {
                    return Err(Error::Other(format!("{} exists and is not a link; not replacing it", link.display())));
                }
                let tmp = layout.bin_dir.join(format!(".{}.tmp-taco", e.name));
                let _ = fs::remove_file(&tmp);
                std::os::unix::fs::symlink(exe, &tmp).ctx(|| format!("link {}", tmp.display()))?;
                fs::rename(&tmp, &link).ctx(|| format!("replace {}", link.display()))?;
                out.push(Applied { kind: "link".into(), location: link.to_string_lossy().into_owned(), unit: None });
            }
            EntryKind::Shortcut => {
                let path = layout.shortcut_dir.join(format!("{}.desktop", e.name));
                let title = e.title.clone().unwrap_or_else(|| e.name.clone());
                let text = format!(
                    "[Desktop Entry]\nType=Application\nName={title}\nExec={}\nTerminal=false\nCategories=Development;\n",
                    command_line(exe, &e.args)
                );
                write_atomic(&path, &text)?;
                out.push(Applied { kind: "file".into(), location: path.to_string_lossy().into_owned(), unit: None });
            }
            EntryKind::Autostart => {
                let unit = format!("{}.service", e.name);
                let path = layout.unit_dir.join(&unit);
                let title = e.title.clone().unwrap_or_else(|| e.name.clone());
                let text = format!(
                    "[Unit]\nDescription={title}\n\n[Service]\nExecStart={}\nRestart=on-failure\n\n[Install]\nWantedBy=default.target\n",
                    command_line(exe, &e.args)
                );
                write_atomic(&path, &text)?;
                if ctx.activate {
                    systemctl(ctx, &["daemon-reload"]);
                    systemctl(ctx, &["enable", &unit]);
                }
                out.push(Applied {
                    kind: "file".into(),
                    location: path.to_string_lossy().into_owned(),
                    unit: Some(unit),
                });
            }
        }
        Ok(())
    }

    pub fn remove_one(ctx: &Context, a: &Applied) -> Result<()> {
        if let Some(unit) = &a.unit
            && ctx.activate
        {
            systemctl(ctx, &["disable", "--now", unit]);
        }
        match fs::remove_file(&a.location) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(format!("remove {}", a.location), e)),
        }
        if a.unit.is_some() && ctx.activate {
            systemctl(ctx, &["daemon-reload"]);
        }
        Ok(())
    }

    pub fn restart(ctx: &Context, e: &Entry, _exe: &Path) {
        systemctl(ctx, &["restart", &format!("{}.service", e.name)]);
    }

    pub fn stop(ctx: &Context, e: &Entry) {
        systemctl(ctx, &["stop", &format!("{}.service", e.name)]);
    }

    pub fn set_product(_ctx: &Context, _version: &str, _installer_exe: Option<&Path>) -> Result<()> {
        Ok(())
    }

    pub fn clear_product(_ctx: &Context) -> Result<()> {
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};

    use super::*;

    pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Taco";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;

    fn quote(s: &str) -> String {
        if s.contains(' ') || s.contains('"') { format!("\"{}\"", s.replace('"', "\\\"")) } else { s.to_string() }
    }

    fn registry_error(what: &str, e: std::io::Error) -> Error {
        Error::io(what.to_string(), e)
    }

    pub fn apply_one(ctx: &Context, e: &Entry, exe: &Path, out: &mut Vec<Applied>) -> Result<()> {
        match e.kind {
            EntryKind::Launcher => (ctx.warn)(&format!(
                "launcher {} is not made on Windows yet (the PATH entry comes with the window, phase I2)",
                e.name
            )),
            EntryKind::Shortcut => {
                let path = ctx.layout.shortcut_dir.join(format!("{}.lnk", e.name));
                fs::create_dir_all(&ctx.layout.shortcut_dir)
                    .ctx(|| format!("create {}", ctx.layout.shortcut_dir.display()))?;
                let mut link = mslnk::ShellLink::new(exe).map_err(|e| Error::Other(format!("shortcut: {e}")))?;
                link.set_name(Some(e.title.clone().unwrap_or_else(|| e.name.clone())));
                if let Some(dir) = exe.parent() {
                    link.set_working_dir(Some(dir.to_string_lossy().into_owned()));
                }
                if !e.args.is_empty() {
                    link.set_arguments(Some(e.args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")));
                }
                link.create_lnk(&path).map_err(|e| Error::Other(format!("shortcut {}: {e}", path.display())))?;
                out.push(Applied { kind: "file".into(), location: path.to_string_lossy().into_owned(), unit: None });
            }
            EntryKind::Autostart => {
                let key = RegKey::predef(HKEY_CURRENT_USER)
                    .create_subkey(RUN_KEY)
                    .map_err(|e| registry_error("open the Run key", e))?
                    .0;
                let mut value = quote(&exe.to_string_lossy());
                for a in &e.args {
                    value.push(' ');
                    value.push_str(&quote(a));
                }
                key.set_value(&e.name, &value).map_err(|e| registry_error("write the Run key", e))?;
                out.push(Applied {
                    kind: "registry".into(),
                    location: format!("HKCU\\{RUN_KEY}|{}", e.name),
                    unit: None,
                });
            }
        }
        Ok(())
    }

    pub fn remove_one(_ctx: &Context, a: &Applied) -> Result<()> {
        if a.kind == "registry" {
            if let Some((key, name)) = a.location.strip_prefix("HKCU\\").and_then(|r| r.split_once('|'))
                && let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(key, KEY_SET_VALUE)
            {
                let _ = k.delete_value(name);
            }
            return Ok(());
        }
        match fs::remove_file(&a.location) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Error::io(format!("remove {}", a.location), e)),
        }
    }

    fn image_name(exe: &Path) -> String {
        exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn stop(_ctx: &Context, e: &Entry) {
        let image = Path::new(&e.exe).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", &image])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }

    pub fn restart(ctx: &Context, e: &Entry, exe: &Path) {
        stop(ctx, e);
        let spawned = Command::new(exe)
            .args(&e.args)
            .current_dir(exe.parent().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
            .spawn();
        if let Err(err) = spawned {
            (ctx.warn)(&format!("cannot start {}: {err}", image_name(exe)));
        }
    }

    pub fn set_product(ctx: &Context, version: &str, installer_exe: Option<&Path>) -> Result<()> {
        let layout = ctx.layout;
        let mut uninstall = None;
        if let Some(src) = installer_exe {
            let dir = layout.installer_dir();
            let dest = dir.join(src.file_name().unwrap_or_else(|| std::ffi::OsStr::new("taco-installer.exe")));
            fs::create_dir_all(&dir).ctx(|| format!("create {}", dir.display()))?;
            let same = fs::canonicalize(src).ok() == fs::canonicalize(&dest).ok();
            if !same && let Err(e) = fs::copy(src, &dest) {
                if dest.exists() {
                    (ctx.warn)(&format!("keeping the installer copy that is already in {}: {e}", dir.display()));
                } else {
                    return Err(Error::io(format!("copy the installer to {}", dest.display()), e));
                }
            }
            uninstall = Some(dest);
        }
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(UNINSTALL_KEY)
            .map_err(|e| registry_error("open the Uninstall key", e))?
            .0;
        let set = |name: &str, value: &str| {
            key.set_value(name, &value.to_string()).map_err(|e| registry_error("write the Uninstall key", e))
        };
        set("DisplayName", "Taco")?;
        set("DisplayVersion", version)?;
        set("Publisher", "Object")?;
        set("InstallLocation", &layout.root.to_string_lossy())?;
        if let Some(exe) = uninstall {
            set(
                "UninstallString",
                &format!(
                    "{} --root {} uninstall --all",
                    quote(&exe.to_string_lossy()),
                    quote(&layout.root.to_string_lossy())
                ),
            )?;
        }
        key.set_value("NoModify", &1u32).map_err(|e| registry_error("write the Uninstall key", e))?;
        key.set_value("NoRepair", &1u32).map_err(|e| registry_error("write the Uninstall key", e))?;
        Ok(())
    }

    pub fn clear_product(_ctx: &Context) -> Result<()> {
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(UNINSTALL_KEY);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_programs_are_checked() {
        assert!(check_name("taco-node").is_ok());
        assert!(check_name("Taco node").is_ok());
        for bad in ["", "../x", "a/b", ".hidden", "a\\b"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.exe"), b"x").unwrap();
        assert!(program(dir.path(), "a.exe").is_ok());
        assert!(program(dir.path(), "../a.exe").is_err());
        assert!(program(dir.path(), "missing.exe").is_err());
    }

    #[test]
    fn defaults_exist_for_the_two_packages() {
        assert!(!default_entries("taco-editor").is_empty());
        assert!(!default_entries("taco-node").is_empty());
        assert!(default_entries("other").is_empty());
    }

    #[cfg(not(windows))]
    #[test]
    fn linux_entries_are_made_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout {
            root: dir.path().join("root"),
            config_dir: dir.path().join("config"),
            shortcut_dir: dir.path().join("applications"),
            bin_dir: dir.path().join("bin"),
            unit_dir: dir.path().join("units"),
        };
        let pkg = dir.path().join("pkg");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(pkg.join("taco"), b"x").unwrap();
        fs::write(pkg.join("taco-node"), b"x").unwrap();
        let warn = |_: &str| {};
        let ctx = Context { layout: &layout, activate: false, warn: &warn };
        let mut entries = default_entries("taco-editor");
        entries.extend(default_entries("taco-node"));
        let applied = apply(&ctx, &pkg, &entries).unwrap();
        assert_eq!(applied.len(), 4);
        assert_eq!(fs::read_link(layout.bin_dir.join("taco")).unwrap(), pkg.join("taco"));
        let desktop = fs::read_to_string(layout.shortcut_dir.join("taco.desktop")).unwrap();
        assert!(desktop.contains("Name=Taco") && desktop.contains("Exec="));
        let unit = fs::read_to_string(layout.unit_dir.join("taco-node.service")).unwrap();
        assert!(unit.contains("ExecStart=") && unit.contains("WantedBy=default.target"));
        remove(&ctx, &applied).unwrap();
        assert!(fs::symlink_metadata(layout.bin_dir.join("taco")).is_err());
        assert!(!layout.unit_dir.join("taco-node.service").exists());
    }

    #[cfg(not(windows))]
    #[test]
    fn a_launcher_does_not_replace_a_file_that_is_not_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout {
            root: dir.path().join("root"),
            config_dir: dir.path().join("config"),
            shortcut_dir: dir.path().join("applications"),
            bin_dir: dir.path().join("bin"),
            unit_dir: dir.path().join("units"),
        };
        fs::create_dir_all(&layout.bin_dir).unwrap();
        fs::write(layout.bin_dir.join("taco"), b"mine").unwrap();
        let pkg = dir.path().join("pkg");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(pkg.join("taco"), b"x").unwrap();
        let warn = |_: &str| {};
        let ctx = Context { layout: &layout, activate: false, warn: &warn };
        let entries = vec![Entry {
            kind: EntryKind::Launcher,
            name: "taco".into(),
            exe: "taco".into(),
            title: None,
            args: vec![],
        }];
        assert!(apply(&ctx, &pkg, &entries).is_err());
        assert_eq!(fs::read(layout.bin_dir.join("taco")).unwrap(), b"mine");
    }
}
