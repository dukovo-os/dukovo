// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tooltips and hover cards (section 20.2 of the design), and the details
//! a hover card opens from.
//!
//! The host decides when one shows, since it sees the pointer and the
//! focus: an element with a `.tooltip`, a control placed with a command, a
//! meter with thresholds, a failed picture's Retry button, or an element
//! with a `.hover_card` under the pointer, or under the keyboard's focus
//! while its ring shows, gets its tip after the rests of sheet 14 (500 ms
//! for a tooltip and 700 ms for a card, at once for the next tooltip while
//! one shows or within 500 ms of one leaving). Where the app put the focus
//! on a button that shows its label, as in what it just showed, no tip comes
//! until the person's keys go there: it would lie over what they are to
//! read. A tip leaves 100 ms (a card 300 ms) after the pointer and the focus
//! leave its element, a press hides it until the pointer or the focus is on
//! another element, as a key does with a tooltip the pointer brought, and
//! Escape closes it and does nothing else, but over a menu, which it closes
//! too.
//! A tip is a popup that never has the keyboard. A tooltip takes no pointer
//! either, which goes through it to the window; a card takes the pointer,
//! so the person moves into it and uses its controls, and it stays while
//! the pointer is over it. From the keyboard its controls are reached from
//! Show Details, which opens the card as a popup that grabs and takes the
//! focus, as a popover does (`WindowHost::show_details`).
//!
//! When a tip never shows, compare the element's path with the pointer's
//! hovered paths and the time `due` answers; when one shows on the wrong
//! element, compare `target` with the path of the node under the pointer.

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::Platform;
use dukui_render::geometry::Rect;

use super::keys::node_at;
use super::{Common, WindowHost};
use crate::controls::BarItem;
use crate::controls::menu::{ItemKind, Placed};
use crate::element::{Element, Kind, Node};
use crate::keymap;
use crate::layout::{Arrangement, arrange};
use crate::popover::{Ground, bubble, with_gap};
use crate::widget::{Edge, Surface, SurfaceKind};
use crate::window_tree::access::content_words;
use crate::window_tree::{Declared, NodeRef};
use crate::{IntoElement, Text, text};

/// How long the pointer or the focus rests on an element before its
/// tooltip shows.
const TOOLTIP_REST: Duration = Duration::from_millis(500);

/// How long after a tooltip left the next one shows at once.
const NEXT_TOOLTIP: Duration = Duration::from_millis(500);

/// How long a tooltip stays after the pointer and the focus left.
const TOOLTIP_LEAVE: Duration = Duration::from_millis(100);

/// The same for a hover card.
const CARD_REST: Duration = Duration::from_millis(700);
const CARD_LEAVE: Duration = Duration::from_millis(300);

/// How far a tip is from its element, in logical pixels.
const GAP: f64 = 2.0;

/// What an element shows on its tip.
#[derive(Clone)]
enum Tip {
    /// What the element does, and what a control says when it can't run,
    /// each on lines of its own.
    Words(Vec<String>),
    Card(Rc<Node>),
    /// The card of a part of the element, and the part's place in the
    /// window: a word of an editor's.
    Part(Rc<Node>, Rect),
}

impl Tip {
    fn is_card(&self) -> bool {
        matches!(self, Tip::Card(_) | Tip::Part(..))
    }

    fn same(&self, other: &Tip) -> bool {
        match (self, other) {
            (Tip::Words(one), Tip::Words(other)) => one == other,
            (Tip::Card(one), Tip::Card(other)) | (Tip::Part(one, _), Tip::Part(other, _)) => {
                Rc::ptr_eq(one, other)
            }
            _ => false,
        }
    }
}

/// What a control shows itself of its command, which its tip need not
/// repeat.
enum Shows {
    /// The command's label.
    Label,
    /// These words, in the content the view gave it.
    Words(Vec<String>),
}

impl Shows {
    fn label(&self, label: &str) -> bool {
        match self {
            Shows::Label => true,
            Shows::Words(shown) => shown.iter().any(|words| words.contains(label)),
        }
    }

    fn keys(&self, keys: &str) -> bool {
        matches!(self, Shows::Words(shown) if shown.iter().any(|words| words == keys))
    }
}

/// An element a tip is wanted for, and since when.
struct Target {
    element: NodeRef,
    tip: Tip,
    since: u64,
}

/// The tip that shows.
struct Shown {
    element: NodeRef,
    tip: Tip,
    version: u64,
    /// When the pointer and the focus left its element, while they have.
    left: Option<u64>,
}

/// What a window keeps of its tips.
#[derive(Default)]
pub(super) struct Tips {
    target: Option<Target>,
    shown: Option<Shown>,
    /// When the last tooltip left, for the next one to show at once.
    gone: Option<u64>,
    /// The element whose tip a press hid, which stays hidden until the
    /// pointer or the focus is on another, or on another part of it.
    pressed: Option<(NodeRef, Tip)>,
    /// The element whose hover card is open as details, and the part of it
    /// the card is about.
    details: Option<(NodeRef, Rc<Node>, Option<Rect>)>,
    version: u64,
}

/// The content of a tooltip of `lines`.
fn words(lines: &[String]) -> Rc<Node> {
    let line = |words: &String| -> Element<()> { text(Text::data(words)).into_element() };
    match lines {
        [only] => line(only).node,
        lines => arrange(Arrangement::Col, lines.iter().map(line)).spacing(0.0).node,
    }
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

impl WindowHost {
    /// The time the tips go by, in nanoseconds since the window opened: the
    /// app's clock, which a test moves on.
    pub(super) fn tip_now<P: Platform>(&mut self, app: &mut Common<P>) -> u64 {
        nanos(self.age(app))
    }

    /// The tip the element at `path` has: the one it was given, or the
    /// tooltip of the command it is placed with. `sought` is whether the
    /// person went there, with the pointer or the keys.
    fn tip_of(&self, path: &[usize], sought: bool) -> Option<Tip> {
        self.tip_given(path).or_else(|| self.command_tip(&self.tipped_command(path)?, path, sought))
    }

    /// The tip the element at `path` was given: its hover card, or its
    /// tooltip, or its kind's own (a meter's, a Retry button's).
    fn tip_given(&self, path: &[usize]) -> Option<Tip> {
        if let Some((card, part)) = self.tree.part_card(path, false) {
            return Some(Tip::Part(card, part));
        }
        let node = node_at(self.view.as_ref()?, path)?;
        if let Some(card) = &node.modifiers.hover_card {
            return Some(Tip::Card(Rc::clone(&card.content)));
        }
        let env = self.tree.env();
        if let Some(words) = &node.modifiers.tooltip {
            return Some(Tip::Words(vec![env.text(words)]));
        }
        let Kind::Widget(kind) = &node.kind else { return None };
        kind.tooltip().map(|words| Tip::Words(vec![env.text(&words)]))
    }

    /// The command that the element at `path` is placed with, when it is a
    /// button, an entry of a command bar or an icon alone in a menu, whose
    /// tip says what the command does.
    fn tipped_command(&self, path: &[usize]) -> Option<Placed<'_>> {
        let Kind::Widget(kind) = &node_at(self.view.as_ref()?, path)?.kind else { return None };
        let entry: &dyn Any = &**kind;
        if let Some(item) = entry.downcast_ref::<ItemKind>() {
            return item.tile();
        }
        if let Some(item) = entry.downcast_ref::<BarItem>() {
            return Some(item.placed());
        }
        let tipped = ["button", "toggle", "split_button"].contains(&kind.name());
        let act = kind.command().filter(|_| tipped)?;
        Some(Placed { act, label: None, keys: None })
    }

    /// What the control at `path` shows itself of its command.
    fn shown_at(&self, path: &[usize]) -> Shows {
        let node = self.view.as_ref().and_then(|view| node_at(view, path));
        let Some(node) = node else { return Shows::Words(Vec::new()) };
        if let Kind::Widget(kind) = &node.kind
            && kind.shows_label()
            && node.children.is_empty()
        {
            return Shows::Label;
        }
        let mut words = Vec::new();
        node.children.iter().for_each(|child| content_words(child, &mut words));
        Shows::Words(words.iter().map(|words| self.tree.env().text(words)).collect())
    }

    /// Whether the app says all of `words` in the tip of the element at
    /// `path`, or of the nearest around it that has one. A button's tip
    /// repeats its label where the app says nothing there: that helps nobody
    /// who touches the button or only looks at it.
    #[cfg(feature = "preview")]
    pub(crate) fn tip_says(&self, path: &[usize], words: &str) -> bool {
        let env = self.tree.env();
        let around = (0..=path.len()).rev().map(|depth| &path[..depth]);
        let Some(at) = around.into_iter().find(|at| self.tip_of(at, true).is_some()) else {
            return false;
        };
        match self.tip_given(at) {
            Some(Tip::Words(tip)) => tip.iter().any(|line| line.contains(words)),
            Some(Tip::Card(card) | Tip::Part(card, _)) => {
                let mut texts = Vec::new();
                content_words(&card, &mut texts);
                texts.iter().any(|text| env.text(text).contains(words))
            }
            None => self
                .tipped_command(at)
                .and_then(|placed| env.command_attribute(&*placed.act.command, "tooltip"))
                .is_some_and(|tip| tip.contains(words)),
        }
    }

    /// What a control that `placed` a command says: the command's tooltip,
    /// or its label, with its first shortcut, and why it can't run while it
    /// can't. The tip leaves out what says no more than the control at `path`
    /// shows, and a reason that stands beside it. One that shows its label has
    /// none until it is `sought`.
    fn command_tip(&self, placed: &Placed<'_>, path: &[usize], sought: bool) -> Option<Tip> {
        let shows = self.shown_at(path);
        let command = &*placed.act.command;
        let env = self.tree.env();
        let named = !command.attributes().internal && command.message().is_some();
        let label =
            named.then(|| placed.label.map_or_else(|| env.label(command), |it| env.text(it)));
        let shown = label.as_ref().is_some_and(|label| shows.label(label));
        if shown && !sought {
            return None;
        }
        let mut lines = Vec::new();
        if let Some(label) = label {
            let more = env.command_attribute(command, "tooltip");
            let keys = match placed.keys {
                Some(keys) => keys.spelled(env),
                None => env.keymap.first(command).map(|keys| keymap::spelled(&keys)),
            };
            let new_keys = keys.as_ref().is_some_and(|keys| !shows.keys(keys));
            if more.is_some() || new_keys || !shown {
                let words = more.unwrap_or(label);
                lines.push(match keys {
                    Some(keys) => format!("{words} ({keys})"),
                    None => words,
                });
            }
        }
        let state = env.command_state(command);
        let refusal = state.reason().filter(|_| !state.is_available());
        let reason = refusal.map(|reason| env.text(reason));
        lines.extend(reason.filter(|reason| !self.stands_beside(path, reason)));
        (!lines.is_empty()).then_some(Tip::Words(lines))
    }

    /// Whether a text in the row or column that holds the control at `path`,
    /// or in the one around that, says `words`. A tip with the same would lie
    /// over them.
    fn stands_beside(&self, path: &[usize], words: &str) -> bool {
        // Never the window's root, which holds the tip that shows as well.
        let around = path.get(..path.len().saturating_sub(2).max(1)).unwrap_or_default();
        let node = self.view.as_ref().and_then(|view| node_at(view, around));
        let mut texts = Vec::new();
        node.into_iter().for_each(|node| content_words(node, &mut texts));
        texts.iter().any(|text| self.tree.env().text(text) == words)
    }

    /// The element a tip is wanted for now, and its tip: under the
    /// pointer, or else under the focus while its ring shows. An element
    /// whose popover is open wants none, nor does what a modal dialog keeps
    /// from the person, and under an open menu only what is in a menu does.
    /// None is wanted while something is dragged: the words at the pointer
    /// are what the drop does.
    fn tip_wanted(&self) -> Option<(NodeRef, Tip)> {
        if self.drag.dragging() {
            return None;
        }
        if let Some(shown) = &self.tips.shown
            && self.hovers_card(shown)
            && self.still_said(shown)
        {
            return Some((shown.element.clone(), shown.tip.clone()));
        }
        let details = self.tips.details.as_ref().and_then(|(element, ..)| self.tree.find(element));
        let open = |path: &[usize]| {
            self.view
                .as_ref()
                .and_then(|view| node_at(view, path))
                .is_some_and(|node| node.modifiers.popover.is_some())
                || details.as_deref() == Some(path)
        };
        let covered = self.under_menu();
        let covered = |path: &[usize]| covered && !path.first().is_some_and(|&at| self.on_menu(at));
        let focused = self.tree.focus().filter(|_| self.tree.ring_shown());
        let hovered = self.hovered();
        let sought = hovered.iter().map(|path| (path.as_slice(), true));
        sought
            .chain(focused.map(|path| (path, self.tree.is_led())))
            .filter(|(path, _)| !open(path) && !covered(path) && !self.surfaces.blocked(path))
            .find_map(|(path, sought)| {
                Some((self.tree.node_ref(path)?, self.tip_of(path, sought)?))
            })
    }

    /// Moves the tips on to `now`: starts the rest of an element that
    /// wants one, shows the tip whose rest is over, and hides the one whose
    /// element was left. Returns whether what shows changed.
    pub(super) fn tick_tips<P: Platform>(&mut self, app: &mut Common<P>, now: u64) -> bool {
        let mut wanted = self.tip_wanted();
        if let Some((pressed, hidden)) = &self.tips.pressed {
            let same = |(element, tip): &(NodeRef, Tip)| {
                element == pressed && (!matches!(tip, Tip::Part(..)) || tip.same(hidden))
            };
            if wanted.as_ref().is_some_and(same) {
                wanted = None;
            } else {
                self.tips.pressed = None;
            }
        }
        let changed = match wanted {
            Some((element, tip)) => self.tip_rests(element, tip, now),
            None => self.tip_left(now),
        };
        if changed {
            self.lay_out(app);
        }
        changed
    }

    /// `tip` is wanted for `element`.
    fn tip_rests(&mut self, element: NodeRef, tip: Tip, now: u64) -> bool {
        if let Some(shown) = &mut self.tips.shown
            && shown.element == element
            && shown.tip.same(&tip)
        {
            shown.left = None;
            self.tips.target = None;
            return false;
        }
        let settled = self
            .tips
            .target
            .as_ref()
            .is_some_and(|target| target.element == element && target.tip.same(&tip));
        if !settled {
            let element = element.clone();
            self.tips.target = Some(Target { element, tip: tip.clone(), since: now });
        }
        let Some(target) = &self.tips.target else { return false };
        if now < target.since.saturating_add(nanos(self.rest_of(&tip, now))) {
            return false;
        }
        self.tips.version += 1;
        self.tips.shown = Some(Shown { element, tip, version: self.tips.version, left: None });
        self.tips.target = None;
        true
    }

    /// Whether `shown` is a hover card the pointer is over, which keeps it
    /// for as long as it is.
    fn hovers_card(&self, shown: &Shown) -> bool {
        let card = shown.tip.is_card().then(|| self.tip_layer_of(shown));
        card.flatten()
            .is_some_and(|card| self.hovered().iter().any(|path| path.first() == Some(&card)))
    }

    /// Whether what `shown` says of a part of its element is still so: the
    /// button on a mistake's card that mends it ends the card.
    fn still_said(&self, shown: &Shown) -> bool {
        let Tip::Part(card, _) = &shown.tip else { return true };
        let said = self.tree.find(&shown.element).and_then(|path| self.tree.part_card(&path, true));
        said.is_some_and(|(said, _)| Rc::ptr_eq(&said, card))
    }

    /// Whether the pointer event being handled is over the hover card that
    /// shows, whose press is the card's controls' and leaves it showing.
    pub(super) fn pointer_in_card(&self) -> bool {
        let Some(shown) = self.tips.shown.as_ref().filter(|shown| shown.tip.is_card()) else {
            return false;
        };
        let card = self.tip_layer_of(shown);
        card.is_some() && self.pointer_layer == card
    }

    /// How long the rest of an element with `tip` lasts at `now`: none
    /// for a tooltip that follows another.
    fn rest_of(&self, tip: &Tip, now: u64) -> Duration {
        if tip.is_card() {
            return CARD_REST;
        }
        let following = match (&self.tips.shown, self.tips.gone) {
            (Some(shown), _) => !shown.tip.is_card(),
            (None, Some(gone)) => now.saturating_sub(gone) <= nanos(NEXT_TOOLTIP),
            (None, None) => false,
        };
        if following { Duration::ZERO } else { TOOLTIP_REST }
    }

    /// No element wants a tip: the one that shows leaves once the time to
    /// read is over.
    fn tip_left(&mut self, now: u64) -> bool {
        self.tips.target = None;
        let Some(shown) = &mut self.tips.shown else { return false };
        let left = *shown.left.get_or_insert(now);
        let stays = if shown.tip.is_card() { CARD_LEAVE } else { TOOLTIP_LEAVE };
        let stays = crate::system::accessibility().timeout(stays);
        if now.saturating_sub(left) < nanos(stays) {
            return false;
        }
        self.hide_tip(now)
    }

    /// Takes the tip that shows away. Returns whether one did.
    fn hide_tip(&mut self, now: u64) -> bool {
        let Some(shown) = self.tips.shown.take() else { return false };
        if !shown.tip.is_card() {
            self.tips.gone = Some(now);
        }
        true
    }

    /// A press hides the tip of the element it is on, which stays hidden
    /// until the pointer or the focus is on another element.
    pub(super) fn tip_pressed<P: Platform>(&mut self, app: &mut Common<P>) {
        self.tips.pressed = self
            .tips
            .shown
            .as_ref()
            .map(|shown| (shown.element.clone(), shown.tip.clone()))
            .or_else(|| {
                let target = self.tips.target.as_ref()?;
                Some((target.element.clone(), target.tip.clone()))
            });
        let now = self.tip_now(app);
        self.tips.target = None;
        if self.hide_tip(now) {
            // The person did not go from one to the next: what the press
            // brings the pointer or the focus to, as a menu that closes
            // does, waits its whole rest.
            self.tips.gone = None;
            self.lay_out(app);
        }
    }

    /// A key hides the tooltip the resting pointer brought, or would
    /// bring, as a press does: it would lie over what the person types or
    /// opens. The focus keeps the tooltip it brought, and a card stays until
    /// the pointer leaves it.
    pub(super) fn tip_typed<P: Platform>(&mut self, app: &mut Common<P>) {
        let shown = self.tips.shown.as_ref().map(|shown| (&shown.element, &shown.tip));
        let target = self.tips.target.as_ref().map(|target| (&target.element, &target.tip));
        let Some((element, tip)) = shown.or(target) else { return };
        let focused = self.tree.focus().filter(|_| self.tree.ring_shown());
        let has_focus = focused.and_then(|path| self.tree.node_ref(path)).as_ref() == Some(element);
        if !tip.is_card() && !has_focus {
            self.tip_pressed(app);
        }
    }

    /// Escape closes the tip that shows. Returns whether that is all it
    /// does: one Escape hides a tooltip and closes nothing under it, but for
    /// a menu, which a person closes with one Escape whether or not the item
    /// they are on has its tip yet.
    pub(super) fn tip_escaped<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let shown = self.tips.shown.is_some();
        self.tip_pressed(app);
        shown && !self.a_menu_takes_input()
    }

    /// When the next change of the tips is due, if one is, on the host's
    /// clock.
    pub(super) fn tips_due(&self) -> Option<u64> {
        let rests = self.tips.target.as_ref().map(|target| {
            target.since.saturating_add(nanos(self.rest_of(&target.tip, target.since)))
        });
        let leaves = self.tips.shown.as_ref().and_then(|shown| {
            let stays = if shown.tip.is_card() { CARD_LEAVE } else { TOOLTIP_LEAVE };
            let stays = crate::system::accessibility().timeout(stays);
            shown.left.map(|left| left.saturating_add(nanos(stays)))
        });
        rests.into_iter().chain(leaves).min()
    }

    /// The surfaces the tips show now. The tip and the details of an
    /// element that has left the view go with it.
    pub(super) fn tip_declared(&mut self) -> Vec<Declared> {
        let mut found = Vec::new();
        let tree = &self.tree;
        self.tips.details.take_if(|(element, ..)| tree.find(element).is_none());
        self.tips.shown.take_if(|shown| tree.find(&shown.element).is_none());
        if let Some((element, content, part)) = &self.tips.details {
            let content = details(content);
            found.extend(self.declared(element, content, *part, Grab::Yes, self.tips.version));
        }
        if let Some(shown) = &self.tips.shown {
            let part = if let Tip::Part(_, part) = &shown.tip { Some(*part) } else { None };
            let (content, grab) = match &shown.tip {
                Tip::Words(lines) => (bubble(Ground::Tip, words(lines)), Grab::No),
                Tip::Card(card) | Tip::Part(card, _) => {
                    (bubble(Ground::Card, Rc::clone(card)), Grab::Pointer)
                }
            };
            found.extend(self.declared(&shown.element, content, part, grab, shown.version));
        }
        found
    }

    /// The window server or Escape closed the surface of `kind` the tips
    /// showed for the element at `owner`. Returns whether it was theirs.
    pub(super) fn dismiss_tip(&mut self, owner: &[usize], kind: SurfaceKind) -> bool {
        let Some(owner) = self.tree.node_ref(owner) else { return false };
        let grabbed = matches!(kind, SurfaceKind::Popup { grab: true, .. });
        if grabbed && self.tips.details.as_ref().is_some_and(|(element, ..)| *element == owner) {
            self.tips.details = None;
            return true;
        }
        if !grabbed && self.tips.shown.as_ref().is_some_and(|shown| shown.element == owner) {
            self.tips.shown = None;
            return true;
        }
        false
    }

    /// Whether the element at `path` has a hover card, which Show Details
    /// in its context menu opens.
    pub(crate) fn has_details(&self, path: &[usize]) -> bool {
        self.view
            .as_ref()
            .and_then(|view| node_at(view, path))
            .is_some_and(|node| node.modifiers.hover_card.is_some())
    }

    /// Opens the hover card of the element at `path` as a popup that
    /// grabs and takes the focus, which closes with Escape or a press
    /// outside; the way Show Details in a context menu opens one. Returns
    /// false when the element has no hover card.
    pub(crate) fn show_details<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        path: &[usize],
    ) -> bool {
        let (card, part) = match self.tip_given(path) {
            Some(Tip::Card(card)) => (card, None),
            Some(Tip::Part(card, part)) => (card, Some(part)),
            _ => return false,
        };
        let Some(element) = self.tree.node_ref(path) else { return false };
        self.tips.details = Some((element, card, part));
        self.tips.version += 1;
        self.tips.shown = None;
        self.lay_out(app);
        true
    }

    /// The root's child that holds the tip `shown`.
    fn tip_layer_of(&self, shown: &Shown) -> Option<usize> {
        self.surface_layer_of(&self.tree.find(&shown.element)?, false)
    }

    /// The side of the element at `path` its tip is on: below it, but above
    /// an icon in a menu, whose first line it would cover there.
    fn side_of(&self, path: &[usize]) -> Edge {
        let node = self.view.as_ref().and_then(|view| node_at(view, path));
        let over = |node: &Node| match &node.kind {
            Kind::Widget(kind) => kind.name() == "menu_icon",
            _ => false,
        };
        if node.is_some_and(over) { Edge::Top } else { Edge::Bottom }
    }

    /// The surface of the tip or the details of `element`, beside it or
    /// beside `part` of it.
    fn declared(
        &self,
        element: &NodeRef,
        content: Rc<Node>,
        part: Option<Rect>,
        grab: Grab,
        version: u64,
    ) -> Option<Declared> {
        let owner = self.tree.find(element)?;
        let side = self.side_of(&owner);
        Some(Declared {
            // The gap is in the anchor, as the emoji picker's is.
            anchor: with_gap(part.or_else(|| self.tree.place_of(&owner))?, side, GAP),
            serial: self.tree.serial_at(&owner)?,
            owner,
            surface: Surface {
                content,
                version,
                kind: SurfaceKind::Popup {
                    anchor: None,
                    anchor_edge: side,
                    gravity: side,
                    offset: (0.0, 0.0),
                    grab: grab == Grab::Yes,
                    pointer: grab != Grab::No,
                },
            },
        })
    }
}

/// The content of an open hover card: the card's ground, so details look
/// as the card does.
fn details(content: &Rc<Node>) -> Rc<Node> {
    bubble(Ground::Card, Rc::clone(content))
}

/// What of the person's input a tip's surface takes.
#[derive(Clone, Copy, PartialEq)]
enum Grab {
    /// The keyboard and the pointer, as a hover card's details do.
    Yes,
    /// The pointer while it is over it, as a hover card does.
    Pointer,
    /// None, as a tooltip.
    No,
}
