//! The world of one window scenario: a machine in a temporary folder, a signed feed on a local server, and the
//! installer window running without a GPU or a screen. The scenario drives it through its accessibility tree,
//! the way the acceptance tests of Taco drive the editor.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use cucumber::World;
use taco_automation::host::{apply_input, render_png, snapshot};
use taco_automation::protocol::Request;
use taco_automation::{ActionKind, Target, TreeSnapshot};
use taco_installer_engine::testkit::{FeedServer, FeedSpec, PackageSpec, TestKey};
use taco_installer_engine::{Options, Settings};
use taco_installer_window::{Window, new_shell};
use taco_platform::headless::{HeadlessPlatform, HeadlessWindow};
use taco_platform::{App, Context};

/// Frames run after each input, as the automation endpoint of Taco does.
const SETTLE: usize = 4;

pub struct WindowWorld {
    pub tmp: tempfile::TempDir,
    pub server: FeedServer,
    pub key: TestKey,
    pub channel: String,
    pub spec: Option<FeedSpec>,
    pub day: i64,
    /// Bytes of incompressible padding that the editor and the node get, so that sizes look like real ones.
    pub padding: usize,
    pub window: Option<Window>,
    pub hw: HeadlessWindow,
    pub platform: HeadlessPlatform,
    pub now: f64,
    pub children: Vec<Child>,
    /// The stand-in adb of this scenario, when it has devices.
    pub adb: Option<PathBuf>,
    renderer: Option<taco_render::Renderer>,
}

impl std::fmt::Debug for WindowWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowWorld").field("tmp", &self.tmp.path()).finish_non_exhaustive()
    }
}

/// Where screenshots go, when the run asks for them.
pub fn screenshot_dir() -> Option<PathBuf> {
    std::env::var_os("TACO_SCREENSHOTS").map(PathBuf::from)
}

impl World for WindowWorld {
    type Error = std::convert::Infallible;

    async fn new() -> Result<Self, Self::Error> {
        let tmp = tempfile::tempdir().expect("a temporary folder");
        // The window reads and writes its settings in the configuration folder, which every scenario shares.
        let _ = std::fs::remove_file(
            std::path::Path::new(&std::env::var_os("TACO_CONFIG_DIR").unwrap()).join("installer.json"),
        );
        if let Some(dir) = screenshot_dir() {
            // The folder of the screenshots' machine starts empty.
            let _ = std::fs::remove_dir_all(dir.join("demo"));
        }
        // Each scenario starts without devices and without agent entries of an earlier one.
        let config = PathBuf::from(std::env::var_os("TACO_CONFIG_DIR").unwrap());
        let _ = std::fs::remove_dir_all(std::path::Path::new(&std::env::var_os("FAKE_ADB_DIR").unwrap()));
        let _ = std::fs::remove_dir_all(config.join("node"));
        let _ = std::fs::remove_dir_all(config.join("agents"));
        let _ = std::fs::remove_file(config.join("machine.toml"));
        // A window as Windows 11 gives it: no system frame (the window draws its own title bar) and corners of 8 px.
        // TACO_SCREENSHOT_SCALE makes a screenshot at 150 % or 200 %, TACO_SCREENSHOT_THEME one in another theme.
        let scale = std::env::var("TACO_SCREENSHOT_SCALE").ok().and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0);
        let hw = HeadlessWindow {
            size: ((1100.0 * scale) as u32, (780.0 * scale) as u32),
            scale,
            client_decorations: true,
            corner_radius: 8.0,
            ..HeadlessWindow::default()
        };
        if let Some(theme) = std::env::var_os("TACO_SCREENSHOT_THEME") {
            let _ = std::fs::create_dir_all(&config);
            let _ = std::fs::write(
                config.join("machine.toml"),
                format!(
                    "theme = \"{}\"
",
                    theme.to_string_lossy()
                ),
            );
        }
        Ok(WindowWorld {
            tmp,
            server: FeedServer::start(),
            key: TestKey::new(1),
            channel: "stable".into(),
            spec: None,
            day: 0,
            padding: 0,
            window: None,
            hw,
            platform: HeadlessPlatform::default(),
            now: 0.0,
            children: Vec::new(),
            adb: None,
            renderer: None,
        })
    }
}

impl WindowWorld {
    pub fn root(&self) -> PathBuf {
        match screenshot_dir() {
            // A steady folder name keeps the committed screenshots the same from run to run.
            Some(dir) => dir.join("demo").join("root"),
            None => self.tmp.path().join("root"),
        }
    }

    pub fn config_dir(&self) -> PathBuf {
        PathBuf::from(std::env::var_os("TACO_CONFIG_DIR").unwrap())
    }

    pub fn package_dir(&self, id: &str, version: &str) -> PathBuf {
        self.root().join("packages").join(id).join(version)
    }

    pub fn state(&self) -> serde_json::Value {
        let text = std::fs::read_to_string(self.root().join("state.json")).unwrap_or_else(|_| "{}".into());
        serde_json::from_str(&text).expect("state.json is JSON")
    }

    pub fn saved_settings(&self) -> Settings {
        let text = std::fs::read_to_string(self.config_dir().join("installer.json")).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    fn published(&self, day: i64) -> String {
        let d = 2 + day;
        if (1..=31).contains(&d) {
            format!("2026-12-{d:02}T12:00:00Z")
        } else {
            format!("2027-01-{:02}T12:00:00Z", d - 31)
        }
    }

    /// Publishes the editor workload at `version` on `channel`, a day after the last feed.
    pub fn publish_editor(&mut self, channel: &str, version: &str) {
        self.day += 1;
        let mut spec = FeedSpec::with_editor_workload(channel, version);
        spec.published = self.published(self.day);
        if self.padding > 0 {
            for p in &mut spec.packages {
                *p = p.clone().padding(self.padding);
            }
        }
        let ours = channel == self.channel;
        if ours && let Some(old) = &self.spec {
            // Packages added by a step stay in the feed.
            let extra: Vec<PackageSpec> =
                old.packages.iter().filter(|p| p.id != "taco-editor" && p.id != "taco-node").cloned().collect();
            spec.packages.extend(extra);
        }
        spec.publish(&self.server, &self.key);
        if ours {
            self.spec = Some(spec);
        }
    }

    pub fn republish(&mut self, change: impl FnOnce(&mut FeedSpec)) {
        self.day += 1;
        let published = self.published(self.day);
        let spec = self.spec.as_mut().expect("a feed was published first");
        change(spec);
        spec.published = published;
        spec.publish(&self.server, &self.key);
    }

    /// Publishes the current feed again, signed with `key`.
    pub fn republish_signed(&mut self, key: &TestKey) {
        let spec = self.spec.as_mut().expect("a feed was published first");
        spec.publish(&self.server, key);
    }

    pub fn options(&self) -> Options {
        Options {
            root: Some(self.root()),
            feed_url: Some(format!("{}/{{channel}}.json", self.server.base_url())),
            feed_key: Some(self.key.public_hex()),
            activate: false,
            adb: Some(self.adb.clone().unwrap_or_else(|| self.tmp.path().join("no-adb"))),
            ..Options::default()
        }
    }

    /// Opens the window on this machine and lets it read the feed.
    pub fn open_window(&mut self) {
        let window = new_shell(self.options());
        self.window = Some(window);
        self.frames(SETTLE);
    }

    pub fn win(&mut self) -> &mut Window {
        self.window.as_mut().expect("the window is open")
    }

    pub fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.now += 0.05;
            let Some(w) = self.window.as_mut() else { return };
            let mut cx = Context { platform: &mut self.platform, window: &mut self.hw, now: self.now };
            w.shell.frame(&mut cx);
        }
    }

    pub fn tree(&self) -> TreeSnapshot {
        snapshot(&self.window.as_ref().expect("the window is open").shell.ui).0
    }

    fn input(&mut self, request: Request) -> Result<(), String> {
        self.now += 0.05;
        let w = self.window.as_mut().expect("the window is open");
        let mut cx = Context { platform: &mut self.platform, window: &mut self.hw, now: self.now };
        apply_input(&mut w.shell, &mut cx, &request)?;
        self.frames(SETTLE);
        Ok(())
    }

    pub fn click(&mut self, role: &str, label: &str) -> Result<(), String> {
        self.input(Request::Action { target: Target::find(role, label), kind: ActionKind::Click })
    }

    pub fn focus(&mut self, role: &str, label: &str) -> Result<(), String> {
        self.input(Request::Action { target: Target::find(role, label), kind: ActionKind::Focus })
    }

    pub fn key(&mut self, keys: &str) -> Result<(), String> {
        self.input(Request::Key { keys: keys.to_string() })
    }

    pub fn type_text(&mut self, text: &str) -> Result<(), String> {
        self.input(Request::Text { text: text.to_string() })
    }

    /// Runs frames until `done` holds for the tree, or the time is up.
    pub fn wait_for(&mut self, what: &str, seconds: u64, done: impl Fn(&TreeSnapshot) -> bool) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            self.frames(1);
            let tree = self.tree();
            if done(&tree) {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(format!("gave up waiting for {what}. The screen:\n{}", tree.dump()));
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// Starts a program that runs until it is killed from inside the editor's package folder, so that the installer
    /// sees the editor as running.
    pub fn start_editor(&mut self, version: &str) {
        let dir = self.package_dir("taco-editor", version);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(if cfg!(windows) { "running-editor.exe" } else { "running-editor" });
        let (bytes, args) = long_program();
        std::fs::write(&exe, bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        self.children.push(Command::new(&exe).args(args).stdout(Stdio::null()).spawn().expect("the stand-in starts"));
        std::thread::sleep(Duration::from_millis(200));
    }

    pub fn stop_children(&mut self) {
        for c in &mut self.children {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.children.clear();
    }

    /// The current frame as a PNG file in `dir`.
    pub fn screenshot(&mut self, dir: &std::path::Path, name: &str) -> Result<(), String> {
        use base64::Engine as _;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let w = self.window.as_ref().expect("the window is open");
        let (scene, clear) = w.shell.scene();
        let shot = render_png(&mut self.renderer, scene, clear, self.hw.size, self.hw.scale)?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(shot.png_base64).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{name}.png")), bytes).map_err(|e| e.to_string())
    }
}

impl Drop for WindowWorld {
    fn drop(&mut self) {
        self.stop_children();
        // Take the system entries of the scenario away again (on Windows: the Run, Uninstall and Path values of HKCU).
        let had_state = self.root().join("state.json").exists();
        self.window = None;
        if had_state && let Ok(mut installer) = taco_installer_engine::Installer::open(self.options()) {
            let _ = installer.uninstall(true);
        }
    }
}

/// A program that runs until it is killed: `sleep` on Linux, `ping -t` on Windows.
pub fn long_program() -> (Vec<u8>, Vec<String>) {
    if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        (
            std::fs::read(std::path::Path::new(&root).join("System32").join("ping.exe")).expect("ping.exe"),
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
