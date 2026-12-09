//! Where things go. Everything is per user.
//!
//! Windows: the root is `%LOCALAPPDATA%\Programs\Taco`, the Start menu folder is under `%APPDATA%`.
//! Linux: the root is `$XDG_DATA_HOME/taco` or `~/.local/share/taco`, launchers go to `~/.local/bin`,
//! `.desktop` files to `$XDG_DATA_HOME/applications`, icons to `$XDG_DATA_HOME/icons`, autostart files to
//! `$XDG_CONFIG_HOME/autostart`.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

#[derive(Debug, Clone)]
pub struct Layout {
    pub root: PathBuf,
    /// The editor's settings folder (`TACO_CONFIG_DIR`, `%APPDATA%\Taco`, `$XDG_CONFIG_HOME/taco`, `~/.config/taco`).
    pub config_dir: PathBuf,
    /// Windows: the Start menu `Programs` folder. Linux: `~/.local/share/applications`.
    pub shortcut_dir: PathBuf,
    /// Linux: `~/.local/bin`. Windows: `<root>\bin`, the folder that gets the PATH entry (command shims and the
    /// copy of the installer).
    pub bin_dir: PathBuf,
    /// Linux: `$XDG_CONFIG_HOME/autostart`, where the desktop session starts programs at login (the tray writes
    /// its own `taco-tray.desktop` there too). Windows: unused (the `Run` key).
    pub autostart_dir: PathBuf,
    /// Linux: `$XDG_CONFIG_HOME/systemd/user`, where the node service of a machine without a graphical session goes.
    /// Windows: unused.
    pub unit_dir: PathBuf,
    /// Linux: `$XDG_DATA_HOME/icons`, the icon theme folders (`hicolor/<size>/apps`) of the launchers. Windows: unused.
    pub icon_dir: PathBuf,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

impl Layout {
    /// The layout of this user. `root` replaces the default install folder.
    pub fn detect(root: Option<&Path>) -> Result<Layout> {
        let layout = if cfg!(windows) { Self::windows(root) } else { Self::linux(root) };
        layout.ok_or_else(|| Error::Other("cannot find the user's folders (HOME or LOCALAPPDATA is not set)".into()))
    }

    fn windows(root: Option<&Path>) -> Option<Layout> {
        let local = env_path("LOCALAPPDATA")?;
        let roaming = env_path("APPDATA")?;
        Some(Layout {
            root: root.map(Path::to_path_buf).unwrap_or_else(|| local.join("Programs").join("Taco")),
            config_dir: env_path("TACO_CONFIG_DIR").unwrap_or_else(|| roaming.join("Taco")),
            shortcut_dir: roaming.join("Microsoft").join("Windows").join("Start Menu").join("Programs"),
            bin_dir: root.map(Path::to_path_buf).unwrap_or_else(|| local.join("Programs").join("Taco")).join("bin"),
            autostart_dir: PathBuf::new(),
            unit_dir: PathBuf::new(),
            icon_dir: PathBuf::new(),
        })
    }

    fn linux(root: Option<&Path>) -> Option<Layout> {
        let home = env_path("HOME")?;
        let data = env_path("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local").join("share"));
        let config = env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        Some(Layout {
            root: root.map(Path::to_path_buf).unwrap_or_else(|| data.join("taco")),
            config_dir: env_path("TACO_CONFIG_DIR").unwrap_or_else(|| config.join("taco")),
            shortcut_dir: data.join("applications"),
            bin_dir: home.join(".local").join("bin"),
            autostart_dir: config.join("autostart"),
            unit_dir: config.join("systemd").join("user"),
            icon_dir: data.join("icons"),
        })
    }

    pub fn state_file(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.root.join(".lock")
    }

    pub fn packages_dir(&self) -> PathBuf {
        self.root.join("packages")
    }

    pub fn package_dir(&self, id: &str, version: &str) -> PathBuf {
        self.packages_dir().join(id).join(version)
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.root.join("cache")
    }

    /// Programs launched through a path that stays the same across updates (`<root>/stable/<name>`):
    /// shortcuts (Windows Start menu `.lnk` and Linux `.desktop`, so Windows does not treat every update as a
    /// newly installed program) and Windows autostart programs (so Windows Firewall approvals stay bound to the
    /// path). Each is a hard link (or a copy) of the current version's file.
    pub fn stable_dir(&self) -> PathBuf {
        self.root.join("stable")
    }

    /// The folder of the installer's own copy (the program that the uninstall entry starts).
    pub fn installer_dir(&self) -> PathBuf {
        self.root.join("bin")
    }

    /// The installer package, one folder per version: `installer/<version>`.
    pub fn installer_packages_dir(&self) -> PathBuf {
        self.root.join("installer")
    }

    pub fn installer_version_dir(&self, version: &str) -> PathBuf {
        self.installer_packages_dir().join(version)
    }
}
