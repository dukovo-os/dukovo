// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `canvas(draw)`: drawing no widget makes, with the input and the
//! accessibility of a widget (sections 22.1 and 22.2 of the design).
//!
//! `draw` is called with the painter and a [`CanvasCx`] each time the
//! canvas is painted, in logical pixels from the canvas's top-left corner,
//! clipped to its place. The painter is the renderer's, which records
//! colors and glyphs and knows neither the theme nor the fonts, so what
//! needs the window goes through the `CanvasCx`: a token's color in the
//! scheme that shows (`cx.color(Token::Accent)`), text laid out and drawn
//! (`layout_text`, `draw_text`, `text`) and the standard looks.
//!
//! The input becomes commands, never direct changes to state:
//! `.on_pointer(f)`, `.on_key(f)`, `.on_key_up(f)` and `.on_pad(f)` each
//! take a function of the event that answers a command or none, and
//! `.on_gesture(..)` joins the pen's own gestures and a double tap. The
//! functions are closures that own what they read, as the rest of a view's
//! builders take: a method of the component (`Self::chart_pointer`) needs
//! the component at event time, which only a list's rows are given
//! (docs/deferred.md).
//!
//! **Order of routing** (section 16.2). A key goes to a focused canvas
//! that takes keys before any shortcut: `.on_key` answering a command
//! uses the key; answering none leaves it to the shortcuts and the window,
//! as if the canvas were not there, which is this widget handing the event
//! on (`Handled::No`). A pad's event goes to the focused canvas alone. A
//! pointer event goes to the canvas under the pointer; one the canvas
//! answers no command for goes on up, so hover and scrolling keep working
//! around it.
//!
//! **Redrawing.** A canvas paints again whenever its component's view is
//! rebuilt, and `.redraw_when(&key)` limits that to changes of `key`. It
//! paints again anyway when its size changes or the look of the window
//! does. Keeping what it drew as a layer needs element layers
//! (docs/deferred.md).
//!
//! **What it says.** An interactive canvas needs `.describe(text)` or
//! `.accessible(nodes)`, and a debug build says so the first time it shows
//! (`log::bug`, section 22.2). A described canvas is one image node. The
//! nodes of `.accessible` are the canvas's parts (`access::Node::add_part`):
//! each its own node under the canvas's group, with its place, role,
//! value and states, which the screen reader moves between, and a part
//! with a command sends it for the reader's default action. Parts that
//! can move, come or go from one view to the next take a `CanvasNode::key`,
//! so the reader stays on the same one; the others are told apart by their
//! order. A part that a view gives as it was keeps its node, and nothing is
//! made of it again for the reader: a press that opens one tile of a board
//! costs what one tile costs, but for comparing the others.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::time::Duration;

pub use dukui_platform::CursorShape;
use dukui_render::color::Color;
use dukui_render::geometry::Transform;
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_text::TextStyle;
use dukui_tokens::Token;

use super::look::{Look, LookState};
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::log;
use crate::render::Painter;
use crate::style::Scheme;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PadEvent, PaintCx, PenGesture, PointerButton, PointerEvent, PointerPhase, TextLayout,
    UpdateCx,
};
use crate::window_tree::env::Direction;

/// How wide a canvas is when its parent gives it room without end.
const NATURAL: Size = Size::new(240.0, 160.0);

/// The most parts a canvas's `.accessible` keeps, those inside other parts
/// among them.
pub(super) const MOST_NODES: usize = 4096;

/// The bit that sets a given key's number apart from the numbers parts
/// without one take from their order.
const GIVEN_KEY: u64 = 1 << 63;

/// How long after a tap another is a double tap.
pub(super) const DOUBLE_TAP: Duration = Duration::from_millis(400);

/// How far, in logical pixels, the second tap of a double tap may be from
/// the first.
pub(super) const DOUBLE_TAP_REACH: f64 = 8.0;

/// Gives a canvas's drawing function what it reads of the window it draws in.
pub struct CanvasCx<'a, 'b> {
    cx: &'a PaintCx<'b>,
    size: Size,
}

impl CanvasCx<'_, '_> {
    /// The canvas's size in logical pixels: what it draws within.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// The device pixels a logical pixel is, for a canvas that aligns
    /// hairlines or picks an image's size.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.cx.scale()
    }

    /// Which way the text around the canvas runs, for one whose drawing
    /// points.
    #[must_use]
    pub fn direction(&self) -> Direction {
        self.cx.direction()
    }

    /// Whether the canvas's context menu is open, for one that marks which
    /// of its parts the menu is about while it is. The canvas is drawn again
    /// as the menu opens and as it closes, whatever `.redraw_when(..)` says.
    #[must_use]
    pub fn menu_is_open(&self) -> bool {
        self.cx.menu_is_open()
    }

    /// Where in the canvas the press was that opened its context menu, while
    /// the menu is open: `None` while it is closed, and when a key or the
    /// reader opened it. The menu's method is given the same place.
    #[must_use]
    pub fn menu_press(&self) -> Option<Point> {
        let corner = self.cx.bounds().origin;
        self.cx.menu_press().map(|at| at - (corner - Point::default()))
    }

    /// The color of `token` in the scheme the canvas shows in, which a
    /// canvas that uses the theme's colors draws with:
    /// `painter.fill(&bar, cx.color(Token::Accent))`.
    #[must_use]
    pub fn color(&self, token: Token) -> Color {
        self.cx.color(token)
    }

    /// The color for lines and words of `token` that the canvas draws over
    /// whatever is behind it: the token's own, and on a selected item in
    /// high contrast the one that reads there.
    #[must_use]
    pub fn ink(&self, token: Token) -> Color {
        self.cx.ink(token)
    }

    /// `text` laid out in `style`, wrapped at `width` when there is one,
    /// measured before it is drawn, so a label can be centered or kept
    /// from overlapping.
    #[must_use]
    pub fn layout_text(&self, text: &str, style: &TextStyle, width: Option<f64>) -> TextLayout {
        self.cx.layout_text(text, style, width)
    }

    /// Draws `layout` with its top-left corner at `at`, in `color`
    /// (`cx.color(Token::Text)` for the theme's text color).
    pub fn draw_text(
        &self,
        painter: &mut Painter<'_>,
        layout: &TextLayout,
        at: Point,
        color: Color,
    ) {
        self.cx.draw_text(painter, layout, at, color);
    }

    /// Lays out `text` on one line in `style` and draws it with its
    /// top-left corner at `at`, in `color`.
    pub fn text(
        &self,
        painter: &mut Painter<'_>,
        text: &str,
        style: &TextStyle,
        at: Point,
        color: Color,
    ) {
        let layout = self.layout_text(text, style, None);
        self.draw_text(painter, &layout, at, color);
    }

    /// The scheme the canvas shows in, for a canvas with colors of its own
    /// for a dark and for a light window. One that draws with the theme's
    /// colors needs none of it.
    #[must_use]
    pub fn scheme(&self) -> Scheme {
        self.cx.inherited.scheme
    }

    /// Whether the window shows in high contrast, where a canvas's golden
    /// images show that what it draws still reads.
    #[must_use]
    pub fn high_contrast(&self) -> bool {
        self.cx.high_contrast()
    }

    /// Whether the region reads from right to left.
    #[must_use]
    pub fn right_to_left(&self) -> bool {
        self.cx.direction() == crate::window_tree::env::Direction::RightToLeft
    }

    /// Draws the standard look `look` in `rect`, as the catalog's controls
    /// draw theirs.
    pub fn control(&self, painter: &mut Painter<'_>, look: Look, state: LookState, rect: Rect) {
        self.cx.control(painter, look, state, rect);
    }

    /// Draws a list item's hover or selection ground in `rect`.
    pub fn item(&self, painter: &mut Painter<'_>, state: LookState, rect: Rect) {
        self.cx.item(painter, state, rect);
    }

    /// Draws a field's sunken box in `rect`.
    pub fn field(&self, painter: &mut Painter<'_>, state: LookState, rect: Rect) {
        self.cx.field(painter, state, rect);
    }

    /// Draws the focus ring along `shape`.
    pub fn focus_ring(
        &self,
        painter: &mut Painter<'_>,
        shape: &impl dukui_render::geometry::Shape,
    ) {
        self.cx.focus_ring(painter, shape);
    }
}

/// Describes one part of what a canvas draws to the screen reader: a bar of
/// a chart, a square of a board (section 22.2). It is a node of its own,
/// with its place, role, name, value and states, and the commands the
/// reader's actions on it send; `C` is the command group of the view the
/// canvas is in.
pub struct CanvasNode<C> {
    part: Part,
    _commands: PhantomData<fn() -> C>,
}

/// What a part's node has from where its canvas is.
#[derive(Clone, Copy, PartialEq)]
struct Around {
    /// The canvas's corner in the window.
    origin: Point,
    /// Whether a context menu is around the canvas, which opens at the part
    /// that the reader asks for it on.
    menu: bool,
}

/// A canvas's part as the widget keeps it.
#[derive(Clone)]
struct Part {
    /// The key the view gave the part, if it gave one.
    key: Option<u64>,
    /// What names the part's node, set by `number`.
    id: u64,
    rect: Rect,
    role: Role,
    name: Option<Text>,
    value: Option<(f64, RangeInclusive<f64>)>,
    value_text: Option<Text>,
    states: Vec<State>,
    /// The command each action the part offers sends.
    actions: Vec<(Action, Act)>,
    children: Vec<Part>,
    /// Its node as it was last written, with where the canvas was then: the
    /// same one is given while nothing of it changes.
    written: RefCell<Option<(Around, Rc<access::Node>)>>,
}

impl<C> Clone for CanvasNode<C> {
    fn clone(&self) -> CanvasNode<C> {
        CanvasNode { part: self.part.clone(), _commands: PhantomData }
    }
}

impl<C> std::fmt::Debug for CanvasNode<C> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CanvasNode")
            .field("rect", &self.part.rect)
            .field("role", &self.part.role)
            .field("name", &self.part.name)
            .finish_non_exhaustive()
    }
}

impl<C> CanvasNode<C> {
    /// A node at `rect`, in the canvas's own pixels, with `role`.
    #[must_use]
    pub fn new(rect: Rect, role: Role) -> CanvasNode<C> {
        let part = Part {
            key: None,
            id: 0,
            rect,
            role,
            name: None,
            value: None,
            value_text: None,
            states: Vec::new(),
            actions: Vec::new(),
            children: Vec::new(),
            written: RefCell::default(),
        };
        CanvasNode { part, _commands: PhantomData }
    }

    /// What tells the part from the others from one view to the next, so
    /// that the reader stays on it, and its actions stay its own, when
    /// parts before it come or go: the month of a bar, the file of a tile.
    /// No two parts of a canvas take the same key; a part without one, or
    /// with one a part before it has, is told apart by its order.
    #[must_use]
    pub fn key(mut self, key: impl Hash) -> CanvasNode<C> {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        self.part.key = Some(hasher.finish() | GIVEN_KEY);
        self
    }

    /// What the node is called.
    #[must_use]
    pub fn name(mut self, name: impl Into<Text>) -> CanvasNode<C> {
        self.part.name = Some(name.into());
        self
    }

    /// Its value within `range`, for a slider or a meter.
    #[must_use]
    pub fn value(mut self, value: f64, range: RangeInclusive<f64>) -> CanvasNode<C> {
        self.part.value = Some((value, range));
        self
    }

    /// Its value as words.
    #[must_use]
    pub fn value_text(mut self, text: impl Into<Text>) -> CanvasNode<C> {
        self.part.value_text = Some(text.into());
        self
    }

    /// The states it is in: checked, selected, expanded, disabled. The one
    /// part that is [`State::Focused`] is where the reader is while the
    /// canvas has the keyboard: the square the arrow keys came to.
    #[must_use]
    pub fn states(mut self, states: impl IntoIterator<Item = State>) -> CanvasNode<C> {
        self.part.states.extend(states);
        self
    }

    /// The command its default action sends, as a press on it would: the
    /// reader's "activate" on a bar selects it.
    #[must_use]
    pub fn command<G: Commands>(self, command: G) -> CanvasNode<C>
    where
        C: Uses<G>,
    {
        self.actions([(Action::Default, command)])
    }

    /// The commands the reader's actions on it send, one for each action
    /// (`Action::Increment` and the rest). Where a `.context_menu(..)` is
    /// round the canvas, the reader is offered `Action::ShowMenu` without
    /// one, which opens that menu for the part; a command given here for it
    /// is sent in its place.
    #[must_use]
    pub fn actions<G: Commands>(
        mut self,
        actions: impl IntoIterator<Item = (Action, G)>,
    ) -> CanvasNode<C>
    where
        C: Uses<G>,
    {
        let route = C::route();
        for (action, command) in actions {
            self.part.actions.retain(|(had, _)| *had != action);
            self.part.actions.push((action, Act::new(Rc::new(command), route)));
        }
        self
    }

    /// The nodes inside it, so a board's squares sit in its rows and a
    /// chart's bars in their series.
    #[must_use]
    pub fn children(mut self, nodes: impl IntoIterator<Item = CanvasNode<C>>) -> CanvasNode<C> {
        self.part.children.extend(nodes.into_iter().map(|node| node.part));
        self
    }

    /// Where it is, in the canvas's own pixels.
    #[must_use]
    pub fn rect(&self) -> Rect {
        self.part.rect
    }

    /// What it is.
    #[must_use]
    pub fn role(&self) -> Role {
        self.part.role
    }
}

impl Part {
    /// Whether the reader reads `self` and `other` alike, but for the parts
    /// within them, and their actions send the same commands.
    fn same(&self, other: &Part) -> bool {
        self.id == other.id
            && self.rect == other.rect
            && self.role == other.role
            && self.name == other.name
            && self.value == other.value
            && self.value_text == other.value_text
            && self.states == other.states
            && self.actions.len() == other.actions.len()
            && self
                .actions
                .iter()
                .zip(&other.actions)
                .all(|((one, act), (two, other))| one == two && act.command.same(&*other.command))
    }

    /// Whether the reader reads `parts` as it read `before`. Those of them
    /// that it does keep the nodes that were written.
    fn all_same(parts: &[Part], before: &[Part]) -> bool {
        let mut same = parts.len() == before.len();
        for (part, before) in parts.iter().zip(before) {
            let as_before = Part::all_same(&part.children, &before.children) && part.same(before);
            if as_before {
                part.written.swap(&before.written);
            }
            same &= as_before;
        }
        same
    }

    /// Keeps the first [`MOST_NODES`] of `parts` and their children in
    /// reading order, and names each: by its given key, else by its place
    /// in that order, counted in `next`.
    fn number(parts: &mut Vec<Part>, next: &mut usize, given: &mut HashSet<u64>) {
        parts.retain_mut(|part| {
            if *next == MOST_NODES {
                return false;
            }
            part.id = part.key.filter(|key| given.insert(*key)).unwrap_or(*next as u64);
            *next += 1;
            Part::number(&mut part.children, next, given);
            true
        });
    }

    /// Writes the part's node and its children's under it into `parent`.
    fn describe(&self, around: Around, parent: &mut access::Node) {
        let corner = around.origin + Vector::new(self.rect.left(), self.rect.top());
        let place = Rect::new(corner, self.rect.size);
        let mut written = self.written.borrow_mut();
        let kept = written.take().filter(|(was, _)| *was == around);
        let (_, node) =
            written.insert(kept.unwrap_or_else(|| (around, Rc::new(self.node(around)))));
        parent.add_kept_part(self.id, place, Rc::clone(node));
    }

    /// The part's node, with its children's under it.
    fn node(&self, around: Around) -> access::Node {
        let mut node = access::Node::default();
        node.set_role(self.role);
        if let Some(name) = &self.name {
            node.set_name(name.clone());
        }
        if let Some((value, range)) = &self.value {
            node.set_value(*value, range.clone());
        }
        if let Some(words) = &self.value_text {
            node.set_value_text(words.clone());
        }
        for state in &self.states {
            node.set_state(*state);
        }
        for (action, _) in &self.actions {
            node.add_action(action.clone());
        }
        if around.menu {
            node.add_action(Action::ShowMenu);
        }
        for child in &self.children {
            child.describe(around, &mut node);
        }
        node
    }

    /// The part among `parts` and their children that the keyboard is on.
    fn focused(parts: &[Part]) -> Option<&Part> {
        parts.iter().find_map(|part| {
            let is_focused = part.states.contains(&State::Focused);
            Part::focused(&part.children).or(is_focused.then_some(part))
        })
    }

    /// The part named `id` among `parts` and their children.
    fn find(parts: &[Part], id: u64) -> Option<&Part> {
        parts.iter().find_map(|part| {
            if part.id == id { Some(part) } else { Part::find(&part.children, id) }
        })
    }
}

type Draw = Rc<dyn Fn(&mut Painter<'_>, &CanvasCx<'_, '_>)>;
type OnPointer = Rc<dyn Fn(PointerEvent) -> Option<Act>>;
type OnKey = Rc<dyn Fn(KeyEvent) -> Option<Act>>;
type OnPad = Rc<dyn Fn(PadEvent) -> Option<Act>>;

/// What decides whether a canvas draws again: a key and how two of it
/// compare.
#[derive(Clone)]
struct Redraw {
    key: Rc<dyn Any>,
    same: fn(&dyn Any, &dyn Any) -> bool,
}

impl Redraw {
    fn of<K: PartialEq + Clone + 'static>(key: &K) -> Redraw {
        fn same<K: PartialEq + 'static>(one: &dyn Any, two: &dyn Any) -> bool {
            matches!((one.downcast_ref::<K>(), two.downcast_ref::<K>()), (Some(one), Some(two)) if one == two)
        }
        Redraw { key: Rc::new(key.clone()), same: same::<K> }
    }

    fn is_same(&self, other: &Redraw) -> bool {
        (self.same)(&*self.key, &*other.key)
    }
}

/// A part of a control that the app draws in place of the standard look, and
/// when it is drawn again.
#[derive(Clone)]
pub(super) struct Drawn {
    draw: Draw,
    redraw: Redraw,
}

impl Drawn {
    pub(super) fn new<K: PartialEq + Clone + 'static>(
        key: &K,
        draw: impl Fn(&mut Painter<'_>, &CanvasCx<'_, '_>) + 'static,
    ) -> Drawn {
        Drawn { draw: Rc::new(draw), redraw: Redraw::of(key) }
    }

    /// Whether what `one` draws is what `other` does.
    pub(super) fn same(one: Option<&Drawn>, other: Option<&Drawn>) -> bool {
        match (one, other) {
            (Some(one), Some(other)) => one.redraw.is_same(&other.redraw),
            (None, None) => true,
            _ => false,
        }
    }

    /// Draws it in `place`.
    pub(super) fn paint(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect) {
        let corner = Vector::new(place.left(), place.top());
        painter.transform(Transform::translate(corner), |painter| {
            (self.draw)(painter, &CanvasCx { cx, size: place.size });
        });
    }
}

/// Holds a gesture for a canvas to hear with `.on_gesture(..)`. The gestures
/// of any element, such as [`pan`](crate::pan), are for `.gesture(..)`.
pub struct CanvasGesture<C> {
    kind: GestureKind,
    _commands: std::marker::PhantomData<fn() -> C>,
}

#[derive(Clone)]
enum GestureKind {
    DoubleTapAt(Rc<dyn Fn(Point) -> Act>),
    Pen(Rc<dyn Fn(PenGesture) -> Option<Act>>),
}

/// Makes a double tap or click send the command `make` gives for the point it
/// was at. The first press and the second are told apart from two
/// separate presses by time and place.
pub fn double_tap_at<C, G: Commands>(make: impl Fn(Point) -> G + 'static) -> CanvasGesture<C>
where
    C: Uses<G>,
{
    let route = C::route();
    let make = move |at| Act::new(Rc::new(make(at)), route);
    CanvasGesture {
        kind: GestureKind::DoubleTapAt(Rc::new(make)),
        _commands: std::marker::PhantomData,
    }
}

/// Joins a pen's own gesture, its double tap or its squeeze, where the pen
/// reports one: `make` answers the command to send, or none to leave the
/// gesture to the pointer function (a drawing app switches to the eraser).
pub fn pen_gesture<C, G: Commands>(
    make: impl Fn(PenGesture) -> Option<G> + 'static,
) -> CanvasGesture<C>
where
    C: Uses<G>,
{
    let route = C::route();
    let make = move |gesture| make(gesture).map(|command| Act::new(Rc::new(command), route));
    CanvasGesture { kind: GestureKind::Pen(Rc::new(make)), _commands: std::marker::PhantomData }
}

/// A canvas, as `canvas(draw)` makes it.
pub struct Canvas<C> {
    parts: Parts,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: std::marker::PhantomData<fn() -> C>,
}

#[derive(Clone)]
struct Parts {
    draw: Draw,
    on_pointer: Option<OnPointer>,
    on_key: Option<OnKey>,
    on_key_up: Option<OnKey>,
    on_pad: Option<OnPad>,
    gestures: Vec<GestureKind>,
    cursor: Option<CursorShape>,
    focusable: bool,
    describe: Option<Text>,
    nodes: Option<Rc<[Part]>>,
    redraw: Option<Redraw>,
}

/// Makes a canvas that draws with `draw`, which gets the painter, with its
/// origin at the canvas's top-left corner, and what it reads of the
/// window.
#[track_caller]
pub fn canvas<C>(draw: impl Fn(&mut Painter<'_>, &CanvasCx<'_, '_>) + 'static) -> Canvas<C> {
    Canvas {
        parts: Parts {
            draw: Rc::new(draw),
            on_pointer: None,
            on_key: None,
            on_key_up: None,
            on_pad: None,
            gestures: Vec::new(),
            cursor: None,
            focusable: false,
            describe: None,
            nodes: None,
            redraw: None,
        },
        made: MadeAt::here(),
        _commands: std::marker::PhantomData,
    }
}

impl<C> Canvas<C> {
    /// Turns the pointer's events over the canvas, a pen's with every point
    /// it reported and a scroll with how far it goes, into commands: `f`
    /// answers the command to send, or none, which leaves the event to what
    /// is above the canvas.
    #[must_use]
    pub fn on_pointer<G: Commands>(
        mut self,
        f: impl Fn(PointerEvent) -> Option<G> + 'static,
    ) -> Canvas<C>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.parts.on_pointer =
            Some(Rc::new(move |event| f(event).map(|command| Act::new(Rc::new(command), route))));
        self
    }

    /// Turns the keys pressed on a focused canvas, before any shortcut, into
    /// commands: a key `f` answers none for goes on to the shortcuts and
    /// the window. A canvas that takes keys takes the focus.
    ///
    /// `f` hears a key go down, and again while it is held
    /// ([`KeyPhase::Repeat`]). What the end of a press does is for
    /// [`Canvas::on_key_up`].
    #[must_use]
    pub fn on_key<G: Commands>(mut self, f: impl Fn(KeyEvent) -> Option<G> + 'static) -> Canvas<C>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.parts.on_key =
            Some(Rc::new(move |event| f(event).map(|command| Act::new(Rc::new(command), route))));
        self
    }

    /// Turns the ends of the presses of a focused canvas's keys into commands,
    /// for what lasts as long as a key is held: the key came up, or the canvas
    /// lost the keyboard before that ([`KeyPhase::Cancel`]), which means no key
    /// but its place ([`KeyEvent::code`]).
    #[must_use]
    pub fn on_key_up<G: Commands>(
        mut self,
        f: impl Fn(KeyEvent) -> Option<G> + 'static,
    ) -> Canvas<C>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.parts.on_key_up =
            Some(Rc::new(move |event| f(event).map(|command| Act::new(Rc::new(command), route))));
        self
    }

    /// Turns a drawing tablet's pad (its buttons, rings and strips) into
    /// commands while the canvas has the focus.
    #[must_use]
    pub fn on_pad<G: Commands>(mut self, f: impl Fn(PadEvent) -> Option<G> + 'static) -> Canvas<C>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.parts.on_pad =
            Some(Rc::new(move |event| f(event).map(|command| Act::new(Rc::new(command), route))));
        self
    }

    /// Hears `gesture`: the pen's own ([`pen_gesture`]), or a double tap
    /// ([`double_tap_at`]). Gestures see an event before `.on_pointer` does,
    /// and one that sends a command takes the event.
    #[must_use]
    pub fn on_gesture(mut self, gesture: CanvasGesture<C>) -> Canvas<C> {
        self.parts.gestures.push(gesture.kind);
        self
    }

    /// The pointer's shape while it is over the canvas.
    #[must_use]
    pub fn cursor(mut self, shape: CursorShape) -> Canvas<C> {
        self.parts.cursor = Some(shape);
        self
    }

    /// Lets the keyboard's focus come to the canvas, which a canvas that
    /// takes keys does anyway.
    #[must_use]
    pub fn focusable(mut self) -> Canvas<C> {
        self.parts.focusable = true;
        self
    }

    /// Says what a canvas that is a picture shows: "Bar chart of downloads
    /// by month; March is highest".
    #[must_use]
    pub fn describe(mut self, text: impl Into<Text>) -> Canvas<C> {
        self.parts.describe = Some(text.into());
        self
    }

    /// Says the parts of an interactive canvas, which the screen reader
    /// moves between, each a node of its own under the canvas's.
    #[must_use]
    pub fn accessible(mut self, nodes: impl IntoIterator<Item = CanvasNode<C>>) -> Canvas<C> {
        // A canvas with more parts than a person could move through is a
        // picture; the nodes of a view this large are a bug nobody reads.
        let mut parts: Vec<Part> =
            nodes.into_iter().take(MOST_NODES).map(|node| node.part).collect();
        Part::number(&mut parts, &mut 0, &mut HashSet::new());
        self.parts.nodes = Some(parts.into());
        self
    }

    /// Draws again only when `key` changes, in place of every time the
    /// component's view is rebuilt.
    #[must_use]
    pub fn redraw_when<K: PartialEq + Clone + 'static>(mut self, key: &K) -> Canvas<C> {
        self.parts.redraw = Some(Redraw::of(key));
        self
    }
}

impl<C> IntoElement<C> for Canvas<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        Element::new(Kind::Widget(Rc::new(self.parts)), Vec::new(), false).made(made)
    }
}

impl Parts {
    fn takes_keys(&self) -> bool {
        self.on_key.is_some() || self.on_key_up.is_some()
    }

    fn interactive(&self) -> bool {
        self.on_pointer.is_some()
            || self.takes_keys()
            || self.on_pad.is_some()
            || !self.gestures.is_empty()
            || self.focusable
    }
}

impl ElementKind for Parts {
    fn name(&self) -> &'static str {
        "canvas"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        if self.interactive() && self.describe.is_none() && self.nodes.is_none() {
            log::bug(format_args!(
                "an interactive canvas says nothing of what it shows: give it `.describe(text)` \
                 for a canvas that is a picture, or `.accessible(nodes)` for one whose parts the \
                 screen reader should move between"
            ));
        }
        Box::new(CanvasWidget { parts: self.clone(), last_tap: None })
    }
}

struct CanvasWidget {
    parts: Parts,
    /// The last press, when it was and where, for a double tap.
    last_tap: Option<(u64, Point)>,
}

impl CanvasWidget {
    fn gestures(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        for gesture in self.parts.gestures.clone() {
            match gesture {
                GestureKind::Pen(make) if pointer.phase() == PointerPhase::PenGesture => {
                    if let Some(act) = pointer.pen_gesture().and_then(|gesture| make(gesture)) {
                        cx.send(act);
                        return Handled::Yes;
                    }
                }
                GestureKind::DoubleTapAt(make) if is_press(pointer) => {
                    let (time, at) = (pointer.time(), pointer.position());
                    let second = self.last_tap.is_some_and(|(before, place)| {
                        Duration::from_micros(time.saturating_sub(before)) <= DOUBLE_TAP
                            && (place - at).x.hypot((place - at).y) <= DOUBLE_TAP_REACH
                    });
                    if second {
                        self.last_tap = None;
                        cx.send(make(at));
                        return Handled::Yes;
                    }
                    self.last_tap = Some((time, at));
                }
                _ => {}
            }
        }
        Handled::No
    }
}

/// Whether `pointer` is a press of the primary button, or a touch or pen
/// contact.
fn is_press(pointer: &PointerEvent) -> bool {
    pointer.phase() == PointerPhase::Down
        && pointer.button().is_none_or(|button| button == PointerButton::Primary)
}

impl AnyWidget for CanvasWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Parts>() else { return };
        let redraw = match (&self.parts.redraw, &next.redraw) {
            (Some(was), Some(now)) => !was.is_same(now),
            _ => true,
        };
        let same_nodes = match (&self.parts.nodes, &next.nodes) {
            (Some(was), Some(now)) => Rc::ptr_eq(was, now) || Part::all_same(now, was),
            (was, now) => was.is_none() && now.is_none(),
        };
        let said = self.parts.describe != next.describe || !same_nodes;
        let focus = self.parts.interactive() != next.interactive();
        self.parts = next.clone();
        if redraw {
            cx.repaint();
        }
        if said || focus {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let finite = |given: f64, natural: f64| if given.is_finite() { given } else { natural };
        room.fit(Size::new(
            finite(room.max.width, NATURAL.width),
            finite(room.max.height, NATURAL.height),
        ))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let view = CanvasCx { cx, size: bounds.size };
        let to_canvas = Transform::translate(Vector::new(bounds.left(), bounds.top()));
        painter.clip(&bounds, |painter| {
            painter.transform(to_canvas, |painter| (self.parts.draw)(painter, &view));
        });
    }

    fn focus(&self) -> Focus {
        if self.parts.focusable || self.parts.takes_keys() || self.parts.on_pad.is_some() {
            Focus::Stop
        } else {
            Focus::None
        }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Scroll(scroll) => {
                let mut event = PointerEvent::of_scroll(*scroll);
                event.is_for(cx.size(), cx.direction());
                match self.parts.on_pointer.as_ref().and_then(|f| f(event)) {
                    Some(act) => {
                        cx.send(act);
                        Handled::Yes
                    }
                    // What is around the canvas scrolls.
                    None => Handled::No,
                }
            }
            Event::Pointer(pointer) => {
                if let Some(shape) = self.parts.cursor {
                    cx.set_cursor(shape);
                }
                if self.gestures(cx, pointer) == Handled::Yes {
                    return Handled::Yes;
                }
                match self.parts.on_pointer.as_ref().and_then(|f| f(pointer.clone())) {
                    Some(act) => {
                        cx.send(act);
                        Handled::Yes
                    }
                    None => Handled::No,
                }
            }
            Event::Key(key) => {
                let hears = match key.phase() {
                    KeyPhase::Down | KeyPhase::Repeat => &self.parts.on_key,
                    KeyPhase::Up | KeyPhase::Cancel => &self.parts.on_key_up,
                };
                match hears.as_ref().and_then(|f| f(key.clone())) {
                    Some(act) => {
                        cx.send(act);
                        Handled::Yes
                    }
                    // The key goes on to the shortcuts and the window, as
                    // if the canvas were not there.
                    None => Handled::No,
                }
            }
            Event::Pad(pad) => match self.parts.on_pad.as_ref().and_then(|f| f(*pad)) {
                Some(act) => {
                    cx.send(act);
                    Handled::Yes
                }
                None => Handled::No,
            },
            Event::Action(action) => {
                let (Some(key), Some(nodes)) = (cx.part(), &self.parts.nodes) else {
                    return Handled::No;
                };
                let part = Part::find(nodes, key);
                let act = part.and_then(|part| {
                    part.actions.iter().find(|(offered, _)| offered == action).map(|(_, act)| act)
                });
                match act {
                    Some(act) => {
                        cx.send(act.clone());
                        Handled::Yes
                    }
                    None => Handled::No,
                }
            }
            _ => Handled::No,
        }
    }

    fn part_place(&self, key: Option<u64>) -> Option<Rect> {
        let nodes = self.parts.nodes.as_ref()?;
        let part = match key {
            Some(key) => Part::find(nodes, key),
            None => Part::focused(nodes),
        };
        part.map(|part| part.rect)
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        match (&self.parts.nodes, &self.parts.describe) {
            (Some(nodes), described) => {
                node.set_role(Role::Group);
                if let Some(described) = described {
                    node.set_name(described.clone());
                }
                let around = Around { origin: cx.bounds().origin, menu: cx.menu };
                for part in &**nodes {
                    part.describe(around, node);
                }
            }
            (None, Some(described)) => {
                node.set_role(Role::Image);
                node.set_name(described.clone());
            }
            (None, None) => {}
        }
    }
}
