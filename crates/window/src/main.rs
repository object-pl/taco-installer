//! `taco-installer-window`: the window of the Taco Installer as a program of its own. On Windows it is a GUI
//! program, so no console window opens next to it; `taco-installer` with no command, the Start menu entry and
//! the bootstrapper start it. It takes the same options as `taco-installer`.

// A release build on Windows is a GUI program. Errors go to stderr, which a caller can redirect to a file.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[path = "../../cli/src/args.rs"]
mod args;

use clap::Parser;

/// What the window program accepts: the options of `Global`, no command.
#[derive(Parser)]
#[command(name = "taco-installer-window", version, about = "The window of the Taco Installer")]
struct WindowCli {
    #[command(flatten)]
    global: args::Global,
}

fn main() {
    let cli = WindowCli::parse();
    if let Err(e) = taco_installer_window::run(args::options(&cli.global)) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
