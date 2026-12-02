//! `taco-installer`: the command line of the Taco Installer. It is a thin layer over the engine.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use taco_installer_engine::{Change, Event, Feed, InstallConfig, Installer, Options, host_triple};

#[derive(Parser)]
#[command(name = "taco-installer", version, about = "Installs, updates, repairs and removes Taco")]
struct Cli {
    #[command(flatten)]
    global: Global,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Global {
    /// Install folder (default: %LOCALAPPDATA%\Programs\Taco, or ~/.local/share/taco)
    #[arg(long, global = true, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Channel of the feed: stable or preview (default: the channel of the last install, then stable)
    #[arg(long, global = true, value_name = "NAME")]
    channel: Option<String>,
    /// Address of the feed, instead of the GitHub Releases one; the signature is at the same address plus .sig
    #[arg(long, global = true, value_name = "URL")]
    feed_url: Option<String>,
    /// Public key of the feed as 64 hex digits, instead of the release key built into this program
    #[arg(long, global = true, value_name = "HEX")]
    feed_key: Option<String>,
    /// Keep the downloaded archives in the cache folder
    #[arg(long, global = true)]
    keep_downloads: bool,
    /// Do not start or stop programs and do not run systemctl
    #[arg(long, global = true)]
    no_activate: bool,
    /// Print only errors
    #[arg(long, short, global = true)]
    quiet: bool,
}

#[derive(Subcommand)]
enum Command {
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
    },
    /// Update installed packages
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
    /// Android devices (comes in phase I3)
    Android {
        #[command(subcommand)]
        command: AndroidCommand,
    },
}

#[derive(Subcommand)]
enum AndroidCommand {
    /// Install the Android app over adb
    Install {
        #[arg(long)]
        device: Option<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn options(g: &Global) -> Options {
    Options {
        root: g.root.clone(),
        feed_url: g.feed_url.clone(),
        feed_key: g.feed_key.clone(),
        channel: g.channel.clone(),
        keep_downloads: g.keep_downloads,
        activate: !g.no_activate,
        installer_exe: std::env::current_exe().ok(),
    }
}

fn open(g: &Global) -> Result<Installer> {
    let mut installer = Installer::open(options(g)).map_err(anyhow::Error::from)?;
    let quiet = g.quiet;
    installer.set_reporter(Box::new(move |e| report(e, quiet)));
    Ok(installer)
}

fn report(e: &Event, quiet: bool) {
    match e {
        Event::Note(m) => eprintln!("note: {m}"),
        _ if quiet => {}
        Event::Download { id, done, total } => {
            if *total > 0 {
                println!("downloading {id}: {} of {} MB", done / 1_000_000, total / 1_000_000);
            } else {
                println!("downloading {id}: {} MB", done / 1_000_000);
            }
        }
        Event::Installed { id, version } => println!("installed {id} {version}"),
        Event::Updated { id, from, to } => println!("updated {id} {from} -> {to}"),
        Event::RolledBack { id, from, to } => println!("rolled back {id} {from} -> {to}"),
        Event::Removed { id, version } => println!("removed {id} {version}"),
        Event::Repaired { id, version, files } => println!("repaired {id} {version}: {files} file(s)"),
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let g = &cli.global;
    match cli.command {
        Command::List { available } => {
            let mut installer = open(g)?;
            if !available {
                let list = installer.installed();
                if list.is_empty() {
                    println!("nothing is installed");
                }
                for i in list {
                    let previous = i.previous.map(|p| format!(" (previous {p})")).unwrap_or_default();
                    let kind = if i.explicit { "" } else { " [dependency]" };
                    println!("{} {}{previous}{kind}", i.id, i.version);
                }
                return Ok(ExitCode::SUCCESS);
            }
            let feed = installer.fetch_feed()?;
            print_available(&installer, &feed);
        }
        Command::Install { workloads, packages, config } => {
            let (mut workloads, mut packages) = (workloads, packages);
            let mut g_channel = None;
            if let Some(path) = config {
                let text = std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
                let c = InstallConfig::parse(&text)?;
                workloads.extend(c.workloads);
                packages.extend(c.packages);
                g_channel = Some(c.channel);
            }
            if workloads.is_empty() && packages.is_empty() {
                bail!("name something to install: --workload <id>, --package <id> or --config <file>");
            }
            let mut opts = options(g);
            if opts.channel.is_none() {
                opts.channel = g_channel;
            }
            let mut installer = Installer::open(opts)?;
            let quiet = g.quiet;
            installer.set_reporter(Box::new(move |e| report(e, quiet)));
            let feed = installer.fetch_feed()?;
            let changes = installer.install(&feed, &workloads, &packages)?;
            if changes.is_empty() && !g.quiet {
                println!("everything asked for is installed already");
            }
        }
        Command::Update { all: _, package } => {
            let mut installer = open(g)?;
            let feed = installer.fetch_feed()?;
            let changes = installer.update(&feed, package.as_deref())?;
            if changes.is_empty() && !g.quiet {
                println!("everything is up to date");
            }
        }
        Command::Modify { remove } => {
            let mut installer = open(g)?;
            installer.modify_remove(&remove)?;
        }
        Command::Rollback { package } => {
            let mut installer = open(g)?;
            installer.rollback(&package)?;
        }
        Command::Repair => {
            let mut installer = open(g)?;
            let r = installer.repair()?;
            if !g.quiet {
                println!("checked {} installed version(s), repaired {}", r.checked, r.repaired.len());
            }
            if !r.problems.is_empty() {
                for p in &r.problems {
                    eprintln!("problem: {p}");
                }
                return Ok(ExitCode::FAILURE);
            }
        }
        Command::Uninstall { all: _, remove_settings } => {
            let mut installer = open(g)?;
            let changes: Vec<Change> = installer.uninstall(remove_settings)?;
            if changes.is_empty() && !g.quiet {
                println!("nothing was installed");
            }
        }
        Command::Export { file } => {
            let installer = open(g)?;
            let c = installer.export_config();
            std::fs::write(&file, c.to_json()).with_context(|| format!("write {}", file.display()))?;
            if !g.quiet {
                println!("wrote {}", file.display());
            }
        }
        Command::Android { command: AndroidCommand::Install { .. } } => {
            eprintln!("android install is not available yet; it comes in phase I3 of the installer");
            return Ok(ExitCode::FAILURE);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_available(installer: &Installer, feed: &Feed) {
    let have: std::collections::BTreeSet<String> = installer.installed().into_iter().map(|i| i.id).collect();
    println!("channel {}, published {}, for {}", feed.channel, feed.published, host_triple());
    println!("workloads:");
    for w in &feed.workloads {
        println!("  {}: {} ({})", w.id, w.title, w.packages.join(", "));
    }
    println!("packages:");
    for p in &feed.packages {
        let supported = p.targets.contains_key(host_triple());
        let state = if !supported {
            "not built for this platform"
        } else if have.contains(&p.id) {
            "installed"
        } else {
            "available"
        };
        println!("  {} {} - {state}", p.id, p.version);
    }
}
