// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `split![a, b, c]`: panes side by side with handles between them
//! (section 11.5 of the design), and `.compact_pane(..)`, which turns the
//! split into a stack of pages in a compact room (section 11.7).
//!
//! A split holds one node for each pane, then one for each handle, so a
//! handle is drawn and hit over the panes beside it. A handle is a 1 px
//! divider with an 8 px grab strip around it, takes the focus, and moves
//! with the arrow keys 16 px at a time; a drag moves it with the pointer.
//! A pane marked `.collapsible()` folds to a narrow rail when the handle
//! is dragged past the pane's `.min_width(..)`, when a handle beside it
//! is double-clicked, or when Enter is pressed on that handle; the same
//! brings it back. Every pane is a region of the window, which F6 and
//! Shift+F6 go round.
//!
//! The widths the person chose last for the life of the window, in its
//! table ([`Splits`]) keyed by the split's `.id(..)`; a split without one
//! is keyed by the shape of its panes and by the panes of other splits it
//! stands in. They are saved with the window, and are what the next window
//! of its kind starts with (section 21.2). A table never holds more than
//! [`MOST_SPLITS`] splits of [`MOST_PANES`] panes; a split past that takes
//! the place of the one laid out longest ago. The widths a layout gave are
//! each split's own (`Instance`), since splits that share their sizes need
//! not be as wide.
//!
//! When the panes sit wrong, read the widths the last layout wrote
//! (`Instance::laid`) against the specs the split was built with: a pane
//! takes its stored width, else its own `Length`, else a share of what is
//! left.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::rc::Rc;

use dukui_platform::{CursorShape, Key, Named};
use dukui_render::geometry::{Circle, Path, Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::{Layers, Length};
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses};
use crate::controls;
use crate::deferred::{Ask, DeferredKind, DeferredSource, SizeClass};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::keep::{self, SplitPlace};
use crate::key::ElementKey;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Direction, Event, EventCx, Focus, Handled, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx,
};

/// The width of the line between two panes.
pub(super) const DIVIDER: f64 = 1.0;

/// The width of a handle's grab strip, which the divider runs down the
/// middle of.
const GRAB: f64 = 8.0;

/// How far the arrow keys move a handle.
const KEY_STEP: f64 = 16.0;

/// The width of the rail a collapsed pane folds to.
const RAIL: f64 = 28.0;

/// How far past a pane's smallest width a drag goes before the pane
/// collapses.
const COLLAPSE_PAST: f64 = 24.0;

/// How far the pointer moves with the button down before it drags a
/// handle that has a collapsed pane beside it open.
const OPEN_DRAG: f64 = 4.0;

/// The longest between two presses that make a double-click, in
/// microseconds.
const DOUBLE_CLICK: u64 = 500_000;

/// The most splits whose sizes the table keeps.
const MOST_SPLITS: usize = 64;

/// The most panes of a split whose sizes the table keeps.
const MOST_PANES: usize = 16;

/// What a split knows of a pane before it is laid out.
#[derive(Clone, Debug, PartialEq)]
struct PaneSpec {
    /// The narrowest the pane goes.
    min: f64,
    /// How wide the pane is before the person chooses.
    width: Length,
    /// Whether the pane folds to a rail.
    collapsible: bool,
    /// The pane's name for a screen reader and for the page it becomes in a
    /// compact room.
    title: Option<Text>,
}

/// A pane of a split with the options a bare child has none of:
/// `pane(list).min_width(220.0).collapsible()`. A split's child that is not
/// a pane takes its `.min_width(..)` and `.width(..)` from its own
/// modifiers.
pub struct Pane<C> {
    content: Element<C>,
    spec: PaneSpec,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Makes a pane of `content` for a split.
#[track_caller]
pub fn pane<C>(content: impl IntoElement<C>) -> Pane<C> {
    let content = content.into_element();
    let spec = spec_of(&content);
    Pane { content, spec, made: MadeAt::here() }
}

impl<C> Pane<C> {
    /// The narrowest the pane goes, in logical pixels, which a drag stops
    /// at or collapses the pane past.
    #[must_use]
    pub fn min_width(mut self, px: f64) -> Pane<C> {
        self.spec.min = px.max(0.0);
        self
    }

    /// Lets the pane fold to a rail: by a drag past its smallest width, a
    /// double-click on the handle beside it or Enter on that handle, which
    /// the same opens again.
    #[must_use]
    pub fn collapsible(mut self) -> Pane<C> {
        self.spec.collapsible = true;
        self
    }

    /// The pane's name: what the screen reader calls it, and the title of
    /// its page in a compact room.
    #[must_use]
    pub fn title(mut self, title: impl Into<Text>) -> Pane<C> {
        self.spec.title = Some(title.into());
        self
    }
}

impl<C> IntoElement<C> for Pane<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let mark = PaneMark { spec: self.spec };
        Element::new(Kind::Widget(Rc::new(mark)), vec![self.content], false).made(made)
    }
}

/// The node `pane(..)` makes, which the split that holds it replaces with
/// the node of its own pane.
#[derive(Clone)]
struct PaneMark {
    spec: PaneSpec,
}

impl ElementKind for PaneMark {
    fn name(&self) -> &'static str {
        "pane"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Layers)
    }
}

/// The spec a bare child gives its pane, from its own modifiers.
fn spec_of<C>(content: &Element<C>) -> PaneSpec {
    let modifiers = &content.node.modifiers;
    PaneSpec {
        min: modifiers.min_width.unwrap_or(0.0).max(0.0),
        width: modifiers.width,
        collapsible: false,
        title: None,
    }
}

/// Puts `children` side by side as panes: `split![a, b]`. Each child is a [`Pane`] or any element.
#[track_caller]
pub fn split<C, E: IntoElement<C>>(children: impl IntoIterator<Item = E>) -> Split<C> {
    let panes = children
        .into_iter()
        .map(|child| {
            let child = child.into_element();
            let marked = match &child.node.kind {
                Kind::Widget(kind) => {
                    let kind: &dyn Any = &**kind;
                    kind.downcast_ref::<PaneMark>().map(|mark| mark.spec.clone())
                }
                _ => None,
            };
            match (marked, child.node.children.first()) {
                (Some(spec), Some(content)) => (spec, Element::from_rc(Rc::clone(content))),
                _ => (spec_of(&child), child),
            }
        })
        .collect();
    Split { panes, id: None, compact: None, made: MadeAt::here() }
}

/// What sends the command that shows a pane of a compact split.
type SetsPane = Rc<dyn Fn(usize) -> Act>;

/// Panes side by side with handles between them, from `split![..]`.
pub struct Split<C> {
    panes: Vec<(PaneSpec, Element<C>)>,
    id: Option<ElementKey>,
    /// The pane a compact room shows, and what sets it.
    compact: Option<(usize, SetsPane)>,
    /// Where the app's code made it.
    made: MadeAt,
}

impl<C> Split<C> {
    /// Names the split: its sizes are kept under `name`, which `cx.focus`
    /// finds it by as well. Two splits of a window take different names. A
    /// split without a name keeps its sizes under its panes' shape and its
    /// place in other splits, which another unnamed split of the same shape
    /// and place shares.
    #[must_use]
    pub fn id<N: Hash + Eq + std::fmt::Debug + 'static>(mut self, name: N) -> Split<C> {
        self.id = Some(ElementKey::new(name));
        self
    }
}

impl<C: 'static> Split<C> {
    /// In a compact room, shows only the pane at index `pane` as the top
    /// page of a stack of the panes before it (section 11.9), with Back,
    /// which sends `make(pane - 1)`. In wider rooms every pane shows and
    /// `pane` is not used. A pane's page is named by its `.title(..)`.
    #[must_use]
    pub fn compact_pane<G>(mut self, pane: usize, make: impl Fn(usize) -> G + 'static) -> Split<C>
    where
        C: Uses<G>,
        G: Commands + SetsValue<usize>,
    {
        self.compact = Some((pane, Rc::new(move |pane| Act::new(Rc::new(make(pane)), C::route()))));
        self
    }
}

impl<C: 'static> IntoElement<C> for Split<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let specs: Rc<[PaneSpec]> = self.panes.iter().map(|(spec, _)| spec.clone()).collect();
        let instance = Instance {
            nest: Vec::new(),
            key: key_of(self.id.as_ref(), &specs, &[]),
            laid: Vec::new(),
        };
        let here = Here { instance: Rc::new(RefCell::new(instance)), specs: Rc::clone(&specs) };
        let count = specs.len();
        let mut children = Vec::with_capacity(count * 2);
        for (index, (spec, content)) in self.panes.iter().enumerate() {
            let kind = PaneKind { here: here.clone(), index, spec: spec.clone() };
            children.push(Element::new(Kind::Widget(Rc::new(kind)), vec![content.clone()], false));
        }
        for index in 1..count {
            let kind = HandleKind { here: here.clone(), index: index - 1 };
            children.push(Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false));
        }
        let kind = SplitKind { id: self.id.clone(), here };
        let mut element = Element::new(Kind::Widget(Rc::new(kind)), children, false).made(made);
        if let Some(name) = self.id {
            let mut node = Node::clone(&element.node);
            node.name = Some(name);
            element = Element::from_rc(Rc::new(node));
        }
        match self.compact {
            Some((shown, make)) => compact_element(&element, &self.panes, shown, make),
            None => element,
        }
    }
}

impl<C: 'static> From<Split<C>> for Element<C> {
    fn from(split: Split<C>) -> Element<C> {
        split.into_element()
    }
}

/// The key of a split's sizes: its name, else the shape of its panes and
/// `nest`, the panes of other splits it stands in, so that a split inside
/// one of the same shape keeps sizes of its own.
fn key_of(id: Option<&ElementKey>, specs: &[PaneSpec], nest: &[usize]) -> ElementKey {
    id.cloned().unwrap_or_else(|| {
        let mins: Vec<u64> = specs.iter().map(|spec| spec.min.to_bits()).collect();
        ElementKey::new(("split", mins, nest.to_vec()))
    })
}

/// What one split of a window holds of itself.
struct Instance {
    /// The pane of each split around it that it stands in, outermost
    /// first.
    nest: Vec<usize>,
    /// The key of its sizes in the table.
    key: ElementKey,
    /// The widths of its last layout, which its handles move from.
    laid: Vec<f64>,
}

/// A split's own state, which it, its panes and its handles share.
#[derive(Clone)]
struct Here {
    instance: Rc<RefCell<Instance>>,
    specs: Rc<[PaneSpec]>,
}

impl Here {
    fn key(&self) -> ElementKey {
        self.instance.borrow().key.clone()
    }

    /// The sizes its handles work from: what the table keeps for it, with
    /// its own widths.
    fn sizes(&self) -> Sizes {
        let instance = self.instance.borrow();
        Sizes { laid: instance.laid.clone(), ..sizes(&instance.key) }
    }
}

thread_local! {
    /// While a split measures a pane: that pane's place among the splits
    /// around it, which a split inside takes its own from.
    static NEST: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// What the person changed in a split, kept for the life of the window.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sizes {
    /// The width each pane was last given by a handle; none for a pane
    /// that takes its share.
    wanted: Vec<Option<f64>>,
    /// Which panes are folded to a rail.
    collapsed: Vec<bool>,
    /// The widths of the asking split's last layout, which a handle moves
    /// from; the table keeps none.
    laid: Vec<f64>,
}

impl Sizes {
    /// The sizes `place` keeps.
    fn from_place(place: SplitPlace) -> Sizes {
        let wanted = |width: f64| (width.is_finite() && width > 0.0).then_some(width);
        let mut sizes = Sizes {
            wanted: place.widths.into_iter().map(wanted).collect(),
            collapsed: place.folded,
            laid: Vec::new(),
        };
        sizes.cut();
        sizes
    }

    /// What is saved of the sizes: none for a split the person left as the
    /// app has it. One they folded and unfolded is saved, or the windows of
    /// its kind would go on opening with the fold kept before.
    fn place(&self) -> Option<SplitPlace> {
        let changed = self.wanted.iter().any(Option::is_some) || !self.collapsed.is_empty();
        changed.then(|| SplitPlace {
            widths: self.wanted.iter().map(|width| width.unwrap_or(0.0)).collect(),
            folded: self.collapsed.clone(),
        })
    }

    /// Drops what the table does not keep: the panes past the most, and
    /// the widths of a layout.
    fn cut(&mut self) {
        self.wanted.truncate(MOST_PANES);
        self.collapsed.truncate(MOST_PANES);
        self.laid.clear();
    }
}

/// The sizes of a window's splits, by key, each with the count of writes
/// the table had when it was last written.
#[derive(Default)]
pub(crate) struct Splits {
    sizes: HashMap<ElementKey, (u64, Sizes)>,
    writes: u64,
    /// What was saved of the splits that did not show yet, by the text of
    /// their keys.
    saved: BTreeMap<String, SplitPlace>,
}

impl Splits {
    /// A table whose splits show with the sizes `saved` holds, by the text
    /// of their keys.
    pub(crate) fn from_saved(saved: BTreeMap<String, SplitPlace>) -> Splits {
        Splits { saved, ..Splits::default() }
    }

    /// What is saved of the splits, by the text of their keys: those the
    /// person changed, and those that did not show yet as they were saved.
    pub(crate) fn to_save(&self) -> BTreeMap<String, SplitPlace> {
        let mut saved = self.saved.clone();
        for (key, (_, sizes)) in &self.sizes {
            if let (Some(name), Some(place)) = (keep::name_of(key), sizes.place()) {
                saved.insert(name, place);
            }
        }
        saved
    }

    /// The sizes of `key`: none until a layout or a handle writes some,
    /// unless some were saved.
    fn get(&self, key: &ElementKey) -> Sizes {
        if let Some((_, sizes)) = self.sizes.get(key) {
            return sizes.clone();
        }
        let saved = || self.saved.get(&keep::name_of(key)?).cloned();
        if self.saved.is_empty() {
            return Sizes::default();
        }
        saved().map_or_else(Sizes::default, Sizes::from_place)
    }

    /// Keeps `change` of the sizes of `key`. A table full of other splits
    /// gives up the one written longest ago: each layout marks its split as
    /// shown, so that split has not been for the longest.
    fn keep(&mut self, key: &ElementKey, change: impl FnOnce(&mut Sizes)) {
        if self.sizes.len() >= MOST_SPLITS && !self.sizes.contains_key(key) {
            let oldest = self.sizes.iter().min_by_key(|(_, (written, _))| *written);
            if let Some(oldest) = oldest.map(|(oldest, _)| oldest.clone()) {
                self.sizes.remove(&oldest);
            }
        }
        self.writes += 1;
        let mut sizes = self.get(key);
        if !self.saved.is_empty()
            && let Some(name) = keep::name_of(key)
        {
            self.saved.remove(&name);
        }
        change(&mut sizes);
        sizes.cut();
        self.sizes.insert(key.clone(), (self.writes, sizes));
    }
}

/// The sizes the window's table keeps for `key`.
fn sizes(key: &ElementKey) -> Sizes {
    keep::with_splits(|table| table.get(key))
}

/// Keeps `change` of the sizes of `key` in the window's table.
fn keep(key: &ElementKey, change: impl FnOnce(&mut Sizes)) {
    keep::with_splits(|table| table.keep(key, change));
}

impl Sizes {
    fn is_collapsed(&self, pane: usize) -> bool {
        self.collapsed.get(pane).copied().unwrap_or(false)
    }

    fn set_collapsed(&mut self, pane: usize, collapsed: bool) {
        if self.collapsed.len() <= pane {
            self.collapsed.resize(pane + 1, false);
        }
        self.collapsed[pane] = collapsed;
    }

    fn set_wanted(&mut self, pane: usize, width: f64) {
        if self.wanted.len() <= pane {
            self.wanted.resize(pane + 1, None);
        }
        self.wanted[pane] = Some(width);
    }

    /// The width of pane `pane` in the last layout.
    fn width_of(&self, pane: usize) -> f64 {
        self.laid.get(pane).copied().unwrap_or(0.0)
    }

    /// Moves the handle that stands after pane `handle` by `by` logical
    /// pixels along the reading direction (a positive `by` widens that
    /// pane and narrows the next), within both panes' smallest widths.
    /// Returns how far `by` went past what the panes allowed, with the
    /// sign of `by`.
    fn moved(&mut self, specs: &[PaneSpec], handle: usize, by: f64) -> f64 {
        let (left, right) = (handle, handle + 1);
        if right >= specs.len() || self.is_collapsed(left) || self.is_collapsed(right) {
            return 0.0;
        }
        let (was_left, was_right) = (self.width_of(left), self.width_of(right));
        let total = was_left + was_right;
        let least = specs[left].min.min(total);
        let most = (total - specs[right].min).max(least);
        let wanted = was_left + by;
        let now = wanted.clamp(least, most);
        self.set_wanted(left, now);
        self.set_wanted(right, total - now);
        wanted - now
    }

    /// Whether the handle after pane `handle` has a collapsed pane beside
    /// it.
    fn folds_beside(&self, handle: usize) -> bool {
        self.is_collapsed(handle) || self.is_collapsed(handle + 1)
    }

    /// Opens the folded panes beside the handle after pane `handle`.
    fn open_beside(&mut self, handle: usize) {
        for pane in [handle, handle + 1] {
            if self.is_collapsed(pane) {
                self.set_collapsed(pane, false);
            }
        }
    }

    /// Folds the first collapsible pane beside the handle after pane
    /// `handle`; false when neither folds.
    fn fold_beside(&mut self, specs: &[PaneSpec], handle: usize) -> bool {
        let Some(pane) = [handle, handle + 1]
            .into_iter()
            .find(|pane| specs.get(*pane).is_some_and(|s| s.collapsible))
        else {
            return false;
        };
        self.set_collapsed(pane, true);
        true
    }
}

/// The widths of `specs`' panes in a room `room` wide, from what the
/// person chose in `sizes`: a pane takes its stored width, else its own
/// fixed length, else a share of what is left; a collapsed pane is a
/// rail. When the widths do not add up to the room the last panes give
/// way down to their smallest, or, when none is flexible, the last pane
/// takes up the slack.
fn distribute(room: f64, specs: &[PaneSpec], sizes: &Sizes) -> Vec<f64> {
    let count = specs.len();
    let gaps = DIVIDER * count.saturating_sub(1) as f64;
    let room = (room - gaps).max(0.0);
    let mut widths = vec![0.0; count];
    let mut shares = vec![0.0; count];
    for (index, spec) in specs.iter().enumerate() {
        let wanted = sizes.wanted.get(index).copied().flatten();
        if sizes.is_collapsed(index) {
            widths[index] = RAIL;
        } else if let Some(width) = wanted {
            widths[index] = width.max(spec.min);
        } else if let Length::Fixed(width) = spec.width {
            widths[index] = width.max(spec.min);
        } else {
            shares[index] = f64::from(spec.width.shares().unwrap_or(1));
        }
    }
    let share_total: f64 = shares.iter().sum();
    let fixed: f64 = widths.iter().sum();
    if share_total > 0.0 {
        let left = (room - fixed).max(0.0);
        for (index, share) in shares.iter().enumerate().filter(|(_, share)| **share > 0.0) {
            widths[index] = (left * share / share_total).max(specs[index].min);
        }
    } else if let Some(last) = (0..count).rev().find(|pane| !sizes.is_collapsed(*pane)) {
        widths[last] = (widths[last] + room - fixed).max(specs[last].min);
    }
    let mut excess = widths.iter().sum::<f64>() - room;
    for index in (0..count).rev() {
        if excess <= 0.0 {
            break;
        }
        let least = if sizes.is_collapsed(index) { RAIL } else { specs[index].min };
        let give = (widths[index] - least).clamp(0.0, excess);
        widths[index] -= give;
        excess -= give;
    }
    widths
}

/// The split: its panes, then the handles between them.
#[derive(Clone)]
struct SplitKind {
    id: Option<ElementKey>,
    here: Here,
}

impl ElementKind for SplitKind {
    fn name(&self) -> &'static str {
        "split"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(SplitWidget { kind: self.clone() })
    }
}

struct SplitWidget {
    kind: SplitKind,
}

impl AnyWidget for SplitWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<SplitKind>() {
            if kind.here.specs != self.kind.here.specs || kind.id != self.kind.id {
                cx.relayout();
            }
            // The new view's panes and handles read the state this split
            // has, which no layout may follow to write again.
            if !Rc::ptr_eq(&kind.here.instance, &self.kind.here.instance) {
                let old = self.kind.here.instance.borrow();
                let mut new = kind.here.instance.borrow_mut();
                new.nest.clone_from(&old.nest);
                new.laid.clone_from(&old.laid);
                new.key = key_of(kind.id.as_ref(), &kind.here.specs, &new.nest);
            }
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let specs = Rc::clone(&self.kind.here.specs);
        let count = specs.len();
        let nest = {
            let mut instance = self.kind.here.instance.borrow_mut();
            // A split laid out on its own keeps the place the splits
            // around it gave it.
            let around = NEST.with_borrow(Clone::clone);
            if !around.is_empty() {
                instance.nest = around;
                instance.key = key_of(self.kind.id.as_ref(), &specs, &instance.nest);
            }
            instance.nest.clone()
        };
        let measure = |cx: &mut LayoutCx<'_>, index: usize, room: Constraints| {
            let outer = NEST.replace([nest.as_slice(), &[index]].concat());
            let size = cx.measure(index, room);
            NEST.set(outer);
            size
        };
        let key = self.kind.here.key();
        let stored = sizes(&key);
        let finite = room.max.width.is_finite();
        let widths = if finite {
            distribute(room.max.width, &specs, &stored)
        } else {
            let loose = Constraints::loose(Size::new(f64::INFINITY, room.max.height));
            (0..count).map(|index| measure(cx, index, loose).width).collect()
        };
        let height = if room.max.height.is_finite() { room.max.height } else { 0.0 };
        let mut x = 0.0;
        let mut tallest = height;
        let mut places = Vec::with_capacity(count);
        for (index, width) in widths.iter().enumerate() {
            let fit = Constraints {
                min: Size::new(*width, height),
                max: Size::new(*width, room.max.height),
            };
            let size = measure(cx, index, fit);
            tallest = tallest.max(size.height);
            places.push((x, size));
            x += width + DIVIDER;
        }
        for (index, (at, size)) in places.iter().enumerate() {
            cx.place(index, Point::new(*at, 0.0), Size::new(size.width, tallest));
        }
        for (handle, (at, size)) in places.iter().take(count.saturating_sub(1)).enumerate() {
            let middle = at + size.width + DIVIDER / 2.0;
            let origin = Point::new(middle - GRAB / 2.0, 0.0);
            let strip = Size::new(GRAB, tallest);
            cx.measure(count + handle, Constraints::tight(strip));
            cx.place(count + handle, origin, strip);
        }
        let total = (x - DIVIDER).max(0.0);
        // A layout counts as a write, so a split on screen is not the one a
        // full table gives up.
        keep(&key, |_| {});
        self.kind.here.instance.borrow_mut().laid = widths;
        room.fit(Size::new(total, tallest))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut crate::render::Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// A pane: its content, or a rail while it is collapsed.
#[derive(Clone)]
struct PaneKind {
    here: Here,
    index: usize,
    spec: PaneSpec,
}

impl ElementKind for PaneKind {
    fn name(&self) -> &'static str {
        "pane"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PaneWidget { kind: self.clone(), hot: false })
    }
}

struct PaneWidget {
    kind: PaneKind,
    /// Whether the pointer is over the rail.
    hot: bool,
}

impl PaneWidget {
    fn collapsed(&self) -> bool {
        sizes(&self.kind.here.key()).is_collapsed(self.kind.index)
    }

    /// Opens the folded pane.
    fn open(&self, cx: &mut EventCx<'_>) {
        keep(&self.kind.here.key(), |kept| kept.set_collapsed(self.kind.index, false));
        cx.relayout();
        cx.accessibility_changed();
    }
}

impl AnyWidget for PaneWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<PaneKind>() {
            if kind.spec.title != self.kind.spec.title {
                cx.accessibility_changed();
            }
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let all = |most: f64| if most.is_finite() { most } else { 0.0 };
        let size = room.fit(Size::new(all(room.max.width), all(room.max.height)));
        if cx.len() > 0 && !self.collapsed() {
            let content = cx.measure(0, Constraints::tight(size));
            cx.place(0, Point::new(0.0, 0.0), content);
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut crate::render::Painter<'_>) {
        if !self.collapsed() {
            cx.paint_children(painter);
            return;
        }
        let bounds = cx.bounds();
        painter.fill(&bounds, cx.color(Token::Background));
        let toward_start = cx.direction() == Direction::RightToLeft;
        let (tall, wide) = (10.0, 6.0);
        let middle = Point::new(bounds.left() + bounds.width() / 2.0, bounds.top() + 20.0);
        let (near, far) = if toward_start {
            (middle.x + wide / 2.0, middle.x - wide / 2.0)
        } else {
            (middle.x - wide / 2.0, middle.x + wide / 2.0)
        };
        let mut chevron = Path::new();
        chevron.move_to(Point::new(near, middle.y - tall / 2.0));
        chevron.line_to(Point::new(far, middle.y));
        chevron.line_to(Point::new(near, middle.y + tall / 2.0));
        let ink = if self.hot { Token::Text } else { Token::Muted };
        painter.stroke(&chevron, cx.color(ink), &StrokeStyle::new(1.5));
    }

    fn region(&self) -> bool {
        !self.collapsed()
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if !self.collapsed() {
            return Handled::No;
        }
        if let Event::Action(Action::Default) = event {
            self.open(cx);
            return Handled::Yes;
        }
        let Event::Pointer(pointer) = event else { return Handled::No };
        let hot = !matches!(pointer.phase(), PointerPhase::Leave | PointerPhase::Cancel);
        if hot != self.hot {
            self.hot = hot;
            cx.repaint();
        }
        if hot {
            cx.set_cursor(CursorShape::Pointer);
        }
        let opens = pointer.phase() == PointerPhase::Down
            && pointer.button().is_none_or(|button| button == PointerButton::Primary);
        if opens {
            self.open(cx);
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if self.collapsed() {
            node.set_role(Role::Button);
            node.set_name(pane_title(&self.kind.spec, self.kind.index));
            node.add_action(Action::Default);
            node.set_state(State::Collapsed);
        } else if let Some(title) = &self.kind.spec.title {
            node.set_role(Role::Group);
            node.set_name(title.clone());
        }
    }
}

/// The handle after pane `index`: the divider and its grab strip.
#[derive(Clone)]
struct HandleKind {
    here: Here,
    index: usize,
}

impl ElementKind for HandleKind {
    fn name(&self) -> &'static str {
        "split_handle"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(HandleWidget {
            kind: self.clone(),
            hot: false,
            grab: None,
            overshoot: 0.0,
            last_press: None,
        })
    }
}

struct HandleWidget {
    kind: HandleKind,
    hot: bool,
    /// While the button is down: where in the strip, along the reading
    /// direction, the pointer took hold.
    grab: Option<f64>,
    /// How far a drag has gone past the smallest width of a pane.
    overshoot: f64,
    /// When the last press was, for a double-click.
    last_press: Option<u64>,
}

impl HandleWidget {
    /// The pointer's place along the reading direction in the strip.
    fn along(position: Point, direction: Direction) -> f64 {
        match direction {
            Direction::LeftToRight => position.x,
            Direction::RightToLeft => GRAB - position.x,
        }
    }

    /// Moves the handle by `by` along the reading direction, folding the
    /// pane a drag pushed far enough past its smallest width.
    fn move_by(&mut self, cx: &mut EventCx<'_>, by: f64) {
        let HandleKind { here, index } = &self.kind;
        let (key, specs) = (here.key(), &here.specs);
        let laid = here.instance.borrow().laid.clone();
        let mut over = 0.0;
        let mut folded = false;
        keep(&key, |kept| {
            if kept.folds_beside(*index) {
                return;
            }
            kept.laid = laid;
            over = kept.moved(specs, *index, by);
            self.overshoot = if over == 0.0 { 0.0 } else { self.overshoot + over };
            let pane = if self.overshoot < -COLLAPSE_PAST {
                Some(*index)
            } else if self.overshoot > COLLAPSE_PAST {
                Some(*index + 1)
            } else {
                None
            };
            if let Some(pane) = pane.filter(|pane| specs[*pane].collapsible) {
                kept.set_collapsed(pane, true);
                folded = true;
            }
        });
        if folded {
            self.overshoot = 0.0;
            self.grab = None;
        }
        cx.relayout();
        cx.accessibility_changed();
    }

    /// Folds a pane beside the handle, or opens the folded one.
    fn toggle(&mut self, cx: &mut EventCx<'_>) {
        let HandleKind { here, index } = &self.kind;
        keep(&here.key(), |kept| {
            if kept.folds_beside(*index) {
                kept.open_beside(*index);
            } else {
                kept.fold_beside(&here.specs, *index);
            }
        });
        cx.relayout();
        cx.accessibility_changed();
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let direction = cx.direction();
        let along = HandleWidget::along(pointer.position(), direction);
        let was = (self.hot, self.grab.is_some());
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => {
                self.hot = true;
                cx.set_cursor(CursorShape::ColumnResize);
                if let Some(grab) = self.grab {
                    let by = along - grab;
                    if sizes(&self.kind.here.key()).folds_beside(self.kind.index) {
                        if by.abs() >= OPEN_DRAG {
                            keep(&self.kind.here.key(), |kept| kept.open_beside(self.kind.index));
                            cx.relayout();
                            cx.accessibility_changed();
                        }
                    } else {
                        self.move_by(cx, by);
                    }
                }
            }
            PointerPhase::Down => {
                self.hot = true;
                self.grab = Some(along);
                self.overshoot = 0.0;
                let double = self
                    .last_press
                    .is_some_and(|at| pointer.time().saturating_sub(at) <= DOUBLE_CLICK);
                self.last_press = (!double).then_some(pointer.time());
                if double {
                    self.grab = None;
                    self.toggle(cx);
                }
            }
            PointerPhase::Up => self.grab = None,
            PointerPhase::Leave | PointerPhase::Cancel => {
                self.hot = false;
                self.grab = None;
            }
            PointerPhase::Scroll | PointerPhase::PenGesture => {}
        }
        if was != (self.hot, self.grab.is_some()) {
            cx.repaint();
        }
        Handled::Yes
    }

    fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || held.control || held.alt || held.logo {
            return Handled::No;
        }
        let Key::Named(named) = key.key() else { return Handled::No };
        let forward = match cx.direction() {
            Direction::LeftToRight => Named::Right,
            Direction::RightToLeft => Named::Left,
        };
        match *named {
            Named::Right | Named::Left => {
                let by = if *named == forward { KEY_STEP } else { -KEY_STEP };
                if sizes(&self.kind.here.key()).folds_beside(self.kind.index) {
                    keep(&self.kind.here.key(), |kept| kept.open_beside(self.kind.index));
                    cx.relayout();
                    cx.accessibility_changed();
                } else {
                    self.overshoot = 0.0;
                    self.move_by(cx, by);
                }
            }
            Named::Enter if !held.shift => self.toggle(cx),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn act(&mut self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        match action {
            Action::Increment => self.move_by(cx, KEY_STEP),
            Action::Decrement => self.move_by(cx, -KEY_STEP),
            Action::SetValue(width) => {
                let by = *width - self.kind.here.sizes().width_of(self.kind.index);
                self.move_by(cx, by);
            }
            Action::Expand | Action::Collapse => self.toggle(cx),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    /// The range of the left pane's width the handle moves it through.
    fn range(&self) -> (f64, f64) {
        let stored = self.kind.here.sizes();
        let (left, right) = (self.kind.index, self.kind.index + 1);
        let total = stored.width_of(left) + stored.width_of(right);
        let specs = &self.kind.here.specs;
        let least = specs[left].min.min(total);
        (least, (total - specs[right].min).max(least))
    }
}

impl AnyWidget for HandleWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<HandleKind>() {
            if kind.here.specs != self.kind.here.specs {
                cx.accessibility_changed();
            }
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(GRAB, room.max.height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut crate::render::Painter<'_>) {
        let bounds = cx.bounds();
        let line = Rect::new(
            Point::new(bounds.left() + (GRAB - DIVIDER) / 2.0, bounds.top()),
            Size::new(DIVIDER, bounds.height()),
        );
        let held = self.grab.is_some();
        let lit = held || self.hot;
        if lit {
            let (fill, edge) = if held {
                ("button.pressed.1", "button.pressed.border")
            } else {
                ("button.hover.1", "button.hover.border")
            };
            let strip = Rect::new(
                Point::new(bounds.left() + 0.5, bounds.top()),
                Size::new(GRAB - 1.0, bounds.height()),
            );
            painter.fill(&strip, cx.color_named(fill));
            painter.stroke(&strip, cx.color_named(edge), &StrokeStyle::new(1.0));
        }
        painter.fill(&line, cx.color(Token::Border));
        if lit || cx.ringed() {
            // Dots on the divider say it can be moved without relying on
            // color.
            let middle = bounds.top() + bounds.height() / 2.0;
            let x = bounds.left() + GRAB / 2.0;
            for step in [-6.0, 0.0, 6.0] {
                painter
                    .fill(&Circle::new(Point::new(x, middle + step), 1.0), cx.color(Token::Muted));
            }
        }
        if cx.ringed() {
            let ring = Rect::new(
                Point::new(bounds.left() + (GRAB - 3.0) / 2.0, bounds.top()),
                Size::new(3.0, bounds.height()),
            );
            painter.stroke(
                &RoundedRect::new(ring.inset(-1.0), 2.0),
                cx.color(Token::Focus),
                &StrokeStyle::new(2.0),
            );
        }
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) => self.key(cx, key),
            Event::Action(action) => self.act(cx, action),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let stored = self.kind.here.sizes();
        let (least, most) = self.range();
        node.set_role(Role::Separator);
        node.set_name(Text::message("dukui-split-resize"));
        node.set_value(stored.width_of(self.kind.index).clamp(least, most), least..=most);
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        node.add_action(Action::SetValue(stored.width_of(self.kind.index)));
        if stored.folds_beside(self.kind.index) {
            node.set_state(State::Collapsed);
            node.add_action(Action::Expand);
        } else if self.kind.here.specs[self.kind.index..=self.kind.index + 1]
            .iter()
            .any(|spec| spec.collapsible)
        {
            node.set_state(State::Expanded);
            node.add_action(Action::Collapse);
        }
    }
}

/// The pane's content as a page of the stack a compact room shows.
struct Compact<C> {
    /// The split as wider rooms show it.
    wide: Rc<Node>,
    panes: Vec<(Text, Element<C>)>,
    shown: usize,
    make: SetsPane,
}

impl<C: 'static> DeferredSource for Compact<C> {
    fn owner_type(&self) -> &'static str {
        "split"
    }

    fn build(&self, _owner: &dyn Any, ask: &Ask) -> Option<Rc<Node>> {
        if ask.class != SizeClass::Compact {
            return Some(Rc::clone(&self.wide));
        }
        // A split of no panes is a stack of no pages.
        let path: Vec<usize> = (0..self.panes.len()).take(self.shown.saturating_add(1)).collect();
        let forward = controls::pages::ahead(ask.serial, &path).into_iter().next();
        let page_of = |pane: &usize| {
            let (title, content) = &self.panes[*pane];
            controls::Page::new(title.clone(), content.clone())
        };
        let make = |path: Vec<usize>| (self.make)(path.last().copied().unwrap_or(0));
        Some(controls::pages::stack_node(&path, forward, &make, &page_of))
    }

    fn rebuild(&self, used: &Ask, now: Size) -> bool {
        used.class != SizeClass::of(now.width)
    }

    fn held(&self) -> Vec<&Rc<Node>> {
        self.panes.iter().map(|(_, content)| &content.node).collect()
    }

    fn holding(&self, held: Vec<Rc<Node>>) -> Option<Rc<dyn DeferredSource>> {
        let mut wide = Node::clone(&self.wide);
        // The nodes of the panes come first, before the handles, and each
        // has its pane's content as its one child.
        for (pane, content) in wide.children.iter_mut().zip(&held) {
            *pane = Rc::new(Node { children: vec![Rc::clone(content)], ..Node::clone(pane) });
        }
        let titles = self.panes.iter().map(|(title, _)| title.clone());
        let panes = titles.zip(held.into_iter().map(Element::<C>::from_rc)).collect();
        let make = Rc::clone(&self.make);
        Some(Rc::new(Compact { wide: Rc::new(wide), panes, shown: self.shown, make }))
    }
}

/// The name of the pane at `index` of `spec`: its `.title(..)`, else its
/// number, counted from 1, as its rail and its compact page are read.
fn pane_title(spec: &PaneSpec, index: usize) -> Text {
    spec.title.clone().unwrap_or_else(|| Text::message("dukui-split-pane").arg("number", index + 1))
}

/// The split in `element` after `.compact_pane(..)`: a deferred node whose
/// source is the stack of panes.
fn compact_element<C: 'static>(
    wide: &Element<C>,
    panes: &[(PaneSpec, Element<C>)],
    shown: usize,
    make: SetsPane,
) -> Element<C> {
    let panes = panes
        .iter()
        .enumerate()
        .map(|(index, (spec, content))| (pane_title(spec, index), content.clone()))
        .collect();
    let source = Compact::<C> { wide: Rc::clone(&wide.node), panes, shown, make };
    Element::new(Kind::Widget(Rc::new(DeferredKind::new(Rc::new(source)))), Vec::new(), false)
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "testing"))]
mod golden;
