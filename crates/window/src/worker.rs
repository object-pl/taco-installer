//! The worker thread. Every operation that touches the network or the disk runs here, through the same
//! `taco_installer_engine::job` the command line uses; the window thread only sends requests and reads replies.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use taco_installer_engine::android::{self, AppResult, DeviceInfo};
use taco_installer_engine::job::{self, Job, Outcome};
use taco_installer_engine::{
    Error, Event, Feed, Installer, InstallerOffer, KiloChoice, Options, Plan, PlanItem, TacoChoice,
};

/// One installed package, as the window shows it.
#[derive(Debug, Clone)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub version: String,
    pub previous: Option<String>,
    pub explicit: bool,
    pub notes: Option<String>,
    /// Bytes on the disk.
    pub size: u64,
}

/// What a refresh found: the installed packages, the feed (or why there is none) and the installer's own state.
#[derive(Debug)]
pub struct Snapshot {
    pub root: PathBuf,
    pub channel: String,
    pub installed: Vec<Row>,
    pub feed: Result<Arc<Feed>, String>,
    pub installer_version: Option<String>,
    pub offer: Option<InstallerOffer>,
    /// Process ids of the running editor of this install.
    pub running_editor: Vec<u32>,
    /// The server and model that were chosen for Kilo, when they were.
    pub kilo: Option<KiloChoice>,
    /// The provider, endpoint and model chosen for Taco's agent, when they were.
    pub taco_agent: Option<TacoChoice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The editor of the install is running; closing it and trying again helps.
    EditorRunning,
    Cancelled,
    Other,
}

#[derive(Debug)]
pub struct JobError {
    pub message: String,
    pub kind: Failure,
}

impl From<&Error> for JobError {
    fn from(e: &Error) -> JobError {
        let kind = match e {
            Error::EditorRunning { .. } => Failure::EditorRunning,
            Error::Cancelled => Failure::Cancelled,
            _ => Failure::Other,
        };
        JobError { message: e.to_string(), kind }
    }
}

pub enum Request {
    Refresh(Box<Options>),
    Plan {
        opts: Box<Options>,
        feed: Arc<Feed>,
        workloads: Vec<String>,
        packages: Vec<String>,
    },
    Run {
        opts: Box<Options>,
        feed: Option<Arc<Feed>>,
        job: Job,
        cancel: Arc<AtomicBool>,
    },
    /// Looks for adb and lists the devices with the version of the app on each.
    AndroidScan(Box<Options>),
    /// Installs the app from the feed on one device. `allow_uninstall` is the answer to the question about an old
    /// build with another signature.
    AndroidInstall {
        opts: Box<Options>,
        feed: Arc<Feed>,
        serial: String,
        label: String,
        allow_uninstall: bool,
    },
}

pub enum Reply {
    Refreshed(Box<Snapshot>),
    Planned(Result<Plan, String>),
    /// What a job is about to do, so that the progress screen lists every package before it starts.
    Queue(Vec<PlanItem>),
    Progress(Event),
    Done {
        job: Job,
        result: Result<Outcome, JobError>,
    },
    Android(AndroidInfo),
    /// The device has an old build with another signature; the person has to say whether it goes.
    AndroidAsk {
        serial: String,
        label: String,
        message: String,
    },
    AndroidDone {
        label: String,
        result: Result<String, JobError>,
    },
    /// The installer package was updated; this is the window program of the new version.
    SelfUpdated {
        exe: PathBuf,
        version: String,
    },
}

/// Starts the worker. It ends when the sender is dropped.
pub fn spawn() -> (Sender<Request>, Receiver<Reply>) {
    let (req_tx, req_rx) = mpsc::channel::<Request>();
    let (rep_tx, rep_rx) = mpsc::channel::<Reply>();
    std::thread::Builder::new()
        .name("installer-worker".into())
        .spawn(move || {
            for request in req_rx {
                handle(request, &rep_tx);
            }
        })
        .expect("the worker thread starts");
    (req_tx, rep_rx)
}

fn open(opts: Options, replies: &Sender<Reply>) -> Result<Installer, Error> {
    let mut installer = Installer::open(opts)?;
    // The reporter must be Sync; a Mutex around the sender makes it so on every Rust version we build with.
    let tx = Mutex::new(replies.clone());
    installer.set_reporter(Box::new(move |e| {
        if let Ok(tx) = tx.lock() {
            let _ = tx.send(Reply::Progress(e.clone()));
        }
    }));
    Ok(installer)
}

fn handle(request: Request, replies: &Sender<Reply>) {
    match request {
        Request::Refresh(opts) => refresh(*opts, replies),
        Request::Plan { opts, feed, workloads, packages } => {
            let plan =
                open(*opts, replies).and_then(|i| i.plan(&feed, &workloads, &packages)).map_err(|e| e.to_string());
            let _ = replies.send(Reply::Planned(plan));
        }
        Request::Run { opts, feed, job, cancel } => run(*opts, feed, job, cancel, replies),
        Request::AndroidScan(opts) => android_scan(*opts, replies),
        Request::AndroidInstall { opts, feed, serial, label, allow_uninstall } => {
            android_install(*opts, feed, serial, label, allow_uninstall, replies)
        }
    }
}

fn refresh(opts: Options, replies: &Sender<Reply>) {
    let mut installer = match open(opts, replies) {
        Ok(i) => i,
        Err(e) => {
            let _ = replies.send(Reply::Refreshed(Box::new(Snapshot {
                root: PathBuf::new(),
                channel: String::new(),
                installed: Vec::new(),
                feed: Err(e.to_string()),
                installer_version: None,
                offer: None,
                running_editor: Vec::new(),
                kilo: None,
                taco_agent: None,
            })));
            return;
        }
    };
    let feed = installer.fetch_feed().map(Arc::new).map_err(|e| e.to_string());
    let mut offer = None;
    if let Ok(f) = &feed {
        let running = env!("CARGO_PKG_VERSION");
        offer = installer.installer_offer(f, running);
        // The installer updates itself before it offers anything else.
        match job::self_update(&mut installer, f, running) {
            Ok(Some(done)) => {
                let _ = replies.send(Reply::SelfUpdated { exe: done.window, version: done.version });
            }
            Ok(None) => {}
            Err(e) => {
                let _ =
                    replies.send(Reply::Progress(Event::Note(format!("the installer could not update itself: {e}"))));
            }
        }
    }
    let installed = installer
        .installed()
        .into_iter()
        .map(|i| Row {
            size: installer.installed_size(&i.id),
            id: i.id,
            title: i.title,
            version: i.version,
            previous: i.previous,
            explicit: i.explicit,
            notes: i.notes,
        })
        .collect();
    let snapshot = Snapshot {
        root: installer.layout.root.clone(),
        channel: installer.channel(),
        installed,
        feed,
        installer_version: installer.installer_version(),
        offer,
        running_editor: installer.running_editor().iter().map(|r| r.pid).collect(),
        kilo: installer.state().kilo.clone(),
        taco_agent: installer.state().taco_agent.clone(),
    };
    let _ = replies.send(Reply::Refreshed(Box::new(snapshot)));
}

fn run(mut opts: Options, feed: Option<Arc<Feed>>, job: Job, cancel: Arc<AtomicBool>, replies: &Sender<Reply>) {
    opts.cancel = Some(cancel);
    let result = (|| -> Result<Outcome, Error> {
        let mut installer = open(opts, replies)?;
        if let Some(f) = &feed {
            let (workloads, packages): (Vec<String>, Vec<String>) = match &job {
                Job::Install { workloads, packages } => (workloads.clone(), packages.clone()),
                Job::Modify { add_workloads, add_packages, .. } => (add_workloads.clone(), add_packages.clone()),
                Job::Update { only } => {
                    let ids: Vec<String> = match only {
                        Some(id) => vec![id.clone()],
                        None => installer.installed().into_iter().map(|i| i.id).collect(),
                    };
                    (Vec::new(), ids.into_iter().filter(|id| f.package(id).is_some()).collect())
                }
                _ => (Vec::new(), Vec::new()),
            };
            if let Ok(plan) = installer.plan(f, &workloads, &packages) {
                let _ = replies.send(Reply::Queue(plan.items));
            }
        }
        job::run(&mut installer, feed.as_deref(), &job)
    })();
    let result = result.map_err(|e| JobError::from(&e));
    let _ = replies.send(Reply::Done { job, result });
}

/// What the window knows about Android devices.
#[derive(Debug, Clone)]
pub struct AndroidInfo {
    /// Why adb cannot be used (not found, or it failed); `None` when it answered.
    pub problem: Option<String>,
    pub devices: Vec<DeviceInfo>,
}

fn android_scan(opts: Options, replies: &Sender<Reply>) {
    let info = match open(opts, replies).and_then(|i| i.adb()).and_then(|adb| android::scan(&adb)) {
        Ok(devices) => AndroidInfo { problem: None, devices },
        Err(e) => AndroidInfo { problem: Some(e.to_string()), devices: Vec::new() },
    };
    let _ = replies.send(Reply::Android(info));
}

fn android_install(
    opts: Options,
    feed: Arc<Feed>,
    serial: String,
    label: String,
    allow_uninstall: bool,
    replies: &Sender<Reply>,
) {
    let mut asked: Option<String> = None;
    let result = (|| -> Result<String, Error> {
        let mut installer = open(opts, replies)?;
        let adb = installer.adb()?;
        let apk = installer.fetch_android_apk(&feed)?;
        let mut confirm = |message: &str| {
            if allow_uninstall {
                true
            } else {
                asked = Some(message.to_string());
                false
            }
        };
        let outcome = android::install_app(&adb, &serial, &apk.path, &mut confirm);
        installer.discard_android_apk(&apk);
        Ok(match outcome? {
            AppResult::Installed { replaced_old_build } => {
                let old = if replaced_old_build { "removed the old build and " } else { "" };
                format!("{old}installed the app {} on {label}. {}", apk.version, android::PAIRING_HINT)
            }
            AppResult::Declined => String::new(),
        })
    })();
    match (result, asked) {
        (Ok(text), None) => {
            let _ = replies.send(Reply::AndroidDone { label, result: Ok(text) });
        }
        (Ok(_), Some(message)) => {
            let _ = replies.send(Reply::AndroidAsk { serial, label, message });
        }
        (Err(e), _) => {
            let _ = replies.send(Reply::AndroidDone { label, result: Err(JobError::from(&e)) });
        }
    }
}
