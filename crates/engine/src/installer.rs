//! The engine's operations: fetch the feed, install, update, modify, roll back, repair, uninstall.
//!
//! A change happens in two steps. First every package that has to change is downloaded, checked and unpacked
//! into its own folder `packages/<id>/<version>`; nothing that is installed is touched, so a failure here (a
//! wrong checksum, a broken archive, no network) leaves the previous install as it was. Then the system
//! entries are repointed and `state.json` is replaced atomically; that rename is the switch.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use time::OffsetDateTime;

use crate::agents::{self, AgentContext, TacoChoice};
use crate::archive::{self, Format};
use crate::config::InstallConfig;
use crate::download::Http;
use crate::entries::{self, Context, NodeService};
use crate::error::{Error, IoContext, Result};
use crate::feed::{self, Feed, Package, host_triple};
use crate::keys::trusted_keys;
use crate::paths::Layout;
use crate::process;
use crate::resolve;
use crate::state::{Applied, Installed, State, Version};

/// The feed of a channel on GitHub Releases.
pub fn default_feed_url(channel: &str) -> String {
    format!("https://github.com/object-pl/taco-editor/releases/download/feed/{channel}.json")
}

#[derive(Debug, Clone)]
pub struct Options {
    /// Replaces the default install folder.
    pub root: Option<PathBuf>,
    /// Replaces the GitHub Releases address of the feed (the `.sig` file is next to it). `{channel}` in it is
    /// replaced by the channel in use.
    pub feed_url: Option<String>,
    /// A hex public key that replaces the compiled-in release key. For tests and for mirrors with their own key.
    pub feed_key: Option<String>,
    /// `stable` or `preview`. Defaults to the channel of the last install, then `stable`.
    pub channel: Option<String>,
    /// Keep the downloaded archives in `cache/`.
    pub keep_downloads: bool,
    /// Start and stop the node and run `systemctl --user`.
    pub activate: bool,
    /// This program, copied next to the install so that the uninstall entry has something to start (Windows).
    pub installer_exe: Option<PathBuf>,
    /// An HTTP proxy (`http://host:port`) for the feed and the downloads. Without one the usual `HTTPS_PROXY` and
    /// `HTTP_PROXY` variables apply.
    pub proxy: Option<String>,
    /// Another thread sets this to stop the operation at the next chunk of a download or the next package.
    pub cancel: Option<Arc<AtomicBool>>,
    /// The provider, endpoint, model and key for Taco's agent.
    pub taco_agent: Option<agents::TacoSetup>,
    /// The adb program for the Android app; without it the installer looks for one (see `android::find_adb`).
    pub adb: Option<PathBuf>,
    /// Linux: what starts the node at login or boot (see `NodeService`). Windows has the `Run` key only.
    pub node_service: NodeService,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            root: None,
            feed_url: None,
            feed_key: None,
            channel: None,
            keep_downloads: false,
            activate: true,
            installer_exe: None,
            proxy: None,
            cancel: None,
            taco_agent: None,
            adb: None,
            node_service: NodeService::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A package starts: its download is about `size` bytes (0 when the feed does not say).
    Begin {
        id: String,
        version: String,
        size: u64,
    },
    Download {
        id: String,
        done: u64,
        total: u64,
    },
    /// The archive is complete and checked; the files are being unpacked.
    Unpacking {
        id: String,
    },
    Installed {
        id: String,
        version: String,
    },
    Updated {
        id: String,
        from: String,
        to: String,
    },
    RolledBack {
        id: String,
        from: String,
        to: String,
    },
    Removed {
        id: String,
        version: String,
    },
    Repaired {
        id: String,
        version: String,
        files: usize,
    },
    Note(String),
}

pub type Reporter = Box<dyn Fn(&Event) + Send + Sync>;

/// One change that an operation made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub id: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Default)]
pub struct RepairReport {
    pub checked: usize,
    pub repaired: Vec<Change>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct InstalledInfo {
    pub id: String,
    pub version: String,
    pub previous: Option<String>,
    pub explicit: bool,
    pub title: String,
    /// Release notes address, when the feed gave one.
    pub notes: Option<String>,
}

/// What an operation would download and put on the disk.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub items: Vec<PlanItem>,
    /// Bytes to download.
    pub download: u64,
    /// Bytes on the disk after unpacking.
    pub disk: u64,
    /// True when some `disk` figure is an estimate because the feed does not give the unpacked size.
    pub disk_estimated: bool,
}

#[derive(Debug, Clone)]
pub struct PlanItem {
    pub id: String,
    pub title: String,
    pub version: String,
    /// The installed version this replaces.
    pub from: Option<String>,
    pub download: u64,
    pub disk: u64,
    /// Pulled in by another package, not asked for.
    pub dependency: bool,
}

/// The Android app, downloaded and checked.
#[derive(Debug, Clone)]
pub struct AndroidApk {
    pub version: String,
    pub path: PathBuf,
}

/// The installer's own package, as installed.
#[derive(Debug, Clone)]
pub struct InstalledInstaller {
    pub version: String,
    pub dir: PathBuf,
    /// The command line program.
    pub cli: PathBuf,
    /// The window program.
    pub window: PathBuf,
    /// False when that version was installed already.
    pub changed: bool,
}

/// The package a feed offers for the installer itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallerOffer {
    pub version: String,
    /// Newer than the running program.
    pub newer: bool,
}

/// The id of the editor package. Switching or removing it waits until the editor is closed.
pub const EDITOR_ID: &str = "taco-editor";

/// File name of the command line program in the installer package.
pub const CLI_NAME: &str = if cfg!(windows) { "taco-installer.exe" } else { "taco-installer" };
/// File name of the window program in the installer package.
pub const WINDOW_NAME: &str = if cfg!(windows) { "taco-installer-window.exe" } else { "taco-installer-window" };

/// A package version that is unpacked and checked but not yet switched to.
struct Staged {
    id: String,
    record: Version,
    /// The folder was made by this run (so a failure removes it); false when an earlier version was reused.
    created: bool,
}

pub struct Installer {
    pub layout: Layout,
    opts: Options,
    state: State,
    http: Http,
    reporter: Reporter,
    lock: Option<File>,
    /// What the user chose for Taco's agent in this run, and the key if one was given (never written to `state.json`).
    taco: Option<(TacoChoice, Option<String>)>,
}

impl Installer {
    pub fn open(opts: Options) -> Result<Installer> {
        let layout = Layout::detect(opts.root.as_deref())?;
        Self::with_layout(layout, opts)
    }

    /// Like `open`, with the folders given. For tests, and for callers that know better than the environment.
    pub fn with_layout(layout: Layout, opts: Options) -> Result<Installer> {
        let state = State::load(&layout.state_file())?;
        let http = Http::configured(opts.proxy.as_deref(), opts.cancel.clone())?;
        let taco = opts.taco_agent.as_ref().map(|k| (k.choice.clone(), k.key.clone().filter(|k| !k.is_empty())));
        Ok(Installer { layout, opts, state, http, reporter: Box::new(|_| {}), lock: None, taco })
    }

    pub fn set_reporter(&mut self, reporter: Reporter) {
        self.reporter = reporter;
    }

    fn check_cancel(&self) -> Result<()> {
        if self.opts.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    /// The file names of the editor package's executables (e.g. `taco.exe` / `taco`), used to pick editor
    /// processes out of the shared `stable` folder without counting the tray (`taco-tray`) or the installer.
    fn editor_exe_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut add = |entries: &[feed::Entry]| {
            for e in entries {
                if let Some(name) = Path::new(&e.exe).file_name().and_then(|n| n.to_str())
                    && !names.iter().any(|n: &String| n.eq_ignore_ascii_case(name))
                {
                    names.push(name.to_owned());
                }
            }
        };
        if let Some(inst) = self.state.packages.get(EDITOR_ID) {
            add(&inst.current.entries);
            if let Some(prev) = &inst.previous {
                add(&prev.entries);
            }
        }
        add(&entries::default_entries(EDITOR_ID));
        names
    }

    /// The programs of the installed editor that run now, from its package folder or from the stable folder.
    pub fn running_editor(&self) -> Vec<process::Running> {
        self.running_editor_with(&process::running_in)
    }

    fn running_editor_with(&self, running_in: &dyn Fn(&Path) -> Vec<process::Running>) -> Vec<process::Running> {
        let pkg_dir = self.layout.packages_dir().join(EDITOR_ID);
        let stable_dir = self.layout.stable_dir();
        let editor_names = self.editor_exe_names();
        let mut found = running_in(&pkg_dir);
        for r in running_in(&stable_dir) {
            let matches = r.exe.file_name().and_then(|n| n.to_str()).is_some_and(|name| {
                editor_names
                    .iter()
                    .any(|want| if cfg!(windows) { name.eq_ignore_ascii_case(want) } else { name == want })
            });
            if matches {
                found.push(r);
            }
        }
        found.sort_by_key(|r| r.pid);
        found.dedup_by_key(|r| r.pid);
        found
    }

    /// Fails with `EditorRunning` when `ids` include the editor and it is running: its files are in use, and
    /// the design waits for the editor to close before the switch.
    fn ensure_editor_closed<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Result<()> {
        if !ids.into_iter().any(|id| id == EDITOR_ID) {
            return Ok(());
        }
        let running = self.running_editor();
        if running.is_empty() {
            return Ok(());
        }
        let pids: Vec<String> = running.iter().map(|r| r.pid.to_string()).collect();
        Err(Error::EditorRunning { package: EDITOR_ID.into(), pids: format!("pid {}", pids.join(", ")) })
    }

    fn emit(&self, e: Event) {
        (self.reporter)(&e);
    }

    fn note(&self, text: impl Into<String>) {
        self.emit(Event::Note(text.into()));
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The channel in use: the option, else the channel of the last install, else stable.
    pub fn channel(&self) -> String {
        self.opts.channel.clone().unwrap_or_else(|| self.state.channel_or_default().to_string())
    }

    fn lock(&mut self) -> Result<()> {
        if self.lock.is_some() {
            return Ok(());
        }
        fs::create_dir_all(&self.layout.root).ctx(|| format!("create {}", self.layout.root.display()))?;
        let path = self.layout.lock_file();
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .ctx(|| format!("open {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(Error::Locked(self.layout.root.clone())),
            Err(std::fs::TryLockError::Error(e)) => return Err(Error::io(format!("lock {}", path.display()), e)),
        }
        self.lock = Some(file);
        // Another installer may have written the state between open() and the lock.
        self.state = State::load(&self.layout.state_file())?;
        Ok(())
    }

    fn save(&self) -> Result<()> {
        self.state.save(&self.layout.state_file())
    }

    fn ctx_with<'a>(&'a self, warn: &'a dyn Fn(&str), agents: &'a AgentContext) -> Context<'a> {
        Context {
            layout: &self.layout,
            activate: self.opts.activate,
            warn,
            agents,
            node_service: self.opts.node_service.resolve(),
        }
    }

    /// What the agent entries need to know about `state`: where the packages are, and the choice for Taco's agent.
    fn agent_context_of(&self, state: &State) -> AgentContext {
        AgentContext {
            packages: state
                .packages
                .iter()
                .map(|(id, i)| (id.clone(), self.layout.package_dir(id, &i.current.version)))
                .collect(),
            taco: self.taco.as_ref().map(|(c, _)| c.clone()).or_else(|| state.taco_agent.clone()),
            taco_key: self.taco.as_ref().and_then(|(_, k)| k.clone()),
        }
    }

    fn agent_context(&self) -> AgentContext {
        self.agent_context_of(&self.state)
    }

    /// The adb program: the one in the options, else the one `android::find_adb` finds.
    pub fn adb(&self) -> Result<crate::android::Adb> {
        match &self.opts.adb {
            Some(p) if p.is_file() => Ok(crate::android::Adb::at(p)),
            Some(p) => {
                Err(Error::Other(format!("{} is not a file. {}", p.display(), crate::android::missing_message())))
            }
            None => crate::android::find_adb(),
        }
    }

    /// The provider, endpoint and model for Taco's agent, with a key if the user gives one. Takes effect when
    /// `taco-agent` is installed or updated in this run, or through [`Installer::reconfigure_taco`].
    pub fn set_taco(&mut self, choice: TacoChoice, key: Option<String>) {
        self.taco = Some((choice, key.filter(|k| !k.is_empty())));
    }

    /// Whether Taco's agent has what it needs, from this run or from an earlier one.
    pub fn taco_choice(&self) -> Option<TacoChoice> {
        self.taco.as_ref().map(|(c, _)| c.clone()).or_else(|| self.state.taco_agent.clone())
    }

    // ---- the feed ----

    /// Downloads the feed of the channel and its signature, checks signature, format, expiry and age, and
    /// remembers its time so that an older feed is refused later.
    pub fn fetch_feed(&mut self) -> Result<Feed> {
        let channel = self.channel();
        // A mirror can serve both channels from one pattern: `{channel}` is replaced by the channel in use.
        let url = match &self.opts.feed_url {
            Some(u) => u.replace("{channel}", &channel),
            None => default_feed_url(&channel),
        };
        let bytes = self.http.get_bytes(&url, 16 * 1024 * 1024)?;
        let sig = self.http.get_bytes(&format!("{url}.sig"), 4096)?;
        let keys = trusted_keys(self.opts.feed_key.as_deref(), &self.state.next_keys)?;
        let feed = Feed::parse_verified(&bytes, &sig, &keys, OffsetDateTime::now_utc())?;
        if feed.channel != channel {
            return Err(Error::Feed(format!("the feed is for channel {:?}, not {:?}", feed.channel, channel)));
        }
        feed::check_not_older(&feed, self.state.seen.get(&channel).map(String::as_str))?;
        self.lock()?;
        let newer = match self.state.seen.get(&channel) {
            Some(seen) => feed::parse_time(&feed.published)? > feed::parse_time(seen)?,
            None => true,
        };
        let mut changed = newer;
        if newer {
            self.state.seen.insert(channel, feed.published.clone());
        }
        for k in &feed.next_keys {
            if crate::keys::parse_public_key(k).is_ok() && !self.state.next_keys.contains(k) {
                self.state.next_keys.push(k.clone());
                changed = true;
            }
        }
        if changed {
            self.save()?;
        }
        Ok(feed)
    }

    // ---- what is installed ----

    pub fn installed(&self) -> Vec<InstalledInfo> {
        self.state
            .packages
            .iter()
            .map(|(id, i)| InstalledInfo {
                id: id.clone(),
                version: i.current.version.clone(),
                previous: i.previous.as_ref().map(|p| p.version.clone()),
                explicit: i.explicit,
                title: i.current.title.clone(),
                notes: i.current.notes.clone(),
            })
            .collect()
    }

    /// Bytes the files of an installed package version take on the disk.
    pub fn installed_size(&self, id: &str) -> u64 {
        match self.state.packages.get(id) {
            Some(i) => dir_size(&self.layout.package_dir(id, &i.current.version)),
            None => 0,
        }
    }

    /// What installing `workloads` and `packages` would download and put on the disk, without doing it.
    pub fn plan(&self, feed: &Feed, workloads: &[String], packages: &[String]) -> Result<Plan> {
        let roots = resolve::roots(feed, workloads, packages)?;
        let order = resolve::resolve(feed, &roots)?;
        let mut plan = Plan::default();
        for p in order.into_iter().filter(|p| self.needs_stage(p)) {
            let target = p
                .targets
                .get(host_triple())
                .ok_or_else(|| Error::NoTarget { id: p.id.clone(), triple: host_triple().into() })?;
            // Archives of source and binaries compress to about a third.
            let disk = if target.unpacked > 0 {
                target.unpacked
            } else {
                plan.disk_estimated = true;
                target.size.saturating_mul(3)
            };
            plan.download += target.size;
            plan.disk += disk;
            plan.items.push(PlanItem {
                id: p.id.clone(),
                title: if p.title.is_empty() { p.id.clone() } else { p.title.clone() },
                version: p.version.clone(),
                from: self.state.packages.get(&p.id).map(|i| i.current.version.clone()),
                download: target.size,
                disk,
                dependency: !roots.contains(&p.id),
            });
        }
        Ok(plan)
    }

    // ---- install and update ----

    /// Installs the workloads and packages, and what they depend on. A package that is installed already at the
    /// feed's version is left alone.
    pub fn install(&mut self, feed: &Feed, workloads: &[String], packages: &[String]) -> Result<Vec<Change>> {
        let roots = resolve::roots(feed, workloads, packages)?;
        let plan = resolve::resolve(feed, &roots)?;
        let stage: Vec<&Package> = plan.into_iter().filter(|p| self.needs_stage(p)).collect();
        let mut members = BTreeMap::new();
        for w in workloads {
            if let Some(wl) = feed.workload(w) {
                members.insert(w.clone(), wl.packages.clone());
            }
        }
        self.apply_changes(&stage, &roots, members)
    }

    /// Updates the installed packages named in `only`, or all of them. Dependencies that the new versions
    /// need are installed with them.
    pub fn update(&mut self, feed: &Feed, only: Option<&str>) -> Result<Vec<Change>> {
        let ids: Vec<String> = match only {
            Some(id) => {
                if !self.state.packages.contains_key(id) {
                    return Err(Error::NotInstalled(id.to_string()));
                }
                vec![id.to_string()]
            }
            None => self.state.packages.keys().cloned().collect(),
        };
        let mut roots = Vec::new();
        for id in &ids {
            match feed.package(id) {
                Some(_) => roots.push(id.clone()),
                None => self.note(format!("{id} is not in the {} feed; left as it is", feed.channel)),
            }
        }
        let plan = resolve::resolve(feed, &roots)?;
        let stage: Vec<&Package> = plan.into_iter().filter(|p| self.needs_stage(p)).collect();
        // Updating does not change what the user chose.
        self.apply_changes(&stage, &[], BTreeMap::new())
    }

    /// True when the package is not installed, or the feed has a newer version than the installed one.
    fn needs_stage(&self, p: &Package) -> bool {
        match self.state.packages.get(&p.id) {
            None => true,
            Some(i) => match (semver::Version::parse(&p.version), semver::Version::parse(&i.current.version)) {
                (Ok(feed_v), Ok(have)) => feed_v > have,
                _ => p.version != i.current.version,
            },
        }
    }

    fn apply_changes(
        &mut self,
        stage: &[&Package],
        explicit: &[String],
        workloads: BTreeMap<String, Vec<String>>,
    ) -> Result<Vec<Change>> {
        self.lock()?;
        // Taco's agent has no default server: ask before anything is downloaded.
        if stage.iter().any(|p| p.id == agents::TACO_PACKAGE) && self.taco_choice().is_none() {
            return Err(Error::TacoNeeded);
        }
        // Before anything is downloaded: the editor that is running has to be closed first.
        self.ensure_editor_closed(stage.iter().map(|p| p.id.as_str()))?;
        let mut staged: Vec<Staged> = Vec::new();
        for p in stage {
            match self.stage(p) {
                Ok(s) => staged.push(s),
                Err(e) => {
                    self.discard(&staged);
                    return Err(e);
                }
            }
        }
        // It may have been started while the download ran.
        if let Err(e) = self.ensure_editor_closed(staged.iter().map(|s| s.id.as_str())) {
            self.discard(&staged);
            return Err(e);
        }
        if let Some(c) = &self.opts.channel
            && self.state.channel.as_deref() != Some(c.as_str())
        {
            self.state.channel = Some(c.clone());
        }
        self.commit(staged, explicit, workloads)
    }

    /// Downloads (or takes from the cache), checks and unpacks one package version into its own folder.
    fn stage(&mut self, p: &Package) -> Result<Staged> {
        self.check_cancel()?;
        let target = p
            .targets
            .get(host_triple())
            .ok_or_else(|| Error::NoTarget { id: p.id.clone(), triple: host_triple().into() })?;
        let dir = self.layout.package_dir(&p.id, &p.version);
        let entries = target.entries.clone().unwrap_or_else(|| entries::default_entries(&p.id));
        let make_record = |files: BTreeMap<String, String>| Version {
            version: p.version.clone(),
            title: p.title.clone(),
            depends: p.depends.clone(),
            url: target.url.clone(),
            sha256: target.sha256.to_ascii_lowercase(),
            size: target.size,
            archive: target.archive.clone(),
            files,
            entries: entries.clone(),
            applied: Vec::new(),
            notes: p.notes.clone(),
        };
        self.emit(Event::Begin { id: p.id.clone(), version: p.version.clone(), size: target.size });

        // The rollback version of this package, when the feed offers it again: reuse it if it is intact.
        if let Some(prev) = self.state.packages.get(&p.id).and_then(|i| i.previous.as_ref())
            && prev.version == p.version
            && prev.sha256.eq_ignore_ascii_case(&target.sha256)
            && dir.is_dir()
            && archive::hash_tree(&dir).ok().as_ref() == Some(&prev.files)
        {
            return Ok(Staged { id: p.id.clone(), record: make_record(prev.files.clone()), created: false });
        }

        let format = Format::detect(target.archive.as_deref(), &target.url)?;
        let archive_path = self.fetch_archive(&p.id, &target.url, &target.sha256, target.size)?;
        self.emit(Event::Unpacking { id: p.id.clone() });
        let staging = dir.with_extension("staging");
        remove_dir_if_exists(&staging)?;
        remove_dir_if_exists(&dir)?;
        archive::extract(&archive_path, format, &staging).inspect_err(|_| {
            let _ = fs::remove_dir_all(&staging);
        })?;
        let files = archive::hash_tree(&staging)?;
        fs::rename(&staging, &dir).ctx(|| format!("move {} to {}", staging.display(), dir.display()))?;
        if !self.opts.keep_downloads {
            let _ = fs::remove_file(&archive_path);
        }
        Ok(Staged { id: p.id.clone(), record: make_record(files), created: true })
    }

    /// The archive of a package in the cache, downloaded and checked when it is not there.
    fn fetch_archive(&self, id: &str, url: &str, sha256: &str, size: u64) -> Result<PathBuf> {
        let cache = self.layout.cache_dir();
        let name = sha256.to_ascii_lowercase();
        let ready = cache.join(format!("{name}.archive"));
        if ready.is_file() && crate::download::verify_file(&ready, sha256, size, url).is_ok() {
            return Ok(ready);
        }
        let part = cache.join(format!("{name}.part"));
        let reporter = &self.reporter;
        let id_owned = id.to_string();
        let mut last = 0u64;
        self.http.download(url, &part, sha256, size, &mut |done, total| {
            // One event per megabyte, so that a script's log stays short.
            if done == total || done / (1 << 20) != last / (1 << 20) {
                reporter(&Event::Download { id: id_owned.clone(), done, total });
            }
            last = done;
        })?;
        fs::rename(&part, &ready).ctx(|| format!("move {} to {}", part.display(), ready.display()))?;
        Ok(ready)
    }

    /// Removes folders this run made, after a failure.
    fn discard(&self, staged: &[Staged]) {
        for s in staged.iter().filter(|s| s.created) {
            let _ = fs::remove_dir_all(self.layout.package_dir(&s.id, &s.record.version));
        }
    }

    /// The switch: make the entries of the new versions, then replace `state.json`.
    fn commit(
        &mut self,
        staged: Vec<Staged>,
        explicit: &[String],
        workloads: BTreeMap<String, Vec<String>>,
    ) -> Result<Vec<Change>> {
        let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
        let mut next = self.state.clone();
        if let Some((choice, _)) = &self.taco {
            next.taco_agent = Some(choice.clone());
        }
        let mut changes = Vec::new();
        let mut dropped: Vec<(String, Version)> = Vec::new();
        let mut stale_entries: Vec<Applied> = Vec::new();
        let mut switched: Vec<usize> = Vec::new();

        for (n, s) in staged.iter().enumerate() {
            let dir = self.layout.package_dir(&s.id, &s.record.version);
            let applied =
                match entries::apply(&self.ctx_with(&warn, &self.agent_context_of(&next)), &dir, &s.record.entries) {
                    Ok(a) => a,
                    Err(e) => {
                        // Point the entries of the packages already switched back, and drop the new folders.
                        for &k in &switched {
                            if let Some(old) = self.state.packages.get(&staged[k].id) {
                                let old_dir = self.layout.package_dir(&staged[k].id, &old.current.version);
                                let _ = entries::apply(
                                    &self.ctx_with(&warn, &self.agent_context()),
                                    &old_dir,
                                    &old.current.entries,
                                );
                            }
                        }
                        self.discard(&staged);
                        return Err(e);
                    }
                };
            switched.push(n);
            let mut record = s.record.clone();
            record.applied = applied;
            let old = next.packages.remove(&s.id);
            let (previous, was_explicit, from) = match old {
                Some(o) => {
                    if let Some(p) = &o.previous
                        && p.version != record.version
                    {
                        dropped.push((s.id.clone(), p.clone()));
                    }
                    stale_entries.extend(o.current.applied.iter().filter(|a| !record.applied.contains(a)).cloned());
                    let from = o.current.version.clone();
                    (Some(o.current), o.explicit, Some(from))
                }
                None => (None, false, None),
            };
            let previous = previous.filter(|p| p.version != record.version);
            changes.push(Change { id: s.id.clone(), from: from.clone(), to: Some(record.version.clone()) });
            next.packages.insert(
                s.id.clone(),
                Installed { current: record, previous, explicit: was_explicit || explicit.contains(&s.id) },
            );
        }
        for id in explicit {
            if let Some(i) = next.packages.get_mut(id) {
                i.explicit = true;
            }
        }
        next.workloads.extend(workloads);

        let old_state = std::mem::replace(&mut self.state, next);
        if let Err(e) = self.save() {
            self.state = old_state;
            self.discard(&staged);
            return Err(e);
        }
        // From here the new versions are the installed ones. What is left is cleanup.
        let ctx_warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
        let agents = self.agent_context();
        let ctx = self.ctx_with(&ctx_warn, &agents);
        let _ = entries::remove(&ctx, &stale_entries);
        for s in &staged {
            let dir = self.layout.package_dir(&s.id, &s.record.version);
            entries::restart_autostart(&ctx, &dir, &s.record.entries);
        }
        for (id, v) in &dropped {
            self.remove_version_dir(id, &v.version);
        }
        self.refresh_product();
        if staged.iter().any(|s| s.id == "rust-analyzer")
            && let Some(advice) = crate::rust::advice(crate::rust::detect())
        {
            self.note(advice);
        }
        for c in &changes {
            let to = c.to.clone().unwrap_or_default();
            match &c.from {
                Some(from) => self.emit(Event::Updated { id: c.id.clone(), from: from.clone(), to }),
                None => self.emit(Event::Installed { id: c.id.clone(), version: to }),
            }
        }
        Ok(changes)
    }

    fn remove_version_dir(&self, id: &str, version: &str) {
        let dir = self.layout.package_dir(id, version);
        if let Err(e) = remove_dir_if_exists(&dir) {
            self.note(format!("could not remove {}: {e}", dir.display()));
        }
        let _ = fs::remove_dir(self.layout.packages_dir().join(id));
    }

    /// Writes or removes the uninstall entry of the product, depending on whether anything is installed.
    fn refresh_product(&self) {
        let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
        let agents = self.agent_context();
        let ctx = self.ctx_with(&warn, &agents);
        let result = if self.state.packages.is_empty() && self.state.installer.is_none() {
            entries::clear_product(&ctx)
        } else {
            let version = self
                .state
                .packages
                .get(EDITOR_ID)
                .or_else(|| self.state.packages.values().next())
                .or(self.state.installer.as_ref())
                .map(|i| i.current.version.clone())
                .unwrap_or_default();
            entries::set_product(&ctx, &version, self.product_installer_exe().as_deref())
        };
        if let Err(e) = result {
            self.note(format!("the uninstall entry could not be written: {e}"));
        }
    }

    /// The program the uninstall entry starts: the installed installer package when there is one, else the
    /// program that is running now.
    fn product_installer_exe(&self) -> Option<PathBuf> {
        if let Some(i) = &self.state.installer {
            let exe = self.layout.installer_version_dir(&i.current.version).join(CLI_NAME);
            if exe.is_file() {
                return Some(exe);
            }
        }
        self.opts.installer_exe.clone()
    }

    // ---- the installer itself ----

    /// The version of the installer package that is installed, if any.
    pub fn installer_version(&self) -> Option<String> {
        self.state.installer.as_ref().map(|i| i.current.version.clone())
    }

    /// What the feed offers for the installer on this platform, compared with the version that runs. `None` when the
    /// feed has no `installer` block or no build for this platform.
    pub fn installer_offer(&self, feed: &Feed, running: &str) -> Option<InstallerOffer> {
        let info = feed.installer.as_ref()?;
        info.packages.get(host_triple())?;
        let newer = match (semver::Version::parse(&info.version), semver::Version::parse(running)) {
            (Ok(offered), Ok(have)) => offered > have,
            _ => info.version != running,
        };
        Some(InstallerOffer { version: info.version.clone(), newer })
    }

    /// Installs the installer package of the feed into `installer/<version>`, makes its entries (the Start menu
    /// shortcut of the window, the `taco-installer` command) and records it. The version that runs is not touched:
    /// the new one lives next to it. `Ok(None)` when the feed has no installer package for this platform.
    pub fn install_installer(&mut self, feed: &Feed) -> Result<Option<InstalledInstaller>> {
        let Some(info) = &feed.installer else { return Ok(None) };
        let Some(target) = info.packages.get(host_triple()) else { return Ok(None) };
        semver::Version::parse(&info.version)
            .map_err(|e| Error::Feed(format!("the installer has version {:?}: {e}", info.version)))?;
        self.lock()?;
        self.check_cancel()?;
        let version = info.version.clone();
        let dir = self.layout.installer_version_dir(&version);
        let result = |changed: bool| InstalledInstaller {
            version: version.clone(),
            dir: dir.clone(),
            cli: dir.join(CLI_NAME),
            window: dir.join(WINDOW_NAME),
            changed,
        };
        if let Some(cur) = &self.state.installer
            && cur.current.version == version
            && dir.is_dir()
            && archive::hash_tree(&dir).ok().as_ref() == Some(&cur.current.files)
        {
            return Ok(Some(result(false)));
        }
        let format = Format::detect(target.archive.as_deref(), &target.url)?;
        self.emit(Event::Begin { id: "taco-installer".into(), version: version.clone(), size: target.size });
        let archive_path = self.fetch_archive("taco-installer", &target.url, &target.sha256, target.size)?;
        self.emit(Event::Unpacking { id: "taco-installer".into() });
        let staging = dir.with_extension("staging");
        remove_dir_if_exists(&staging)?;
        remove_dir_if_exists(&dir)?;
        archive::extract(&archive_path, format, &staging).inspect_err(|_| {
            let _ = fs::remove_dir_all(&staging);
        })?;
        let files = archive::hash_tree(&staging)?;
        fs::rename(&staging, &dir).ctx(|| format!("move {} to {}", staging.display(), dir.display()))?;
        if !self.opts.keep_downloads {
            let _ = fs::remove_file(&archive_path);
        }
        let entries = target.entries.clone().unwrap_or_else(|| entries::default_entries("taco-installer"));
        let mut record = Version {
            version: version.clone(),
            title: "Taco Installer".into(),
            depends: Vec::new(),
            url: target.url.clone(),
            sha256: target.sha256.to_ascii_lowercase(),
            size: target.size,
            archive: target.archive.clone(),
            files,
            entries,
            applied: Vec::new(),
            notes: None,
        };
        let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
        match entries::apply(&self.ctx_with(&warn, &self.agent_context()), &dir, &record.entries) {
            Ok(applied) => record.applied = applied,
            Err(e) => {
                let _ = fs::remove_dir_all(&dir);
                return Err(e);
            }
        }
        let old = self.state.installer.take();
        self.state.installer = Some(Installed { current: record.clone(), previous: None, explicit: true });
        if let Err(e) = self.save() {
            self.state.installer = old;
            let _ = fs::remove_dir_all(&dir);
            return Err(e);
        }
        if let Some(old) = &old {
            let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
            let stale: Vec<Applied> =
                old.current.applied.iter().filter(|a| !record.applied.contains(a)).cloned().collect();
            let _ = entries::remove(&self.ctx_with(&warn, &self.agent_context()), &stale);
        }
        self.clean_old_installers(&version);
        self.refresh_product();
        self.emit(Event::Installed { id: "taco-installer".into(), version: version.clone() });
        Ok(Some(result(true)))
    }

    /// Removes the folders of other installer versions. The one that runs cannot be removed on Windows; it goes
    /// with a later call.
    fn clean_old_installers(&self, keep: &str) {
        let Ok(entries) = fs::read_dir(self.layout.installer_packages_dir()) else { return };
        for e in entries.flatten() {
            if e.file_name().to_string_lossy() != keep {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }

    // ---- modify ----

    /// Removes packages, and the dependencies that nothing else needs any more. Refuses when an installed
    /// package that stays needs one of them.
    pub fn modify_remove(&mut self, ids: &[String]) -> Result<Vec<Change>> {
        self.lock()?;
        for id in ids {
            if !self.state.packages.contains_key(id) {
                return Err(Error::NotInstalled(id.clone()));
            }
        }
        let mut remove: BTreeSet<String> = ids.iter().cloned().collect();
        // Automatic dependencies that nobody who stays needs go too.
        loop {
            let needed: BTreeSet<&str> = self
                .state
                .packages
                .iter()
                .filter(|(id, _)| !remove.contains(*id))
                .flat_map(|(_, i)| i.current.depends.iter().map(String::as_str))
                .collect();
            let orphans: Vec<String> = self
                .state
                .packages
                .iter()
                .filter(|(id, i)| !remove.contains(*id) && !i.explicit && !needed.contains(id.as_str()))
                .map(|(id, _)| id.clone())
                .collect();
            if orphans.is_empty() {
                break;
            }
            remove.extend(orphans);
        }
        for (id, i) in &self.state.packages {
            if remove.contains(id) {
                continue;
            }
            if let Some(dep) = i.current.depends.iter().find(|d| remove.contains(*d) && ids.contains(d)) {
                return Err(Error::Needed { package: dep.clone(), by: id.clone() });
            }
        }
        self.remove_packages(&remove)
    }

    fn remove_packages(&mut self, remove: &BTreeSet<String>) -> Result<Vec<Change>> {
        self.ensure_editor_closed(remove.iter().map(String::as_str))?;
        let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
        let mut changes = Vec::new();
        let mut gone: Vec<(String, Installed)> = Vec::new();
        let mut next = self.state.clone();
        for id in remove {
            if let Some(i) = next.packages.remove(id) {
                gone.push((id.clone(), i));
            }
        }
        next.workloads.retain(|_, members| !members.iter().any(|m| remove.contains(m)));
        {
            let agents = self.agent_context();
            let ctx = self.ctx_with(&warn, &agents);
            for (_, i) in &gone {
                entries::stop_autostart(&ctx, &i.current.entries);
                entries::remove(&ctx, &i.current.applied)?;
            }
        }
        self.state = next;
        self.save()?;
        for (id, i) in gone {
            self.remove_version_dir(&id, &i.current.version);
            if let Some(p) = &i.previous {
                self.remove_version_dir(&id, &p.version);
            }
            self.emit(Event::Removed { id: id.clone(), version: i.current.version.clone() });
            changes.push(Change { id, from: Some(i.current.version), to: None });
        }
        self.refresh_product();
        Ok(changes)
    }

    /// Changes the provider, endpoint, model and key of Taco's agent that is installed, and writes its entries again.
    pub fn reconfigure_taco(&mut self, choice: TacoChoice, key: Option<String>) -> Result<()> {
        self.lock()?;
        let inst = self
            .state
            .packages
            .get(agents::TACO_PACKAGE)
            .cloned()
            .ok_or_else(|| Error::NotInstalled(agents::TACO_PACKAGE.to_string()))?;
        self.set_taco(choice.clone(), key);
        let mut next = self.state.clone();
        next.taco_agent = Some(choice);
        let dir = self.layout.package_dir(agents::TACO_PACKAGE, &inst.current.version);
        let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
        let applied =
            entries::apply(&self.ctx_with(&warn, &self.agent_context_of(&next)), &dir, &inst.current.entries)?;
        if let Some(i) = next.packages.get_mut(agents::TACO_PACKAGE) {
            i.current.applied = applied;
        }
        self.state = next;
        self.save()
    }

    // ---- the Android app ----

    /// The Android app of the feed, downloaded and checked, as `cache/taco-android-<version>.apk`. The file stays
    /// in the cache until [`Installer::discard_android_apk`] or the next call.
    pub fn fetch_android_apk(&mut self, feed: &Feed) -> Result<AndroidApk> {
        self.lock()?;
        let p = feed
            .package(crate::android::PACKAGE_ID)
            .ok_or_else(|| Error::UnknownPackage(crate::android::PACKAGE_ID.into()))?;
        let target = p
            .targets
            .get(crate::android::TARGET)
            .ok_or_else(|| Error::NoTarget { id: p.id.clone(), triple: crate::android::TARGET.into() })?;
        self.emit(Event::Begin { id: p.id.clone(), version: p.version.clone(), size: target.size });
        let archive_path = self.fetch_archive(&p.id, &target.url, &target.sha256, target.size)?;
        let apk = self.layout.cache_dir().join(format!("taco-android-{}.apk", p.version));
        fs::copy(&archive_path, &apk).ctx(|| format!("write {}", apk.display()))?;
        if !self.opts.keep_downloads {
            let _ = fs::remove_file(&archive_path);
        }
        Ok(AndroidApk { version: p.version.clone(), path: apk })
    }

    /// Removes the APK that `fetch_android_apk` made, unless downloads are kept.
    pub fn discard_android_apk(&self, apk: &AndroidApk) {
        if !self.opts.keep_downloads {
            let _ = fs::remove_file(&apk.path);
        }
    }

    // ---- roll back ----

    /// Switches a package back to the version it had before the last update. The version it leaves becomes the
    /// rollback, so a second call goes forward again.
    pub fn rollback(&mut self, id: &str) -> Result<Change> {
        self.lock()?;
        let inst = self.state.packages.get(id).cloned().ok_or_else(|| Error::NotInstalled(id.to_string()))?;
        let prev = inst.previous.clone().ok_or_else(|| Error::NoPrevious(id.to_string()))?;
        self.ensure_editor_closed([id])?;
        let dir = self.layout.package_dir(id, &prev.version);
        if archive::hash_tree(&dir).ok().as_ref() != Some(&prev.files) {
            return Err(Error::Other(format!("the files of {id} {} are damaged; run repair first", prev.version)));
        }
        let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
        let applied = entries::apply(&self.ctx_with(&warn, &self.agent_context()), &dir, &prev.entries)?;
        let mut restored = prev.clone();
        restored.applied = applied;
        let stale: Vec<Applied> =
            inst.current.applied.iter().filter(|a| !restored.applied.contains(a)).cloned().collect();
        let left = inst.current.clone();
        let from = left.version.clone();
        let to = restored.version.clone();
        self.state.packages.insert(
            id.to_string(),
            Installed { current: restored.clone(), previous: Some(left), explicit: inst.explicit },
        );
        if let Err(e) = self.save() {
            self.state.packages.insert(id.to_string(), inst.clone());
            let old_dir = self.layout.package_dir(id, &inst.current.version);
            let _ = entries::apply(&self.ctx_with(&warn, &self.agent_context()), &old_dir, &inst.current.entries);
            return Err(e);
        }
        let agents = self.agent_context();
        let ctx = self.ctx_with(&warn, &agents);
        let _ = entries::remove(&ctx, &stale);
        entries::restart_autostart(&ctx, &dir, &restored.entries);
        self.refresh_product();
        self.emit(Event::RolledBack { id: id.to_string(), from: from.clone(), to: to.clone() });
        Ok(Change { id: id.to_string(), from: Some(from), to: Some(to) })
    }

    // ---- repair ----

    /// Checks every file of the installed versions (current and rollback) against the checksums kept at install
    /// time, downloads again what differs, and makes the system entries again.
    pub fn repair(&mut self) -> Result<RepairReport> {
        self.lock()?;
        self.ensure_editor_closed(self.state.packages.keys().map(String::as_str))?;
        let mut report = RepairReport::default();
        let ids: Vec<String> = self.state.packages.keys().cloned().collect();
        for id in ids {
            let inst = self.state.packages[&id].clone();
            let mut versions = vec![inst.current.clone()];
            versions.extend(inst.previous.clone());
            for v in versions {
                self.check_cancel()?;
                report.checked += 1;
                match self.repair_version(&id, &v) {
                    Ok(0) => {}
                    Ok(n) => {
                        self.emit(Event::Repaired { id: id.clone(), version: v.version.clone(), files: n });
                        report.repaired.push(Change {
                            id: id.clone(),
                            from: Some(v.version.clone()),
                            to: Some(v.version.clone()),
                        });
                    }
                    Err(e) => report.problems.push(format!("{id} {}: {e}", v.version)),
                }
            }
        }
        // Entries of the current versions, made again; they may have been deleted by hand.
        let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
        let mut next = self.state.clone();
        for (id, inst) in next.packages.iter_mut() {
            let dir = self.layout.package_dir(id, &inst.current.version);
            if !dir.is_dir() {
                continue;
            }
            match entries::apply(&self.ctx_with(&warn, &self.agent_context()), &dir, &inst.current.entries) {
                Ok(applied) => inst.current.applied = applied,
                Err(e) => report.problems.push(format!("{id}: entries: {e}")),
            }
        }
        self.state = next;
        self.save()?;
        self.refresh_product();
        Ok(report)
    }

    /// Returns the number of files that were put back.
    fn repair_version(&self, id: &str, v: &Version) -> Result<usize> {
        let dir = self.layout.package_dir(id, &v.version);
        let have = if dir.is_dir() { archive::hash_tree(&dir)? } else { BTreeMap::new() };
        let bad: Vec<&String> = v.files.iter().filter(|(k, sum)| have.get(*k) != Some(*sum)).map(|(k, _)| k).collect();
        if bad.is_empty() {
            return Ok(0);
        }
        let format = Format::detect(v.archive.as_deref(), &v.url)?;
        let archive_path = self.fetch_archive(id, &v.url, &v.sha256, v.size)?;
        let fresh = dir.with_extension("repair");
        remove_dir_if_exists(&fresh)?;
        archive::extract(&archive_path, format, &fresh).inspect_err(|_| {
            let _ = fs::remove_dir_all(&fresh);
        })?;
        let result = (|| {
            if archive::hash_tree(&fresh)? != v.files {
                return Err(Error::Other("the archive does not hold the files that were installed".into()));
            }
            for rel in &bad {
                let src = fresh.join(rel);
                let dest = dir.join(rel);
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent).ctx(|| format!("create {}", parent.display()))?;
                }
                if dest.exists() {
                    fs::remove_file(&dest).ctx(|| format!("remove {}", dest.display()))?;
                }
                fs::copy(&src, &dest).ctx(|| format!("write {}", dest.display()))?;
            }
            Ok(bad.len())
        })();
        let _ = fs::remove_dir_all(&fresh);
        if !self.opts.keep_downloads {
            let _ = fs::remove_file(&archive_path);
        }
        result
    }

    // ---- uninstall ----

    /// Removes every package and its system entries. The settings folder stays unless `remove_settings`.
    pub fn uninstall(&mut self, remove_settings: bool) -> Result<Vec<Change>> {
        self.lock()?;
        let all: BTreeSet<String> = self.state.packages.keys().cloned().collect();
        self.ensure_editor_closed(all.iter().map(String::as_str))?;
        // The installer's own package goes with the rest; taking it out first lets the product entry be cleared.
        let own = self.state.installer.take();
        let changes = match self.remove_packages(&all) {
            Ok(c) => c,
            Err(e) => {
                self.state.installer = own;
                return Err(e);
            }
        };
        if let Some(own) = &own {
            let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
            let _ = entries::remove(&self.ctx_with(&warn, &self.agent_context()), &own.current.applied);
            self.save()?;
        }
        let root = self.layout.root.clone();
        for sub in ["packages", "cache", "bin", "installer"] {
            if let Err(e) = remove_dir_if_exists(&root.join(sub)) {
                self.note(format!("could not remove {}: {e}", root.join(sub).display()));
            }
        }
        let _ = fs::remove_file(self.layout.state_file());
        self.lock = None;
        let _ = fs::remove_file(self.layout.lock_file());
        let _ = fs::remove_dir(&root);
        #[cfg(windows)]
        if root.exists() {
            schedule_removal(&root);
        }
        if remove_settings {
            let dir = &self.layout.config_dir;
            remove_dir_if_exists(dir)
                .map_err(|e| Error::Other(format!("could not remove the settings in {}: {e}", dir.display())))?;
        } else if self.layout.config_dir.exists() {
            self.note(format!("settings and keys stay in {}", self.layout.config_dir.display()));
        }
        Ok(changes)
    }

    // ---- install config ----

    /// The workloads and single packages that would set up this machine again.
    pub fn export_config(&self) -> InstallConfig {
        let in_workload: BTreeSet<&String> = self.state.workloads.values().flatten().collect();
        InstallConfig {
            format: 1,
            channel: self.channel(),
            workloads: self.state.workloads.keys().cloned().collect(),
            packages: self
                .state
                .packages
                .iter()
                .filter(|(id, i)| i.explicit && !in_workload.contains(id))
                .map(|(id, _)| id.clone())
                .collect(),
            taco_agent: self.state.taco_agent.clone(),
        }
    }
}

/// The folder of the installer's own running program cannot be deleted on Windows while it runs: a detached
/// command removes the root a few seconds later.
#[cfg(windows)]
fn schedule_removal(root: &Path) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    // `raw_arg`: the command line goes to cmd as written. With `arg`, Rust escapes the quotes around the path with
    // backslashes and cmd looks for a folder whose name starts with a backslash and a quote.
    let script = format!("/C \"ping -n 4 127.0.0.1 >nul & rmdir /s /q \"{}\"\"", root.display());
    // The child must not inherit the handles this program got from its caller: a file or pipe that a script reads
    // our output through would stay open until the child ends.
    let _ = crate::entries::platform::without_inherited_std_handles(|| {
        Command::new("cmd")
            .raw_arg(&script)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
            .spawn()
    });
}

/// The bytes of all files under `dir`.
fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

fn remove_dir_if_exists(dir: &Path) -> Result<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io(format!("remove {}", dir.display()), e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::{Entry, EntryKind};

    fn test_layout(root: &Path) -> Layout {
        Layout {
            root: root.to_path_buf(),
            config_dir: root.join("config"),
            shortcut_dir: root.join("shortcuts"),
            bin_dir: root.join("bin"),
            autostart_dir: root.join("autostart"),
            unit_dir: root.join("systemd"),
            icon_dir: root.join("icons"),
        }
    }

    #[test]
    fn running_editor_finds_stable_editor_and_ignores_tray() {
        let dir = tempfile::tempdir().unwrap();
        let layout = test_layout(dir.path());
        let mut installer = Installer::with_layout(layout.clone(), Options::default()).unwrap();

        // Populate state with explicit Windows-style editor entry (`taco.exe`) so the test covers both
        // state-derived exe names and filtering out `taco-tray.exe` / `taco-installer-window.exe`.
        let editor_entry = Entry {
            kind: EntryKind::Shortcut,
            name: "Taco".into(),
            exe: "taco.exe".into(),
            title: Some("Taco".into()),
            args: vec![],
            when_exists: None,
            direct: false,
            wm_class: None,
            mime: vec![],
        };
        installer.state.packages.insert(
            EDITOR_ID.into(),
            Installed {
                current: Version {
                    version: "1.0.0".into(),
                    title: "Taco".into(),
                    depends: vec![],
                    url: "http://example.invalid/taco.zip".into(),
                    sha256: "0".repeat(64),
                    size: 1,
                    archive: None,
                    files: BTreeMap::new(),
                    entries: vec![editor_entry],
                    applied: vec![],
                    notes: None,
                },
                previous: None,
                explicit: true,
            },
        );

        let pkg_dir = layout.packages_dir().join(EDITOR_ID);
        let stable_dir = layout.stable_dir();
        let fake = |d: &Path| {
            if d == pkg_dir {
                vec![process::Running { pid: 101, exe: pkg_dir.join("1.0.0").join("taco.exe") }]
            } else if d == stable_dir {
                vec![
                    process::Running { pid: 202, exe: stable_dir.join("taco.exe") },
                    process::Running { pid: 203, exe: stable_dir.join("taco-tray.exe") },
                    process::Running { pid: 204, exe: stable_dir.join("taco-installer-window.exe") },
                ]
            } else {
                vec![]
            }
        };

        let found = installer.running_editor_with(&fake);
        let pids: Vec<u32> = found.iter().map(|r| r.pid).collect();
        assert_eq!(pids, vec![101, 202], "must find both versioned and stable editor, not tray or installer");

        // When only the tray runs from the stable folder, the editor is not considered running.
        let only_tray = |d: &Path| {
            if d == stable_dir {
                vec![process::Running { pid: 203, exe: stable_dir.join("taco-tray.exe") }]
            } else {
                vec![]
            }
        };
        assert!(installer.running_editor_with(&only_tray).is_empty());

        // Without state entries, default editor exe names still match the stable editor and ignore the tray.
        let empty = Installer::with_layout(layout, Options::default()).unwrap();
        let default_exe = if cfg!(windows) { "taco.exe" } else { "taco" };
        let default_tray = if cfg!(windows) { "taco-tray.exe" } else { "taco-tray" };
        let stable_only = |d: &Path| {
            if d == stable_dir {
                vec![
                    process::Running { pid: 301, exe: stable_dir.join(default_exe) },
                    process::Running { pid: 302, exe: stable_dir.join(default_tray) },
                ]
            } else {
                vec![]
            }
        };
        let found_default = empty.running_editor_with(&stable_only);
        assert_eq!(found_default.iter().map(|r| r.pid).collect::<Vec<_>>(), vec![301]);
    }
}
