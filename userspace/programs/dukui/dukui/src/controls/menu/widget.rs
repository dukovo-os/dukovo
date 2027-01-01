// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widgets of an open menu: the menu, a column of items that is one
//! stop of the keyboard whose arrows move among the items, and the item,
//! which runs its command, opens its submenu, or draws a line or a
//! heading.
//!
//! The menu takes what no item does: Left and Right between the menus of
//! a bar or back out of a submenu, Home and End, the letter of an access
//! key with Alt held, and typed letters, which move to the next item that
//! starts with them. A submenu opens by a press, by the arrow that points
//! to it, or once the pointer has been on its item for [`REST`], and closes
//! when the pointer has been on another item for as long. An item that runs closes the whole chain through the
//! menus' [`Link`]; the element that opened them stops answering a
//! surface, and the window gives the focus back. A submenu is the item's
//! own surface, placed against the item. A menu higher than its room
//! scrolls (`rolls.rs`). When a menu draws or answers
//! wrongly, check the item's `spec` against `make.rs` first.

use std::any::Any;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use super::opener::asks_for_menu;
use super::panel::{Entries, Panel, VERSIONS_PER_OPEN};
use super::rolls::{STRIP, strips};
use super::slide::{self, Slide};
use super::spec::{Ask, Beside, Check, Link, Mark, Placed, Spec};
use crate::CommandState;
use crate::access::{self, Action, Role, State};
use crate::access_keys::{self, AccessKey};
use crate::command::{AnyCommand, label_message};
use crate::controls::look::{Shown, Touch, from_start, in_the_middle, paint_icon, underline};
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::i18n::Translations;
use crate::i18n::pieces::starts_with;
use crate::keymap;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, KeyPhase,
    LayoutCx, PaintCx, PointerPhase, PopupEvent, Surface, SurfaceKind, UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::window_tree::floating::paint_shadow;

/// How high an item is.
const ROW: f64 = 25.0;
/// Room around the items, inside the menu's edge.
const PAD: f64 = 4.0;
/// How much of an item that cannot run shows, as of a button that cannot.
const DIMMED: f32 = 0.6;
/// The room before a label for a check mark, a dot or an icon.
const MARK: f64 = 24.0;

/// How large an item's icon is drawn, in the room for its mark.
const ICON: f64 = 16.0;
/// How high the row of icons is, how wide each of its places is at the
/// least, and how large the icons are.
const TILE_ROW: f64 = 30.0;
const TILE: f64 = 36.0;
const TILE_ICON: f64 = 18.0;
/// How far the line between the marks and the labels is from the labels.
const RULE: f64 = 3.0;
/// The room at the end of an item for a submenu's arrow.
const ARROW: f64 = 20.0;
/// The room between a label and its shortcut.
const GAP: f64 = 24.0;
/// The room beside an item's text.
const INSET: f64 = 8.0;
/// The widest an item's label may be before it is cut.
const MOST: f64 = 480.0;
/// The height of a separator.
const LINE: f64 = 9.0;
/// How long the pointer is on an item before the item's submenu opens, and
/// another's that is open closes: long enough to cross an item on the way
/// into the submenu, and short enough not to be waited for.
const REST: Duration = Duration::from_millis(250);
/// How long typed letters wait for the next one before they start over.
const PAUSE: Duration = Duration::from_secs(1);

/// The element of the menu of `specs`, whose items share `link`. `top`
/// is a menu a bar, a button or a context menu opens, whose Left and
/// Right go to the bar.
pub(crate) fn content(specs: &[Spec], link: &Rc<Link>, t: &Translations, top: bool) -> Rc<Node> {
    let labels: Vec<String> = specs.iter().map(|spec| spec.label(t)).collect();
    let written: Vec<Option<String>> = specs
        .iter()
        .map(|spec| match spec {
            Spec::Command { act, .. } => t.attribute(&label_message(&*act.command), "access-key"),
            _ => None,
        })
        .collect();
    let given: Vec<access_keys::Label<'_>> = labels
        .iter()
        .zip(&written)
        .map(|(words, written)| access_keys::Label { words, written: written.as_deref() })
        .collect();
    let keys = access_keys::assign(&given);
    let slots: Vec<Slot> = specs
        .iter()
        .zip(labels.iter().zip(&keys))
        .map(|(spec, (label, key))| Slot {
            label: label.clone(),
            key: key.as_ref().map(|key| key.key),
            selectable: match spec {
                Spec::Separator | Spec::Heading(_) | Spec::Group { .. } => false,
                Spec::Command { state: Some(state), .. }
                | Spec::Standard { state: Some(state), .. } => state.is_available(),
                _ => true,
            },
            tile: spec.is_tile(),
        })
        .collect();
    // What a person most often wants is the first line, as opening a file is,
    // and a row of icons over it is one step up.
    let begins = slots
        .first()
        .filter(|first| first.tile)
        .and_then(|_| slots.iter().position(|slot| slot.selectable && !slot.tile));
    let slots = Rc::new(slots);
    let mut seen = HashMap::new();
    let items: Vec<Element<()>> = specs
        .iter()
        .zip(labels.iter().zip(keys))
        .enumerate()
        .map(|(index, (spec, (label, access)))| {
            let kind = ItemKind {
                spec: spec.clone(),
                label: label.clone(),
                access,
                index,
                link: Rc::clone(link),
                slots: Rc::clone(&slots),
            };
            let (name, words) = identity(spec, label);
            let occurrence = seen.entry((name, words.clone())).or_insert(0_usize);
            *occurrence += 1;
            // An item with the focus is lit, as the one under the pointer is.
            // A ring around it would lie over its neighbors and the menu's
            // edge.
            Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
                .modified(|m| {
                    m.own_ring = true;
                    m.initial_focus = begins == Some(index);
                })
                .key((name, words, *occurrence))
        })
        .chain(strips(link))
        .collect();
    let kind = MenuKind { link: Rc::clone(link), top, slots };
    Element::new(Kind::Widget(Rc::new(kind)), items, false).node
}

/// What an item is known by while its menu is built again, so that the
/// focus and an open submenu stay with it when entries appear or go above:
/// its command and its words. A standard command's words follow what is
/// done ("Undo Typing"), so its command alone names it.
fn identity(spec: &Spec, label: &str) -> (&'static str, String) {
    match spec {
        Spec::Command { act, .. } => (act.command.id(), label.to_owned()),
        Spec::Standard { standard, .. } => (standard.id(), String::new()),
        Spec::Submenu { .. } | Spec::Lazy { .. } => ("submenu", label.to_owned()),
        Spec::Separator => ("separator", String::new()),
        Spec::Heading(_) => ("heading", label.to_owned()),
        Spec::Group { .. } => ("group", String::new()),
        Spec::Details { .. } => ("details", String::new()),
    }
}

/// What a menu knows of an item to find it by letters.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Slot {
    label: String,
    key: Option<char>,
    selectable: bool,
    /// It stands in a row of icons with those beside it that do too.
    tile: bool,
}

/// The row of icons that the item `at` stands in, or the item alone.
fn row_of(slots: &[Slot], at: usize) -> Range<usize> {
    if !slots[at].tile {
        return at..at + 1;
    }
    let before = slots[..at].iter().rev().take_while(|slot| slot.tile).count();
    let after = slots[at..].iter().take_while(|slot| slot.tile).count();
    at - before..at + after
}

/// The name of a menu's kind, by which the host knows its surface.
pub(crate) const MENU: &str = "menu";

/// A menu: its items are its children, and after them the two strips.
#[derive(Clone)]
pub(crate) struct MenuKind {
    link: Rc<Link>,
    top: bool,
    slots: Rc<Vec<Slot>>,
}

impl ElementKind for MenuKind {
    fn name(&self) -> &'static str {
        MENU
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(MenuWidget { kind: self.clone(), lines: Vec::new(), height: 0.0 })
    }
}

struct MenuWidget {
    kind: MenuKind,
    /// How far down the lines under the rows of icons are.
    lines: Vec<f64>,
    /// How high it is.
    height: f64,
}

impl MenuWidget {
    /// How high the menu is with all of its `rows`, whose items have the
    /// `sizes`.
    fn all(&self, sizes: &[Size], rows: &[Range<usize>]) -> f64 {
        let ends = rows.iter().enumerate().filter(|(index, row)| index + 1 == row.end);
        let high = |(index, _): (usize, &Range<usize>)| {
            sizes[index].height + if self.kind.slots[index].tile { LINE } else { 0.0 }
        };
        ends.map(high).sum::<f64>() + 2.0 * PAD
    }

    /// Draws the lines under the rows of icons, and the items.
    fn paint_items(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        for line in &self.lines {
            let from = Point::new(bounds.left() + PAD, bounds.top() + line.floor());
            let line = Rect::new(from, Size::new(bounds.width() - 2.0 * PAD, 1.0));
            painter.fill(&line, cx.color(Token::AreaBorder));
        }
        cx.paint_children(painter);
    }

    /// Moves the focus from the item `lit` to the next one that can be
    /// chosen, down or up, round the ends. With none lit, down is to the
    /// first and up to the last. A row of icons is one step, which begins at
    /// its first.
    fn step(&self, cx: &mut EventCx<'_>, lit: Option<usize>, down: bool) {
        let slots = &self.kind.slots;
        let count = slots.len();
        let row = lit.map_or(0..0, |lit| row_of(slots, lit));
        let from = lit.unwrap_or(if down { count - 1 } else { 0 });
        let to = (1..=count)
            .map(|by| if down { from + by } else { from + count - by } % count)
            .find(|at| slots[*at].selectable && !row.contains(at));
        let first = to.and_then(|to| row_of(slots, to).find(|at| slots[*at].selectable));
        if let Some(first) = first {
            cx.focus_child(first);
        }
    }

    /// Moves the focus along the row of icons that the lit item is in, or
    /// with none lit to the end where a row at the top begins that way.
    /// Answers false where there is no such row.
    fn step_along(&self, cx: &mut EventCx<'_>, forward: bool) -> bool {
        let slots = &self.kind.slots;
        let Some(focused) = cx.via_child() else { return false };
        let lit = lit(&self.kind.link, focused, cx);
        let from = lit.unwrap_or(0);
        if !slots[from].tile {
            return false;
        }
        let row = row_of(slots, from);
        let mut on = match (lit, forward) {
            (Some(lit), true) => lit + 1..row.end,
            (Some(lit), false) => row.start..lit,
            (None, _) => row,
        };
        let is_free = |at: &usize| slots[*at].selectable;
        let to = if forward { on.find(is_free) } else { on.rfind(is_free) };
        if let Some(to) = to {
            cx.focus_child(to);
        }
        true
    }
}

/// The item of the menu of `link` that is lit as a key comes: the one the
/// pointer moved to since the last key, or else the one with the focus, if
/// keys were used. A menu that a press opened has the focus on its first
/// line, and nothing says so.
fn lit(link: &Link, focused: usize, cx: &EventCx<'_>) -> Option<usize> {
    link.pointed().map(|(on, _)| on).or(cx.ring_shown.then_some(focused))
}

impl AnyWidget for MenuWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<MenuKind>() {
            self.kind = kind.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let across = (room.max.width - 2.0 * PAD).max(0.0);
        let loose = Constraints { min: Size::default(), max: Size::new(across, f64::INFINITY) };
        let sizes: Vec<Size> =
            (0..self.kind.slots.len()).map(|index| cx.measure(index, loose)).collect();
        let rows: Vec<Range<usize>> = {
            let slots = &self.kind.slots;
            (0..slots.len()).map(|at| row_of(slots, at)).filter(|row| !row.is_empty()).collect()
        };
        let width = rows
            .iter()
            .map(|row| sizes[row.clone()].iter().map(|size| size.width).sum())
            .fold(160.0, f64::max)
            .min(across);
        let all = self.all(&sizes, &rows);
        let height = all.min(room.max.height);
        let rolls = self.kind.link.rolls();
        let mut top = PAD - rolls.fit(all, height);
        self.lines.clear();
        for (index, (size, row)) in sizes.iter().zip(&rows).enumerate() {
            // The icons of a row share its width.
            let part = width / row.len() as f64;
            let tight = Size::new(part, size.height);
            let fixed = Constraints { min: tight, max: tight };
            let size = cx.measure(index, fixed);
            cx.place(index, Point::new(PAD + part * (index - row.start) as f64, top), size);
            if index + 1 == row.end {
                top += size.height;
            }
            if index + 1 == row.end && self.kind.slots[index].tile {
                self.lines.push(top + LINE / 2.0);
                top += LINE;
            }
        }
        let size = room.fit(Size::new(width + 2.0 * PAD, height));
        for (strip, below) in (self.kind.slots.len()..).zip([false, true]) {
            if rolls.has_more(below) {
                // Inside the menu's edge.
                let strip_size = Size::new((size.width - 2.0).max(0.0), STRIP);
                cx.measure(strip, Constraints { min: strip_size, max: strip_size });
                let top = if below { size.height - STRIP - 1.0 } else { 1.0 };
                cx.place(strip, Point::new(1.0, top), strip_size);
            }
        }
        self.height = size.height;
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let radius = cx.token_size("corner.menu");
        paint_shadow(cx, painter, bounds, radius);
        painter.fill(&RoundedRect::new(bounds, radius), cx.color(Token::Pane));
        let rolls = self.kind.link.rolls();
        if rolls.has_more(false) || rolls.has_more(true) {
            painter.clip(&bounds.inset(1.0), |painter| self.paint_items(cx, painter));
        } else {
            self.paint_items(cx, painter);
        }
        let edge = RoundedRect::new(bounds.inset(0.5), radius);
        painter.stroke(&edge, cx.color(Token::AreaBorder), &StrokeStyle::new(1.0));
    }

    fn focus(&self) -> Focus {
        Focus::Group
    }

    fn reveal(&mut self, area: Rect) -> bool {
        self.kind.link.rolls().reveal(area.top(), area.bottom(), self.height)
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Scroll(scroll) if self.kind.link.rolls().by(scroll.delta().y) => {
                cx.relayout();
                Handled::Yes
            }
            Event::Key(key) if key.phase() != KeyPhase::Up => {
                let held = key.modifiers();
                let rtl = cx.direction() == Direction::RightToLeft;
                match key.key() {
                    Key::Named(step @ (Named::Up | Named::Down)) => {
                        let Some(focused) = cx.via_child() else { return Handled::No };
                        self.step(cx, lit(&self.kind.link, focused, cx), *step == Named::Down);
                    }
                    Key::Named(Named::Home) => {
                        if let Some(first) = self.kind.slots.iter().position(|slot| slot.selectable)
                        {
                            cx.focus_child(first);
                        }
                    }
                    Key::Named(Named::End) => {
                        if let Some(last) = self.kind.slots.iter().rposition(|slot| slot.selectable)
                        {
                            cx.focus_child(last);
                        }
                    }
                    Key::Named(side @ (Named::Left | Named::Right)) => {
                        // The arrow that points the way the text runs goes
                        // into a submenu, which an item took; the other
                        // goes back, or to the bar's menu beside.
                        let forward = (*side == Named::Right) != rtl;
                        if self.step_along(cx, forward) {
                            return Handled::Yes;
                        }
                        if self.kind.top {
                            cx.step_bar(if forward { 1 } else { -1 });
                        } else if !forward {
                            self.kind.link.close();
                        }
                        cx.relayout();
                    }
                    // The item with the focus took it if it is lit.
                    Key::Named(Named::Enter | Named::Space) => {
                        if let Some((on, _)) = self.kind.link.pointed()
                            && self.kind.slots.get(on).is_some_and(|slot| slot.selectable)
                            && key.phase() == KeyPhase::Down
                        {
                            cx.focus_child(on);
                            cx.activate_child(on);
                        }
                    }
                    Key::Character(typed) if held.alt && !held.control && !held.logo => {
                        let Some(letter) = typed.chars().next().map(lower) else {
                            return Handled::No;
                        };
                        let found = self
                            .kind
                            .slots
                            .iter()
                            .position(|slot| slot.selectable && slot.key == Some(letter));
                        let Some(found) = found else { return Handled::No };
                        cx.focus_child(found);
                        cx.activate_child(found);
                    }
                    _ => return Handled::No,
                }
                self.kind.link.keyed();
                // The item the pointer is on is not lit any more.
                cx.repaint();
                Handled::Yes
            }
            // Its edge, a line or a heading; an item says so itself.
            Event::Pointer(pointer) if pointer.phase() == PointerPhase::Move => {
                self.kind.link.enter();
                Handled::No
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Menu);
    }
}

/// `letter` in lower case, as access keys are compared.
fn lower(letter: char) -> char {
    letter.to_lowercase().next().unwrap_or(letter)
}

/// An item of a menu.
#[derive(Clone)]
pub(crate) struct ItemKind {
    spec: Spec,
    label: String,
    pub(crate) access: Option<AccessKey>,
    /// Where it is among the menu's items.
    index: usize,
    link: Rc<Link>,
    /// What the menu holds, for
    /// the letters typed.
    slots: Rc<Vec<Slot>>,
}

impl ItemKind {
    /// The item the letters `wanted` (in lower case) lead to. The same
    /// letter typed again goes to the next item with it, past this one and
    /// round the end; other letters stay here while this item still
    /// starts with them, else go to the first that does.
    fn next_match(&self, wanted: &str) -> Option<usize> {
        let slots = &self.slots;
        let first = wanted.chars().next()?;
        let repeated = wanted.chars().all(|letter| letter == first);
        let prefix: String = if repeated { first.to_string() } else { wanted.to_string() };
        let count = slots.len();
        let from = if repeated { self.index + 1 } else { self.index };
        (0..count)
            .map(|by| (from + by) % count)
            .find(|at| slots[*at].selectable && starts_with(&slots[*at].label, &prefix))
    }
}

impl ItemKind {
    /// The command of an item that is an icon alone.
    pub(crate) fn tile(&self) -> Option<Placed<'_>> {
        match &self.spec {
            Spec::Command { act, label, check: Check::Tile, beside, .. } => {
                Some(Placed { act, label: label.as_ref(), keys: beside.as_ref() })
            }
            _ => None,
        }
    }
}

impl ElementKind for ItemKind {
    fn name(&self) -> &'static str {
        if self.spec.is_tile() { "menu_icon" } else { "menu_item" }
    }

    /// Why it cannot be chosen now. An icon that has no words beside it says
    /// them in its tip ([`ItemKind::tile`]).
    fn tooltip(&self) -> Option<crate::Text> {
        let state = match &self.spec {
            Spec::Command { state, .. } | Spec::Standard { state, .. } => state.as_ref(),
            _ => None,
        };
        let refusal = state.filter(|state| !state.is_available()).and_then(CommandState::reason);
        refusal.cloned()
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let mut widget = ItemWidget {
            kind: self.clone(),
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
            keys: None,
            cap: None,
            hint: None,
            translations: Rc::clone(&cx.env.translations),
            sub: None,
            opened_at: None,
            rtl: false,
            versions: 0,
            slide: Slide::default(),
        };
        widget.read(cx.env);
        Box::new(widget)
    }
}

struct ItemWidget {
    kind: ItemKind,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
    /// The keys that the view gave the item, or the first shortcut of its
    /// command.
    keys: Option<keymap::Keys>,
    /// A game's key as the person's keyboard prints it.
    cap: Option<String>,
    hint: Option<Arc<Laid>>,
    translations: Rc<Translations>,
    /// The submenu while it is open.
    sub: Option<Panel>,
    /// When the pointer had come to the item as the submenu opened last. It
    /// does not open again for that, once a key closed it.
    opened_at: Option<Duration>,
    rtl: bool,
    versions: u64,
    /// What a line that is a slider holds between two views.
    slide: Slide,
}

impl ItemWidget {
    fn read(&mut self, env: &crate::window_tree::env::Env) {
        self.shown = match &self.kind.spec {
            Spec::Command { act, state, .. } => match state {
                Some(state) => {
                    Shown { available: state.is_available(), reason: state.reason().cloned() }
                }
                None => Shown::of(env, act),
            },
            Spec::Standard { state: Some(state), .. } => {
                Shown { available: state.is_available(), reason: state.reason().cloned() }
            }
            // A standard command nothing answers for is not asked yet.
            _ => Shown { available: true, reason: None },
        };
        self.keys = match &self.kind.spec {
            Spec::Command { beside: Some(Beside::Keys(keys)), .. } => keymap::Keys::read(keys),
            Spec::Command { beside: Some(Beside::Key(_) | Beside::Words(_)), .. } => None,
            Spec::Command { act, .. } => env.keymap.first(&*act.command).map(keymap::Keys::Pressed),
            Spec::Standard { standard, .. } => {
                env.keymap.first(standard).map(keymap::Keys::Pressed)
            }
            _ => None,
        };
        self.cap = match &self.kind.spec {
            Spec::Command { beside: Some(Beside::Key(code)), .. } => Some(env.text(&code.label())),
            _ => None,
        };
        self.translations = Rc::clone(&env.translations);
        self.rtl = env.direction == Direction::RightToLeft;
    }

    fn separator(&self) -> bool {
        matches!(self.kind.spec, Spec::Separator)
    }

    /// Whether it is only looked at: a line, or a heading.
    fn inert(&self) -> bool {
        matches!(self.kind.spec, Spec::Separator | Spec::Heading(_))
    }

    fn submenu(&self) -> bool {
        matches!(self.kind.spec, Spec::Submenu { .. } | Spec::Lazy { .. })
    }

    fn entries(&self) -> Option<Entries> {
        match &self.kind.spec {
            Spec::Submenu { items, .. } => Some(Entries::Items(Rc::clone(items))),
            Spec::Lazy { source, .. } => Some(Entries::Source(Rc::clone(source))),
            Spec::Command { own, .. } if !own.is_empty() => Some(Entries::Items(Rc::clone(own))),
            _ => None,
        }
    }

    /// Whether it sends a command and has a menu of its own.
    fn has_own_menu(&self) -> bool {
        matches!(&self.kind.spec, Spec::Command { own, .. } if !own.is_empty())
    }

    /// Whether its submenu, or the menu of its own, shows.
    fn is_open(&self) -> bool {
        self.sub.as_ref().is_some_and(|panel| !panel.closed())
    }

    /// When the pointer came to the item it is on, if that is this one.
    fn pointed_at(&self) -> Option<Duration> {
        self.kind.link.pointed().filter(|(on, _)| *on == self.kind.index).map(|(_, since)| since)
    }

    fn open_submenu(&mut self) {
        let Some(entries) = self.entries() else { return };
        self.opened_at = self.pointed_at();
        if self.opened_at.is_none() {
            // Opened by a key: an item the pointer happens to lie on does
            // not close it.
            self.kind.link.forget();
        }
        self.versions += VERSIONS_PER_OPEN;
        let link = Link::child(&self.kind.link);
        self.sub = Some(Panel::new(entries, link, false, self.versions, &self.translations));
    }

    /// Runs the item: sends its command, or opens its submenu.
    fn run(&mut self, cx: &mut EventCx<'_>) {
        if !self.shown.available {
            if let Some(reason) = &self.shown.reason {
                cx.announce(reason.clone());
            }
            return;
        }
        match &self.kind.spec {
            // Its value is set on its track and by its arrows.
            Spec::Command { check: Check::Slider(_), .. } => return,
            Spec::Command { act, .. } => {
                cx.send(act.clone());
                self.kind.link.close_all();
            }
            Spec::Standard { standard, .. } => {
                cx.standard(*standard);
                self.kind.link.close_all();
            }
            Spec::Submenu { .. } | Spec::Lazy { .. } => {
                if !self.is_open() {
                    self.open_submenu();
                }
            }
            Spec::Details { path } => {
                if let Some(path) = path {
                    cx.show_details(path.clone());
                }
                self.kind.link.close_all();
            }
            Spec::Group { .. } | Spec::Separator | Spec::Heading(_) => return,
        }
        cx.relayout();
    }
}

impl AnyWidget for ItemWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ItemKind>() else { return };
        self.kind = kind.clone();
        self.read(cx.env);
        // The view holds what the app made of what was sent.
        self.slide.answered();
        let entries = self.entries();
        if let (Some(panel), Some(entries)) = (&mut self.sub, entries) {
            panel.replace(entries, &self.translations);
        }
        cx.relayout();
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if self.separator() {
            return room.fit(Size::new(0.0, LINE));
        }
        if self.kind.spec.is_tile() {
            return room.fit(Size::new(TILE, TILE_ROW));
        }
        let heading = matches!(self.kind.spec, Spec::Heading(_));
        let weight = if heading { Weight::Semibold } else { Weight::Regular };
        let label = cx.line(&self.kind.label, &TextStyle::body().weight(weight), Some(MOST));
        let mut width = INSET + MARK + label.size().width + INSET;
        if let Some(track) = slide::track(&self.kind.spec) {
            let hint = slide::layout(cx, track, &mut self.slide, &mut width);
            self.hint = Some(hint);
            self.text = Some(label);
            return room.fit(Size::new(width, ROW));
        }
        let beside = match &self.kind.spec {
            Spec::Command { beside: Some(Beside::Words(words)), .. } => Some(cx.env().text(words)),
            _ => self.keys.as_ref().map(keymap::Keys::spelled).or_else(|| self.cap.clone()),
        };
        self.hint = beside.map(|beside| {
            let hint = cx.line(&beside, &TextStyle::caption(), Some(MOST));
            width += GAP + hint.size().width;
            hint
        });
        if self.submenu() {
            width += ARROW;
        }
        self.text = Some(label);
        room.fit(Size::new(width, ROW))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let labels = INSET + MARK;
        let paint_rule = |painter: &mut Painter<'_>| {
            let x = from_start(bounds, direction, labels - RULE, 1.0);
            let rule = Rect::new(Point::new(x, bounds.top()), Size::new(1.0, bounds.height()));
            painter.fill(&rule, cx.color(Token::AreaBorder));
        };
        if self.separator() {
            paint_rule(painter);
            let middle = bounds.top() + (bounds.height() / 2.0).floor();
            let across = (bounds.width() - labels).max(0.0);
            let line = Rect::new(
                Point::new(from_start(bounds, direction, labels, across), middle),
                Size::new(across, 1.0),
            );
            painter.fill(&line, cx.color(Token::AreaBorder));
            return;
        }
        let is_pointed = self.pointed_at().is_some();
        let lit = self.shown.available && (is_pointed || cx.ringed() || self.is_open());
        if lit {
            let outline = RoundedRect::new(bounds, cx.token_size("corner.field"));
            painter.fill(&outline, cx.color_named("item.hover.1"));
            let edge = RoundedRect::new(bounds.inset(0.5), cx.token_size("corner.field"));
            painter.stroke(&edge, cx.color_named("item.hover.border"), &StrokeStyle::new(1.0));
        }
        if let Spec::Command { act, check: Check::Tile, .. } = &self.kind.spec {
            if let Some(icon) = act.command.attributes().menu_icon() {
                let dim = if self.shown.available { 1.0 } else { 0.4 };
                let place = in_the_middle(bounds, TILE_ICON);
                painter.opacity(dim, |painter| paint_icon(cx, painter, icon, place));
            }
            return;
        }
        paint_rule(painter);
        let dim = if self.shown.available { 1.0 } else { DIMMED };
        let muted = match cx.color(Token::Muted) {
            // In high contrast the muted color is that of the text.
            muted if cx.high_contrast() => muted.with_alpha(dim),
            muted => muted,
        };
        let ink = match &self.kind.spec {
            Spec::Heading(_) => cx.color(Token::Instruction),
            _ if self.shown.available => cx.color(Token::Text),
            _ => muted,
        };
        // The mark before the label.
        let mark = Rect::new(
            Point::new(
                from_start(bounds, direction, INSET, 12.0),
                bounds.top() + (bounds.height() - 12.0) / 2.0,
            ),
            Size::new(12.0, 12.0),
        );
        let slot = Rect::new(
            Point::new(from_start(bounds, direction, INSET / 2.0, MARK), bounds.top()),
            Size::new(MARK, bounds.height()),
        );
        let paint_icon_at = |painter: &mut Painter<'_>, icon: &str| {
            let place = in_the_middle(slot, ICON);
            painter.opacity(dim, |painter| paint_icon(cx, painter, icon, place));
        };
        match &self.kind.spec {
            Spec::Command { check: Check::Mark(true), .. } => {
                let (x, y) = (mark.left(), mark.top());
                let mut tick = Path::new();
                tick.move_to(Point::new(x + 1.0, y + 6.5));
                tick.line_to(Point::new(x + 4.5, y + 10.0));
                tick.line_to(Point::new(x + 11.0, y + 2.5));
                let style = StrokeStyle::new(1.5).cap(Cap::Round).join(Join::Round);
                painter.stroke(&tick, ink, &style);
            }
            Spec::Command { check: Check::Radio(true), .. } => {
                let dot = mark.inset(3.0);
                painter.fill(&RoundedRect::new(dot, dot.width() / 2.0), ink);
            }
            // An item that is not a choice shows its command's icon in the
            // place a mark would have.
            Spec::Command { check: Check::None | Check::Slider(_), act, .. } => {
                if let Some(icon) = act.command.attributes().menu_icon() {
                    paint_icon_at(painter, icon);
                }
            }
            Spec::Command { check: Check::Picture(image), .. }
            | Spec::Submenu { mark: Some(Mark::Picture(image)), .. }
            | Spec::Lazy { mark: Some(Mark::Picture(image)), .. } => {
                painter.opacity(dim, |painter| painter.image(image, in_the_middle(slot, ICON)));
            }
            Spec::Submenu { mark: Some(Mark::Icon(icon)), .. }
            | Spec::Lazy { mark: Some(Mark::Icon(icon)), .. } => paint_icon_at(painter, icon),
            Spec::Standard { standard, .. } => {
                if let Some(icon) = standard.attributes().icon {
                    paint_icon_at(painter, icon);
                }
            }
            _ => {}
        }
        if let Some(label) = &self.text {
            let x = from_start(bounds, direction, labels, label.size().width);
            let top = bounds.top() + ((bounds.height() - label.size().height) / 2.0).round();
            label.paint(painter, Point::new(x, top), ink, Antialias::Gray);
            if cx.walk.env.access_keys_shown()
                && let Some(range) = self.kind.access.as_ref().and_then(|key| key.underline.clone())
            {
                underline(painter, label, Point::new(x, top), range, ink);
            }
        }
        if let Some(track) = slide::track(&self.kind.spec) {
            painter.opacity(dim, |painter| slide::paint(cx, painter, track, &self.slide));
        }
        let mut end = INSET;
        if self.submenu() {
            let size = Size::new(5.0, 8.0);
            let before = bounds.width() - end - size.width;
            let place = Point::new(
                from_start(bounds, direction, before, size.width),
                bounds.top() + ((bounds.height() - size.height) / 2.0).round(),
            );
            let arrow = Rect::new(place, size);
            let (near, far) = match direction {
                Direction::LeftToRight => (arrow.left(), arrow.right()),
                Direction::RightToLeft => (arrow.right(), arrow.left()),
            };
            let mut points = Path::new();
            points.move_to(Point::new(near, arrow.top()));
            points.line_to(Point::new(far, arrow.center().y));
            points.line_to(Point::new(near, arrow.bottom()));
            points.close();
            painter.fill(&points, ink);
            end += ARROW;
        }
        if let Some(hint) = &self.hint {
            let far = (bounds.width() - end - hint.size().width).max(0.0);
            let x = from_start(bounds, direction, far, hint.size().width);
            let top = bounds.top() + ((bounds.height() - hint.size().height) / 2.0).round();
            hint.paint(painter, Point::new(x, top), muted, Antialias::Gray);
        }
    }

    fn focus(&self) -> Focus {
        if self.inert() || !self.shown.available { Focus::None } else { Focus::Stop }
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let panel = self.sub.as_ref().filter(|panel| !panel.closed())?;
        let (content, version) = panel.content()?;
        let (edge, gravity) = if self.rtl {
            (Edge::TopLeft, Edge::BottomLeft)
        } else {
            (Edge::TopRight, Edge::BottomRight)
        };
        Some(Surface {
            content,
            version,
            kind: SurfaceKind::Popup {
                anchor: None,
                anchor_edge: edge,
                gravity,
                offset: (0.0, -PAD),
                grab: true,
                pointer: true,
            },
        })
    }

    fn menu_ask(&self) -> Option<Ask> {
        self.sub.as_ref().filter(|panel| !panel.closed()).and_then(Panel::ask)
    }

    fn menu_give(&mut self, specs: Vec<Spec>) {
        if let Some(panel) = &mut self.sub {
            panel.give(specs, &self.translations);
        }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if self.inert() {
            return Handled::No;
        }
        if let Event::Popup(PopupEvent::Dismiss) = event {
            self.sub = None;
            cx.relayout();
            return Handled::Yes;
        }
        if let Some(track) = slide::track(&self.kind.spec)
            && self.shown.available
        {
            let lit = lit(&self.kind.link, self.kind.index, cx) == Some(self.kind.index);
            if slide::event(cx, event, track, &mut self.slide, lit) {
                self.kind.link.keyed();
                return Handled::Yes;
            }
        }
        if self.has_own_menu() && asks_for_menu(event) {
            if !self.is_open() {
                self.open_submenu();
                cx.relayout();
            }
            return Handled::Yes;
        }
        if let Event::Text(typed) = event {
            let wanted = self.kind.link.type_ahead(typed, cx.now(), PAUSE).to_lowercase();
            return match self.kind.next_match(&wanted) {
                Some(found) => {
                    self.kind.link.keyed();
                    cx.focus_sibling(found);
                    // Another item, which the pointer is on, is not lit now.
                    cx.relayout();
                    Handled::Yes
                }
                None => Handled::No,
            };
        }
        // The arrow that points the way the text runs opens a submenu.
        if let Event::Key(key) = event
            && key.phase() == KeyPhase::Down
            && self.submenu()
        {
            let into = match cx.direction() {
                Direction::LeftToRight => Named::Right,
                Direction::RightToLeft => Named::Left,
            };
            if *key.key() == Key::Named(into) {
                self.run(cx);
                return Handled::Yes;
            }
        }
        // What the keys choose is what is lit.
        if let Event::Key(key) = event
            && matches!(key.key(), Key::Named(Named::Enter | Named::Space))
            && !self.touch.pressed
            && lit(&self.kind.link, self.kind.index, cx) != Some(self.kind.index)
        {
            return Handled::No;
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if let Event::Pointer(pointer) = event {
            // Only a pointer that moves chooses: a menu that opens under one
            // that lies still waits for it.
            match pointer.phase() {
                PointerPhase::Move if self.touch.hovered => {
                    if self.kind.link.point(self.kind.index, cx.now()) {
                        cx.repaint();
                        // One item is lit, by the keys or by the pointer.
                        // A slider takes the arrows once it is lit, so it
                        // has the keyboard with the pointer on it.
                        let slider = slide::track(&self.kind.spec).is_some();
                        if (cx.ring_shown || slider) && self.shown.available {
                            cx.focus_sibling(self.kind.index);
                        }
                    }
                }
                PointerPhase::Leave | PointerPhase::Cancel => self.kind.link.leave(self.kind.index),
                _ => {}
            }
        }
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            self.run(cx);
        }
        Handled::Yes
    }

    fn due(&self) -> Option<Duration> {
        let (_, since) = self.kind.link.pointed()?;
        let is_due = match self.pointed_at() {
            Some(since) => self.submenu() && !self.is_open() && self.opened_at != Some(since),
            None => self.is_open(),
        };
        is_due.then(|| since.saturating_add(crate::system::accessibility().timeout(REST)))
    }

    fn tick(&mut self, _now: Duration) -> bool {
        match self.pointed_at() {
            Some(_) => self.open_submenu(),
            None => self.sub = None,
        }
        true
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if self.separator() {
            node.set_role(Role::Separator);
            return;
        }
        if let Spec::Heading(_) = self.kind.spec {
            node.set_role(Role::Label);
            node.set_name(crate::Text::from(self.kind.label.clone()));
            return;
        }
        node.set_role(match &self.kind.spec {
            Spec::Command { check: Check::Mark(_), .. } => Role::CheckMenuItem,
            Spec::Command { check: Check::Radio(_), .. } => Role::RadioMenuItem,
            _ => Role::MenuItem,
        });
        node.set_name(crate::Text::from(self.kind.label.clone()));
        if let Some(track) = slide::track(&self.kind.spec) {
            slide::accessibility(node, track, &self.slide, self.shown.available);
            match (&self.shown.reason, self.shown.available) {
                (Some(reason), false) => node.set_disabled(reason.clone()),
                (None, false) => node.set_state(State::Disabled),
                (_, true) => {}
            }
            return;
        }
        if let Some(keys) = &self.keys {
            node.set_shortcut(keys.spoken());
        } else if let Some(cap) = &self.cap {
            node.set_shortcut(cap.clone());
        }
        if let Spec::Command { beside: Some(Beside::Words(words)), .. } = &self.kind.spec {
            node.set_description(words.clone());
        }
        if matches!(
            self.kind.spec,
            Spec::Command { check: Check::Mark(true) | Check::Radio(true), .. }
        ) {
            node.set_state(State::Checked);
        }
        if self.submenu() {
            node.set_state(if self.is_open() { State::Expanded } else { State::Collapsed });
            node.add_action(Action::Expand);
        }
        if self.has_own_menu() {
            node.add_action(Action::ShowMenu);
        }
        match (&self.shown.reason, self.shown.available) {
            (_, true) => node.add_action(Action::Default),
            (Some(reason), false) => node.set_disabled(reason.clone()),
            (None, false) => node.set_state(State::Disabled),
        }
    }
}
