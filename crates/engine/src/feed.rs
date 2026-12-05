//! The signed feed: parsing, the Ed25519 signature check, expiry and the anti-rollback check.

use std::collections::BTreeMap;

use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::error::{Error, Result};
use crate::keys::hex_decode;

/// The target triple of this build, as the feed names it.
pub fn host_triple() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "aarch64-unknown-linux-gnu"
    } else {
        "unsupported"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Feed {
    pub format: u32,
    pub channel: String,
    pub published: String,
    pub expires: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installer: Option<InstallerInfo>,
    /// Hex public keys that may sign the next feeds. The feed is signed by a key that is already trusted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next_keys: Vec<String>,
    #[serde(default)]
    pub packages: Vec<Package>,
    #[serde(default)]
    pub workloads: Vec<Workload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallerInfo {
    pub version: String,
    #[serde(default)]
    pub packages: BTreeMap<String, Target>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub depends: Vec<String>,
    #[serde(default)]
    pub targets: BTreeMap<String, Target>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Target {
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
    /// The size of the unpacked files, when the feed knows it; the window shows it as the disk size.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unpacked: u64,
    /// `zip` or `tar.zst`; taken from the end of the URL when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<String>,
    /// What the package needs from the system. When absent, the installer uses the defaults of the package id
    /// (see `entries::default_entries`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<Entry>>,
}

/// One system entry, from the fixed list the installer knows. Nothing in a package is executed to make it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: EntryKind,
    /// The name of the shortcut, launcher, registry value or unit.
    pub name: String,
    /// The program, relative to the package folder.
    pub exe: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// A path that has to exist for an autostart program to start. Feeds of installers before 2026-12-05 used it for
    /// the `ConditionPathExists` of a systemd unit; nothing reads it now (the tray finds its group by itself).
    /// `{config}` in it, and in `args`, is the settings folder of Taco.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_exists: Option<String>,
    /// Windows launcher only: put the program itself in `bin` (a hard link, or a copy across volumes) instead of a
    /// `.cmd` shim. Programs that other programs start by name without an extension (a language server that the
    /// editor starts as `rust-analyzer`) are found only as `.exe`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub direct: bool,
    /// Linux shortcut only: the window class (X11) or application id (Wayland) that the program's window has, as
    /// `StartupWMClass`, so that the shell groups the window under the launcher and its icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wm_class: Option<String>,
    /// Linux shortcut only: the MIME types the program opens (`MimeType`); the command then takes the files or
    /// folders as arguments (`%F`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mime: Vec<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    /// Start-menu shortcut (Windows), `.desktop` file (Linux).
    Shortcut,
    /// A command on the PATH: a launcher in `~/.local/bin` (Linux). Windows: phase I2.
    Launcher,
    /// Start of the program at login: the HKCU `Run` key (Windows), an XDG autostart file (Linux).
    Autostart,
    /// An agent kind of the node: the `[agents.kinds.<name>]` entry of `machine.toml`, run by the node with the
    /// agent's own program. `exe` is that program, `args` follow it. See `agents`.
    Agent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workload {
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub packages: Vec<String>,
}

impl Feed {
    pub fn package(&self, id: &str) -> Option<&Package> {
        self.packages.iter().find(|p| p.id == id)
    }

    pub fn workload(&self, id: &str) -> Option<&Workload> {
        self.workloads.iter().find(|w| w.id == id)
    }

    /// The signature check, then the parse, the format check and the expiry check, in that order, so
    /// nothing in unsigned bytes is interpreted beyond the signature itself.
    pub fn parse_verified(bytes: &[u8], signature: &[u8], keys: &[VerifyingKey], now: OffsetDateTime) -> Result<Feed> {
        verify_signature(bytes, signature, keys)?;
        let feed: Feed = serde_json::from_slice(bytes).map_err(|e| Error::Feed(e.to_string()))?;
        if feed.format != 1 {
            return Err(Error::Feed(format!(
                "format {} is not supported (this installer reads format 1)",
                feed.format
            )));
        }
        feed.validate()?;
        let expires = parse_time(&feed.expires)?;
        if expires <= now {
            return Err(Error::FeedExpired { expires: feed.expires.clone() });
        }
        parse_time(&feed.published)?;
        Ok(feed)
    }

    fn validate(&self) -> Result<()> {
        for p in &self.packages {
            semver::Version::parse(&p.version)
                .map_err(|e| Error::Feed(format!("package {} has version {:?}: {e}", p.id, p.version)))?;
            for t in p.targets.values() {
                let ok = t.sha256.len() == 64 && hex_decode(&t.sha256).is_some();
                if !ok {
                    return Err(Error::Feed(format!("package {} has a sha256 that is not 64 hex digits", p.id)));
                }
            }
        }
        Ok(())
    }
}

/// Whether `offered` is a newer version than `have`; versions that are not semver are newer when they differ.
pub fn version_newer(offered: &str, have: &str) -> bool {
    match (semver::Version::parse(offered), semver::Version::parse(have)) {
        (Ok(a), Ok(b)) => a > b,
        _ => offered != have,
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

pub fn parse_time(text: &str) -> Result<OffsetDateTime> {
    OffsetDateTime::parse(text, &Rfc3339).map_err(|e| Error::Feed(format!("time {text:?}: {e}")))
}

/// The signature file holds 64 raw bytes, or the same bytes as 128 hex digits, or as base64.
pub fn parse_signature(raw: &[u8]) -> Result<Signature> {
    let bytes: Vec<u8> = if raw.len() == 64 {
        raw.to_vec()
    } else {
        let text = std::str::from_utf8(raw).map_err(|_| Error::BadSignatureFile("neither 64 bytes nor text".into()))?;
        let text = text.trim();
        match hex_decode(text) {
            Some(b) if b.len() == 64 => b,
            _ => base64::engine::general_purpose::STANDARD
                .decode(text)
                .map_err(|_| Error::BadSignatureFile("not hex and not base64".into()))?,
        }
    };
    let array: [u8; 64] =
        bytes.try_into().map_err(|_| Error::BadSignatureFile("an Ed25519 signature is 64 bytes".into()))?;
    Ok(Signature::from_bytes(&array))
}

pub fn verify_signature(bytes: &[u8], signature: &[u8], keys: &[VerifyingKey]) -> Result<()> {
    let sig = parse_signature(signature)?;
    if keys.iter().any(|k| k.verify_strict(bytes, &sig).is_ok()) { Ok(()) } else { Err(Error::BadSignature) }
}

/// Refuses a feed that is older than the newest one seen on its channel.
pub fn check_not_older(feed: &Feed, seen: Option<&str>) -> Result<()> {
    if let Some(seen) = seen
        && parse_time(&feed.published)? < parse_time(seen)?
    {
        return Err(Error::FeedRollback {
            channel: feed.channel.clone(),
            published: feed.published.clone(),
            seen: seen.to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{FeedSpec, TestKey};

    fn now() -> OffsetDateTime {
        parse_time("2026-12-02T12:00:00Z").unwrap()
    }

    fn signed(spec: &FeedSpec, key: &TestKey) -> (Vec<u8>, Vec<u8>) {
        let bytes = spec.to_json();
        let sig = key.sign(&bytes);
        (bytes, sig)
    }

    #[test]
    fn a_signed_feed_parses() {
        let key = TestKey::new(1);
        let (b, s) = signed(&FeedSpec::new("stable"), &key);
        let feed = Feed::parse_verified(&b, &s, &[key.verifying()], now()).unwrap();
        assert_eq!(feed.channel, "stable");
    }

    #[test]
    fn signature_forms() {
        let key = TestKey::new(1);
        let b = FeedSpec::new("stable").to_json();
        let raw = key.sign(&b);
        let hex = crate::keys::hex_encode(&raw).into_bytes();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&raw).into_bytes();
        for s in [raw, hex, b64] {
            Feed::parse_verified(&b, &s, &[key.verifying()], now()).unwrap();
        }
    }

    #[test]
    fn another_key_or_a_changed_byte_fails() {
        let key = TestKey::new(1);
        let other = TestKey::new(2);
        let (mut b, s) = signed(&FeedSpec::new("stable"), &key);
        assert!(matches!(Feed::parse_verified(&b, &s, &[other.verifying()], now()), Err(Error::BadSignature)));
        b.push(b' ');
        assert!(matches!(Feed::parse_verified(&b, &s, &[key.verifying()], now()), Err(Error::BadSignature)));
    }

    #[test]
    fn a_garbage_signature_file_is_reported() {
        let key = TestKey::new(1);
        let b = FeedSpec::new("stable").to_json();
        assert!(matches!(
            Feed::parse_verified(&b, b"nonsense", &[key.verifying()], now()),
            Err(Error::BadSignatureFile(_))
        ));
    }

    #[test]
    fn an_expired_feed_is_refused() {
        let key = TestKey::new(1);
        let mut spec = FeedSpec::new("stable");
        spec.expires = "2026-12-01T00:00:00Z".into();
        let (b, s) = signed(&spec, &key);
        assert!(matches!(Feed::parse_verified(&b, &s, &[key.verifying()], now()), Err(Error::FeedExpired { .. })));
    }

    #[test]
    fn an_older_feed_than_seen_is_refused() {
        let key = TestKey::new(1);
        let (b, s) = signed(&FeedSpec::new("stable"), &key);
        let feed = Feed::parse_verified(&b, &s, &[key.verifying()], now()).unwrap();
        assert!(check_not_older(&feed, None).is_ok());
        assert!(check_not_older(&feed, Some(&feed.published)).is_ok());
        assert!(check_not_older(&feed, Some("2099-12-02T12:00:01Z")).is_err());
        assert!(check_not_older(&feed, Some("2026-12-01T00:00:00Z")).is_ok());
    }

    #[test]
    fn a_future_format_is_refused() {
        let key = TestKey::new(1);
        let mut spec = FeedSpec::new("stable");
        spec.format = 2;
        let (b, s) = signed(&spec, &key);
        assert!(matches!(Feed::parse_verified(&b, &s, &[key.verifying()], now()), Err(Error::Feed(_))));
    }
}
