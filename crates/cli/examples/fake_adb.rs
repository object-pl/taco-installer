//! A stand-in for `adb`, for the Gherkin scenarios of `android install`. It keeps its state in the folder named by
//! `FAKE_ADB_DIR`:
//!
//! - `devices.txt`: one device per line, `<serial> <state> [model]`.
//! - `<serial>.app`: present when the app is installed; holds `signer=<name> version=<v>`.
//! - `log.txt`: every command line it was run with, so that a test can check what was touched.
//!
//! It knows only what the installer asks: `devices -l`, `-s <serial> shell pm path|dumpsys package pl.taco.editor`,
//! `-s <serial> install -r <apk>` and `-s <serial> uninstall <package>`. The APK is a text with `signer=` and
//! `version=` words (the testkit's `PackageSpec::android`). Everything here is fake data.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const APP: &str = "pl.taco.editor";

fn word(text: &str, key: &str) -> String {
    text.split_whitespace().find_map(|w| w.strip_prefix(key)).unwrap_or("").to_string()
}

fn main() -> ExitCode {
    let dir = PathBuf::from(std::env::var_os("FAKE_ADB_DIR").expect("FAKE_ADB_DIR names the state folder"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Ok(mut log) = fs::OpenOptions::new().create(true).append(true).open(dir.join("log.txt")) {
        let _ = writeln!(log, "{}", args.join(" "));
    }
    if args.first().map(String::as_str) == Some("devices") {
        println!("List of devices attached");
        let text = fs::read_to_string(dir.join("devices.txt")).unwrap_or_default();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let mut p = line.split_whitespace();
            let (serial, state) = (p.next().unwrap_or(""), p.next().unwrap_or("device"));
            match p.next() {
                Some(model) => println!("{serial:<22} {state} usb:1-1 product:x model:{model} device:x transport_id:1"),
                None => println!("{serial:<22} {state}"),
            }
        }
        return ExitCode::SUCCESS;
    }
    let (Some("-s"), Some(serial)) = (args.first().map(String::as_str), args.get(1)) else {
        eprintln!("fake adb: unexpected arguments {args:?}");
        return ExitCode::FAILURE;
    };
    let app = dir.join(format!("{serial}.app"));
    let rest: Vec<&str> = args[2..].iter().map(String::as_str).collect();
    match rest.as_slice() {
        ["shell", "pm", "path", pkg] if *pkg == APP => match fs::read_to_string(&app) {
            Ok(_) => {
                println!("package:/data/app/{APP}-1/base.apk");
                ExitCode::SUCCESS
            }
            Err(_) => ExitCode::FAILURE,
        },
        ["shell", "dumpsys", "package", pkg] if *pkg == APP => {
            if let Ok(text) = fs::read_to_string(&app) {
                println!(
                    "Packages:\n  Package [{APP}] (abc):\n    versionCode=3\n    versionName={}",
                    word(&text, "version=")
                );
            }
            ExitCode::SUCCESS
        }
        ["install", "-r", apk] => {
            let new = fs::read_to_string(apk).unwrap_or_default();
            if let Ok(old) = fs::read_to_string(&app)
                && word(&old, "signer=") != word(&new, "signer=")
            {
                println!("Performing Streamed Install");
                eprintln!(
                    "adb: failed to install {apk}: Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Package {APP} signatures do not match previously installed version; ignoring!]"
                );
                return ExitCode::FAILURE;
            }
            fs::write(&app, new.trim()).expect("write the app");
            println!("Performing Streamed Install\nSuccess");
            ExitCode::SUCCESS
        }
        ["uninstall", pkg] => {
            if *pkg == APP && fs::remove_file(&app).is_ok() {
                println!("Success");
                ExitCode::SUCCESS
            } else {
                println!("Failure [DELETE_FAILED_INTERNAL_ERROR]");
                ExitCode::FAILURE
            }
        }
        other => {
            eprintln!("fake adb: unexpected command {other:?}");
            ExitCode::FAILURE
        }
    }
}
