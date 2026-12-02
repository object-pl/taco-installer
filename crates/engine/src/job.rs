//! The operations that the command line and the window both run, as data. Each front end builds a [`Job`] from
//! its own input (arguments, ticked boxes) and calls [`run`]; nothing else decides what an operation does.
//! Also here: the installer's self-update, which both front ends run before other updates.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitStatus};

use crate::error::Result;
use crate::feed::Feed;
use crate::installer::{Change, InstalledInstaller, Installer, RepairReport};

/// Set (to the new version) in the environment of a program that the installer started after it updated itself,
/// so that the new program does not update itself again.
pub const UPDATED_ENV: &str = "TACO_INSTALLER_UPDATED";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    Install {
        workloads: Vec<String>,
        packages: Vec<String>,
    },
    /// Update `only`, or everything that is installed.
    Update {
        only: Option<String>,
    },
    /// What the Modify screen applies: the additions first, then the removals.
    Modify {
        add_workloads: Vec<String>,
        add_packages: Vec<String>,
        remove: Vec<String>,
    },
    /// Remove packages and the dependencies nothing else needs.
    Remove {
        ids: Vec<String>,
    },
    Rollback {
        id: String,
    },
    Repair,
    Uninstall {
        remove_settings: bool,
    },
}

impl Job {
    /// Whether the job reads the feed (repair, removal and rollback use what the installer kept).
    pub fn needs_feed(&self) -> bool {
        match self {
            Job::Install { .. } | Job::Update { .. } => true,
            Job::Modify { add_workloads, add_packages, .. } => !add_workloads.is_empty() || !add_packages.is_empty(),
            _ => false,
        }
    }
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub changes: Vec<Change>,
    /// Set by a repair.
    pub repair: Option<RepairReport>,
}

/// Runs the job. `feed` is the feed the caller already fetched; without one a job that needs it fetches its own.
pub fn run(installer: &mut Installer, feed: Option<&Feed>, job: &Job) -> Result<Outcome> {
    let fetched;
    let feed = match feed {
        Some(f) => Some(f),
        None if job.needs_feed() => {
            fetched = installer.fetch_feed()?;
            Some(&fetched)
        }
        None => None,
    };
    let mut out = Outcome::default();
    match job {
        Job::Install { workloads, packages } => {
            out.changes = installer.install(feed.expect("fetched above"), workloads, packages)?;
        }
        Job::Update { only } => {
            out.changes = installer.update(feed.expect("fetched above"), only.as_deref())?;
        }
        Job::Modify { add_workloads, add_packages, remove } => {
            if let Some(feed) = feed {
                out.changes = installer.install(feed, add_workloads, add_packages)?;
            }
            if !remove.is_empty() {
                out.changes.extend(installer.modify_remove(remove)?);
            }
        }
        Job::Remove { ids } => out.changes = installer.modify_remove(ids)?,
        Job::Rollback { id } => out.changes = vec![installer.rollback(id)?],
        Job::Repair => {
            let report = installer.repair()?;
            out.changes = report.repaired.clone();
            out.repair = Some(report);
        }
        Job::Uninstall { remove_settings } => out.changes = installer.uninstall(*remove_settings)?,
    }
    Ok(out)
}

/// Installs the installer package of `feed` when it is newer than `running` (the version of the program that
/// asks). `Ok(None)` when nothing is to be done: the feed has no installer package, the running program is as new
/// as the feed's, or this program was started by an update already.
pub fn self_update(installer: &mut Installer, feed: &Feed, running: &str) -> Result<Option<InstalledInstaller>> {
    if std::env::var_os(UPDATED_ENV).is_some() {
        return Ok(None);
    }
    match installer.installer_offer(feed, running) {
        Some(offer) if offer.newer => installer.install_installer(feed),
        _ => Ok(None),
    }
}

/// Runs the updated program with the arguments of this one, waits, and returns its exit status. The command
/// line uses this, so a script sees the result of the command it started.
pub fn run_updated(exe: &Path, args: &[OsString], version: &str) -> std::io::Result<ExitStatus> {
    Command::new(exe).args(args).env(UPDATED_ENV, version).status()
}

/// Starts the updated program and does not wait. The window uses this and then closes itself.
pub fn start_updated(exe: &Path, args: &[OsString], version: &str) -> std::io::Result<()> {
    Command::new(exe).args(args).env(UPDATED_ENV, version).spawn().map(|_| ())
}
