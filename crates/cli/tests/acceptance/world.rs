//! The world of one scenario: a machine in a temporary folder, a signed feed on a local server, and the
//! result of the last command.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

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
    /// Programs a step started (a running editor); they end with the scenario.
    pub children: Vec<Child>,
    /// Let the installer start and stop programs.
    pub activate: bool,
    /// The name of the autostart entry of a long-running test node (an autostart file or a Run value).
    pub node_entry: Option<String>,
    /// Extra environment for the next commands.
    pub env: Vec<(String, String)>,
    /// Linux: the value of `--node-service` for the next commands. The scenarios of the autostart file run with
    /// `autostart` whatever session the tests run in; `auto` lets the session variables decide.
    pub node_service: String,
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
            children: Vec::new(),
            activate: false,
            node_entry: None,
            env: Vec::new(),
            node_service: "autostart".into(),
        };
        #[cfg(windows)]
        world.clear_registry();
        Ok(world)
    }
}

impl Drop for InstallerWorld {
    fn drop(&mut self) {
        for c in &mut self.children {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(name) = &self.node_entry {
            #[cfg(not(windows))]
            {
                // The stand-in node of the scenario, if the installer started one that is still running.
                let _ = name;
                let pids: Vec<String> = taco_installer_engine::process::running_in(&self.root().join("packages"))
                    .iter()
                    .map(|r| r.pid.to_string())
                    .collect();
                if !pids.is_empty() {
                    let _ = Command::new("kill").arg("-KILL").args(&pids).output();
                }
            }
            #[cfg(windows)]
            {
                let _ = Command::new("taskkill").args(["/F", "/IM", &format!("{name}.exe")]).output();
                let _ = Command::new("reg")
                    .args(["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", name, "/f"])
                    .output();
            }
        }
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

    pub fn autostart_dir(&self) -> PathBuf {
        self.home().join(".config").join("autostart")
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

    /// The program `taco-installer`. TACO_INSTALLER_EXE lets a test binary built elsewhere (the Windows VM) find
    /// the program next to it.
    pub fn installer_exe() -> PathBuf {
        std::env::var_os("TACO_INSTALLER_EXE")
            .map(PathBuf::from)
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_taco-installer").into())
    }

    /// The bootstrapper. TACO_SETUP_EXE, else `taco-setup` next to the test binaries, built when it is not there.
    pub fn setup_exe() -> PathBuf {
        if let Some(p) = std::env::var_os("TACO_SETUP_EXE") {
            return p.into();
        }
        let name = if cfg!(windows) { "taco-setup.exe" } else { "taco-setup" };
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("target"));
        let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
        let path = target.join(profile).join(name);
        if !path.is_file() {
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let mut build = Command::new(cargo);
            build.args(["build", "-p", "taco-setup"]);
            if !cfg!(debug_assertions) {
                build.arg("--release");
            }
            let status = build.status().expect("cargo runs");
            assert!(status.success(), "cargo build -p taco-setup failed");
        }
        path
    }

    /// Runs the installer with the machine's folders and the test feed.
    pub fn run(&mut self, args: &[String]) {
        self.run_exe(Self::installer_exe(), args);
    }

    /// Runs `exe` (the installer or the bootstrapper) with the machine's folders and the test feed.
    pub fn run_exe(&mut self, exe: PathBuf, args: &[String]) {
        let mut cmd = Command::new(exe);
        cmd.args(args)
            .arg("--root")
            .arg(self.root())
            .arg("--feed-url")
            .arg(self.feed_url())
            .arg("--feed-key")
            .arg(self.key.public_hex())
            .current_dir(self.work_dir())
            .env("TACO_CONFIG_DIR", self.config_dir());
        if !self.activate {
            cmd.arg("--no-activate");
        }
        if cfg!(windows) {
            cmd.env("LOCALAPPDATA", self.tmp.path().join("local")).env("APPDATA", self.tmp.path().join("roaming"));
        } else {
            // The session of the tests is a console (no display) unless a scenario says otherwise.
            cmd.arg("--node-service")
                .arg(&self.node_service)
                .env("HOME", self.home())
                .env_remove("XDG_DATA_HOME")
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("WAYLAND_DISPLAY")
                .env_remove("DISPLAY")
                .env("XDG_SESSION_TYPE", "tty");
        }
        for (k, v) in &self.env {
            cmd.env(k, v);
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
        // The folder of this machine's launchers leaves the user's Path, whatever the scenario did.
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
        use winreg::types::{FromRegValue, ToRegValue};
        let ours = self.tmp.path().to_string_lossy().to_lowercase();
        if let Ok(key) =
            RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Environment", KEY_READ | KEY_SET_VALUE)
            && let Ok(raw) = key.get_raw_value("Path")
        {
            let vtype = raw.vtype.clone();
            let text = String::from_reg_value(&raw).unwrap_or_default();
            let kept: Vec<&str> = text.split(';').filter(|p| !p.to_lowercase().starts_with(&ours)).collect();
            if kept.len() != text.split(';').count() {
                let mut value = kept.join(";").to_reg_value();
                value.vtype = vtype;
                let _ = key.set_raw_value("Path", &value);
            }
        }
    }

    /// Starts a long-running program as the editor of `version`: its file is inside the package folder, so the
    /// installer sees the editor as running. The scenario ends it.
    pub fn start_editor(&mut self, version: &str) {
        let dir = self.package_dir("taco-editor", version);
        std::fs::create_dir_all(&dir).unwrap();
        let (bytes, args) = long_program();
        let exe = dir.join(if cfg!(windows) { "running-editor.exe" } else { "running-editor" });
        std::fs::write(&exe, bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let child = Command::new(&exe)
            .args(args)
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("the editor stand-in starts");
        self.children.push(child);
        // Linux needs a moment for /proc/<pid>/exe to name the new file; Windows lists the process at once.
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    pub fn stop_children(&mut self) {
        for c in &mut self.children {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.children.clear();
    }
}

pub fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// A program that runs until it is killed, with its arguments: `sleep` on Linux, `ping -t` on Windows.
pub fn long_program() -> (Vec<u8>, Vec<String>) {
    if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        (
            std::fs::read(Path::new(&root).join("System32").join("ping.exe")).expect("ping.exe"),
            vec!["-t".into(), "127.0.0.1".into()],
        )
    } else {
        // This test program itself, which `main` turns into a program that waits (see `--taco-test-hold`).
        (
            std::fs::read(std::env::current_exe().expect("the test program has a path")).expect("read it"),
            vec!["--taco-test-hold".into()],
        )
    }
}
