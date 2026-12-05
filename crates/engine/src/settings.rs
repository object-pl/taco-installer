//! The installer's own settings, kept in `installer.json` in the settings folder of Taco: the channel to follow,
//! an HTTP proxy, and whether downloaded archives are kept. The window writes them; the command line reads them
//! as defaults, so a proxy set in the window also applies to a script.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};
use crate::installer::Options;
use crate::paths::Layout;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// `stable` or `preview`. `None` follows the channel of the last install.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// `http://host:port`. `None` leaves it to the `HTTPS_PROXY` and `HTTP_PROXY` variables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    #[serde(default)]
    pub keep_downloads: bool,
}

impl Settings {
    pub fn path(layout: &Layout) -> PathBuf {
        layout.config_dir.join("installer.json")
    }

    /// The saved settings; defaults when the file is missing or cannot be read.
    pub fn load(layout: &Layout) -> Settings {
        fs::read(Self::path(layout)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, layout: &Layout) -> Result<()> {
        let path = Self::path(layout);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).ctx(|| format!("create {}", dir.display()))?;
        }
        let mut text = serde_json::to_string_pretty(self).map_err(|e| Error::Other(e.to_string()))?;
        text.push('\n');
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, text).ctx(|| format!("write {}", tmp.display()))?;
        fs::rename(&tmp, &path).ctx(|| format!("replace {}", path.display()))
    }

    /// Fills what `opts` leaves open: the channel, the proxy and keeping downloads. What the caller set (a command
    /// line option) wins.
    pub fn apply(&self, opts: &mut Options) {
        if opts.channel.is_none() {
            opts.channel = self.channel.clone();
        }
        if opts.proxy.is_none() {
            opts.proxy = self.proxy.clone();
        }
        opts.keep_downloads |= self.keep_downloads;
    }
}

/// `opts` with the saved settings of the install folder it names filled in.
pub fn with_saved(mut opts: Options) -> Options {
    if let Ok(layout) = Layout::detect(opts.root.as_deref()) {
        Settings::load(&layout).apply(&mut opts);
    }
    opts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_settings_fill_only_what_is_open() {
        let s = Settings {
            channel: Some("preview".into()),
            proxy: Some("http://192.0.2.1:3128".into()),
            keep_downloads: true,
        };
        let mut o = Options { channel: Some("stable".into()), ..Options::default() };
        s.apply(&mut o);
        assert_eq!(o.channel.as_deref(), Some("stable"));
        assert_eq!(o.proxy.as_deref(), Some("http://192.0.2.1:3128"));
        assert!(o.keep_downloads);
    }

    #[test]
    fn settings_round_trip_and_a_missing_file_is_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout {
            root: dir.path().join("root"),
            config_dir: dir.path().join("config"),
            shortcut_dir: dir.path().join("apps"),
            bin_dir: dir.path().join("bin"),
            autostart_dir: dir.path().join("units"),
            unit_dir: dir.path().join("systemd"),
            icon_dir: Default::default(),
        };
        assert_eq!(Settings::load(&layout), Settings::default());
        let s = Settings { channel: Some("preview".into()), proxy: None, keep_downloads: true };
        s.save(&layout).unwrap();
        assert_eq!(Settings::load(&layout), s);
    }
}
