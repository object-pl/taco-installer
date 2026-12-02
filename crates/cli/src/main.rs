//! `taco-installer`: the command line of the Taco Installer. It is a thin layer over the engine's `job` module,
//! the code the window runs too. With no command it starts the window program next to it.

mod args;

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use args::{AndroidCommand, Cli, Command, Global, options, options_without_saved};
use clap::Parser;
use taco_installer_engine::job::{self, Job, Outcome};
use taco_installer_engine::{Error, Event, Feed, InstallConfig, Installer, WINDOW_NAME, host_triple};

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
        Event::Begin { id, version, .. } => println!("fetching {id} {version}"),
        Event::Unpacking { id } => println!("unpacking {id}"),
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

/// Runs a job. When the editor is running and a person is at the terminal, says so and offers to try again
/// once it is closed; in a script the error ends the command.
fn run_job(g: &Global, installer: &mut Installer, feed: Option<&Feed>, job: &Job) -> Result<Outcome> {
    loop {
        let interactive = !g.quiet && std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
        match job::run(installer, feed, job) {
            Err(e @ Error::EditorRunning { .. }) if interactive => {
                eprint!("{e}.\nPress Enter to try again, or type q and Enter to stop: ");
                let _ = std::io::stderr().flush();
                let mut line = String::new();
                let read = std::io::stdin().lock().read_line(&mut line);
                if read.is_err() || line.is_empty() || line.trim().eq_ignore_ascii_case("q") {
                    return Err(e.into());
                }
            }
            other => return other.map_err(anyhow::Error::from),
        }
    }
}

/// Starts the window program that sits next to this one, with the same arguments, and returns at once.
fn start_window() -> Result<ExitCode> {
    let me = std::env::current_exe().context("find this program")?;
    let window = me.with_file_name(WINDOW_NAME);
    if !window.is_file() {
        bail!("{} is not next to {}; reinstall the installer", WINDOW_NAME, me.display());
    }
    let mut cmd = std::process::Command::new(&window);
    cmd.args(std::env::args_os().skip(1));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP: the window outlives the console it was started from.
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn().with_context(|| format!("start {}", window.display()))?;
    Ok(ExitCode::SUCCESS)
}

fn run(cli: Cli) -> Result<ExitCode> {
    let g = &cli.global;
    let Some(command) = cli.command else { return start_window() };
    match command {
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
            let mut opts = options_without_saved(g);
            if let Some(path) = config {
                let text = std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
                let c = InstallConfig::parse(&text)?;
                workloads.extend(c.workloads);
                packages.extend(c.packages);
                if opts.channel.is_none() {
                    opts.channel = Some(c.channel);
                }
            }
            if workloads.is_empty() && packages.is_empty() {
                bail!("name something to install: --workload <id>, --package <id> or --config <file>");
            }
            let mut installer = Installer::open(taco_installer_engine::settings::with_saved(opts))?;
            let quiet = g.quiet;
            installer.set_reporter(Box::new(move |e| report(e, quiet)));
            let out = run_job(g, &mut installer, None, &Job::Install { workloads, packages })?;
            if out.changes.is_empty() && !g.quiet {
                println!("everything asked for is installed already");
            }
        }
        Command::Update { all: _, package } => {
            let mut installer = open(g)?;
            let feed = installer.fetch_feed()?;
            // The installer updates itself before it updates anything else, then the new program does the rest.
            if let Some(done) = job::self_update(&mut installer, &feed, env!("CARGO_PKG_VERSION"))? {
                eprintln!("note: the installer updated itself to {}; continuing with the new version", done.version);
                // The new program needs the lock of the install folder.
                drop(installer);
                let args: Vec<_> = std::env::args_os().skip(1).collect();
                let status = job::run_updated(&done.cli, &args, &done.version)
                    .with_context(|| format!("start {}", done.cli.display()))?;
                return Ok(if status.success() { ExitCode::SUCCESS } else { ExitCode::FAILURE });
            }
            let out = run_job(g, &mut installer, Some(&feed), &Job::Update { only: package })?;
            if out.changes.is_empty() && !g.quiet {
                println!("everything is up to date");
            }
        }
        Command::Modify { remove } => {
            let mut installer = open(g)?;
            run_job(g, &mut installer, None, &Job::Remove { ids: remove })?;
        }
        Command::Rollback { package } => {
            let mut installer = open(g)?;
            run_job(g, &mut installer, None, &Job::Rollback { id: package })?;
        }
        Command::Repair => {
            let mut installer = open(g)?;
            let out = run_job(g, &mut installer, None, &Job::Repair)?;
            let r = out.repair.expect("a repair reports");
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
            let out = run_job(g, &mut installer, None, &Job::Uninstall { remove_settings })?;
            if out.changes.is_empty() && !g.quiet {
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
