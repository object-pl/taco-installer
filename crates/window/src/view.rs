//! The screens. Every function builds an element tree from a [`Vm`], a copy of the model made for the frame;
//! handlers go back to the model through the `App` handles. Widgets come from `taco-ui`, so corners are square,
//! nothing has a shadow, text is IBM Plex and icons are Phosphor Thin.

use std::rc::Rc;

use taco_installer_engine::{Feed, Package, PlanItem, host_triple};
use taco_render::{Color, TextStyle};
use taco_ui::widgets::{ButtonKind, InputHooks, Scroll, Tab, TabsState, panel, status_bar, toggle};
use taco_ui::{Access, Cx, Element, Entity, Id, Role, div, text};

use crate::assets::{Icon, icon};
use crate::model::{App, Confirm, Ending, FeedState, PlanState, Screen, Step, Vm, available, size_text};
use taco_installer_engine::job::Job;

const GAP: f32 = 8.0;
/// Height of one product card; fixed so that the scroll area knows how long its content is.
const CARD_H: f32 = 150.0;

pub mod ids {
    use taco_ui::Id;

    pub fn root() -> Id {
        Id::new("installer")
    }
    pub fn tabs() -> Id {
        Id::new("screens")
    }
    pub fn modify_tabs() -> Id {
        Id::new("modify-tabs")
    }
    pub fn proxy() -> Id {
        Id::new("proxy")
    }
    pub fn root_dir() -> Id {
        Id::new("install-location")
    }
}

impl App {
    pub fn screen(&self, cx: &Cx) -> Screen {
        Screen::from_id(&cx.read(&self.tabs, |t| t.active.clone()))
    }

    pub fn go(&self, cx: &mut Cx, screen: Screen) {
        cx.update(&self.tabs, |t, _| t.active = screen.id().to_string());
    }

    fn with<R>(&self, cx: &mut Cx, f: impl FnOnce(&mut crate::model::Model) -> R) -> R {
        cx.update(&self.model, |m, _| f(m))
    }

    /// The install folder typed on the Modify screen, when nothing is installed yet and it differs from the default.
    fn typed_root(&self, cx: &Cx) -> Option<std::path::PathBuf> {
        let nothing = cx.read(&self.model, |m| m.nothing_installed());
        let typed = cx.read(&self.root, |r| r.text.trim().to_string());
        (nothing && !typed.is_empty()).then(|| typed.into())
    }
}

// ---- small pieces ----

fn muted(cx: &Cx, s: impl AsRef<str>) -> Element {
    let t = &cx.theme;
    text(s.as_ref(), t.ui_text(), t.text_muted).access(Access::new(Role::Label).label(s.as_ref()))
}

fn plain(cx: &Cx, s: impl AsRef<str>) -> Element {
    let t = &cx.theme;
    text(s.as_ref(), t.ui_text(), t.text).access(Access::new(Role::Label).label(s.as_ref()))
}

fn paragraph(cx: &Cx, s: impl AsRef<str>) -> Element {
    let t = &cx.theme;
    text(s.as_ref(), t.ui_text(), t.text).wrapped().access(Access::new(Role::Paragraph).label(s.as_ref()))
}

fn heading(cx: &Cx, s: &str) -> Element {
    let t = &cx.theme;
    text(s, TextStyle::sans(18.0).weight(500).line_height(24.0), t.text)
        .access(Access::new(Role::Heading).label(s).level(1))
}

/// A button with an icon before its label. `access` is the name a screen reader says, which names the card
/// the button belongs to when the visible label alone would be ambiguous.
fn action(
    cx: &Cx,
    id: Id,
    glyph: Icon,
    label: &str,
    access: &str,
    kind: ButtonKind,
    on_press: impl Fn(&mut Cx) + 'static,
) -> Element {
    let t = &cx.theme;
    let press: Rc<dyn Fn(&mut Cx)> = Rc::new(on_press);
    let (fg, bg, border, hover) = match kind {
        ButtonKind::Primary => (t.on_accent, Some(t.accent), None, t.accent.mix(Color::hex(0xffffff), 0.2)),
        ButtonKind::Secondary => (t.text, None, Some(t.line_strong), t.hover.over(t.panel)),
        ButtonKind::Ghost => (t.text, None, None, t.hover.over(t.panel)),
    };
    let click = press.clone();
    let mut e = div()
        .id(id)
        .focusable()
        .key_context("Button")
        .row()
        .items_center()
        .gap(6.0)
        .h(t.control_height())
        .px(10.0)
        .no_shrink()
        .hover_bg(hover)
        .focus_ring(t.focus)
        .child(icon(glyph, fg, 16.0))
        .child(text(label, t.ui_text().weight(500), fg))
        .on_click(move |cx, _| click(cx))
        .on_action("button::press", move |cx| press(cx))
        .access(Access::new(Role::Button).label(access));
    if let Some(bg) = bg {
        e = e.bg(bg);
    }
    if let Some(b) = border {
        e = e.border(b);
    }
    e
}

/// One of a set of exclusive choices (the channel).
fn choice(cx: &Cx, id: Id, label: &str, selected: bool, on_press: impl Fn(&mut Cx) + 'static) -> Element {
    let t = &cx.theme;
    let press: Rc<dyn Fn(&mut Cx)> = Rc::new(on_press);
    let click = press.clone();
    div()
        .id(id)
        .focusable()
        .key_context("Button")
        .row()
        .items_center()
        .h(t.control_height())
        .px(16.0)
        .no_shrink()
        .bg(if selected { t.raised } else { Color::TRANSPARENT })
        .border(if selected { t.focus } else { t.line_strong })
        .hover_bg(t.hover.over(t.panel))
        .focus_ring(t.focus)
        .child(text(label, t.ui_text().weight(if selected { 600 } else { 400 }), t.text))
        .on_click(move |cx, _| click(cx))
        .on_action("button::press", move |cx| press(cx))
        .access(Access::new(Role::RadioButton).label(label).selected(selected))
}

/// A scrolling column: wheel and touch scroll it, a thumb shows how far. `content` is the height of `child`.
fn scroll_area(cx: &Cx, id: Id, state: &Entity<Scroll>, content: f32, child: Element) -> Element {
    let scroll = cx.read(state, |s| *s);
    let offset = scroll.offset.clamp(0.0, scroll.max(content));
    let (on_scroll, on_layout) = (*state, *state);
    let mut e = div()
        .id(id)
        .col()
        .clip()
        .child(child.no_shrink().mt(-offset))
        .on_scroll(move |cx, _dx, dy| {
            cx.update(&on_scroll, |s, _| s.scroll_by(dy, content));
        })
        .on_layout(move |cx, rect| {
            let known = cx.read(&on_layout, |s| s.viewport);
            if (known - rect.h).abs() > 0.5 {
                cx.update(&on_layout, |s, _| s.viewport = rect.h);
            }
        });
    if content > scroll.viewport && scroll.viewport > 0.0 {
        let thumb = (scroll.viewport * scroll.viewport / content).max(24.0);
        let top = offset / scroll.max(content) * (scroll.viewport - thumb);
        e = e.child(div().absolute_right(1.0, top).w(4.0).h(thumb).bg(cx.theme.scroll_thumb).hit_transparent());
    }
    e
}

fn notice(cx: &Cx, id: &str, glyph: Icon, message: &str, buttons: Vec<Element>) -> Element {
    let t = &cx.theme;
    div()
        .id(Id::new(id))
        .row()
        .items_center()
        .gap(12.0)
        .p(12.0)
        .no_shrink()
        .bg(t.raised)
        .border(t.line_strong)
        .child(icon(glyph, t.text, 20.0))
        .child(text(message, t.ui_text(), t.text).wrapped().grow(1.0))
        .children(buttons)
        .access(Access::new(Role::Group).label(message))
}

/// A line of bytes for the progress bar of a package.
fn bar(cx: &Cx, id: Id, label: &str, done: u64, total: u64) -> Element {
    let t = &cx.theme;
    let fraction = if total > 0 { (done as f64 / total as f64).clamp(0.0, 1.0) } else { 0.0 };
    let filled = (fraction as f32).max(0.0001);
    div()
        .id(id)
        .row()
        .h(8.0)
        .w(220.0)
        .no_shrink()
        .border(t.line_strong)
        .child(div().grow(filled).bg(t.focus))
        .child(div().grow((1.0 - fraction as f32).max(0.0001)))
        .access(Access::new(Role::ProgressIndicator).label(label).numeric(fraction * 100.0, 0.0, 100.0))
}

/// A tab strip with its content, like the `tabs` widget of `taco-ui` but with a name for the strip: that widget
/// calls its strip "Open files", which is the editor's. The strip is one focus stop; Left, Right, Home and End
/// move between tabs (the bindings of the `TabList` key context).
fn tab_strip(cx: &Cx, id: Id, state: &Entity<TabsState>, items: &[Tab], label: &str, content: Element) -> Element {
    let t = &cx.theme;
    let active_id = cx.read(state, |s| s.active.clone());
    let active = items.iter().position(|i| i.id == active_id).unwrap_or(0);
    let ids: Rc<Vec<String>> = Rc::new(items.iter().map(|i| i.id.clone()).collect());
    let strip_id = id.with("strip");
    let mut strip = div().row().h(t.bar_height()).no_shrink().bg(t.panel).clip();
    for (i, tab) in items.iter().enumerate() {
        let is_active = i == active;
        let (st, ids_click) = (*state, ids.clone());
        let mut e = div()
            .id(strip_id.with(&tab.id))
            .row()
            .items_center()
            .px(16.0)
            .no_shrink()
            .bg(if is_active { t.paper } else { Color::TRANSPARENT })
            .hover_bg(if is_active { t.paper } else { t.hover.over(t.panel) })
            .child(text(&tab.label, t.ui_text(), if is_active { t.text } else { t.text_muted }))
            .on_click(move |cx, _| cx.update(&st, |s, _| s.active = ids_click[i].clone()))
            .access(Access::new(Role::Tab).label(&tab.label).selected(is_active).position(i + 1, items.len()));
        if is_active {
            e = e.child(div().absolute(0.0, 0.0).w_full().h(2.0).bg(t.focus).hit_transparent());
        }
        strip = strip.child(e);
    }
    let go = |state: Entity<TabsState>, ids: Rc<Vec<String>>, pick: fn(usize, usize) -> usize| {
        move |cx: &mut Cx| {
            cx.update(&state, |s, _| {
                let at = ids.iter().position(|i| *i == s.active).unwrap_or(0);
                s.active = ids[pick(at, ids.len())].clone();
            })
        }
    };
    let strip = div()
        .id(strip_id)
        .focusable()
        .key_context("TabList")
        .focus_ring(t.focus)
        .col()
        .child(strip)
        .child(div().h(1.0).bg(t.line).no_shrink())
        .on_action("tabs::prev", go(*state, ids.clone(), |at, _| at.saturating_sub(1)))
        .on_action("tabs::next", go(*state, ids.clone(), |at, n| (at + 1).min(n - 1)))
        .on_action("tabs::first", go(*state, ids.clone(), |_, _| 0))
        .on_action("tabs::last", go(*state, ids.clone(), |_, n| n - 1))
        .no_shrink()
        .access(Access::new(Role::TabList).label(label).active_descendant(strip_id.with(&items[active].id)));
    let panel = div()
        .id(id.with("panel"))
        .col()
        .grow(1.0)
        .child(content.grow(1.0))
        .access(Access::new(Role::TabPanel).label(&items[active].label));
    div().id(id).col().child(strip).child(panel)
}

// ---- the window ----

pub fn view(cx: &mut Cx, app: &App) -> Element {
    let screen = app.screen(cx);
    let vm = cx.read(&app.model, |m| m.vm(screen));
    let t = cx.theme.clone();

    let content = match screen {
        Screen::Installed => installed(cx, app, &vm),
        Screen::Available => available_screen(cx, app, &vm),
        Screen::Modify => modify(cx, app, &vm),
        Screen::Progress => progress(cx, app, &vm),
        Screen::Settings => settings(cx, app, &vm),
    };
    let items: Vec<Tab> = Screen::ALL.iter().map(|s| Tab::new(s.id(), s.title())).collect();
    let body = tab_strip(
        cx,
        ids::tabs(),
        &app.tabs,
        &items,
        "Screens",
        div().col().p(16.0).child(content.grow(1.0)).grow(1.0),
    );

    let feed_note = match &vm.feed {
        FeedState::Loading => "Reading the feed".to_string(),
        FeedState::Ready(f) => format!("Feed of {}, published {}", f.channel, f.published),
        FeedState::Failed(_) => "No feed".to_string(),
    };
    let header = div()
        .row()
        .items_center()
        .justify_between()
        .h(cx.theme.bar_height() + 8.0)
        .px(16.0)
        .no_shrink()
        .bg(t.panel)
        .border(t.line)
        .child(
            div()
                .row()
                .items_center()
                .gap(12.0)
                .child(icon(Icon::Package, t.text, 22.0))
                .child(
                    text("TACO INSTALLER", t.label_text(), t.text)
                        .access(Access::new(Role::Heading).label("Taco Installer").level(1)),
                )
                .child(muted(cx, feed_note)),
        )
        .child(action(cx, Id::new("refresh"), Icon::Refresh, "Refresh", "Refresh the feed", ButtonKind::Ghost, {
            let app = *app;
            move |cx| app.with(cx, |m| m.refresh())
        }));

    let mut left = Vec::new();
    if let Some(s) = &vm.snapshot {
        left.push(format!("Channel {}", s.channel));
        left.push(s.root.display().to_string());
    }
    let messages: Vec<String> = vm.message.iter().cloned().collect();
    let right = vec![format!("Installer {}", env!("CARGO_PKG_VERSION"))];
    let status = status_bar(cx, Id::new("status"), &left, &messages, &right);

    div()
        .id(ids::root())
        .key_context("App")
        .col()
        .bg(t.canvas)
        .p(GAP)
        .gap(GAP)
        .child(header)
        .child(body.grow(1.0))
        .child(status)
        .access(Access::new(Role::Group).label("Taco Installer"))
}

// ---- Installed ----

fn product_title(id: &str, title: &str) -> String {
    match id {
        "taco-editor" => "Taco on this computer".to_string(),
        "taco-node" => "Taco node".to_string(),
        _ if title.is_empty() => id.to_string(),
        _ => title.to_string(),
    }
}

/// The version the feed offers for an installed package when it is newer.
fn newer_version(feed: &Feed, id: &str, have: &str) -> Option<String> {
    let p = feed.package(id)?;
    p.targets.contains_key(host_triple()).then_some(())?;
    taco_installer_engine::feed::version_newer(&p.version, have).then(|| p.version.clone())
}

fn feed_problem(cx: &Cx, app: &App, vm: &Vm) -> Option<Element> {
    match &vm.feed {
        FeedState::Failed(e) => {
            let app = *app;
            Some(notice(
                cx,
                "feed-problem",
                Icon::Warning,
                &format!("The feed could not be read: {e}"),
                vec![action(
                    cx,
                    Id::new("feed-retry"),
                    Icon::Refresh,
                    "Retry",
                    "Retry reading the feed",
                    ButtonKind::Secondary,
                    move |cx| app.with(cx, |m| m.refresh()),
                )],
            ))
        }
        _ => None,
    }
}

fn installed(cx: &mut Cx, app: &App, vm: &Vm) -> Element {
    let t = cx.theme.clone();
    let mut column = div().col().gap(GAP).w_full();
    let mut height = 0.0;
    let mut items: Vec<(Element, f32)> = Vec::new();
    items.push((heading(cx, "Installed"), 28.0));
    if let Some(n) = feed_problem(cx, app, vm) {
        items.push((n, 52.0));
    }
    if let Some(Confirm::AndroidReplace { serial, label, message }) = &vm.confirm {
        items.push((android_confirm(cx, app, serial, label, message), 96.0));
    } else if let Some(c) = &vm.confirm {
        let app2 = *app;
        let (message, job): (String, Job) = match c {
            Confirm::Remove { id, title } => (
                format!("Remove {title}? Its files and system entries are deleted; settings and keys stay."),
                Job::Remove { ids: vec![id.clone()] },
            ),
            Confirm::AndroidReplace { .. } => unreachable!("handled above"),
            Confirm::RemoveAll => {
                let remove_settings = vm.remove_settings;
                (
                    if remove_settings {
                        "Remove everything the installer installed, with the settings and keys?".to_string()
                    } else {
                        "Remove everything the installer installed? Settings and keys stay.".to_string()
                    },
                    Job::Uninstall { remove_settings },
                )
            }
        };
        let cancel = *app;
        items.push((
            notice(
                cx,
                "confirm",
                Icon::Warning,
                &message,
                vec![
                    action(
                        cx,
                        Id::new("confirm-yes"),
                        Icon::Remove,
                        "Remove",
                        "Confirm removal",
                        ButtonKind::Primary,
                        move |cx| {
                            let job = job.clone();
                            app2.with(cx, |m| m.start(job, None));
                            app2.go(cx, Screen::Progress);
                        },
                    ),
                    action(
                        cx,
                        Id::new("confirm-no"),
                        Icon::Back,
                        "Keep",
                        "Keep it installed",
                        ButtonKind::Secondary,
                        move |cx| cancel.with(cx, |m| m.confirm = None),
                    ),
                ],
            ),
            60.0,
        ));
    }
    match &vm.snapshot {
        None => items.push((muted(cx, "Reading what is installed"), 20.0)),
        Some(s) if s.installed.is_empty() => {
            let app2 = *app;
            items.push((
                paragraph(
                    cx,
                    "Nothing is installed in this folder yet. The Available screen lists what can be installed.",
                ),
                20.0,
            ));
            items.push((
                div().row().child(action(
                    cx,
                    Id::new("browse-available"),
                    Icon::Download,
                    "Show available",
                    "Show available products",
                    ButtonKind::Primary,
                    move |cx| app2.go(cx, Screen::Available),
                )),
                28.0,
            ));
        }
        Some(s) => {
            if !s.running_editor.is_empty() {
                let pids: Vec<String> = s.running_editor.iter().map(u32::to_string).collect();
                items.push((
                    notice(
                        cx,
                        "editor-running",
                        Icon::Warning,
                        &format!(
                            "Taco is running (pid {}). Updates of the editor wait until it is closed.",
                            pids.join(", ")
                        ),
                        vec![],
                    ),
                    52.0,
                ));
            }
            let mut rows: Vec<&crate::worker::Row> = s.installed.iter().collect();
            rows.sort_by_key(|r| (r.id != "taco-editor", r.id != "taco-node", r.id.clone()));
            for r in rows {
                let update = match &vm.feed {
                    FeedState::Ready(f) => newer_version(f, &r.id, &r.version),
                    _ => None,
                };
                let feed_notes = match &vm.feed {
                    FeedState::Ready(f) => f.package(&r.id).and_then(|p| p.notes.clone()),
                    _ => None,
                };
                // The notes of the new version when there is one to install, else those of the installed version.
                let notes =
                    if update.is_some() { feed_notes.or(r.notes.clone()) } else { r.notes.clone().or(feed_notes) };
                items.push((card(cx, app, r, update, notes), CARD_H));
            }
        }
    }
    items.extend(android_items(cx, app, vm));
    let n = items.len() as f32;
    for (e, h) in items {
        height += h;
        column = column.child(e);
    }
    height += GAP * n + 16.0;
    scroll_area(cx, Id::new("installed-scroll"), &app.scroll[0], height, column)
        .grow(1.0)
        .access(Access::new(Role::Group).label("Installed products"))
        .bg(t.canvas)
}

fn card(cx: &Cx, app: &App, r: &crate::worker::Row, update: Option<String>, notes: Option<String>) -> Element {
    let title = product_title(&r.id, &r.title);
    let id = r.id.clone();
    let mut version = format!("Version {}", r.version);
    if let Some(p) = &r.previous {
        version.push_str(&format!(", previous version {p} kept for rollback"));
    }
    let status = match &update {
        Some(u) => format!("Update available: {u}"),
        None => "Up to date".to_string(),
    };
    let detail = format!("{} on the disk", size_text(r.size));
    let key = Id::new("card").with(&id);
    let mut buttons = div().row().gap(GAP).items_center();
    if let Some(u) = &update {
        let (app, id) = (*app, id.clone());
        buttons = buttons.child(action(
            cx,
            key.with("update"),
            Icon::Update,
            "Update",
            &format!("Update {title} to {u}"),
            ButtonKind::Primary,
            move |cx| {
                let id = id.clone();
                app.with(cx, |m| m.start(Job::Update { only: Some(id) }, None));
                app.go(cx, Screen::Progress);
            },
        ));
    }
    {
        let app = *app;
        buttons = buttons.child(action(
            cx,
            key.with("modify"),
            Icon::Modify,
            "Modify",
            &format!("Modify {title}"),
            ButtonKind::Secondary,
            move |cx| {
                app.with(cx, |m| m.open_modify(None));
                app.go(cx, Screen::Modify);
            },
        ));
    }
    {
        let app = *app;
        buttons = buttons.child(action(
            cx,
            key.with("repair"),
            Icon::Repair,
            "Repair",
            &format!("Repair {title}"),
            ButtonKind::Secondary,
            move |cx| {
                app.with(cx, |m| m.start(Job::Repair, None));
                app.go(cx, Screen::Progress);
            },
        ));
    }
    {
        let (app, id, title) = (*app, id.clone(), title.clone());
        buttons = buttons.child(action(
            cx,
            key.with("remove"),
            Icon::Remove,
            "Uninstall",
            &format!("Uninstall {title}"),
            ButtonKind::Secondary,
            move |cx| {
                let c = Confirm::Remove { id: id.clone(), title: title.clone() };
                app.with(cx, |m| m.confirm = Some(c));
            },
        ));
    }
    if let Some(url) = notes {
        let app = *app;
        buttons = buttons.child(action(
            cx,
            key.with("notes"),
            Icon::Notes,
            "Release notes",
            &format!("Release notes of {title}"),
            ButtonKind::Ghost,
            move |cx| {
                let message = match crate::open_url(&url) {
                    Ok(()) => format!("Release notes: {url}"),
                    Err(e) => format!("Release notes: {url} ({e})"),
                };
                app.with(cx, |m| m.say(message));
            },
        ));
    }
    let body = div()
        .col()
        .gap(GAP)
        .p(12.0)
        .child(plain(cx, version))
        .child(plain(cx, status))
        .child(muted(cx, detail))
        .child(buttons);
    panel(cx, key, &title, Vec::new(), body).h(CARD_H).no_shrink()
}

// ---- Available ----

fn package_card(cx: &Cx, app: &App, p: &Package) -> Element {
    let target = p.targets.get(host_triple());
    let size = target.map_or(0, |t| t.size);
    let title = if p.title.is_empty() { p.id.clone() } else { p.title.clone() };
    let mut facts = format!("Version {}, download {}", p.version, size_text(size));
    if !p.license.is_empty() {
        facts.push_str(&format!(", licence {}", p.license));
    }
    let needs = if p.depends.is_empty() { None } else { Some(format!("Also installs: {}", p.depends.join(", "))) };
    let key = Id::new("available").with(&p.id);
    let id = p.id.clone();
    let app = *app;
    let install = action(
        cx,
        key.with("install"),
        Icon::Download,
        "Install",
        &format!("Install {title}"),
        ButtonKind::Primary,
        move |cx| {
            let id = id.clone();
            app.with(cx, |m| m.open_modify(Some(&id)));
            app.go(cx, Screen::Modify);
        },
    );
    let mut body = div().col().gap(GAP).p(12.0).child(plain(cx, facts));
    if let Some(n) = needs {
        body = body.child(muted(cx, n));
    }
    panel(cx, key, &title, Vec::new(), body.child(div().row().child(install))).h(CARD_H).no_shrink()
}

fn available_screen(cx: &mut Cx, app: &App, vm: &Vm) -> Element {
    let mut items: Vec<(Element, f32)> = vec![(heading(cx, "Available"), 28.0)];
    match &vm.feed {
        FeedState::Loading => items.push((muted(cx, "Reading the feed"), 20.0)),
        FeedState::Failed(_) => {
            if let Some(n) = feed_problem(cx, app, vm) {
                items.push((n, 52.0));
            }
        }
        FeedState::Ready(feed) => {
            let have = vm.snapshot.as_ref().map(|s| s.installed.clone()).unwrap_or_default();
            let list = available(feed, &have);
            if list.is_empty() {
                items.push((paragraph(cx, "Everything the feed offers for this platform is installed."), 20.0));
            }
            for p in list {
                items.push((package_card(cx, app, p), CARD_H));
            }
        }
    }
    let n = items.len() as f32;
    let mut column = div().col().gap(GAP).w_full();
    let mut height = GAP * n + 16.0;
    for (e, h) in items {
        height += h;
        column = column.child(e);
    }
    scroll_area(cx, Id::new("available-scroll"), &app.scroll[1], height, column)
        .grow(1.0)
        .access(Access::new(Role::Group).label("Available products"))
}

// ---- Modify ----

const ROW_H: f32 = 52.0;

fn workload_rows(cx: &Cx, app: &App, vm: &Vm, feed: &Feed) -> (Element, f32) {
    let mut col = div().col().gap(GAP).w_full();
    for w in &feed.workloads {
        let whole = !w.packages.is_empty() && w.packages.iter().all(|p| vm.selected.contains(p));
        let title = if w.title.is_empty() { w.id.clone() } else { w.title.clone() };
        let (app, id) = (*app, w.id.clone());
        let sw = toggle(cx, Id::new("workload").with(&w.id), &title, whole, move |cx, on| {
            let id = id.clone();
            app.with(cx, |m| m.toggle_workload(&id, on));
        });
        let members = muted(cx, format!("Packages: {}", w.packages.join(", ")));
        col = col.child(div().col().h(ROW_H).no_shrink().child(sw).child(div().pl(36.0).child(members)));
    }
    (col, feed.workloads.len() as f32 * (ROW_H + GAP))
}

fn component_rows(cx: &Cx, app: &App, vm: &Vm, feed: &Feed) -> (Element, f32) {
    let mut col = div().col().gap(GAP).w_full();
    let mut n = 0;
    for p in &feed.packages {
        let Some(target) = p.targets.get(host_triple()) else { continue };
        n += 1;
        let title = if p.title.is_empty() { p.id.clone() } else { p.title.clone() };
        let on = vm.selected.contains(&p.id);
        let (app, id) = (*app, p.id.clone());
        let sw = toggle(cx, Id::new("component").with(&p.id), &title, on, move |cx, on| {
            let id = id.clone();
            app.with(cx, |m| m.toggle_package(&id, on));
        });
        let mut facts = format!("Version {}, download {}", p.version, size_text(target.size));
        if !p.depends.is_empty() {
            facts.push_str(&format!(", needs {}", p.depends.join(", ")));
        }
        col = col.child(div().col().h(ROW_H).no_shrink().child(sw).child(div().pl(36.0).child(muted(cx, facts))));
    }
    (col, n as f32 * (ROW_H + GAP))
}

fn modify(cx: &mut Cx, app: &App, vm: &Vm) -> Element {
    let t = cx.theme.clone();
    let FeedState::Ready(feed) = &vm.feed else {
        let mut col = div().col().gap(GAP).child(heading(cx, "Modify"));
        match &vm.feed {
            FeedState::Failed(_) => {
                if let Some(n) = feed_problem(cx, app, vm) {
                    col = col.child(n);
                }
            }
            _ => col = col.child(muted(cx, "Reading the feed")),
        }
        return col;
    };
    let which = cx.read(&app.modify_tabs, |t| t.active.clone());
    let (list, height) =
        if which == "components" { component_rows(cx, app, vm, feed) } else { workload_rows(cx, app, vm, feed) };
    let scrolled = scroll_area(cx, Id::new("modify-scroll"), &app.scroll[2], height + 16.0, list.p(12.0)).grow(1.0);
    let tab_items = [Tab::new("workloads", "Workloads"), Tab::new("components", "Individual components")];
    let tabs = tab_strip(cx, ids::modify_tabs(), &app.modify_tabs, &tab_items, "Kinds of change", scrolled).grow(1.0);

    // What the ticks would do.
    let mut lines: Vec<Element> = Vec::new();
    match &vm.plan {
        PlanState::Nothing => lines.push(muted(
            cx,
            if has_removals(vm) { "Nothing to download." } else { "Nothing is ticked that is not installed already." },
        )),
        PlanState::Computing => lines.push(muted(cx, "Working out the size")),
        PlanState::Failed(e) => lines.push(muted(cx, format!("The change cannot be applied: {e}"))),
        PlanState::Ready(plan) => {
            let disk = if plan.disk_estimated {
                format!("on the disk about {}", size_text(plan.disk))
            } else {
                format!("on the disk {}", size_text(plan.disk))
            };
            lines.push(plain(cx, format!("Download {}, {disk}.", size_text(plan.download))));
            for PlanItem { id, version, from, dependency, download, .. } in &plan.items {
                let why = if *dependency { " (needed by another package)" } else { "" };
                let change = match from {
                    Some(from) => format!("{id} {from} to {version}"),
                    None => format!("{id} {version}"),
                };
                lines.push(muted(cx, format!("{change}, download {}{why}", size_text(*download))));
            }
        }
    }
    for id in removals(vm) {
        lines.push(muted(cx, format!("Removes {id}")));
    }

    // Kilo has no default server: when it is ticked, the address and the model are asked before anything starts.
    let mut kilo_fields: Vec<Element> = Vec::new();
    if vm.needs_kilo {
        let config = vm
            .snapshot
            .as_ref()
            .and_then(|s| taco_installer_engine::Layout::detect(Some(&s.root)).ok())
            .map(|l| l.config_dir)
            .unwrap_or_default();
        let field = |cx: &mut Cx,
                     id: &'static str,
                     label: &str,
                     placeholder: &str,
                     state: &Entity<taco_ui::widgets::InputState>| {
            div().row().items_center().gap(GAP).child(plain(cx, label)).child(
                taco_ui::widgets::input(cx, Id::new(id), label, placeholder, state, InputHooks::default()).grow(1.0),
            )
        };
        kilo_fields.push(plain(cx, "Kilo agent: it talks to an OpenAI-compatible server that you run."));
        kilo_fields.push(field(cx, "kilo-url", "Kilo server address", "http://192.0.2.10:8000/v1", &app.kilo_url));
        kilo_fields.push(field(cx, "kilo-model", "Kilo model id", "the model id the server knows", &app.kilo_model));
        kilo_fields.push(field(
            cx,
            "kilo-key",
            "Kilo API key (optional)",
            "leave empty if the server needs none",
            &app.kilo_key,
        ));
        kilo_fields.push(muted(
            cx,
            format!(
                "The address and model are written to {}. A key is stored only in the [agents.kinds.kilo.env] entry of machine.toml in {} and {}, as plain text, and it is shown as typed here.",
                config.join("agents").join("kilo").join("kilo.json").display(),
                config.join("node").display(),
                config.display()
            ),
        ));
    }

    // Taco's agent: provider, endpoint and model are asked the same way before anything starts.
    let mut taco_fields: Vec<Element> = Vec::new();
    if vm.needs_taco {
        let config = vm
            .snapshot
            .as_ref()
            .and_then(|s| taco_installer_engine::Layout::detect(Some(&s.root)).ok())
            .map(|l| l.config_dir)
            .unwrap_or_default();
        let field = |cx: &mut Cx,
                     id: &'static str,
                     label: &str,
                     placeholder: &str,
                     state: &Entity<taco_ui::widgets::InputState>| {
            div().row().items_center().gap(GAP).child(plain(cx, label)).child(
                taco_ui::widgets::input(cx, Id::new(id), label, placeholder, state, InputHooks::default()).grow(1.0),
            )
        };
        taco_fields.push(plain(
            cx,
            "Taco agent: it talks to an OpenAI-compatible server with tool calling, or to the Anthropic API.",
        ));
        taco_fields.push(field(cx, "taco-provider", "Taco agent provider", "openai or anthropic", &app.taco_provider));
        taco_fields.push(field(
            cx,
            "taco-endpoint",
            "Taco agent server address",
            "http://192.0.2.10:8000/v1",
            &app.taco_endpoint,
        ));
        taco_fields.push(field(
            cx,
            "taco-model",
            "Taco agent model id",
            "the model id the server knows",
            &app.taco_model,
        ));
        taco_fields.push(field(
            cx,
            "taco-context",
            "Taco agent context tokens (optional)",
            "32768 if left empty",
            &app.taco_context,
        ));
        taco_fields.push(field(
            cx,
            "taco-key",
            "Taco agent API key (optional)",
            "leave empty if the server needs none",
            &app.taco_key,
        ));
        taco_fields.push(muted(
            cx,
            format!(
                "The address, model and context size are written as options of [agents.kinds.taco] in machine.toml in {} and {}. A key is stored only in the env table of that entry, as plain text, and it is shown as typed here. The anthropic provider needs no address or model.",
                config.join("node").display(),
                config.display()
            ),
        ));
    }

    let nothing_installed = vm.snapshot.as_ref().is_none_or(|s| s.installed.is_empty());
    let location = if nothing_installed {
        let state = app.root;
        let hooks = InputHooks::default();
        div().row().items_center().gap(GAP).child(plain(cx, "Install location")).child(
            taco_ui::widgets::input(cx, ids::root_dir(), "Install location", "Default location", &state, hooks)
                .grow(1.0),
        )
    } else {
        let root = vm.snapshot.as_ref().map(|s| s.root.display().to_string()).unwrap_or_default();
        div().row().gap(GAP).child(plain(cx, "Install location")).child(muted(cx, root))
    };

    let can_apply = has_changes(vm);
    let apply_label = if nothing_installed { "Install" } else { "Apply changes" };
    let (a, b) = (*app, *app);
    let mut buttons = div().row().gap(GAP).items_center().child(action(
        cx,
        Id::new("apply"),
        Icon::Download,
        apply_label,
        apply_label,
        if can_apply { ButtonKind::Primary } else { ButtonKind::Secondary },
        move |cx| {
            let root = a.typed_root(cx);
            if a.with(cx, |m| m.needs_kilo()) {
                let (url, model, key) = (
                    cx.read(&a.kilo_url, |s| s.text.clone()),
                    cx.read(&a.kilo_model, |s| s.text.clone()),
                    cx.read(&a.kilo_key, |s| s.text.trim().to_string()),
                );
                match taco_installer_engine::KiloChoice::new(&url, &model) {
                    Ok(choice) => {
                        let key = (!key.is_empty()).then_some(key);
                        a.with(cx, |m| m.set_kilo(taco_installer_engine::KiloSetup { choice, key }));
                    }
                    Err(e) => {
                        a.with(cx, |m| m.say(format!("Kilo needs a server and a model first: {e}")));
                        return;
                    }
                }
            }
            if a.with(cx, |m| m.needs_taco()) {
                let (provider, url, model, context, key) = (
                    cx.read(&a.taco_provider, |s| s.text.clone()),
                    cx.read(&a.taco_endpoint, |s| s.text.clone()),
                    cx.read(&a.taco_model, |s| s.text.clone()),
                    cx.read(&a.taco_context, |s| s.text.trim().to_string()),
                    cx.read(&a.taco_key, |s| s.text.trim().to_string()),
                );
                let tokens = if context.is_empty() { Ok(None) } else { context.parse::<u32>().map(Some) };
                let Ok(tokens) = tokens else {
                    a.with(cx, |m| m.say("The Taco agent context size must be a whole number of tokens."));
                    return;
                };
                match taco_installer_engine::TacoChoice::new(&provider, &url, &model, tokens) {
                    Ok(choice) => {
                        let key = (!key.is_empty()).then_some(key);
                        a.with(cx, |m| m.set_taco(taco_installer_engine::TacoSetup { choice, key }));
                    }
                    Err(e) => {
                        a.with(cx, |m| m.say(format!("The Taco agent needs a server and a model first: {e}")));
                        return;
                    }
                }
            }
            let started = a.with(cx, |m| m.apply_modify(root));
            if started {
                a.go(cx, Screen::Progress);
            } else {
                a.with(cx, |m| m.say("Nothing is changed: tick or untick something first."));
            }
        },
    ));
    buttons = buttons.child(action(
        cx,
        Id::new("modify-back"),
        Icon::Back,
        "Back",
        "Back to the installed products",
        ButtonKind::Secondary,
        move |cx| b.go(cx, Screen::Installed),
    ));

    let summary = div()
        .id(Id::new("modify-summary"))
        .col()
        .gap(4.0)
        .p(12.0)
        .no_shrink()
        .bg(t.panel)
        .border(t.line)
        .children(lines)
        .children(kilo_fields)
        .children(taco_fields)
        .child(location)
        .child(buttons.mt(4.0))
        .access(Access::new(Role::Group).label("What this change does"));
    div().col().gap(GAP).child(heading(cx, "Modify")).child(tabs).child(summary)
}

fn removals(vm: &Vm) -> Vec<String> {
    let Some(s) = &vm.snapshot else { return Vec::new() };
    s.installed.iter().filter(|r| r.explicit && !vm.selected.contains(&r.id)).map(|r| r.id.clone()).collect()
}

fn has_removals(vm: &Vm) -> bool {
    !removals(vm).is_empty()
}

fn has_changes(vm: &Vm) -> bool {
    let Some(s) = &vm.snapshot else { return false };
    has_removals(vm) || vm.selected.iter().any(|id| !s.installed.iter().any(|r| &r.id == id))
}

// ---- Progress ----

fn step_text(step: &Step) -> String {
    match step {
        Step::Waiting => "waiting".into(),
        Step::Downloading { done, total } if *total > 0 => {
            format!("downloading {} of {}", size_text(*done), size_text(*total))
        }
        Step::Downloading { done, .. } => format!("downloading {}", size_text(*done)),
        Step::Unpacking => "unpacking".into(),
        Step::Done(s) => s.clone(),
    }
}

fn progress(cx: &mut Cx, app: &App, vm: &Vm) -> Element {
    let t = cx.theme.clone();
    let p = &vm.progress;
    let mut col = div().col().gap(GAP).w_full();
    let title = if p.title.is_empty() { "Progress".to_string() } else { p.title.clone() };
    col = col.child(heading(cx, &title));
    if p.title.is_empty() && p.rows.is_empty() {
        col = col.child(muted(cx, "No operation has run in this window yet."));
    }
    let mut height = 28.0 + GAP;
    for (i, r) in p.rows.iter().enumerate() {
        let label = if r.version.is_empty() { r.id.clone() } else { format!("{} {}", r.id, r.version) };
        let (done, total) = match &r.step {
            Step::Downloading { done, total } => (*done, *total),
            Step::Waiting => (0, 1),
            Step::Unpacking | Step::Done(_) => (1, 1),
        };
        let row = div()
            .id(Id::new("progress-row").with(i))
            .row()
            .items_center()
            .gap(16.0)
            .h(40.0)
            .px(12.0)
            .no_shrink()
            .bg(t.panel)
            .border(t.line)
            .child(div().w(220.0).no_shrink().child(plain(cx, label.clone())))
            .child(bar(cx, Id::new("progress-bar").with(i), &format!("{label} progress"), done, total))
            .child(div().grow(1.0).child(muted(cx, step_text(&r.step))))
            .access(Access::new(Role::Group).label(format!("{label}: {}", step_text(&r.step))));
        col = col.child(row);
        height += 40.0 + GAP;
    }
    if p.running {
        let app = *app;
        col = col.child(div().row().child(action(
            cx,
            Id::new("cancel-job"),
            Icon::Stop,
            "Cancel",
            "Cancel the operation",
            ButtonKind::Secondary,
            move |cx| app.with(cx, |m| m.cancel()),
        )));
        height += 28.0 + GAP;
    }
    if let Some(ending) = &p.ending {
        let app2 = *app;
        let back = action(
            cx,
            Id::new("progress-done"),
            Icon::Back,
            "Back",
            "Back to the installed products",
            ButtonKind::Secondary,
            move |cx| app2.go(cx, Screen::Installed),
        );
        let n = match ending {
            Ending::Finished(s) => notice(cx, "ending", Icon::Ok, s, vec![back]),
            Ending::Cancelled => notice(
                cx,
                "ending",
                Icon::Stop,
                "Cancelled. What was installed before is unchanged. Partly downloaded archives are kept and resume next time.",
                vec![back],
            ),
            Ending::EditorRunning(m) => {
                let app3 = *app;
                let retry = action(
                    cx,
                    Id::new("retry-job"),
                    Icon::Update,
                    "Retry",
                    "Retry after closing Taco",
                    ButtonKind::Primary,
                    move |cx| app3.with(cx, |m| m.retry()),
                );
                notice(cx, "ending", Icon::Warning, m, vec![retry, back])
            }
            Ending::Failed(m) => notice(cx, "ending", Icon::Warning, m, vec![back]),
        };
        col = col.child(n);
        height += 60.0 + GAP;
    }
    scroll_area(cx, Id::new("progress-scroll"), &app.scroll[3], height + 16.0, col)
        .grow(1.0)
        .access(Access::new(Role::Group).label("Operation progress"))
}

// ---- Settings ----

fn settings(cx: &mut Cx, app: &App, vm: &Vm) -> Element {
    let channel = vm
        .settings
        .channel
        .clone()
        .or_else(|| vm.snapshot.as_ref().map(|s| s.channel.clone()))
        .unwrap_or_else(|| taco_installer_engine::DEFAULT_CHANNEL.into());
    let mk = |name: &'static str, label: &'static str, cx: &Cx| {
        let app = *app;
        choice(cx, Id::new("channel").with(name), label, channel == name, move |cx| {
            app.with(cx, |m| {
                m.settings.channel = Some(name.to_string());
                m.save_settings();
            })
        })
    };
    let channel_row = div()
        .id(Id::new("channel-choices"))
        .row()
        .gap(GAP)
        .child(mk("stable", "Stable", cx))
        .child(mk("preview", "Preview", cx))
        .access(Access::new(Role::RadioGroup).label("Channel"));
    let channel_panel = panel(
        cx,
        Id::new("settings-channel"),
        "Channel",
        Vec::new(),
        div()
            .col()
            .gap(GAP)
            .p(12.0)
            .child(muted(cx, "Stable has the releases. Preview has the night build of the develop branch."))
            .child(channel_row),
    )
    .no_shrink();

    let proxy_state = app.proxy;
    let a = *app;
    let hooks = InputHooks {
        on_submit: Some(Rc::new(move |cx, value| {
            let value = value.trim().to_string();
            a.with(cx, |m| {
                m.settings.proxy = (!value.is_empty()).then_some(value);
                m.save_settings();
            })
        })),
        ..InputHooks::default()
    };
    let proxy_field =
        taco_ui::widgets::input(cx, ids::proxy(), "Proxy", "http://host:port, empty for none", &proxy_state, hooks);
    let proxy_panel = panel(
        cx,
        Id::new("settings-proxy"),
        "Proxy",
        Vec::new(),
        div()
            .col()
            .gap(GAP)
            .p(12.0)
            .child(muted(cx, "An HTTP proxy for the feed and the downloads. Enter saves it. Empty uses HTTPS_PROXY and HTTP_PROXY when they are set."))
            .child(proxy_field),
    )
    .no_shrink();

    let keep = vm.settings.keep_downloads;
    let a = *app;
    let downloads_panel = panel(
        cx,
        Id::new("settings-downloads"),
        "Downloads",
        Vec::new(),
        div().col().gap(GAP).p(12.0).child(toggle(
            cx,
            Id::new("keep-downloads"),
            "Keep downloaded archives",
            keep,
            move |cx, on| {
                a.with(cx, |m| {
                    m.settings.keep_downloads = on;
                    m.save_settings();
                })
            },
        )),
    )
    .no_shrink();

    let remove_settings = vm.remove_settings;
    let (a, b) = (*app, *app);
    let remove_panel = panel(
        cx,
        Id::new("settings-remove"),
        "Remove everything",
        Vec::new(),
        div()
            .col()
            .gap(GAP)
            .p(12.0)
            .child(muted(cx, "Removes all packages, their system entries and the installer. Settings and keys of the group stay unless this is ticked."))
            .child(toggle(cx, Id::new("remove-settings"), "Also remove settings and keys", remove_settings, move |cx, on| {
                a.with(cx, |m| m.remove_settings = on)
            }))
            .child(div().row().child(action(
                cx,
                Id::new("remove-all"),
                Icon::Remove,
                "Remove everything",
                "Remove everything",
                ButtonKind::Secondary,
                move |cx| {
                    b.with(cx, |m| m.confirm = Some(Confirm::RemoveAll));
                    b.go(cx, Screen::Installed);
                },
            ))),
    )
    .no_shrink();

    let about = vm.snapshot.as_ref().map(|s| {
        let installed =
            s.installer_version.clone().map_or("not installed as a package".to_string(), |v| format!("package {v}"));
        format!("Installer {}, {installed}. Install folder {}.", env!("CARGO_PKG_VERSION"), s.root.display())
    });
    let mut col = div()
        .col()
        .gap(GAP)
        .w_full()
        .child(heading(cx, "Settings"))
        .child(channel_panel)
        .child(proxy_panel)
        .child(downloads_panel)
        .child(remove_panel);
    if let Some(a) = about {
        col = col.child(muted(cx, a));
    }
    scroll_area(cx, Id::new("settings-scroll"), &app.scroll[4], 690.0, col)
        .grow(1.0)
        .access(Access::new(Role::Group).label("Settings"))
}

// ---- Android devices ----

fn android_confirm(cx: &Cx, app: &App, serial: &str, label: &str, message: &str) -> Element {
    let (yes_app, no_app) = (*app, *app);
    let (serial, label) = (serial.to_string(), label.to_string());
    notice(
        cx,
        "android-confirm",
        Icon::Warning,
        message,
        vec![
            action(
                cx,
                Id::new("android-confirm-yes"),
                Icon::Remove,
                "Uninstall and install",
                &format!("Uninstall the old app on {label} and install the new one"),
                ButtonKind::Primary,
                move |cx| {
                    let (serial, label) = (serial.clone(), label.clone());
                    yes_app.with(cx, |m| m.start_android(&serial, &label, true));
                    yes_app.go(cx, Screen::Progress);
                },
            ),
            action(
                cx,
                Id::new("android-confirm-no"),
                Icon::Back,
                "Keep the old app",
                "Keep the old app on the device",
                ButtonKind::Secondary,
                move |cx| {
                    no_app.with(cx, |m| {
                        m.confirm = None;
                        m.say("The app on the device is left as it is.");
                    })
                },
            ),
        ],
    )
}

fn recheck_button(cx: &Cx, app: &App, id: &'static str) -> Element {
    let app = *app;
    action(
        cx,
        Id::new(id),
        Icon::Update,
        "Check again",
        "Check for Android devices again",
        ButtonKind::Secondary,
        move |cx| app.with(cx, |m| m.rescan_android()),
    )
}

/// The section of the Installed screen about Android devices: adb is not bundled, so it may be missing.
fn android_items(cx: &Cx, app: &App, vm: &Vm) -> Vec<(Element, f32)> {
    let mut items: Vec<(Element, f32)> = vec![(heading(cx, "Android devices"), 28.0)];
    let Some(info) = &vm.android else {
        items.push((muted(cx, "Looking for adb and devices"), 20.0));
        return items;
    };
    if let Some(problem) = &info.problem {
        let app2 = *app;
        let get = action(
            cx,
            Id::new("android-get-adb"),
            Icon::Download,
            "Get platform-tools",
            "Open the download page of the Android platform-tools",
            ButtonKind::Primary,
            move |cx| {
                let message = match crate::open_url(taco_installer_engine::android::GET_ADB) {
                    Ok(()) => format!("Opened {}", taco_installer_engine::android::GET_ADB),
                    Err(e) => format!("{} ({e})", taco_installer_engine::android::GET_ADB),
                };
                app2.with(cx, |m| m.say(message));
            },
        );
        items.push((
            notice(
                cx,
                "android-problem",
                Icon::Warning,
                problem,
                vec![get, recheck_button(cx, app, "android-recheck")],
            ),
            110.0,
        ));
        return items;
    }
    if info.devices.is_empty() {
        items.push((
            paragraph(
                cx,
                "No device is connected. Enable USB debugging (or wireless debugging) on the tablet or phone and connect it.",
            ),
            40.0,
        ));
        items.push((div().row().child(recheck_button(cx, app, "android-recheck")), 28.0));
        return items;
    }
    let offered = match &vm.feed {
        FeedState::Ready(f) => f.package(taco_installer_engine::android::PACKAGE_ID).map(|p| p.version.clone()),
        _ => None,
    };
    for d in &info.devices {
        items.push((device_card(cx, app, d, offered.clone()), CARD_H));
    }
    items.push((div().row().child(recheck_button(cx, app, "android-recheck")), 28.0));
    items
}

fn device_card(
    cx: &Cx,
    app: &App,
    info: &taco_installer_engine::android::DeviceInfo,
    offered: Option<String>,
) -> Element {
    use taco_installer_engine::android::DeviceState;
    let d = &info.device;
    let label = d.label();
    let key = Id::new("device").with(&d.serial);
    let (status, can_install) = match &d.state {
        DeviceState::Ready => match (&info.app, &offered) {
            (Some(h), Some(o)) if h == o => (format!("Taco app {h}. Up to date."), false),
            (Some(h), Some(o)) => (format!("Taco app {h}. The feed has {o}."), true),
            (None, Some(o)) => (format!("The Taco app is not installed. The feed has {o}."), true),
            (Some(h), None) => (format!("Taco app {h}. The feed has no Android app."), false),
            (None, None) => ("The Taco app is not installed. The feed has no Android app.".to_string(), false),
        },
        DeviceState::Unauthorized => (
            "This device has not allowed this computer: accept \"Allow USB debugging\" on its screen, then check again."
                .to_string(),
            false,
        ),
        DeviceState::Offline => ("The device is offline: reconnect the cable, then check again.".to_string(), false),
        DeviceState::Other(s) => (format!("The device is in the state \"{s}\" and cannot be used."), false),
    };
    let mut buttons = div().row().gap(GAP).items_center();
    if can_install {
        let (app, serial, label2) = (*app, d.serial.clone(), label.clone());
        let verb = if info.app.is_some() { "Update" } else { "Install" };
        buttons = buttons.child(action(
            cx,
            key.with("install"),
            Icon::Download,
            verb,
            &format!("{verb} the app on {label}"),
            ButtonKind::Primary,
            move |cx| {
                let (serial, label) = (serial.clone(), label2.clone());
                app.with(cx, |m| m.start_android(&serial, &label, false));
                app.go(cx, Screen::Progress);
            },
        ));
    }
    let body = div()
        .col()
        .gap(GAP)
        .p(12.0)
        .child(plain(cx, status))
        .child(muted(cx, "After the install, open the pairing screen in the editor and scan its QR code with the app."))
        .child(buttons);
    panel(cx, key, &label, Vec::new(), body).h(CARD_H).no_shrink()
}
