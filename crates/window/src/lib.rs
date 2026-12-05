//! The window of the Taco Installer.
//!
//! It is built from the UI crates of Taco: `taco-ui` (widgets, layout, accessibility tree), `taco-render` (wgpu)
//! and the winit host with AccessKit from `taco-platform-winit`. The screens are Installed, Available, Modify,
//! Progress and Settings. Everything that touches the network or the disk runs on a worker thread through the
//! engine's `job` module, the same code the command line runs.
//!
//! `new_shell` builds the window's `UiShell` without a window, so tests drive it with synthetic events and read
//! its accessibility tree, the way the acceptance tests of Taco drive the editor.

mod assets;
mod model;
mod view;
mod worker;

use taco_installer_engine::Options;
use taco_installer_engine::job::{self, UPDATED_ENV};
use taco_platform::UiShell;
use taco_ui::widgets::{InputState, Scroll, TabsState, default_keymap};
use taco_ui::{Cx, Theme, ThemeExt, Ui};

pub use model::{App, Model, Screen};
pub use view::view;

/// The program the Start menu entry and `taco-installer` with no command start.
pub const TITLE: &str = "Taco Installer";

/// A window's worth of state: the shell a host runs and the handles into it.
pub struct Window {
    pub shell: UiShell,
    pub app: App,
}

/// The installer window as an app for a platform host, reading the feed at once.
pub fn new_shell(options: Options) -> Window {
    let mut cx = Cx::new(editor_theme());
    assets::register_fonts(&mut cx);
    let (tx, rx) = worker::spawn();
    let mut model = Model::new(options, tx, rx);
    let saved_proxy = model.settings.proxy.clone().unwrap_or_default();
    model.refresh();
    let app = App {
        model: cx.new_entity(model),
        tabs: cx.new_entity(TabsState::new(Screen::Installed.id())),
        modify_tabs: cx.new_entity(TabsState::new("workloads")),
        proxy: cx.new_entity(InputState::new(&saved_proxy)),
        root: cx.new_entity(InputState::new("")),
        taco_provider: cx.new_entity(InputState::new("openai")),
        taco_endpoint: cx.new_entity(InputState::new("")),
        taco_model: cx.new_entity(InputState::new("")),
        taco_context: cx.new_entity(InputState::new("")),
        taco_key: cx.new_entity(InputState::new("")),
        scroll: std::array::from_fn(|_| cx.new_entity(Scroll::default())),
    };
    let ui = Ui::new(cx, default_keymap(), TITLE);
    let shell = UiShell::new(ui, move |cx| view::view(cx, &app)).with_services(move |cx, _platform| {
        let screen = cx.update(&app.model, |m, cx| m.pump(cx));
        if let Some(screen) = screen {
            app.go(cx, screen);
        }
        if let Some((exe, version)) = cx.update(&app.model, |m, _| m.relaunch.take()) {
            // The installer package was updated: the new window takes over and this one ends.
            let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
            match job::start_updated(&exe, &args, &version) {
                Ok(()) => std::process::exit(0),
                Err(e) => cx.update(&app.model, |m, _| m.say(format!("Could not start the updated installer: {e}"))),
            }
        }
    });
    Window { shell, app }
}

/// Opens the window and runs it until it is closed.
pub fn run(options: Options) -> Result<(), String> {
    let window = new_shell(options);
    let host = taco_platform_winit::Options {
        title: TITLE.to_owned(),
        size: (1100.0, 780.0),
        icon: window_icon(),
        // The title bar and the window buttons are drawn by the window itself on Windows, as in the editor.
        client_decorations: cfg!(windows),
        // Linux shells match the window to `taco-installer.desktop` (the launcher the installer makes) by this id.
        app_id: Some("taco-installer".to_owned()),
        ..taco_platform_winit::Options::default()
    };
    taco_platform_windows::run(window.shell, host).map_err(|e| e.to_string())
}

/// The installer mark (the taco with a gear), the 32 px frame of `assets/taco-installer.ico` (the file that is also the
/// icon of the programs), for the taskbar button and Alt+Tab.
fn window_icon() -> Option<taco_platform_winit::WindowIcon> {
    let image = assets::ico_frame(32)?;
    Some(taco_platform_winit::WindowIcon { rgba: image.rgba().to_vec(), width: image.width(), height: image.height() })
}

/// The theme of the editor: `theme` in `group.toml` and `machine.toml` of the settings folder, the machine's winning,
/// as the editor reads them. Dark when neither names a theme (or names one Taco does not have).
fn editor_theme() -> Theme {
    let config = taco_installer_engine::Layout::detect(None).map(|l| l.config_dir);
    let read = |name: &str| config.as_ref().ok().and_then(|d| std::fs::read_to_string(d.join(name)).ok());
    theme_from_texts(&read("group.toml").unwrap_or_default(), &read("machine.toml").unwrap_or_default())
}

/// The theme the two settings files name: the machine's `theme` wins over the group's.
fn theme_from_texts(group: &str, machine: &str) -> Theme {
    let id = |text: &str| {
        let doc = text.parse::<toml_edit::DocumentMut>().ok()?;
        doc.get("theme")?.as_str().map(str::to_owned)
    };
    id(machine).or_else(|| id(group)).and_then(|id| Theme::by_id(&id)).unwrap_or_else(Theme::dark)
}

/// Opens an address in the user's browser. Only `https://` addresses made of plain URL characters are opened.
/// `TACO_INSTALLER_NO_OPEN` turns it into a no-op, for tests.
pub fn open_url(url: &str) -> Result<(), String> {
    let plain = url.chars().all(|c| c.is_ascii_alphanumeric() || ":/._~%?=#+-@".contains(c));
    if !url.starts_with("https://") || !plain {
        return Err("only plain https addresses are opened".into());
    }
    if std::env::var_os("TACO_INSTALLER_NO_OPEN").is_some() {
        return Ok(());
    }
    #[cfg(windows)]
    let spawned = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(0x0800_0000)
            .spawn()
    };
    #[cfg(not(windows))]
    let spawned = std::process::Command::new("xdg-open").arg(url).spawn();
    spawned.map(|_| ()).map_err(|e| format!("no browser: {e}"))
}

/// Whether this program was started by an update of the installer (it does not update itself again then).
pub fn started_by_update() -> bool {
    std::env::var_os(UPDATED_ENV).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_icon_is_the_32_px_frame_of_the_bundled_ico() {
        let icon = window_icon().expect("a frame of 32 px");
        assert_eq!((icon.width, icon.height), (32, 32));
        assert_eq!(icon.rgba.len(), 32 * 32 * 4);
        assert!(icon.rgba.chunks(4).any(|p| p[3] == 255), "the mark has opaque pixels");
    }

    #[test]
    fn the_machine_names_the_theme_before_the_group_and_dark_is_the_default() {
        assert_eq!(theme_from_texts("", "").id, "dark");
        assert_eq!(theme_from_texts("theme = \"dune\"\n", "").id, "dune");
        assert_eq!(theme_from_texts("theme = \"dune\"\n", "theme = \"light\"\nother = 1\n").id, "light");
        // The older name of Contrast Night still works, as in the editor.
        assert_eq!(theme_from_texts("", "theme = \"high-contrast\"\n").id, "contrast-night");
    }

    #[test]
    fn a_theme_that_does_not_exist_or_a_file_that_is_not_toml_gives_dark() {
        assert_eq!(theme_from_texts("", "theme = \"neon\"\n").id, "dark");
        assert_eq!(theme_from_texts("", "theme = [").id, "dark");
        assert_eq!(theme_from_texts("", "theme = 3\n").id, "dark");
    }

    #[test]
    fn the_mark_frame_for_the_top_bar_exists() {
        let mark = assets::ico_frame(48).expect("a frame of 48 px");
        assert_eq!((mark.width(), mark.height()), (48, 48));
    }
}
