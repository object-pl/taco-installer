//! The engine of the Taco Installer.
//!
//! It reads the signed feed of Taco releases, resolves packages and workloads, downloads and checks the
//! archives, installs them into `packages/<id>/<version>`, switches `state.json` atomically, rolls back to the
//! previous version, repairs files against the checksums it kept, and uninstalls. The window and the command
//! line are thin layers on top of [`Installer`].
//!
//! No program inside a package runs while it is installed. What a package needs from the system comes from
//! the feed and is made by [`entries`] from a fixed list.

pub mod agents;
pub mod android;
pub mod archive;
pub mod config;
pub mod download;
pub mod entries;
pub mod error;
pub mod feed;
pub mod installer;
pub mod job;
pub mod keys;
pub mod paths;
pub mod process;
pub mod resolve;
pub mod rust;
pub mod settings;
pub mod state;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;

/// The channel used when no option, no saved setting and no earlier install names one: `stable`, or the value of
/// `TACO_DEFAULT_CHANNEL` when the program was built with it set. The release workflow builds the programs of the
/// rolling preview release with `preview`, so a bootstrapper downloaded from there follows the preview feed.
pub const DEFAULT_CHANNEL: &str = match option_env!("TACO_DEFAULT_CHANNEL") {
    Some(channel) => channel,
    None => "stable",
};

pub use agents::{TacoChoice, TacoSetup};
pub use config::InstallConfig;
pub use entries::NodeService;
pub use error::{Error, Result};
pub use feed::{Feed, Package, Workload, host_triple};
pub use installer::{
    AndroidApk, CLI_NAME, Change, EDITOR_ID, Event, InstalledInfo, InstalledInstaller, Installer, InstallerOffer,
    Options, Plan, PlanItem, RepairReport, WINDOW_NAME, default_feed_url,
};
pub use paths::Layout;
pub use settings::Settings;
