// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a person arranges a command bar (section 20.1 of the design): the
//! layouts kept under a bar's name, and the context menu and the dialog
//! that change them.
//!
//! A layout is the keys of the entries a bar shows, in order, and the
//! keys the person removed. Every window of its kind has it, in this run
//! of the app and the next ones (`keep.rs`), and it is keyed by the name
//! given to `.customizable(name)`. A key the bar does not have now is
//! passed over when the layout is read, and keeps its place for when it
//! does. An entry of the app's that is in neither list, as one that a view
//! leaves out while the person arranges the bar, or one a new version of
//! the app brings, shows at the app's place for it.
//!
//! The menu and the dialog are surfaces of the bar's widget. Their buttons
//! change the layout through a [`Session`] they share with the widget,
//! which counts the changes so the widget builds the dialog's content
//! again, and ask for the window's view again, whose bar builds its
//! children in the layout's order. Each row of the dialog is keyed by its
//! entry, so the focus stays on the button it was on as the row moves.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Size};
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;
use serde::{Deserialize, Serialize};

use crate::access::{self, Action, Role};
use crate::controls::look::{Face, LookState, Touch, button_face, control_height, from_start};
use crate::controls::text;
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::keep;
use crate::layout::{Arrangement, Length, Space, arrange};
use crate::render::Painter;
use crate::style::{Border, Elevation};
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};

/// How many layouts a kind of window keeps: one for each customizable bar
/// of it, which has a handful.
const MOST_LAYOUTS: usize = 256;

/// How many entries a layout holds.
pub(super) const MOST_ENTRIES: usize = 128;

/// Room between a button's edge and its label.
const PADDING: f64 = 10.0;

/// The layouts of the bars of a kind of window, by the bar's name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Bars(BTreeMap<String, Layout>);

/// What the person made of a bar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Layout {
    /// The keys of the entries in the bar, in order.
    shown: Vec<String>,
    /// The keys the person removed.
    #[serde(default)]
    removed: Vec<String>,
}

impl Layout {
    /// The keys of the bar, in order, when the app gives it `defaults`:
    /// each of those that the person neither placed nor removed goes after
    /// the one the app puts before it.
    fn keys(&self, defaults: &[String]) -> Vec<String> {
        let mut keys = self.shown.clone();
        let mut after = 0;
        for key in defaults {
            if let Some(at) = keys.iter().position(|held| held == key) {
                after = at + 1;
            } else if !self.removed.contains(key) {
                keys.insert(after, key.clone());
                after += 1;
            }
        }
        keys
    }
}

/// The keys of the bar named `name`, in order: the person's layout over
/// `defaults`, the app's own.
pub(super) fn keys(name: &str, defaults: &[String]) -> Vec<String> {
    keep::with_bars(|Bars(layouts)| {
        layouts.get(name).map_or_else(|| defaults.to_vec(), |layout| layout.keys(defaults))
    })
}

/// Keeps what `change` makes of the keys of `name`, whose app gives
/// `defaults`. A key it takes out is one the person removed.
fn rearrange(name: &str, defaults: &[String], change: impl FnOnce(Vec<String>) -> Vec<String>) {
    let was = keys(name, defaults);
    let mut shown = change(was.clone());
    shown.truncate(MOST_ENTRIES);
    keep::with_bars(|Bars(layouts)| {
        if layouts.len() >= MOST_LAYOUTS && !layouts.contains_key(name) {
            return;
        }
        let layout = layouts.entry(name.to_owned()).or_default();
        layout.removed.retain(|key| !shown.contains(key));
        layout.removed.extend(was.into_iter().filter(|key| !shown.contains(key)));
        layout.removed.truncate(MOST_ENTRIES);
        layout.shown = shown;
    });
}

/// Puts the app's own layout of `name` back.
pub(super) fn reset(name: &str) {
    keep::with_bars(|Bars(layouts)| {
        layouts.remove(name);
    });
}

/// `keys` with `key` added at the end, unless it is there.
pub(super) fn with_added(mut keys: Vec<String>, key: &str) -> Vec<String> {
    if keys.len() < MOST_ENTRIES && !keys.iter().any(|held| held == key) {
        keys.push(key.to_owned());
    }
    keys
}

/// `keys` without `key`.
pub(super) fn without(mut keys: Vec<String>, key: &str) -> Vec<String> {
    keys.retain(|held| held != key);
    keys
}

/// `keys` with `key` moved past the next of `entries` toward the end, or
/// toward the start when not `toward_end`; it stops at either end. The
/// separators a layout holds are no entries of the dialog, so a move steps
/// over them rather than seeming to do nothing.
pub(super) fn moved(
    mut keys: Vec<String>,
    key: &str,
    toward_end: bool,
    entries: &[String],
) -> Vec<String> {
    let Some(from) = keys.iter().position(|held| held == key) else { return keys };
    let is_entry = |at: &usize| entries.contains(&keys[*at]);
    let past = if toward_end {
        (from + 1..keys.len()).find(is_entry)
    } else {
        (0..from).rev().find(is_entry)
    };
    let Some(past) = past else { return keys };
    let held = keys.remove(from);
    keys.insert(past, held);
    keys
}

/// What a bar's surface shows now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// None.
    Closed,
    /// The context menu with Customize Toolbar.
    Menu,
    /// The dialog that arranges the bar.
    Dialog,
}

/// What the bar's widget and the buttons of its surfaces share.
pub(super) struct Session {
    pub(super) mode: Cell<Mode>,
    /// How many times the surface was opened, which sets its version
    /// apart from the one before.
    pub(super) opened: Cell<u64>,
    /// How many times the layout changed while the dialog was open.
    pub(super) changes: Cell<u64>,
}

impl Session {
    pub(super) fn new() -> Rc<Session> {
        Rc::new(Session {
            mode: Cell::new(Mode::Closed),
            opened: Cell::new(0),
            changes: Cell::new(0),
        })
    }

    /// Opens the surface as `mode`.
    pub(super) fn open(&self, mode: Mode) {
        self.opened.set(self.opened.get() + 1);
        self.changes.set(0);
        self.mode.set(mode);
    }

    /// The version of the surface now: it grows with each change, and
    /// each opening starts far above the one before.
    pub(super) fn version(&self) -> u64 {
        self.opened.get() * 100_000 + self.changes.get()
    }
}

/// One entry of the dialog: what it is called, and the key it has in the
/// layout.
pub(super) struct Row {
    pub(super) key: String,
    pub(super) label: String,
}

/// The dialog's content for a bar named `name` whose entries are `rows`
/// (the ones the app gave first, then the optional ones), of which `shown`
/// are in the bar now, in order.
pub(super) fn dialog_content(
    name: &Rc<str>,
    session: &Rc<Session>,
    rows: &[Row],
    shown: &[String],
    defaults: &Rc<Vec<String>>,
) -> Rc<Node> {
    let change = |make: Rc<dyn Fn(Vec<String>) -> Vec<String>>| -> Rc<dyn Fn()> {
        let (name, session, defaults) = (Rc::clone(name), Rc::clone(session), Rc::clone(defaults));
        Rc::new(move || {
            rearrange(&name, &defaults, &*make);
            session.changes.set(session.changes.get() + 1);
        })
    };
    let mut parts: Vec<Element<()>> =
        vec![text(Text::message("dukui-bar-customize")).heading().into_element()];
    parts.push(text(Text::message("dukui-bar-customize-shown")).group_header().into_element());
    let entries: Rc<[String]> = shown.into();
    for (place, key) in shown.iter().enumerate() {
        let Some(row) = rows.iter().find(|row| row.key == *key) else { continue };
        let entry = |id: &'static str| Text::message(id).arg("entry", row.label.clone());
        let (up_key, down_key, out_key) = (key.clone(), key.clone(), key.clone());
        let (up_entries, down_entries) = (Rc::clone(&entries), Rc::clone(&entries));
        let buttons = [
            action(
                Text::message("dukui-bar-customize-up"),
                entry("dukui-bar-customize-up-entry"),
                place > 0,
                change(Rc::new(move |keys| moved(keys, &up_key, false, &up_entries))),
            ),
            action(
                Text::message("dukui-bar-customize-down"),
                entry("dukui-bar-customize-down-entry"),
                place + 1 < shown.len(),
                change(Rc::new(move |keys| moved(keys, &down_key, true, &down_entries))),
            ),
            action(
                Text::message("dukui-bar-customize-remove"),
                entry("dukui-bar-customize-remove-entry"),
                true,
                change(Rc::new(move |keys| without(keys, &out_key))),
            ),
        ];
        parts.push(entry_row(&row.label, buttons).key(row.key.clone()));
    }
    let hidden: Vec<&Row> = rows.iter().filter(|row| !shown.contains(&row.key)).collect();
    if !hidden.is_empty() {
        parts.push(
            text(Text::message("dukui-bar-customize-available")).group_header().into_element(),
        );
    }
    for row in hidden {
        let key = row.key.clone();
        let add = action(
            Text::message("dukui-bar-customize-add"),
            Text::message("dukui-bar-customize-add-entry").arg("entry", row.label.clone()),
            shown.len() < MOST_ENTRIES,
            change(Rc::new(move |keys| with_added(keys, &key))),
        );
        parts.push(entry_row(&row.label, [add]).key(row.key.clone()));
    }
    let reset_to = {
        let (name, session) = (Rc::clone(name), Rc::clone(session));
        Rc::new(move || {
            reset(&name);
            session.changes.set(session.changes.get() + 1);
        }) as Rc<dyn Fn()>
    };
    let done = {
        let session = Rc::clone(session);
        Rc::new(move || session.mode.set(Mode::Closed)) as Rc<dyn Fn()>
    };
    // The app's layout may hold separators, which the dialog does not
    // list, so the entries are compared with its entries alone.
    let app_entries = defaults.iter().filter(|key| rows.iter().any(|row| row.key == **key));
    let changed = !app_entries.eq(shown.iter());
    let label = Text::message("dukui-bar-customize-reset");
    let reset_button = action(label.clone(), label, changed, reset_to);
    let label = Text::message("dukui-bar-customize-done");
    let done_button = {
        let kind = ActionKind {
            name: label.clone(),
            label,
            shape: Shape::Button,
            enabled: true,
            rearranges: false,
            run: done,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
    };
    parts.push(arrange(Arrangement::ButtonRow, [reset_button, done_button]).width(Length::Fill));
    let body = arrange(Arrangement::Col, parts).spacing(Space::Related);
    crate::dialog::dialog::<()>(body).into_open().content
}

/// A row of the dialog: the entry's label, and the buttons after it.
fn entry_row<const N: usize>(label: &str, buttons: [Element<()>; N]) -> Element<()> {
    let words = text(Text::data(label)).width(Length::Fill).into_element();
    arrange(Arrangement::Row, std::iter::once(words).chain(buttons)).spacing(Space::Related)
}

/// The context menu: one item, Customize Toolbar, which opens the dialog.
pub(super) fn menu_content(session: &Rc<Session>) -> Rc<Node> {
    let open = {
        let session = Rc::clone(session);
        Rc::new(move || session.open(Mode::Dialog)) as Rc<dyn Fn()>
    };
    let label = Text::message("dukui-bar-customize");
    let item = Element::<()>::new(
        Kind::Widget(Rc::new(ActionKind {
            label: label.clone(),
            name: label,
            shape: Shape::Item,
            enabled: true,
            rearranges: false,
            run: open,
        })),
        Vec::new(),
        false,
    );
    Element::<()>::new(Kind::Widget(Rc::new(MenuKind)), vec![item], false)
        .border(Border::Strong)
        .shadow(Elevation::Floating)
        .node
}

/// A button of the dialog that does `run`, a change of the layout,
/// called `label` and read as `name`; dim and inert while it is not
/// `enabled`.
fn action(label: Text, name: Text, enabled: bool, run: Rc<dyn Fn()>) -> Element<()> {
    let kind = ActionKind { label, name, shape: Shape::Button, enabled, rearranges: true, run };
    Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
}

/// How an [`ActionKind`] is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// A button.
    Button,
    /// An item of a menu.
    Item,
}

/// A button, or a menu's item, that runs a closure of the bar's rather
/// than sending a command: the arranging of a bar is not the app's.
#[derive(Clone)]
struct ActionKind {
    label: Text,
    name: Text,
    shape: Shape,
    enabled: bool,
    /// Whether `run` changes the layout, which the window's view reads.
    rearranges: bool,
    run: Rc<dyn Fn()>,
}

impl ElementKind for ActionKind {
    fn name(&self) -> &'static str {
        "bar_action"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ActionWidget {
            kind: self.clone(),
            words: String::new(),
            text: None,
            touch: Touch::default(),
        })
    }
}

struct ActionWidget {
    kind: ActionKind,
    words: String,
    text: Option<Arc<Laid>>,
    touch: Touch,
}

impl AnyWidget for ActionWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn std::any::Any = element;
        let Some(kind) = element.downcast_ref::<ActionKind>() else { return };
        self.kind = kind.clone();
        cx.relayout();
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.words = cx.env().text(&self.kind.label);
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let laid = cx.line(&self.words, &TextStyle::body(), None);
        let width = laid.size().width + 2.0 * PADDING;
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.kind.enabled { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| {
            match self.kind.shape {
                Shape::Button => {
                    let face = if self.kind.enabled { self.touch.face() } else { Face::Rest };
                    button_face(cx, painter, bounds, face, false);
                }
                Shape::Item => {
                    let state = LookState {
                        hovered: self.touch.hovered && self.kind.enabled,
                        ..LookState::default()
                    };
                    cx.item(painter, state, bounds);
                }
            }
            let Some(laid) = &self.text else { return };
            let x = from_start(bounds, cx.direction(), PADDING, laid.size().width);
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            let ink = if self.kind.enabled { Token::Text } else { Token::Muted };
            laid.paint(
                painter,
                Point::new(x, top),
                cx.color(ink),
                dukui_render::glyph::Antialias::Gray,
            );
        });
    }

    fn focus(&self) -> Focus {
        if self.kind.enabled { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated && self.kind.enabled {
            (self.kind.run)();
            if self.kind.rearranges {
                cx.view_due();
            }
            cx.relayout();
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(match self.kind.shape {
            Shape::Button => Role::Button,
            Shape::Item => Role::MenuItem,
        });
        node.set_name(self.kind.name.clone());
        if self.kind.enabled {
            node.add_action(Action::Default);
        } else {
            node.set_disabled(Text::message("dukui-bar-customize-unavailable"));
        }
    }
}

/// The context menu's pane: its item below the other.
#[derive(Clone, Copy)]
struct MenuKind;

impl ElementKind for MenuKind {
    fn name(&self) -> &'static str {
        "bar_menu"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(MenuWidget)
    }
}

struct MenuWidget;

impl AnyWidget for MenuWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let mut across: f64 = 0.0;
        let mut down = 2.0;
        for index in 0..cx.len() {
            let size =
                cx.measure(index, Constraints::loose(Size::new(room.max.width, f64::INFINITY)));
            cx.place(index, Point::new(2.0, down), size);
            across = across.max(size.width);
            down += size.height;
        }
        room.fit(Size::new(across + 4.0, down + 2.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        painter.fill(&cx.bounds(), cx.color(Token::Background));
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        Focus::Group
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Menu);
    }
}

#[cfg(test)]
mod tests {
    use super::{moved, with_added, without};

    fn keys(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|key| (*key).to_owned()).collect()
    }

    #[test]
    fn a_key_moves_toward_the_end_and_stops_there() {
        let all = keys(&["a", "b", "c"]);
        assert_eq!(moved(all.clone(), "a", true, &all), keys(&["b", "a", "c"]));
        assert_eq!(moved(all.clone(), "c", true, &all), all);
    }

    #[test]
    fn a_key_moves_toward_the_start_and_stops_there() {
        let all = keys(&["a", "b", "c"]);
        assert_eq!(moved(all.clone(), "c", false, &all), keys(&["a", "c", "b"]));
        assert_eq!(moved(all.clone(), "a", false, &all), all);
    }

    #[test]
    fn moving_a_key_that_is_not_there_changes_nothing() {
        let all = keys(&["a", "b"]);
        assert_eq!(moved(all.clone(), "z", true, &all), all);
    }

    #[test]
    fn a_key_moves_past_a_separator_to_the_next_entry() {
        let entries = keys(&["a", "b"]);
        assert_eq!(moved(keys(&["a", "-1", "b"]), "b", false, &entries), keys(&["b", "a", "-1"]));
        assert_eq!(moved(keys(&["a", "-1", "b"]), "a", true, &entries), keys(&["-1", "b", "a"]));
    }

    #[test]
    fn a_key_is_added_once_at_the_end() {
        let once = with_added(keys(&["a"]), "b");
        assert_eq!(once, keys(&["a", "b"]));
        assert_eq!(with_added(once, "b"), keys(&["a", "b"]));
    }

    #[test]
    fn a_removed_key_is_gone() {
        assert_eq!(without(keys(&["a", "b"]), "a"), keys(&["b"]));
    }

    #[test]
    fn a_layout_keeps_no_more_entries_than_the_most() {
        let many: Vec<String> = (0..super::MOST_ENTRIES).map(|at| at.to_string()).collect();
        assert_eq!(with_added(many.clone(), "extra"), many);
    }
}
