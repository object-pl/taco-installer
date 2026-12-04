//! The Android app over `adb`: find an installed adb, list the devices, read the installed version, install or
//! update the APK, and (only when asked) remove an old build that is signed with another key.
//!
//! adb is not bundled. The platform-tools of Google are under a licence that does not allow redistribution, so the
//! installer uses the adb that the user has and says where to get it when there is none. Everything here touches
//! one package, [`APP_PACKAGE`]; no function takes another package name.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::error::{Error, Result};

/// The package id of the Taco app on the device.
pub const APP_PACKAGE: &str = "pl.taco.editor";
/// The id of the package in the feed.
pub const PACKAGE_ID: &str = "taco-android";
/// The target name of the APK in the feed.
pub const TARGET: &str = "aarch64-linux-android";
/// The page that says where platform-tools come from.
pub const GET_ADB: &str = "https://developer.android.com/tools/releases/platform-tools";

/// Names an environment variable that points at the adb program, for scripts and tests.
pub const ADB_ENV: &str = "TACO_ADB";

#[derive(Debug, Clone)]
pub struct Adb {
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceState {
    /// Connected and authorised: adb can install.
    Ready,
    /// The device shows a question "Allow USB debugging?" that has not been answered.
    Unauthorized,
    Offline,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: DeviceState,
    /// The model name adb reports, when it does.
    pub model: Option<String>,
}

impl Device {
    /// A name for the device in lists: the model and the serial.
    pub fn label(&self) -> String {
        match &self.model {
            Some(m) => format!("{m} ({})", self.serial),
            None => self.serial.clone(),
        }
    }
}

/// What `install` found out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed,
    /// The app on the device is signed with another key (an old debug build). It has to be uninstalled first,
    /// which deletes its data on the device, so the caller has to ask.
    SignatureMismatch,
    /// The device has a newer version code than the APK.
    Downgrade,
}

pub fn missing_message() -> String {
    format!(
        "adb was not found. The installer does not bundle it (the platform-tools licence of Google does not allow \
         that). Get platform-tools from {GET_ADB} (Windows: `winget install Google.PlatformTools`; Debian and Ubuntu: \
         `sudo apt install adb`), unpack it, and either put its folder on the PATH or set {ADB_ENV} to the full path \
         of adb. Then enable USB debugging on the device and connect it."
    )
}

fn exe_name() -> &'static str {
    if cfg!(windows) { "adb.exe" } else { "adb" }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Looks for adb: `TACO_ADB`, the SDK folders named by `ANDROID_HOME` and `ANDROID_SDK_ROOT`, the `PATH`, and the
/// places where Android Studio and the distributions put it.
pub fn find_adb() -> Result<Adb> {
    if let Some(p) = env_path(ADB_ENV) {
        return if p.is_file() {
            Ok(Adb { path: p })
        } else {
            Err(Error::Other(format!("{ADB_ENV} names {}, which is not a file", p.display())))
        };
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(d) = env_path(var) {
            candidates.push(d.join("platform-tools").join(exe_name()));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join(exe_name())));
    }
    if cfg!(windows) {
        if let Some(d) = env_path("LOCALAPPDATA") {
            candidates.push(d.join("Android").join("Sdk").join("platform-tools").join(exe_name()));
        }
    } else {
        if let Some(h) = env_path("HOME") {
            candidates.push(h.join("Android").join("Sdk").join("platform-tools").join(exe_name()));
        }
        candidates.push(PathBuf::from("/usr/lib/android-sdk/platform-tools/adb"));
    }
    candidates.into_iter().find(|c| c.is_file()).map(|path| Adb { path }).ok_or_else(|| Error::Other(missing_message()))
}

impl Adb {
    pub fn at(path: impl Into<PathBuf>) -> Adb {
        Adb { path: path.into() }
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.path);
        c.stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        c
    }

    /// Runs adb with `args`; returns its status and what it printed (both streams, as adb mixes them).
    fn run(&self, args: &[&str]) -> Result<(bool, String)> {
        let out =
            self.command().args(args).output().map_err(|e| Error::io(format!("run {}", self.path.display()), e))?;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok((out.status.success(), text))
    }

    /// The devices adb knows (`adb devices -l`).
    pub fn devices(&self) -> Result<Vec<Device>> {
        let (ok, text) = self.run(&["devices", "-l"])?;
        if !ok {
            return Err(Error::Other(format!("adb devices failed: {}", text.trim())));
        }
        Ok(parse_devices(&text))
    }

    /// The `versionName` of the app on the device, `None` when the app is not installed.
    pub fn installed_version(&self, serial: &str) -> Result<Option<String>> {
        let (ok, text) = self.run(&["-s", serial, "shell", "pm", "path", APP_PACKAGE])?;
        if !ok || !text.contains("package:") {
            return Ok(None);
        }
        let (_, dump) = self.run(&["-s", serial, "shell", "dumpsys", "package", APP_PACKAGE])?;
        Ok(Some(
            dump.lines()
                .find_map(|l| l.trim().strip_prefix("versionName=").map(|v| v.trim().to_string()))
                .unwrap_or_else(|| "unknown".into()),
        ))
    }

    /// `adb install -r`: installs the APK, or updates the app and keeps its data.
    pub fn install(&self, serial: &str, apk: &Path) -> Result<InstallOutcome> {
        let apk_text = apk.to_string_lossy();
        let (ok, text) = self.run(&["-s", serial, "install", "-r", &apk_text])?;
        if ok && text.contains("Success") {
            return Ok(InstallOutcome::Installed);
        }
        if text.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") || text.contains("signatures do not match") {
            return Ok(InstallOutcome::SignatureMismatch);
        }
        if text.contains("INSTALL_FAILED_VERSION_DOWNGRADE") {
            return Ok(InstallOutcome::Downgrade);
        }
        Err(Error::Other(format!("adb could not install the app on {serial}: {}", text.trim())))
    }

    /// Removes the Taco app from the device, with its data. Nothing else is ever removed.
    pub fn uninstall_app(&self, serial: &str) -> Result<()> {
        let (ok, text) = self.run(&["-s", serial, "uninstall", APP_PACKAGE])?;
        if ok && text.contains("Success") {
            Ok(())
        } else {
            Err(Error::Other(format!("adb could not remove {APP_PACKAGE} from {serial}: {}", text.trim())))
        }
    }
}

fn parse_devices(text: &str) -> Vec<Device> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else { continue };
        let Some(state) = parts.next() else { continue };
        let rest: Vec<&str> = parts.collect();
        let model = rest.iter().find_map(|p| p.strip_prefix("model:")).map(|m| m.replace('_', " "));
        let state = match state {
            "device" => DeviceState::Ready,
            "unauthorized" => DeviceState::Unauthorized,
            "offline" => DeviceState::Offline,
            other => DeviceState::Other(other.to_string()),
        };
        out.push(Device { serial: serial.to_string(), state, model });
    }
    out
}

/// Picks the device to use: the one named, or the only one that is ready. The error says what the person has to
/// do (connect, authorise, or name one of several).
pub fn choose_device(devices: &[Device], wanted: Option<&str>) -> Result<Device> {
    if let Some(serial) = wanted {
        let d = devices
            .iter()
            .find(|d| d.serial == serial)
            .ok_or_else(|| Error::Other(format!("no device {serial} is connected; adb sees: {}", describe(devices))))?;
        return ready(d);
    }
    let ready_ones: Vec<&Device> = devices.iter().filter(|d| d.state == DeviceState::Ready).collect();
    match ready_ones.as_slice() {
        [one] => Ok((*one).clone()),
        [] => match devices.first() {
            Some(d) => ready(d),
            None => Err(Error::Other(
                "no device is connected. Enable USB debugging (or wireless debugging and `adb pair`) on the tablet or \
                 phone and connect it"
                    .into(),
            )),
        },
        many => Err(Error::Other(format!(
            "several devices are connected ({}); pick one with --device <serial>",
            many.iter().map(|d| d.label()).collect::<Vec<_>>().join(", ")
        ))),
    }
}

fn describe(devices: &[Device]) -> String {
    if devices.is_empty() { "nothing".into() } else { devices.iter().map(|d| d.label()).collect::<Vec<_>>().join(", ") }
}

fn ready(d: &Device) -> Result<Device> {
    match &d.state {
        DeviceState::Ready => Ok(d.clone()),
        DeviceState::Unauthorized => Err(Error::Other(format!(
            "{} has not allowed this computer: look at the screen of the device and accept \"Allow USB debugging\"",
            d.label()
        ))),
        DeviceState::Offline => Err(Error::Other(format!(
            "{} is offline: reconnect the cable, or turn USB debugging off and on",
            d.label()
        ))),
        DeviceState::Other(s) => Err(Error::Other(format!("{} is in the state \"{s}\" and cannot be used", d.label()))),
    }
}

/// A device with the version of the app on it (`None` when it has none, or when the device cannot be asked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub device: Device,
    pub app: Option<String>,
}

/// Lists the devices and asks each ready one for the version of the app.
pub fn scan(adb: &Adb) -> Result<Vec<DeviceInfo>> {
    adb.devices()?
        .into_iter()
        .map(|device| {
            let app = if device.state == DeviceState::Ready {
                adb.installed_version(&device.serial).unwrap_or(None)
            } else {
                None
            };
            Ok(DeviceInfo { device, app })
        })
        .collect()
}

/// What `install_app` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppResult {
    Installed {
        replaced_old_build: bool,
    },
    /// The old build has to go and the person said no. Nothing was changed.
    Declined,
}

/// Installs the APK on the device. When the app there is signed with another key, `confirm` is asked (with the
/// explanation) whether to uninstall it; only on yes is the app removed and the install tried again.
pub fn install_app(adb: &Adb, serial: &str, apk: &Path, confirm: &mut dyn FnMut(&str) -> bool) -> Result<AppResult> {
    match adb.install(serial, apk)? {
        InstallOutcome::Installed => Ok(AppResult::Installed { replaced_old_build: false }),
        InstallOutcome::Downgrade => Err(Error::Other(format!(
            "the app on {serial} has a newer version code than this APK; it is left as it is"
        ))),
        InstallOutcome::SignatureMismatch => {
            if !confirm(&mismatch_message(serial)) {
                return Ok(AppResult::Declined);
            }
            adb.uninstall_app(serial)?;
            match adb.install(serial, apk)? {
                InstallOutcome::Installed => Ok(AppResult::Installed { replaced_old_build: true }),
                _ => Err(Error::Other(format!(
                    "the app could not be installed on {serial} after the old build was removed"
                ))),
            }
        }
    }
}

/// What to tell the person after the app is on the device.
pub const PAIRING_HINT: &str = "Open the app on the device. To join it to the group, open the pairing screen in \
the editor on this computer and scan its QR code with the app.";

/// The explanation when the app on the device carries another signature.
pub fn mismatch_message(serial: &str) -> String {
    format!(
        "The app on {serial} is signed with another key, probably an old debug build, so it cannot be updated in place. \
         It has to be uninstalled first, which deletes its data on the device (its group membership, so the device has \
         to be paired again). Only {APP_PACKAGE} is removed."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_list_is_read() {
        let text = "* daemon not running; starting now at tcp:5037\n* daemon started successfully\nList of devices attached\n\
R52X123ABC             device usb:1-1 product:gts model:SM_T870 device:gts transport_id:1\n\
192.0.2.5:5555         unauthorized transport_id:2\n\
0123456789             offline\n\n";
        let d = parse_devices(text);
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].state, DeviceState::Ready);
        assert_eq!(d[0].model.as_deref(), Some("SM T870"));
        assert_eq!(d[1].state, DeviceState::Unauthorized);
        assert_eq!(d[2].state, DeviceState::Offline);
    }

    #[test]
    fn the_device_is_chosen_or_the_person_is_told_what_to_do() {
        let ready_device = |s: &str| Device { serial: s.into(), state: DeviceState::Ready, model: None };
        let one = vec![ready_device("A")];
        assert_eq!(choose_device(&one, None).unwrap().serial, "A");
        let two = vec![ready_device("A"), ready_device("B")];
        assert!(choose_device(&two, None).unwrap_err().to_string().contains("--device"));
        assert_eq!(choose_device(&two, Some("B")).unwrap().serial, "B");
        assert!(choose_device(&two, Some("C")).is_err());
        assert!(choose_device(&[], None).unwrap_err().to_string().contains("USB debugging"));
        let locked = vec![Device { serial: "L".into(), state: DeviceState::Unauthorized, model: None }];
        assert!(choose_device(&locked, None).unwrap_err().to_string().contains("Allow USB debugging"));
    }
}
