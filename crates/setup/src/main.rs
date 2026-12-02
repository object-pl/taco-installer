//! `taco-setup` (published as `TacoSetup.exe` on Windows): the bootstrapper of the Taco Installer. It reads the
//! signed feed, checks it, installs the installer package into the install folder (`installer/<version>`, with
//! its Start menu entry and "Apps and features" entry) and starts the installer window. It takes the options of
//! `taco-installer` (`--root`, `--channel`, `--feed-url`, `--feed-key`, `--proxy`, `--no-activate`).

// A release build on Windows is a GUI program, so no console window opens. Problems are shown in a message box.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[path = "../../cli/src/args.rs"]
mod args;

use clap::Parser;
use taco_installer_engine::{Event, Installer};

#[derive(Parser)]
#[command(name = "taco-setup", version, about = "Installs the Taco Installer and starts it")]
struct SetupCli {
    #[command(flatten)]
    global: args::Global,
    /// Install the installer but do not open the window
    #[arg(long)]
    no_start: bool,
}

fn main() {
    let cli = SetupCli::parse();
    if let Err(message) = run(&cli) {
        eprintln!("error: {message}");
        show_error(&message);
        std::process::exit(1);
    }
}

fn run(cli: &SetupCli) -> Result<(), String> {
    let quiet = cli.global.quiet;
    let mut installer = Installer::open(args::options(&cli.global)).map_err(|e| e.to_string())?;
    installer.set_reporter(Box::new(move |e| match e {
        Event::Note(m) => eprintln!("note: {m}"),
        Event::Begin { id, version, .. } if !quiet => println!("fetching {id} {version}"),
        Event::Installed { id, version } if !quiet => println!("installed {id} {version}"),
        _ => {}
    }));
    let feed =
        installer.fetch_feed().map_err(|e| format!("The feed could not be read or did not pass the checks: {e}"))?;
    let done = installer
        .install_installer(&feed)
        .map_err(|e| format!("The installer could not be installed: {e}"))?
        .ok_or_else(|| {
            format!("The feed has no installer for this platform ({}).", taco_installer_engine::host_triple())
        })?;
    // Let go of the install folder's lock before the window opens.
    drop(installer);
    if cli.no_start {
        return Ok(());
    }
    let mut cmd = std::process::Command::new(&done.window);
    cmd.args(cli.global.forwarded());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn().map_err(|e| format!("Could not start {}: {e}", done.window.display()))?;
    Ok(())
}

/// Shows the problem in a message box when the program has nowhere else to say it: started from Explorer or the
/// Start menu it has no standard error. With one (a terminal, a pipe, a file) the message went there already, and a
/// box would stop a script until someone pressed OK.
#[cfg(windows)]
fn show_error(message: &str) {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    // SAFETY: reads this process's own standard error handle.
    let stderr = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    if !stderr.is_null() && stderr != INVALID_HANDLE_VALUE {
        return;
    }
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (text, title) = (wide(message), wide("Taco Setup"));
    // SAFETY: both strings are NUL-terminated UTF-16 and live until the call returns.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

#[cfg(not(windows))]
fn show_error(_message: &str) {}
