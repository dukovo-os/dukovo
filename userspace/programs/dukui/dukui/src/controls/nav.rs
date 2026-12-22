// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `nav_pane(&self.place, make, [nav_item(icon, label, value), ..])`: the
//! sidebar of Settings and Files (section 12 of the design).
//!
//! A pane is a column of rows, each an icon and a label, the one whose
//! value is the pane's marked as the spec's selected item is, and
//! `nav_section(title, [..])` headers that group them. Like tabs, the pane
//! shows the value it is given and keeps none of its own: choosing a row
//! sends the command `make` gives for the row's value.
//!
//! A pane none of whose items has children is a `List` of `ListItem`s. A
//! pane with `.children([..])` on an item is a `Tree`: Right opens a row
//! and moves into it, Left closes it or moves to its parent, as a tree's
//! keys do, and Home and End go to the first and the last row. In both,
//! Up and Down move among the rows, one stop of Tab's, and Enter or Space
//! chooses the row the keys are on. Which rows are open is the pane's own
//! state, kept while the pane stays in the view. The whole pane is a
//! `Navigation` landmark.
//!
//! When a row reads or draws wrong, compare the nodes of the accessibility
//! tree with the tests of this module; when a row is not where the keys
//! say, read `Meta`, which the view made of the items.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Path, Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use super::look::{LookState, Shown, Touch, from_start, same_act};
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::log;
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyPhase, LayoutCx,
    PaintCx, PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::env::{Direction, Env};

/// Room between the pane's edge and its rows, across and down.
const PADDING: Size = Size::new(4.0, 8.0);

/// Room between a row's edge and its icon, and between its icon and its
/// label.
const INSET: f64 = 6.0;

/// How far a level of rows is indented, and the width of the chevron's
/// place in a pane that has rows to open.
const INDENT: f64 = 16.0;
const CHEVRON: f64 = 14.0;

/// Room above a header that follows other rows.
const SECTION_GAP: f64 = 7.0;

/// How deep rows nest and how many a pane holds: a pane of a person's
/// folders has a handful of levels, and the limit keeps a runaway tree
/// from allocating without end.
const MOST_DEPTH: usize = 8;
const MOST_ROWS: usize = 1024;

/// A row of a navigation pane, as `nav_item` and `nav_section` make it.
pub struct NavItem<V> {
    icon: Option<&'static str>,
    label: Text,
    value: Option<V>,
    children: Vec<NavItem<V>>,
}

/// A row that shows `label` after the icon `icon` of the system's set and
/// is chosen when the pane's value is `value`.
pub fn nav_item<V>(icon: &'static str, label: impl Into<Text>, value: V) -> NavItem<V> {
    NavItem { icon: Some(icon), label: label.into(), value: Some(value), children: Vec::new() }
}

/// A header named `title` over the rows `items`, which are indented under
/// it.
pub fn nav_section<V>(
    title: impl Into<Text>,
    items: impl IntoIterator<Item = NavItem<V>>,
) -> NavItem<V> {
    NavItem { icon: None, label: title.into(), value: None, children: items.into_iter().collect() }
}

impl<V> NavItem<V> {
    /// Rows inside this one, which the person opens and closes: the pane
    /// becomes a tree.
    #[must_use]
    pub fn children(mut self, items: impl IntoIterator<Item = NavItem<V>>) -> NavItem<V> {
        self.children.extend(items);
        self
    }
}

/// A pane whose row of `value` is marked, and whose rows are `items`:
/// choosing a row sends the command `make` gives for its value.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
pub fn nav_pane<C, G, V>(
    value: &V,
    make: impl Fn(V) -> G,
    items: impl IntoIterator<Item = NavItem<V>>,
) -> Element<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<V>,
    V: Clone + PartialEq,
{
    let shown = make(value.clone());
    debug_assert!(
        shown.clone().with_value(value.clone()) == shown,
        "the `make` of the navigation pane for {shown:?} does more than place its argument in \
         the command's value field"
    );
    let route = C::route();
    let gate = Act::new(Rc::new(shown), route);
    let act_of = |chosen: &V| Act::new(Rc::new(make(chosen.clone())), route);
    let mut metas: Vec<Meta> = Vec::new();
    let mut cut = false;
    for item in items {
        flatten(item, None, 0, value, &act_of, &mut metas, &mut cut);
    }
    // A folder tree can be larger than a pane holds: that is the
    // person's data, not the app's bug, so the log says it once.
    if cut {
        log::info(format_args!(
            "a navigation pane holds at most {MOST_ROWS} rows nested {MOST_DEPTH} levels deep; \
             the rest are left out"
        ));
    }
    let tree = metas.iter().any(|meta| meta.opens);
    // A tree's row is counted among its siblings, as a reader says "2 of
    // 3" at its level; a flat pane's among every row that can be chosen.
    let group_of = |meta: &Meta| if tree { meta.parent } else { None };
    let mut counts: HashMap<Option<usize>, usize> = HashMap::new();
    for meta in metas.iter().filter(|meta| meta.act.is_some()) {
        *counts.entry(group_of(meta)).or_default() += 1;
    }
    let mut places: HashMap<Option<usize>, usize> = HashMap::new();
    for meta in &mut metas {
        if meta.act.is_some() {
            let group = group_of(meta);
            let place = places.entry(group).or_default();
            *place += 1;
            meta.position = (*place, counts.get(&group).copied().unwrap_or(*place));
        }
    }
    let expansion = Rc::new(Expansion::default());
    // Rows are keyed, so the keyboard stays with its row when rows appear
    // or go above it. Rows of one name are told apart by their order.
    let mut namesakes: HashMap<String, usize> = HashMap::new();
    let rows: Vec<Element<C>> = metas
        .iter()
        .map(|meta| {
            let kind = RowKind {
                meta: meta.clone(),
                tree,
                gate: gate.clone(),
                expansion: Rc::clone(&expansion),
            };
            let namesake = namesakes.entry(meta.key.clone()).or_default();
            *namesake += 1;
            Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
                .key((meta.key.clone(), *namesake))
        })
        .collect();
    let pane = PaneKind { tree, gate, metas: Rc::new(metas), expansion };
    let list = Element::new(Kind::Widget(Rc::new(pane)), rows, false);
    Element::new(Kind::Widget(Rc::new(RegionKind)), vec![list], false)
}

/// Adds `item` and the rows inside it to `out`, in the order they show,
/// and stops at the most rows and levels a pane has, marking `cut` when
/// it leaves a row out.
fn flatten<V: PartialEq>(
    item: NavItem<V>,
    parent: Option<usize>,
    depth: usize,
    current: &V,
    act_of: &dyn Fn(&V) -> Act,
    out: &mut Vec<Meta>,
    cut: &mut bool,
) {
    if out.len() >= MOST_ROWS || depth > MOST_DEPTH {
        *cut = true;
        return;
    }
    let path = parent.map_or_else(String::new, |at| format!("{}/", out[at].key));
    let key = format!("{path}{}", item.label.in_english());
    let at = out.len();
    out.push(Meta {
        key,
        parent,
        depth,
        icon: item.icon,
        label: item.label,
        act: item.value.as_ref().map(act_of),
        selected: item.value.as_ref().is_some_and(|own| own == current),
        opens: !item.children.is_empty() && item.value.is_some(),
        position: (0, 0),
    });
    for child in item.children {
        flatten(child, Some(at), depth + 1, current, act_of, out, cut);
    }
}

/// What a pane knows of one row: its place in the nesting, what it shows
/// and what choosing it sends.
#[derive(Clone)]
struct Meta {
    /// The labels of the row's path, which name it in the open state.
    key: String,
    parent: Option<usize>,
    depth: usize,
    icon: Option<&'static str>,
    label: Text,
    /// What choosing the row sends; none for a header.
    act: Option<Act>,
    selected: bool,
    /// The row has rows inside it that the person opens and closes.
    opens: bool,
    /// Its place among the rows that can be chosen, from 1, and their
    /// number.
    position: (usize, usize),
}

/// Which rows are closed, which the pane keeps and its rows read.
#[derive(Default)]
struct Expansion {
    closed: RefCell<HashSet<String>>,
}

impl Expansion {
    /// Whether the row at `at` shows: none of the rows it is inside is
    /// closed.
    fn shows(&self, metas: &[Meta], at: usize) -> bool {
        let closed = self.closed.borrow();
        let mut up = metas[at].parent;
        while let Some(parent) = up {
            if closed.contains(&metas[parent].key) {
                return false;
            }
            up = metas[parent].parent;
        }
        true
    }
}

/// The landmark around a pane: its ground, and the line along its end.
#[derive(Clone, Copy)]
struct RegionKind;

impl ElementKind for RegionKind {
    fn name(&self) -> &'static str {
        "nav_pane"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RegionWidget)
    }
}

struct RegionWidget;

impl AnyWidget for RegionWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let inside = Constraints {
            min: Size::new(0.0, 0.0),
            max: Size::new(
                (room.max.width - 2.0 * PADDING.width - 1.0).max(0.0),
                (room.max.height - 2.0 * PADDING.height).max(0.0),
            ),
        };
        let list = cx.measure(0, inside);
        cx.place(0, Point::new(PADDING.width, PADDING.height), list);
        let width = if room.max.width.is_finite() {
            room.max.width
        } else {
            list.width + 2.0 * PADDING.width + 1.0
        };
        let height = if room.max.height.is_finite() {
            room.max.height
        } else {
            list.height + 2.0 * PADDING.height
        };
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        painter.fill(&bounds, cx.color(Token::Background));
        let left = from_start(bounds, cx.direction(), bounds.width() - 1.0, 1.0);
        let line = Rect::new(Point::new(left, bounds.top()), Size::new(1.0, bounds.height()));
        painter.fill(&line, cx.color(Token::Border));
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        // Section 17.8: a navigation pane's region is a pane; the
        // `Navigation` landmark is a breadcrumb's.
        node.set_role(Role::Pane);
    }
}

/// The rows as a list or a tree.
#[derive(Clone)]
struct PaneKind {
    tree: bool,
    /// The command made for the value shown, whose state the rows share.
    gate: Act,
    metas: Rc<Vec<Meta>>,
    expansion: Rc<Expansion>,
}

impl ElementKind for PaneKind {
    fn name(&self) -> &'static str {
        "nav_rows"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.gate)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PaneWidget {
            kind: self.clone(),
            shown: Shown::of(cx.env, &self.gate),
            closed: HashSet::new(),
            places: Vec::new(),
        })
    }
}

struct PaneWidget {
    kind: PaneKind,
    shown: Shown,
    /// The rows that are closed, by key: the pane's own state, which the
    /// rows of each view read through the view's `Expansion`.
    closed: HashSet<String>,
    /// Where the last layout put each row; none for one that is hidden.
    places: Vec<Option<Rect>>,
}

impl PaneWidget {
    fn publish(&self) {
        self.kind.expansion.closed.replace(self.closed.clone());
    }

    /// Opens or closes the row at `at`.
    fn flip(&mut self, at: usize, cx: &mut EventCx<'_>) {
        let key = self.kind.metas[at].key.clone();
        if !self.closed.remove(&key) {
            self.closed.insert(key);
        }
        self.publish();
        cx.relayout();
        cx.accessibility_changed();
    }

    /// The rows that show and can be chosen, in order.
    fn reachable(&self) -> Vec<usize> {
        (0..self.kind.metas.len())
            .filter(|at| self.places.get(*at).is_some_and(Option::is_some))
            .filter(|at| self.kind.metas[*at].act.is_some())
            .collect()
    }
}

impl AnyWidget for PaneWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<PaneKind>() else { return };
        let (available, reason) = (self.shown.available, self.shown.reason.clone());
        self.kind = kind.clone();
        self.shown = Shown::of(cx.env, &self.kind.gate);
        // A row that the new view no longer has is no longer closed.
        let keys: HashSet<&String> = self.kind.metas.iter().map(|meta| &meta.key).collect();
        self.closed.retain(|key| keys.contains(key));
        self.publish();
        cx.relayout();
        if available != self.shown.available || reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { 0.0 };
        let row = Constraints {
            min: Size::new(width, 0.0),
            max: Size::new(room.max.width, f64::INFINITY),
        };
        self.places = vec![None; cx.len()];
        let mut down = 0.0;
        let mut widest: f64 = 0.0;
        for at in 0..cx.len() {
            if !self.kind.expansion.shows(&self.kind.metas, at) {
                continue;
            }
            let size = cx.measure(at, row);
            if self.kind.metas[at].act.is_none() && down > 0.0 {
                down += SECTION_GAP;
            }
            cx.place(at, Point::new(0.0, down), size);
            self.places[at] = Some(Rect::new(Point::new(0.0, down), size));
            down += size.height;
            widest = widest.max(size.width);
        }
        room.fit(Size::new(width.max(widest), down))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Group } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer)
                if pointer.phase() == PointerPhase::Down
                    && pointer.button().is_none_or(|button| button == PointerButton::Primary) =>
            {
                let at = pointer.position();
                let hit = (0..self.places.len()).find(|row| {
                    self.kind.metas[*row].opens
                        && self.places[*row]
                            .is_some_and(|place| chevron_of(place, cx.direction()).contains(at))
                });
                let Some(hit) = hit else { return Handled::No };
                self.flip(hit, cx);
                Handled::Yes
            }
            Event::Key(key) if key.phase() == KeyPhase::Down => {
                let held = key.modifiers();
                if held.control || held.alt || held.logo || held.shift {
                    return Handled::No;
                }
                self.key(cx, key.key())
            }
            Event::Action(action @ (Action::Expand | Action::Collapse)) => {
                let Some(row) = cx.via_child() else { return Handled::No };
                let opens = *action == Action::Expand;
                let meta = &self.kind.metas[row];
                if meta.opens && opens == self.closed.contains(&meta.key) {
                    self.flip(row, cx);
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(if self.kind.tree { Role::Tree } else { Role::List });
        if let Some(reason) = &self.shown.reason
            && !self.shown.available
        {
            node.set_disabled(reason.clone());
        }
    }
}

/// The place of a row's chevron, in the pane's own space.
fn chevron_of(place: Rect, direction: Direction) -> Rect {
    let width = CHEVRON + INSET;
    let left = match direction {
        Direction::LeftToRight => place.left(),
        Direction::RightToLeft => place.right() - width,
    };
    Rect::new(Point::new(left, place.top()), Size::new(width, place.height()))
}

impl PaneWidget {
    /// The keys of a tree and Home and End.
    fn key(&mut self, cx: &mut EventCx<'_>, key: &Key) -> Handled {
        let Some(from) = cx.via_child() else { return Handled::No };
        let reachable = self.reachable();
        let Key::Named(name) = key else { return Handled::No };
        let (opens, closes) = if cx.direction() == Direction::RightToLeft {
            (Named::Left, Named::Right)
        } else {
            (Named::Right, Named::Left)
        };
        match *name {
            Named::Home => {
                let Some(first) = reachable.first() else { return Handled::No };
                cx.focus_child(*first);
                Handled::Yes
            }
            Named::End => {
                let Some(last) = reachable.last() else { return Handled::No };
                cx.focus_child(*last);
                Handled::Yes
            }
            name if self.kind.tree && name == opens => {
                let meta = &self.kind.metas[from];
                if !meta.opens {
                    return Handled::No;
                }
                if self.closed.contains(&meta.key) {
                    self.flip(from, cx);
                } else if let Some(child) =
                    reachable.iter().find(|at| self.kind.metas[**at].parent == Some(from))
                {
                    cx.focus_child(*child);
                }
                Handled::Yes
            }
            name if self.kind.tree && name == closes => {
                let meta = &self.kind.metas[from];
                if meta.opens && !self.closed.contains(&meta.key) {
                    self.flip(from, cx);
                    return Handled::Yes;
                }
                let Some(parent) =
                    meta.parent.filter(|parent| self.kind.metas[*parent].act.is_some())
                else {
                    return Handled::No;
                };
                cx.focus_child(parent);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

/// One row: a header, or an item that can be chosen.
#[derive(Clone)]
struct RowKind {
    meta: Meta,
    /// The pane has rows to open, so every row leaves room for a chevron.
    tree: bool,
    gate: Act,
    expansion: Rc<Expansion>,
}

impl ElementKind for RowKind {
    fn name(&self) -> &'static str {
        "nav_row"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RowWidget::new(self.clone(), cx.env))
    }
}

struct RowWidget {
    kind: RowKind,
    words: String,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
    icon: Option<f64>,
}

impl RowWidget {
    fn new(kind: RowKind, env: &Env) -> RowWidget {
        let mut widget = RowWidget {
            kind,
            words: String::new(),
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
            icon: None,
        };
        widget.read(env);
        widget
    }

    fn read(&mut self, env: &Env) {
        self.words = env.text(&self.kind.meta.label);
        self.shown = Shown::of(env, &self.kind.gate);
        self.icon = self
            .kind
            .meta
            .icon
            .and_then(|name| env.icons.get(name))
            .map(|icon| f64::from(icon.size()));
    }

    fn is_header(&self) -> bool {
        self.kind.meta.act.is_none()
    }

    /// Whether the row is closed.
    fn closed(&self) -> bool {
        self.expansion_closed()
    }

    fn expansion_closed(&self) -> bool {
        self.kind.expansion.closed.borrow().contains(&self.kind.meta.key)
    }

    /// How far from the start the row's icon is.
    fn indent(&self) -> f64 {
        let chevron = if self.kind.tree { CHEVRON } else { 0.0 };
        INSET + INDENT * self.kind.meta.depth as f64 + chevron
    }
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<RowKind>() else { return };
        let (words, selected, available) =
            (self.words.clone(), self.kind.meta.selected, self.shown.available);
        let (tree, position) = (self.kind.tree, self.kind.meta.position);
        let acted = match (&kind.meta.act, &self.kind.meta.act) {
            (Some(new), Some(old)) => !same_act(new, old),
            (None, None) => false,
            _ => true,
        };
        self.kind = kind.clone();
        self.read(cx.env);
        if words != self.words || tree != self.kind.tree {
            cx.relayout();
            cx.accessibility_changed();
        } else if selected != self.kind.meta.selected || available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        } else if acted || position != self.kind.meta.position {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = cx.token_size("control-size.row");
        let icon = self.icon.map_or(0.0, |side| side + INSET);
        let start = self.indent() + icon;
        let available =
            room.max.width.is_finite().then(|| (room.max.width - start - INSET).max(0.0));
        let style = if self.is_header() {
            TextStyle::body().weight(Weight::Semibold)
        } else {
            TextStyle::body()
        };
        let laid = cx.line(&self.words, &style, available);
        let width = start + laid.size().width + INSET;
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| {
            if !self.is_header() {
                let state = LookState {
                    hovered: self.touch.hovered && self.shown.available,
                    selected: self.kind.meta.selected,
                    ..LookState::default()
                };
                cx.item(painter, state, bounds);
            }
            let ink = cx.color(Token::Text);
            if self.kind.meta.opens {
                paint_chevron(painter, bounds, direction, self.expansion_closed(), ink);
            }
            let mut start = self.indent();
            if let Some(side) = self.icon {
                paint_icon(cx, painter, self.kind.meta.icon, bounds, start, side);
                start += side + INSET;
            }
            let Some(laid) = &self.text else { return };
            let x = from_start(bounds, direction, start, laid.size().width);
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            laid.paint(painter, Point::new(x, top), ink, Antialias::Gray);
        });
    }

    fn focus(&self) -> Focus {
        if self.is_header() || !self.shown.available { Focus::None } else { Focus::Stop }
    }

    fn selected(&self) -> bool {
        self.kind.meta.selected
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if self.is_header() {
            return Handled::No;
        }
        // A press on the chevron belongs to the pane, which opens the row.
        if self.kind.meta.opens
            && let Event::Pointer(pointer) = event
            && chevron_of(Rect::new(Point::default(), cx.size()), cx.direction())
                .contains(pointer.position())
        {
            return Handled::No;
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated
            && self.shown.available
            && !self.kind.meta.selected
            && let Some(act) = &self.kind.meta.act
        {
            cx.send(act.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let meta = &self.kind.meta;
        if self.is_header() {
            node.set_role(Role::Heading);
            node.set_name(meta.label.clone());
            return;
        }
        node.set_role(if self.kind.tree { Role::TreeItem } else { Role::ListItem });
        node.set_name(meta.label.clone());
        node.set_position(meta.position.0, meta.position.1);
        if self.kind.tree {
            node.set_level(meta.depth + 1);
        }
        if meta.selected {
            node.set_state(State::Selected);
        }
        if meta.opens {
            node.set_state(if self.closed() { State::Collapsed } else { State::Expanded });
            node.add_action(if self.closed() { Action::Expand } else { Action::Collapse });
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// Draws a chevron that points at the row's contents while they show
/// below it, and along the reading direction while they are closed.
fn paint_chevron(
    painter: &mut Painter<'_>,
    bounds: Rect,
    direction: Direction,
    closed: bool,
    ink: dukui_render::color::Color,
) {
    let middle = Point::new(
        from_start(bounds, direction, INSET, CHEVRON - INSET) + (CHEVRON - INSET) / 2.0,
        bounds.center().y,
    );
    let mut chevron = Path::new();
    if closed {
        let (near, far) = match direction {
            Direction::LeftToRight => (middle.x - 1.5, middle.x + 2.0),
            Direction::RightToLeft => (middle.x + 1.5, middle.x - 2.0),
        };
        chevron.move_to(Point::new(near, middle.y - 3.5));
        chevron.line_to(Point::new(far, middle.y));
        chevron.line_to(Point::new(near, middle.y + 3.5));
    } else {
        chevron.move_to(Point::new(middle.x - 3.5, middle.y - 1.5));
        chevron.line_to(Point::new(middle.x, middle.y + 2.0));
        chevron.line_to(Point::new(middle.x + 3.5, middle.y - 1.5));
    }
    painter.stroke(&chevron, ink, &StrokeStyle::new(1.5).cap(Cap::Round).join(Join::Round));
}

/// Draws the icon `name` `start` from the start edge of `bounds`, in the
/// middle of its height, mirrored in a right-to-left window when it
/// points.
fn paint_icon(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    name: Option<&'static str>,
    bounds: Rect,
    start: f64,
    side: f64,
) {
    let Some(icon) = name.and_then(|name| cx.walk.env.icons.get(name)) else { return };
    let left = from_start(bounds, cx.direction(), start, side);
    let top = (bounds.center().y - side / 2.0).round();
    let place = Rect::new(Point::new(left, top), Size::new(side, side));
    if cx.direction() == Direction::RightToLeft && icon.mirrors() {
        painter.icon_mirrored(icon, place);
    } else {
        painter.icon(icon, place);
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests;

#[cfg(all(test, feature = "testing"))]
mod golden;
