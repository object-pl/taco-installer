//! The engine against a feed served by a local HTTP server: install, update, roll back, repair, uninstall.
//! Everything is in a temporary folder; nothing outside it is touched.

use std::fs;
use std::path::PathBuf;

use taco_installer_engine::testkit::{FeedServer, FeedSpec, PackageSpec, TestKey};
use taco_installer_engine::{Error, Installer, Layout, NodeService, Options};

struct Env {
    _dir: tempfile::TempDir,
    server: FeedServer,
    key: TestKey,
    layout: Layout,
}

impl Env {
    fn new() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let layout = Layout {
            root: p.join("root"),
            config_dir: p.join("config"),
            shortcut_dir: p.join("applications"),
            bin_dir: p.join("bin"),
            autostart_dir: p.join("units"),
            unit_dir: p.join("systemd"),
            icon_dir: p.join("icons"),
        };
        Env { _dir: dir, server: FeedServer::start(), key: TestKey::new(1), layout }
    }

    fn opts(&self) -> Options {
        Options {
            feed_url: Some(format!("{}/stable.json", self.server.base_url())),
            feed_key: Some(self.key.public_hex()),
            activate: false,
            // The machine of the test may or may not have a display; the entries must not depend on it.
            node_service: NodeService::Autostart,
            ..Options::default()
        }
    }

    fn installer(&self) -> Installer {
        Installer::with_layout(self.layout.clone(), self.opts()).unwrap()
    }

    fn publish(&self, spec: &mut FeedSpec) {
        spec.publish(&self.server, &self.key);
    }

    fn package_dir(&self, id: &str, version: &str) -> PathBuf {
        self.layout.package_dir(id, version)
    }
}

fn editor_feed(version: &str, published: &str) -> FeedSpec {
    let mut f = FeedSpec::with_editor_workload("stable", version);
    f.published = published.into();
    f
}

fn installed_version(i: &Installer, id: &str) -> Option<String> {
    i.installed().into_iter().find(|p| p.id == id).map(|p| p.version)
}

fn editor_exe() -> &'static str {
    if cfg!(windows) { "taco.exe" } else { "taco" }
}

#[test]
fn the_editor_workload_installs_from_a_signed_feed() {
    let env = Env::new();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    let changes = i.install(&feed, &["editor".into()], &[]).unwrap();
    assert_eq!(changes.len(), 2);
    assert!(env.package_dir("taco-editor", "1.0.0").join(editor_exe()).is_file());
    assert_eq!(installed_version(&i, "taco-editor").as_deref(), Some("1.0.0"));
    assert_eq!(installed_version(&i, "taco-node").as_deref(), Some("1.0.0"));
    // The state is on disk, and the archives are not kept.
    assert!(env.layout.state_file().is_file());
    assert_eq!(fs::read_dir(env.layout.cache_dir()).map(|d| d.count()).unwrap_or(0), 0);
    // A second run changes nothing.
    assert!(i.install(&feed, &["editor".into()], &[]).unwrap().is_empty());
}

#[cfg(not(windows))]
#[test]
fn the_linux_entries_point_at_the_installed_version() {
    let env = Env::new();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &["editor".into()], &[]).unwrap();
    let link = env.layout.bin_dir.join("taco");
    assert_eq!(fs::read_link(&link).unwrap(), env.package_dir("taco-editor", "1.0.0").join("taco"));
    assert!(env.layout.shortcut_dir.join("pl.taco.editor.desktop").is_file());
    assert!(env.layout.autostart_dir.join("taco-tray.desktop").is_file());
    assert!(env.layout.icon_dir.join("hicolor/48x48/apps/taco.png").is_file());
    let out = std::process::Command::new(&link).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "taco 1.0.0");
}

#[test]
fn an_interrupted_download_resumes_with_a_range_request() {
    let env = Env::new();
    let mut spec = FeedSpec::new("stable");
    spec.packages = vec![PackageSpec::editor("1.0.0").padding(600_000)];
    env.publish(&mut spec);
    let archive = format!("/{}", spec.packages[0].archive_name());
    env.server.break_next_download(&archive, 200_000);
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &[], &["taco-editor".into()]).unwrap();
    let requests: Vec<_> = env.server.requests().into_iter().filter(|r| r.path == archive).collect();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_eq!(requests[0].status, 200);
    assert_eq!(requests[1].status, 206);
    assert!(requests[1].range_start.unwrap() > 0);
    assert!(env.package_dir("taco-editor", "1.0.0").join("data/padding.bin").is_file());
}

#[test]
fn a_part_file_from_an_earlier_run_is_continued() {
    let env = Env::new();
    let mut spec = FeedSpec::new("stable");
    spec.packages = vec![PackageSpec::editor("1.0.0").padding(300_000)];
    env.publish(&mut spec);
    let archive_bytes = spec.packages[0].archive();
    let sha = taco_installer_engine::archive::sha256_bytes(&archive_bytes);
    fs::create_dir_all(env.layout.cache_dir()).unwrap();
    fs::write(env.layout.cache_dir().join(format!("{sha}.part")), &archive_bytes[..100_000]).unwrap();
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &[], &["taco-editor".into()]).unwrap();
    let archive = format!("/{}", spec.packages[0].archive_name());
    let r: Vec<_> = env.server.requests().into_iter().filter(|r| r.path == archive).collect();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].range_start, Some(100_000));
}

#[test]
fn a_wrong_checksum_refuses_the_package_and_keeps_the_previous_install() {
    let env = Env::new();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &["editor".into()], &[]).unwrap();

    // Version 2: the editor is fine, the node's checksum is wrong. Nothing may change.
    let mut bad = editor_feed("2.0.0", "2026-12-03T12:00:00Z");
    bad.packages[1] = PackageSpec::node("2.0.0").wrong_checksum();
    env.publish(&mut bad);
    let feed2 = i.fetch_feed().unwrap();
    let err = i.update(&feed2, None).unwrap_err();
    assert!(matches!(err, Error::Checksum { .. }), "{err}");
    assert_eq!(installed_version(&i, "taco-editor").as_deref(), Some("1.0.0"));
    assert_eq!(installed_version(&i, "taco-node").as_deref(), Some("1.0.0"));
    assert!(env.package_dir("taco-editor", "1.0.0").join(editor_exe()).is_file());
    assert!(!env.package_dir("taco-editor", "2.0.0").exists(), "the new folder of the good package is removed again");
    // And what is on disk agrees.
    let again = env.installer();
    assert_eq!(installed_version(&again, "taco-editor").as_deref(), Some("1.0.0"));
}

#[test]
fn update_then_rollback_then_forward_again() {
    let env = Env::new();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &["editor".into()], &[]).unwrap();

    env.publish(&mut editor_feed("2.0.0", "2026-12-03T12:00:00Z"));
    let feed2 = i.fetch_feed().unwrap();
    let changes = i.update(&feed2, Some("taco-editor")).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(installed_version(&i, "taco-editor").as_deref(), Some("2.0.0"));
    assert_eq!(installed_version(&i, "taco-node").as_deref(), Some("1.0.0"), "only the named package changed");
    assert!(env.package_dir("taco-editor", "1.0.0").is_dir(), "the old version stays as the rollback");

    let c = i.rollback("taco-editor").unwrap();
    assert_eq!((c.from.as_deref(), c.to.as_deref()), (Some("2.0.0"), Some("1.0.0")));
    assert_eq!(installed_version(&i, "taco-editor").as_deref(), Some("1.0.0"));
    #[cfg(not(windows))]
    assert_eq!(
        fs::read_link(env.layout.bin_dir.join("taco")).unwrap(),
        env.package_dir("taco-editor", "1.0.0").join("taco")
    );

    // The second call goes forward again; a package with no earlier version has nothing to go back to.
    i.rollback("taco-editor").unwrap();
    assert_eq!(installed_version(&i, "taco-editor").as_deref(), Some("2.0.0"));
    assert!(matches!(i.rollback("taco-node"), Err(Error::NoPrevious(_))));
    assert!(matches!(i.rollback("nothing"), Err(Error::NotInstalled(_))));
}

#[test]
fn only_the_current_and_the_previous_version_stay_on_disk() {
    let env = Env::new();
    let mut i = env.installer();
    for (n, v) in ["1.0.0", "2.0.0", "3.0.0"].iter().enumerate() {
        env.publish(&mut editor_feed(v, &format!("2026-12-0{}T12:00:00Z", n + 2)));
        let feed = i.fetch_feed().unwrap();
        if n == 0 {
            i.install(&feed, &["editor".into()], &[]).unwrap();
        } else {
            i.update(&feed, None).unwrap();
        }
    }
    assert!(!env.package_dir("taco-editor", "1.0.0").exists());
    assert!(env.package_dir("taco-editor", "2.0.0").is_dir());
    assert!(env.package_dir("taco-editor", "3.0.0").is_dir());
}

#[test]
fn a_rollback_version_that_the_feed_offers_again_is_reused() {
    let env = Env::new();
    let mut i = env.installer();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &["editor".into()], &[]).unwrap();
    env.publish(&mut editor_feed("2.0.0", "2026-12-03T12:00:00Z"));
    let feed = i.fetch_feed().unwrap();
    i.update(&feed, None).unwrap();
    i.rollback("taco-editor").unwrap();
    let before = env.server.requests().len();
    // The feed is still at 2.0.0: updating goes to 2.0.0 again, from the folder that is still there.
    i.update(&feed, Some("taco-editor")).unwrap();
    assert_eq!(installed_version(&i, "taco-editor").as_deref(), Some("2.0.0"));
    assert_eq!(env.server.requests().len(), before, "nothing was downloaded");
}

#[test]
fn removing_a_package_respects_dependencies_and_drops_unneeded_ones() {
    let env = Env::new();
    let mut spec = FeedSpec::new("stable");
    spec.packages = vec![
        PackageSpec::new("agent-a", "1.0.0").depends(&["runtime"]),
        PackageSpec::new("agent-b", "1.0.0").depends(&["runtime"]),
        PackageSpec::new("runtime", "1.0.0"),
    ];
    env.publish(&mut spec);
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &[], &["agent-a".into(), "agent-b".into()]).unwrap();
    assert_eq!(i.installed().len(), 3);
    assert!(!i.installed().iter().find(|p| p.id == "runtime").unwrap().explicit);

    // The runtime is needed by both agents.
    assert!(matches!(i.modify_remove(&["runtime".into()]), Err(Error::Needed { .. })));
    i.modify_remove(&["agent-a".into()]).unwrap();
    assert!(installed_version(&i, "runtime").is_some(), "agent-b still needs it");
    let removed = i.modify_remove(&["agent-b".into()]).unwrap();
    assert_eq!(removed.len(), 2, "the runtime goes with the last agent");
    assert!(i.installed().is_empty());
    assert!(!env.layout.packages_dir().join("runtime").exists());
}

#[test]
fn repair_puts_back_changed_and_missing_files() {
    let env = Env::new();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &["editor".into()], &[]).unwrap();
    let exe = env.package_dir("taco-editor", "1.0.0").join(editor_exe());
    let readme = env.package_dir("taco-node", "1.0.0").join("readme.txt");
    fs::write(&exe, b"tampered").unwrap();
    fs::remove_file(&readme).unwrap();

    let report = i.repair().unwrap();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(report.repaired.len(), 2);
    assert_ne!(fs::read(&exe).unwrap(), b"tampered");
    assert!(readme.is_file());
    assert!(i.repair().unwrap().repaired.is_empty(), "a second repair finds nothing");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(fs::metadata(&exe).unwrap().permissions().mode() & 0o111, 0, "the executable bit is back");
    }
}

#[test]
fn repair_makes_deleted_system_entries_again() {
    let env = Env::new();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &["editor".into()], &[]).unwrap();
    let shortcut = env.layout.shortcut_dir.join(if cfg!(windows) { "Taco.lnk" } else { "pl.taco.editor.desktop" });
    assert!(shortcut.is_file());
    fs::remove_file(&shortcut).unwrap();
    i.repair().unwrap();
    assert!(shortcut.is_file());
}

#[test]
fn uninstall_keeps_the_settings_unless_asked() {
    for remove_settings in [false, true] {
        let env = Env::new();
        env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
        fs::create_dir_all(&env.layout.config_dir).unwrap();
        fs::write(env.layout.config_dir.join("machine.toml"), "[lsp]\n").unwrap();
        let mut i = env.installer();
        let feed = i.fetch_feed().unwrap();
        i.install(&feed, &["editor".into()], &[]).unwrap();
        i.uninstall(remove_settings).unwrap();
        assert!(!env.layout.packages_dir().exists());
        assert!(!env.layout.state_file().exists());
        #[cfg(not(windows))]
        {
            assert!(fs::symlink_metadata(env.layout.bin_dir.join("taco")).is_err());
            assert!(!env.layout.shortcut_dir.join("pl.taco.editor.desktop").exists());
            assert!(!env.layout.stable_dir().exists());
            assert!(!env.layout.autostart_dir.join("taco-tray.desktop").exists());
            assert!(!env.layout.icon_dir.join("hicolor/48x48/apps/taco.png").exists());
        }
        assert_eq!(env.layout.config_dir.join("machine.toml").exists(), !remove_settings);
        assert!(installed_version(&env.installer(), "taco-editor").is_none());
    }
}

#[test]
fn a_bad_signature_an_expired_feed_and_an_older_feed_are_refused() {
    let env = Env::new();
    let mut spec = editor_feed("1.0.0", "2026-12-05T12:00:00Z");
    env.publish(&mut spec);
    let mut i = env.installer();
    i.fetch_feed().unwrap();

    // Signed with another key.
    let other = TestKey::new(9);
    spec.publish(&env.server, &other);
    assert!(matches!(i.fetch_feed(), Err(Error::BadSignature)));

    // Expired.
    let mut expired = editor_feed("1.0.0", "2026-12-06T12:00:00Z");
    expired.expires = "2026-12-01T00:00:00Z".into();
    env.publish(&mut expired);
    assert!(matches!(i.fetch_feed(), Err(Error::FeedExpired { .. })));

    // Older than the newest seen (2026-12-05), correctly signed.
    env.publish(&mut editor_feed("1.0.0", "2026-12-04T12:00:00Z"));
    assert!(matches!(i.fetch_feed(), Err(Error::FeedRollback { .. })));

    // The memory is on disk: a new run refuses the older feed too.
    drop(i);
    assert!(matches!(env.installer().fetch_feed(), Err(Error::FeedRollback { .. })));
    // A newer one is fine again.
    env.publish(&mut editor_feed("1.0.0", "2026-12-07T12:00:00Z"));
    env.installer().fetch_feed().unwrap();
}

#[test]
fn a_feed_for_another_channel_is_refused() {
    let env = Env::new();
    let mut spec = editor_feed("1.0.0", "2026-12-02T12:00:00Z");
    spec.channel = "preview".into();
    let json = spec.to_json();
    env.server.put("/stable.json", json.clone());
    env.server.put("/stable.json.sig", env.key.sign(&json));
    assert!(matches!(env.installer().fetch_feed(), Err(Error::Feed(_))));
}

#[test]
fn the_next_key_named_in_a_feed_is_trusted_afterwards() {
    let env = Env::new();
    let next = TestKey::new(2);
    let mut first = editor_feed("1.0.0", "2026-12-02T12:00:00Z");
    first.next_keys = vec![next.public_hex()];
    env.publish(&mut first);
    env.installer().fetch_feed().unwrap();

    // Signed with the new key only; the installer still has the old one as its feed key.
    let mut second = editor_feed("1.0.0", "2026-12-03T12:00:00Z");
    second.publish(&env.server, &next);
    env.installer().fetch_feed().unwrap();

    // A key that no feed named is still refused.
    let stranger = TestKey::new(3);
    let mut third = editor_feed("1.0.0", "2026-12-04T12:00:00Z");
    third.publish(&env.server, &stranger);
    assert!(matches!(env.installer().fetch_feed(), Err(Error::BadSignature)));
}

#[test]
fn export_lists_workloads_and_single_packages_and_the_config_sets_up_another_machine() {
    let env = Env::new();
    let mut spec = editor_feed("1.0.0", "2026-12-02T12:00:00Z");
    spec.packages.push(PackageSpec::rust_analyzer("1.0.0"));
    spec.packages.push(PackageSpec::new("example-tool", "1.0.0").depends(&["node-runtime"]));
    spec.packages.push(PackageSpec::new("node-runtime", "1.0.0"));
    env.publish(&mut spec);
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &["editor".into()], &["example-tool".into(), "rust-analyzer".into()]).unwrap();
    let config = i.export_config();
    assert_eq!(config.workloads, ["editor"]);
    assert_eq!(config.packages, ["example-tool", "rust-analyzer"], "dependencies and workload members are not listed");

    // Another machine, same config.
    let other = Env::new();
    spec.publish(&other.server, &other.key);
    let mut j = other.installer();
    let feed = j.fetch_feed().unwrap();
    j.install(&feed, &config.workloads, &config.packages).unwrap();
    let ids = |i: &Installer| i.installed().into_iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(ids(&j), ids(&i));
}

#[test]
fn removing_one_package_of_a_workload_keeps_the_others_as_single_packages() {
    let env = Env::new();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let mut i = env.installer();
    let feed = i.fetch_feed().unwrap();
    i.install(&feed, &["editor".into()], &[]).unwrap();
    i.modify_remove(&["taco-node".into()]).unwrap();
    let c = i.export_config();
    assert!(c.workloads.is_empty());
    assert_eq!(c.packages, ["taco-editor"]);
}

#[test]
fn two_installers_do_not_work_on_one_folder_at_once() {
    let env = Env::new();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let mut a = env.installer();
    a.fetch_feed().unwrap(); // takes the lock
    let mut b = env.installer();
    assert!(matches!(b.fetch_feed(), Err(Error::Locked(_))));
    drop(a);
    b.fetch_feed().unwrap();
}

#[cfg(not(windows))]
#[test]
fn a_machine_without_a_session_gets_the_unit_and_a_switch_replaces_it() {
    let env = Env::new();
    env.publish(&mut editor_feed("1.0.0", "2026-12-02T12:00:00Z"));
    let unit = env.layout.unit_dir.join("taco-node.service");
    let desktop = env.layout.autostart_dir.join("taco-tray.desktop");
    let install_with = |mode| {
        let mut i = Installer::with_layout(env.layout.clone(), Options { node_service: mode, ..env.opts() }).unwrap();
        let feed = i.fetch_feed().unwrap();
        i.install(&feed, &["editor".into()], &[]).unwrap();
    };
    install_with(NodeService::Systemd);
    assert!(unit.is_file() && !desktop.exists());
    env.publish(&mut editor_feed("2.0.0", "2026-12-02T13:00:00Z"));
    let mut i =
        Installer::with_layout(env.layout.clone(), Options { node_service: NodeService::Autostart, ..env.opts() })
            .unwrap();
    let feed = i.fetch_feed().unwrap();
    i.update(&feed, None).unwrap();
    assert!(desktop.is_file() && !unit.exists(), "the update of another mode leaves one entry");
}
