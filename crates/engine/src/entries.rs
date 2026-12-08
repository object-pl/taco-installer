//! The system entries a package may ask for, from a fixed list (`EntryKind`): a shortcut, a launcher on the
//! PATH, the autostart of a program, and the uninstall entry of the whole product. The installer makes them
//! itself from the feed's declaration; no program of a package runs for this.
//!
//! Windows: Start menu shortcut (`.lnk`), a command shim (`<root>\bin\<name>.cmd`) with `<root>\bin` added to the
//! user's `Path` (`HKCU\Environment`, announced with `WM_SETTINGCHANGE`),
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, and
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Taco`.
//! Linux: a `.desktop` file in `$XDG_DATA_HOME/applications` with the icons of the package in `$XDG_DATA_HOME/icons`,
//! a link in `~/.local/bin`, an autostart file in `$XDG_CONFIG_HOME/autostart`. The autostart program is started and
//! stopped by the installer, as on Windows.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::agents::{self, AgentContext};
use crate::error::{Error, IoContext, Result};
use crate::feed::{Entry, EntryKind};
use crate::paths::Layout;
use crate::state::Applied;

/// How the node of a Linux machine starts again after a login or a boot (`--node-service`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeService {
    /// `Autostart` in a desktop session, `Systemd` on a machine without one (see `resolve`).
    #[default]
    Auto,
    /// A systemd user unit that runs `taco-node` without a window or a tray.
    Systemd,
    /// The tray, started by the desktop session through `~/.config/autostart`.
    Autostart,
    /// Nothing starts the node by itself.
    None,
}

impl NodeService {
    pub const NAMES: &'static str = "auto, systemd, autostart, none";

    pub fn parse(text: &str) -> Option<NodeService> {
        match text {
            "auto" => Some(NodeService::Auto),
            "systemd" => Some(NodeService::Systemd),
            "autostart" => Some(NodeService::Autostart),
            "none" => Some(NodeService::None),
            _ => None,
        }
    }

    /// `Auto` becomes a choice from the environment of this run; the other values stay.
    pub fn resolve(self) -> NodeService {
        self.resolve_with(&|name| std::env::var(name).ok())
    }

    /// A session without `WAYLAND_DISPLAY`, without `DISPLAY` and with a `XDG_SESSION_TYPE` that is neither `wayland`
    /// nor `x11` (an ssh login, a console, a container) has no desktop that reads `~/.config/autostart`.
    pub fn resolve_with(self, env: &dyn Fn(&str) -> Option<String>) -> NodeService {
        if self != NodeService::Auto {
            return self;
        }
        let set = |name: &str| env(name).is_some_and(|v| !v.is_empty());
        let session = env("XDG_SESSION_TYPE").unwrap_or_default();
        let graphical = set("WAYLAND_DISPLAY") || set("DISPLAY") || matches!(session.as_str(), "wayland" | "x11");
        if graphical { NodeService::Autostart } else { NodeService::Systemd }
    }
}

/// What the entries need from the surroundings.
pub struct Context<'a> {
    pub layout: &'a Layout,
    /// Start and stop programs and run `systemctl --user`. Off in tests that only look at the files.
    pub activate: bool,
    /// Where problems that do not stop the install go (a `systemctl` that failed, a launcher the platform lacks).
    pub warn: &'a dyn Fn(&str),
    /// Where the installed packages are and what was chosen for the agents (the `agent` entries need it).
    pub agents: &'a AgentContext,
    /// Linux: what starts the node at login or boot. `Auto` is taken as `Autostart` where nothing has resolved it.
    pub node_service: NodeService,
}

/// The application id of the editor window on Linux (the Wayland `app_id`, the X11 window class). The editor sets it
/// in `taco-platform-winit`; the same id is the name of the desktop file and the `StartupWMClass`, and the id of the
/// Android app.
pub const EDITOR_APP_ID: &str = "pl.taco.editor";

/// The entries of the packages the installer knows, for feeds that do not declare any.
pub fn default_entries(id: &str) -> Vec<Entry> {
    let entry = |kind, name: &str, exe: &str, title: Option<&str>| Entry {
        kind,
        name: name.into(),
        exe: exe.into(),
        title: title.map(Into::into),
        args: vec![],
        when_exists: None,
        direct: false,
        wm_class: None,
        mime: vec![],
    };
    match (id, cfg!(windows)) {
        ("taco-editor", true) => vec![
            entry(EntryKind::Shortcut, "Taco", "taco.exe", Some("Taco")),
            entry(EntryKind::Launcher, "taco", "taco.exe", None),
        ],
        ("taco-editor", false) => {
            // The desktop file is named like the application id that the editor's window sets, because Wayland
            // shells find the launcher (and its icon) of a window by that id. The editor takes folders as arguments.
            let mut shortcut = entry(EntryKind::Shortcut, EDITOR_APP_ID, "taco", Some("Taco"));
            shortcut.wm_class = Some(EDITOR_APP_ID.into());
            shortcut.mime = vec!["inode/directory".into()];
            vec![entry(EntryKind::Launcher, "taco", "taco", None), shortcut]
        }
        ("taco-node", true) => vec![entry(EntryKind::Autostart, "TacoNode", "taco-tray.exe", Some("Taco node"))],
        ("taco-node", false) => {
            // As on Windows, the autostart program is the tray (`taco-tray`, the node with its icon in the
            // notification area), which finds the group of this device by itself. Its autostart file is named like
            // the one the tray writes when its menu switches login start on or off. `taco-node` stays a command.
            vec![
                entry(EntryKind::Launcher, "taco-node", "taco-node", None),
                entry(EntryKind::Autostart, "taco-tray", "taco-tray", Some("Taco node")),
            ]
        }
        ("taco-installer", true) => vec![
            entry(EntryKind::Shortcut, "Taco Installer", "taco-installer-window.exe", Some("Taco Installer")),
            entry(EntryKind::Launcher, "taco-installer", "taco-installer.exe", None),
        ],
        ("taco-installer", false) => vec![entry(EntryKind::Launcher, "taco-installer", "taco-installer", None), {
            let mut shortcut =
                entry(EntryKind::Shortcut, "taco-installer", "taco-installer-window", Some("Taco Installer"));
            shortcut.wm_class = Some("taco-installer".into());
            shortcut
        }],
        ("rust-analyzer", true) => {
            // The editor and the node start `rust-analyzer` by name, and Windows finds only `rust-analyzer.exe`.
            let mut e = entry(EntryKind::Launcher, "rust-analyzer", "rust-analyzer.exe", None);
            e.direct = true;
            vec![e]
        }
        ("rust-analyzer", false) => vec![entry(EntryKind::Launcher, "rust-analyzer", "rust-analyzer", None)],
        _ => crate::agents::default_entry(id).into_iter().collect(),
    }
}

/// `{config}` in an argument or a path is the settings folder of Taco.
fn expand(layout: &Layout, text: &str) -> String {
    text.replace("{config}", &layout.config_dir.to_string_lossy())
}

fn expanded_args(layout: &Layout, args: &[String]) -> Vec<String> {
    args.iter().map(|a| expand(layout, a)).collect()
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
        if e.kind == EntryKind::Agent {
            out.extend(agents::apply(ctx.layout, ctx.agents, e, &exe, ctx.warn)?);
            continue;
        }
        platform::apply_one(ctx, e, pkg_dir, &exe, &mut out)?;
    }
    Ok(out)
}

/// Removes what `apply` made. Missing items are not an error.
pub fn remove(ctx: &Context, applied: &[Applied]) -> Result<()> {
    for a in applied {
        if a.kind == "toml" {
            agents::remove(ctx.layout, a)?;
            continue;
        }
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
fn write_atomic(path: &Path, content: impl AsRef<[u8]>) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).ctx(|| format!("create {}", dir.display()))?;
    }
    let tmp = path.with_extension("tmp-taco");
    fs::write(&tmp, content).ctx(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, path).ctx(|| format!("replace {}", path.display()))
}

/// The Desktop if it exists, else the profile folder, else nothing (the shortcut then has no working directory).
#[cfg_attr(not(windows), allow(dead_code))]
fn choose_start_folder(desktop: Option<PathBuf>, profile: Option<PathBuf>) -> Option<PathBuf> {
    desktop.filter(|d| d.is_dir()).or_else(|| profile.filter(|p| p.is_dir()))
}

fn image_name(exe: &Path) -> String {
    exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Puts `exe` at `dest` as a hard link (the same volume, no second copy of a 40 MB program), or as a copy.
/// On Windows a running program cannot be deleted but can be renamed, so a busy file is moved aside first.
fn link_or_copy(exe: &Path, dest: &Path) -> Result<()> {
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::MetadataExt;
        // Already a hard link to the exact same file: nothing to replace.
        if let (Ok(a), Ok(b)) = (fs::metadata(exe), fs::metadata(dest))
            && a.dev() == b.dev()
            && a.ino() == b.ino()
        {
            return Ok(());
        }
        let name = image_name(dest);
        let tmp = dest.with_file_name(format!(".{name}.tmp-taco"));
        let _ = fs::remove_file(&tmp);
        if fs::hard_link(exe, &tmp).is_err() {
            fs::copy(exe, &tmp).ctx(|| format!("copy {} to {}", exe.display(), tmp.display()))?;
        }
        if let Err(e) = fs::rename(&tmp, dest) {
            let _ = fs::remove_file(&tmp);
            return Err(Error::io(format!("replace {}", dest.display()), e));
        }
        let _ = fs::remove_file(&tmp);
        Ok(())
    }
    #[cfg(windows)]
    {
        let name = image_name(dest);
        let old_prefix = format!("{name}.");
        if let Some(dir) = dest.parent()
            && let Ok(entries) = fs::read_dir(dir)
        {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().into_owned();
                if fname.starts_with(&old_prefix) && fname.ends_with(".old-taco") {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        let mut moved_aside: Option<PathBuf> = None;
        if dest.exists() && fs::remove_file(dest).is_err() {
            let primary = dest.with_file_name(format!("{name}.old-taco"));
            let _ = fs::remove_file(&primary);
            let aside = if fs::rename(dest, &primary).is_ok() {
                primary
            } else {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                let fallback = dest.with_file_name(format!("{name}.{}-{stamp}.old-taco", std::process::id()));
                fs::rename(dest, &fallback).ctx(|| format!("replace {} (is it running?)", dest.display()))?;
                fallback
            };
            moved_aside = Some(aside);
        }
        if fs::hard_link(exe, dest).is_err()
            && let Err(e) = fs::copy(exe, dest)
        {
            if let Some(aside) = moved_aside {
                let _ = fs::rename(&aside, dest);
            }
            return Err(Error::io(format!("copy {} to {}", exe.display(), dest.display()), e));
        }
        Ok(())
    }
}

/// Makes `<root>/stable/<name>` the same program as `exe` and returns that path.
fn make_stable(layout: &Layout, exe: &Path) -> Result<PathBuf> {
    let name = exe.file_name().ok_or_else(|| Error::Other(format!("{} has no file name", exe.display())))?;
    let dir = layout.stable_dir();
    fs::create_dir_all(&dir).ctx(|| format!("create {}", dir.display()))?;
    let dest = dir.join(name);
    link_or_copy(exe, &dest)?;
    Ok(dest)
}

/// The fields of a Windows `.lnk` shortcut that the installer sets and compares before rewriting.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShortcutSpec {
    target: String,
    name: Option<String>,
    working_dir: Option<String>,
    arguments: Option<String>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl ShortcutSpec {
    fn matches(&self, other: &ShortcutSpec) -> bool {
        let norm_path = |p: &str| {
            let p = p.trim();
            let p = p.strip_prefix(r"\\?\").unwrap_or(p);
            p.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase()
        };
        fn non_empty(s: Option<&str>) -> Option<&str> {
            s.filter(|v| !v.is_empty())
        }
        let same_opt_path = |a: Option<&str>, b: Option<&str>| match (non_empty(a), non_empty(b)) {
            (Some(a), Some(b)) => norm_path(a) == norm_path(b),
            (None, None) => true,
            _ => false,
        };
        norm_path(&self.target) == norm_path(&other.target)
            && same_opt_path(self.working_dir.as_deref(), other.working_dir.as_deref())
            && non_empty(self.arguments.as_deref()) == non_empty(other.arguments.as_deref())
            && non_empty(self.name.as_deref()) == non_empty(other.name.as_deref())
    }
}

/// Reads target, name, working directory and arguments from a Windows Shell Link (`.lnk`) file (MS-SHLLINK).
/// Returns `None` when the file is truncated, corrupt, or uses a target form this reader does not decode, so
/// the caller treats it as changed and writes a fresh shortcut.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_lnk(bytes: &[u8]) -> Option<ShortcutSpec> {
    const HEADER_SIZE: usize = 0x4c;
    const CLSID: [u8; 16] =
        [0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46];
    const HAS_LINK_TARGET_ID_LIST: u32 = 1 << 0;
    const HAS_LINK_INFO: u32 = 1 << 1;
    const HAS_NAME: u32 = 1 << 2;
    const HAS_RELATIVE_PATH: u32 = 1 << 3;
    const HAS_WORKING_DIR: u32 = 1 << 4;
    const HAS_ARGUMENTS: u32 = 1 << 5;
    const IS_UNICODE: u32 = 1 << 7;

    let read_u16 = |buf: &[u8], off: usize| -> Option<u16> {
        Some(u16::from_le_bytes(buf.get(off..off.checked_add(2)?)?.try_into().ok()?))
    };
    let read_u32 = |buf: &[u8], off: usize| -> Option<u32> {
        Some(u32::from_le_bytes(buf.get(off..off.checked_add(4)?)?.try_into().ok()?))
    };
    let read_cstr = |buf: &[u8]| -> Option<String> {
        let end = buf.iter().position(|&b| b == 0)?;
        Some(buf[..end].iter().map(|&b| b as char).collect())
    };
    let read_wcstr = |buf: &[u8]| -> Option<String> {
        let mut units = Vec::new();
        for chunk in buf.as_chunks::<2>().0 {
            let u = u16::from_le_bytes(*chunk);
            if u == 0 {
                return Some(String::from_utf16_lossy(&units));
            }
            units.push(u);
        }
        None
    };

    if bytes.len() < HEADER_SIZE || read_u32(bytes, 0)? as usize != HEADER_SIZE || bytes[4..20] != CLSID {
        return None;
    }
    let flags = read_u32(bytes, 20)?;
    let mut pos = HEADER_SIZE;

    let mut idlist_target = None;
    if flags & HAS_LINK_TARGET_ID_LIST != 0 {
        let size = read_u16(bytes, pos)? as usize;
        pos = pos.checked_add(2)?;
        let end = pos.checked_add(size)?;
        let list = bytes.get(pos..end)?;
        pos = end;
        let mut cur = 0;
        let mut drive: Option<String> = None;
        let mut parts: Vec<String> = Vec::new();
        while cur + 2 <= list.len() {
            let item_size = read_u16(list, cur)? as usize;
            if item_size == 0 {
                break;
            }
            let item_end = cur.checked_add(item_size)?;
            if item_size < 2 || item_end > list.len() {
                return None;
            }
            let item = &list[cur..item_end];
            cur = item_end;
            if item.len() < 3 {
                continue;
            }
            let kind = item[2];
            if kind == 0x1f {
                continue;
            } else if kind & 0x70 == 0x20 {
                drive = read_cstr(item.get(3..)?);
            } else if kind & 0x70 == 0x30 {
                let tail = item.get(14..)?;
                let part = if kind & 0x04 != 0 { read_wcstr(tail)? } else { read_cstr(tail)? };
                if !part.is_empty() {
                    parts.push(part);
                }
            }
        }
        if let Some(d) = drive
            && !parts.is_empty()
        {
            idlist_target = Some(format!("{}\\{}", d.trim_end_matches('\\'), parts.join("\\")));
        }
    }

    let mut linkinfo_target = None;
    if flags & HAS_LINK_INFO != 0 {
        let size = read_u32(bytes, pos)? as usize;
        let end = pos.checked_add(size)?;
        if size < 0x1c || end > bytes.len() {
            return None;
        }
        let info = &bytes[pos..end];
        pos = end;
        let header_size = read_u32(info, 4)? as usize;
        let info_flags = read_u32(info, 8)?;
        if info_flags & 0x01 != 0 {
            let unicode_pair = if header_size >= 0x24 {
                let base_off = read_u32(info, 28)? as usize;
                let suffix_off = read_u32(info, 32)? as usize;
                if base_off > 0 && base_off < info.len() {
                    let base = read_wcstr(&info[base_off..])?;
                    let suffix = if suffix_off > 0 && suffix_off < info.len() {
                        read_wcstr(&info[suffix_off..]).unwrap_or_default()
                    } else {
                        String::new()
                    };
                    Some((base, suffix))
                } else {
                    None
                }
            } else {
                None
            };
            let pair = unicode_pair.or_else(|| {
                let base_off = read_u32(info, 16)? as usize;
                let suffix_off = read_u32(info, 24)? as usize;
                if base_off == 0 || base_off >= info.len() {
                    return None;
                }
                let base = read_cstr(&info[base_off..])?;
                let suffix = if suffix_off > 0 && suffix_off < info.len() {
                    read_cstr(&info[suffix_off..]).unwrap_or_default()
                } else {
                    String::new()
                };
                Some((base, suffix))
            });
            if let Some((base, suffix)) = pair {
                linkinfo_target = Some(if suffix.is_empty() {
                    base
                } else if base.ends_with('\\') {
                    format!("{base}{suffix}")
                } else {
                    format!("{base}\\{suffix}")
                });
            }
        }
    }

    let target = linkinfo_target.or(idlist_target)?;
    let unicode = flags & IS_UNICODE != 0;
    let read_string = |pos: &mut usize| -> Option<String> {
        let count = read_u16(bytes, *pos)? as usize;
        *pos = pos.checked_add(2)?;
        if unicode {
            let byte_len = count.checked_mul(2)?;
            let end = pos.checked_add(byte_len)?;
            let slice = bytes.get(*pos..end)?;
            *pos = end;
            let units: Vec<u16> = slice.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            Some(String::from_utf16_lossy(&units))
        } else {
            let end = pos.checked_add(count)?;
            let slice = bytes.get(*pos..end)?;
            *pos = end;
            Some(slice.iter().map(|&b| b as char).collect())
        }
    };

    let name = if flags & HAS_NAME != 0 { Some(read_string(&mut pos)?) } else { None };
    if flags & HAS_RELATIVE_PATH != 0 {
        let _ = read_string(&mut pos)?;
    }
    let working_dir = if flags & HAS_WORKING_DIR != 0 { Some(read_string(&mut pos)?) } else { None };
    let arguments = if flags & HAS_ARGUMENTS != 0 { Some(read_string(&mut pos)?) } else { None };

    Some(ShortcutSpec { target, name, working_dir, arguments })
}

/// Writes a `.lnk` shortcut only when `path` does not already match `want`, so Windows sees no change on an
/// update whose target stays on the stable path. Returns whether the file was written.
#[cfg_attr(not(windows), allow(dead_code))]
fn write_lnk_if_changed(
    path: &Path,
    want: &ShortcutSpec,
    write: impl FnOnce(&Path, &ShortcutSpec) -> Result<()>,
) -> Result<bool> {
    let unchanged = fs::read(path).ok().and_then(|bytes| parse_lnk(&bytes)).is_some_and(|have| have.matches(want));
    if unchanged {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).ctx(|| format!("create {}", dir.display()))?;
    }
    write(path, want)?;
    Ok(true)
}

#[cfg(not(windows))]
mod platform {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::process::running_in;

    /// Quotes one argument of an `Exec` line (desktop entry specification, "The Exec key"): an argument with a
    /// reserved character is put in double quotes, `"` `` ` `` `$` and `\` get a backslash inside them, and the
    /// backslashes are doubled once more because the file's string layer reads `\\` as `\`. `%` is `%%`.
    pub(super) fn exec_quote(arg: &str) -> String {
        let arg = arg.replace('%', "%%");
        let reserved = |c: char| c.is_whitespace() || "\"'\\><~|&;$*?#()`".contains(c);
        if !arg.chars().any(reserved) {
            return arg;
        }
        let mut out = String::from("\"");
        for c in arg.chars() {
            match c {
                '\\' => out.push_str("\\\\\\\\"),
                '"' | '`' | '$' => {
                    out.push_str("\\\\");
                    out.push(c);
                }
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    fn command_line(exe: &Path, args: &[String]) -> String {
        let mut parts = vec![exec_quote(&exe.to_string_lossy())];
        parts.extend(args.iter().map(|a| exec_quote(a)));
        parts.join(" ")
    }

    /// The icons a package carries for the icon theme: `share/icons/hicolor/<size>/apps/<name>.png` (or `.svg` in
    /// `scalable`), as pairs of the file and its place below the user's `icons` folder. The name of the first one
    /// (sorted) is the `Icon` of the shortcut.
    fn package_icons(pkg_dir: &Path) -> Vec<(PathBuf, PathBuf)> {
        let theme = pkg_dir.join("share").join("icons").join("hicolor");
        let mut out = Vec::new();
        let Ok(sizes) = fs::read_dir(&theme) else { return out };
        for size in sizes.flatten() {
            let apps = size.path().join("apps");
            let Ok(files) = fs::read_dir(&apps) else { continue };
            for f in files.flatten() {
                let path = f.path();
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
                if path.is_file() && matches!(ext, "png" | "svg") {
                    let rel = Path::new("hicolor").join(size.file_name()).join("apps").join(f.file_name());
                    out.push((path, rel));
                }
            }
        }
        out.sort();
        out
    }

    /// Lets the desktop know of a changed `.desktop` file (the MIME handler cache). Missing tool, no problem.
    fn refresh_desktop_database(ctx: &Context) {
        if !ctx.activate {
            return;
        }
        let _ = Command::new("update-desktop-database")
            .arg("-q")
            .arg(&ctx.layout.shortcut_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    /// Says once per run that the folder of the launchers is not on the `PATH`.
    fn note_path(ctx: &Context) {
        static SAID: AtomicBool = AtomicBool::new(false);
        let bin = &ctx.layout.bin_dir;
        let on_path = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d == *bin));
        if !on_path && !SAID.swap(true, Ordering::Relaxed) {
            (ctx.warn)(&format!(
                "{} is not on the PATH, so `taco` is not found in a terminal yet; add this line to ~/.profile: export PATH=\"{}:$PATH\"",
                bin.display(),
                bin.display()
            ));
        }
    }

    fn desktop_text(e: &Entry, exe: &Path, args: &[String], icon: Option<&str>) -> String {
        let title = e.title.clone().unwrap_or_else(|| e.name.clone());
        let mut exec = command_line(exe, args);
        if !e.mime.is_empty() {
            exec.push_str(" %F");
        }
        // The installer is a settings tool; everything else of Taco is for development.
        let installer =
            Path::new(&e.exe).file_name().is_some_and(|n| n.to_string_lossy().starts_with("taco-installer"));
        let categories = if installer { "System;Settings;" } else { "Development;IDE;" };
        let mut text = format!("[Desktop Entry]\nType=Application\nVersion=1.0\nName={title}\nExec={exec}\n");
        if let Some(icon) = icon {
            text.push_str(&format!("Icon={icon}\n"));
        }
        text.push_str(&format!("Terminal=false\nCategories={categories}\n"));
        if let Some(class) = &e.wm_class {
            text.push_str(&format!("StartupWMClass={class}\n"));
        }
        if !e.mime.is_empty() {
            text.push_str(&format!("MimeType={};\n", e.mime.join(";")));
        }
        text
    }

    /// What a systemd unit runs for an autostart entry: the node of the package without its tray (the program next to
    /// `taco-tray`, run on the group of this device), the condition that the group exists, and the arguments. An entry
    /// of another program is run as it is.
    pub(super) fn headless(layout: &Layout, e: &Entry, exe: &Path) -> (PathBuf, Vec<String>, Option<String>) {
        let tray = exe.file_stem().is_some_and(|s| s == "taco-tray");
        let node = exe.with_file_name("taco-node");
        if tray && node.is_file() {
            let dir = expand(layout, "{config}/node");
            let args = vec!["run".to_owned(), "--group-dir".to_owned(), dir.clone()];
            (node, args, Some(format!("{dir}/group.state")))
        } else {
            (exe.to_path_buf(), expanded_args(layout, &e.args), e.when_exists.as_ref().map(|p| expand(layout, p)))
        }
    }

    /// The name of the unit of an autostart entry: the node for the tray, else the program of the entry.
    pub(super) fn unit_name(e: &Entry) -> String {
        let stem = Path::new(&e.exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let stem = if stem == "taco-tray" || stem.is_empty() { "taco-node".to_owned() } else { stem };
        format!("{stem}.service")
    }

    pub(super) fn unit_text(e: &Entry, program: &Path, args: &[String], condition: Option<&str>) -> String {
        let title = e.title.clone().unwrap_or_else(|| e.name.clone());
        let condition = condition.map(|p| format!("ConditionPathExists={p}\n")).unwrap_or_default();
        format!(
            "[Unit]\nDescription={title}\n{condition}\n[Service]\nExecStart={}\nRestart=on-failure\n\n[Install]\nWantedBy=default.target\n",
            command_line(program, args)
        )
    }

    /// A user unit runs from login to logout unless the account lingers; says how to keep it running from boot.
    fn linger_hint(ctx: &Context) {
        let user = std::env::var("USER").unwrap_or_default();
        let lingers = Command::new("loginctl")
            .args(["show-user", &user, "-p", "Linger"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "Linger=yes");
        if !lingers {
            (ctx.warn)(
                "the node runs as a systemd user service; it starts at login. To start it at boot and keep it \
                 running after the last logout, run: loginctl enable-linger $USER",
            );
        }
    }

    pub fn apply_one(ctx: &Context, e: &Entry, pkg_dir: &Path, exe: &Path, out: &mut Vec<Applied>) -> Result<()> {
        let layout = ctx.layout;
        let applied = |kind: &str, path: &Path| Applied {
            kind: kind.into(),
            location: path.to_string_lossy().into_owned(),
            unit: None,
        };
        match e.kind {
            // Agent kinds are made by `agents::apply` before this is called.
            EntryKind::Agent => {}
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
                out.push(applied("link", &link));
                note_path(ctx);
            }
            EntryKind::Shortcut => {
                // The icons of the package go into the icon theme first, so the file never names a missing icon.
                let icons = package_icons(pkg_dir);
                for (src, rel) in &icons {
                    let dest = layout.icon_dir.join(rel);
                    let bytes = fs::read(src).ctx(|| format!("read {}", src.display()))?;
                    if fs::read(&dest).ok().as_deref() != Some(bytes.as_slice()) {
                        write_atomic(&dest, bytes)?;
                    }
                    out.push(applied("file", &dest));
                }
                // Point the launcher at `<root>/stable/<exe>` so updates do not rewrite the `.desktop` file.
                let target = match make_stable(layout, exe) {
                    Ok(stable) => {
                        out.push(applied("file", &stable));
                        stable
                    }
                    Err(err) => {
                        (ctx.warn)(&format!("{} starts from its version folder: {err}", image_name(exe)));
                        exe.to_path_buf()
                    }
                };
                let icon = icons.first().and_then(|(_, rel)| rel.file_stem()).map(|s| s.to_string_lossy().into_owned());
                let path = layout.shortcut_dir.join(format!("{}.desktop", e.name));
                let content = desktop_text(e, &target, &expanded_args(layout, &e.args), icon.as_deref());
                let changed = fs::read_to_string(&path).ok().as_deref() != Some(content.as_str());
                if changed {
                    write_atomic(&path, content)?;
                }
                out.push(applied("file", &path));
                if changed {
                    refresh_desktop_database(ctx);
                }
            }
            // Never both: a machine has the autostart file of the desktop or the unit of the headless node.
            EntryKind::Autostart if ctx.node_service == NodeService::None => {}
            EntryKind::Autostart if ctx.node_service == NodeService::Systemd => {
                let (node, args, condition) = headless(layout, e, exe);
                let unit = unit_name(e);
                let path = layout.unit_dir.join(&unit);
                write_atomic(&path, unit_text(e, &node, &args, condition.as_deref()))?;
                if ctx.activate {
                    systemctl(ctx, &["daemon-reload"]);
                    systemctl(ctx, &["enable", &unit]);
                    linger_hint(ctx);
                }
                out.push(Applied {
                    kind: "file".into(),
                    location: path.to_string_lossy().into_owned(),
                    unit: Some(unit),
                });
            }
            EntryKind::Autostart => {
                // The file the tray's own menu writes when it switches the start at login on.
                let path = layout.autostart_dir.join(format!("{}.desktop", e.name));
                let title = e.title.clone().unwrap_or_else(|| e.name.clone());
                let text = format!(
                    "[Desktop Entry]\nType=Application\nName={title}\nExec={}\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
                    command_line(exe, &expanded_args(layout, &e.args))
                );
                write_atomic(&path, text)?;
                out.push(applied("file", &path));
            }
        }
        Ok(())
    }

    pub fn remove_one(ctx: &Context, a: &Applied) -> Result<()> {
        // An install of 2026-12-04 or earlier made a systemd user unit for the node; it is turned off here.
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
        let location = Path::new(&a.location);
        // An icon leaves empty size folders behind; the theme folder `hicolor` itself stays.
        let theme = ctx.layout.icon_dir.join("hicolor");
        if location.starts_with(&theme) {
            for dir in location.ancestors().skip(1).take_while(|d| *d != theme && d.starts_with(&theme)) {
                if fs::remove_dir(dir).is_err() {
                    break;
                }
            }
        }
        if location.parent() == Some(ctx.layout.stable_dir().as_path()) {
            let _ = fs::remove_dir(ctx.layout.stable_dir());
        }
        if location.parent() == Some(ctx.layout.shortcut_dir.as_path()) {
            refresh_desktop_database(ctx);
        }
        Ok(())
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

    /// The running copies of the program of an entry that were started from the install folder. A program of the
    /// same name from somewhere else (a build of the user's) is not touched.
    fn running(ctx: &Context, e: &Entry) -> Vec<u32> {
        let name = Path::new(&e.exe).file_name().map(|n| n.to_os_string());
        running_in(&ctx.layout.packages_dir())
            .into_iter()
            .filter(|r| r.exe.file_name().map(|n| n.to_os_string()) == name)
            .map(|r| r.pid)
            .collect()
    }

    fn signal(signal: &str, pids: &[u32]) {
        let _ = Command::new("kill")
            .arg(signal)
            .args(pids.iter().map(u32::to_string))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    /// The unit of the entry when the node runs as a service on this machine, else nothing.
    fn service(ctx: &Context, e: &Entry) -> Option<String> {
        (ctx.node_service == NodeService::Systemd).then(|| unit_name(e))
    }

    pub fn stop(ctx: &Context, e: &Entry) {
        if ctx.node_service == NodeService::None {
            return;
        }
        if let Some(unit) = service(ctx, e) {
            systemctl(ctx, &["stop", &unit]);
            return;
        }
        let pids = running(ctx, e);
        if pids.is_empty() {
            return;
        }
        // The node ends cleanly on SIGTERM; a program that has not ended in five seconds is killed.
        signal("-TERM", &pids);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !running(ctx, e).is_empty() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let left = running(ctx, e);
        if !left.is_empty() {
            signal("-KILL", &left);
        }
    }

    pub fn restart(ctx: &Context, e: &Entry, exe: &Path) {
        if ctx.node_service == NodeService::None {
            return;
        }
        if let Some(unit) = service(ctx, e) {
            systemctl(ctx, &["restart", &unit]);
            return;
        }
        stop(ctx, e);
        // A program of its own process group outlives this one and its terminal's hang-up. It starts in the install
        // folder, which stays when a version folder goes.
        let start_in = if ctx.layout.root.is_dir() { ctx.layout.root.clone() } else { PathBuf::from("/") };
        let spawned = Command::new(exe)
            .args(expanded_args(ctx.layout, &e.args))
            .current_dir(start_in)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn();
        match spawned {
            // Reaped when it ends, so a window that stays open leaves no zombie.
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(err) => (ctx.warn)(&format!("cannot start {}: {err}", exe.display())),
        }
    }

    pub fn set_product(_ctx: &Context, _version: &str, _installer_exe: Option<&Path>) -> Result<()> {
        Ok(())
    }

    pub fn clear_product(_ctx: &Context) -> Result<()> {
        Ok(())
    }
}

/// Puts a copy of `src` at `dest`, also when `dest` is a program that is running. Windows refuses to overwrite a
/// running program but lets it be renamed: the old file moves aside to `<name>.old-<pid>-<n>`, the new one is copied
/// in, and the old one is removed now if it can be, else by a later call (it is in use until that program ends).
/// Nothing is written when `dest` already has the same bytes.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn replace_file(src: &Path, dest: &Path) -> std::io::Result<()> {
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let aside_prefix = format!("{name}.old-");
    if let Some(dir) = dest.parent()
        && let Ok(entries) = fs::read_dir(dir)
    {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(&aside_prefix) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    if let (Ok(a), Ok(b)) = (fs::read(src), fs::read(dest))
        && a == b
    {
        return Ok(());
    }
    let first = match fs::copy(src, dest) {
        Ok(_) => return Ok(()),
        Err(e) => e,
    };
    if !dest.exists() {
        return Err(first);
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let aside = dest.with_file_name(format!("{aside_prefix}{}-{stamp}", std::process::id()));
    fs::rename(dest, &aside).map_err(|_| first)?;
    if let Err(e) = fs::copy(src, dest) {
        let _ = fs::rename(&aside, dest);
        return Err(e);
    }
    let _ = fs::remove_file(&aside);
    Ok(())
}

#[cfg(windows)]
pub(crate) mod platform {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::types::FromRegValue;

    use super::*;

    pub const ENV_KEY: &str = "Environment";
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

    /// True when the program is a Windows GUI program (PE subsystem 2), which a command shim starts without
    /// waiting for it. Anything that cannot be read as a PE file counts as a console program.
    fn is_gui(exe: &Path) -> bool {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(mut f) = fs::File::open(exe) else { return false };
        let mut head = [0u8; 64];
        if f.read_exact(&mut head).is_err() || &head[..2] != b"MZ" {
            return false;
        }
        let pe = u32::from_le_bytes([head[60], head[61], head[62], head[63]]) as u64;
        let mut buf = [0u8; 4 + 20 + 70];
        if f.seek(SeekFrom::Start(pe)).is_err() || f.read_exact(&mut buf).is_err() || &buf[..4] != b"PE\0\0" {
            return false;
        }
        // The subsystem is 68 bytes into the optional header, which follows the 20 bytes of the file header.
        u16::from_le_bytes([buf[24 + 68], buf[24 + 69]]) == 2
    }

    fn same_dir(a: &str, b: &str) -> bool {
        a.trim().trim_end_matches('\\').eq_ignore_ascii_case(b.trim().trim_end_matches('\\'))
    }

    /// Tells running programs (Explorer, new terminals) that the environment changed.
    fn broadcast_environment_change() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
        };
        let name: Vec<u16> = "Environment\0".encode_utf16().collect();
        let mut result = 0usize;
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call; the timeout keeps a hung
        // window from blocking the installer.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                name.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                5000,
                &mut result,
            );
        }
    }

    /// Writes the user's `Path` with the same registry type it had (usually `REG_EXPAND_SZ`).
    fn write_path(key: &RegKey, value: &str, vtype: winreg::enums::RegType) -> Result<()> {
        use winreg::types::ToRegValue;
        let mut raw = value.to_string().to_reg_value();
        raw.vtype = vtype;
        key.set_raw_value("Path", &raw).map_err(|e| registry_error("write the user's Path", e))
    }

    /// Adds `dir` to the user's `Path` unless it is there. Returns whether it changed.
    pub fn add_to_path(dir: &Path) -> Result<bool> {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(ENV_KEY)
            .map_err(|e| registry_error("open HKCU\\Environment", e))?
            .0;
        let (current, vtype) = match key.get_raw_value("Path") {
            Ok(raw) => {
                let vtype = raw.vtype.clone();
                (String::from_reg_value(&raw).unwrap_or_default(), vtype)
            }
            Err(_) => (String::new(), winreg::enums::RegType::REG_EXPAND_SZ),
        };
        let dir = dir.to_string_lossy();
        if current.split(';').any(|p| same_dir(p, &dir)) {
            return Ok(false);
        }
        let next = if current.trim().is_empty() {
            dir.to_string()
        } else {
            format!("{};{dir}", current.trim_end_matches(';'))
        };
        write_path(&key, &next, vtype)?;
        broadcast_environment_change();
        Ok(true)
    }

    /// Takes `dir` out of the user's `Path`.
    pub fn remove_from_path(dir: &Path) -> Result<bool> {
        let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(ENV_KEY, KEY_SET_VALUE | KEY_READ)
        else {
            return Ok(false);
        };
        let Ok(raw) = key.get_raw_value("Path") else { return Ok(false) };
        let vtype = raw.vtype.clone();
        let current = String::from_reg_value(&raw).unwrap_or_default();
        let dir = dir.to_string_lossy();
        let kept: Vec<&str> = current.split(';').filter(|p| !same_dir(p, &dir)).collect();
        if kept.len() == current.split(';').count() {
            return Ok(false);
        }
        write_path(&key, &kept.join(";"), vtype)?;
        broadcast_environment_change();
        Ok(true)
    }

    /// The program to start for an autostart entry: the stable path when it holds this version's file (the
    /// same size; it is a link of it or a copy), else the file of the version folder.
    fn start_path(layout: &Layout, exe: &Path) -> PathBuf {
        let stable = exe.file_name().map(|n| layout.stable_dir().join(n));
        match stable {
            Some(s) if fs::metadata(&s).ok().map(|m| m.len()) == fs::metadata(exe).ok().map(|m| m.len()) => s,
            _ => exe.to_path_buf(),
        }
    }

    /// The path of a known folder of the user (`FOLDERID_*`), as the shell resolves it, so a Desktop that
    /// OneDrive or the user moved is found where it is.
    fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Com::CoTaskMemFree;
        use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
        let mut raw: *mut u16 = std::ptr::null_mut();
        // SAFETY: `id` is a valid GUID, a null token means the current user, and `raw` is freed with
        // `CoTaskMemFree` after it is copied, as the API requires (also when it fails).
        unsafe {
            let hr = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw);
            let path = if hr >= 0 && !raw.is_null() {
                let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
                Some(PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(raw, len))))
            } else {
                None
            };
            CoTaskMemFree(raw.cast());
            path
        }
    }

    /// The working directory of the shortcuts: the Desktop, else the profile folder.
    pub fn start_folder() -> Option<PathBuf> {
        use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Profile};
        choose_start_folder(
            known_folder(&FOLDERID_Desktop),
            known_folder(&FOLDERID_Profile).or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from)),
        )
    }

    pub fn apply_one(ctx: &Context, e: &Entry, _pkg_dir: &Path, exe: &Path, out: &mut Vec<Applied>) -> Result<()> {
        match e.kind {
            // Agent kinds are made by `agents::apply` before this is called.
            EntryKind::Agent => {}
            EntryKind::Launcher => {
                let bin = &ctx.layout.bin_dir;
                fs::create_dir_all(bin).ctx(|| format!("create {}", bin.display()))?;
                if e.direct {
                    let dest = bin.join(format!("{}.exe", e.name));
                    link_or_copy(exe, &dest)?;
                    out.push(Applied {
                        kind: "file".into(),
                        location: dest.to_string_lossy().into_owned(),
                        unit: None,
                    });
                    add_to_path(bin)?;
                    out.push(Applied { kind: "path".into(), location: bin.to_string_lossy().into_owned(), unit: None });
                    return Ok(());
                }
                let shim = bin.join(format!("{}.cmd", e.name));
                let mut line = if is_gui(exe) { "start \"\" ".to_string() } else { String::new() };
                line.push_str(&format!("\"{}\"", exe.display()));
                for a in expanded_args(ctx.layout, &e.args) {
                    line.push(' ');
                    line.push_str(&quote(&a));
                }
                line.push_str(" %*");
                fs::write(&shim, format!("@echo off\r\n{line}\r\n")).ctx(|| format!("write {}", shim.display()))?;
                out.push(Applied { kind: "file".into(), location: shim.to_string_lossy().into_owned(), unit: None });
                add_to_path(bin)?;
                out.push(Applied { kind: "path".into(), location: bin.to_string_lossy().into_owned(), unit: None });
            }
            EntryKind::Shortcut => {
                // Point the shortcut at `<root>\stable\<exe>` so the target path stays the same across updates;
                // Windows treats every new shortcut target path as a newly installed program ("Recently added").
                let target = match make_stable(ctx.layout, exe) {
                    Ok(stable) => {
                        out.push(Applied {
                            kind: "file".into(),
                            location: stable.to_string_lossy().into_owned(),
                            unit: None,
                        });
                        stable
                    }
                    Err(err) => {
                        (ctx.warn)(&format!(
                            "{} starts from its version folder: {err}; Windows may show it as recently added after an update",
                            image_name(exe)
                        ));
                        exe.to_path_buf()
                    }
                };
                let path = ctx.layout.shortcut_dir.join(format!("{}.lnk", e.name));
                let name = e.title.clone().unwrap_or_else(|| e.name.clone());
                // The program starts on the Desktop, not in its own install folder: a version folder is gone after
                // the next update, and a program that opens "the current folder" should not open its own files.
                let working_dir = start_folder().map(|d| d.to_string_lossy().into_owned());
                let arguments = if e.args.is_empty() {
                    None
                } else {
                    Some(expanded_args(ctx.layout, &e.args).iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "))
                };
                let want = ShortcutSpec {
                    target: target.to_string_lossy().into_owned(),
                    name: Some(name),
                    working_dir,
                    arguments,
                };
                write_lnk_if_changed(&path, &want, |p, spec| {
                    let mut link =
                        mslnk::ShellLink::new(&spec.target).map_err(|e| Error::Other(format!("shortcut: {e}")))?;
                    link.set_name(spec.name.clone());
                    link.set_working_dir(spec.working_dir.clone());
                    if let Some(args) = &spec.arguments {
                        link.set_arguments(Some(args.clone()));
                    }
                    link.create_lnk(p).map_err(|e| Error::Other(format!("shortcut {}: {e}", p.display())))
                })?;
                out.push(Applied { kind: "file".into(), location: path.to_string_lossy().into_owned(), unit: None });
            }
            EntryKind::Autostart => {
                let key = RegKey::predef(HKEY_CURRENT_USER)
                    .create_subkey(RUN_KEY)
                    .map_err(|e| registry_error("open the Run key", e))?
                    .0;
                // The program runs from a path that stays the same through updates (see `Layout::stable_dir`):
                // the firewall's approval of an inbound program is bound to its path, and the path of a package
                // version is new with every update.
                let run = match make_stable(ctx.layout, exe) {
                    Ok(stable) => {
                        out.push(Applied {
                            kind: "file".into(),
                            location: stable.to_string_lossy().into_owned(),
                            unit: None,
                        });
                        stable
                    }
                    Err(err) => {
                        (ctx.warn)(&format!(
                            "{} starts from its version folder: {err}; the firewall will ask again after an update",
                            image_name(exe)
                        ));
                        exe.to_path_buf()
                    }
                };
                let mut value = quote(&run.to_string_lossy());
                for a in expanded_args(ctx.layout, &e.args) {
                    value.push(' ');
                    value.push_str(&quote(&a));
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

    pub fn remove_one(ctx: &Context, a: &Applied) -> Result<()> {
        if a.kind == "path" {
            // The folder leaves the Path with its last command shim.
            let dir = Path::new(&a.location);
            let shims_left = fs::read_dir(dir)
                .map(|d| {
                    d.flatten().any(|e| {
                        let path = e.path();
                        let ext = path.extension().map(|x| x.to_ascii_lowercase());
                        // A command shim, or a program put there by a `direct` launcher (not the installer's own copy).
                        ext.as_deref() == Some(std::ffi::OsStr::new("cmd"))
                            || (ext.as_deref() == Some(std::ffi::OsStr::new("exe"))
                                && !e.file_name().to_string_lossy().starts_with("taco-installer"))
                    })
                })
                .unwrap_or(false);
            if !shims_left {
                remove_from_path(dir)?;
            }
            return Ok(());
        }
        if a.kind == "registry" {
            if let Some((key, name)) = a.location.strip_prefix("HKCU\\").and_then(|r| r.split_once('|'))
                && let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(key, KEY_SET_VALUE)
            {
                let _ = k.delete_value(name);
            }
            return Ok(());
        }
        let location = Path::new(&a.location);
        let in_stable = location.parent() == Some(ctx.layout.stable_dir().as_path());
        let mut result = match fs::remove_file(&a.location) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Error::io(format!("remove {}", a.location), e)),
        };
        if in_stable {
            // A program that is still ending cannot be deleted but can be renamed; what is left of it goes with
            // the next replace or with the install folder.
            if result.is_err() && location.exists() {
                let aside = location.with_file_name(format!("{}.old-taco", image_name(location)));
                let _ = fs::remove_file(&aside);
                if fs::rename(location, &aside).is_ok() {
                    result = Ok(());
                }
            }
            if let Ok(left) = fs::read_dir(ctx.layout.stable_dir()) {
                for f in left.flatten() {
                    if f.file_name().to_string_lossy().ends_with(".old-taco") {
                        let _ = fs::remove_file(f.path());
                    }
                }
            }
            let _ = fs::remove_dir(ctx.layout.stable_dir());
        }
        result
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

    /// Runs `f` with the standard handles of this program not inheritable. `CreateProcess` as Rust calls it lets a
    /// child inherit every inheritable handle, whatever stdio it was given, so a program started with its stdio on
    /// NUL still holds the pipes this program writes to.
    pub fn without_inherited_std_handles<R>(f: impl FnOnce() -> R) -> R {
        use windows_sys::Win32::Foundation::{
            GetHandleInformation, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
        };
        use windows_sys::Win32::System::Console::{
            GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
        };
        let mut changed = Vec::new();
        // SAFETY: the handles are this process's own standard handles; the flag is put back after the call.
        unsafe {
            for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                let h = GetStdHandle(which);
                if h.is_null() || h == INVALID_HANDLE_VALUE {
                    continue;
                }
                let mut flags = 0u32;
                if GetHandleInformation(h, &mut flags) != 0
                    && flags & HANDLE_FLAG_INHERIT != 0
                    && SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0) != 0
                {
                    changed.push(h);
                }
            }
        }
        let result = f();
        // SAFETY: as above.
        unsafe {
            for h in changed {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
            }
        }
        result
    }

    pub fn restart(ctx: &Context, e: &Entry, exe: &Path) {
        stop(ctx, e);
        // From the path that an update does not change, so that the firewall's approval of it stays.
        let exe = &start_path(ctx.layout, exe);
        // The node outlives this program. It must not inherit the handles this program got from its caller:
        // a pipe that a script reads our output through would stay open until the node ends.
        let spawned = without_inherited_std_handles(|| {
            Command::new(exe)
                .args(expanded_args(ctx.layout, &e.args))
                .current_dir(exe.parent().unwrap_or(Path::new(".")))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
                .spawn()
        });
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
            if !same && let Err(e) = super::replace_file(src, &dest) {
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
    fn a_file_is_replaced_and_old_copies_are_cleaned_up() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dest) = (dir.path().join("new.exe"), dir.path().join("taco-installer.exe"));
        fs::write(&src, b"new").unwrap();
        fs::write(&dest, b"old").unwrap();
        fs::write(dir.path().join("taco-installer.exe.old-1-2"), b"leftover").unwrap();
        replace_file(&src, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
        assert!(!dir.path().join("taco-installer.exe.old-1-2").exists(), "a leftover from an earlier run is removed");
        // The same bytes again: nothing to do.
        replace_file(&src, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
    }

    /// A running program can be renamed but not overwritten, like a file held open with read and delete sharing only.
    #[cfg(windows)]
    #[test]
    fn a_file_in_use_is_moved_aside_and_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_DELETE: u32 = 4;
        let dir = tempfile::tempdir().unwrap();
        let (src, dest) = (dir.path().join("new.exe"), dir.path().join("taco-installer.exe"));
        fs::write(&src, b"new").unwrap();
        fs::write(&dest, b"old").unwrap();
        let held =
            fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE).open(&dest).unwrap();
        assert!(fs::copy(&src, &dest).is_err(), "the held file cannot be overwritten");
        replace_file(&src, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
        // A held file that allows deletion may already be gone (a running program cannot be deleted and waits
        // beside it until a later call); either way the next call leaves no old copy.
        drop(held);
        replace_file(&src, &dest).unwrap();
        assert!(
            !fs::read_dir(dir.path()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".old-")),
            "the next call removes it"
        );
    }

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

    #[test]
    fn the_start_folder_is_the_desktop_then_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let desktop = dir.path().join("Desktop");
        let profile = dir.path().join("profile");
        fs::create_dir_all(&profile).unwrap();
        // No Desktop on disk: the profile folder.
        assert_eq!(choose_start_folder(Some(desktop.clone()), Some(profile.clone())), Some(profile.clone()));
        assert_eq!(choose_start_folder(None, Some(profile.clone())), Some(profile.clone()));
        fs::create_dir_all(&desktop).unwrap();
        assert_eq!(choose_start_folder(Some(desktop.clone()), Some(profile.clone())), Some(desktop));
        assert_eq!(choose_start_folder(None, Some(dir.path().join("missing"))), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_desktop_is_resolved_with_the_shell_api() {
        let folder = platform::start_folder().expect("a Desktop or profile folder");
        assert!(folder.is_dir(), "{}", folder.display());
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
            autostart_dir: dir.path().join("autostart"),
            unit_dir: dir.path().join("systemd"),
            icon_dir: dir.path().join("icons"),
        };
        let pkg = dir.path().join("pkg");
        let icons = pkg.join("share/icons/hicolor/48x48/apps");
        fs::create_dir_all(&icons).unwrap();
        fs::write(icons.join("taco.png"), b"png").unwrap();
        fs::write(pkg.join("taco"), b"x").unwrap();
        fs::write(pkg.join("taco-node"), b"x").unwrap();
        fs::write(pkg.join("taco-tray"), b"x").unwrap();
        let warn = |_: &str| {};
        let agents = AgentContext::default();
        let ctx = Context {
            layout: &layout,
            activate: false,
            warn: &warn,
            agents: &agents,
            node_service: NodeService::Autostart,
        };
        let mut entries = default_entries("taco-editor");
        entries.extend(default_entries("taco-node"));
        let applied = apply(&ctx, &pkg, &entries).unwrap();
        assert_eq!(applied.len(), 6);
        assert_eq!(fs::read_link(layout.bin_dir.join("taco")).unwrap(), pkg.join("taco"));
        let stable_taco = layout.stable_dir().join("taco");
        assert_eq!(fs::read(&stable_taco).unwrap(), b"x");
        assert!(applied.iter().any(|a| a.kind == "file" && a.location == stable_taco.to_string_lossy()));
        let desktop = fs::read_to_string(layout.shortcut_dir.join("pl.taco.editor.desktop")).unwrap();
        for line in [
            "Name=Taco\n",
            "Icon=taco\n",
            "StartupWMClass=pl.taco.editor\n",
            "MimeType=inode/directory;\n",
            "Terminal=false\n",
        ] {
            assert!(desktop.contains(line), "{line:?} is missing from\n{desktop}");
        }
        assert!(desktop.contains(&format!("Exec={} %F\n", stable_taco.display())), "{desktop}");
        assert_eq!(fs::read(layout.icon_dir.join("hicolor/48x48/apps/taco.png")).unwrap(), b"png");
        let autostart = fs::read_to_string(layout.autostart_dir.join("taco-tray.desktop")).unwrap();
        assert!(autostart.contains(&format!("Exec={}\n", pkg.join("taco-tray").display())), "{autostart}");
        remove(&ctx, &applied).unwrap();
        assert!(fs::symlink_metadata(layout.bin_dir.join("taco")).is_err());
        assert!(!layout.autostart_dir.join("taco-tray.desktop").exists());
        assert!(!layout.shortcut_dir.join("pl.taco.editor.desktop").exists());
        assert!(!stable_taco.exists());
        assert!(!layout.stable_dir().exists(), "the empty stable folder is removed");
        assert!(!layout.icon_dir.join("hicolor/48x48").exists(), "the empty size folder is removed");
        assert!(layout.icon_dir.join("hicolor").exists(), "the theme folder stays");
    }

    #[test]
    fn the_node_service_follows_the_session() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| (*v).to_owned())
        };
        let auto = NodeService::Auto;
        assert_eq!(auto.resolve_with(&env(&[])), NodeService::Systemd, "ssh or console");
        assert_eq!(auto.resolve_with(&env(&[("XDG_SESSION_TYPE", "tty")])), NodeService::Systemd);
        assert_eq!(auto.resolve_with(&env(&[("WAYLAND_DISPLAY", "")])), NodeService::Systemd, "empty is unset");
        assert_eq!(auto.resolve_with(&env(&[("WAYLAND_DISPLAY", "wayland-0")])), NodeService::Autostart);
        assert_eq!(auto.resolve_with(&env(&[("DISPLAY", ":0")])), NodeService::Autostart);
        assert_eq!(auto.resolve_with(&env(&[("XDG_SESSION_TYPE", "wayland")])), NodeService::Autostart);
        assert_eq!(auto.resolve_with(&env(&[("XDG_SESSION_TYPE", "x11")])), NodeService::Autostart);
        for chosen in [NodeService::Systemd, NodeService::Autostart, NodeService::None] {
            assert_eq!(chosen.resolve_with(&env(&[("DISPLAY", ":0")])), chosen, "a choice is not overridden");
        }
        assert_eq!(NodeService::parse("systemd"), Some(NodeService::Systemd));
        assert_eq!(NodeService::parse("none"), Some(NodeService::None));
        assert_eq!(NodeService::parse("x"), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn the_node_service_has_a_unit_or_an_autostart_file_never_both() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout {
            root: dir.path().join("root"),
            config_dir: dir.path().join("config"),
            shortcut_dir: dir.path().join("applications"),
            bin_dir: dir.path().join("bin"),
            autostart_dir: dir.path().join("autostart"),
            unit_dir: dir.path().join("systemd"),
            icon_dir: dir.path().join("icons"),
        };
        let pkg = dir.path().join("pkg");
        fs::create_dir_all(&pkg).unwrap();
        for name in ["taco-node", "taco-tray"] {
            fs::write(pkg.join(name), b"x").unwrap();
        }
        let warn = |_: &str| {};
        let agents = AgentContext::default();
        let entries = default_entries("taco-node");
        let run = |mode| {
            let ctx = Context { layout: &layout, activate: false, warn: &warn, agents: &agents, node_service: mode };
            apply(&ctx, &pkg, &entries).unwrap()
        };
        let unit = layout.unit_dir.join("taco-node.service");
        let desktop = layout.autostart_dir.join("taco-tray.desktop");

        let applied = run(NodeService::Systemd);
        assert!(unit.is_file() && !desktop.exists());
        let record = applied.iter().find(|a| a.location == unit.to_string_lossy()).expect("recorded");
        assert_eq!(record.unit.as_deref(), Some("taco-node.service"));
        let text = fs::read_to_string(&unit).unwrap();
        let node = pkg.join("taco-node");
        let group = layout.config_dir.join("node");
        for line in [
            format!("ExecStart={} run --group-dir {}\n", node.display(), group.display()),
            format!("ConditionPathExists={}/group.state\n", group.display()),
            "Restart=on-failure\n".to_owned(),
            "WantedBy=default.target\n".to_owned(),
        ] {
            assert!(text.contains(&line), "{line:?} is missing from\n{text}");
        }

        let applied_desktop = run(NodeService::Autostart);
        assert!(desktop.is_file(), "the autostart file is written by the autostart mode");
        assert!(applied_desktop.iter().all(|a| a.unit.is_none()));

        let ctx =
            Context { layout: &layout, activate: false, warn: &warn, agents: &agents, node_service: NodeService::None };
        fs::remove_file(&desktop).unwrap();
        fs::remove_file(&unit).unwrap();
        let none = apply(&ctx, &pkg, &entries).unwrap();
        assert!(!unit.exists() && !desktop.exists(), "none writes neither");
        assert!(none.iter().all(|a| a.kind == "link"), "only the `taco-node` command is left");
    }

    #[cfg(not(windows))]
    #[test]
    fn exec_arguments_are_quoted_for_the_desktop_file() {
        assert_eq!(platform::exec_quote("/home/a/taco"), "/home/a/taco");
        assert_eq!(platform::exec_quote("/home/a b/taco"), "\"/home/a b/taco\"");
        assert_eq!(platform::exec_quote("100%"), "100%%");
        assert_eq!(platform::exec_quote("a$b"), r#""a\\$b""#);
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
            autostart_dir: dir.path().join("autostart"),
            unit_dir: dir.path().join("systemd"),
            icon_dir: Default::default(),
        };
        fs::create_dir_all(&layout.bin_dir).unwrap();
        fs::write(layout.bin_dir.join("taco"), b"mine").unwrap();
        let pkg = dir.path().join("pkg");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(pkg.join("taco"), b"x").unwrap();
        let warn = |_: &str| {};
        let agents = AgentContext::default();
        let ctx = Context {
            layout: &layout,
            activate: false,
            warn: &warn,
            agents: &agents,
            node_service: NodeService::Autostart,
        };
        let entries = vec![Entry {
            kind: EntryKind::Launcher,
            name: "taco".into(),
            exe: "taco".into(),
            title: None,
            args: vec![],
            when_exists: None,
            direct: false,
            wm_class: None,
            mime: vec![],
        }];
        assert!(apply(&ctx, &pkg, &entries).is_err());
        assert_eq!(fs::read(layout.bin_dir.join("taco")).unwrap(), b"mine");
    }

    /// Builds a minimal MS-SHLLINK `.lnk` buffer matching `mslnk`'s layout (LinkTargetIDList + StringData) with
    /// an arbitrary header `file_size`, for cross-platform tests of `parse_lnk` and `write_lnk_if_changed`.
    fn fake_mslnk_bytes(spec: &ShortcutSpec, file_size: u32) -> Vec<u8> {
        let mut flags: u32 = (1 << 0) | (1 << 3) | (1 << 7); // IDList | RelativePath | IsUnicode
        if spec.name.is_some() {
            flags |= 1 << 2;
        }
        if spec.working_dir.is_some() {
            flags |= 1 << 4;
        }
        if spec.arguments.is_some() {
            flags |= 1 << 5;
        }
        let mut out = vec![0u8; 0x4c];
        out[0..4].copy_from_slice(&0x4cu32.to_le_bytes());
        out[4..20].copy_from_slice(&[
            0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
        ]);
        out[20..24].copy_from_slice(&flags.to_le_bytes());
        out[52..56].copy_from_slice(&file_size.to_le_bytes());

        // LinkTargetIDList: Computer + Drive + FileEntry items.
        let mut idlist = Vec::new();
        // Computer item (20 bytes)
        idlist.extend_from_slice(&[
            0x14, 0x00, 0x1f, 0x50, 0xe0, 0x4f, 0xd0, 0x20, 0xea, 0x3a, 0x69, 0x10, 0xa2, 0xd8, 0x08, 0x00, 0x2b, 0x30,
            0x30, 0x9d,
        ]);
        let norm = spec.target.replace('/', "\\");
        let mut parts = norm.split('\\').filter(|s| !s.is_empty());
        let drive = parts.next().unwrap();
        let mut drive_item = [0u8; 25];
        drive_item[0..2].copy_from_slice(&25u16.to_le_bytes());
        drive_item[2] = 0x2f;
        let drive_str = format!("{drive}\\");
        drive_item[3..3 + drive_str.len()].copy_from_slice(drive_str.as_bytes());
        idlist.extend_from_slice(&drive_item);

        let rest: Vec<&str> = parts.collect();
        for (i, part) in rest.iter().enumerate() {
            let is_dir = i + 1 < rest.len();
            let unicode = !part.is_ascii();
            let kind = match (is_dir, unicode) {
                (true, false) => 0x31u8,
                (true, true) => 0x35u8,
                (false, false) => 0x32u8,
                (false, true) => 0x36u8,
            };
            let mut item = vec![0u8; 14];
            item[2] = kind;
            if unicode {
                for u in part.encode_utf16() {
                    item.extend_from_slice(&u.to_le_bytes());
                }
                item.extend_from_slice(&0u16.to_le_bytes());
            } else {
                item.extend_from_slice(part.as_bytes());
                item.push(0);
            }
            let len = item.len() as u16;
            item[0..2].copy_from_slice(&len.to_le_bytes());
            idlist.extend_from_slice(&item);
        }
        idlist.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(idlist.len() as u16).to_le_bytes());
        out.extend_from_slice(&idlist);

        let push_utf16 = |buf: &mut Vec<u8>, s: &str| {
            let units: Vec<u16> = s.encode_utf16().collect();
            buf.extend_from_slice(&(units.len() as u16).to_le_bytes());
            for u in units {
                buf.extend_from_slice(&u.to_le_bytes());
            }
        };
        if let Some(name) = &spec.name {
            push_utf16(&mut out, name);
        }
        push_utf16(&mut out, &format!("./{}", rest.last().copied().unwrap_or("taco.exe")));
        if let Some(wd) = &spec.working_dir {
            push_utf16(&mut out, wd);
        }
        if let Some(args) = &spec.arguments {
            push_utf16(&mut out, args);
        }
        out
    }

    /// Builds a minimal `.lnk` with a `LinkInfo` block (Unicode local base path), as `WScript.Shell` writes.
    fn fake_linkinfo_lnk_bytes(spec: &ShortcutSpec) -> Vec<u8> {
        let mut flags: u32 = (1 << 1) | (1 << 7); // LinkInfo | IsUnicode
        if spec.name.is_some() {
            flags |= 1 << 2;
        }
        if spec.working_dir.is_some() {
            flags |= 1 << 4;
        }
        if spec.arguments.is_some() {
            flags |= 1 << 5;
        }
        let mut out = vec![0u8; 0x4c];
        out[0..4].copy_from_slice(&0x4cu32.to_le_bytes());
        out[4..20].copy_from_slice(&[
            0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
        ]);
        out[20..24].copy_from_slice(&flags.to_le_bytes());

        // LinkInfo header (0x24 bytes) + ANSI base + ANSI suffix + UTF-16LE base + UTF-16LE suffix.
        let mut info = vec![0u8; 0x24];
        info[4..8].copy_from_slice(&0x24u32.to_le_bytes());
        info[8..12].copy_from_slice(&1u32.to_le_bytes()); // VolumeIDAndLocalBasePath
        let ansi_base_off = info.len() as u32;
        info.extend_from_slice(b"C:\\short\\taco.exe\0");
        let ansi_suffix_off = info.len() as u32;
        info.push(0);
        let uni_base_off = info.len() as u32;
        for u in spec.target.encode_utf16() {
            info.extend_from_slice(&u.to_le_bytes());
        }
        info.extend_from_slice(&0u16.to_le_bytes());
        let uni_suffix_off = info.len() as u32;
        info.extend_from_slice(&0u16.to_le_bytes());
        let info_len = info.len() as u32;
        info[0..4].copy_from_slice(&info_len.to_le_bytes());
        info[16..20].copy_from_slice(&ansi_base_off.to_le_bytes());
        info[24..28].copy_from_slice(&ansi_suffix_off.to_le_bytes());
        info[28..32].copy_from_slice(&uni_base_off.to_le_bytes());
        info[32..36].copy_from_slice(&uni_suffix_off.to_le_bytes());
        out.extend_from_slice(&info);

        let push_utf16 = |buf: &mut Vec<u8>, s: &str| {
            let units: Vec<u16> = s.encode_utf16().collect();
            buf.extend_from_slice(&(units.len() as u16).to_le_bytes());
            for u in units {
                buf.extend_from_slice(&u.to_le_bytes());
            }
        };
        if let Some(name) = &spec.name {
            push_utf16(&mut out, name);
        }
        if let Some(wd) = &spec.working_dir {
            push_utf16(&mut out, wd);
        }
        if let Some(args) = &spec.arguments {
            push_utf16(&mut out, args);
        }
        out
    }

    #[test]
    fn lnk_parser_reads_mslnk_and_linkinfo_and_skips_rewriting_unchanged_shortcuts() {
        let dir = tempfile::tempdir().unwrap();
        let lnk = dir.path().join("Taco.lnk");
        let want = ShortcutSpec {
            target: r"C:\Users\Alice\AppData\Local\Programs\Taco\stable\taco.exe".into(),
            name: Some("Taco".into()),
            working_dir: Some(r"C:\Users\Alice\Desktop".into()),
            arguments: None,
        };

        // Parse both mslnk-style (IDList) and WScript.Shell-style (LinkInfo, including non-ASCII path).
        let parsed = parse_lnk(&fake_mslnk_bytes(&want, 12_345)).expect("mslnk bytes parse");
        assert!(parsed.matches(&want));
        let unicode_spec = ShortcutSpec {
            target: r"C:\Users\Łukasz\AppData\Local\Programs\Taco\stable\taco.exe".into(),
            name: Some("Taco".into()),
            working_dir: Some(r"C:\Users\Łukasz\Desktop".into()),
            arguments: Some("--flag".into()),
        };
        assert_eq!(parse_lnk(&fake_mslnk_bytes(&unicode_spec, 99)), Some(unicode_spec.clone()));
        assert_eq!(parse_lnk(&fake_linkinfo_lnk_bytes(&unicode_spec)), Some(unicode_spec));
        assert_eq!(parse_lnk(b"not a shortcut"), None);

        // First write creates the file.
        let mut writes = 0usize;
        let wrote = write_lnk_if_changed(&lnk, &want, |p, s| {
            writes += 1;
            fs::write(p, fake_mslnk_bytes(s, 100)).unwrap();
            Ok(())
        })
        .unwrap();
        assert!(wrote);
        assert_eq!(writes, 1);

        // Set mtime far in the past to verify an unchanged update does not touch the file at all.
        let past = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        fs::File::options().write(true).open(&lnk).unwrap().set_modified(past).unwrap();

        // Same spec (even with different drive casing/trailing slash): not rewritten, mtime untouched.
        let same_case = ShortcutSpec {
            target: r"c:\users\alice\appdata\local\programs\taco\stable\taco.exe".into(),
            working_dir: Some(r"C:\Users\Alice\Desktop\".into()),
            ..want.clone()
        };
        let wrote = write_lnk_if_changed(&lnk, &same_case, |_, _| {
            writes += 1;
            Ok(())
        })
        .unwrap();
        assert!(!wrote, "unchanged shortcut must not be rewritten");
        assert_eq!(writes, 1);
        assert_eq!(fs::metadata(&lnk).unwrap().modified().unwrap(), past);

        // Any field change (target, working_dir, arguments, name) rewrites the shortcut.
        for changed in [
            ShortcutSpec {
                target: r"C:\Users\Alice\AppData\Local\Programs\Taco\packages\taco-editor\1.0.0\taco.exe".into(),
                ..want.clone()
            },
            ShortcutSpec { working_dir: Some(r"C:\Users\Alice".into()), ..want.clone() },
            ShortcutSpec { arguments: Some("--open".into()), ..want.clone() },
            ShortcutSpec { name: Some("Taco Editor".into()), ..want.clone() },
        ] {
            let before = writes;
            let wrote = write_lnk_if_changed(&lnk, &changed, |p, s| {
                writes += 1;
                fs::write(p, fake_mslnk_bytes(s, 200)).unwrap();
                Ok(())
            })
            .unwrap();
            assert!(wrote, "changed shortcut must be rewritten: {changed:?}");
            assert_eq!(writes, before + 1);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn linux_shortcut_uses_stable_path_and_skips_rewriting_when_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout {
            root: dir.path().join("root"),
            config_dir: dir.path().join("config"),
            shortcut_dir: dir.path().join("applications"),
            bin_dir: dir.path().join("bin"),
            autostart_dir: dir.path().join("autostart"),
            unit_dir: dir.path().join("systemd"),
            icon_dir: dir.path().join("icons"),
        };
        let v1 = dir.path().join("pkg-1");
        let v2 = dir.path().join("pkg-2");
        fs::create_dir_all(&v1).unwrap();
        fs::create_dir_all(&v2).unwrap();
        fs::write(v1.join("taco"), b"editor-v1").unwrap();
        fs::write(v2.join("taco"), b"editor-v2-longer").unwrap();

        let warn = |_: &str| {};
        let agents = AgentContext::default();
        let ctx = Context {
            layout: &layout,
            activate: false,
            warn: &warn,
            agents: &agents,
            node_service: NodeService::Autostart,
        };
        let shortcut_only: Vec<Entry> =
            default_entries("taco-editor").into_iter().filter(|e| e.kind == EntryKind::Shortcut).collect();

        let applied_v1 = apply(&ctx, &v1, &shortcut_only).unwrap();
        let stable = layout.stable_dir().join("taco");
        let desktop_path = layout.shortcut_dir.join("pl.taco.editor.desktop");
        assert_eq!(fs::read(&stable).unwrap(), b"editor-v1");
        assert!(applied_v1.iter().any(|a| a.location == stable.to_string_lossy()));
        let text = fs::read_to_string(&desktop_path).unwrap();
        assert!(text.contains(&format!("Exec={} %F\n", stable.display())), "{text}");

        // Move mtime into the past, then update to v2: stable binary changes, .desktop file is untouched.
        let past = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        fs::File::options().write(true).open(&desktop_path).unwrap().set_modified(past).unwrap();

        let applied_v2 = apply(&ctx, &v2, &shortcut_only).unwrap();
        assert_eq!(fs::read(&stable).unwrap(), b"editor-v2-longer");
        assert_eq!(applied_v1, applied_v2);
        assert_eq!(
            fs::metadata(&desktop_path).unwrap().modified().unwrap(),
            past,
            "unchanged .desktop file must not be rewritten on update"
        );

        // Changing the shortcut title rewrites the .desktop file.
        let mut renamed = shortcut_only.clone();
        renamed[0].title = Some("Taco Preview".into());
        apply(&ctx, &v2, &renamed).unwrap();
        assert_ne!(fs::metadata(&desktop_path).unwrap().modified().unwrap(), past);
        assert!(fs::read_to_string(&desktop_path).unwrap().contains("Name=Taco Preview\n"));

        remove(&ctx, &applied_v2).unwrap();
        assert!(!desktop_path.exists());
        assert!(!stable.exists());
        assert!(!layout.stable_dir().exists());
    }

    #[cfg(not(windows))]
    #[test]
    fn shortcut_falls_back_to_version_path_with_warning_when_stable_fails() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout {
            root: dir.path().join("root"),
            config_dir: dir.path().join("config"),
            shortcut_dir: dir.path().join("applications"),
            bin_dir: dir.path().join("bin"),
            autostart_dir: dir.path().join("autostart"),
            unit_dir: dir.path().join("systemd"),
            icon_dir: dir.path().join("icons"),
        };
        // Block `<root>/stable` with a regular file so `make_stable` fails.
        fs::create_dir_all(&layout.root).unwrap();
        fs::write(layout.stable_dir(), b"not a directory").unwrap();
        let pkg = dir.path().join("pkg");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(pkg.join("taco"), b"v1").unwrap();

        let warnings = std::cell::RefCell::new(Vec::<String>::new());
        let warn = |m: &str| warnings.borrow_mut().push(m.to_owned());
        let agents = AgentContext::default();
        let ctx = Context {
            layout: &layout,
            activate: false,
            warn: &warn,
            agents: &agents,
            node_service: NodeService::Autostart,
        };
        let shortcut_only: Vec<Entry> =
            default_entries("taco-editor").into_iter().filter(|e| e.kind == EntryKind::Shortcut).collect();

        let applied = apply(&ctx, &pkg, &shortcut_only).unwrap();
        assert!(!warnings.borrow().is_empty(), "a fallback warning is emitted");
        let desktop = fs::read_to_string(layout.shortcut_dir.join("pl.taco.editor.desktop")).unwrap();
        assert!(desktop.contains(&format!("Exec={} %F\n", pkg.join("taco").display())), "{desktop}");
        assert_eq!(applied.len(), 1, "only the .desktop file is recorded when stable failed");
    }

    #[cfg(windows)]
    #[test]
    fn windows_shortcut_uses_stable_path_and_skips_rewriting_when_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout {
            root: dir.path().join("root"),
            config_dir: dir.path().join("config"),
            shortcut_dir: dir.path().join("StartMenu"),
            bin_dir: dir.path().join("root").join("bin"),
            autostart_dir: PathBuf::new(),
            unit_dir: PathBuf::new(),
            icon_dir: PathBuf::new(),
        };
        let v1 = dir.path().join("pkg-1");
        let v2 = dir.path().join("pkg-2");
        fs::create_dir_all(&v1).unwrap();
        fs::create_dir_all(&v2).unwrap();
        fs::write(v1.join("taco.exe"), b"MZ-v1").unwrap();
        fs::write(v2.join("taco.exe"), b"MZ-v2-different-size").unwrap();

        let warn = |_: &str| {};
        let agents = AgentContext::default();
        let ctx =
            Context { layout: &layout, activate: false, warn: &warn, agents: &agents, node_service: NodeService::Auto };
        let shortcut_only: Vec<Entry> =
            default_entries("taco-editor").into_iter().filter(|e| e.kind == EntryKind::Shortcut).collect();

        let applied_v1 = apply(&ctx, &v1, &shortcut_only).unwrap();
        let stable = layout.stable_dir().join("taco.exe");
        let lnk = layout.shortcut_dir.join("Taco.lnk");
        assert_eq!(fs::read(&stable).unwrap(), b"MZ-v1");
        assert!(applied_v1.iter().any(|a| a.location == stable.to_string_lossy()));
        let parsed = parse_lnk(&fs::read(&lnk).unwrap()).expect("created .lnk parses");
        assert!(parsed.target.eq_ignore_ascii_case(&stable.to_string_lossy()), "target: {}", parsed.target);

        let past = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        fs::File::options().write(true).open(&lnk).unwrap().set_modified(past).unwrap();

        let applied_v2 = apply(&ctx, &v2, &shortcut_only).unwrap();
        assert_eq!(fs::read(&stable).unwrap(), b"MZ-v2-different-size");
        assert_eq!(applied_v1, applied_v2);
        assert_eq!(
            fs::metadata(&lnk).unwrap().modified().unwrap(),
            past,
            "unchanged .lnk must not be rewritten when exe size changes"
        );

        remove(&ctx, &applied_v2).unwrap();
        assert!(!lnk.exists());
        assert!(!stable.exists());
        assert!(!layout.stable_dir().exists());
    }
}
