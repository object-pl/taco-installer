//! The steps of the window scenarios. Given steps prepare the feed and the machine, When steps press, tick and
//! type through the accessibility tree, Then steps read the tree, `state.json` and the saved settings.
//!
//! Inside quotes `\"` is a quote, and `{tmp}` is the temporary folder of the scenario.

use cucumber::step::{Collection, Context};
use futures::future::LocalBoxFuture;
use regex::Regex;
use taco_automation::TreeSnapshot;
use taco_installer_engine::Installer;
use taco_installer_engine::testkit::PackageSpec;
use taco_render::Primitive;

use crate::world::{WindowWorld, screenshot_dir};

type Run = for<'a> fn(&'a mut WindowWorld, Context) -> LocalBoxFuture<'a, ()>;

struct Args(Vec<String>);

impl Args {
    fn of(ctx: &Context, tmp: &str) -> Args {
        Args(ctx.matches.iter().skip(1).map(|(_, m)| m.replace("\\\"", "\"").replace("{tmp}", tmp)).collect())
    }
}

impl std::ops::Index<usize> for Args {
    type Output = str;
    fn index(&self, i: usize) -> &str {
        &self.0[i]
    }
}

macro_rules! step {
    ($name:ident, |$w:ident, $a:ident| $body:block) => {
        fn $name<'a>($w: &'a mut WindowWorld, ctx: Context) -> LocalBoxFuture<'a, ()> {
            Box::pin(async move {
                let tmp = $w.tmp.path().to_string_lossy().into_owned();
                let $a = Args::of(&ctx, &tmp);
                let _ = &$a;
                $body
            })
        }
    };
}

const Q: &str = r#""((?:[^"\\]|\\.)*)""#;
/// How long a step waits for the worker thread before it gives up.
const WAIT: u64 = 30;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("{pattern}: {e}"))
}

fn ok(result: Result<(), String>) {
    if let Err(e) = result {
        panic!("{e}");
    }
}

/// Whether some node of the tree says `text` in its name or value.
fn sees(tree: &TreeSnapshot, text: &str) -> bool {
    tree.nodes.iter().any(|n| {
        n.label.as_deref().is_some_and(|l| l.contains(text))
            || n.value.as_deref().is_some_and(|v| v.contains(text))
            || n.description.as_deref().is_some_and(|d| d.contains(text))
    })
}

fn has(tree: &TreeSnapshot, role: &str, label: &str) -> bool {
    tree.find(role, label).is_some()
}

// ---- Given ----

step!(packages_about, |w, a| {
    w.padding = a[0].parse::<usize>().expect("a number of megabytes") * 1_000_000;
});

step!(section, |w, a| {
    let tree = w.tree();
    assert!(
        has(&tree, "Region", &a[0]),
        "no card {:?}. The screen:
{}",
        &a[0],
        tree.dump()
    );
});

// The theme of machine.toml is the theme of the window: its page colour is what the frame is cleared to.
step!(uses_theme, |w, a| {
    let want = <taco_ui::Theme as taco_ui::ThemeExt>::by_id(&a[0]).unwrap_or_else(|| panic!("no theme {:?}", &a[0]));
    let (_, clear) = taco_platform::App::scene(&w.win().shell);
    assert_eq!(clear, want.canvas, "the page is not the page of {}", want.name);
    // The page of Light and Dark is the same, so the cards tell them apart.
    let painted = w
        .win()
        .shell
        .ui
        .scene()
        .primitives()
        .any(|p| matches!(p, Primitive::Quad { color, .. } if color == &want.paper));
    assert!(painted, "no card is painted in the paper of {}", want.name);
});

step!(window_closed, |w, _a| {
    assert!(w.hw.exited, "the window did not ask to close");
});

step!(feed_with_editor, |w, a| {
    w.channel = a[0].to_string();
    w.spec = None;
    let channel = w.channel.clone();
    w.publish_editor(&channel, &a[1]);
});

step!(feed_replaced, |w, a| {
    let channel = w.channel.clone();
    w.publish_editor(&channel, &a[0]);
});

step!(feed_also_offers, |w, a| {
    let mut p = PackageSpec::new(&a[0], &a[1]);
    if !a[2].is_empty() {
        p = p.depends(&[&a[2]]);
    }
    w.republish(|s| s.packages.push(p));
});

step!(feed_notes, |w, a| {
    let (id, url) = (a[0].to_string(), a[1].to_string());
    w.republish(|s| {
        let p = s.packages.iter_mut().find(|p| p.id == id).expect("the package is in the feed");
        p.notes = Some(url);
    });
});

step!(editor_theme, |w, a| {
    std::fs::create_dir_all(w.config_dir()).unwrap();
    std::fs::write(
        w.config_dir().join("machine.toml"),
        format!(
            "theme = \"{}\"
",
            &a[0]
        ),
    )
    .unwrap();
});

step!(feed_other_key, |w, _a| {
    let other = taco_installer_engine::testkit::TestKey::new(9);
    w.republish_signed(&other);
});

step!(feed_preview, |w, a| {
    w.publish_editor("preview", &a[0]);
});

step!(feed_big_package, |w, a| {
    let p = PackageSpec::new(&a[0], "1.0.0").padding(1_500_000);
    w.republish(|s| s.packages.push(p));
    w.server.set_slow(25);
});

step!(feed_wrong_checksum, |w, a| {
    let id = a[0].to_string();
    w.republish(|s| {
        let p = s.packages.iter_mut().find(|p| p.id == id).expect("the package is in the feed");
        p.wrong_sha256 = true;
    });
});

step!(workload_installed, |w, _a| {
    // The window reads the feed on its own thread and holds the install folder while it does; try again until it lets go.
    let mut tries = 0;
    loop {
        let mut installer = Installer::open(w.options()).expect("the installer opens");
        match installer.fetch_feed() {
            Ok(feed) => {
                installer.install(&feed, &["editor".to_string()], &[]).expect("the install");
                break;
            }
            Err(taco_installer_engine::Error::Locked(_)) if tries < 100 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => panic!("the feed: {e}"),
        }
    }
    if w.window.is_some() {
        ok(w.click("Button", "Refresh the feed"));
        ok(w.wait_for("the feed", WAIT, |t| sees(t, "Feed of")));
    }
});

step!(editor_running, |w, a| {
    w.start_editor(&a[0]);
});

step!(editor_closed, |w, _a| {
    w.stop_children();
});

step!(tamper, |w, a| {
    let path = w.package_dir(&a[1], &a[2]).join(&a[0]);
    std::fs::write(&path, b"tampered").unwrap_or_else(|e| panic!("{}: {e}", path.display()));
});

step!(window_open, |w, _a| {
    w.open_window();
});

// ---- When ----

step!(press, |w, a| {
    ok(w.click("Button", &a[0]));
});

step!(choose, |w, a| {
    ok(w.click("RadioButton", &a[0]));
});

step!(select_tab, |w, a| {
    ok(w.click("Tab", &a[0]));
});

step!(tick, |w, a| {
    let want_on = true;
    set_switch(w, &a[0], want_on);
});

step!(untick, |w, a| {
    set_switch(w, &a[0], false);
});

fn set_switch(w: &mut WindowWorld, label: &str, on: bool) {
    let tree = w.tree();
    let node =
        tree.find("Switch", label).unwrap_or_else(|| panic!("no switch {label:?}. The screen:\n{}", tree.dump()));
    let is_on = node.toggled.as_deref() == Some("true");
    if is_on != on {
        ok(w.click("Switch", label));
    }
}

step!(wait_see, |w, a| {
    let text = a[0].to_string();
    ok(w.wait_for(&format!("{text:?}"), WAIT, |t| sees(t, &text)));
});

step!(wait_button, |w, a| {
    let label = a[0].to_string();
    ok(w.wait_for(&format!("the button {label:?}"), WAIT, |t| has(t, "Button", &label)));
});

step!(type_into, |w, a| {
    ok(w.focus("TextInput", &a[1]));
    ok(w.key("ctrl-a"));
    ok(w.type_text(&a[0]));
});

step!(press_key, |w, a| {
    ok(w.key(&a[0]));
});

step!(focus_button, |w, a| {
    ok(w.focus("Button", &a[0]));
});

step!(screenshot, |w, a| {
    if let Some(dir) = screenshot_dir() {
        ok(w.screenshot(&dir, &a[0]));
    }
});

// ---- Then ----

step!(see, |w, a| {
    let tree = w.tree();
    assert!(sees(&tree, &a[0]), "the screen does not say {:?}:\n{}", &a[0], tree.dump());
});

step!(do_not_see, |w, a| {
    let tree = w.tree();
    assert!(!sees(&tree, &a[0]), "the screen says {:?}:\n{}", &a[0], tree.dump());
});

step!(button_shown, |w, a| {
    let tree = w.tree();
    let want = &a[1] == "shown";
    assert_eq!(has(&tree, "Button", &a[0]), want, "button {:?}. The screen:\n{}", &a[0], tree.dump());
});

step!(switch_is, |w, a| {
    let tree = w.tree();
    let node =
        tree.find("Switch", &a[0]).unwrap_or_else(|| panic!("no switch {:?}. The screen:\n{}", &a[0], tree.dump()));
    let on = node.toggled.as_deref() == Some("true");
    assert_eq!(on, &a[1] == "on", "switch {:?}", &a[0]);
});

step!(tab_selected, |w, a| {
    let tree = w.tree();
    let node = tree.find("Tab", &a[0]).unwrap_or_else(|| panic!("no tab {:?}. The screen:\n{}", &a[0], tree.dump()));
    assert_eq!(node.selected, Some(true), "tab {:?}", &a[0]);
});

step!(heading, |w, a| {
    let tree = w.tree();
    assert!(has(&tree, "Heading", &a[0]), "no heading {:?}. The screen:\n{}", &a[0], tree.dump());
});

fn installed_version(w: &WindowWorld, id: &str) -> Option<String> {
    w.state()["packages"][id]["current"]["version"].as_str().map(str::to_string)
}

step!(installed_at, |w, a| {
    assert_eq!(installed_version(w, &a[0]).as_deref(), Some(&a[1]), "state.json: {}", w.state());
});

step!(not_installed, |w, a| {
    assert_eq!(installed_version(w, &a[0]), None, "state.json: {}", w.state());
});

step!(installed_under, |w, a| {
    let state = std::path::Path::new(&a[1].to_string()).join("state.json");
    let text = std::fs::read_to_string(&state).unwrap_or_else(|e| panic!("{}: {e}", state.display()));
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(json["packages"][&a[0]]["current"]["version"].is_string(), "{text}");
});

step!(file_is_original, |w, a| {
    let path = w.package_dir(&a[1], &a[2]).join(&a[0]);
    assert_ne!(std::fs::read(&path).unwrap_or_default(), b"tampered", "{}", path.display());
});

step!(audit_clean, |w, _a| {
    let ui = &w.win().shell.ui;
    let tree = ui.accessibility();
    let mut problems = tree.audit();
    problems.extend(ui.audit_accessibility());
    if let Err(e) = tree.validate() {
        problems.push(e);
    }
    assert!(problems.is_empty(), "accessibility problems:\n{}\nThe screen:\n{}", problems.join("\n"), tree.dump());
});

step!(settings_have, |w, a| {
    let s = w.saved_settings();
    match &a[0] {
        "channel" => assert_eq!(s.channel.as_deref(), Some(&a[1]), "{s:?}"),
        "proxy" => assert_eq!(s.proxy.as_deref(), Some(&a[1]), "{s:?}"),
        other => panic!("unknown setting {other}"),
    }
});

step!(keep_downloads_saved, |w, _a| {
    assert!(w.saved_settings().keep_downloads);
});

// A shadow cannot be drawn: the scene has quads, outlines, rounded shapes, glyphs and bitmaps, and `Theme` has no
// shadow to set. What can differ is the corners, the bitmaps and the fonts. Only the four outer corners of the
// window may be round (the radius follows the window, `WindowChrome`), the only bitmap is the mark of the
// installer in the corner of the top bar, and every glyph run must come from IBM Plex, Phosphor Thin or, for the
// window buttons, the icon font of Windows.
step!(design_system, |w, _a| {
    let scale = w.hw.scale;
    let scene = w.win().shell.ui.scene();
    let mut families = std::collections::BTreeSet::new();
    let mut images = 0;
    let mut round = Vec::new();
    for p in scene.primitives() {
        match p {
            // The kit's one shadow is the float shadow of the tokens, under dialogs only.
            Primitive::Quad { .. } | Primitive::Border { .. } | Primitive::Shadow { .. } => {}
            Primitive::RoundedQuad { radii, .. }
            | Primitive::RoundedBorder { radii, .. }
            | Primitive::CornerMask { radii, .. } => round.push(*radii),
            Primitive::Image { rect, .. } => {
                images += 1;
                assert!(rect.w <= 32.0 * scale && rect.h <= 32.0 * scale, "a bitmap larger than the mark: {rect:?}");
            }
            Primitive::Glyphs { font, .. } => {
                let file = swash::FontRef::from_index(font.data.as_ref(), font.index as usize).expect("a font file");
                let name = file
                    .localized_strings()
                    .find_by_id(swash::StringId::Family, None)
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                families.insert(name);
            }
        }
    }
    assert!(images <= 1, "the screen draws {images} bitmaps; only the mark in the top bar is one");
    // The corner radius of the window is 8 px; the content's corners are 2 px less. Anything else, or a corner that
    // is not at the top of the window (the top bar's), is a rounded card.
    for radii in &round {
        let corners = radii.iter().filter(|r| **r > 0.0).count();
        assert!(corners <= 2, "a shape with {corners} round corners: {radii:?}");
        assert!(
            radii.iter().all(|r| *r == 0.0 || (*r - 6.0 * scale).abs() < 0.01 || (*r - 6.0).abs() < 0.01),
            "a corner radius that is not the window's: {radii:?}"
        );
        assert!(radii[2] == 0.0 && radii[3] == 0.0, "a round corner at the bottom: {radii:?}");
    }
    let allowed =
        ["IBM Plex Sans", "IBM Plex Mono", "Phosphor-Thin", "Phosphor", "Segoe Fluent Icons", "Segoe MDL2 Assets"];
    for f in &families {
        assert!(allowed.iter().any(|a| f.starts_with(a)), "the screen uses the font {f:?}; families: {families:?}");
    }
    assert!(families.iter().any(|f| f.starts_with("IBM Plex Sans")), "no IBM Plex Sans: {families:?}");
    assert!(families.iter().any(|f| f.starts_with("IBM Plex Mono")), "no IBM Plex Mono for the headers: {families:?}");
    assert!(families.iter().any(|f| f.starts_with("Phosphor")), "no Phosphor icons: {families:?}");
});

// The editor's measures (docs/look.md): a top bar of 40 px, cards on a grid of 4 px, and the window buttons of Windows.
step!(measures, |w, _a| {
    let ui = &w.win().shell.ui;
    let rect = |id: taco_ui::Id| ui.cx.rect_of(id).unwrap_or_else(|| panic!("no element {id:?}"));
    let bar = rect(taco_ui::Id::new("top-bar"));
    assert_eq!(bar.h, 40.0, "the top bar is 40 px high: {bar:?}");
    assert_eq!((bar.x, bar.y), (4.0, 4.0), "the window has 4 px of padding: {bar:?}");
    let close = rect(taco_ui::Id::new("window").with("close"));
    assert_eq!((close.w, close.h), (46.0, 38.0), "the window buttons are 46 x 38 px: {close:?}");
    let tabs = rect(taco_ui::Id::new("screens").with("strip"));
    assert_eq!(tabs.y, bar.y + bar.h + 4.0, "4 px between the top bar and the tabs: {tabs:?}");
    assert_eq!(tabs.h, 32.0, "the strip is 32 px high: {tabs:?}");
});

// ---- Packages: the Android devices and Taco's agent fields ----

step!(feed_offers_android, |w, a| {
    let p = PackageSpec::android(&a[0], &a[1]);
    w.republish(|s| s.packages.push(p));
});

step!(feed_offers_taco_agent, |w, a| {
    let version = a[0].to_string();
    w.republish(|s| {
        s.packages.push(PackageSpec::taco_agent(&version));
        s.workloads.push(("agents".into(), vec!["taco-agent".into()]));
    });
});

/// The stand-in adb of `crates/cli/examples/fake_adb.rs`, built when it is not there.
fn fake_adb_exe() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("TACO_FAKE_ADB") {
        return p.into();
    }
    let name = if cfg!(windows) { "fake_adb.exe" } else { "fake_adb" };
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("target"));
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    let path = target.join(profile).join("examples").join(name);
    if !path.is_file() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut build = std::process::Command::new(cargo);
        build.args(["build", "-p", "taco-installer", "--example", "fake_adb"]);
        if !cfg!(debug_assertions) {
            build.arg("--release");
        }
        assert!(build.status().expect("cargo runs").success(), "cargo build --example fake_adb failed");
    }
    path
}

fn fake_adb_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("FAKE_ADB_DIR").expect("main sets FAKE_ADB_DIR"))
}

step!(fake_adb_with_device, |w, a| {
    let dir = fake_adb_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let mut devices = std::fs::read_to_string(dir.join("devices.txt")).unwrap_or_default();
    devices.push_str(&format!("{} {} {}\n", &a[0], &a[1], &a[2]));
    std::fs::write(dir.join("devices.txt"), devices).unwrap();
    w.adb = Some(fake_adb_exe());
});

step!(device_has_app, |_w, a| {
    let dir = fake_adb_dir();
    std::fs::write(dir.join(format!("{}.app", &a[0])), format!("signer={} version={}", &a[2], &a[1])).unwrap();
});

step!(device_has_version, |_w, a| {
    let text = std::fs::read_to_string(fake_adb_dir().join(format!("{}.app", &a[0]))).unwrap_or_default();
    assert!(text.contains(&format!("version={}", &a[1])), "the app on {} says {text:?}", &a[0]);
    assert!(text.contains(&format!("signer={}", &a[2])), "the app on {} says {text:?}", &a[0]);
});

step!(device_has_no_app, |_w, a| {
    assert!(!fake_adb_dir().join(format!("{}.app", &a[0])).exists(), "the app is on {}", &a[0]);
});

step!(node_settings_have_taco_kind, |w, a| {
    let path = w.config_dir().join("node").join("machine.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        text.contains("[agents.kinds.taco]"),
        "{} says:
{text}",
        path.display()
    );
    let args: Vec<String> = a[0].split(' ').map(|s| format!("\"{s}\"")).collect();
    assert!(
        text.contains(&format!("args = [{}]", args.join(", "))),
        "{} says:
{text}",
        path.display()
    );
});

pub fn collection() -> Collection<WindowWorld> {
    let mut c = Collection::new();
    let both: Vec<(String, Run)> = vec![
        (format!(r#"^a signed (stable|preview) feed with the editor workload at version {Q}$"#), feed_with_editor),
        (format!(r#"^the editor and the node are about {Q} MB each$"#), packages_about),
        (format!(r#"^the feed is replaced by one at version {Q}$"#), feed_replaced),
        (format!(r#"^the feed also offers {Q} at version {Q}(?: depending on {Q})?$"#), feed_also_offers),
        (format!(r#"^the feed gives {Q} the release notes {Q}$"#), feed_notes),
        (r#"^the feed is signed with another key$"#.into(), feed_other_key),
        (format!(r#"^the preview feed offers the editor workload at version {Q}$"#), feed_preview),
        (format!(r#"^the feed also offers the big package {Q}, which downloads slowly$"#), feed_big_package),
        (format!(r#"^the checksum of {Q} in the feed is wrong$"#), feed_wrong_checksum),
        (format!(r#"^the feed also offers the Android app at version {Q} signed by {Q}$"#), feed_offers_android),
        (format!(r#"^the feed also offers the Taco agent at version {Q}$"#), feed_offers_taco_agent),
        (format!(r#"^a fake adb sees the device {Q} in the state {Q} named {Q}$"#), fake_adb_with_device),
        (format!(r#"^the device {Q} has the app {Q} signed by {Q}$"#), device_has_app),
        (format!(r#"^the editor uses the theme {Q}$"#), editor_theme),
        (r#"^the editor workload is installed$"#.into(), workload_installed),
        (format!(r#"^the editor of version {Q} is running$"#), editor_running),
        (r#"^the editor is closed$"#.into(), editor_closed),
        (format!(r#"^the file {Q} of {Q} {Q} is changed$"#), tamper),
        (r#"^the window is open$"#.into(), window_open),
        (format!(r#"^I press {Q}$"#), press),
        (format!(r#"^I select the tab {Q}$"#), select_tab),
        (format!(r#"^I choose {Q}$"#), choose),
        (format!(r#"^I tick {Q}$"#), tick),
        (format!(r#"^I untick {Q}$"#), untick),
        (format!(r#"^I wait until I see {Q}$"#), wait_see),
        (format!(r#"^I wait until the button {Q} is shown$"#), wait_button),
        (format!(r#"^I type {Q} into {Q}$"#), type_into),
        (format!(r#"^I press the key {Q}$"#), press_key),
        (format!(r#"^I focus the button {Q}$"#), focus_button),
        (format!(r#"^I take the screenshot {Q}$"#), screenshot),
    ];
    for (pattern, run) in both {
        c = c.given(None, re(&pattern), run).when(None, re(&pattern), run);
    }
    let thens: Vec<(String, Run)> = vec![
        (format!(r#"^I see {Q}$"#), see),
        (format!(r#"^I do not see {Q}$"#), do_not_see),
        (format!(r#"^the button {Q} is (shown|not shown)$"#), button_shown),
        (format!(r#"^the switch {Q} is (on|off)$"#), switch_is),
        (format!(r#"^the tab {Q} is selected$"#), tab_selected),
        (format!(r#"^the heading {Q} is shown$"#), heading),
        (format!(r#"^the package {Q} is installed at version {Q}$"#), installed_at),
        (format!(r#"^the package {Q} is not installed$"#), not_installed),
        (format!(r#"^the package {Q} is installed under {Q}$"#), installed_under),
        (format!(r#"^the device {Q} has the app version {Q} signed by {Q}$"#), device_has_version),
        (format!(r#"^the device {Q} has no app$"#), device_has_no_app),
        (
            format!(r#"^the node settings have the Taco agent kind with the arguments {Q}$"#),
            node_settings_have_taco_kind,
        ),
        (format!(r#"^the file {Q} of {Q} {Q} is the original$"#), file_is_original),
        (r#"^the accessibility audit is clean$"#.into(), audit_clean),
        (format!(r#"^the saved settings have the (channel|proxy) {Q}$"#), settings_have),
        (r#"^the saved settings keep the downloads$"#.into(), keep_downloads_saved),
        (r#"^the screen follows the design system$"#.into(), design_system),
        (r#"^the window follows the measures of the editor$"#.into(), measures),
        (format!(r#"^the section {Q} is shown$"#), section),
        (format!(r#"^the window uses the colours of the theme {Q}$"#), uses_theme),
        (r#"^the window has closed$"#.into(), window_closed),
    ];
    for (pattern, run) in thens {
        c = c.then(None, re(&pattern), run);
    }
    c
}
