//! The world of one scenario: a machine in a temporary folder, a signed feed on a local server, and the
//! result of the last command.

use std::path::{Path, PathBuf};
use std::process::Command;

use cucumber::World;
use taco_installer_engine::testkit::{FeedServer, FeedSpec, PackageSpec, TestKey};

pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

pub struct InstallerWorld {
    pub tmp: tempfile::TempDir,
    pub server: FeedServer,
    pub key: TestKey,
    pub channel: String,
    pub spec: Option<FeedSpec>,
    /// Days after 2026-12-02 of the newest feed published so far.
    pub day: i64,
    pub last: Option<Output>,
}

impl std::fmt::Debug for InstallerWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstallerWorld").field("tmp", &self.tmp.path()).finish_non_exhaustive()
    }
}

impl World for InstallerWorld {
    type Error = std::convert::Infallible;

    async fn new() -> Result<Self, Self::Error> {
        let world = InstallerWorld {
            tmp: tempfile::tempdir().expect("a temporary folder"),
            server: FeedServer::start(),
            key: TestKey::new(1),
            channel: "stable".into(),
            spec: None,
            day: 0,
            last: None,
        };
        #[cfg(windows)]
        world.clear_registry();
        Ok(world)
    }
}

impl Drop for InstallerWorld {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.clear_registry();
    }
}

fn published(day: i64) -> String {
    // 2026-12-02 plus `day` days, at noon. December 2026 has 31 days; scenarios stay well inside it.
    let d = 2 + day;
    if (1..=31).contains(&d) { format!("2026-12-{d:02}T12:00:00Z") } else { format!("2027-01-{:02}T12:00:00Z", d - 31) }
}

impl InstallerWorld {
    pub fn root(&self) -> PathBuf {
        self.tmp.path().join("root")
    }

    pub fn work_dir(&self) -> PathBuf {
        let d = self.tmp.path().join("work");
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    pub fn config_dir(&self) -> PathBuf {
        self.tmp.path().join("config")
    }

    pub fn home(&self) -> PathBuf {
        self.tmp.path().join("home")
    }

    /// Where `.desktop` files (Linux) or Start menu shortcuts (Windows) go.
    pub fn shortcut_dir(&self) -> PathBuf {
        if cfg!(windows) {
            self.tmp.path().join("roaming").join("Microsoft").join("Windows").join("Start Menu").join("Programs")
        } else {
            self.home().join(".local").join("share").join("applications")
        }
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.home().join(".local").join("bin")
    }

    pub fn unit_dir(&self) -> PathBuf {
        self.home().join(".config").join("systemd").join("user")
    }

    pub fn package_dir(&self, id: &str, version: &str) -> PathBuf {
        self.root().join("packages").join(id).join(version)
    }

    pub fn state(&self) -> serde_json::Value {
        let text = std::fs::read_to_string(self.root().join("state.json")).unwrap_or_else(|_| "{}".into());
        serde_json::from_str(&text).expect("state.json is JSON")
    }

    fn feed_url(&self) -> String {
        format!("{}/{}.json", self.server.base_url(), self.channel)
    }

    /// Publishes a feed with the editor workload, `day` days after the first one.
    pub fn publish_editor(&mut self, version: &str, day: i64) {
        let mut spec = FeedSpec::with_editor_workload(&self.channel, version);
        spec.published = published(day);
        self.day = self.day.max(day);
        if let Some(old) = &self.spec {
            // Packages added by `the feed also offers` stay in the feed.
            let extra: Vec<PackageSpec> =
                old.packages.iter().filter(|p| p.id != "taco-editor" && p.id != "taco-node").cloned().collect();
            spec.packages.extend(extra);
        }
        spec.publish(&self.server, &self.key);
        self.spec = Some(spec);
    }

    /// Publishes the current spec again, after `change` altered it.
    pub fn republish(&mut self, key: Option<&TestKey>, change: impl FnOnce(&mut FeedSpec)) {
        let spec = self.spec.as_mut().expect("a feed was published first");
        change(spec);
        spec.publish(&self.server, key.unwrap_or(&self.key));
    }

    pub fn next_day(&mut self) -> i64 {
        self.day += 1;
        self.day
    }

    pub fn earlier_day(&self) -> i64 {
        // Older than every feed published so far, which all are at day 0 or later.
        -1
    }

    pub fn published(&self, day: i64) -> String {
        published(day)
    }

    /// Runs the installer with the machine's folders and the test feed.
    pub fn run(&mut self, args: &[String]) {
        // TACO_INSTALLER_EXE lets a test binary built elsewhere (the Windows VM) find the program next to it.
        let exe = std::env::var_os("TACO_INSTALLER_EXE").unwrap_or_else(|| env!("CARGO_BIN_EXE_taco-installer").into());
        let mut cmd = Command::new(exe);
        cmd.args(args)
            .arg("--root")
            .arg(self.root())
            .arg("--feed-url")
            .arg(self.feed_url())
            .arg("--feed-key")
            .arg(self.key.public_hex())
            .arg("--no-activate")
            .current_dir(self.work_dir())
            .env("TACO_CONFIG_DIR", self.config_dir());
        if cfg!(windows) {
            cmd.env("LOCALAPPDATA", self.tmp.path().join("local")).env("APPDATA", self.tmp.path().join("roaming"));
        } else {
            cmd.env("HOME", self.home()).env_remove("XDG_DATA_HOME").env_remove("XDG_CONFIG_HOME");
        }
        let out = cmd.output().expect("the installer starts");
        self.last = Some(Output {
            success: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        });
    }

    #[cfg(windows)]
    pub fn clear_registry(&self) {
        for args in [
            vec!["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "TacoNode", "/f"],
            vec!["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Taco", "/f"],
        ] {
            let _ = Command::new("reg").args(args).output();
        }
    }
}

pub fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}
