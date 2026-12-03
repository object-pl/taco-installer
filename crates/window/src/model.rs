//! The state of the window and what the buttons do. Nothing here draws; `view.rs` reads a [`Vm`] copy of it.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};

use taco_installer_engine::job::{Job, Outcome};
use taco_installer_engine::{
    Event, Feed, KiloChoice, KiloSetup, Options, Plan, PlanItem, Settings, TacoChoice, TacoSetup, host_triple,
};
use taco_ui::widgets::{InputState, TabsState};
use taco_ui::{Cx, Entity};

use crate::worker::{AndroidInfo, Failure, Reply, Request, Row, Snapshot};

/// The screens of the window. Each is a tab; Modify and Progress are reached from buttons as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Installed,
    Available,
    Modify,
    Progress,
    Settings,
}

impl Screen {
    pub const ALL: [Screen; 5] =
        [Screen::Installed, Screen::Available, Screen::Modify, Screen::Progress, Screen::Settings];

    pub fn id(self) -> &'static str {
        match self {
            Screen::Installed => "installed",
            Screen::Available => "available",
            Screen::Modify => "modify",
            Screen::Progress => "progress",
            Screen::Settings => "settings",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Screen::Installed => "Installed",
            Screen::Available => "Available",
            Screen::Modify => "Modify",
            Screen::Progress => "Progress",
            Screen::Settings => "Settings",
        }
    }

    pub fn from_id(id: &str) -> Screen {
        Screen::ALL.into_iter().find(|s| s.id() == id).unwrap_or(Screen::Installed)
    }
}

#[derive(Debug, Clone)]
pub enum FeedState {
    Loading,
    Ready(Arc<Feed>),
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum PlanState {
    /// Nothing is selected that is not installed already.
    Nothing,
    Computing,
    Ready(Plan),
    Failed(String),
}

/// What a button of the Installed screen asks to confirm first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    Remove {
        id: String,
        title: String,
    },
    RemoveAll,
    /// The device has an old build with another signature; removing it deletes the app data on the device.
    AndroidReplace {
        serial: String,
        label: String,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Waiting,
    Downloading { done: u64, total: u64 },
    Unpacking,
    Done(String),
}

#[derive(Debug, Clone)]
pub struct ProgressRow {
    pub id: String,
    pub version: String,
    pub step: Step,
}

/// How the last operation ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    Finished(String),
    Cancelled,
    /// The editor is running: closing it and pressing Retry runs the job again.
    EditorRunning(String),
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct ProgressState {
    pub title: String,
    pub rows: Vec<ProgressRow>,
    pub running: bool,
    pub ending: Option<Ending>,
}

impl ProgressState {
    fn idle() -> ProgressState {
        ProgressState { title: String::new(), rows: Vec::new(), running: false, ending: None }
    }

    fn row(&mut self, id: &str, version: &str) -> &mut ProgressRow {
        if let Some(i) = self.rows.iter().position(|r| r.id == id) {
            if !version.is_empty() {
                self.rows[i].version = version.to_string();
            }
            return &mut self.rows[i];
        }
        self.rows.push(ProgressRow { id: id.into(), version: version.into(), step: Step::Waiting });
        self.rows.last_mut().expect("just pushed")
    }
}

/// Entities the view and the handlers share. Every field is a copyable handle.
#[derive(Clone, Copy)]
pub struct App {
    pub model: Entity<Model>,
    pub tabs: Entity<TabsState>,
    pub modify_tabs: Entity<TabsState>,
    pub proxy: Entity<InputState>,
    pub root: Entity<InputState>,
    /// The fields for Kilo: server address, model id and an optional key.
    pub kilo_url: Entity<InputState>,
    pub kilo_model: Entity<InputState>,
    pub kilo_key: Entity<InputState>,
    /// The fields for Taco's agent: provider (openai or anthropic), endpoint, model id, context tokens and an optional key.
    pub taco_provider: Entity<InputState>,
    pub taco_endpoint: Entity<InputState>,
    pub taco_model: Entity<InputState>,
    pub taco_context: Entity<InputState>,
    pub taco_key: Entity<InputState>,
    pub scroll: [Entity<taco_ui::widgets::Scroll>; 5],
}

pub struct Model {
    base: Options,
    /// The install folder chosen on the Modify screen before the first install.
    root_override: Option<PathBuf>,
    pub settings: Settings,
    tx: Sender<Request>,
    rx: Receiver<Reply>,
    /// Requests sent and not yet answered; while it is above zero the window asks for frames to read replies.
    busy: usize,
    pub snapshot: Option<Snapshot>,
    pub feed: FeedState,
    /// The packages the Modify screen has ticked.
    pub selected: BTreeSet<String>,
    selection_touched: bool,
    pub plan: PlanState,
    pub confirm: Option<Confirm>,
    /// The "Also remove settings and keys" box of the Settings screen.
    pub remove_settings: bool,
    pub progress: ProgressState,
    cancel: Option<Arc<AtomicBool>>,
    last_job: Option<Job>,
    /// Status messages, newest last; the status bar speaks the last one.
    pub messages: Vec<String>,
    /// Android devices, once adb was asked.
    pub android: Option<AndroidInfo>,
    /// What the person typed for Kilo when they applied a change that installs it.
    kilo: Option<KiloSetup>,
    /// The same for Taco's agent.
    taco: Option<TacoSetup>,
    /// The label of the device that the progress screen is about, while an Android install runs.
    pub android_label: Option<String>,
    /// Set by the window program when it has to close for an update of the installer.
    pub relaunch: Option<(PathBuf, String)>,
}

/// The copy of the model that one frame is built from.
#[derive(Clone)]
pub struct Vm {
    pub screen: Screen,
    pub snapshot: Option<SnapshotView>,
    pub feed: FeedState,
    pub selected: BTreeSet<String>,
    pub plan: PlanState,
    pub confirm: Option<Confirm>,
    pub remove_settings: bool,
    pub progress: ProgressState,
    pub message: Option<String>,
    pub settings: Settings,
    pub busy: bool,
    pub android: Option<AndroidInfo>,
    /// The Modify screen would install Kilo and has no server for it yet: it shows the fields.
    pub needs_kilo: bool,
    /// The same for Taco's agent: the fields for provider, endpoint and model.
    pub needs_taco: bool,
}

#[derive(Clone)]
pub struct SnapshotView {
    pub root: PathBuf,
    pub channel: String,
    pub installed: Vec<Row>,
    pub installer_version: Option<String>,
    pub running_editor: Vec<u32>,
    pub kilo: Option<KiloChoice>,
    pub taco_agent: Option<TacoChoice>,
}

impl Model {
    pub fn new(base: Options, tx: Sender<Request>, rx: Receiver<Reply>) -> Model {
        let settings =
            taco_installer_engine::Layout::detect(base.root.as_deref()).map(|l| Settings::load(&l)).unwrap_or_default();
        Model {
            base,
            root_override: None,
            settings,
            tx,
            rx,
            busy: 0,
            snapshot: None,
            feed: FeedState::Loading,
            selected: BTreeSet::new(),
            selection_touched: false,
            plan: PlanState::Nothing,
            confirm: None,
            remove_settings: false,
            progress: ProgressState::idle(),
            cancel: None,
            last_job: None,
            messages: Vec::new(),
            relaunch: None,
            android: None,
            kilo: None,
            taco: None,
            android_label: None,
        }
    }

    /// The engine options for the next request: what the program was started with, then the saved settings.
    pub fn options(&self) -> Options {
        let mut o = self.base.clone();
        if let Some(r) = &self.root_override {
            o.root = Some(r.clone());
        }
        if let Some(c) = &self.settings.channel {
            o.channel = Some(c.clone());
        }
        if o.proxy.is_none() {
            o.proxy = self.settings.proxy.clone();
        }
        o.keep_downloads |= self.settings.keep_downloads;
        if self.kilo.is_some() {
            o.kilo = self.kilo.clone();
        }
        if self.taco.is_some() {
            o.taco_agent = self.taco.clone();
        }
        o
    }

    /// Whether the ticks would install Kilo while no server and model are known for it.
    pub fn needs_kilo(&self) -> bool {
        self.selected.contains(taco_installer_engine::agents::KILO_PACKAGE)
            && !self.is_installed(taco_installer_engine::agents::KILO_PACKAGE)
            && self.snapshot.as_ref().is_none_or(|s| s.kilo.is_none())
            && self.kilo.is_none()
    }

    /// Remembers what the person typed for Kilo; the next job passes it to the engine.
    pub fn set_kilo(&mut self, setup: KiloSetup) {
        self.kilo = Some(setup);
    }

    /// Whether the ticks would install Taco's agent while nothing is known about its provider, endpoint and model.
    pub fn needs_taco(&self) -> bool {
        self.selected.contains(taco_installer_engine::agents::TACO_PACKAGE)
            && !self.is_installed(taco_installer_engine::agents::TACO_PACKAGE)
            && self.snapshot.as_ref().is_none_or(|s| s.taco_agent.is_none())
            && self.taco.is_none()
    }

    /// Remembers what the person typed for Taco's agent; the next job passes it to the engine.
    pub fn set_taco(&mut self, setup: TacoSetup) {
        self.taco = Some(setup);
    }

    /// Asks adb again which devices are connected.
    pub fn rescan_android(&mut self) {
        self.android = None;
        self.busy += 1;
        let _ = self.tx.send(Request::AndroidScan(Box::new(self.options())));
    }

    /// Installs or updates the app on a device. `allow_uninstall` is the answer to the question about an old build.
    pub fn start_android(&mut self, serial: &str, label: &str, allow_uninstall: bool) {
        let FeedState::Ready(feed) = self.feed.clone() else {
            self.say("The feed is not read yet.");
            return;
        };
        self.confirm = None;
        self.android_label = Some(label.to_string());
        self.progress = ProgressState {
            title: format!("Installing the app on {label}"),
            rows: Vec::new(),
            running: true,
            ending: None,
        };
        self.busy += 1;
        self.say(format!("Installing the app on {label}..."));
        let _ = self.tx.send(Request::AndroidInstall {
            opts: Box::new(self.options()),
            feed,
            serial: serial.to_string(),
            label: label.to_string(),
            allow_uninstall,
        });
    }

    pub fn is_installed(&self, id: &str) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.installed.iter().any(|r| r.id == id))
    }

    pub fn nothing_installed(&self) -> bool {
        self.snapshot.as_ref().is_none_or(|s| s.installed.is_empty())
    }

    pub fn vm(&self, screen: Screen) -> Vm {
        Vm {
            screen,
            snapshot: self.snapshot.as_ref().map(|s| SnapshotView {
                root: s.root.clone(),
                channel: s.channel.clone(),
                installed: s.installed.clone(),
                installer_version: s.installer_version.clone(),
                running_editor: s.running_editor.clone(),
                kilo: s.kilo.clone(),
                taco_agent: s.taco_agent.clone(),
            }),
            feed: self.feed.clone(),
            selected: self.selected.clone(),
            plan: self.plan.clone(),
            confirm: self.confirm.clone(),
            remove_settings: self.remove_settings,
            progress: self.progress.clone(),
            message: self.messages.last().cloned(),
            settings: self.settings.clone(),
            busy: self.busy > 0,
            android: self.android.clone(),
            needs_kilo: self.needs_kilo(),
            needs_taco: self.needs_taco(),
        }
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.messages.push(text.into());
        if self.messages.len() > 20 {
            self.messages.remove(0);
        }
    }

    // ---- requests ----

    pub fn refresh(&mut self) {
        self.feed = FeedState::Loading;
        self.busy += 1;
        let _ = self.tx.send(Request::Refresh(Box::new(self.options())));
        self.busy += 1;
        let _ = self.tx.send(Request::AndroidScan(Box::new(self.options())));
    }

    /// Asks the worker what the ticked packages would download and take on the disk.
    pub fn request_plan(&mut self) {
        let FeedState::Ready(feed) = &self.feed else {
            self.plan = PlanState::Nothing;
            return;
        };
        let (add_workloads, add_packages, _) = self.changes(feed);
        if add_workloads.is_empty() && add_packages.is_empty() {
            self.plan = PlanState::Nothing;
            return;
        }
        self.plan = PlanState::Computing;
        self.busy += 1;
        let _ = self.tx.send(Request::Plan {
            opts: Box::new(self.options()),
            feed: feed.clone(),
            workloads: add_workloads,
            packages: add_packages,
        });
    }

    /// What the ticked boxes change: workloads to add (fully ticked, with something new in them), single
    /// packages to add, and installed packages to remove.
    fn changes(&self, feed: &Feed) -> (Vec<String>, Vec<String>, Vec<String>) {
        let Some(snapshot) = &self.snapshot else { return (Vec::new(), Vec::new(), Vec::new()) };
        let have: BTreeSet<&str> = snapshot.installed.iter().map(|r| r.id.as_str()).collect();
        let add: BTreeSet<&String> = self.selected.iter().filter(|id| !have.contains(id.as_str())).collect();
        let mut workloads = Vec::new();
        let mut covered: BTreeSet<&String> = BTreeSet::new();
        for w in &feed.workloads {
            let whole = !w.packages.is_empty() && w.packages.iter().all(|p| self.selected.contains(p));
            let brings = w.packages.iter().any(|p| add.contains(p));
            if whole && brings {
                workloads.push(w.id.clone());
                covered.extend(w.packages.iter());
            }
        }
        let packages = add.iter().filter(|id| !covered.contains(*id)).map(|id| (*id).clone()).collect();
        let remove = snapshot
            .installed
            .iter()
            .filter(|r| r.explicit && !self.selected.contains(&r.id))
            .map(|r| r.id.clone())
            .collect();
        (workloads, packages, remove)
    }

    /// Whether the Modify screen has anything to apply.
    pub fn has_changes(&self) -> bool {
        match &self.feed {
            FeedState::Ready(feed) => {
                let (w, p, r) = self.changes(feed);
                !(w.is_empty() && p.is_empty() && r.is_empty())
            }
            _ => false,
        }
    }

    pub fn toggle_package(&mut self, id: &str, on: bool) {
        self.selection_touched = true;
        if on {
            self.selected.insert(id.to_string());
        } else {
            self.selected.remove(id);
        }
        self.request_plan();
    }

    pub fn toggle_workload(&mut self, id: &str, on: bool) {
        self.selection_touched = true;
        if let FeedState::Ready(feed) = &self.feed
            && let Some(w) = feed.workload(id)
        {
            for p in &w.packages {
                if on {
                    self.selected.insert(p.clone());
                } else {
                    self.selected.remove(p);
                }
            }
        }
        self.request_plan();
    }

    /// Resets the ticks to what is installed, then adds `preselect`.
    pub fn open_modify(&mut self, preselect: Option<&str>) {
        self.selected = self
            .snapshot
            .as_ref()
            .map(|s| s.installed.iter().filter(|r| r.explicit).map(|r| r.id.clone()).collect())
            .unwrap_or_default();
        self.selection_touched = false;
        if let Some(id) = preselect {
            self.selected.insert(id.to_string());
        }
        self.request_plan();
    }

    /// Starts the job of the Modify screen. Returns false when nothing is ticked differently.
    pub fn apply_modify(&mut self, root: Option<PathBuf>) -> bool {
        let FeedState::Ready(feed) = self.feed.clone() else { return false };
        let (add_workloads, add_packages, remove) = self.changes(&feed);
        if add_workloads.is_empty() && add_packages.is_empty() && remove.is_empty() {
            return false;
        }
        self.start(Job::Modify { add_workloads, add_packages, remove }, root);
        true
    }

    pub fn start(&mut self, job: Job, root: Option<PathBuf>) {
        if root.is_some() {
            self.root_override = root;
        }
        let feed = match &self.feed {
            FeedState::Ready(f) if job.needs_feed() => Some(f.clone()),
            _ => None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        self.progress = ProgressState { title: describe(&job), rows: Vec::new(), running: true, ending: None };
        self.confirm = None;
        self.busy += 1;
        self.say(format!("{}...", describe(&job)));
        let opts = Box::new(self.options());
        self.last_job = Some(job.clone());
        let _ = self.tx.send(Request::Run { opts, feed, job, cancel });
    }

    /// Runs the last job again (after the editor was closed).
    pub fn retry(&mut self) {
        if let Some(job) = self.last_job.clone() {
            self.start(job, None);
        }
    }

    pub fn cancel(&mut self) {
        if let Some(c) = &self.cancel {
            c.store(true, Ordering::Relaxed);
            self.say("Cancelling...");
        }
    }

    pub fn running(&self) -> bool {
        self.progress.running
    }

    /// Saves a changed setting and reads the feed again, since the channel and the proxy decide what it says.
    pub fn save_settings(&mut self) {
        let layout = taco_installer_engine::Layout::detect(self.options().root.as_deref());
        match layout.map(|l| self.settings.save(&l)) {
            Ok(Ok(())) => self.say("Settings saved."),
            Ok(Err(e)) => self.say(format!("Settings could not be saved: {e}")),
            Err(e) => self.say(format!("Settings could not be saved: {e}")),
        }
        self.refresh();
    }

    // ---- replies ----

    /// Reads what the worker has sent. Returns the screen to show when a reply asks for one.
    pub fn pump(&mut self, cx: &mut Cx) -> Option<Screen> {
        let mut screen = None;
        while let Ok(reply) = self.rx.try_recv() {
            if let Some(s) = self.on_reply(reply) {
                screen = Some(s);
            }
        }
        if self.busy > 0 {
            cx.request_frame_at(cx.now() + 0.1);
        }
        screen
    }

    fn on_reply(&mut self, reply: Reply) -> Option<Screen> {
        match reply {
            Reply::Refreshed(snapshot) => {
                self.busy = self.busy.saturating_sub(1);
                self.feed = match &snapshot.feed {
                    Ok(f) => FeedState::Ready(f.clone()),
                    Err(e) => FeedState::Failed(e.clone()),
                };
                if !self.selection_touched {
                    self.selected = snapshot.installed.iter().filter(|r| r.explicit).map(|r| r.id.clone()).collect();
                }
                if let Err(e) = &snapshot.feed {
                    self.say(format!("The feed could not be read: {e}"));
                }
                self.snapshot = Some(*snapshot);
                self.request_plan();
            }
            Reply::Planned(plan) => {
                self.busy = self.busy.saturating_sub(1);
                self.plan = match plan {
                    Ok(p) if p.items.is_empty() => PlanState::Nothing,
                    Ok(p) => PlanState::Ready(p),
                    Err(e) => PlanState::Failed(e),
                };
            }
            Reply::Queue(items) => {
                for PlanItem { id, version, .. } in items {
                    let row = self.progress.row(&id, &version);
                    row.step = Step::Waiting;
                }
            }
            Reply::Progress(event) => self.on_event(event),
            Reply::Done { job, result } => {
                self.busy = self.busy.saturating_sub(1);
                self.cancel = None;
                self.progress.running = false;
                let ending = match result {
                    Ok(outcome) => Ending::Finished(summary(&job, &outcome)),
                    Err(e) => match e.kind {
                        Failure::Cancelled => Ending::Cancelled,
                        Failure::EditorRunning => Ending::EditorRunning(e.message),
                        Failure::Other => Ending::Failed(e.message),
                    },
                };
                let text = match &ending {
                    Ending::Finished(s) => s.clone(),
                    Ending::Cancelled => "Cancelled. What was installed before is unchanged.".to_string(),
                    Ending::EditorRunning(m) | Ending::Failed(m) => m.clone(),
                };
                self.say(text);
                self.progress.ending = Some(ending);
                // The installed list and the feed comparison are read again from disk.
                self.selection_touched = false;
                self.refresh();
                return Some(Screen::Progress);
            }
            Reply::Android(info) => {
                self.busy = self.busy.saturating_sub(1);
                self.android = Some(info);
            }
            Reply::AndroidAsk { serial, label, message } => {
                self.busy = self.busy.saturating_sub(1);
                self.progress.running = false;
                self.progress.rows.clear();
                self.android_label = None;
                self.say(message.clone());
                self.confirm = Some(Confirm::AndroidReplace { serial, label, message });
                return Some(Screen::Installed);
            }
            Reply::AndroidDone { label, result } => {
                self.busy = self.busy.saturating_sub(1);
                self.progress.running = false;
                self.android_label = None;
                let ending = match result {
                    Ok(text) => {
                        for row in &mut self.progress.rows {
                            row.step = Step::Done("installed".into());
                        }
                        Ending::Finished(text)
                    }
                    Err(e) => Ending::Failed(e.message),
                };
                let text = match &ending {
                    Ending::Finished(s) | Ending::Failed(s) => s.clone(),
                    _ => format!("Done with {label}."),
                };
                self.say(text);
                self.progress.ending = Some(ending);
                self.rescan_android();
                return Some(Screen::Progress);
            }
            Reply::SelfUpdated { exe, version } => {
                self.say(format!("The installer updated itself to {version}; restarting."));
                self.relaunch = Some((exe, version));
            }
        }
        None
    }

    fn on_event(&mut self, event: Event) {
        match event {
            Event::Note(m) => self.say(m),
            Event::Begin { id, version, size } => {
                if !self.progress.running && self.progress.ending.is_some() {
                    self.progress = ProgressState::idle();
                }
                let row = self.progress.row(&id, &version);
                row.step = Step::Downloading { done: 0, total: size };
            }
            Event::Download { id, done, total } => {
                self.progress.row(&id, "").step = Step::Downloading { done, total };
            }
            Event::Unpacking { id } => self.progress.row(&id, "").step = Step::Unpacking,
            Event::Installed { id, version } => {
                self.progress.row(&id, &version).step = Step::Done(format!("installed {version}"));
            }
            Event::Updated { id, from, to } => {
                self.progress.row(&id, &to).step = Step::Done(format!("updated {from} to {to}"));
            }
            Event::RolledBack { id, from, to } => {
                self.progress.row(&id, &to).step = Step::Done(format!("rolled back {from} to {to}"));
            }
            Event::Removed { id, version } => {
                self.progress.row(&id, &version).step = Step::Done(format!("removed {version}"));
            }
            Event::Repaired { id, version, files } => {
                self.progress.row(&id, &version).step = Step::Done(format!("repaired {files} file(s)"));
            }
        }
    }
}

fn describe(job: &Job) -> String {
    match job {
        Job::Install { .. } => "Installing".into(),
        Job::Update { only: Some(id) } => format!("Updating {id}"),
        Job::Update { only: None } => "Updating".into(),
        Job::Modify { .. } => "Applying changes".into(),
        Job::Remove { ids } => format!("Removing {}", ids.join(", ")),
        Job::Rollback { id } => format!("Rolling back {id}"),
        Job::Repair => "Repairing".into(),
        Job::Uninstall { .. } => "Removing everything".into(),
    }
}

fn summary(job: &Job, outcome: &Outcome) -> String {
    if let Some(r) = &outcome.repair {
        if !r.problems.is_empty() {
            return format!("Repair finished with problems: {}", r.problems.join("; "));
        }
        return format!("Checked {} installed version(s), repaired {}.", r.checked, r.repaired.len());
    }
    if outcome.changes.is_empty() {
        return match job {
            Job::Update { .. } => "Everything is up to date.".into(),
            Job::Uninstall { .. } => "Nothing was installed.".into(),
            _ => "Nothing had to change.".into(),
        };
    }
    let parts: Vec<String> = outcome
        .changes
        .iter()
        .map(|c| match (&c.from, &c.to) {
            (None, Some(to)) => format!("installed {} {to}", c.id),
            (Some(from), Some(to)) => format!("{} {from} to {to}", c.id),
            (Some(from), None) => format!("removed {} {from}", c.id),
            (None, None) => c.id.clone(),
        })
        .collect();
    format!("Finished: {}.", parts.join(", "))
}

/// A download size for people: `12.3 MB`, `640 KB`.
pub fn size_text(bytes: u64) -> String {
    const MB: f64 = 1_000_000.0;
    let b = bytes as f64;
    if b >= 1000.0 * MB {
        format!("{:.1} GB", b / (1000.0 * MB))
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if bytes >= 1000 {
        format!("{} KB", bytes / 1000)
    } else {
        format!("{bytes} B")
    }
}

/// Packages of the feed that are not installed and have a build for this platform.
pub fn available<'a>(feed: &'a Feed, installed: &[Row]) -> Vec<&'a taco_installer_engine::Package> {
    feed.packages
        .iter()
        .filter(|p| p.targets.contains_key(host_triple()) && !installed.iter().any(|r| r.id == p.id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_people_say_them() {
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(640_000), "640 KB");
        assert_eq!(size_text(12_300_000), "12.3 MB");
        assert_eq!(size_text(2_500_000_000), "2.5 GB");
    }

    #[test]
    fn screens_round_trip_through_their_ids() {
        for s in Screen::ALL {
            assert_eq!(Screen::from_id(s.id()), s);
        }
        assert_eq!(Screen::from_id("nonsense"), Screen::Installed);
    }
}
