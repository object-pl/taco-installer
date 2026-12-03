//! The options and commands of the command line. The window program includes this file too (by path), so both
//! accept the same options; each uses only part of it.
#![allow(dead_code)]

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use taco_installer_engine::{Options, settings};

#[derive(Parser)]
#[command(
    name = "taco-installer",
    version,
    about = "Installs, updates, repairs and removes Taco. Without a command it opens the window."
)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Args)]
pub struct Global {
    /// Install folder (default: %LOCALAPPDATA%\Programs\Taco, or ~/.local/share/taco)
    #[arg(long, global = true, value_name = "DIR")]
    pub root: Option<PathBuf>,
    /// Channel of the feed: stable or preview (default: the channel set in the window, then the one of the last
    /// install, then stable)
    #[arg(long, global = true, value_name = "NAME")]
    pub channel: Option<String>,
    /// Address of the feed, instead of the GitHub Releases one; the signature is at the same address plus .sig
    #[arg(long, global = true, value_name = "URL")]
    pub feed_url: Option<String>,
    /// Public key of the feed as 64 hex digits, instead of the release key built into this program
    #[arg(long, global = true, value_name = "HEX")]
    pub feed_key: Option<String>,
    /// HTTP proxy for the feed and the downloads, http://host:port (default: the one saved in the window, then
    /// HTTPS_PROXY)
    #[arg(long, global = true, value_name = "URL")]
    pub proxy: Option<String>,
    /// Keep the downloaded archives in the cache folder
    #[arg(long, global = true)]
    pub keep_downloads: bool,
    /// Do not start or stop programs and do not run systemctl
    #[arg(long, global = true)]
    pub no_activate: bool,
    /// Print only errors
    #[arg(long, short, global = true)]
    pub quiet: bool,
}

#[derive(Subcommand)]
pub enum Command {
    /// Show what is installed, or with --available what the feed offers
    List {
        #[arg(long)]
        available: bool,
    },
    /// Install workloads and packages, with what they depend on
    Install {
        #[arg(long = "workload", value_name = "ID")]
        workloads: Vec<String>,
        #[arg(long = "package", value_name = "ID")]
        packages: Vec<String>,
        /// A taco.installconfig written by `export`
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
        #[command(flatten)]
        kilo: KiloArgs,
        #[command(flatten)]
        taco: TacoArgs,
    },
    /// Change the server, model or key of the Kilo agent that is installed
    Kilo {
        #[command(flatten)]
        kilo: KiloArgs,
    },
    /// Change the provider, endpoint, model or key of the Taco agent that is installed
    TacoAgent {
        #[command(flatten)]
        taco: TacoArgs,
    },
    /// Update installed packages (the installer updates itself first)
    Update {
        /// Update everything installed (the default when no package is named)
        #[arg(long, conflicts_with = "package")]
        all: bool,
        package: Option<String>,
    },
    /// Change what is installed
    Modify {
        #[arg(long = "remove", value_name = "ID", required = true)]
        remove: Vec<String>,
    },
    /// Go back to the version a package had before its last update
    Rollback { package: String },
    /// Check the installed files against their checksums and download again what differs
    Repair,
    /// Remove everything this installer installed
    Uninstall {
        /// Remove all packages (this is what the command does; the flag only makes it explicit)
        #[arg(long)]
        all: bool,
        /// Also remove the settings and the group's keys
        #[arg(long)]
        remove_settings: bool,
    },
    /// Write the workloads, packages and channel to a taco.installconfig
    Export { file: PathBuf },
    /// Android devices
    Android {
        #[command(subcommand)]
        command: AndroidCommand,
    },
}

#[derive(Subcommand)]
pub enum AndroidCommand {
    /// Install or update the Android app over adb (needs adb on the PATH, or TACO_ADB)
    Install {
        /// The serial of the device, from `adb devices` (needed when several are connected)
        #[arg(long, value_name = "SERIAL")]
        device: Option<String>,
        /// Uninstall an old build that is signed with another key without asking (only the Taco app is removed)
        #[arg(long)]
        allow_uninstall: bool,
    },
    /// List the devices adb sees and the version of the app on each
    List,
}

/// What the Kilo agent needs: an OpenAI-compatible server and a model. A key is read from a variable or a file,
/// never from the command line, so that it does not appear in a process list or a shell history.
#[derive(Args, Default, Clone)]
pub struct KiloArgs {
    /// Base address of the OpenAI-compatible server, for example http://192.0.2.10:8000/v1
    #[arg(long, value_name = "URL")]
    pub kilo_url: Option<String>,
    /// Model id the server knows
    #[arg(long, value_name = "ID")]
    pub kilo_model: Option<String>,
    /// Name of an environment variable that holds the API key of the server (stored in machine.toml, in the
    /// entry of the agent)
    #[arg(long, value_name = "VAR", conflicts_with = "kilo_key_file")]
    pub kilo_key_env: Option<String>,
    /// File whose first line is the API key of the server (stored in machine.toml, in the entry of the agent)
    #[arg(long, value_name = "FILE")]
    pub kilo_key_file: Option<PathBuf>,
}

/// What Taco's own agent needs: a provider, an endpoint and a model. A key is read from a variable or a file, never
/// from the command line.
#[derive(Args, Default, Clone)]
pub struct TacoArgs {
    /// `openai` (any OpenAI-compatible server with tool calling; the default) or `anthropic`
    #[arg(long, value_name = "NAME")]
    pub taco_provider: Option<String>,
    /// Base address of the model server, for example http://192.0.2.10:8000/v1 (not needed for anthropic)
    #[arg(long, value_name = "URL")]
    pub taco_endpoint: Option<String>,
    /// Model id the server knows (not needed for anthropic)
    #[arg(long, value_name = "ID")]
    pub taco_model: Option<String>,
    /// Size of the model's window in tokens (the agent assumes 32768 without it)
    #[arg(long, value_name = "N")]
    pub taco_context_tokens: Option<u32>,
    /// Name of an environment variable that holds the API key (stored in machine.toml, in the entry of the agent,
    /// as TACO_AGENT_KEY, or as ANTHROPIC_API_KEY for the provider anthropic)
    #[arg(long, value_name = "VAR", conflicts_with = "taco_key_file")]
    pub taco_key_env: Option<String>,
    /// File whose first line is the API key (stored the same way)
    #[arg(long, value_name = "FILE")]
    pub taco_key_file: Option<PathBuf>,
}

/// The engine options for these arguments, without the saved settings.
pub fn options_without_saved(g: &Global) -> Options {
    Options {
        root: g.root.clone(),
        feed_url: g.feed_url.clone(),
        feed_key: g.feed_key.clone(),
        channel: g.channel.clone(),
        keep_downloads: g.keep_downloads,
        activate: !g.no_activate,
        installer_exe: std::env::current_exe().ok(),
        proxy: g.proxy.clone(),
        cancel: None,
        kilo: None,
        taco_agent: None,
        adb: None,
    }
}

/// The engine options for these arguments, with the settings saved by the window filled in where an argument
/// left something open.
pub fn options(g: &Global) -> Options {
    settings::with_saved(options_without_saved(g))
}

impl Global {
    /// The options as arguments for another program of the installer (the bootstrapper starts the window with them).
    pub fn forwarded(&self) -> Vec<std::ffi::OsString> {
        let mut out: Vec<std::ffi::OsString> = Vec::new();
        let mut pair = |name: &str, value: Option<std::ffi::OsString>| {
            if let Some(v) = value {
                out.push(name.into());
                out.push(v);
            }
        };
        pair("--root", self.root.as_ref().map(|p| p.clone().into_os_string()));
        pair("--channel", self.channel.clone().map(Into::into));
        pair("--feed-url", self.feed_url.clone().map(Into::into));
        pair("--feed-key", self.feed_key.clone().map(Into::into));
        pair("--proxy", self.proxy.clone().map(Into::into));
        if self.keep_downloads {
            out.push("--keep-downloads".into());
        }
        if self.no_activate {
            out.push("--no-activate".into());
        }
        out
    }
}
