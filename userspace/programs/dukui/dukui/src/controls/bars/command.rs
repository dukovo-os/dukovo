// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `command_bar![item(command), ..]`: the bar of commands under a window's
//! title bar (sections 12 and 20.1 of the design).
//!
//! The entries are the data a menu is made of. Each shows as a flat button
//! with the command's icon and label, in a row that is one stop of Tab's
//! with the arrow keys moving inside it (`Toolbar` for the screen reader).
//! An entry's tip has its key and, while it can't run, the reason. A
//! submenu shows as a flat button that opens it, and the entries of
//! `.end(..)` are at the bar's other end.
//!
//! When the row does not fit, entries leave from its end one at a time, or
//! the choices of one together, and those marked `.keep_visible()` after all
//! the others, into the More button, which always shows then; they come back
//! in order as the bar grows. The More menu is built from the entries that
//! left when it opens, so it holds each one's label, state and shortcut as
//! any menu does.
//!
//! `.customizable(name)` lets the person arrange the bar from its context
//! menu (`customize`): the entries the app gave and the `.optional(..)`
//! ones are all children of the bar, each keyed by its entry, in the
//! order of the person's layout and then the ones it leaves out, so Tab,
//! the arrows and the screen reader meet them in the order the bar shows.
//! A change of the layout asks for the window's view again.
//!
//! When a bar shows the wrong entries, read `Fitted` in `fit`: it is what
//! the layout decided; when its More menu is wrong, read the `Overflow` the
//! layout filled.

use std::any::Any;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::customize::{self, MOST_ENTRIES, Mode, Row, Session};
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, Route, label_message};
use crate::controls::look::{
    LookState, Shown, Touch, at_start, control_height, from_start, paint_icon, same_act, two_stops,
};
use crate::controls::menu::{
    Beside, Check, Entry, Mark, MenuArg, MenuSource, Placed, Spec, bar_menu_button,
};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::i18n::Translations;
use crate::log;
use crate::render::Painter;
use crate::standard::Standard;
use crate::text::{Parts, Text};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerPhase, PopupEvent, Surface, SurfaceKind, UpdateCx,
};
use crate::window_tree::env::{Direction, Env};

/// Room between the bar's edge and its first entry, and between entries.
const PADDING: f64 = 6.0;
const GAP: f64 = 2.0;

/// Room between an entry's edge and its icon or label, and between its
/// icon and its label.
const ACROSS: f64 = 8.0;
const BEFORE_LABEL: f64 = 5.0;

/// Room above and below the entries.
const DOWN: f64 = 3.0;

/// The narrowest a window is, in logical pixels, for which the entries
/// kept visible must fit beside the More button: the least width a window
/// takes (section 20.1). A window's own least width is not known to its
/// widgets, so the bar measures against the least of all.
const NARROWEST: f64 = 320.0;

/// An entry of a bar, as the macro collected it.
#[derive(Clone)]
pub(super) struct Slot {
    spec: Spec,
    shows: Shows,
}

/// How a bar shows an entry.
#[derive(Clone, Copy, Debug, Default)]
struct Shows {
    /// It stays in the bar while any other can leave.
    keep: bool,
    /// Its icon stands for its label.
    bare: bool,
    /// It stands at the bar's end.
    end: bool,
}

/// Entries as a command bar takes them: opaque to an app.
#[doc(hidden)]
#[derive(Default)]
pub struct Slots(Vec<Slot>);

/// What a command bar takes as an entry: what `item(command)`,
/// `check_item(..)` and `radio_items(..)` make, with `Standard::Undo` and
/// `Standard::Redo` as the only standard commands, a menu that `submenu(..)`
/// makes, `menu::separator()`, one marked `.keep_visible()` or
/// `.icon_only()`, or an `Option` or a `Vec` of them.
pub trait IntoBarEntries<C> {
    /// The entries.
    #[doc(hidden)]
    fn into_bar_entries(self) -> Slots;
}

impl<C> IntoBarEntries<C> for Entry<C> {
    fn into_bar_entries(self) -> Slots {
        Slots(slots_of(self, Shows::default()))
    }
}

impl<C, E: IntoBarEntries<C>> IntoBarEntries<C> for Option<E> {
    fn into_bar_entries(self) -> Slots {
        self.map_or_else(Slots::default, E::into_bar_entries)
    }
}

impl<C, E: IntoBarEntries<C>> IntoBarEntries<C> for Vec<E> {
    fn into_bar_entries(self) -> Slots {
        Slots(self.into_iter().flat_map(|entry| entry.into_bar_entries().0).collect())
    }
}

impl<C, E: IntoBarEntries<C>, const N: usize> IntoBarEntries<C> for [E; N] {
    fn into_bar_entries(self) -> Slots {
        Slots(self.into_iter().flat_map(|entry| entry.into_bar_entries().0).collect())
    }
}

/// An entry, and how a bar shows it.
pub struct Kept<C>(Entry<C>, Shows);

impl<C> IntoBarEntries<C> for Kept<C> {
    fn into_bar_entries(self) -> Slots {
        Slots(slots_of(self.0, self.1))
    }
}

/// Adds `.keep_visible()` and `.icon_only()` to the entries a command bar takes.
pub trait KeepVisible<C> {
    /// Keeps the entry in the bar while any other entry can leave into
    /// More. Where those kept do not fit either, as with a very large text,
    /// they leave too, from the bar's end, so that each can be reached. The
    /// log warns, once, when the entries kept do not fit the narrowest
    /// width a window has.
    #[must_use]
    fn keep_visible(self) -> Kept<C>;

    /// Shows the entry's icon, or that of the standard command it handles, in
    /// place of its label, which is its tooltip then. In More it has both. An
    /// entry without an icon keeps its label.
    #[must_use]
    fn icon_only(self) -> Kept<C>;
}

impl<C> KeepVisible<C> for Entry<C> {
    fn keep_visible(self) -> Kept<C> {
        Kept(self, Shows::default()).keep_visible()
    }

    fn icon_only(self) -> Kept<C> {
        Kept(self, Shows::default()).icon_only()
    }
}

impl<C> KeepVisible<C> for Kept<C> {
    fn keep_visible(self) -> Kept<C> {
        Kept(self.0, Shows { keep: true, ..self.1 })
    }

    fn icon_only(self) -> Kept<C> {
        Kept(self.0, Shows { bare: true, ..self.1 })
    }
}

fn slots_of<C>(entry: Entry<C>, shows: Shows) -> Vec<Slot> {
    entry.specs.into_iter().filter_map(|spec| slot_of(spec, shows)).collect()
}

/// The slot of `spec`, or none for what a bar cannot show.
fn slot_of(spec: Spec, shows: Shows) -> Option<Slot> {
    match spec {
        Spec::Command { .. } | Spec::Submenu { .. } | Spec::Lazy { .. } | Spec::Separator => {
            Some(Slot { spec, shows })
        }
        Spec::Standard { standard: Standard::Undo | Standard::Redo, .. } => {
            Some(Slot { spec, shows })
        }
        Spec::Standard { .. } => {
            log::bug(format_args!(
                "of the standard commands a command bar holds Undo and Redo, which the window \
                 itself runs: the others are in a menu"
            ));
            None
        }
        Spec::Group { .. } | Spec::Heading(_) | Spec::Details { .. } => {
            log::bug(format_args!(
                "a command bar holds `item(..)`, `check_item(..)`, `radio_items(..)`, \
                 `submenu(..)` and separators, not a standard menu"
            ));
            None
        }
    }
}

/// What a command bar macro pushes its entries into: it ties the entries
/// to the component's commands `C`.
#[doc(hidden)]
pub struct Collector<C> {
    slots: Vec<Slot>,
    _commands: PhantomData<fn() -> C>,
}

impl<C> Collector<C> {
    /// Adds `entry`, which may be an `Option`.
    pub fn push(&mut self, entry: impl IntoBarEntries<C>) {
        self.slots.extend(entry.into_bar_entries().0);
    }
}

/// A bar of commands, as `command_bar![..]` makes it.
pub struct CommandBar<C> {
    given: Vec<Slot>,
    optional: Vec<Slot>,
    end: Vec<Slot>,
    inline: bool,
    name: Option<Rc<str>>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// The bar of the entries `fill` pushes, as `command_bar!` makes it.
#[doc(hidden)]
#[track_caller]
pub fn command_bar_of<C>(fill: impl FnOnce(&mut Collector<C>)) -> CommandBar<C> {
    let mut entries = Collector { slots: Vec::new(), _commands: PhantomData };
    fill(&mut entries);
    CommandBar {
        given: entries.slots,
        optional: Vec::new(),
        end: Vec::new(),
        inline: false,
        name: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C> CommandBar<C> {
    /// Lets the person add, remove and reorder the bar's entries from its
    /// context menu, choosing from the entries given and the `.optional`
    /// ones, and put the app's layout back. The layout is kept for the next
    /// time the app runs, under `name`, which no other bar of the app has.
    #[must_use]
    pub fn customizable(mut self, name: impl AsRef<str>) -> CommandBar<C> {
        self.name = Some(Rc::from(name.as_ref()));
        self
    }

    /// Entries at the bar's end, after the room that the others leave, as
    /// how the window shows its content, and its help. They are the first
    /// that leave into More, but for those marked `.keep_visible()`. The
    /// person's layout has no say in them.
    #[must_use]
    pub fn end(mut self, entries: impl IntoBarEntries<C>) -> CommandBar<C> {
        let at_end = |slot: Slot| Slot { shows: Shows { end: true, ..slot.shows }, ..slot };
        self.end.extend(entries.into_bar_entries().0.into_iter().map(at_end));
        self
    }

    /// Has the bar as wide as its entries, on the ground it lies on: for a
    /// few commands beside other controls. Entries still leave it when there
    /// is less room than that.
    #[must_use]
    pub fn inline(mut self) -> CommandBar<C> {
        self.inline = true;
        self
    }

    /// Entries the bar does not show until the person adds them in
    /// Customize Toolbar.
    #[must_use]
    pub fn optional(mut self, entries: impl IntoBarEntries<C>) -> CommandBar<C> {
        self.optional.extend(entries.into_bar_entries().0);
        self
    }
}

/// A row of the commands given, flat, with the ones that do not fit in a
/// More menu.
#[macro_export]
macro_rules! command_bar {
    ($($entry:expr),* $(,)?) => {
        $crate::__private::command_bar_of(|entries| { $(entries.push($entry);)* })
    };
}

/// What a bar knows of one entry: the key it has in a layout, its data,
/// and how it shows.
#[derive(Clone)]
struct Known {
    key: String,
    spec: Spec,
    shows: Shows,
}

impl Known {
    /// The element the bar shows it as.
    fn element<C>(&self) -> Element<C> {
        let bare = self.shows.bare;
        match &self.spec {
            Spec::Command { act, label, check, beside, .. } => {
                let kind = ItemKind {
                    act: act.clone(),
                    label: label.clone(),
                    keys: beside.clone(),
                    check: check.clone(),
                    bare,
                };
                Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
            }
            Spec::Standard { standard, .. } => {
                let act = Act::new(Rc::new(*standard), Route::Own);
                let kind = ItemKind { act, label: None, keys: None, check: Check::None, bare };
                Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
            }
            Spec::Submenu { label, mark, .. } | Spec::Lazy { label, mark, .. } => {
                // A button has no place for a picture; it shows in More.
                let icon = match mark {
                    Some(Mark::Icon(name)) => Some(*name),
                    Some(Mark::Picture(_)) | None => None,
                };
                MenuArg::of_submenu(&self.spec).map_or_else(Element::empty, |menu| {
                    bar_menu_button(label.clone(), icon, bare, menu).into_element()
                })
            }
            _ => Element::new(Kind::Widget(Rc::new(DividerKind)), Vec::new(), false),
        }
    }
}

/// The keys of `specs`, each different from the others: a command's id,
/// with the message or the words of the choice's label for a radio item,
/// those of its label for a menu, and for a separator the key of the entry
/// before it, which an entry that comes or goes elsewhere does not move.
/// They are written to disk, so what changes from view to view or with a
/// translation is no part of them: a check item's value, a command's
/// target, a label's English and arguments.
fn keys_of(specs: &[Spec]) -> Vec<String> {
    fn said(label: &Text) -> &str {
        match label.parts() {
            Parts::Message { id, .. } => id,
            Parts::Words(words) => words,
        }
    }
    let mut keys: Vec<String> = Vec::with_capacity(specs.len());
    for spec in specs {
        let mut key = match spec {
            Spec::Command { act, label, check: Check::Radio(_), .. } => {
                format!("{} {}", act.command.id(), label.as_ref().map_or_default(said))
            }
            Spec::Command { act, .. } => act.command.id().to_owned(),
            Spec::Standard { standard, .. } => Commands::id(standard).to_owned(),
            Spec::Submenu { label, .. } | Spec::Lazy { label, .. } => match label.parts() {
                Parts::Message { id, .. } => id.to_owned(),
                Parts::Words(words) => words.to_owned(),
            },
            _ => format!("-{}", keys.last().map_or("", String::as_str)),
        };
        while keys.contains(&key) {
            key.push('+');
        }
        keys.push(key);
    }
    keys
}

impl<C> IntoElement<C> for CommandBar<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        if self.name.is_none() && !self.optional.is_empty() {
            log::bug(format_args!(
                "a command bar has `.optional(..)` entries and no `.customizable(name)`: they \
                 can only be added where the person can arrange the bar"
            ));
        }
        let given = self.given.len();
        let arranged = self.given.into_iter().chain(self.optional).take(MOST_ENTRIES);
        let all: Vec<Slot> = arranged.chain(self.end).collect();
        let specs: Vec<Spec> = all.iter().map(|slot| slot.spec.clone()).collect();
        let keys = keys_of(&specs);
        let defaults: Vec<String> = keys.iter().take(given).cloned().collect();
        let in_app_order: Vec<Known> = keys
            .into_iter()
            .zip(all)
            .map(|(key, slot)| Known { key, spec: slot.spec, shows: slot.shows })
            .collect();
        // The children follow the person's layout, the entries it leaves
        // out after the rest, so Tab, the arrows and the screen reader
        // meet the entries in the order the bar shows them (section 20.1).
        let layout = self.name.as_deref().map(|name| customize::keys(name, &defaults));
        let shown = places_of(&in_app_order, layout.as_ref().unwrap_or(&defaults));
        let order: Vec<usize> = shown
            .iter()
            .copied()
            .chain((0..in_app_order.len()).filter(|at| !shown.contains(at)))
            .collect();
        let known: Vec<Known> = order.iter().map(|at| in_app_order[*at].clone()).collect();
        let mut acts = Vec::new();
        let mut children: Vec<Element<C>> = Vec::with_capacity(known.len() + 1);
        for entry in &known {
            entry.spec.acts(&mut acts);
            children.push(entry.element().key(entry.key.clone()));
        }
        let overflow = Rc::new(Overflow::default());
        let source: Rc<dyn MenuSource> = Rc::new(OverflowSource { overflow: Rc::clone(&overflow) });
        let more = bar_menu_button::<C>(
            Text::message("dukui-bar-more"),
            None,
            false,
            MenuArg::from_source(source),
        );
        children.push(more.into_element());
        let kind = BarKind {
            known: Rc::new(known),
            in_app_order: Rc::new(in_app_order),
            defaults: Rc::new(defaults),
            inline: self.inline,
            name: self.name,
            overflow,
        };
        let mut bar = Element::new(Kind::Widget(Rc::new(kind)), children, false).made(made);
        Rc::make_mut(&mut bar.node).offers = acts;
        bar
    }
}

/// The places in `known` of the entries whose keys are `keys`, in their
/// order: a key the bar no longer has drops out.
fn places_of(known: &[Known], keys: &[String]) -> Vec<usize> {
    let mut order = Vec::with_capacity(keys.len());
    for key in keys {
        if let Some(at) = known.iter().position(|entry| entry.key == *key)
            && !order.contains(&at)
        {
            order.push(at);
        }
    }
    order
}

/// The entries that left the bar, which its More menu holds: the layout
/// fills it, and the menu reads it when it opens.
#[derive(Default)]
struct Overflow {
    left: RefCell<Vec<Spec>>,
}

/// The More menu's source: whatever left the bar.
struct OverflowSource {
    overflow: Rc<Overflow>,
}

impl MenuSource for OverflowSource {
    fn owner_type(&self) -> &'static str {
        "command bar"
    }

    fn build(&self, _owner: &dyn Any) -> Option<Vec<Spec>> {
        Some(self.overflow.left.borrow().clone())
    }
}

#[derive(Clone)]
struct BarKind {
    /// The entries in the order of the bar's children.
    known: Rc<Vec<Known>>,
    /// The entries in the order the app gave them, the optional ones
    /// last, as the dialog lists them.
    in_app_order: Rc<Vec<Known>>,
    /// The keys of the entries the app gave in the bar, which Reset puts
    /// back.
    defaults: Rc<Vec<String>>,
    name: Option<Rc<str>>,
    /// Whether it is as wide as its entries and has no ground.
    inline: bool,
    overflow: Rc<Overflow>,
}

impl ElementKind for BarKind {
    fn name(&self) -> &'static str {
        "command_bar"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(BarWidget {
            kind: self.clone(),
            translations: Rc::clone(&cx.env.translations),
            session: Session::new(),
            fitted: Fitted::default(),
            size: Size::default(),
            at: Rect::default(),
            warned: false,
            surface: RefCell::default(),
        })
    }
}

/// What the last layout decided.
#[derive(Default)]
struct Fitted {
    /// The children placed, in the order of the row, More last.
    placed: Vec<usize>,
    /// Which of them the keyboard can reach: a command that cannot run
    /// is no stop.
    reachable: Vec<bool>,
}

struct BarWidget {
    kind: BarKind,
    translations: Rc<Translations>,
    session: Rc<Session>,
    fitted: Fitted,
    size: Size,
    /// Where the context menu was asked, from the bar's corner.
    at: Rect,
    /// Whether the entries kept were found not to fit already.
    warned: bool,
    /// The content of the surface shown, and the version it has.
    surface: RefCell<Option<(u64, Rc<crate::element::Node>)>>,
}

impl BarWidget {
    /// The children the bar shows, in order: the person's layout when
    /// there is one, else what the app gave. A layout changed since the
    /// view was built is followed here until the view that follows it
    /// comes.
    fn present(&self) -> Vec<usize> {
        let defaults = &self.kind.defaults;
        let layout = self.kind.name.as_deref().map(|name| customize::keys(name, defaults));
        places_of(&self.kind.known, layout.as_ref().unwrap_or(&self.kind.defaults))
    }

    /// The dialog's rows: each entry with the label it reads as.
    fn rows(&self) -> Vec<Row> {
        self.kind
            .in_app_order
            .iter()
            .filter(|entry| !entry.shows.end && !matches!(entry.spec, Spec::Separator))
            .map(|entry| Row {
                key: entry.key.clone(),
                label: entry.spec.label(&self.translations),
            })
            .collect()
    }

    /// Opens the context menu at `point`.
    fn open_menu(&mut self, point: Point) {
        self.at = Rect::new(point, Size::default());
        self.session.open(Mode::Menu);
    }

    /// The surface's content, built again when its version moved.
    fn content(&self, version: u64) -> Option<Rc<crate::element::Node>> {
        let mut held = self.surface.borrow_mut();
        if let Some((was, node)) = held.as_ref()
            && *was == version
        {
            return Some(Rc::clone(node));
        }
        let name = self.kind.name.clone()?;
        let node = match self.session.mode.get() {
            Mode::Closed => return None,
            Mode::Menu => customize::menu_content(&self.session),
            Mode::Dialog => {
                let defaults = Rc::clone(&self.kind.defaults);
                let shown: Vec<String> = self
                    .present()
                    .into_iter()
                    .filter(|at| !matches!(self.kind.known[*at].spec, Spec::Separator))
                    .map(|at| self.kind.known[at].key.clone())
                    .collect();
                customize::dialog_content(&name, &self.session, &self.rows(), &shown, &defaults)
            }
        };
        *held = Some((version, Rc::clone(&node)));
        Some(node)
    }
}

/// The widths of `order`'s entries and the gaps between them.
fn row_width(widths: &[f64], order: &[usize]) -> f64 {
    let sum: f64 = order.iter().map(|at| widths[*at]).sum();
    sum + GAP * order.len().saturating_sub(1) as f64
}

impl BarWidget {
    /// Decides which entries of `present` stay, in the room `inner` wide:
    /// the entries leave from the end, those kept after all the others,
    /// until the rest and the More button fit. Returns the ones that stay
    /// and the ones that left, each in order.
    fn fit(
        &mut self,
        widths: &[f64],
        more: f64,
        present: &[usize],
        inner: f64,
    ) -> (Vec<usize>, Vec<usize>) {
        let mut stay = present.to_vec();
        if row_width(widths, &stay) > inner {
            let is_kept = |at: &usize| self.kind.known[*at].shows.keep;
            while !stay.is_empty() && row_width(widths, &stay) + GAP + more > inner {
                let last = stay.iter().rposition(|at| !is_kept(at));
                let leaving = self.choices_to(&stay, last.unwrap_or(stay.len() - 1));
                stay.drain(leaving);
            }
        }
        let left = present.iter().copied().filter(|at| !stay.contains(at)).collect();
        self.warn_if_kept_overflow(widths, more, present);
        (stay, left)
    }

    /// The places in `row` of the choices of one that end with the entry at
    /// `place`, or of that entry alone where it is none: they leave together,
    /// since a choice without the others beside it says nothing. Those that
    /// are kept stay without the ones that are not.
    fn choices_to(&self, row: &[usize], place: usize) -> Range<usize> {
        let choice = |at: usize| match &self.kind.known[at] {
            Known { spec: Spec::Command { act, check: Check::Radio(_), .. }, shows, .. } => {
                Some((act.command.id(), shows.keep))
            }
            _ => None,
        };
        let of = choice(row[place]);
        let others = row[..place].iter().rev().take_while(|at| of.is_some() && choice(**at) == of);
        place - others.count()..place + 1
    }

    /// Places the child `at`, `across` from the bar's start in a row `height`
    /// high, and gives its width.
    fn put(&mut self, cx: &mut LayoutCx<'_>, at: usize, across: f64, height: f64) -> f64 {
        let size = cx.measure(at, Constraints::loose(Size::new(f64::INFINITY, height)));
        cx.place(at, Point::new(across, DOWN + (height - size.height) / 2.0), size);
        self.fitted.placed.push(at);
        // The child after the entries is More, which is a menu as others
        // are.
        let reachable = match self.kind.known.get(at).map(|entry| &entry.spec) {
            Some(Spec::Command { act, .. }) => Shown::of(cx.env(), act).available,
            Some(Spec::Separator) => false,
            _ => true,
        };
        self.fitted.reachable.push(reachable);
        size.width
    }

    /// Warns in the log, once, when the entries kept and the More button
    /// do not fit the narrowest window. Whether they fit depends on the
    /// person's language and text size, so it is no bug of the app's.
    fn warn_if_kept_overflow(&mut self, widths: &[f64], more: f64, present: &[usize]) {
        if self.warned {
            return;
        }
        let kept: Vec<usize> =
            present.iter().copied().filter(|at| self.kind.known[*at].shows.keep).collect();
        let others = present.len() > kept.len();
        let needed = row_width(widths, &kept) + if others { GAP + more } else { 0.0 };
        if needed > NARROWEST - 2.0 * PADDING {
            self.warned = true;
            log::info(format_args!(
                "the entries of a command bar marked `.keep_visible()` need {needed:.0} logical \
                 pixels, more than the {:.0} the narrowest window leaves: keep fewer entries \
                 visible, or give them shorter labels",
                NARROWEST - 2.0 * PADDING
            ));
        }
    }
}

impl AnyWidget for BarWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<BarKind>() else { return };
        self.kind = kind.clone();
        self.translations = Rc::clone(&cx.env.translations);
        // The open dialog lists the new view's entries, in its words.
        if self.session.mode.get() == Mode::Dialog {
            self.session.changes.set(self.session.changes.get() + 1);
        }
        cx.relayout();
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let count = self.kind.known.len();
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let loose = Constraints::loose(Size::new(f64::INFINITY, height));
        let widths: Vec<f64> = (0..=count).map(|at| cx.measure(at, loose).width).collect();
        let more = widths[count];
        let known = Rc::clone(&self.kind.known);
        let is_at_end = |at: &usize| known[*at].shows.end;
        let mut present = self.present();
        present.extend((0..count).filter(is_at_end));
        let wide = if room.max.width.is_finite() { room.max.width } else { f64::INFINITY };
        let (stay, mut left) = self.fit(&widths, more, &present, wide - 2.0 * PADDING);
        let (at_end, mut stay): (Vec<usize>, Vec<usize>) = stay.into_iter().partition(is_at_end);
        // A line with nothing on one side of it separates nothing.
        let is_line = |at: &usize| matches!(self.kind.known[*at].spec, Spec::Separator);
        while stay.last().is_some_and(is_line) {
            left.insert(0, stay.pop().unwrap_or_default());
        }
        while left.first().is_some_and(is_line) {
            left.remove(0);
        }
        *self.kind.overflow.left.borrow_mut() =
            left.iter().map(|at| self.kind.known[*at].spec.clone()).collect();
        if !left.is_empty() {
            stay.push(count);
        }
        self.fitted.placed.clear();
        self.fitted.reachable.clear();
        let mut across = PADDING;
        for at in stay {
            across += self.put(cx, at, across, height) + GAP;
        }
        if wide.is_finite() && !at_end.is_empty() {
            across = across.max(wide - PADDING - row_width(&widths, &at_end));
        }
        for at in at_end {
            across += self.put(cx, at, across, height) + GAP;
        }
        let bar = Size::new(
            if wide.is_finite() && !self.kind.inline { wide } else { across - GAP + PADDING },
            height + 2.0 * DOWN,
        );
        self.size = room.fit(bar);
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if !self.kind.inline {
            paint_ground(cx, painter);
        }
        for at in &self.fitted.placed {
            cx.paint_child(*at, painter);
        }
    }

    fn focus(&self) -> Focus {
        Focus::Group
    }

    fn opens_menu(&self) -> bool {
        self.kind.name.is_some()
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let version = self.session.version();
        let kind = match self.session.mode.get() {
            Mode::Closed => return None,
            Mode::Menu => SurfaceKind::Popup {
                anchor: Some(self.at),
                anchor_edge: Edge::TopLeft,
                gravity: Edge::BottomRight,
                offset: (0.0, 0.0),
                grab: true,
                pointer: true,
            },
            Mode::Dialog => SurfaceKind::Dialog { modal: true, step: 0 },
        };
        Some(Surface { content: self.content(version)?, version, kind })
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if let Event::Popup(PopupEvent::Dismiss) = event {
            self.session.mode.set(Mode::Closed);
            cx.relayout();
            return Handled::Yes;
        }
        if self.kind.name.is_some()
            && let Some(point) = self.menu_asked(cx, event)
        {
            self.open_menu(point);
            cx.relayout();
            return Handled::Yes;
        }
        let Event::Key(key) = event else { return Handled::No };
        let held = key.modifiers();
        if key.phase() != KeyPhase::Down || held.control || held.alt || held.logo || held.shift {
            return Handled::No;
        }
        let Some(from) = cx.via_child() else { return Handled::No };
        let Some(at) = self.fitted.placed.iter().position(|placed| *placed == from) else {
            return Handled::No;
        };
        let toward_end =
            if cx.direction() == Direction::RightToLeft { Named::Left } else { Named::Right };
        let reachable = |place: &usize| self.fitted.reachable[*place];
        let to = match key.key() {
            Key::Named(Named::Home) => (0..self.fitted.placed.len()).find(reachable),
            Key::Named(Named::End) => (0..self.fitted.placed.len()).rev().find(reachable),
            Key::Named(name) if *name == toward_end => {
                (at + 1..self.fitted.placed.len()).find(reachable)
            }
            Key::Named(Named::Left | Named::Right) => (0..at).rev().find(reachable),
            // The bar is one row, which Left and Right move along: Up and
            // Down move nowhere in it.
            Key::Named(Named::Up | Named::Down) => return Handled::Yes,
            _ => return Handled::No,
        };
        let Some(to) = to else { return Handled::Yes };
        cx.focus_child(self.fitted.placed[to]);
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Toolbar);
        if self.kind.name.is_some() {
            node.add_action(Action::ShowMenu);
        }
    }
}

impl BarWidget {
    /// Where the context menu is asked by `event`, if it is: a press of
    /// the secondary button, the menu key, Shift+F10, or the screen
    /// reader's action.
    fn menu_asked(&self, cx: &EventCx<'_>, event: &Event) -> Option<Point> {
        let keyed = || {
            let place = cx.target().unwrap_or_else(|| Rect::new(Point::default(), self.size));
            let x =
                if cx.direction() == Direction::RightToLeft { place.right() } else { place.left() };
            Point::new(x, place.bottom())
        };
        match event {
            Event::Pointer(pointer)
                if pointer.phase() == PointerPhase::Down
                    && pointer.button() == Some(PointerButton::Secondary) =>
            {
                Some(pointer.position())
            }
            Event::Key(key) if key.phase() == KeyPhase::Down => {
                let held = key.modifiers();
                let menu_key = matches!(key.key(), Key::Named(Named::ContextMenu));
                let shifted = matches!(key.key(), Key::Named(Named::F(10)))
                    && held.shift
                    && !(held.control || held.alt || held.logo || held.alt_graph);
                (menu_key || shifted).then(keyed)
            }
            Event::Action(Action::ShowMenu) => Some(keyed()),
            _ => None,
        }
    }
}

/// Paints what the entries lie on.
fn paint_ground(cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
    let bounds = cx.bounds();
    if cx.high_contrast() {
        painter.fill(&bounds, cx.color(Token::Area));
    } else {
        let (top, bottom) = (cx.color_named("command-bar.1"), cx.color_named("command-bar.2"));
        painter.fill(&bounds, two_stops(&bounds, top, bottom));
    }
    let line =
        Rect::new(Point::new(bounds.left(), bounds.bottom() - 1.0), Size::new(bounds.width(), 1.0));
    painter.fill(&line, cx.color_named("command-bar.border"));
}

/// One command of the bar, drawn flat. Its keys, and why it can't run, are
/// in its tip (`host::tips`) and on its node.
#[derive(Clone)]
pub(crate) struct ItemKind {
    act: Act,
    /// The label the entry has in place of its command's.
    label: Option<Text>,
    /// The keys it has in place of its command's.
    keys: Option<Beside>,
    check: Check,
    /// Its icon stands for its label.
    bare: bool,
}

impl ItemKind {
    /// What its tip is about.
    pub(crate) fn placed(&self) -> Placed<'_> {
        Placed { act: &self.act, label: self.label.as_ref(), keys: self.keys.as_ref() }
    }
}

impl ElementKind for ItemKind {
    fn name(&self) -> &'static str {
        if self.bare { "command_bar_icon" } else { "command_bar_item" }
    }

    fn command(&self) -> Option<&Act> {
        self.standard().is_none().then_some(&self.act)
    }

    fn standard(&self) -> Option<Standard> {
        let command: &dyn Any = self.act.command.as_any();
        command.downcast_ref().copied()
    }

    fn shows_label(&self) -> bool {
        !self.bare
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ItemWidget::new(self.clone(), cx.env))
    }
}

struct ItemWidget {
    kind: ItemKind,
    words: String,
    shortcut: Option<String>,
    tooltip: Option<String>,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
    /// The command's icon, if the set has it.
    icon: Option<&'static str>,
    /// How large the icon is drawn.
    icon_side: f64,
}

impl ItemWidget {
    fn new(kind: ItemKind, env: &Env) -> ItemWidget {
        let mut widget = ItemWidget {
            kind,
            words: String::new(),
            shortcut: None,
            tooltip: None,
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
            icon: None,
            icon_side: 0.0,
        };
        widget.read(env);
        widget
    }

    fn read(&mut self, env: &Env) {
        let command = &*self.kind.act.command;
        self.words = match &self.kind.label {
            Some(label) => env.text(label),
            None => env.label(command),
        };
        self.shortcut = match &self.kind.keys {
            Some(keys) => keys.spoken(env),
            None => env.spoken_shortcut(command),
        };
        self.tooltip = env.command_attribute(command, "tooltip");
        self.shown = Shown::of(env, &self.kind.act);
        // Beside its label only an icon of its own shows. One that stands for
        // the label may be that of the standard command it handles.
        let attributes = command.attributes();
        let icon = if self.kind.bare { attributes.menu_icon() } else { attributes.icon };
        self.icon = icon.filter(|name| env.icons.get(name).is_some());
    }

    fn checked(&self) -> bool {
        matches!(self.kind.check, Check::Mark(true) | Check::Radio(true))
    }
}

impl AnyWidget for ItemWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ItemKind>() else { return };
        let (words, available, reason, checked) =
            (self.words.clone(), self.shown.available, self.shown.reason.clone(), self.checked());
        let acted = !same_act(&kind.act, &self.kind.act);
        let (icon, bare) = (self.icon, self.kind.bare);
        let shortcut = self.shortcut.clone();
        self.kind = kind.clone();
        self.read(cx.env);
        if words != self.words || icon != self.icon || bare != self.kind.bare {
            cx.relayout();
            cx.accessibility_changed();
        } else if available != self.shown.available || checked != self.checked() {
            cx.repaint();
            cx.accessibility_changed();
        } else if acted || reason != self.shown.reason || shortcut != self.shortcut {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = room.max.height.min(control_height(cx.inherited.tokens, cx.control_size()));
        self.icon_side = cx.icon_size();
        if self.kind.bare && self.icon.is_some() {
            self.text = None;
            return room.fit(Size::new(self.icon_side + 2.0 * ACROSS, height));
        }
        let icon = self.icon.map_or(0.0, |_| self.icon_side + BEFORE_LABEL);
        let available =
            room.max.width.is_finite().then(|| (room.max.width - 2.0 * ACROSS - icon).max(0.0));
        let laid = cx.line(&self.words, &TextStyle::body(), available);
        let width = laid.size().width + icon + 2.0 * ACROSS;
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| {
            let held = self.touch.pressed && self.touch.hovered;
            let state = LookState {
                hovered: self.touch.hovered && self.shown.available,
                selected: (held || self.checked()) && self.shown.available,
                ..LookState::default()
            };
            cx.item(painter, state, bounds);
            let direction = cx.direction();
            let mut start = ACROSS;
            if let Some(icon) = self.icon {
                paint_icon(cx, painter, icon, at_start(bounds, direction, start, self.icon_side));
                start += self.icon_side + BEFORE_LABEL;
            }
            let Some(laid) = &self.text else { return };
            let x = from_start(bounds, direction, start, laid.size().width);
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            let ink =
                if self.shown.available { cx.item_ink(state) } else { cx.color(Token::Muted) };
            laid.paint(painter, Point::new(x, top), ink, Antialias::Gray);
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn passes_focus_on(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated && self.shown.available {
            match self.kind.standard() {
                Some(standard) => cx.standard(standard),
                None => cx.send(self.kind.act.clone()),
            }
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let toggles = matches!(self.kind.check, Check::Mark(_) | Check::Radio(_));
        node.set_role(if toggles { Role::ToggleButton } else { Role::Button });
        node.set_name(
            self.kind.label.clone().unwrap_or_else(|| label_message(&*self.kind.act.command)),
        );
        if self.checked() {
            node.set_state(State::Checked);
        }
        if let Some(keys) = &self.shortcut {
            node.set_shortcut(keys.clone());
        }
        if let Some(tooltip) = &self.tooltip {
            node.add_to_description([Text::data(tooltip)]);
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// The line between groups of entries.
#[derive(Clone, Copy)]
struct DividerKind;

impl ElementKind for DividerKind {
    fn name(&self) -> &'static str {
        "command_bar_divider"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(DividerWidget)
    }
}

struct DividerWidget;

impl AnyWidget for DividerWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        room.fit(Size::new(1.0, (height - 8.0).max(1.0)))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        painter.fill(&cx.bounds(), cx.color(Token::Border));
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

#[cfg(test)]
mod tests {
    use super::super::command_tests::{Order, Shelve};
    use super::{Entry, IntoBarEntries, Spec, keys_of};
    use crate::Text;
    use crate::controls::menu::radio_items;

    #[test]
    fn the_key_of_a_radio_item_stays_when_the_words_of_its_label_change() {
        let keys = |words: &'static str| {
            let entries: Entry<Shelve> = radio_items(Order::Title, |order| Shelve::Sort(order, 0));
            let mut specs: Vec<Spec> =
                entries.into_bar_entries().0.into_iter().map(|slot| slot.spec).collect();
            for (at, spec) in specs.iter_mut().enumerate() {
                if let Spec::Command { label, .. } = spec {
                    let id = format!("order-{at}");
                    *label = Some(Text::message_in(id, words).arg("words", words));
                }
            }
            keys_of(&specs)
        };
        assert_eq!(keys("By title"), ["shelf.sort order-0", "shelf.sort order-1"]);
        assert_eq!(keys("Sorted by title"), keys("By title"));
    }
}
