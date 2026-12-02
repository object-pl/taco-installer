//! The engine's operations: fetch the feed, install, update, modify, roll back, repair, uninstall.
//!
//! A change happens in two steps. First every package that has to change is downloaded, checked and unpacked
//! into its own folder `packages/<id>/<version>`; nothing that is installed is touched, so a failure here (a
//! wrong checksum, a broken archive, no network) leaves the previous install as it was. Then the system
//! entries are repointed and `state.json` is replaced atomically; that rename is the switch.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use time::OffsetDateTime;

use crate::archive::{self, Format};
use crate::config::InstallConfig;
use crate::download::Http;
use crate::entries::{self, Context};
use crate::error::{Error, IoContext, Result};
use crate::feed::{self, Feed, Package, host_triple};
use crate::keys::trusted_keys;
use crate::paths::Layout;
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
    /// Replaces the GitHub Releases address of the feed (the `.sig` file is next to it).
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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Download { id: String, done: u64, total: u64 },
    Installed { id: String, version: String },
    Updated { id: String, from: String, to: String },
    RolledBack { id: String, from: String, to: String },
    Removed { id: String, version: String },
    Repaired { id: String, version: String, files: usize },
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
}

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
}

impl Installer {
    pub fn open(opts: Options) -> Result<Installer> {
        let layout = Layout::detect(opts.root.as_deref())?;
        Self::with_layout(layout, opts)
    }

    /// Like `open`, with the folders given. For tests, and for callers that know better than the environment.
    pub fn with_layout(layout: Layout, opts: Options) -> Result<Installer> {
        let state = State::load(&layout.state_file())?;
        Ok(Installer { layout, opts, state, http: Http::new(), reporter: Box::new(|_| {}), lock: None })
    }

    pub fn set_reporter(&mut self, reporter: Reporter) {
        self.reporter = reporter;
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

    fn ctx_with<'a>(&'a self, warn: &'a dyn Fn(&str)) -> Context<'a> {
        Context { layout: &self.layout, activate: self.opts.activate, warn }
    }

    // ---- the feed ----

    /// Downloads the feed of the channel and its signature, checks signature, format, expiry and age, and
    /// remembers its time so that an older feed is refused later.
    pub fn fetch_feed(&mut self) -> Result<Feed> {
        let channel = self.channel();
        let url = self.opts.feed_url.clone().unwrap_or_else(|| default_feed_url(&channel));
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
            })
            .collect()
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
        if let Some(c) = &self.opts.channel
            && self.state.channel.as_deref() != Some(c.as_str())
        {
            self.state.channel = Some(c.clone());
        }
        self.commit(staged, explicit, workloads)
    }

    /// Downloads (or takes from the cache), checks and unpacks one package version into its own folder.
    fn stage(&mut self, p: &Package) -> Result<Staged> {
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
        };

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
        let mut changes = Vec::new();
        let mut dropped: Vec<(String, Version)> = Vec::new();
        let mut stale_entries: Vec<Applied> = Vec::new();
        let mut switched: Vec<usize> = Vec::new();

        for (n, s) in staged.iter().enumerate() {
            let dir = self.layout.package_dir(&s.id, &s.record.version);
            let applied = match entries::apply(&self.ctx_with(&warn), &dir, &s.record.entries) {
                Ok(a) => a,
                Err(e) => {
                    // Point the entries of the packages already switched back, and drop the new folders.
                    for &k in &switched {
                        if let Some(old) = self.state.packages.get(&staged[k].id) {
                            let old_dir = self.layout.package_dir(&staged[k].id, &old.current.version);
                            let _ = entries::apply(&self.ctx_with(&warn), &old_dir, &old.current.entries);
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
        let ctx = self.ctx_with(&ctx_warn);
        let _ = entries::remove(&ctx, &stale_entries);
        for s in &staged {
            let dir = self.layout.package_dir(&s.id, &s.record.version);
            entries::restart_autostart(&ctx, &dir, &s.record.entries);
        }
        for (id, v) in &dropped {
            self.remove_version_dir(id, &v.version);
        }
        self.refresh_product();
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
        let ctx = self.ctx_with(&warn);
        let result = if self.state.packages.is_empty() {
            entries::clear_product(&ctx)
        } else {
            let version = self
                .state
                .packages
                .get("taco-editor")
                .or_else(|| self.state.packages.values().next())
                .map(|i| i.current.version.clone())
                .unwrap_or_default();
            entries::set_product(&ctx, &version, self.opts.installer_exe.as_deref())
        };
        if let Err(e) = result {
            self.note(format!("the uninstall entry could not be written: {e}"));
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
            let ctx = self.ctx_with(&warn);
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

    // ---- roll back ----

    /// Switches a package back to the version it had before the last update. The version it leaves becomes the
    /// rollback, so a second call goes forward again.
    pub fn rollback(&mut self, id: &str) -> Result<Change> {
        self.lock()?;
        let inst = self.state.packages.get(id).cloned().ok_or_else(|| Error::NotInstalled(id.to_string()))?;
        let prev = inst.previous.clone().ok_or_else(|| Error::NoPrevious(id.to_string()))?;
        let dir = self.layout.package_dir(id, &prev.version);
        if archive::hash_tree(&dir).ok().as_ref() != Some(&prev.files) {
            return Err(Error::Other(format!("the files of {id} {} are damaged; run repair first", prev.version)));
        }
        let warn = |m: &str| (self.reporter)(&Event::Note(m.to_string()));
        let applied = entries::apply(&self.ctx_with(&warn), &dir, &prev.entries)?;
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
            let _ = entries::apply(&self.ctx_with(&warn), &old_dir, &inst.current.entries);
            return Err(e);
        }
        let ctx = self.ctx_with(&warn);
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
        let mut report = RepairReport::default();
        let ids: Vec<String> = self.state.packages.keys().cloned().collect();
        for id in ids {
            let inst = self.state.packages[&id].clone();
            let mut versions = vec![inst.current.clone()];
            versions.extend(inst.previous.clone());
            for v in versions {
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
            match entries::apply(&self.ctx_with(&warn), &dir, &inst.current.entries) {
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
        let changes = self.remove_packages(&all)?;
        let root = self.layout.root.clone();
        for sub in ["packages", "cache", "bin"] {
            if let Err(e) = remove_dir_if_exists(&root.join(sub)) {
                self.note(format!("could not remove {}: {e}", root.join(sub).display()));
            }
        }
        let _ = fs::remove_file(self.layout.state_file());
        self.lock = None;
        let _ = fs::remove_file(self.layout.lock_file());
        let _ = fs::remove_dir(&root);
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
        }
    }
}

fn remove_dir_if_exists(dir: &Path) -> Result<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io(format!("remove {}", dir.display()), e)),
    }
}
