//! `state.json`: what is installed, the checksums of its files, the system entries made for it, and what the
//! installer has seen of the feed. It is replaced atomically (write a temporary file, then rename), so the
//! switch to a new version is the moment the rename happens.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};
use crate::feed::Entry;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default = "one")]
    pub format: u32,
    /// The channel the installer follows. `None` means `DEFAULT_CHANNEL`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// The `published` time of the newest feed seen, per channel (the anti-rollback record).
    #[serde(default)]
    pub seen: BTreeMap<String, String>,
    /// Keys that a verified feed named as the next signing keys.
    #[serde(default)]
    pub next_keys: Vec<String>,
    /// The workloads that were ticked, with their packages as they were then, for the export. Removing one
    /// package of a workload drops the workload from here; the other packages stay installed as single ones.
    #[serde(default)]
    pub workloads: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub packages: BTreeMap<String, Installed>,
    /// The installer's own package (`installer` block of the feed), in `installer/<version>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installer: Option<Installed>,
    /// The server and model chosen for the Kilo agent. The key, when there is one, is only in `machine.toml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kilo: Option<crate::agents::KiloChoice>,
    /// The provider, endpoint and model chosen for Taco's agent. The key, when there is one, is only in `machine.toml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taco_agent: Option<crate::agents::TacoChoice>,
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Installed {
    pub current: Version,
    /// The version before the last switch, kept as the rollback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Version>,
    /// Asked for by the user (directly or through a workload), as opposed to pulled in as a dependency.
    pub explicit: bool,
}

/// One installed version of a package, with what is needed to check, repair and remove it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version {
    pub version: String,
    pub title: String,
    pub depends: Vec<String>,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<String>,
    /// sha256 of every file, by path relative to the package folder.
    pub files: BTreeMap<String, String>,
    /// The entries the package declared, kept so that they can be made again after a switch or a repair.
    #[serde(default)]
    pub entries: Vec<Entry>,
    /// What was actually created for them: file paths or registry values.
    #[serde(default)]
    pub applied: Vec<Applied>,
    /// Release notes address from the feed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    /// `file`, `link` or `registry`.
    pub kind: String,
    /// The path of the file, or `HKCU\...\Key` plus the value name after a `|`.
    pub location: String,
    /// The systemd unit name, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

impl State {
    pub fn load(path: &Path) -> Result<State> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| Error::State { path: path.to_path_buf(), message: e.to_string() }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(Error::io(format!("read {}", path.display()), e)),
        }
    }

    /// Writes the file next to the real one and renames it over it.
    pub fn save(&self, path: &Path) -> Result<()> {
        let tmp = path.with_extension("json.tmp");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).ctx(|| format!("create {}", dir.display()))?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| Error::Other(e.to_string()))?;
        {
            let mut f = File::create(&tmp).ctx(|| format!("create {}", tmp.display()))?;
            f.write_all(&bytes).ctx(|| format!("write {}", tmp.display()))?;
            f.sync_all().ctx(|| format!("sync {}", tmp.display()))?;
        }
        fs::rename(&tmp, path).ctx(|| format!("replace {}", path.display()))
    }

    pub fn channel_or_default(&self) -> &str {
        self.channel.as_deref().unwrap_or(crate::DEFAULT_CHANNEL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(v: &str) -> Version {
        Version {
            version: v.into(),
            title: "t".into(),
            depends: vec![],
            url: "http://example.com/a.zip".into(),
            sha256: "0".repeat(64),
            size: 1,
            archive: None,
            files: BTreeMap::from([("a".to_string(), "b".to_string())]),
            entries: vec![],
            applied: vec![],
            notes: None,
        }
    }

    #[test]
    fn missing_file_is_an_empty_state() {
        let dir = tempfile::tempdir().unwrap();
        let s = State::load(&dir.path().join("state.json")).unwrap();
        assert!(s.packages.is_empty());
    }

    #[test]
    fn save_and_load_round_trip_without_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let mut s = State::default();
        s.packages.insert(
            "p".into(),
            Installed { current: version("1.0.0"), previous: Some(version("0.9.0")), explicit: true },
        );
        s.save(&path).unwrap();
        let back = State::load(&path).unwrap();
        assert_eq!(back.packages["p"].previous.as_ref().unwrap().version, "0.9.0");
        assert!(!dir.path().join("state.json.tmp").exists());
    }

    #[test]
    fn a_broken_file_is_reported_with_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        fs::write(&path, "{ nope").unwrap();
        assert!(matches!(State::load(&path), Err(Error::State { .. })));
    }
}
