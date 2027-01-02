// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The elements that open menus: the menu bar, `menu_button`,
//! `split_button` and `.context_menu(method)` (sections 12, 16.6 and 20.1
//! of the design).
//!
//! Each keeps a [`Panel`] while its menu is open and answers the menu as
//! its surface, a grabbing popup placed against it (against the pressed
//! point for a context menu). The menu's items close the chain through
//! the panel's link, and the window server's dismissal, Escape and a press
//! outside arrive as `PopupEvent::Dismiss`. The bar also takes F10 (the
//! window sends it `PopupEvent::Pick(0)`) and `PopupEvent::Step`, with
//! which a menu asks for the menu beside it. When a menu opens in the
//! wrong place, check the anchor each of them gives in `surface`.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::make::{Menu, MenuBar};
use super::panel::{Entries, Panel, VERSIONS_PER_OPEN};
use super::spec::{Ask, Link, Method, Spec};
use crate::access::{self, Action, Role, State};
use crate::access_keys::{self, AccessKey};
use crate::command::{AnyCommand, Commands, Uses, label_message};
use crate::controls::form::label_of;
use crate::controls::look::{
    Emphasis, Face, LookState, Shown, Touch, at_start, button_face, control_height, face_ink,
    from_start, option_face, option_height, paint_icon, paint_triangle, same_act, underline,
};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::i18n::Translations;
use crate::render::Painter;
use crate::style::Outline;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerPhase, PopupEvent, Surface, SurfaceKind, UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::{Component, Text};

/// Room between a title's or a button's edge and its label.
const PADDING: f64 = 10.0;
/// The width of the arrow of a menu button.
const ARROW: f64 = 18.0;
/// The same room in a command bar, the room between an icon and the label
/// there, and that for the arrow after them.
const BAR_PADDING: f64 = 8.0;
const ICON_GAP: f64 = 5.0;
const BAR_ARROW: f64 = 13.0;
/// The side of each of the three dots a fold's button shows, the room
/// between them, and the room between the button's edge and its dots.
const DOT: f64 = 3.0;
const DOT_GAP: f64 = 3.0;
const DOTS_PADDING: f64 = 6.0;

/// What is higher than this is an area and no row or control.
const AREA: f64 = 160.0;

/// The menu an element shows while it is open, and the state every
/// element that opens one shares.
#[derive(Default)]
struct Shell {
    panel: Option<Panel>,
    versions: u64,
    rtl: bool,
}

impl Shell {
    fn open(&mut self, entries: Entries, t: &Translations) {
        self.versions += VERSIONS_PER_OPEN;
        self.panel = Some(Panel::new(entries, Link::new(), true, self.versions, t));
    }

    fn is_open(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| !panel.closed())
    }

    fn surface(&self, anchor: Option<Rect>, below: bool) -> Option<Surface> {
        let panel = self.panel.as_ref().filter(|panel| !panel.closed())?;
        let (content, version) = panel.content()?;
        let (edge, gravity) = match (below, self.rtl) {
            (true, false) => (Edge::BottomLeft, Edge::BottomRight),
            (true, true) => (Edge::BottomRight, Edge::BottomLeft),
            (false, false) => (Edge::TopLeft, Edge::BottomRight),
            (false, true) => (Edge::TopRight, Edge::BottomLeft),
        };
        Some(Surface {
            content,
            version,
            kind: SurfaceKind::Popup {
                anchor,
                anchor_edge: edge,
                gravity,
                offset: (0.0, 0.0),
                grab: true,
                pointer: true,
            },
        })
    }

    fn ask(&self) -> Option<Ask> {
        self.panel.as_ref().filter(|panel| !panel.closed()).and_then(Panel::ask)
    }

    fn give(&mut self, specs: Vec<Spec>, t: &Translations) {
        if let Some(panel) = &mut self.panel {
            panel.give(specs, t);
        }
    }

    /// Notes that the surface was dismissed.
    fn close(&mut self) {
        self.panel = None;
    }
}

/// The commands of `specs` and what they hold, for the element to offer.
fn offers(menus: &[&[Spec]]) -> Vec<Act> {
    let mut acts = Vec::new();
    for specs in menus {
        specs.iter().for_each(|spec| spec.acts(&mut acts));
    }
    acts
}

fn with_offers<C>(kind: impl ElementKind + 'static, acts: Vec<Act>) -> Element<C> {
    let mut element = Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false);
    Rc::make_mut(&mut element.node).offers = acts;
    element
}

// ---------------------------------------------------------------- the bar

impl<C> IntoElement<C> for MenuBar<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let menus: Vec<(Text, Rc<Vec<Spec>>)> = self
            .menus
            .into_iter()
            .map(|menu| (menu.title.unwrap_or_else(|| Text::verbatim("")), Rc::new(menu.specs)))
            .collect();
        let acts = offers(&menus.iter().map(|(_, specs)| specs.as_slice()).collect::<Vec<_>>());
        let marks = Rc::new(Marks::default());
        let titles: Vec<Element<C>> = menus
            .iter()
            .enumerate()
            .map(|(index, (title, _))| {
                let kind = TitleKind { title: title.clone(), index, marks: Rc::clone(&marks) };
                Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
            })
            .collect();
        let mut bar = Element::new(
            Kind::Widget(Rc::new(BarKind { menus: Rc::new(menus), marks })),
            titles,
            false,
        )
        .made(made);
        Rc::make_mut(&mut bar.node).offers = acts;
        bar
    }
}

/// What the bar tells its titles, which have no state of their own to
/// find it in: which menu is open, and each title's access key. A view
/// makes a new one with its bar, and the bar fills it again.
#[derive(Default)]
struct Marks {
    /// The title whose menu shows.
    open: Cell<Option<usize>>,
    /// Each title's access key.
    keys: RefCell<Vec<Option<AccessKey>>>,
}

/// A title of the bar: the words of a menu, which the bar lights and
/// presses.
#[derive(Clone)]
struct TitleKind {
    title: Text,
    index: usize,
    marks: Rc<Marks>,
}

impl TitleKind {
    fn access_key(&self) -> Option<AccessKey> {
        self.marks.keys.borrow().get(self.index).cloned().flatten()
    }
}

impl ElementKind for TitleKind {
    fn name(&self) -> &'static str {
        "menu_title"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(TitleWidget { kind: self.clone(), words: cx.env.text(&self.title), laid: None })
    }
}

struct TitleWidget {
    kind: TitleKind,
    words: String,
    laid: Option<Arc<Laid>>,
}

impl AnyWidget for TitleWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<TitleKind>() {
            let words = cx.env.text(&kind.title);
            if words != self.words {
                self.words = words;
                cx.relayout();
            } else if kind.access_key() != self.kind.access_key() {
                cx.repaint();
            }
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let laid = cx.line(&self.words, &TextStyle::body(), None);
        let width = laid.size().width + 2.0 * PADDING;
        self.laid = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let bounds = cx.bounds();
        let x = from_start(bounds, cx.direction(), PADDING, laid.size().width);
        let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
        laid.paint(painter, Point::new(x, top), cx.color(Token::Text), Antialias::Gray);
        if cx.walk.env.access_keys_shown()
            && let Some(Some(AccessKey { underline: Some(range), .. })) =
                self.kind.marks.keys.borrow().get(self.kind.index)
        {
            underline(painter, laid, Point::new(x, top), range.clone(), cx.color(Token::Text));
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::MenuItem);
        node.set_name(Text::from(self.words.clone()));
        let open = self.kind.marks.open.get() == Some(self.kind.index);
        node.set_state(if open { State::Expanded } else { State::Collapsed });
        node.add_action(Action::Expand);
    }
}

#[derive(Clone)]
struct BarKind {
    menus: Rc<Vec<(Text, Rc<Vec<Spec>>)>>,
    marks: Rc<Marks>,
}

impl ElementKind for BarKind {
    fn name(&self) -> &'static str {
        "menu_bar"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let widget = BarWidget {
            kind: self.clone(),
            shell: Shell::default(),
            open: None,
            places: Vec::new(),
            width: 0.0,
            hovered: None,
            translations: Rc::clone(&cx.env.translations),
        };
        widget.assign_keys(cx.env);
        Box::new(widget)
    }
}

struct BarWidget {
    kind: BarKind,
    shell: Shell,
    /// The title whose menu is open.
    open: Option<usize>,
    /// Where each title is, from the bar's start corner.
    places: Vec<Rect>,
    /// How wide the bar is, to mirror a title's place in a region that
    /// reads right to left.
    width: f64,
    hovered: Option<usize>,
    translations: Rc<Translations>,
}

impl BarWidget {
    fn entries(&self, index: usize) -> Option<Entries> {
        self.kind.menus.get(index).map(|(_, specs)| Entries::Items(Rc::clone(specs)))
    }

    fn open_menu(&mut self, index: usize) {
        let Some(entries) = self.entries(index) else { return };
        self.open = Some(index);
        self.shell.open(entries, &self.translations);
        self.sync();
    }

    /// Tells the titles which menu is open. The window asks for the
    /// surface after each event and layout, which is where a menu that an
    /// item closed shows as closed.
    fn sync(&self) {
        self.kind.marks.open.set(self.open.filter(|_| self.shell.is_open()));
    }

    /// Gives each title its access key, among the bar's titles alone: a
    /// translator's `.access-key` wins, else the first letter no earlier
    /// title has taken.
    fn assign_keys(&self, env: &crate::window_tree::env::Env) {
        let words: Vec<String> = self.kind.menus.iter().map(|(title, _)| env.text(title)).collect();
        let written: Vec<Option<String>> = self
            .kind
            .menus
            .iter()
            .map(|(title, _)| env.translations.attribute(title, "access-key"))
            .collect();
        let labels: Vec<access_keys::Label<'_>> = words
            .iter()
            .zip(&written)
            .map(|(words, written)| access_keys::Label { words, written: written.as_deref() })
            .collect();
        *self.kind.marks.keys.borrow_mut() = access_keys::assign(&labels);
    }

    /// The title whose access key is `letter`.
    fn titled(&self, letter: char) -> Option<usize> {
        let letter = letter.to_lowercase().next().unwrap_or(letter);
        let keys = self.kind.marks.keys.borrow();
        keys.iter().position(|key| key.as_ref().is_some_and(|key| key.key == letter))
    }
}

impl AnyWidget for BarWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<BarKind>() else { return };
        // The open menu stays its title's when menus appear or go before it.
        if let Some(open) = self.open {
            let title = self.kind.menus.get(open).map(|(title, _)| title);
            self.open = kind.menus.iter().position(|(other, _)| Some(other) == title);
            if self.open.is_none() {
                self.shell.close();
            }
        }
        self.kind = kind.clone();
        self.translations = Rc::clone(&cx.env.translations);
        self.assign_keys(cx.env);
        self.sync();
        if let Some(index) = self.open
            && let Some(entries) = self.entries(index)
            && let Some(panel) = &mut self.shell.panel
        {
            panel.replace(entries, &self.translations);
        }
        // The titles say themselves when they look different, and one that
        // came or went is laid out anyway. An open menu shows its new items.
        if self.open.is_some() {
            cx.relayout();
        }
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let mut at = 0.0;
        let mut height = 0.0_f64;
        self.places.clear();
        for index in 0..cx.len() {
            let size = cx.measure(index, Constraints { min: Size::default(), max: room.max });
            cx.place(index, Point::new(at, 0.0), size);
            self.places.push(Rect::new(Point::new(at, 0.0), size));
            at += size.width;
            height = height.max(size.height);
        }
        let size = room.fit(Size::new(at, height));
        self.width = size.width;
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        for (index, place) in self.places.iter().enumerate() {
            let lit =
                self.hovered == Some(index) || (self.open == Some(index) && self.shell.is_open());
            if !lit {
                continue;
            }
            let left = from_start(bounds, direction, place.left(), place.width());
            let area = Rect::new(Point::new(left, bounds.top()), place.size);
            let outline = RoundedRect::new(area, cx.token_size("corner.field"));
            painter.fill(&outline, cx.color_named("item.hover.1"));
        }
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        Focus::None
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        self.sync();
        let place = *self.places.get(self.open?)?;
        // The places are from the start corner; the window server wants
        // the title's own, which `paint` mirrors the same way.
        let left = if self.shell.rtl { self.width - place.right() } else { place.left() };
        let anchor = Rect::new(Point::new(left, place.top()), place.size);
        self.shell.surface(Some(anchor), true)
    }

    fn menu_ask(&self) -> Option<Ask> {
        self.shell.ask()
    }

    fn menu_give(&mut self, specs: Vec<Spec>) {
        self.shell.give(specs, &self.translations);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        self.shell.rtl = cx.direction() == Direction::RightToLeft;
        let title = cx.via_child();
        match event {
            Event::Pointer(pointer) if pointer.phase() == PointerPhase::Leave => {
                self.hovered = None;
                cx.repaint();
                Handled::Yes
            }
            Event::Pointer(pointer) => {
                let Some(index) = title else { return Handled::No };
                let pressed = pointer.phase() == PointerPhase::Down
                    && pointer.button() == Some(PointerButton::Primary);
                if pressed {
                    if self.shell.is_open() && self.open == Some(index) {
                        self.shell.close();
                    } else {
                        self.open_menu(index);
                    }
                } else if pointer.phase() == PointerPhase::Move
                    && self.shell.is_open()
                    && self.open != Some(index)
                {
                    self.open_menu(index);
                }
                self.hovered = Some(index);
                cx.relayout();
                Handled::Yes
            }
            Event::Action(Action::Expand | Action::Default) => {
                let Some(index) = title else { return Handled::No };
                self.open_menu(index);
                cx.relayout();
                Handled::Yes
            }
            Event::Popup(PopupEvent::Pick(index)) => {
                self.open_menu(*index);
                cx.relayout();
                Handled::Yes
            }
            Event::Popup(PopupEvent::AccessKey(letter)) => {
                let Some(index) = self.titled(*letter) else { return Handled::No };
                self.open_menu(index);
                cx.relayout();
                Handled::Yes
            }
            Event::Popup(PopupEvent::Step(by)) => {
                let count = self.kind.menus.len();
                if let (Some(open), true) = (self.open, count > 0) {
                    let count = count as isize;
                    let next = (open as isize + by).rem_euclid(count) as usize;
                    self.open_menu(next);
                    cx.relayout();
                }
                Handled::Yes
            }
            Event::Popup(PopupEvent::Dismiss) => {
                self.shell.close();
                self.open = None;
                cx.relayout();
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::MenuBar);
    }
}

// ------------------------------------------------ menu button and split button

/// What a menu button or a context menu takes as its menu: a [`Menu`], or
/// a method of the component that builds it when it opens.
///
/// The method may also take an `Option<Point>`, for the menu of an element
/// that draws several things: where the press was that opens the menu, from
/// the element's corner as
/// [`PointerEvent::position`](crate::widget::PointerEvent::position) says it. It is
/// `None` when a key asks, when the reader asks on the whole element, and for
/// a menu button's menu. When the reader asks on a part of a canvas, it is
/// that part's middle.
pub trait IntoMenuSource<C, M> {
    /// The menu's entries source.
    #[doc(hidden)]
    fn into_source(self) -> MenuArg;
}

/// What `IntoMenuSource` makes.
#[doc(hidden)]
pub struct MenuArg(MenuInner);

enum MenuInner {
    /// Entries a view built.
    Items(Rc<Vec<Spec>>),
    /// A component's method.
    Method(Rc<dyn super::spec::MenuSource>),
    /// A component's method that is told where the press was.
    AtPress(AtPress),
}

/// Makes the source of a menu that is asked for at a place, or by a key.
type AtPress = Rc<dyn Fn(Option<Point>) -> Rc<dyn super::spec::MenuSource>>;

/// Marks a menu given as a value.
#[doc(hidden)]
pub struct AsValue;

/// Marks a menu given as a method.
#[doc(hidden)]
pub struct AsMethod<T>(PhantomData<fn(&T)>);

/// Marks a menu given as a method that takes the place of the press.
#[doc(hidden)]
pub struct AsMethodAtPress<T>(PhantomData<fn(&T)>);

impl<C> IntoMenuSource<C, AsValue> for Menu<C> {
    fn into_source(self) -> MenuArg {
        MenuArg(MenuInner::Items(Rc::new(self.specs)))
    }
}

impl<C, T, F> IntoMenuSource<C, AsMethod<T>> for F
where
    T: Component<Command = C>,
    F: Fn(&T) -> Menu<C> + 'static,
{
    fn into_source(self) -> MenuArg {
        let source = Method { method: move |owner: &T| self(owner).specs, _owner: PhantomData };
        MenuArg(MenuInner::Method(Rc::new(source)))
    }
}

impl<C, T, F> IntoMenuSource<C, AsMethodAtPress<T>> for F
where
    T: Component<Command = C>,
    F: Fn(&T, Option<Point>) -> Menu<C> + 'static,
{
    fn into_source(self) -> MenuArg {
        let build = Rc::new(self);
        MenuArg(MenuInner::AtPress(Rc::new(move |press| {
            let build = Rc::clone(&build);
            let method = move |owner: &T| build(owner, press).specs;
            Rc::new(Method { method, _owner: PhantomData })
        })))
    }
}

impl MenuArg {
    /// A menu of `items`, for a control of DukUI's whose items have labels
    /// of their own.
    pub(crate) fn from_items(items: Vec<super::spec::Spec>) -> MenuArg {
        MenuArg(MenuInner::Items(Rc::new(items)))
    }

    /// A menu whose entries `source` builds each time it opens, for an
    /// element of the window's own that knows them only once it is laid
    /// out, as a command bar's More menu does.
    pub(crate) fn from_source(source: Rc<dyn super::spec::MenuSource>) -> MenuArg {
        MenuArg(MenuInner::Method(source))
    }

    /// The menu that `spec` opens from another menu, as one of its own.
    pub(crate) fn of_submenu(spec: &Spec) -> Option<MenuArg> {
        Some(MenuArg(match spec {
            Spec::Submenu { items, .. } => MenuInner::Items(Rc::clone(items)),
            Spec::Lazy { source, .. } => MenuInner::Method(Rc::clone(source)),
            _ => return None,
        }))
    }

    fn entries(&self) -> Entries {
        self.entries_at(None)
    }

    /// The entries of a menu that was asked for with a press at `press`.
    fn entries_at(&self, press: Option<Point>) -> Entries {
        match &self.0 {
            MenuInner::Items(items) => Entries::Items(Rc::clone(items)),
            MenuInner::Method(source) => Entries::Source(Rc::clone(source)),
            MenuInner::AtPress(source_at) => Entries::Source(source_at(press)),
        }
    }

    /// Whether the view built it with no entries, so that nothing of it
    /// opens and a press that asks for it is the parent's.
    fn is_empty(&self) -> bool {
        matches!(&self.0, MenuInner::Items(items) if items.is_empty())
    }

    /// The menu with Show Details after its entries.
    fn with_details(&self) -> MenuArg {
        let details = [Spec::Separator, Spec::Details { path: None }];
        MenuArg(match &self.0 {
            MenuInner::Items(items) => {
                MenuInner::Items(Rc::new(items.iter().cloned().chain(details).collect()))
            }
            MenuInner::Method(source) => {
                MenuInner::Method(Rc::new(WithDetails { source: Rc::clone(source) }))
            }
            MenuInner::AtPress(source_at) => {
                let source_at = Rc::clone(source_at);
                MenuInner::AtPress(Rc::new(move |press| {
                    Rc::new(WithDetails { source: source_at(press) })
                }))
            }
        })
    }

    fn offers(&self) -> Vec<Act> {
        match &self.0 {
            MenuInner::Items(items) => offers(&[items.as_slice()]),
            MenuInner::Method(_) | MenuInner::AtPress(_) => Vec::new(),
        }
    }
}

/// A component's menu method, and Show Details after what it builds.
struct WithDetails {
    source: Rc<dyn super::spec::MenuSource>,
}

impl super::spec::MenuSource for WithDetails {
    fn owner_type(&self) -> &'static str {
        self.source.owner_type()
    }

    fn build(&self, owner: &dyn Any) -> Option<Vec<Spec>> {
        let mut specs = self.source.build(owner)?;
        specs.extend([Spec::Separator, Spec::Details { path: None }]);
        Some(specs)
    }
}

impl Clone for MenuArg {
    fn clone(&self) -> MenuArg {
        MenuArg(match &self.0 {
            MenuInner::Items(items) => MenuInner::Items(Rc::clone(items)),
            MenuInner::Method(source) => MenuInner::Method(Rc::clone(source)),
            MenuInner::AtPress(source_at) => MenuInner::AtPress(Rc::clone(source_at)),
        })
    }
}

/// What a button that opens a menu shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Its label and an arrow on a button's face.
    Button,
    /// Its label and a triangle on an option's face.
    Option,
    /// The same in a command bar, no wider than it has to be, with this icon
    /// before the label or, when `bare`, in its place, and a face only under
    /// the pointer and while its menu is open.
    InBar { icon: Option<&'static str>, bare: bool },
    /// Three dots alone, flat.
    Dots,
}

/// A button that opens a menu (section 12).
pub struct PopupButton<C> {
    label: Text,
    menu: MenuArg,
    split: Option<Act>,
    shape: Shape,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

impl<C> PopupButton<C> {
    /// Shows the button as an option of what a button beside it does, round at
    /// its ends like `toggle(..).as_option()`: one that has more than two
    /// values, which its menu offers. A split button acts itself and stays
    /// square.
    #[must_use]
    pub fn as_option(mut self) -> PopupButton<C> {
        if self.split.is_none() {
            self.shape = Shape::Option;
        }
        self
    }
}

/// A button of `shape` labeled `label` that opens `menu`.
#[track_caller]
fn button_of<C>(label: impl Into<Text>, menu: MenuArg, shape: Shape) -> PopupButton<C> {
    PopupButton {
        label: label.into(),
        menu,
        split: None,
        shape,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

/// A flat button as an entry of a command bar, with `icon` before its label
/// or, when `bare` and there is one, in its place.
#[track_caller]
pub(crate) fn bar_menu_button<C>(
    label: Text,
    icon: Option<&'static str>,
    bare: bool,
    menu: MenuArg,
) -> PopupButton<C> {
    button_of(label, menu, Shape::InBar { icon, bare })
}

/// A flat button that shows three dots, and no arrow, and reads as
/// `label`: a breadcrumb's fold, which stands for the places it holds and
/// reads as "Earlier places". The dots are drawn, not set in the font,
/// which may have no ellipsis.
pub(crate) fn fold_menu_button<C>(label: impl Into<Text>, menu: MenuArg) -> PopupButton<C> {
    button_of(label, menu, Shape::Dots)
}

/// A button labeled `label` that opens `menu`, a [`Menu`] or a method of
/// the component that builds one when it opens.
#[track_caller]
pub fn menu_button<C, M>(
    label: impl Into<Text>,
    menu: impl IntoMenuSource<C, M>,
) -> PopupButton<C> {
    PopupButton {
        label: label.into(),
        menu: menu.into_source(),
        split: None,
        shape: Shape::Button,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

/// A button that sends `command` where it is pressed, and opens `menu`
/// from the arrow beside it.
#[track_caller]
pub fn split_button<C, G, M>(command: G, menu: impl IntoMenuSource<C, M>) -> PopupButton<C>
where
    C: Uses<G>,
    G: Commands,
{
    let label = label_message(&command as &dyn AnyCommand);
    PopupButton {
        label,
        menu: menu.into_source(),
        split: Some(Act::new(Rc::new(command), C::route())),
        shape: Shape::Button,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C> IntoElement<C> for PopupButton<C> {
    fn into_element(self) -> Element<C> {
        let mut acts = self.menu.offers();
        acts.extend(self.split.clone());
        let kind =
            ButtonKind { label: self.label, menu: self.menu, split: self.split, shape: self.shape };
        let is_option = kind.shape == Shape::Option;
        let element = with_offers(kind, acts).made(self.made);
        if is_option { element.modified(|m| m.ring = Some(Outline::Capsule)) } else { element }
    }
}

#[derive(Clone)]
struct ButtonKind {
    label: Text,
    menu: MenuArg,
    split: Option<Act>,
    shape: Shape,
}

impl ElementKind for ButtonKind {
    fn name(&self) -> &'static str {
        if self.split.is_some() { "split_button" } else { "menu_button" }
    }

    fn tooltip(&self) -> Option<Text> {
        matches!(self.shape, Shape::InBar { bare: true, .. }).then(|| self.label.clone())
    }

    fn command(&self) -> Option<&Act> {
        self.split.as_ref()
    }

    fn shows_label(&self) -> bool {
        true
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let shown = match &self.split {
            Some(act) => Shown::of(cx.env, act),
            None => Shown { available: true, reason: None },
        };
        Box::new(ButtonWidget {
            kind: self.clone(),
            shell: Shell::default(),
            touch: Touch::default(),
            arrow: Touch::default(),
            text: None,
            icon: None,
            icon_side: 0.0,
            label: String::new(),
            shown,
            translations: Rc::clone(&cx.env.translations),
            size: Size::default(),
        })
    }
}

struct ButtonWidget {
    kind: ButtonKind,
    shell: Shell,
    /// The main part of a split button, or the whole of a menu button.
    touch: Touch,
    /// The arrow of a split button.
    arrow: Touch,
    text: Option<Arc<Laid>>,
    /// The icon in a command bar, if the set has it, and how large it is.
    icon: Option<&'static str>,
    icon_side: f64,
    label: String,
    shown: Shown,
    translations: Rc<Translations>,
    size: Size,
}

impl ButtonWidget {
    fn arrow_width() -> f64 {
        ARROW
    }

    /// Where the arrow is: all of a menu button's width is its own.
    fn on_arrow(&self, point: Point, rtl: bool) -> bool {
        if self.kind.split.is_none() {
            return true;
        }
        let edge = Self::arrow_width();
        if rtl { point.x <= edge } else { point.x >= self.size.width - edge }
    }

    fn open_menu(&mut self) {
        self.shell.open(self.kind.menu.entries(), &self.translations);
    }
}

impl AnyWidget for ButtonWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ButtonKind>() else { return };
        let label = cx.env.text(&kind.label);
        let changed = kind.shape != self.kind.shape
            || label != self.label
            || match (&kind.split, &self.kind.split) {
                (Some(new), Some(old)) => !same_act(new, old),
                (None, None) => false,
                _ => true,
            };
        self.kind = kind.clone();
        self.translations = Rc::clone(&cx.env.translations);
        self.label = label;
        if let Some(act) = &kind.split {
            self.shown = Shown::of(cx.env, act);
        }
        if let Some(panel) = &mut self.shell.panel {
            panel.replace(self.kind.menu.entries(), &self.translations);
        }
        if changed || self.text.is_none() {
            cx.relayout();
        }
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let (tokens, size) = (cx.inherited.tokens, cx.control_size());
        let (height, style) = if self.kind.shape == Shape::Option {
            (option_height(tokens, size), TextStyle::caption())
        } else {
            (control_height(tokens, size), TextStyle::body())
        };
        if self.label.is_empty() {
            self.label = cx.env().text(&self.kind.label);
        }
        if self.kind.shape == Shape::Dots {
            let width = 3.0 * DOT + 2.0 * DOT_GAP + 2.0 * DOTS_PADDING;
            self.size = room.fit(Size::new(width, height));
            return self.size;
        }
        let laid = cx.line(&self.label, &style, None);
        let words = laid.size().width;
        let width = match self.kind.shape {
            Shape::InBar { icon, bare } => {
                self.icon = icon.filter(|name| cx.env().icons.get(name).is_some());
                self.icon_side = cx.icon_size();
                match self.icon {
                    Some(_) if bare => 2.0 * BAR_PADDING + self.icon_side + BAR_ARROW,
                    Some(_) => 2.0 * BAR_PADDING + self.icon_side + ICON_GAP + words + BAR_ARROW,
                    None => 2.0 * BAR_PADDING + words + BAR_ARROW,
                }
            }
            Shape::Option => words + 2.0 * PADDING + BAR_ARROW,
            Shape::Button | Shape::Dots => {
                (words + 2.0 * PADDING + ARROW).max(cx.token_size("control-size.button-width"))
            }
        };
        self.text = Some(laid);
        self.size = room.fit(Size::new(width, height));
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let open = self.shell.is_open();
        let face = |touch: Touch| if open { Face::Pressed } else { touch.face() };
        let edge = Self::arrow_width();
        let available = self.shown.available;
        // The words' and the arrow's, which are on two faces when split.
        let mut inks = [face(self.touch); 2].map(|face| face_ink(cx, face, available));
        let arrow_left = from_start(bounds, direction, bounds.width() - edge, edge);
        if self.kind.split.is_some() {
            let main_left = from_start(bounds, direction, 0.0, bounds.width() - edge);
            let main = Rect::new(
                Point::new(main_left, bounds.top()),
                Size::new(bounds.width() - edge, bounds.height()),
            );
            let arrow =
                Rect::new(Point::new(arrow_left, bounds.top()), Size::new(edge, bounds.height()));
            button_face(cx, painter, main, face(self.touch), Emphasis::Plain);
            button_face(cx, painter, arrow, face(self.arrow), Emphasis::Plain);
            inks[1] = face_ink(cx, face(self.arrow), available);
        } else if self.kind.shape != Shape::Button {
            let state =
                LookState { hovered: self.touch.hovered, selected: open, ..LookState::default() };
            if self.kind.shape == Shape::Option {
                option_face(cx, painter, bounds, state);
            } else {
                cx.item(painter, state, bounds);
            }
            if available {
                inks = [cx.item_ink(state); 2];
            }
        } else {
            button_face(cx, painter, bounds, face(self.touch), Emphasis::Plain);
        }
        if self.kind.shape == Shape::Dots {
            let middle = bounds.center();
            for at in [-1.0, 0.0, 1.0] {
                let x = middle.x + at * (DOT + DOT_GAP) - DOT / 2.0;
                let place = Rect::new(Point::new(x, middle.y - DOT / 2.0), Size::new(DOT, DOT));
                painter.fill(&RoundedRect::new(place, DOT / 2.0), inks[0]);
            }
            return;
        }
        // Where the label starts, and how far the arrow's middle is from the
        // end.
        let (mut start, arrow_from_end) = match self.kind.shape {
            Shape::InBar { .. } => (BAR_PADDING, BAR_PADDING + 3.5),
            Shape::Option => (PADDING, PADDING + 3.5),
            Shape::Button | Shape::Dots => (PADDING, edge / 2.0),
        };
        if let Some(icon) = self.icon {
            paint_icon(cx, painter, icon, at_start(bounds, direction, start, self.icon_side));
            start += self.icon_side + ICON_GAP;
        }
        let bare =
            self.icon.is_some() && matches!(self.kind.shape, Shape::InBar { bare: true, .. });
        if let Some(laid) = self.text.as_ref().filter(|_| !bare) {
            let x = from_start(bounds, direction, start, laid.size().width);
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            laid.paint(painter, Point::new(x, top), inks[0], Antialias::Gray);
        }
        let middle = from_start(bounds, direction, bounds.width() - arrow_from_end, 0.0);
        let middle = Point::new(middle, bounds.center().y);
        if self.kind.shape != Shape::Button {
            return paint_triangle(painter, middle, false, inks[1]);
        }
        let mut chevron = Path::new();
        chevron.move_to(Point::new(middle.x - 3.5, middle.y - 1.5));
        chevron.line_to(Point::new(middle.x, middle.y + 2.0));
        chevron.line_to(Point::new(middle.x + 3.5, middle.y - 1.5));
        let style = StrokeStyle::new(1.5).cap(Cap::Round).join(Join::Round);
        painter.stroke(&chevron, inks[1], &style);
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn passes_focus_on(&self) -> bool {
        matches!(self.kind.shape, Shape::InBar { .. })
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        self.shell.surface(None, true)
    }

    fn menu_ask(&self) -> Option<Ask> {
        self.shell.ask()
    }

    fn menu_give(&mut self, specs: Vec<Spec>) {
        self.shell.give(specs, &self.translations);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let rtl = cx.direction() == Direction::RightToLeft;
        self.shell.rtl = rtl;
        match event {
            Event::Popup(PopupEvent::Dismiss) => {
                self.shell.close();
                cx.relayout();
                return Handled::Yes;
            }
            Event::Key(key) if key.phase() == KeyPhase::Down => {
                let down = matches!(key.key(), Key::Named(Named::Down)) && key.modifiers().alt;
                if down {
                    self.open_menu();
                    cx.relayout();
                    return Handled::Yes;
                }
            }
            Event::Action(Action::Expand) => {
                self.open_menu();
                cx.relayout();
                return Handled::Yes;
            }
            _ => {}
        }
        let on_arrow = event.position().is_some_and(|point| self.on_arrow(point, rtl));
        let touch = if on_arrow { &mut self.arrow } else { &mut self.touch };
        let Some(touched) = touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            match (&self.kind.split, on_arrow) {
                (Some(act), false) if self.shown.available => cx.send(act.clone()),
                (Some(_), false) => {
                    if let Some(reason) = &self.shown.reason {
                        cx.announce(reason.clone());
                    }
                }
                _ => {
                    if self.shell.is_open() {
                        self.shell.close();
                    } else {
                        self.open_menu();
                    }
                }
            }
            cx.relayout();
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::PopupButton);
        node.set_name(Text::from(self.label.clone()));
        if !matches!(self.kind.shape, Shape::Dots | Shape::InBar { bare: true, .. }) {
            node.show_name();
        }
        node.set_state(if self.shell.is_open() { State::Expanded } else { State::Collapsed });
        node.add_action(Action::Expand);
        // The arrow opens the menu though the button's own command cannot
        // run, so the node says why and still expands.
        if self.kind.split.is_some() {
            match &self.shown.reason {
                Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
                _ => node.add_action(Action::Default),
            }
        }
    }
}

// ----------------------------------------------------------- context menus

/// Opens `menu` as the context menu of `element` (section 16.6).
///
/// The menu ends with Show Details, which the window drops when the
/// element has no hover card.
pub(crate) fn context_menu_of<C>(element: Element<C>, menu: &MenuArg) -> Element<C> {
    // A form reads the label off the element, which is now this wrapper.
    let form_label = match &element.node.kind {
        Kind::Widget(kind) => label_of(&element.node, &**kind),
        _ => None,
    };
    let kind = ContextKind {
        menu: menu.with_details(),
        empty: menu.is_empty(),
        form_label,
        on_nothing: None,
    };
    let mut wrapper = Element::new(Kind::Widget(Rc::new(kind)), vec![element], false);
    Rc::make_mut(&mut wrapper.node).offers = menu.offers();
    wrapper
}

/// Opens `menu` for a press on the part of `element`, a collection, where
/// it has no items: `on_nothing` holds, as the collection says of each
/// press of the secondary button before the menu hears it, whether that
/// was on nothing. Keys and the reader ask for the menu of the item they
/// are on, never for this one.
pub(crate) fn empty_menu_of<C>(
    element: Element<C>,
    menu: MenuArg,
    on_nothing: Rc<Cell<bool>>,
) -> Element<C> {
    let offers = menu.offers();
    let (empty, on_nothing) = (menu.is_empty(), Some(on_nothing));
    let kind = ContextKind { menu, empty, form_label: None, on_nothing };
    let mut wrapper = Element::new(Kind::Widget(Rc::new(kind)), vec![element], false);
    Rc::make_mut(&mut wrapper.node).offers = offers;
    wrapper
}

#[derive(Clone)]
struct ContextKind {
    menu: MenuArg,
    /// Whether nothing opens: the view had no entries for it now.
    empty: bool,
    /// The label of the control it wraps.
    form_label: Option<Text>,
    /// For the menu of a collection's empty part: whether the last press
    /// of the secondary button was on nothing.
    on_nothing: Option<Rc<Cell<bool>>>,
}

impl ElementKind for ContextKind {
    fn name(&self) -> &'static str {
        "context_menu"
    }

    fn wraps(&self) -> bool {
        true
    }

    fn form_label(&self) -> Option<Text> {
        self.form_label.clone()
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ContextWidget {
            kind: self.clone(),
            shell: Shell::default(),
            at: Rect::default(),
            below: false,
            press: None,
            size: Size::default(),
            translations: Rc::clone(&cx.env.translations),
        })
    }
}

struct ContextWidget {
    kind: ContextKind,
    shell: Shell,
    /// The point the menu was asked at, or what it was asked for by key,
    /// from the widget's corner.
    at: Rect,
    /// Whether the menu opens below `at`, or above it where there is no
    /// room, as one asked by key does, and not at its corner.
    below: bool,
    /// The press that asked for the menu; none for a key or the reader.
    press: Option<Point>,
    size: Size,
    translations: Rc<Translations>,
}

impl ContextWidget {
    /// What a menu asked by key opens at, and whether below it: what has the
    /// focus inside (a list's row), else the element. In an area, as a list
    /// with no row chosen is, it opens at the top: below one there is seldom
    /// room, and over it are the window's own controls.
    fn keyed_at(&self, cx: &EventCx<'_>) -> (Rect, bool) {
        let at = cx.target().unwrap_or_else(|| Rect::new(Point::default(), self.size));
        (at, at.height() <= AREA)
    }
}

/// Whether `event` asks for the menu of what it reaches: a press of the
/// secondary button, the Menu key, Shift+F10 or the reader's action.
pub(super) fn asks_for_menu(event: &Event) -> bool {
    match event {
        Event::Pointer(pointer) => {
            pointer.phase() == PointerPhase::Down
                && pointer.button() == Some(PointerButton::Secondary)
        }
        Event::Key(key) if key.phase() == KeyPhase::Down => {
            let held = key.modifiers();
            // Shift+F10 is the chord; with Ctrl, Alt or Super held it is
            // another command's.
            let shifted = matches!(key.key(), Key::Named(Named::F(10)))
                && held.shift
                && !(held.control || held.alt || held.logo || held.alt_graph);
            matches!(key.key(), Key::Named(Named::ContextMenu)) || shifted
        }
        Event::Action(action) => *action == Action::ShowMenu,
        _ => false,
    }
}

impl AnyWidget for ContextWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ContextKind>() else { return };
        if self.kind.empty != kind.empty {
            // The reader offers the menu on what it is around.
            cx.accessibility_changed();
        }
        self.kind = kind.clone();
        self.translations = Rc::clone(&cx.env.translations);
        if let Some(panel) = &mut self.shell.panel {
            panel.replace(self.kind.menu.entries_at(self.press), &self.translations);
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if cx.len() == 0 {
            return room.fit(Size::default());
        }
        let size = cx.measure(0, room);
        cx.place(0, Point::new(0.0, 0.0), size);
        self.size = size;
        size
    }

    fn baseline(&self) -> Option<f64> {
        None
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let press = self.press.map(|at| at + (cx.bounds().origin - Point::default()));
        cx.paint_children_with_menu(self.shell.is_open(), press, painter);
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        self.shell.surface(Some(self.at), self.below)
    }

    fn opens_menu(&self) -> bool {
        !self.kind.empty
    }

    fn menu_ask(&self) -> Option<Ask> {
        self.shell.ask()
    }

    fn menu_give(&mut self, specs: Vec<Spec>) {
        self.shell.give(specs, &self.translations);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        self.shell.rtl = cx.direction() == Direction::RightToLeft;
        let asked = match event {
            Event::Popup(PopupEvent::Dismiss) => {
                self.shell.close();
                cx.relayout();
                return Handled::Yes;
            }
            Event::Pointer(pointer) if asks_for_menu(event) => {
                Some((Rect::new(pointer.position(), Size::default()), false))
            }
            Event::Key(_) | Event::Action(_) if asks_for_menu(event) => Some(self.keyed_at(cx)),
            Event::MenuAt(at) => Some((Rect::new(*at, Size::default()), false)),
            _ => None,
        };
        let pressed = matches!(event, Event::Pointer(_) | Event::MenuAt(_));
        let wanted = match &self.kind.on_nothing {
            Some(on_nothing) => pressed && on_nothing.get(),
            None => true,
        };
        let Some(asked) = asked.filter(|_| wanted && !self.kind.empty) else {
            return Handled::No;
        };
        (self.at, self.below) = asked;
        self.press = pressed.then_some(self.at.origin);
        self.shell.open(self.kind.menu.entries_at(self.press), &self.translations);
        cx.relayout();
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if !self.kind.empty && self.kind.on_nothing.is_none() {
            node.add_action(Action::ShowMenu);
        }
    }
}
