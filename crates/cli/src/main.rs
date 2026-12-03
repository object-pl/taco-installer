//! `taco-installer`: the command line of the Taco Installer. It is a thin layer over the engine's `job` module,
//! the code the window runs too. With no command it starts the window program next to it.

mod args;

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use args::{AndroidCommand, Cli, Command, Global, KiloArgs, TacoArgs, options, options_without_saved};
use clap::Parser;
use taco_installer_engine::android::{self, AppResult, DeviceState};
use taco_installer_engine::job::{self, Job, Outcome};
use taco_installer_engine::{
    Error, Event, Feed, InstallConfig, Installer, KiloChoice, TacoChoice, WINDOW_NAME, host_triple,
};

/// The server, model and key given on the command line. `Ok(None)` when none of them is given. The key is read
/// from the variable or the file the options name, and is never printed.
fn kilo_from_args(a: &KiloArgs) -> Result<Option<(Option<KiloChoice>, Option<String>)>> {
    let key = match (&a.kilo_key_env, &a.kilo_key_file) {
        (Some(var), _) => Some(std::env::var(var).with_context(|| format!("the variable {var} is not set"))?),
        (None, Some(file)) => {
            let text = std::fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
            Some(text.lines().next().unwrap_or("").trim().to_string())
        }
        (None, None) => None,
    }
    .filter(|k| !k.is_empty());
    let choice = match (&a.kilo_url, &a.kilo_model) {
        (Some(url), Some(model)) => Some(KiloChoice::new(url, model)?),
        (None, None) => None,
        _ => bail!("--kilo-url and --kilo-model go together"),
    };
    Ok(if choice.is_none() && key.is_none() { None } else { Some((choice, key)) })
}

/// The key named by a variable or a file, never printed. The first line of a file, trimmed; empty is no key.
fn read_key(env: &Option<String>, file: &Option<std::path::PathBuf>) -> Result<Option<String>> {
    Ok(match (env, file) {
        (Some(var), _) => Some(std::env::var(var).with_context(|| format!("the variable {var} is not set"))?),
        (None, Some(file)) => {
            let text = std::fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
            Some(text.lines().next().unwrap_or("").trim().to_string())
        }
        (None, None) => None,
    }
    .filter(|k| !k.is_empty()))
}

/// The provider, endpoint, model and key given on the command line. `Ok(None)` when none is given. A key alone
/// is fine: it goes to the choice that is there already.
fn taco_from_args(a: &TacoArgs) -> Result<Option<(Option<TacoChoice>, Option<String>)>> {
    let key = read_key(&a.taco_key_env, &a.taco_key_file)?;
    let any = a.taco_provider.is_some()
        || a.taco_endpoint.is_some()
        || a.taco_model.is_some()
        || a.taco_context_tokens.is_some();
    let choice = if any {
        Some(TacoChoice::new(
            a.taco_provider.as_deref().unwrap_or(""),
            a.taco_endpoint.as_deref().unwrap_or(""),
            a.taco_model.as_deref().unwrap_or(""),
            a.taco_context_tokens,
        )?)
    } else {
        None
    };
    Ok(if choice.is_none() && key.is_none() { None } else { Some((choice, key)) })
}

fn at_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

fn ask_line(question: &str) -> Option<String> {
    eprint!("{question}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(n) if n > 0 => Some(line.trim().to_string()),
        _ => None,
    }
}

/// Asks for the provider, the endpoint and the model of the Taco agent at a terminal.
fn ask_taco() -> Option<TacoChoice> {
    eprintln!(
        "The Taco agent talks to an OpenAI-compatible server with tool calling (a vLLM or Ollama on your network),"
    );
    eprintln!(
        "or to the Anthropic API (provider anthropic). A key is not asked for; give one with --taco-key-env or --taco-key-file."
    );
    let provider = ask_line("Provider, openai or anthropic (empty: openai): ")?;
    let anthropic = provider.eq_ignore_ascii_case("anthropic");
    let (url_question, model_question) = if anthropic {
        ("Address of the API (empty: the agent's default): ", "Model id (empty: the agent's default): ")
    } else {
        ("Address of the server (for example http://192.0.2.10:8000/v1): ", "Model id: ")
    };
    let url = ask_line(url_question)?;
    let model = ask_line(model_question)?;
    match TacoChoice::new(&provider, &url, &model, None) {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("{e}");
            None
        }
    }
}

/// Asks for the server and the model of Kilo at a terminal.
fn ask_kilo() -> Option<KiloChoice> {
    eprintln!("The Kilo agent talks to an OpenAI-compatible server (for example a vLLM or Ollama on your network).");
    eprintln!("No key is asked for; give one with --kilo-key-env or --kilo-key-file if the server needs it.");
    let url = ask_line("Address of the server (for example http://192.0.2.10:8000/v1): ")?;
    let model = ask_line("Model id: ")?;
    match KiloChoice::new(&url, &model) {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("{e}");
            None
        }
    }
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
        Command::Install { workloads, packages, config, kilo, taco } => {
            let (mut workloads, mut packages) = (workloads, packages);
            let mut opts = options_without_saved(g);
            let mut kilo_choice = None;
            let given = kilo_from_args(&kilo)?;
            let mut taco_choice = None;
            let taco_given = taco_from_args(&taco)?;
            if let Some(path) = config {
                let text = std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
                let c = InstallConfig::parse(&text)?;
                workloads.extend(c.workloads);
                packages.extend(c.packages);
                kilo_choice = c.kilo;
                taco_choice = c.taco_agent;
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
            let key = given.as_ref().and_then(|(_, k)| k.clone());
            let choice = given
                .and_then(|(c, _)| c)
                .or(kilo_choice)
                .or_else(|| key.as_ref().and_then(|_| installer.kilo_choice()));
            if let Some(c) = &choice {
                installer.set_kilo(c.clone(), key.clone());
            }
            let taco_key = taco_given.as_ref().and_then(|(_, k)| k.clone());
            let taco_now = taco_given
                .and_then(|(c, _)| c)
                .or(taco_choice)
                .or_else(|| taco_key.as_ref().and_then(|_| installer.taco_choice()));
            if let Some(c) = &taco_now {
                installer.set_taco(c.clone(), taco_key.clone());
            }
            let job = Job::Install { workloads, packages };
            let out = loop {
                match run_job(g, &mut installer, None, &job) {
                    Err(e)
                        if matches!(e.downcast_ref::<Error>(), Some(Error::KiloNeeded))
                            && at_terminal()
                            && !g.quiet =>
                    {
                        match ask_kilo() {
                            Some(c) => installer.set_kilo(c, key.clone()),
                            None => return Err(e),
                        }
                    }
                    Err(e)
                        if matches!(e.downcast_ref::<Error>(), Some(Error::TacoNeeded))
                            && at_terminal()
                            && !g.quiet =>
                    {
                        match ask_taco() {
                            Some(c) => installer.set_taco(c, taco_key.clone()),
                            None => return Err(e),
                        }
                    }
                    other => break other?,
                }
            };
            // An installed agent that this run did not touch gets the new server, model or key.
            if let Some(c) = choice
                && installer.state().packages.contains_key("agent-kilo")
                && !out.changes.iter().any(|c| c.id == "agent-kilo")
            {
                installer.reconfigure_kilo(c, key)?;
            }
            if let Some(c) = taco_now
                && installer.state().packages.contains_key("taco-agent")
                && !out.changes.iter().any(|c| c.id == "taco-agent")
            {
                installer.reconfigure_taco(c, taco_key)?;
            }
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
        Command::Kilo { kilo } => {
            let Some((choice, key)) = kilo_from_args(&kilo)? else {
                bail!("give --kilo-url and --kilo-model, or --kilo-key-env / --kilo-key-file");
            };
            let mut installer = open(g)?;
            let choice = choice
                .or_else(|| installer.kilo_choice())
                .context("no server is set yet: give --kilo-url and --kilo-model")?;
            installer.reconfigure_kilo(choice, key)?;
            if !g.quiet {
                println!("the Kilo agent now uses the server in the entries of machine.toml");
            }
        }
        Command::TacoAgent { taco } => {
            let Some((choice, key)) = taco_from_args(&taco)? else {
                bail!(
                    "give --taco-endpoint and --taco-model (and --taco-provider), or --taco-key-env / --taco-key-file"
                );
            };
            let mut installer = open(g)?;
            let choice = choice
                .or_else(|| installer.taco_choice())
                .context("nothing is set yet: give --taco-endpoint and --taco-model")?;
            installer.reconfigure_taco(choice, key)?;
            if !g.quiet {
                println!("the Taco agent now uses the settings in the entries of machine.toml");
            }
        }
        Command::Android { command } => return android_command(g, command),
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

fn android_command(g: &Global, command: AndroidCommand) -> Result<ExitCode> {
    let adb = android::find_adb()?;
    match command {
        AndroidCommand::List => {
            let devices = adb.devices()?;
            if devices.is_empty() {
                println!("no device is connected");
            }
            for d in &devices {
                let app = match (&d.state,) {
                    (DeviceState::Ready,) => match adb.installed_version(&d.serial)? {
                        Some(v) => format!("app {v}"),
                        None => "app not installed".to_string(),
                    },
                    _ => format!("{:?}", d.state),
                };
                println!("{}  {app}", d.label());
            }
        }
        AndroidCommand::Install { device, allow_uninstall } => {
            let devices = adb.devices()?;
            let target = android::choose_device(&devices, device.as_deref())?;
            let mut installer = open(g)?;
            let feed = installer.fetch_feed()?;
            let offered = feed
                .package(android::PACKAGE_ID)
                .map(|p| p.version.clone())
                .with_context(|| format!("the {} feed has no {} package", feed.channel, android::PACKAGE_ID))?;
            let have = adb.installed_version(&target.serial)?;
            if !g.quiet {
                match &have {
                    Some(v) => println!("{} has the app {v}; the feed has {offered}", target.label()),
                    None => println!("{} has no Taco app yet; the feed has {offered}", target.label()),
                }
            }
            let apk = installer.fetch_android_apk(&feed)?;
            let mut confirm = |text: &str| {
                eprintln!("{text}");
                if allow_uninstall {
                    eprintln!("--allow-uninstall is given: removing it.");
                    return true;
                }
                if !at_terminal() {
                    eprintln!("Not at a terminal: nothing was changed. Run again with --allow-uninstall to do it.");
                    return false;
                }
                ask_line("Uninstall the old app and install this one? [y/N] ")
                    .is_some_and(|a| a.eq_ignore_ascii_case("y") || a.eq_ignore_ascii_case("yes"))
            };
            let result = android::install_app(&adb, &target.serial, &apk.path, &mut confirm);
            installer.discard_android_apk(&apk);
            match result? {
                AppResult::Installed { replaced_old_build } => {
                    if !g.quiet {
                        if replaced_old_build {
                            println!("removed the old build and installed the app {}", apk.version);
                        } else {
                            println!("installed the app {} on {}", apk.version, target.label());
                        }
                        println!("{}", android::PAIRING_HINT);
                    }
                }
                AppResult::Declined => {
                    eprintln!("the app on the device was left as it is");
                    return Ok(ExitCode::FAILURE);
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
