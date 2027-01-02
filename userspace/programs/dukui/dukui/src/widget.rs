// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Widgets: the half of a control or a layout that DukUI keeps alive
//! between views (section 22.3 of the design).
//!
//! A view's element is a plain description; the first time it shows, its
//! kind builds an `AnyWidget`, which then lives in the window tree's
//! `Retained` node and takes each later view's element in `update`. The
//! window tree lays widgets out ([`LayoutCx`]), paints them ([`PaintCx`]),
//! sends them events ([`EventCx`]) and asks them for their accessibility
//! nodes ([`AccessCx`]). The element's modifiers (padding, lengths,
//! transforms, clips, borders) are the window tree's, so a widget sees
//! only the room and the place its content has.
//!
//! A focused text control also tells the window host what the input
//! method needs (`text_input`) and which edit commands it takes
//! (`standards`), which the host offers before any other.
//!
//! An app's own widget implements [`Widget`] (`custom`), which the window
//! keeps through an adapter onto the crate's own trait; [`value_command`]
//! keeps the command a value widget sends. That trait, its contexts and
//! `value_command` are public with the `unstable-widget-api` feature,
//! which system apps enable until the SDK preview in Phase 24. What a
//! canvas names is public either way (sections 22.1 and 22.2): the events
//! its functions take, the standard looks ([`Look`], [`LookState`]) and
//! the direction a region reads in; so are the room a parent gives
//! ([`Constraints`]), the lengths an element asks for ([`Length`]) and the
//! text input's types, which layouts of an app's own and fields name.

pub(crate) mod clicks;
mod constraints;
mod custom;
mod cx;
mod event;
#[cfg(test)]
pub(crate) mod probe;
mod text_input;
mod value;

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

pub use constraints::{Constraints, Length};
#[cfg(feature = "unstable-widget-api")]
pub use custom::Widget;
#[cfg(feature = "unstable-widget-api")]
pub use cx::{AccessCx, BuildCx, EventCx, LayoutCx, PaintCx, TextLayout, UpdateCx};
#[cfg(not(feature = "unstable-widget-api"))]
pub(crate) use cx::{AccessCx, BuildCx, EventCx, LayoutCx, PaintCx, TextLayout, UpdateCx};
pub(crate) use cx::{Dirty, DraftEnd, Effect};
pub(crate) use event::key::label::{hold as hold_key_prints, prints as key_prints};
// Without the feature the crate's own golden images of the rating example
// still name the trait, as `dukui::widget`'s.
#[cfg(not(feature = "unstable-widget-api"))]
#[cfg_attr(
    not(test),
    expect(unused_imports, reason = "the rating example's golden images name it")
)]
pub(crate) use custom::Widget;
pub use dukui_platform::{Edge, Key, Modifiers, Named};
pub(crate) use event::notch;
pub use event::{
    Composition, Event, KeyCode, KeyEvent, KeyPhase, KeySet, PadControl, PadEvent, PenGesture,
    PointerButton, PointerButtons, PointerEvent, PointerId, PointerKind, PointerPhase,
    PointerSample, PopupEvent, ScrollDelta, ScrollPhase, Tilt, Tool,
};
#[cfg(test)]
pub(crate) use event::{pointer, wheel};
pub use text_input::{Capitalize, Content, SubmitLabel};
pub(crate) use text_input::{TextInputState, caret_points};
#[cfg(not(feature = "unstable-widget-api"))]
pub(crate) use value::{Probe, value_command};
#[cfg(feature = "unstable-widget-api")]
pub use value::{Probe, value_command};

pub use crate::controls::look::{Look, LookState};
#[cfg(feature = "unstable-widget-api")]
pub use crate::i18n::direction_of;
pub use crate::window_tree::env::Direction;

use crate::CommandState;
use crate::access;
use crate::controls::menu;
use crate::controls::{AboutAsk, Offered, SuggestionsAsk, TokenLook};
use crate::element::{Act, ElementKind, Node};
use crate::game::link::Link;
use crate::keep::Kept;
use crate::key::ElementKey;
use crate::layout::{Rect, Size};
use crate::render::Painter;
use crate::standard::Standard;
pub(crate) use crate::window_tree::focus::Focus;

/// Whether a widget handled an event. One that did not passes it to its
/// parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handled {
    /// It did; nothing else gets the event.
    Yes,
    /// It did not.
    No,
}

/// A motion a widget runs over and over: a property of the part of the
/// widget that moves, from `from` to `to` in `period`, then again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Loop {
    /// The part that moves, in the window.
    pub(crate) part: Rect,
    /// What moves: its offset across, or its turn.
    pub(crate) property: dukui_render::layer::Property,
    /// The value at the start of a round.
    pub(crate) from: f64,
    /// The value at its end.
    pub(crate) to: f64,
    /// How long a round takes.
    pub(crate) period: std::time::Duration,
    /// Whether it runs while the person reduces motion: a busy bar's sweep
    /// shows that work is going on and does, while a placeholder's pulse
    /// only decorates the wait and holds still on its first frame.
    pub(crate) while_reduced: bool,
}

/// What a widget shows on a surface of its own while it is open: a menu,
/// a popover, a tooltip or a dialog. The window lays `content` out in its
/// own tree, so the content's state, focus and commands stay the
/// window's, opens a platform surface its size, and draws the content
/// there. The widget is sent [`Event::Popup`]`(`[`PopupEvent::Dismiss`]`)`
/// when the surface is to close: a press outside it, Escape, the window
/// server's dismissal, or a dialog's close; it closes the surface by no
/// longer answering one.
#[derive(Clone)]
pub(crate) struct Surface {
    /// What the surface shows.
    pub(crate) content: Rc<Node>,
    /// Differs from the last answer's whenever `content` or `kind` does,
    /// so the window lays the surface out again only when it must.
    pub(crate) version: u64,
    /// What kind of surface it is.
    pub(crate) kind: SurfaceKind,
}

/// What kind of surface a widget shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SurfaceKind {
    /// A popup placed against the widget, or against the rectangle
    /// `anchor` of it, in logical pixels from its corner: the point a
    /// context menu was asked for. It hangs from the anchor's
    /// `anchor_edge` toward its `gravity`, moved by `offset`, and the
    /// window server flips and slides it to keep it on the screen.
    Popup {
        /// The rectangle it is placed against, from the widget's corner;
        /// none for the whole widget.
        anchor: Option<Rect>,
        /// The point of the anchor it hangs from.
        anchor_edge: Edge,
        /// The way it lies from that point.
        gravity: Edge,
        /// How far it is moved from there, in logical pixels.
        offset: (f64, f64),
        /// Whether it takes the keyboard and pointer until it is
        /// dismissed, as a menu does; one that does not never has the
        /// keyboard.
        grab: bool,
        /// Whether one that does not grab takes the pointer while it is
        /// over it, as a hover card the person moves into does; one that
        /// does not, a tooltip, lets the pointer through to the window
        /// under it. One that grabs takes the pointer whatever this says.
        pointer: bool,
    },
    /// A window of its own that belongs to the window, sized to its
    /// content: the window server keeps it above the window, and keeps
    /// the person from the window while it is open when it is `modal`.
    Dialog {
        /// Whether the window takes no input while it is open.
        modal: bool,
        /// What it is at. With another step it takes the focus as one that
        /// opens does.
        step: u64,
    },
}

/// A place in a widget that is to show, for what is around the widget to
/// scroll to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InSight {
    /// Where it is in the widget.
    pub(crate) area: Rect,
    /// Whether what follows it is to show too, with it at the top.
    pub(crate) to_top: bool,
}

/// The widget half of a control or a layout, as the window tree keeps it:
/// DukUI's own, and an app's [`Widget`] through its adapter.
pub(crate) trait AnyWidget: Any {
    /// Takes a later view's element, and says through `cx` what must be
    /// laid out, painted or described again.
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>);

    /// Chooses its size within `room`, and places its children through
    /// `cx`. A size larger than the room is the smallest the widget can
    /// take; the window tree cuts it to the room and clips the widget.
    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size;

    /// Where its first line of text sits, from its top, for
    /// `Align::Baseline`.
    fn baseline(&self) -> Option<f64> {
        None
    }

    /// What it keeps that the inspector shows of it, each with its name:
    /// how far it is scrolled, where its cursor is.
    fn inspect(&self) -> Vec<(&'static str, String)> {
        Vec::new()
    }

    /// Draws itself in `cx.bounds()`, and its children with
    /// `cx.paint_children`.
    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>);

    /// How it takes the keyboard's focus (section 16.1): a control that
    /// can act now is a stop, and one that cannot is skipped.
    fn focus(&self) -> Focus {
        Focus::None
    }

    /// Whether it takes the keyboard for the controls in it alone, as a job
    /// of a `job_list` does: a finger's touch beside one of them is theirs.
    fn leaves_touches(&self) -> bool {
        false
    }

    /// Whether it is a stop only where nothing within it is one, as a pager
    /// of pictures: with controls on its page the keyboard is in them, and
    /// the keys they leave come up to it.
    fn yields_focus(&self) -> bool {
        false
    }

    /// Whether it takes the focus that it is given by name also while it is
    /// no stop, as a list does whose rows are still to come: the keyboard is
    /// in them once they are there.
    fn awaits_focus(&self) -> bool {
        false
    }

    /// Whether it is a region of the window that F6 moves the focus to
    /// and from, as the bar at the window's foot is (section 11.5): the
    /// focus lands on its first stop. A split's panes are regions too.
    fn region(&self) -> bool {
        false
    }

    /// For the content of a column browser: how many of its first children
    /// are columns, which Left and Right move the focus between.
    fn columns(&self) -> Option<usize> {
        None
    }

    /// The child that the focus goes to first where it is asked for the
    /// whole of it, as by `cx.focus`: a table's rows, which its headers
    /// come before.
    fn entry(&self) -> Option<usize> {
        None
    }

    /// Whether a press on it leaves the keyboard to the widget it is part
    /// of, the nearest around it with an [`entry`](AnyWidget::entry): a
    /// table's header, since the keys typed after a sort are for the rows.
    /// With none around it the keyboard stays where it was, as after a press
    /// in a command bar, whose commands are for what the person works in.
    /// Tab still reaches it.
    fn passes_focus_on(&self) -> bool {
        false
    }

    /// Whether it keeps which widget under it had the focus last, as a
    /// group does of its items: a column of a column browser.
    fn remembers_focus(&self) -> bool {
        false
    }

    /// Whether it is the chosen one of the items of its group, which the
    /// group lands the focus on (section 16.1): the checked radio button.
    fn selected(&self) -> bool {
        false
    }

    /// Whether it lies over what stands before it in its parent, which waits
    /// while it shows: no key and no Escape goes to anything in that, the
    /// screen reader doesn't read it, and the focus goes into the cover as it
    /// comes.
    fn covers(&self) -> bool {
        false
    }

    /// The command that closing the window sends in its place, which asks
    /// first: that of a flow with something to lose. A widget that answers
    /// wants the window.
    #[doc(hidden)]
    fn close_guard(&self) -> Option<crate::element::Act> {
        None
    }

    /// Whether the window is to ask it after each layout: whether its kind
    /// has a `surface`, a `menu_ask`, a `suggestions_ask`, an `about_ask` or
    /// a `due` of its own. The window finds those that do once a view.
    fn wants_window(&self) -> bool {
        false
    }

    /// The surface of its own it shows while it is open.
    fn surface(&self) -> Option<Surface> {
        None
    }

    /// Whether what it holds is drawn on a surface of its own and nothing
    /// of it in the window, so that it covers nothing there.
    fn apart(&self) -> bool {
        false
    }

    /// Handles `event`, sending commands through `cx`.
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled;

    /// Whether it may have a command for its size, `sized`. The window finds
    /// those that do once a view.
    fn tells_size(&self) -> bool {
        false
    }

    /// The command it sends for `size`, which the last layout gave it, at
    /// `scale` device pixels to a logical pixel: none when it was asked
    /// about both before. The window host asks one that `tells_size` after
    /// each layout.
    fn sized(&mut self, _size: Size, _scale: f64) -> Option<Act> {
        None
    }

    /// Whether it takes `key` before the focused widget within it does.
    fn wants_first(&self, _key: &KeyEvent) -> bool {
        false
    }

    /// Whether it waits for a key now and, while it has the focus, takes
    /// every key before any shortcut, menu or surface of the window's does,
    /// and with them those the window server has for itself. It is sent the
    /// keys alone, and nothing around it is.
    fn holds_keys(&self) -> bool {
        false
    }

    /// Whether it is a game's view, which hears of the keyboard as the
    /// window has it: none while a dialog, a menu or another app does.
    fn plays(&self) -> bool {
        false
    }

    /// Whether Tab is its own key, as an editor of code's, which F6 leads out
    /// of as Tab leads out of others.
    fn keeps_tab(&self) -> bool {
        false
    }

    /// Whether it wants the pointer held still while it has the focus, as a
    /// game's view may.
    fn locks_pointer(&self) -> bool {
        false
    }

    /// Whether it takes `key` while it has the focus before any shortcut,
    /// menu or surface of the window's does, as a game's view does. What the
    /// window server has for itself stays its own.
    fn captures(&self, _key: &dukui_platform::KeyEvent) -> bool {
        false
    }

    /// Tab brings it the focus, or with `backward` Shift and Tab: for a
    /// widget with stops of its own that no element is, as a web page has.
    fn tab_comes(&mut self, _backward: bool) {}

    /// What a game's view and its loop share.
    fn game(&self) -> Option<&Arc<Link>> {
        None
    }

    /// Whether it hears the pointer over it and the keyboard in it also
    /// where a widget within it takes the event
    /// (`dukui::widget::Widget::overhears`).
    fn overhears(&self) -> bool {
        false
    }

    /// The motions it runs over and over on the render thread, without
    /// the UI thread's help: a busy bar's sweep, a ring's turn, a
    /// placeholder's pulse. Each is drawn at its start in `paint`, which is
    /// what shows while the person reduces motion and the loop is not
    /// [`Loop::while_reduced`]. The window tree gathers them, and nothing
    /// moves them yet: each needs a layer of its own, which the window's
    /// one scene does not make (docs/deferred.md).
    fn loops(&self, _bounds: Rect) -> Vec<Loop> {
        Vec::new()
    }

    /// For a widget that is one stop of the keyboard with a part of its
    /// own the keyboard is on, as a list's row: the children, from the
    /// widget's own down, that part is, which the screen reader's focus
    /// goes to. A grid's part is a cell of a row.
    fn focused_path(&self) -> Vec<usize> {
        Vec::new()
    }

    /// Where the part `key` that it wrote into its node
    /// (`access::Node::add_part`) is, from its content's corner, for the
    /// menu that the reader asks for there; with `None`, the part that the
    /// keyboard is on, at which a menu asked by key opens.
    fn part_place(&self, _key: Option<u64>) -> Option<Rect> {
        None
    }

    /// Whether its child `child` shows at `at`, from the widget's own
    /// corner, for a widget whose children lie over one another or go on
    /// past where it draws them: a point finds nothing in a child that does
    /// not show there.
    fn shows_at(&self, _child: usize, _at: crate::layout::Point) -> bool {
        true
    }

    /// The path, from its children down, of a widget inside it whose place
    /// it needs to handle `event`, which [`EventCx::sought`] then gives: a
    /// list's row's name, past which a press may draw a frame.
    fn seeks(&self, _event: &Event) -> Option<Vec<usize>> {
        None
    }

    /// The path, from its children down, of what holds the part that
    /// `event` may have open or close, which [`EventCx::row_fold`] then
    /// says of: a list's row. `below` is the path of the widget inside it
    /// that the event comes up from.
    fn seeks_fold(&self, _event: &Event, _below: &[usize]) -> Option<Vec<usize>> {
        None
    }

    /// For a part that opens and closes what the list's row it is in stands
    /// for: whether that is open. The focus is on the row, so what the keys
    /// and the reader ask of the row reaches the part, as the actions
    /// [`Expand`](access::Action::Expand) and
    /// [`Collapse`](access::Action::Collapse).
    fn folds_row(&self) -> Option<bool> {
        None
    }

    /// For a widget whose children the reader reads in groups, as a list's
    /// rows are by section: the children of each group, by index, which
    /// are next to each other. The first child of a group is its header,
    /// and its text names the group; a run of children with no header
    /// before it is not in a group.
    fn access_groups(&self) -> Vec<Range<usize>> {
        Vec::new()
    }

    /// For a widget that scrolls: scrolls so `area`, in the widget's own
    /// place, shows, moving as little as it takes, as the focus and the
    /// screen reader ask. Returns whether it moved.
    fn reveal(&mut self, _area: Rect) -> bool {
        false
    }

    /// What it keeps for the window's next run, once its element is named
    /// with `.id(..)` (section 21.2): how far it is scrolled, a text
    /// control's selection, a table's columns.
    fn kept(&self) -> Option<Kept> {
        None
    }

    /// Takes back what it kept in the last run, as its element first
    /// shows, before its first layout. What it cannot follow now, such as
    /// a place past the end of a content that is still being read, it
    /// keeps to follow later, and answers in [`AnyWidget::kept`] until
    /// then.
    fn take_kept(&mut self, _kept: &Kept) {}

    /// Whether the view says how it is when it opens, such as a field whose
    /// text is all selected. Then it takes back what it kept only in the
    /// window's first view, where it was still open as the last run ended,
    /// and one that the person opens later is as the view says.
    fn opens_anew(&self) -> bool {
        false
    }

    /// Writes its node of the accessibility tree. A node left without a
    /// role is not read by itself: the reader reads its children.
    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node);

    /// What it tells the input method while it has the focus: a text
    /// control's text around its caret, its selection, what it holds and
    /// where its caret is (section 14.6). The window host hands it to the
    /// platform after each turn that changed it, and tells the platform no
    /// text is wanted while the focused widget answers `None`. A widget
    /// that answers takes typed text as [`Event::Text`] and the input
    /// method's as [`Event::Commit`], [`Event::Compose`] and
    /// [`Event::DeleteAround`], and the emoji picker opens beside its
    /// caret.
    fn text_input(&self) -> Option<TextInputState> {
        None
    }

    /// The edit commands it handles while it has the focus, each with
    /// whether it can run now: a text control's Cut, Copy, Paste, Paste as
    /// Text, Select All, Delete and Emoji & Symbols. A key, a menu or the
    /// palette that reaches one sends it `Event::Standard`, before any
    /// command of the app's, as these are the nearest offers there are.
    fn standards(&self) -> Vec<(Standard, CommandState)> {
        Vec::new()
    }

    /// Whether the edits of its text go to the app, which may keep them
    /// among the window's undo steps. The Undo and the Redo that it handles
    /// then give way to the window's where the next step there is one of its
    /// edits, where it has none to walk and the next step is an edit of
    /// another text, and as long as it is not [changed](Self::is_changed).
    fn sends_edits(&self) -> bool {
        false
    }

    /// Whether the person changed its text since the app gave it.
    fn is_changed(&self) -> bool {
        false
    }

    /// What the menu it shows while it is open waits for from the window:
    /// the answer to the standard commands in it, or the entries a
    /// component's method builds (section 20.1). The host asks after each
    /// layout and answers with [`AnyWidget::menu_give`].
    fn menu_ask(&self) -> Option<menu::Ask> {
        None
    }

    /// Whether a press of the secondary button on it opens a context menu,
    /// as a finger held on it then does.
    fn opens_menu(&self) -> bool {
        false
    }

    /// The window's answer to [`AnyWidget::menu_ask`]: the menu's entries
    /// with the standard commands settled.
    fn menu_give(&mut self, _entries: Vec<menu::Spec>) {}

    /// While a drag is over it and its element takes drops: where a drop
    /// at `point`, from its corner, goes, and what is highlighted for it,
    /// as a list says a place between rows or on one (section 16.4).
    /// None is the whole widget, at `Place::End`.
    fn drop_place(&self, _point: crate::layout::Point) -> Option<crate::drag::DropPlace> {
        None
    }

    /// For a widget whose rows are dragged, as a list's: the keys of the
    /// rows a drag of `part`, the path `drag_part` gave for the press or
    /// where its node is by now, takes, with their type hidden as the
    /// list's `Keys` are, which its `.drag` method is given. None drags
    /// the whole element.
    fn drag_keys(&self, _part: &[usize]) -> Option<Rc<dyn Any>> {
        None
    }

    /// For a widget whose rows are dragged: the path, from the widget, of
    /// the node a drag from `point` shows under the pointer, a row's or a
    /// grid's cell's. None shows the whole element.
    fn drag_part(&self, _point: crate::layout::Point) -> Option<Vec<usize>> {
        None
    }

    /// A drag has rested on `item`, which its `drop_place` gave as the one
    /// that a rest opens: opens it, as a tree does a folder's row, or, where
    /// the app was `sent` the command that does, notes it. Returns whether
    /// there is something to close again.
    fn spring_open(&mut self, _item: &ElementKey, _sent: bool) -> bool {
        false
    }

    /// The drag that opened what [`AnyWidget::spring_open`] did is over:
    /// that stays open where something was `dropped` here, and closes
    /// again where the drag left with nothing dropped. Returns whether
    /// what it shows or sends changed.
    fn spring_end(&mut self, _dropped: bool) -> bool {
        false
    }

    /// While rows dragged from it are over it, for a widget whose rows the
    /// person puts in another order: what a drop at `point`, from its
    /// corner, does with those of `keys`, which `drag_keys` gave. None
    /// where they may not go.
    fn reorder_place(
        &self,
        _point: crate::layout::Point,
        _keys: &dyn Any,
    ) -> Option<crate::drag::OwnDrop> {
        None
    }

    /// Its rows of `keys` were dropped at `point`, where
    /// [`AnyWidget::reorder_place`] said they may go. Returns whether they
    /// go anywhere, of which it then tells the app.
    fn reorder_dropped(&mut self, _point: crate::layout::Point, _keys: &dyn Any) -> bool {
        false
    }

    /// How fast, in logical pixels a second, a drag held at `point`, from
    /// its corner, scrolls it: none away from its edges, and at one with
    /// nothing more past it.
    fn drag_scrolls(&self, _point: crate::layout::Point) -> Option<crate::layout::Vector> {
        None
    }

    /// Scrolls by `by` as such a drag does.
    fn drag_scroll(&mut self, _by: crate::layout::Vector) {}

    /// What the list of suggestions it shows waits for from the window: the
    /// component's method that makes them, and the text to call it with
    /// (section 12). The host asks after each layout and answers with
    /// [`AnyWidget::suggestions_give`].
    fn suggestions_ask(&self) -> Option<SuggestionsAsk> {
        None
    }

    /// The window's answer to [`AnyWidget::suggestions_ask`]: the
    /// suggestions the method gave for the text it asked about. Returns
    /// what the screen reader is to say, in order, such as how many there
    /// are when the list opens.
    fn suggestions_give(
        &mut self,
        _offered: Option<Vec<Offered>>,
        _looks: Option<Vec<Option<TokenLook>>>,
    ) -> Vec<crate::text::Text> {
        Vec::new()
    }

    /// What it asks the window about a place in its text, which the
    /// component's method answers. The host asks after each layout and
    /// answers with [`AnyWidget::about_give`].
    fn about_ask(&self) -> Option<AboutAsk> {
        None
    }

    /// The commands it has to send that come of no event of the person's:
    /// where it is scrolled to. The host asks each widget that wants the
    /// window (`wants_window`) as a turn ends, at `now` on the window's
    /// clock.
    fn take_sends(&mut self, _now: Duration) -> Vec<Act> {
        Vec::new()
    }

    /// The place in it that is to show, for what it stands in to scroll to:
    /// what a control that does not scroll itself found or went to. The host
    /// asks each widget that wants the window (`wants_window`) once it is
    /// laid out.
    fn take_in_sight(&mut self) -> Option<InSight> {
        None
    }

    /// What it has to say to the reader that comes of no event of the
    /// person's: what a search found. The host asks as it does for
    /// [`AnyWidget::take_sends`].
    fn take_said(&mut self) -> Vec<crate::Text> {
        Vec::new()
    }

    /// The window's answer to [`AnyWidget::about_ask`]: what the app says of
    /// the place, if anything. Returns what the screen reader is to say.
    fn about_give(&mut self, _about: Option<Rc<Node>>) -> Vec<crate::text::Text> {
        Vec::new()
    }

    /// The hover card of the part of it that the person rests on, and the
    /// part's place in it: the same `Rc` for as long as it is the same card.
    /// `on_card` asks for the one the pointer has gone on to from its part,
    /// which stays until what it is about changes.
    fn part_card(&self, _on_card: bool) -> Option<(Rc<Node>, Rect)> {
        None
    }

    /// When, on the window's clock, it next needs the window to call
    /// [`AnyWidget::tick`]: a surface that goes away on its own.
    fn due(&self) -> Option<Duration> {
        None
    }

    /// The window's clock reached `now`, which is not before
    /// [`AnyWidget::due`]. Returns whether the widget changed what it
    /// shows or says.
    fn tick(&mut self, _now: Duration) -> bool {
        false
    }

    /// Ends what it shows on the way to what the view says, as
    /// `TestApp::settle` ends the motions of elements. Returns whether there
    /// was any.
    #[cfg(feature = "testing")]
    fn settle(&mut self) -> bool {
        false
    }

    /// The command that reaching [`AnyWidget::due`] had it send, once: a
    /// button's that was held long enough.
    fn fired(&mut self) -> Option<Act> {
        None
    }
}
