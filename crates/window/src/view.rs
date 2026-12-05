//! The screens. Every function builds an element tree from a [`Vm`], a copy of the model made for the frame;
//! handlers go back to the model through the `App` handles. Widgets come from `taco-ui`, and the look is the
//! editor's (`docs/look.md` of `taco-editor`): a 40 px top bar that is also the title bar, a strip of tabs,
//! cards with 32 px headers, rows of 32 px (the controls in them are 24 px), a grid of 4 px, 1 px lines, square
//! corners except the outer ones of the window, nothing with a shadow, IBM Plex and Phosphor Thin.

use std::rc::Rc;

use taco_installer_engine::{Feed, Package, PlanItem, host_triple};
use taco_render::Color;
use taco_ui::widgets::{
    ButtonKind, InputHooks, PanelHeader, Scroll, Tab, TabsState, icon_button, panel_with, status_region, toggle,
};
use taco_ui::{Access, Button, Cx, Element, Entity, Id, PointerPhase, Role, WindowRequest, div, text};

use crate::assets::{Caption, Icon, caption_glyph, icon, mark};
use crate::model::{App, Confirm, Ending, FeedState, PlanState, Screen, Step, Vm, available, size_text};
use taco_installer_engine::job::Job;

/// The grid of the editor: window padding, gap between cards, a step of spacing.
const GAP: f32 = 4.0;
/// Padding inside a card body.
const PAD: f32 = 12.0;
/// The size of an icon in a button or before a title.
const SMALL: f32 = 12.0;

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

/// Height of a row of a list: the 24 px controls in it have 4 px above and below.
fn row_height(cx: &Cx) -> f32 {
    cx.theme.row_height() + 8.0
}

/// A button 24 px high with a 12 px icon before its label (a square icon button when `label` is empty).
/// `access` is the name a screen reader says, which names the row the button belongs to when the visible label
/// alone would be ambiguous. Only the primary action of a screen is `Primary`, the one drawn in the accent colour.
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
    // As the editor's `button`: a 1 px frame in the ink, the primary one in the action colour with a semibold label.
    let (fg, bg, border, hover) = match kind {
        ButtonKind::Primary => (t.on_accent, Some(t.accent), Some(t.text), t.accent_hover),
        ButtonKind::Secondary => (t.text, None, Some(t.text), t.hover),
        ButtonKind::Ghost => (t.text, None, None, t.hover),
    };
    let weight = if kind == ButtonKind::Primary { 600 } else { 400 };
    let press: Rc<dyn Fn(&mut Cx)> = Rc::new(on_press);
    let click = press.clone();
    let mut e = div()
        .id(id)
        .focusable()
        .key_context("Button")
        .row()
        .items_center()
        .justify_center()
        .gap(6.0)
        .h(t.control_height())
        .no_shrink()
        .hover_bg(hover)
        .focus_ring(t.focus)
        .child(icon(glyph, fg, if label.is_empty() { 16.0 } else { SMALL }))
        .on_click(move |cx, _| click(cx))
        .on_action("button::press", move |cx| press(cx))
        .access(Access::new(Role::Button).label(access));
    e = if label.is_empty() {
        e.w(t.control_height())
    } else {
        e.px(8.0).child(text(label, t.ui_text().weight(weight), fg))
    };
    if let Some(bg) = bg {
        e = e.bg(bg);
    }
    if let Some(b) = border {
        e = e.border(b);
    }
    e
}

/// One of a set of exclusive choices (the channel), drawn as the editor draws an option of a segmented control: the
/// chosen one has the selected fill, a frame in the cue colour and a semibold label.
fn choice(cx: &Cx, id: Id, label: &str, selected: bool, on_press: impl Fn(&mut Cx) + 'static) -> Element {
    let t = &cx.theme;
    let press: Rc<dyn Fn(&mut Cx)> = Rc::new(on_press);
    let click = press.clone();
    let style = if selected { t.ui_text().weight(600) } else { t.ui_text() };
    div()
        .id(id)
        .focusable()
        .key_context("Button")
        .row()
        .items_center()
        .justify_center()
        .h(t.control_height())
        .px(12.0)
        .no_shrink()
        .bg(if selected { t.selection } else { Color::TRANSPARENT })
        .border(if selected { t.cue } else { t.line_strong })
        .hover_bg(if selected { t.selection } else { t.hover })
        .focus_ring(t.focus)
        .child(text(label, style, t.text))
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

/// A card: a 32 px header with a 12 px icon, the title, a counter and `actions`, and a body. The card is a region
/// named by its title. Cards sit 4 px apart on the page.
fn card(
    cx: &Cx,
    id: &str,
    glyph: Icon,
    title: &str,
    counter: Option<String>,
    actions: Vec<Element>,
    body: Element,
) -> Element {
    let t = &cx.theme;
    let mut header = PanelHeader::new(title).icon(icon(glyph, t.text, SMALL)).actions(actions);
    if let Some(c) = counter {
        header = header.counter(c);
    }
    panel_with(cx, Id::new(id), header, body)
}

/// A line that says something happened or needs a decision, with the buttons for it: a card with the frame of a
/// menu. A warning has the icon and says so in words; the colour is never the only sign.
fn notice(cx: &Cx, id: &str, glyph: Icon, message: &str, buttons: Vec<Element>) -> Element {
    let t = &cx.theme;
    div()
        .id(Id::new(id))
        .row()
        .items_center()
        .gap(8.0)
        .px(PAD)
        .py(8.0)
        .no_shrink()
        .bg(t.raised)
        .border(t.line_strong)
        .child(icon(glyph, t.note, 16.0))
        .child(text(message, t.ui_text(), t.text).wrapped().grow(1.0))
        .children(buttons)
        .access(Access::new(Role::Group).label(message))
}

/// A bar for the bytes of a package: a 1 px frame, a fill in the cue colour. The step is also said in words next to it.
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
        .child(div().grow(filled).bg(t.cue))
        .child(div().grow((1.0 - fraction as f32).max(0.0001)))
        .access(Access::new(Role::ProgressIndicator).label(label).numeric(fraction * 100.0, 0.0, 100.0))
}

/// A cell of a row: a fixed width, text that is cut at the edge, not wrapped.
fn cell(width: f32, child: Element) -> Element {
    div().row().items_center().w(width).no_shrink().clip().child(child)
}

/// The names of the columns above a list, in the muted mono capitals of a header. `None` is the column that
/// takes the room that is left.
fn column_heads(cx: &Cx, cells: &[(&str, Option<f32>)]) -> Element {
    let t = &cx.theme;
    let mut row = div().row().items_center().gap(12.0).h(t.row_height()).px(PAD + 8.0).no_shrink();
    for (name, width) in cells {
        let label = text(name.to_uppercase(), t.label_text(), t.text_muted);
        row = row.child(match width {
            Some(w) => cell(*w, label),
            None => div().row().items_center().grow(1.0).clip().child(label),
        });
    }
    div().col().no_shrink().child(row).child(div().h(1.0).bg(t.line).no_shrink())
}

/// A row of a list: inset 12 px from the frame like the highlight of a tree row, hover fill, 32 px high. The row
/// is one group for a screen reader, named by `label`, which says what its cells say.
fn list_row(cx: &Cx, id: Id, label: String, cells: Vec<Element>) -> Element {
    list_row_h(cx, id, label, cells, row_height(cx))
}

/// [`list_row`] of another height, for a row whose text takes two lines. No label makes a row that is not a group.
fn list_row_h(cx: &Cx, id: Id, label: String, cells: Vec<Element>, height: f32) -> Element {
    let t = &cx.theme;
    let mut row =
        div().id(id).row().items_center().gap(12.0).h(height).px(8.0).grow(1.0).hover_bg(t.hover).children(cells);
    if !label.is_empty() {
        row = row.access(Access::new(Role::Group).label(label));
    }
    div().row().px(PAD).no_shrink().child(row)
}

/// The rows of a list as the body of a card, scrolling when they do not fit.
fn list_body(cx: &Cx, id: &str, state: &Entity<Scroll>, rows: Vec<Element>, row_h: f32) -> Element {
    let content = rows.len() as f32 * row_h + GAP * 2.0;
    scroll_area(cx, Id::new(id), state, content, div().col().w_full().pt(GAP).children(rows)).grow(1.0)
}

/// A part of the top bar that moves the window when pressed and maximizes it on a double click, in a window
/// without a system title bar.
fn drag_region(name: &str, child: Element) -> Element {
    div().id(Id::new("top-drag").with(name)).row().items_center().child(child).on_pointer(|cx, p| {
        if p.phase == PointerPhase::Down && p.button == Button::Primary && cx.chrome().client_decorations {
            cx.request_window(if p.clicks == 2 { WindowRequest::ToggleMaximize } else { WindowRequest::Drag });
        }
    })
}

/// A button of the window frame: 46 by 38 px, as in Windows, the close button red under the pointer (a pale red in a
/// light theme, so the ink stays readable). The glyph is the cross, so the meaning is not the colour.
fn window_button(cx: &Cx, name: &str, label: &str, kind: Caption, request: WindowRequest) -> Element {
    let t = &cx.theme;
    let hover = match (kind == Caption::Close, t.dark) {
        (true, true) => Color::hex(0xc42b1c),
        (true, false) => Color::hex(0xf0b4ae),
        (false, _) => t.hover,
    };
    div()
        .id(Id::new("window").with(name))
        .focusable()
        .key_context("Button")
        .row()
        .items_center()
        .justify_center()
        .size(46.0, 38.0)
        .no_shrink()
        .hover_bg(hover)
        .focus_ring(t.focus)
        .child(caption_glyph(kind, t.text))
        .on_click(move |cx, _| cx.request_window(request))
        .on_action("button::press", move |cx| cx.request_window(request))
        .access(Access::new(Role::Button).label(label))
}

/// A strip of tabs with its content, like the `tabs` widget of `taco-ui` but with a name for the strip: that widget
/// calls its strip "Open files", which is the editor's. The strip is one focus stop; Left, Right, Home and End
/// move between tabs (the bindings of the `TabList` key context). The open tab has the colour of the sheet under it
/// and the ink, the others the muted ink; there is no line or frame on a tab and no outline on the strip, as in the
/// editor. `framed` makes the strip a card of its own (a 1 px frame, 4 px above the content).
fn tab_strip(
    cx: &Cx,
    id: Id,
    state: &Entity<TabsState>,
    items: &[Tab],
    label: &str,
    framed: bool,
    content: Element,
) -> Element {
    let t = &cx.theme;
    let active_id = cx.read(state, |s| s.active.clone());
    let active = items.iter().position(|i| i.id == active_id).unwrap_or(0);
    let ids: Rc<Vec<String>> = Rc::new(items.iter().map(|i| i.id.clone()).collect());
    let strip_id = id.with("strip");
    let mut tabs = div().row().h(t.bar_height()).no_shrink().bg(t.tabs).clip();
    for (i, tab) in items.iter().enumerate() {
        let is_active = i == active;
        let (st, ids_click) = (*state, ids.clone());
        tabs = tabs.child(
            div()
                .id(strip_id.with(&tab.id))
                .row()
                .items_center()
                .px(16.0)
                .h(t.bar_height())
                .no_shrink()
                .bg(if is_active { t.tab_active } else { Color::TRANSPARENT })
                .hover_bg(if is_active { t.tab_active } else { t.raised_hover })
                .child(text(&tab.label, t.ui_text(), if is_active { t.text } else { t.text_muted }))
                .on_click(move |cx, _| cx.update(&st, |s, _| s.active = ids_click[i].clone()))
                .access(Access::new(Role::Tab).label(&tab.label).selected(is_active).position(i + 1, items.len())),
        );
    }
    let go = |state: Entity<TabsState>, ids: Rc<Vec<String>>, pick: fn(usize, usize) -> usize| {
        move |cx: &mut Cx| {
            cx.update(&state, |s, _| {
                let at = ids.iter().position(|i| *i == s.active).unwrap_or(0);
                s.active = ids[pick(at, ids.len())].clone();
            })
        }
    };
    let mut strip = div()
        .id(strip_id)
        .focusable()
        .key_context("TabList")
        .focus_ring(Color::TRANSPARENT)
        .col()
        .child(tabs)
        .on_action("tabs::prev", go(*state, ids.clone(), |at, _| at.saturating_sub(1)))
        .on_action("tabs::next", go(*state, ids.clone(), |at, n| (at + 1).min(n - 1)))
        .on_action("tabs::first", go(*state, ids.clone(), |_, _| 0))
        .on_action("tabs::last", go(*state, ids.clone(), |_, n| n - 1))
        .no_shrink()
        .access(Access::new(Role::TabList).label(label).active_descendant(strip_id.with(&items[active].id)));
    if framed {
        strip = strip.border(t.line).clip();
    }
    let panel = div()
        .id(id.with("panel"))
        .col()
        .grow(1.0)
        .child(content.grow(1.0))
        .access(Access::new(Role::TabPanel).label(&items[active].label));
    div().id(id).col().gap(if framed { GAP } else { 0.0 }).child(strip).child(panel)
}

// ---- the window ----

pub fn view(cx: &mut Cx, app: &App) -> Element {
    let screen = app.screen(cx);
    let vm = cx.read(&app.model, |m| m.vm(screen));
    let t = cx.theme.clone();
    let chrome = cx.chrome();

    let content = match screen {
        Screen::Installed => installed(cx, app, &vm),
        Screen::Available => available_screen(cx, app, &vm),
        Screen::Modify => modify(cx, app, &vm),
        Screen::Progress => progress(cx, app, &vm),
        Screen::Settings => settings(cx, app, &vm),
    };
    let items: Vec<Tab> = Screen::ALL.iter().map(|s| Tab::new(s.id(), s.title())).collect();
    let body = tab_strip(cx, ids::tabs(), &app.tabs, &items, "Screens", true, content);
    let top = top_bar(cx, app, &vm);

    // 4 px of padding around the cards and 4 px between them. On Windows the system draws the 1 px border of a
    // frameless window; elsewhere a line in the outer px of the padding does, and goes away when maximized.
    let frame = div()
        .id(ids::root())
        .key_context("App")
        .col()
        .bg(t.canvas)
        .child(div().col().gap(GAP).p(GAP).grow(1.0).child(top).child(body.grow(1.0)));
    let own_border = cfg!(not(windows)) && chrome.client_decorations && !chrome.maximized;
    if own_border { frame.border(t.line_strong) } else { frame }
        .access(Access::new(Role::Group).label("Taco Installer"))
}

/// The top bar, 40 px: the mark of the installer, its name, the feed it reads (muted), what happens (the status
/// line, a polite live region) and the Refresh button; on Windows the window buttons at the right end. It is the
/// title bar of a window without a system frame: pressing the free space moves the window.
fn top_bar(cx: &Cx, app: &App, vm: &Vm) -> Element {
    let t = &cx.theme;
    let chrome = cx.chrome();
    let feed_note = match &vm.feed {
        FeedState::Loading => "Reading the feed".to_string(),
        FeedState::Ready(f) => format!("Feed of {}, published {}", f.channel, f.published),
        FeedState::Failed(_) => "No feed".to_string(),
    };
    let mark = mark().access(Access::new(Role::Image).label("Taco Installer"));
    let title = text("Taco Installer", t.ui_text().weight(600), t.text)
        .access(Access::new(Role::Heading).label("Taco Installer").level(1));
    let note = text(&feed_note, t.small_mono(), t.text_muted).access(Access::new(Role::Label).label(feed_note.clone()));
    let start = div()
        .row()
        .items_center()
        .gap(12.0)
        .child(drag_region("mark", mark))
        .child(drag_region("title", title))
        .child(div().row().items_center().clip().child(note));

    let mut left = Vec::new();
    if let Some(s) = &vm.snapshot {
        left.push(format!("Channel {}", s.channel));
        left.push(s.root.display().to_string());
    }
    let messages: Vec<String> = vm.message.iter().cloned().collect();
    let right = vec![format!("Installer {}", env!("CARGO_PKG_VERSION")), t.name.to_string()];
    let status = status_region(cx, Id::new("status"), &left, &messages, &right);

    let refresh = {
        let app = *app;
        icon_button(
            cx,
            Id::new("refresh"),
            "Refresh the feed",
            t.control_height(),
            None,
            icon(Icon::Refresh, t.text, 16.0),
            move |cx| app.with(cx, |m| m.refresh()),
        )
    };
    let radius = chrome.outer_radius();
    let mut bar = div()
        .id(Id::new("top-bar"))
        .row()
        .items_center()
        .gap(12.0)
        .h(40.0)
        .p(1.0)
        .pl(10.0)
        .pr(if chrome.client_decorations { 1.0 } else { 8.0 })
        .no_shrink()
        .bg(t.paper)
        .border(t.line)
        .rounded([radius, radius, 0.0, 0.0], t.canvas)
        .child(start)
        .child(drag_region("space", div().grow(1.0).h_full()).grow(1.0).h(38.0))
        .child(status)
        .child(refresh);
    if chrome.client_decorations {
        let (label, kind) =
            if chrome.maximized { ("Restore", Caption::Restore) } else { ("Maximize", Caption::Maximize) };
        bar = bar.child(div().w(8.0).no_shrink()).child(
            div()
                .row()
                .no_shrink()
                .child(window_button(cx, "minimize", "Minimize", Caption::Minimize, WindowRequest::Minimize))
                .child(window_button(cx, "maximize", label, kind, WindowRequest::ToggleMaximize))
                .child(window_button(cx, "close", "Close", Caption::Close, WindowRequest::Close)),
        );
    }
    bar.access(Access::new(Role::Toolbar).label("Application bar"))
}

// ---- Installed ----

/// Widths of the columns of the Installed and Available lists.
const NAME_W: f32 = 190.0;
const VERSION_W: f32 = 110.0;
const SIZE_W: f32 = 80.0;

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

/// The question the Installed screen asks before it removes something.
fn confirm_notice(cx: &Cx, app: &App, vm: &Vm, confirm: &Confirm) -> Element {
    if let Confirm::AndroidReplace { serial, label, message } = confirm {
        return android_confirm(cx, app, serial, label, message);
    }
    let app2 = *app;
    let (message, job): (String, Job) = match confirm {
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
    )
}

fn installed(cx: &mut Cx, app: &App, vm: &Vm) -> Element {
    let mut col = div().col().gap(GAP).grow(1.0);
    if let Some(n) = feed_problem(cx, app, vm) {
        col = col.child(n);
    }
    if let Some(c) = &vm.confirm {
        col = col.child(confirm_notice(cx, app, vm, c));
    }
    match &vm.snapshot {
        None => {
            let body = div().col().p(PAD).child(muted(cx, "Reading what is installed"));
            col = col.child(card(cx, "installed", Icon::Package, "Installed", None, Vec::new(), body).grow(1.0));
        }
        Some(s) if s.installed.is_empty() => {
            let app2 = *app;
            let body = div()
                .col()
                .gap(8.0)
                .p(PAD)
                .child(paragraph(
                    cx,
                    "Nothing is installed in this folder yet. The Available screen lists what can be installed.",
                ))
                .child(div().row().child(action(
                    cx,
                    Id::new("browse-available"),
                    Icon::Download,
                    "Show available",
                    "Show available products",
                    ButtonKind::Primary,
                    move |cx| app2.go(cx, Screen::Available),
                )));
            col = col.child(card(cx, "installed", Icon::Package, "Installed", None, Vec::new(), body).grow(1.0));
        }
        Some(s) => {
            if !s.running_editor.is_empty() {
                let pids: Vec<String> = s.running_editor.iter().map(u32::to_string).collect();
                col = col.child(notice(
                    cx,
                    "editor-running",
                    Icon::Warning,
                    &format!(
                        "Taco is running (pid {}). Updates of the editor wait until it is closed.",
                        pids.join(", ")
                    ),
                    vec![],
                ));
            }
            let mut rows: Vec<&crate::worker::Row> = s.installed.iter().collect();
            rows.sort_by_key(|r| (r.id != "taco-editor", r.id != "taco-node", r.id.clone()));
            let updates: Vec<Option<String>> = rows
                .iter()
                .map(|r| match &vm.feed {
                    FeedState::Ready(f) => newer_version(f, &r.id, &r.version),
                    _ => None,
                })
                .collect();
            let n_updates = updates.iter().flatten().count();
            let mut list: Vec<Element> = Vec::new();
            for (r, update) in rows.iter().zip(updates) {
                let feed_notes = match &vm.feed {
                    FeedState::Ready(f) => f.package(&r.id).and_then(|p| p.notes.clone()),
                    _ => None,
                };
                // The notes of the new version when there is one to install, else those of the installed version.
                let notes =
                    if update.is_some() { feed_notes.or(r.notes.clone()) } else { r.notes.clone().or(feed_notes) };
                // One update is the action of the screen; with several, "Update all" is, and the rows' buttons are quiet.
                let kind = if n_updates == 1 { ButtonKind::Primary } else { ButtonKind::Secondary };
                list.push(product_row(cx, app, r, update, notes, kind));
            }
            let mut actions = Vec::new();
            if n_updates > 1 {
                let app2 = *app;
                actions.push(action(
                    cx,
                    Id::new("update-all"),
                    Icon::Update,
                    "Update all",
                    "Update all",
                    ButtonKind::Primary,
                    move |cx| {
                        app2.with(cx, |m| m.start(Job::Update { only: None }, None));
                        app2.go(cx, Screen::Progress);
                    },
                ));
            }
            let counter = match rows.len() {
                1 => "1 product".to_string(),
                n => format!("{n} products"),
            };
            let row_h = row_height(cx);
            let heads = column_heads(
                cx,
                &[("Name", Some(NAME_W)), ("Version", Some(VERSION_W)), ("On disk", Some(SIZE_W)), ("State", None)],
            );
            let body = div().col().child(heads).child(list_body(cx, "installed-scroll", &app.scroll[0], list, row_h));
            col = col.child(card(cx, "installed", Icon::Package, "Installed", Some(counter), actions, body).grow(1.0));
        }
    }
    col.child(android_card(cx, app, vm)).access(Access::new(Role::Group).label("Installed products"))
}

fn product_row(
    cx: &Cx,
    app: &App,
    r: &crate::worker::Row,
    update: Option<String>,
    notes: Option<String>,
    update_kind: ButtonKind,
) -> Element {
    let t = &cx.theme;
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
    let label = format!("{title}: {version}. {status}. {detail}");

    let shown_version = match &r.previous {
        Some(p) => format!("{}  (was {p})", r.version),
        None => r.version.clone(),
    };
    let state = match &update {
        Some(_) => div().row().items_center().gap(6.0).child(icon(Icon::Update, t.text, SMALL)).child(text(
            &status,
            t.ui_text().weight(600),
            t.text,
        )),
        None => div().row().items_center().gap(6.0).child(icon(Icon::Ok, t.text_muted, SMALL)).child(text(
            &status,
            t.ui_text(),
            t.text_muted,
        )),
    };

    let mut buttons = div().row().gap(GAP).items_center().no_shrink();
    if let Some(u) = &update {
        let (app, id) = (*app, id.clone());
        buttons = buttons.child(action(
            cx,
            key.with("update"),
            Icon::Update,
            "Update",
            &format!("Update {title} to {u}"),
            update_kind,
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
            ButtonKind::Ghost,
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
            ButtonKind::Ghost,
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
            ButtonKind::Ghost,
            move |cx| {
                let c = Confirm::Remove { id: id.clone(), title: title.clone() };
                app.with(cx, |m| m.confirm = Some(c));
            },
        ));
    }
    if notes.is_none() {
        buttons = buttons.child(div().w(t.control_height()).no_shrink());
    }
    if let Some(url) = notes {
        let app = *app;
        buttons = buttons.child(action(
            cx,
            key.with("notes"),
            Icon::Notes,
            "",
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
    let cells = vec![
        cell(NAME_W, text(&title, t.ui_text(), t.text)),
        cell(VERSION_W, text(&shown_version, t.small_mono(), t.text)),
        cell(SIZE_W, text(size_text(r.size), t.small_mono(), t.text_muted)),
        div().row().items_center().grow(1.0).clip().child(state),
        buttons,
    ];
    list_row(cx, key, label, cells)
}

// ---- Available ----

fn package_row(cx: &Cx, app: &App, p: &Package) -> Element {
    let t = &cx.theme;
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
        ButtonKind::Secondary,
        move |cx| {
            let id = id.clone();
            app.with(cx, |m| m.open_modify(Some(&id)));
            app.go(cx, Screen::Modify);
        },
    );
    let label = match &needs {
        Some(n) => format!("{title}. {facts}. {n}"),
        None => format!("{title}. {facts}"),
    };
    let cells = vec![
        cell(NAME_W, text(&title, t.ui_text(), t.text)),
        cell(VERSION_W, text(&p.version, t.small_mono(), t.text)),
        cell(SIZE_W, text(size_text(size), t.small_mono(), t.text_muted)),
        cell(70.0, text(&p.license, t.small_mono(), t.text_muted)),
        div().row().items_center().grow(1.0).clip().child(text(needs.unwrap_or_default(), t.ui_text(), t.text_muted)),
        install,
    ];
    list_row(cx, key, label, cells)
}

fn available_screen(cx: &mut Cx, app: &App, vm: &Vm) -> Element {
    let mut col = div().col().gap(GAP).grow(1.0);
    match &vm.feed {
        FeedState::Loading => {
            let body = div().col().p(PAD).child(muted(cx, "Reading the feed"));
            col = col.child(card(cx, "available", Icon::Download, "Available", None, Vec::new(), body).grow(1.0));
        }
        FeedState::Failed(_) => {
            if let Some(n) = feed_problem(cx, app, vm) {
                col = col.child(n);
            }
            col = col.child(card(cx, "available", Icon::Download, "Available", None, Vec::new(), div()).grow(1.0));
        }
        FeedState::Ready(feed) => {
            let have = vm.snapshot.as_ref().map(|s| s.installed.clone()).unwrap_or_default();
            let list = available(feed, &have);
            let counter = match list.len() {
                1 => "1 product".to_string(),
                n => format!("{n} products"),
            };
            let body = if list.is_empty() {
                div().col().p(PAD).child(paragraph(cx, "Everything the feed offers for this platform is installed."))
            } else {
                let rows: Vec<Element> = list.iter().map(|p| package_row(cx, app, p)).collect();
                let row_h = row_height(cx);
                let heads = column_heads(
                    cx,
                    &[
                        ("Name", Some(NAME_W)),
                        ("Version", Some(VERSION_W)),
                        ("Download", Some(SIZE_W)),
                        ("Licence", Some(70.0)),
                        ("Needs", None),
                    ],
                );
                div().col().child(heads).child(list_body(cx, "available-scroll", &app.scroll[1], rows, row_h))
            };
            col = col
                .child(card(cx, "available", Icon::Download, "Available", Some(counter), Vec::new(), body).grow(1.0));
        }
    }
    col.access(Access::new(Role::Group).label("Available products"))
}

// ---- Modify ----

fn switch_row(cx: &Cx, id: Id, switch: Element, facts: String) -> Element {
    let t = &cx.theme;
    let facts = text(&facts, t.small_mono(), t.text_muted).access(Access::new(Role::Label).label(facts.clone()));
    list_row(cx, id, String::new(), vec![switch.grow(1.0), div().no_shrink().child(facts)])
}

fn workload_rows(cx: &Cx, app: &App, vm: &Vm, feed: &Feed) -> Vec<Element> {
    let mut rows = Vec::new();
    for w in &feed.workloads {
        let whole = !w.packages.is_empty() && w.packages.iter().all(|p| vm.selected.contains(p));
        let title = if w.title.is_empty() { w.id.clone() } else { w.title.clone() };
        let (app, id) = (*app, w.id.clone());
        let sw = toggle(cx, Id::new("workload").with(&w.id), &title, whole, move |cx, on| {
            let id = id.clone();
            app.with(cx, |m| m.toggle_workload(&id, on));
        });
        rows.push(switch_row(
            cx,
            Id::new("workload-row").with(&w.id),
            sw,
            format!("Packages: {}", w.packages.join(", ")),
        ));
    }
    rows
}

fn component_rows(cx: &Cx, app: &App, vm: &Vm, feed: &Feed) -> Vec<Element> {
    let mut rows = Vec::new();
    for p in &feed.packages {
        let Some(target) = p.targets.get(host_triple()) else { continue };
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
        rows.push(switch_row(cx, Id::new("component-row").with(&p.id), sw, facts));
    }
    rows
}

fn modify(cx: &mut Cx, app: &App, vm: &Vm) -> Element {
    let t = cx.theme.clone();
    let FeedState::Ready(feed) = &vm.feed else {
        let mut col = div().col().gap(GAP).grow(1.0);
        match &vm.feed {
            FeedState::Failed(_) => {
                if let Some(n) = feed_problem(cx, app, vm) {
                    col = col.child(n);
                }
            }
            _ => {
                let body = div().col().p(PAD).child(muted(cx, "Reading the feed"));
                col = col.child(card(cx, "modify", Icon::Modify, "Modify", None, Vec::new(), body));
            }
        }
        return col;
    };
    let which = cx.read(&app.modify_tabs, |t| t.active.clone());
    let rows = if which == "components" { component_rows(cx, app, vm, feed) } else { workload_rows(cx, app, vm, feed) };
    let row_h = row_height(cx);
    let list = list_body(cx, "modify-scroll", &app.scroll[2], rows, row_h);
    let tab_items = [Tab::new("workloads", "Workloads"), Tab::new("components", "Individual components")];
    let tabs = tab_strip(cx, ids::modify_tabs(), &app.modify_tabs, &tab_items, "Kinds of change", false, list);
    // The strip belongs to the card, as the tabs of the editor belong to the editor's card.
    let choices = div()
        .id(Id::new("modify"))
        .col()
        .bg(t.paper)
        .border(t.line)
        .clip()
        .grow(1.0)
        .child(tabs.grow(1.0))
        .access(Access::new(Role::Region).label("Modify"));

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

    // A field with its label at the left, the labels in a column of one width.
    let field_row = |label_cell: Element, field: Element| {
        div().row().items_center().gap(PAD).child(div().w(250.0).no_shrink().child(label_cell)).child(field.grow(1.0))
    };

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
            let name = plain(cx, label);
            let input = taco_ui::widgets::input(cx, Id::new(id), label, placeholder, state, InputHooks::default());
            field_row(name, input)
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
        taco_fields.push(
            paragraph_muted(
                cx,
                format!(
                    "The address, model and context size are written as options of [agents.kinds.taco] in machine.toml in {} and {}. A key is stored only in the env table of that entry, as plain text, and it is shown as typed here. The anthropic provider needs no address or model.",
                    config.join("node").display(),
                    config.display()
                ),
            ),
        );
    }

    let nothing_installed = vm.snapshot.as_ref().is_none_or(|s| s.installed.is_empty());
    let location = if nothing_installed {
        let state = app.root;
        let name = plain(cx, "Install location");
        let input = taco_ui::widgets::input(
            cx,
            ids::root_dir(),
            "Install location",
            "Default location",
            &state,
            InputHooks::default(),
        );
        field_row(name, input)
    } else {
        let root = vm.snapshot.as_ref().map(|s| s.root.display().to_string()).unwrap_or_default();
        div()
            .row()
            .gap(PAD)
            .child(div().w(250.0).no_shrink().child(plain(cx, "Install location")))
            .child(muted(cx, root))
    };

    let can_apply = has_changes(vm);
    let apply_label = if nothing_installed { "Install" } else { "Apply changes" };
    let (a, b) = (*app, *app);
    let mut buttons = div().row().gap(8.0).items_center().child(action(
        cx,
        Id::new("apply"),
        Icon::Download,
        apply_label,
        apply_label,
        if can_apply { ButtonKind::Primary } else { ButtonKind::Secondary },
        move |cx| {
            let root = a.typed_root(cx);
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

    let body = div()
        .col()
        .gap(GAP)
        .p(PAD)
        .children(lines)
        .children(taco_fields)
        .child(location)
        .child(buttons.mt(8.0))
        .access(Access::new(Role::Group).label("What this change does"));
    let summary = card(cx, "modify-summary", Icon::Download, "This change", None, Vec::new(), body).no_shrink();
    div().col().gap(GAP).grow(1.0).child(choices).child(summary)
}

fn paragraph_muted(cx: &Cx, s: impl AsRef<str>) -> Element {
    let t = &cx.theme;
    text(s.as_ref(), t.ui_text(), t.text_muted).wrapped().access(Access::new(Role::Paragraph).label(s.as_ref()))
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
    let title = if p.title.is_empty() { "Progress".to_string() } else { p.title.clone() };
    let mut rows: Vec<Element> = Vec::new();
    for (i, r) in p.rows.iter().enumerate() {
        let label = if r.version.is_empty() { r.id.clone() } else { format!("{} {}", r.id, r.version) };
        let (done, total) = match &r.step {
            Step::Downloading { done, total } => (*done, *total),
            Step::Waiting => (0, 1),
            Step::Unpacking | Step::Done(_) => (1, 1),
        };
        let cells = vec![
            cell(220.0, text(&label, t.ui_text(), t.text)),
            bar(cx, Id::new("progress-bar").with(i), &format!("{label} progress"), done, total),
            div().row().items_center().grow(1.0).clip().child(text(step_text(&r.step), t.small_mono(), t.text_muted)),
        ];
        rows.push(list_row(cx, Id::new("progress-row").with(i), format!("{label}: {}", step_text(&r.step)), cells));
    }
    let mut actions = Vec::new();
    if p.running {
        let app = *app;
        actions.push(action(
            cx,
            Id::new("cancel-job"),
            Icon::Stop,
            "Cancel",
            "Cancel the operation",
            ButtonKind::Secondary,
            move |cx| app.with(cx, |m| m.cancel()),
        ));
    }
    let body = if p.title.is_empty() && p.rows.is_empty() {
        div().col().p(PAD).child(muted(cx, "No operation has run in this window yet."))
    } else {
        let row_h = row_height(cx);
        list_body(cx, "progress-scroll", &app.scroll[3], rows, row_h)
    };
    let counter = (!p.rows.is_empty()).then(|| match p.rows.len() {
        1 => "1 package".to_string(),
        n => format!("{n} packages"),
    });
    let mut col = div().col().gap(GAP).grow(1.0);
    col = col.child(card(cx, "progress", Icon::Tasks, &title, counter, actions, body).grow(1.0));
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
    }
    col.access(Access::new(Role::Group).label("Operation progress"))
}

// ---- Settings ----

/// A settings card of a fixed height (`height` of the body): a header, a line of explanation and a control.
fn settings_card(cx: &Cx, id: &str, title: &str, body: Element, height: f32) -> Element {
    card(cx, id, Icon::Settings, title, None, Vec::new(), body.p(PAD))
        .h(height + cx.theme.bar_height() + 1.0)
        .no_shrink()
}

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
    let channel_card = settings_card(
        cx,
        "settings-channel",
        "Channel",
        div()
            .col()
            .gap(8.0)
            .child(muted(cx, "Stable has the releases. Preview has the night build of the develop branch."))
            .child(channel_row),
        PAD * 2.0 + 16.0 + 8.0 + 24.0,
    );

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
    let proxy_card = settings_card(
        cx,
        "settings-proxy",
        "Proxy",
        div()
            .col()
            .gap(8.0)
            .child(muted(cx, "An HTTP proxy for the feed and the downloads. Enter saves it. Empty uses HTTPS_PROXY and HTTP_PROXY when they are set."))
            .child(proxy_field),
        PAD * 2.0 + 16.0 + 8.0 + 24.0,
    );

    let keep = vm.settings.keep_downloads;
    let a = *app;
    let downloads_card = settings_card(
        cx,
        "settings-downloads",
        "Downloads",
        div().col().child(toggle(cx, Id::new("keep-downloads"), "Keep downloaded archives", keep, move |cx, on| {
            a.with(cx, |m| {
                m.settings.keep_downloads = on;
                m.save_settings();
            })
        })),
        PAD * 2.0 + 24.0,
    );

    let remove_settings = vm.remove_settings;
    let (a, b) = (*app, *app);
    let remove_card = settings_card(
        cx,
        "settings-remove",
        "Remove everything",
        div()
            .col()
            .gap(8.0)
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
        PAD * 2.0 + 16.0 + 8.0 + 24.0 + 8.0 + 24.0,
    );

    let about = vm.snapshot.as_ref().map(|s| {
        let installed =
            s.installer_version.clone().map_or("not installed as a package".to_string(), |v| format!("package {v}"));
        format!("Installer {}, {installed}. Install folder {}.", env!("CARGO_PKG_VERSION"), s.root.display())
    });
    let mut col =
        div().col().gap(GAP).w_full().child(channel_card).child(proxy_card).child(downloads_card).child(remove_card);
    let mut height = 4.0 * GAP;
    height += (PAD * 2.0 + 16.0 + 8.0 + 24.0) * 2.0 + (PAD * 2.0 + 24.0) + (PAD * 2.0 + 16.0 + 8.0 + 24.0 + 8.0 + 24.0);
    height += 4.0 * (cx.theme.bar_height() + 1.0);
    if let Some(a) = about {
        col = col.child(div().px(PAD).py(8.0).no_shrink().child(muted(cx, a)));
        height += 32.0 + GAP;
    }
    scroll_area(cx, Id::new("settings-scroll"), &app.scroll[4], height, col)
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
        ButtonKind::Ghost,
        move |cx| app.with(cx, |m| m.rescan_android()),
    )
}

/// The card of the Installed screen about Android devices: adb is not bundled, so it may be missing.
fn android_card(cx: &Cx, app: &App, vm: &Vm) -> Element {
    let t = &cx.theme;
    let head = t.bar_height() + 1.0;
    let Some(info) = &vm.android else {
        let body = div().col().p(PAD).child(muted(cx, "Looking for adb and devices"));
        return card(cx, "android", Icon::Tablet, "Android devices", None, Vec::new(), body)
            .h(head + PAD * 2.0 + 16.0)
            .no_shrink();
    };
    let recheck = recheck_button(cx, app, "android-recheck");
    if let Some(problem) = &info.problem {
        let app2 = *app;
        let get = action(
            cx,
            Id::new("android-get-adb"),
            Icon::Download,
            "Get platform-tools",
            "Open the download page of the Android platform-tools",
            ButtonKind::Secondary,
            move |cx| {
                let message = match crate::open_url(taco_installer_engine::android::GET_ADB) {
                    Ok(()) => format!("Opened {}", taco_installer_engine::android::GET_ADB),
                    Err(e) => format!("{} ({e})", taco_installer_engine::android::GET_ADB),
                };
                app2.with(cx, |m| m.say(message));
            },
        );
        let body = div().col().gap(8.0).p(PAD).child(paragraph(cx, problem)).child(div().row().child(get));
        return card(cx, "android", Icon::Tablet, "Android devices", None, vec![recheck], body)
            .h(head + PAD * 2.0 + 16.0 * (problem.len() / 120 + 1) as f32 + 8.0 + 24.0)
            .no_shrink();
    }
    if info.devices.is_empty() {
        let body = div().col().p(PAD).child(paragraph(
            cx,
            "No device is connected. Enable USB debugging (or wireless debugging) on the tablet or phone and connect it.",
        ));
        return card(cx, "android", Icon::Tablet, "Android devices", None, vec![recheck], body)
            .h(head + PAD * 2.0 + 32.0)
            .no_shrink();
    }
    let offered = match &vm.feed {
        FeedState::Ready(f) => f.package(taco_installer_engine::android::PACKAGE_ID).map(|p| p.version.clone()),
        _ => None,
    };
    let mut rows = Vec::new();
    let mut height = GAP * 2.0;
    for d in &info.devices {
        let (row, h) = device_row(cx, app, d, offered.clone());
        rows.push(row);
        height += h;
    }
    let note = muted(cx, "After the install, open the pairing screen in the editor and scan its QR code with the app.");
    let body = div().col().pt(GAP).children(rows).child(div().px(PAD + 8.0).py(8.0).child(note));
    height += 32.0;
    let counter = match info.devices.len() {
        1 => "1 device".to_string(),
        n => format!("{n} devices"),
    };
    card(cx, "android", Icon::Tablet, "Android devices", Some(counter), vec![recheck], body)
        .h(head + height)
        .no_shrink()
}

/// A device and what the installer can do about it. The row and its height: a long explanation takes two lines.
fn device_row(
    cx: &Cx,
    app: &App,
    info: &taco_installer_engine::android::DeviceInfo,
    offered: Option<String>,
) -> (Element, f32) {
    use taco_installer_engine::android::DeviceState;
    let t = &cx.theme;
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
    let mut buttons = div().row().gap(GAP).items_center().no_shrink();
    if can_install {
        let (app, serial, label2) = (*app, d.serial.clone(), label.clone());
        let verb = if info.app.is_some() { "Update" } else { "Install" };
        buttons = buttons.child(action(
            cx,
            key.with("install"),
            Icon::Download,
            verb,
            &format!("{verb} the app on {label}"),
            ButtonKind::Secondary,
            move |cx| {
                let (serial, label) = (serial.clone(), label2.clone());
                app.with(cx, |m| m.start_android(&serial, &label, false));
                app.go(cx, Screen::Progress);
            },
        ));
    }
    let long = status.len() > 80;
    let height = if long { row_height(cx) + 16.0 } else { row_height(cx) };
    let cells = vec![
        cell(NAME_W + 60.0, text(&label, t.ui_text(), t.text)),
        div().row().items_center().grow(1.0).clip().child(if long {
            text(&status, t.ui_text(), t.text_muted).wrapped()
        } else {
            text(&status, t.ui_text(), t.text_muted)
        }),
        buttons,
    ];
    (list_row_h(cx, key, format!("{label}: {status}"), cells, height), height)
}
