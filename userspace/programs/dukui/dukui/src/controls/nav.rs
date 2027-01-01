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
//! A pane with a `nav_group(icon, title, [..])` is a tree that shows what
//! belongs to what, as the list of pages in Settings does. A group is a
//! heading with its icon, its name in bold and an arrow, which a press, or
//! Right and Left, opens and closes. Its rows stand under it on a thin
//! line, with no icons, and the row shown is a plate with an ember line at
//! its start (in high contrast the lit plate alone). The group of that row
//! is always open, and every group is while the whole tree fits the height
//! of the pane, or two thirds of it where the pane scrolls; in less room
//! the others are closed until the person opens them. What the person
//! opened or closed stays so.
//!
//! A list of many pages takes `.one_group_at_a_time()` instead: a press or
//! Enter on a group's name opens it and closes the one opened before; its
//! arrow, or Right, opens it and keeps it open. The group of a page that is
//! gone to opens, and may be closed like any other. A letter goes on to the
//! next row whose name begins with it. A `nav_item` beside the groups looks as they
//! do, and is a group that is its own page. The reader says a row with its
//! place in its group: "Taskbar, page 3 of 5 in Personalize". Such a pane
//! may be taller than its room, so it stands in a `scroll`, which gives it
//! no height: `nav_pane_within` tells it.
//!
//! A pane with no groups below `.control_size(ControlSize::Large)` is the
//! list of a window's few pages, as a game's Preferences and Statistics
//! have: high rows with larger icons and room around them, on the ground
//! of a pane, and the page shown on a plate with the same ember line.
//! `.beside(page)` makes such a window of a pane and the page it shows
//! (`pages`). `.beside_filling(page)` does the same for a page that scrolls
//! itself, with the pane that the system's tools have: rows between the
//! two sizes, on the ground of a pane with groups.
//!
//! In any pane, `.count(..)` puts a number at the end of a row, and
//! `.apart()` leaves room over it, where rows of another kind begin.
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
use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::gradient::Gradient;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use super::badge;
use super::canvas::{CanvasCx, Drawn};
use super::look::{LookState, Shown, Touch, at_start, from_start, paint_icon, same_act};
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::log;
use crate::render::Painter;
use crate::style::{ControlSize, Scheme};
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

/// In a pane with groups: the room between its edge and its rows, how far
/// the line under a group and the rows on it are set in, the least height
/// of a row, the room above a group, and the size of its arrow's place.
const GROUPED_PADDING: Size = Size::new(10.0, 12.0);
const LINE_AT: f64 = 14.0;
const ON_LINE: f64 = 25.0;
const GROUPED_ROW: f64 = 26.0;
const GROUP_GAP: f64 = 7.0;
const ARROW: f64 = 9.0;

/// How much of the tree a pane that scrolls shows at least while every
/// group is open: with less in sight, the page that the person looks for is
/// found sooner among the names of the groups.
const IN_SIGHT: f64 = 2.0 / 3.0;

/// The room between an icon and a name in such a pane, and between a
/// row's edge and the name in it.
const GROUPED_GAP: f64 = 8.0;
const GROUPED_INSET: f64 = 10.0;

/// In a pane of large rows: the room between its edge and its rows, a
/// row's height with the room above and below its plate, the size of an
/// icon, and the room between it and the name.
const LARGE_PADDING: Size = Size::new(10.0, 8.0);
const LARGE_ROW: f64 = 36.0;
const LARGE_AROUND: f64 = 1.5;
const LARGE_ICON: f64 = 20.0;
const LARGE_GAP: f64 = 9.0;

/// In the pane of a tool: the room between its edge and its rows, and a
/// row's height with the room above and below its plate. Its icon has the
/// size of any icon beside words, as far from the edge and from the name as
/// a large one.
const TOOL_PADDING: Size = Size::new(8.0, 10.0);
const TOOL_ROW: f64 = 30.0;
const TOOL_AROUND: f64 = 1.0;

/// Room over a row that `.apart()` sets off.
const APART: f64 = 9.0;

/// Room between a name and the count behind it.
const COUNT_GAP: f64 = 8.0;

/// The width of the line at the start of the row shown, and its color,
/// which is that of the active window's line on the taskbar.
const EMBER_WIDTH: f64 = 3.0;
const EMBER: &str = "#ffb866";

/// How round the corners of a row's plate are.
const PLATE_CORNER: f64 = 3.0;

/// How deep rows nest and how many a pane holds: a pane of a person's
/// folders has a handful of levels, and the limit keeps a runaway tree
/// from allocating without end.
const MOST_DEPTH: usize = 8;
const MOST_ROWS: usize = 1024;

/// Holds one row of a navigation pane, as `nav_item` and `nav_section` make it.
pub struct NavItem<V> {
    icon: Option<&'static str>,
    label: Text,
    value: Option<V>,
    /// It is a heading that opens and closes, which `nav_group` makes.
    group: bool,
    children: Vec<NavItem<V>>,
    /// What draws the icon, where it is a picture of the app's own.
    drawn: Option<Drawn>,
    /// What is shown lies deeper than its own page.
    deeper: bool,
    /// Room is left over it.
    apart: bool,
    /// The number at its end, and what the reader says for it.
    count: Option<(u32, Text)>,
}

impl<V> NavItem<V> {
    fn new(icon: Option<&'static str>, label: Text, value: Option<V>) -> NavItem<V> {
        NavItem {
            icon,
            label,
            value,
            group: false,
            children: Vec::new(),
            drawn: None,
            deeper: false,
            apart: false,
            count: None,
        }
    }
}

/// Makes a row of a navigation pane that shows the icon `icon` of the system's set and `label`, and
/// is chosen when the pane's value is `value`.
pub fn nav_item<V>(icon: &'static str, label: impl Into<Text>, value: V) -> NavItem<V> {
    NavItem::new(Some(icon), label.into(), Some(value))
}

/// Makes a header named `title` over the rows `items`, which are indented under it.
pub fn nav_section<V>(
    title: impl Into<Text>,
    items: impl IntoIterator<Item = NavItem<V>>,
) -> NavItem<V> {
    NavItem::new(None, title.into(), None).children(items)
}

/// A group named `title` with the icon `icon`, whose rows `items` stand
/// under it, without icons of their own. The person opens and closes it.
pub fn nav_group<V>(
    icon: &'static str,
    title: impl Into<Text>,
    items: impl IntoIterator<Item = NavItem<V>>,
) -> NavItem<V> {
    NavItem { group: true, ..NavItem::new(Some(icon), title.into(), None) }.children(items)
}

impl<V> NavItem<V> {
    /// Rows inside this one, which the person opens and closes: the pane
    /// becomes a tree.
    #[must_use]
    pub fn children(mut self, items: impl IntoIterator<Item = NavItem<V>>) -> NavItem<V> {
        self.children.extend(items);
        self
    }

    /// Draws `draw` in place of the icon, for rows that are told apart by
    /// pictures of the app's own, as a game's by their cards. `draw` gets a
    /// square canvas as large as the icon. As for a canvas's
    /// `.redraw_when`, it is drawn again when `key` changes.
    #[must_use]
    pub fn icon_drawn<K: PartialEq + Clone + 'static>(
        mut self,
        key: &K,
        draw: impl Fn(&mut Painter<'_>, &CanvasCx<'_, '_>) + 'static,
    ) -> NavItem<V> {
        self.drawn = Some(Drawn::new(key, draw));
        self
    }

    /// Whether the window shows a page that this row's page led to, as one
    /// thing of a list. The row stays marked, and a press on it goes back to
    /// its own page, where a press on a marked row does nothing else.
    #[must_use]
    pub fn deeper(mut self, is_deeper: bool) -> NavItem<V> {
        self.deeper = is_deeper;
        self
    }

    /// Shows `count` at the end of the row, such as how many pages there are
    /// or how many messages are new, and has the screen reader say `words`
    /// for it: "254 pages".
    #[must_use]
    pub fn count(mut self, count: u32, words: impl Into<Text>) -> NavItem<V> {
        self.count = Some((count, words.into()));
        self
    }

    /// Leaves room over the row, where rows of another kind begin that need
    /// no title.
    #[must_use]
    pub fn apart(mut self) -> NavItem<V> {
        self.apart = true;
        self
    }
}

/// A navigation pane, as [`nav_pane`] and [`nav_pane_within`] make it.
pub struct NavPane<C> {
    /// The command made for the value shown.
    gate: Act,
    metas: Rc<Vec<Meta>>,
    /// The height of the pane in a scroll, which its parent does not say.
    within: Option<f64>,
    /// The page beside it, and whether the page fills its room itself.
    page: Option<(Element<C>, bool)>,
    /// Where the app's code made it.
    made: MadeAt,
    /// It opens one group at a time.
    one_group: bool,
}

impl<C> NavPane<C> {
    /// Opens one group at a time, for a pane with `nav_group`s: a press on a
    /// group's name opens it and closes the one opened before, unless the
    /// person opened that one with its arrow, which keeps it.
    ///
    /// ```
    /// use dukui::SetsValue;
    /// use dukui::prelude::*;
    ///
    /// fn pages<C>(open: usize, show: fn(usize) -> C) -> Element<C>
    /// where
    ///     C: Commands + SetsValue<usize>,
    /// {
    ///     let sound = nav_item("audio-volume-high", Text::verbatim("Sound"), 0);
    ///     let system = nav_group("computer", Text::verbatim("System"), [sound]);
    ///     nav_pane(&open, show, [system]).one_group_at_a_time().into_element()
    /// }
    /// ```
    #[must_use]
    pub fn one_group_at_a_time(mut self) -> NavPane<C> {
        self.one_group = true;
        // No group is held open by the row shown.
        for meta in Rc::make_mut(&mut self.metas).iter_mut().filter(|meta| meta.group) {
            meta.holds_shown = false;
        }
        self
    }

    /// Sends the command that `make` gives for a row's value when the middle
    /// button presses the row, as to open its page in a window of its own.
    /// The value is of the type that the pane's rows have.
    ///
    /// ```
    /// use dukui::SetsValue;
    /// use dukui::prelude::*;
    ///
    /// fn pages<C>(open: usize, show: fn(usize) -> C, another: fn(usize) -> C) -> Element<C>
    /// where
    ///     C: Commands + SetsValue<usize>,
    /// {
    ///     let sound = nav_item("audio-volume-high", Text::verbatim("Sound"), 0);
    ///     nav_pane(&open, show, [sound]).on_middle_press(another).into_element()
    /// }
    /// ```
    #[must_use]
    pub fn on_middle_press<G, V>(mut self, make: impl Fn(V) -> G) -> NavPane<C>
    where
        C: Uses<G>,
        G: Commands,
        V: Clone + 'static,
    {
        let route = C::route();
        for meta in Rc::make_mut(&mut self.metas).iter_mut().filter(|meta| meta.act.is_some()) {
            if let Some(value) = meta.value.as_ref().and_then(|value| value.downcast_ref::<V>()) {
                meta.middle = Some(Act::new(Rc::new(make(value.clone())), route));
            }
        }
        self
    }

    /// Makes a window of pages: `page`, the one whose row is marked, stands
    /// beside the pane. It takes the rest of the window and scrolls where it
    /// is too long, and another page begins at its top. A window too narrow
    /// for both has the pages in a list above the page.
    ///
    /// ```
    /// use dukui::SetsValue;
    /// use dukui::prelude::*;
    ///
    /// #[derive(Clone, Copy, PartialEq)]
    /// enum Page {
    ///     Sound,
    ///     Controls,
    /// }
    ///
    /// fn window<C>(open: Page, show: fn(Page) -> C, page: Element<C>) -> Element<C>
    /// where
    ///     C: Commands + SetsValue<Page>,
    /// {
    ///     let rows = [
    ///         nav_item("audio-volume-high", Text::verbatim("Sound"), Page::Sound),
    ///         nav_item("input-gaming", Text::verbatim("Controls"), Page::Controls),
    ///     ];
    ///     nav_pane(&open, show, rows).beside(page).into_element()
    /// }
    /// ```
    #[must_use]
    pub fn beside(mut self, page: impl IntoElement<C>) -> NavPane<C> {
        self.page = Some((page.into_element(), false));
        self
    }

    /// Makes the window of a tool: like [`NavPane::beside`], but `page` gets
    /// all the room beside the pane, up to its edges, and scrolls itself. So
    /// a long text ([`rich_text`](crate::rich_text)), a list or a table
    /// takes `.height(Length::Fill)` and lays out only what is in view, and
    /// a bar over it stays where it is. Its room is at its top and its start,
    /// so that the scroll bar stands at the window's edge. A page that is a
    /// few controls is a `scroll` with its own padding.
    ///
    /// The pane has the rows of the system's tools, a little lower than those
    /// of `beside`.
    ///
    /// ```
    /// use dukui::SetsValue;
    /// use dukui::prelude::*;
    /// use dukui::rich::RichText;
    ///
    /// fn reader<C>(open: usize, show: fn(usize) -> C, text: &RichText) -> Element<C>
    /// where
    ///     C: Commands + SetsValue<usize>,
    /// {
    ///     let rows = [
    ///         nav_item("go-home", Text::verbatim("Start"), 0),
    ///         nav_item("utilities-terminal", Text::verbatim("Commands"), 1)
    ///             .apart()
    ///             .count(254, Text::verbatim("254 pages")),
    ///     ];
    ///     let page = rich_text(text)
    ///         .height(Length::Fill)
    ///         .padding(Inset::page().end(0.0).bottom(0.0));
    ///     nav_pane(&open, show, rows).beside_filling(page).into_element()
    /// }
    /// ```
    #[must_use]
    pub fn beside_filling(mut self, page: impl IntoElement<C>) -> NavPane<C> {
        self.page = Some((page.into_element(), true));
        self
    }

    /// The pane alone, which is a tool's or not.
    fn pane(&self, of_tool: bool) -> Element<C> {
        let metas = &self.metas;
        let tree = metas.iter().any(|meta| meta.opens);
        let grouped = metas.iter().any(|meta| meta.group);
        let looks = Looks { grouped, of_tool };
        let expansion = Rc::new(Expansion::default());
        // Rows are keyed, so the keyboard stays with its row when rows appear
        // or go above it. Rows of one name are told apart by their order.
        let mut namesakes: HashMap<String, usize> = HashMap::new();
        let rows: Vec<Element<C>> = metas
            .iter()
            .map(|meta| {
                let kind = RowKind {
                    meta: meta.clone(),
                    group: meta.parent.map(|at| metas[at].label.clone()).filter(|_| grouped),
                    tree,
                    looks,
                    gate: self.gate.clone(),
                    expansion: Rc::clone(&expansion),
                };
                let namesake = namesakes.entry(meta.key.clone()).or_default();
                *namesake += 1;
                Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
                    .key((meta.key.clone(), *namesake))
            })
            .collect();
        let pane = PaneKind {
            tree,
            grouped,
            within: self.within,
            one_group: self.one_group,
            gate: self.gate.clone(),
            metas: Rc::clone(metas),
            expansion,
        };
        let list = Element::new(Kind::Widget(Rc::new(pane)), rows, false);
        let region = RegionKind { looks, within: self.within };
        Element::new(Kind::Widget(Rc::new(region)), vec![list], false)
    }
}

impl<C> IntoElement<C> for NavPane<C> {
    fn into_element(mut self) -> Element<C> {
        let page = self.page.take();
        let pane = self.pane(page.as_ref().is_some_and(|(_, fills)| *fills));
        let shown = match page {
            None => pane,
            Some((page, fills)) => pages::window(pane, self.gate, &self.metas, page, fills),
        };
        shown.made(self.made)
    }
}

/// Shows a navigation pane with the rows `items`, the row of `value` marked. Choosing a row sends
/// the command `make` gives for its value.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn nav_pane<C, G, V>(
    value: &V,
    make: impl Fn(V) -> G,
    items: impl IntoIterator<Item = NavItem<V>>,
) -> NavPane<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<V>,
    V: Clone + PartialEq + 'static,
{
    pane(None, value, make, items)
}

/// [`nav_pane`] in a `scroll` that is `height` high, which `responsive`
/// gives: the pane is at least as high, and closes its groups when they do
/// not all fit in it.
///
/// # Panics
///
/// As [`nav_pane`].
#[track_caller]
pub fn nav_pane_within<C, G, V>(
    height: f64,
    value: &V,
    make: impl Fn(V) -> G,
    items: impl IntoIterator<Item = NavItem<V>>,
) -> NavPane<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<V>,
    V: Clone + PartialEq + 'static,
{
    pane(Some(height), value, make, items)
}

/// A pane that knows its height as `within`, if its parent does not say it.
#[track_caller]
fn pane<C, G, V>(
    within: Option<f64>,
    value: &V,
    make: impl Fn(V) -> G,
    items: impl IntoIterator<Item = NavItem<V>>,
) -> NavPane<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<V>,
    V: Clone + PartialEq + 'static,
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
    for meta in metas.iter().filter(|meta| meta.takes_keys()) {
        *counts.entry(group_of(meta)).or_default() += 1;
    }
    let mut places: HashMap<Option<usize>, usize> = HashMap::new();
    for meta in &mut metas {
        if meta.takes_keys() {
            let group = group_of(meta);
            let place = places.entry(group).or_default();
            *place += 1;
            meta.position = (*place, counts.get(&group).copied().unwrap_or(*place));
        }
    }
    let metas = Rc::new(metas);
    NavPane { gate, metas, within, page: None, made: MadeAt::here(), one_group: false }
}

/// Adds `item` and the rows inside it to `out`, in the order they show,
/// and stops at the most rows and levels a pane has, marking `cut` when
/// it leaves a row out.
fn flatten<V: Clone + PartialEq + 'static>(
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
        drawn: item.drawn,
        label: item.label,
        act: item.value.as_ref().map(act_of),
        value: item.value.clone().map(|value| Rc::new(value) as Rc<dyn Any>),
        middle: None,
        selected: item.value.as_ref().is_some_and(|own| own == current),
        deeper: item.deeper,
        apart: item.apart,
        count: item.count,
        opens: !item.children.is_empty() && (item.value.is_some() || item.group),
        group: item.group,
        holds_shown: false,
        position: (0, 0),
    });
    for child in item.children {
        flatten(child, Some(at), depth + 1, current, act_of, out, cut);
    }
    out[at].holds_shown = out[at + 1..].iter().any(|within| within.selected);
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
    drawn: Option<Drawn>,
    label: Text,
    /// What choosing the row sends; none for a header.
    act: Option<Act>,
    /// The row's value, for `.on_middle_press`.
    value: Option<Rc<dyn Any>>,
    /// What a press of the middle button sends.
    middle: Option<Act>,
    selected: bool,
    /// Choosing it goes somewhere though it is marked.
    deeper: bool,
    /// Room is left over it.
    apart: bool,
    /// The number at its end, and what the reader says for it.
    count: Option<(u32, Text)>,
    /// The row has rows inside it that the person opens and closes.
    opens: bool,
    /// It is a group's heading.
    group: bool,
    /// A row inside it is the one shown.
    holds_shown: bool,
    /// Its place among the rows that can be chosen, from 1, and their
    /// number.
    position: (usize, usize),
}

impl Meta {
    /// Whether the keys stop at it: it is no header.
    fn takes_keys(&self) -> bool {
        self.act.is_some() || self.group
    }

    /// Whether the person opens and closes it: the group of the row shown
    /// stays open.
    fn may_close(&self) -> bool {
        self.opens && !(self.group && self.holds_shown)
    }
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

/// What a pane is, which its rows look by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Looks {
    /// It has groups.
    grouped: bool,
    /// It is the pane of a tool.
    of_tool: bool,
}

/// How large the rows of a pane without groups are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Rows {
    /// As high as a line of words.
    #[default]
    Line,
    /// Those of a tool.
    Tool,
    /// Those of a window's few pages.
    Large,
}

impl Looks {
    /// The rows at the size `size` of controls.
    fn rows(self, size: ControlSize) -> Rows {
        match size {
            _ if self.grouped => Rows::Line,
            ControlSize::Large | ControlSize::Scene => Rows::Large,
            _ if self.of_tool => Rows::Tool,
            _ => Rows::Line,
        }
    }
}

/// The landmark around a pane: its ground, and the line along its end.
#[derive(Clone, Copy)]
struct RegionKind {
    looks: Looks,
    within: Option<f64>,
}

impl ElementKind for RegionKind {
    fn name(&self) -> &'static str {
        "nav_pane"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RegionWidget { kind: *self, rows: Rows::default() })
    }
}

struct RegionWidget {
    kind: RegionKind,
    rows: Rows,
}

impl AnyWidget for RegionWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<RegionKind>() else { return };
        if (kind.looks, kind.within) != (self.kind.looks, self.kind.within) {
            self.kind = *kind;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.rows = self.kind.looks.rows(cx.control_size());
        let padding = match self.rows {
            _ if self.kind.looks.grouped => GROUPED_PADDING,
            Rows::Line => PADDING,
            Rows::Tool => TOOL_PADDING,
            Rows::Large => LARGE_PADDING,
        };
        let inside = Constraints {
            min: Size::new(0.0, 0.0),
            max: Size::new(
                (room.max.width - 2.0 * padding.width - 1.0).max(0.0),
                (room.max.height - 2.0 * padding.height).max(0.0),
            ),
        };
        let list = cx.measure(0, inside);
        cx.place(0, Point::new(padding.width, padding.height), list);
        let width = if room.max.width.is_finite() {
            room.max.width
        } else {
            list.width + 2.0 * padding.width + 1.0
        };
        let height = if room.max.height.is_finite() {
            room.max.height
        } else {
            (list.height + 2.0 * padding.height).max(self.kind.within.unwrap_or(0.0))
        };
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        if self.kind.looks.grouped || self.rows == Rows::Tool {
            paint_ground(cx, painter, bounds);
        } else {
            let ground = if self.rows == Rows::Large { Token::Pane } else { Token::Background };
            painter.fill(&bounds, cx.color(ground));
        }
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
    /// It has groups.
    grouped: bool,
    /// The height of the pane, when its parent does not give it.
    within: Option<f64>,
    /// It opens one group at a time.
    one_group: bool,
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
        let mut widget = PaneWidget {
            kind: self.clone(),
            shown: Shown::of(cx.env, &self.gate),
            closed: HashSet::new(),
            groups: HashMap::new(),
            open: None,
            kept: HashSet::new(),
            selected: None,
            words: Vec::new(),
            fits: true,
            places: Vec::new(),
        };
        widget.read(cx.env);
        Box::new(widget)
    }
}

struct PaneWidget {
    kind: PaneKind,
    shown: Shown,
    /// The rows that are closed, by key: the pane's own state, which the
    /// rows of each view read through the view's `Expansion`.
    closed: HashSet<String>,
    /// The groups that the person opened or closed, by key, and whether
    /// each is open since.
    groups: HashMap<String, bool>,
    /// In a pane of one group at a time: the group that a press or the page
    /// gone to opened, and those that the person keeps open, by key.
    open: Option<String>,
    kept: HashSet<String>,
    /// The key of the row shown, so that its group opens when it changes.
    selected: Option<String>,
    /// The rows' names, which a letter is looked for in.
    words: Vec<String>,
    /// Whether enough of the tree fits the pane's height for every group to
    /// be open.
    fits: bool,
    /// Where the last layout put each row; none for one that is hidden.
    places: Vec<Option<Rect>>,
}

impl PaneWidget {
    /// Whether the row at `at` is closed.
    fn is_closed(&self, at: usize) -> bool {
        let meta = &self.kind.metas[at];
        if !meta.group {
            return self.closed.contains(&meta.key);
        }
        if self.kind.one_group {
            return self.open.as_ref() != Some(&meta.key) && !self.kept.contains(&meta.key);
        }
        !meta.holds_shown && !self.groups.get(&meta.key).copied().unwrap_or(self.fits)
    }

    fn publish(&self) {
        let metas = &self.kind.metas;
        let closed = (0..metas.len()).filter(|at| metas[*at].opens && self.is_closed(*at));
        let closed = closed.map(|at| metas[at].key.clone()).collect();
        self.kind.expansion.closed.replace(closed);
    }

    /// Reads what the rows are called, and opens the group of a row that
    /// has just become the one shown.
    fn read(&mut self, env: &Env) {
        let metas = &self.kind.metas;
        self.words = metas.iter().map(|meta| env.text(&meta.label)).collect();
        let shown = metas.iter().find(|meta| meta.selected);
        let key = shown.map(|meta| meta.key.clone());
        if key != self.selected {
            if let Some(group) = shown.and_then(|meta| meta.parent) {
                self.open = Some(metas[group].key.clone());
            }
            self.selected = key;
        }
    }

    /// Whether every row fits in `height` with every group open, or enough of
    /// them in a pane that scrolls, once each row is measured in `room`.
    fn all_fit(&self, cx: &mut LayoutCx<'_>, room: Constraints, height: f64) -> bool {
        let share = if self.kind.within.is_some() { IN_SIGHT } else { 1.0 };
        let mut down = 0.0;
        for at in 0..cx.len() {
            down += cx.measure(at, room).height;
            if at > 0 && self.kind.metas[at].parent.is_none() {
                down += GROUP_GAP;
            }
        }
        down * share <= height
    }

    /// Opens or closes the row at `at`. A group that `keeps` is opened with
    /// stays open when another is pressed.
    fn flip(&mut self, at: usize, keeps: bool, cx: &mut EventCx<'_>) {
        let meta = &self.kind.metas[at];
        if !meta.may_close() {
            return;
        }
        let key = meta.key.clone();
        if meta.group && self.kind.one_group {
            if !self.is_closed(at) {
                self.kept.remove(&key);
                self.open.take_if(|open| *open == key);
            } else if keeps {
                self.kept.insert(key);
            } else {
                self.open = Some(key);
            }
        } else if meta.group {
            let open = self.is_closed(at);
            self.groups.insert(key, open);
        } else if !self.closed.remove(&key) {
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
            .filter(|at| self.kind.metas[*at].takes_keys())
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
        self.groups.retain(|key, _| keys.contains(key));
        self.kept.retain(|key| keys.contains(key));
        self.read(cx.env);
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
        if self.kind.grouped {
            let height = self
                .kind
                .within
                .map_or(room.max.height, |height| (height - 2.0 * GROUPED_PADDING.height).max(0.0));
            self.fits = !self.kind.one_group && self.all_fit(cx, row, height);
            self.publish();
        }
        self.places = vec![None; cx.len()];
        let mut down = 0.0;
        let mut widest: f64 = 0.0;
        for at in 0..cx.len() {
            if !self.kind.expansion.shows(&self.kind.metas, at) {
                continue;
            }
            let size = cx.measure(at, row);
            if self.kind.grouped {
                if self.kind.metas[at].parent.is_none() && down > 0.0 {
                    down += GROUP_GAP;
                }
            } else if self.kind.metas[at].apart && down > 0.0 {
                down += APART;
            } else if self.kind.metas[at].act.is_none() && down > 0.0 {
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
        if self.kind.grouped {
            self.paint_lines(cx, painter);
        }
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
                    let meta = &self.kind.metas[*row];
                    let pressed =
                        |place: Rect| meta.group || chevron_of(place, cx.direction()).contains(at);
                    meta.opens
                        && self.places[*row]
                            .is_some_and(|place| place.contains(at) && pressed(place))
                });
                let Some(hit) = hit else { return Handled::No };
                let arrow = self.places[hit]
                    .is_some_and(|place| arrow_of(place, cx.direction()).contains(at));
                self.flip(hit, arrow, cx);
                Handled::Yes
            }
            Event::Key(key) if key.phase() == KeyPhase::Down => {
                let held = key.modifiers();
                if held.control || held.alt || held.logo || held.shift {
                    return Handled::No;
                }
                if self.kind.one_group
                    && let Key::Character(typed) = key.key()
                {
                    return self.letter(cx, typed);
                }
                self.key(cx, key.key())
            }
            Event::Action(action @ (Action::Expand | Action::Collapse)) => {
                let Some(row) = cx.via_child() else { return Handled::No };
                let opens = *action == Action::Expand;
                if self.kind.metas[row].opens && opens == self.is_closed(row) {
                    self.flip(row, true, cx);
                }
                Handled::Yes
            }
            Event::Action(Action::Default) => {
                let Some(row) = cx.via_child().filter(|row| self.kind.metas[*row].group) else {
                    return Handled::No;
                };
                self.flip(row, false, cx);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(if self.kind.tree { Role::Tree } else { Role::List });
        // The app names the pane around it, not these rows.
        if !self.kind.tree {
            node.set_name(Text::message("dukui-nav-pages"));
        }
        if let Some(reason) = &self.shown.reason
            && !self.shown.available
        {
            node.set_disabled(reason.clone());
        }
    }
}

impl PaneWidget {
    /// Draws the line that the rows of each open group stand on.
    fn paint_lines(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let metas = &self.kind.metas;
        let ink = cx.color_named("link").with_alpha(if cx.high_contrast() { 1.0 } else { 0.32 });
        for (at, meta) in metas.iter().enumerate().filter(|(_, meta)| meta.group) {
            let own = (at + 1..metas.len()).take_while(|row| metas[*row].depth > meta.depth);
            let places: Vec<Rect> = own.filter_map(|row| self.places[row]).collect();
            let (Some(first), Some(last)) = (places.first(), places.last()) else { continue };
            let left = from_start(cx.bounds(), cx.direction(), LINE_AT, 1.0);
            let line = Rect::new(
                Point::new(left, cx.bounds().top() + first.top()),
                Size::new(1.0, last.bottom() - first.top()),
            );
            painter.fill(&line, ink);
        }
    }
}

/// Draws the ground of a pane with groups and of a tool's: the blue of the window's frame
/// that falls off toward the page, in the dark scheme.
fn paint_ground(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
    if cx.scheme() != Scheme::Dark {
        painter.fill(&bounds, cx.color(Token::Pane));
        return;
    }
    let (near, far) = match cx.direction() {
        Direction::LeftToRight => (bounds.left(), bounds.right()),
        Direction::RightToLeft => (bounds.right(), bounds.left()),
    };
    let across = |x: f64| Point::new(x, bounds.center().y);
    let stops = [(0.0, Color::hex("#2c5b92")), (1.0, Color::hex("#1c314f"))];
    painter.fill(&bounds, Gradient::linear(across(near), across(far), stops));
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
    /// Goes to the next row after the one the keys are on whose name begins
    /// with `typed`, around the end of the pane.
    fn letter(&self, cx: &mut EventCx<'_>, typed: &str) -> Handled {
        let Some(from) = cx.via_child() else { return Handled::No };
        let typed = typed.to_lowercase();
        if typed.trim().is_empty() {
            return Handled::No;
        }
        let reachable = self.reachable();
        let later = reachable.iter().filter(|at| **at > from);
        let around = later.chain(reachable.iter().filter(|at| **at < from));
        let mut found = around.filter(|at| self.words[**at].to_lowercase().starts_with(&typed));
        let Some(next) = found.next() else { return Handled::No };
        cx.focus_child(*next);
        Handled::Yes
    }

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
            Named::Enter | Named::Space if self.kind.metas[from].group => {
                self.flip(from, false, cx);
                Handled::Yes
            }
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
                if self.is_closed(from) {
                    self.flip(from, true, cx);
                } else if let Some(child) =
                    reachable.iter().find(|at| self.kind.metas[**at].parent == Some(from))
                {
                    cx.focus_child(*child);
                }
                Handled::Yes
            }
            name if self.kind.tree && name == closes => {
                let meta = &self.kind.metas[from];
                if meta.may_close() && !self.is_closed(from) {
                    self.flip(from, false, cx);
                    return Handled::Yes;
                }
                let Some(parent) =
                    meta.parent.filter(|parent| self.kind.metas[*parent].takes_keys())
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
    /// The name of the group it is in, in a pane with groups.
    group: Option<Text>,
    /// The pane has rows to open, so every row leaves room for a chevron.
    tree: bool,
    looks: Looks,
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
    /// The row's icon, if the set has it.
    icon: Option<&'static str>,
    /// The name it asked for where the set lacks it, which the log has told.
    icon_missed: Option<&'static str>,
    /// How large the icon is drawn.
    icon_side: f64,
    rows: Rows,
    count: Option<Arc<Laid>>,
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
            icon_missed: None,
            icon_side: 0.0,
            rows: Rows::default(),
            count: None,
        };
        widget.read(env);
        widget
    }

    fn read(&mut self, env: &Env) {
        self.words = env.text(&self.kind.meta.label);
        self.shown = Shown::of(env, &self.kind.gate);
        let icon = self.kind.meta.icon.filter(|_| !self.is_bare());
        let found = icon.filter(|name| env.icons.get(name).is_some());
        if let Some(name) = icon.filter(|_| found.is_none() && self.icon_missed != icon) {
            // `icon(..)` panics for such a name, and a row does not: a folder's
            // icon may come from what the person's files are.
            log::debug(format_args!(
                "the navigation row {:?} has no icon: the set has none named {name:?}",
                self.words
            ));
        }
        self.icon_missed = icon.filter(|_| found.is_none());
        self.icon = found;
    }

    fn is_header(&self) -> bool {
        !self.kind.meta.takes_keys()
    }

    /// Whether it stands beside the groups, in a pane that has any.
    fn is_heading(&self) -> bool {
        self.kind.looks.grouped && self.kind.meta.parent.is_none()
    }

    /// Whether it is the row shown, in a pane that has the ember line there.
    fn is_marked(&self) -> bool {
        self.kind.meta.selected && self.is_roomy()
    }

    /// Whether the row has more height than a line of words.
    fn is_roomy(&self) -> bool {
        self.kind.looks.grouped || self.rows != Rows::Line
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
        if self.is_heading() {
            return GROUPED_GAP - 1.0;
        }
        if self.kind.looks.grouped {
            return ON_LINE + GROUPED_INSET + INDENT * (self.kind.meta.depth - 1) as f64;
        }
        let chevron = if self.kind.tree { CHEVRON } else { 0.0 };
        let inset = if self.rows == Rows::Line { INSET } else { GROUPED_INSET };
        inset + INDENT * self.kind.meta.depth as f64 + chevron
    }
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<RowKind>() else { return };
        let (words, icon) = (self.words.clone(), self.icon);
        let (selected, available) = (self.kind.meta.selected, self.shown.available);
        let (tree, position) = (self.kind.tree, self.kind.meta.position);
        let recounted = kind.meta.count != self.kind.meta.count;
        let relooked = kind.looks != self.kind.looks;
        let acted = match (&kind.meta.act, &self.kind.meta.act) {
            (Some(new), Some(old)) => !same_act(new, old),
            (None, None) => false,
            _ => true,
        };
        if !Drawn::same(kind.meta.drawn.as_ref(), self.kind.meta.drawn.as_ref()) {
            cx.repaint();
        }
        self.kind = kind.clone();
        self.read(cx.env);
        // The row shown has its name in another weight in a pane with groups
        // and in one of large rows.
        let weighed = selected != self.kind.meta.selected && self.is_roomy();
        let reshaped = icon != self.icon || tree != self.kind.tree || relooked;
        if words != self.words || recounted || reshaped || weighed {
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
        self.rows = self.kind.looks.rows(cx.control_size());
        self.icon_side = match self.rows {
            _ if self.kind.looks.grouped => cx.icon_size() + 2.0,
            Rows::Large => LARGE_ICON,
            Rows::Line | Rows::Tool => cx.icon_size(),
        };
        let side = if self.shows_icon() { self.icon_side } else { 0.0 };
        let mut height = cx.token_size("control-size.row").max(side);
        if self.kind.looks.grouped {
            height = height.max(GROUPED_ROW);
        } else if !self.is_header() {
            height = height.max(match self.rows {
                Rows::Line => 0.0,
                Rows::Tool => TOOL_ROW,
                Rows::Large => LARGE_ROW,
            });
        }
        let icon = if self.shows_icon() { self.icon_side + self.icon_gap() } else { 0.0 };
        let start = self.indent() + icon;
        self.count = self.kind.meta.count.as_ref().map(|(count, _)| {
            cx.line(&cx.env().text(&badge::words(*count)), &TextStyle::caption(), None)
        });
        let count = self
            .count
            .as_ref()
            .map_or(0.0, |laid| COUNT_GAP + laid.size().width + self.count_end() - INSET);
        let end = count + if self.kind.meta.group { ARROW + 2.0 * INSET } else { INSET };
        let available = room.max.width.is_finite().then(|| (room.max.width - start - end).max(0.0));
        let marked = self.is_marked();
        let style = if self.is_heading() {
            TextStyle::body().weight(Weight::Bold)
        } else if self.is_header() || marked {
            TextStyle::body().weight(Weight::Semibold)
        } else {
            TextStyle::body()
        };
        let laid = cx.line(&self.words, &style, available);
        let width = start + laid.size().width + end;
        if self.is_roomy() {
            // Large text is higher than the least a row has.
            height = height.max(laid.size().height);
        }
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| {
            let state = LookState {
                hovered: self.touch.hovered && self.shown.available,
                selected: self.kind.meta.selected && !self.is_header(),
                ..LookState::default()
            };
            if !self.is_header() {
                let plate = self.plate(bounds, direction);
                cx.item(painter, state, plate);
                if self.is_marked() {
                    paint_ember(cx, painter, plate);
                }
            }
            let ink = cx.item_ink(state);
            if self.kind.meta.group {
                paint_arrow(painter, bounds, direction, self.expansion_closed(), ink);
            } else if self.kind.meta.opens {
                paint_chevron(painter, bounds, direction, self.expansion_closed(), ink);
            }
            let mut start = self.indent();
            if self.shows_icon() {
                let place = at_start(bounds, direction, start, self.icon_side);
                match (&self.kind.meta.drawn, self.icon) {
                    (Some(drawn), _) => drawn.paint(cx, painter, place),
                    (None, Some(icon)) => paint_icon(cx, painter, icon, place),
                    (None, None) => {}
                }
                start += self.icon_side + self.icon_gap();
            }
            let Some(laid) = &self.text else { return };
            let x = from_start(bounds, direction, start, laid.size().width);
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            laid.paint(painter, Point::new(x, top), ink, Antialias::Gray);
            if let Some(count) = &self.count {
                let size = count.size();
                let start = bounds.width() - self.count_end() - size.width;
                let x = from_start(bounds, direction, start, size.width);
                let top = bounds.top() + ((bounds.height() - size.height) / 2.0).round();
                let ink = if state.selected { ink } else { cx.color(Token::Muted) };
                count.paint(painter, Point::new(x, top), ink, Antialias::Gray);
            }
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
        if let Event::Pointer(pointer) = event
            && pointer.phase() == PointerPhase::Down
            && pointer.button() == Some(PointerButton::Middle)
            && self.shown.available
            && let Some(act) = &self.kind.meta.middle
        {
            cx.send(act.clone());
            return Handled::Yes;
        }
        // The pane opens and closes a group.
        if self.kind.meta.group {
            if self.touch.event(event, cx.size()).is_some_and(|touched| touched.changed) {
                cx.repaint();
            }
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
            && (!self.kind.meta.selected || self.kind.meta.deeper)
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
        match &self.kind.group {
            Some(group) => {
                let (place, count) = meta.position;
                let words = Text::message("dukui-nav-page")
                    .arg("place", place)
                    .arg("count", count)
                    .arg("group", group.clone());
                node.set_description(words);
            }
            None => node.set_position(meta.position.0, meta.position.1),
        }
        if let Some((_, words)) = &meta.count {
            node.add_to_description([words.clone()]);
        }
        if self.kind.tree {
            node.set_level(meta.depth + 1);
        }
        if meta.selected {
            node.set_state(State::Selected);
        }
        if meta.opens {
            node.set_state(if self.closed() { State::Collapsed } else { State::Expanded });
            if meta.may_close() {
                node.add_action(if self.closed() { Action::Expand } else { Action::Collapse });
            }
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ if meta.group && !meta.may_close() => {}
            _ => node.add_action(Action::Default),
        }
    }
}

impl RowWidget {
    /// Whether an icon stands before its name.
    fn shows_icon(&self) -> bool {
        self.icon.is_some() || (self.kind.meta.drawn.is_some() && !self.is_bare())
    }

    /// Whether it is on a group's line, where a row has no icon.
    fn is_bare(&self) -> bool {
        self.kind.looks.grouped && self.kind.meta.parent.is_some()
    }

    /// The room between its icon and its name.
    fn icon_gap(&self) -> f64 {
        match self.rows {
            _ if self.kind.looks.grouped => GROUPED_GAP,
            Rows::Line => INSET,
            Rows::Tool | Rows::Large => LARGE_GAP,
        }
    }

    /// The room between the row's end and its count.
    fn count_end(&self) -> f64 {
        if self.is_roomy() { GROUPED_INSET } else { INSET }
    }

    /// Where its plate is: a row on a group's line leaves the line free, and
    /// a large row and a tool's a little room above and below.
    fn plate(&self, bounds: Rect, direction: Direction) -> Rect {
        let around = match self.rows {
            Rows::Line => 0.0,
            Rows::Tool => TOOL_AROUND,
            Rows::Large => LARGE_AROUND,
        };
        if around > 0.0 {
            let top = Point::new(bounds.left(), bounds.top() + around);
            let height = bounds.height() - 2.0 * around;
            return Rect::new(top, Size::new(bounds.width(), height));
        }
        if !self.kind.looks.grouped || self.is_heading() {
            return bounds;
        }
        let width = (bounds.width() - ON_LINE).max(0.0);
        let left = from_start(bounds, direction, ON_LINE, width);
        Rect::new(Point::new(left, bounds.top()), Size::new(width, bounds.height()))
    }
}

/// Draws the line at the start of the plate `plate` of the row shown. High
/// contrast lights the whole row, so a line there would be a cut-off start.
fn paint_ember(cx: &PaintCx<'_>, painter: &mut Painter<'_>, plate: Rect) {
    if cx.high_contrast() {
        return;
    }
    let left = from_start(plate, cx.direction(), 0.0, EMBER_WIDTH);
    let line = Rect::new(Point::new(left, plate.top()), Size::new(EMBER_WIDTH, plate.height()));
    let color = Color::hex(EMBER);
    let outline = RoundedRect::new(plate, PLATE_CORNER);
    painter.clip(&outline, |painter| painter.fill(&line, color));
}

/// Where a press on a group's arrow counts, at the end of its row.
fn arrow_of(place: Rect, direction: Direction) -> Rect {
    let width = ARROW + 2.0 * INSET;
    let left = from_start(place, direction, place.width() - width, width);
    Rect::new(Point::new(left, place.top()), Size::new(width, place.height()))
}

/// Draws a group's arrow at the end of its row: down while it is open, and
/// along the reading direction while it is closed.
fn paint_arrow(
    painter: &mut Painter<'_>,
    bounds: Rect,
    direction: Direction,
    closed: bool,
    ink: Color,
) {
    let left = from_start(bounds, direction, bounds.width() - INSET - ARROW, ARROW);
    let middle = Point::new(left + ARROW / 2.0, bounds.center().y);
    let ink = ink.with_alpha(0.75);
    paint_chevron_at(painter, middle, direction, closed, ink);
}

/// Draws a chevron that points at the row's contents while they show
/// below it, and along the reading direction while they are closed.
fn paint_chevron(
    painter: &mut Painter<'_>,
    bounds: Rect,
    direction: Direction,
    closed: bool,
    ink: Color,
) {
    let middle = Point::new(
        from_start(bounds, direction, INSET, CHEVRON - INSET) + (CHEVRON - INSET) / 2.0,
        bounds.center().y,
    );
    paint_chevron_at(painter, middle, direction, closed, ink);
}

fn paint_chevron_at(
    painter: &mut Painter<'_>,
    middle: Point,
    direction: Direction,
    closed: bool,
    ink: Color,
) {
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

mod pages;

#[cfg(all(test, feature = "testing"))]
mod pages_tests;

#[cfg(all(test, feature = "testing"))]
mod tests;

#[cfg(all(test, feature = "testing"))]
mod golden;

#[cfg(all(test, feature = "testing"))]
mod tool_tests;
