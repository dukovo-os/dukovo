// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `pages(&self.path, make, Self::page)`: a stack of pages the person moves
//! through, built from the app's own path (section 11.9 of the design).
//!
//! The stack is a deferred view (`deferred.rs`): the window host calls the
//! component's `page` method for the page shown and the one below it,
//! never for the rest. A page is a [`Page`]: a title, content, and the
//! actions at the end of its header. The header holds Back, and Forward
//! after a Back, with the actions on one row and the title as a heading
//! on a row of its own, and is a toolbar for the screen reader; the page
//! is a group named by its title, on the window's background.
//!
//! Each page on the path is a kept child of the stack (`ElementKind::keeps`
//! with a key made of the page value), so going back finds its widgets,
//! scroll and selection as they were; a page that leaves the path drops
//! them. A new page slides in from the end over the page that was on top,
//! which the stack draws from its stash while the slide runs, and Back
//! slides the page out; with reduce motion on, pages fade instead. The
//! stack clips what slides to its own place. Back and Forward are the
//! stack's offers of `Standard::Back` and `Standard::Forward` on the focus
//! path (Alt+Left and Alt+Right, the menus and the palette), unavailable
//! at the ends; Back is also the header's button, Escape (when nothing
//! inside takes it) and a mouse's back button, each sending `make` with
//! the path one shorter, and Forward the button and the mouse's forward
//! button, sending the path with the page put back.
//!
//! The focus moves into a new page, to its control marked
//! `.initial_focus()` or else its first, and Back returns it to the
//! control that had it on the page below; when it does not land in the
//! page, the screen reader hears the page's title.
//!
//! The pages Back left are kept for each stack, by the deferred node's
//! serial, until the path grows another way. When a page shows the wrong
//! content, compare the path the component holds with the titles the
//! stack's header names.
//!
//! With `.steps(..)` the stack is a flow: the steps (`steps.rs`) stand above
//! it, the pages have no header, and each ends with the buttons of
//! `Page::step_buttons`, whose main one Enter presses. Closing the window
//! and quitting ask first while `.leave_asks(..)` holds a command.

use std::any::Any;
use std::cell::RefCell;
use std::hash::Hash;
use std::marker::PhantomData;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Path, Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::gradient::Gradient;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::look::{Emphasis, Shown, Touch, button_face, control_height, face_ink, from_start};
use super::text;
use crate::access::{self, Action, Role};
use crate::arg::CommandArg;
use crate::command::CommandState;
use crate::command::{Commands, SetsValue, Uses};
use crate::deferred::{Ask, DeferredKind, DeferredSource};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::key::ElementKey;
use crate::layout::{Edge, Space};
use crate::motion::Transition;
use crate::render::Painter;
use crate::standard::Standard;
use crate::style::Outline;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Direction, Effect, Event, EventCx, Focus, Handled,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Env;
use crate::{Component, system};

mod steps;

use steps::StepsKind;

/// The most pages of a path the stack keeps the state of: the pages below
/// the last `DEEPEST` of a deeper path drop theirs, while Back and Forward
/// still send the whole path.
const DEEPEST: usize = 64;

/// The most stacks a thread keeps the Forward history of; the one used
/// longest ago goes first.
const MOST_LINES: usize = 64;

/// Room above a header's row of buttons, between the row and the title,
/// below the title and at the header's sides, as sheet 7 draws them.
const HEADER_TOP: f64 = 6.0;
const HEADER_GAP: f64 = 2.0;
const HEADER_FOOT: f64 = 8.0;
const HEADER_SIDE: f64 = 9.0;

/// Room on each side of a navigation button's label.
const PADDING: f64 = 10.0;

/// The least width of the Back button at a flow's page's foot.
const STEP_BUTTON: f64 = 82.0;

/// The chevron of a navigation button: how tall it is and how wide.
const CHEVRON: (f64, f64) = (10.0, 6.0);

/// Describes one page of a stack, which a component's `page` method returns for one value of the
/// path.
pub struct Page<C> {
    title: Text,
    /// The command of the button at a flow's page's foot.
    next: Option<Element<C>>,
    body: Element<C>,
    actions: Vec<Element<C>>,
    header: bool,
}

impl<C> Page<C> {
    /// A page named `title` that shows `body`. The title is the header's
    /// heading, the page's name for the screen reader and what the page
    /// above names its Back button by.
    pub fn new(title: impl Into<Text>, body: impl IntoElement<C>) -> Page<C> {
        Page {
            title: title.into(),
            body: body.into_element(),
            actions: Vec::new(),
            header: true,
            next: None,
        }
    }

    /// Puts `actions` at the end of the header: buttons, as a toolbar
    /// holds them.
    #[must_use]
    pub fn actions(mut self, actions: impl IntoIterator<Item = impl IntoElement<C>>) -> Page<C> {
        self.actions = actions.into_iter().map(IntoElement::into_element).collect();
        self
    }

    /// Ends a page of a flow of steps with its buttons: Back, but on the
    /// first page, and a main button for `command`, which is Next, or on
    /// the last page what the flow does, such as Create. Enter presses it.
    /// While the page is not complete, the component's `command_state` says
    /// why, and the button is dim and says so.
    #[must_use]
    pub fn step_buttons<G: Commands>(mut self, command: G) -> Page<C>
    where
        C: Uses<G>,
    {
        self.next = Some(crate::controls::button(command).primary().into_element());
        self
    }

    /// Whether DukUI draws the header, which is on unless a page draws its
    /// own. Back and Forward still work from the keyboard and the mouse
    /// without it.
    #[must_use]
    pub fn header(mut self, header: bool) -> Page<C> {
        self.header = header;
        self
    }
}

/// Shows the last page of `path` in a stack with a Back button. The first page is the root, which
/// has no Back. `make` gives the command that sets the path, as a value control's does; `page` is a
/// method of the component that holds the view, called with the page value.
///
/// An empty path, as an app's may be before its data loads, shows
/// nothing.
#[track_caller]
pub fn pages<C, G, T, P>(
    path: &[P],
    make: impl Fn(Vec<P>) -> G + 'static,
    page: impl Fn(&T, &P) -> Page<C> + 'static,
) -> Pages<C, T, P>
where
    C: Uses<G> + 'static,
    G: Commands + SetsValue<Vec<P>>,
    T: Component<Command = C>,
    P: CommandArg + Eq + Hash,
{
    let stack = Stack {
        path: path.to_vec(),
        make: Rc::new(move |path| Act::new(Rc::new(make(path)), C::route())),
        page: Rc::new(page),
        flow: None,
        _owner: PhantomData,
    };
    Pages { stack, made: MadeAt::here() }
}

/// A stack of pages, as `pages(path, make, page)` makes it.
pub struct Pages<C, T, P> {
    stack: Stack<C, T, P>,
    /// Where the app's code made it.
    made: MadeAt,
}

impl<C, T, P> Pages<C, T, P> {
    /// Makes the stack a flow of steps, one page of the path for each title
    /// of `titles`, in order. The steps show above the pages, which have no
    /// header, and each page ends with [`Page::step_buttons`].
    #[must_use]
    pub fn steps(mut self, titles: impl IntoIterator<Item = impl Into<Text>>) -> Pages<C, T, P> {
        let titles = titles.into_iter().map(Into::into).collect();
        self.stack.flow.get_or_insert_with(Flow::default).titles = titles;
        self
    }

    /// Has leaving a flow ask first, where `discard` is `Some`: give it
    /// only while leaving would lose something. Closing the window and
    /// quitting the app then ask what `discard`'s `.confirm` message says,
    /// and run it only when the person says yes: it closes the window
    /// itself, where that is what leaving means. A Cancel button of the
    /// app's own asks the same when it holds `discard`, with
    /// `#[command(confirm)]`.
    #[must_use]
    pub fn leave_asks<G: Commands>(mut self, discard: Option<G>) -> Pages<C, T, P>
    where
        C: Uses<G>,
    {
        let act = discard.map(|command| {
            let mut act = Act::new(Rc::new(command), C::route());
            act.ask = true;
            act
        });
        self.stack.flow.get_or_insert_with(Flow::default).leave = act;
        self
    }
}

impl<C, T, P> IntoElement<C> for Pages<C, T, P>
where
    C: 'static,
    T: Component<Command = C>,
    P: CommandArg + Eq + Hash,
{
    fn into_element(self) -> Element<C> {
        let kind = DeferredKind::new(Rc::new(self.stack));
        let mut element = Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false);
        Rc::make_mut(&mut element.node).made = self.made;
        element
    }
}

/// What makes a stack a flow of steps.
#[derive(Clone, Default)]
struct Flow {
    /// The title of each step, in order.
    titles: Rc<[Text]>,
    /// The command that leaves the flow, which asks first, while something
    /// would be lost.
    leave: Option<Act>,
}

/// A component's method that makes the page of a path's value.
type PageMethod<C, T, P> = Rc<dyn Fn(&T, &P) -> Page<C>>;

/// The stack as a deferred node's source.
struct Stack<C, T, P> {
    path: Vec<P>,
    make: Rc<dyn Fn(Vec<P>) -> Act>,
    page: PageMethod<C, T, P>,
    flow: Option<Flow>,
    _owner: PhantomData<fn(&T)>,
}

thread_local! {
    /// The longest path each stack has had that its current one is the
    /// start of, by the serial of the stack's deferred node, the one used
    /// last at the end: what Forward goes along.
    static LINES: RefCell<Vec<(u64, Box<dyn Any>)>> = const { RefCell::new(Vec::new()) };
}

/// The pages Forward puts back after `path` in the stack whose deferred
/// node is numbered `stack`, in order. A path that is not the start of
/// the line the stack has had begins a new line, so a page pushed after
/// a Back ends the Forward history. A stack not shown yet has none.
pub(crate) fn ahead<P: Clone + PartialEq + 'static>(stack: Option<u64>, path: &[P]) -> Vec<P> {
    let Some(stack) = stack else { return Vec::new() };
    LINES.with_borrow_mut(|lines| {
        let kept = lines.iter().position(|(serial, _)| *serial == stack);
        let mut line = kept.map(|at| lines.remove(at).1).and_then(|line| line.downcast().ok());
        let line: &mut Vec<P> = line.get_or_insert_with(|| Box::new(Vec::new()));
        if !line.starts_with(path) {
            *line = path.to_vec();
        }
        let ahead = line[path.len()..].to_vec();
        if lines.len() >= MOST_LINES {
            lines.remove(0);
        }
        lines.push((stack, Box::new(std::mem::take(line))));
        ahead
    })
}

/// The key of the page at `index` of `path`: its value, and which of the
/// equal pages before it it is.
fn key_of<P: Clone + Eq + Hash + std::fmt::Debug + 'static>(
    path: &[P],
    index: usize,
) -> ElementKey {
    let before = path[..index].iter().filter(|page| **page == path[index]).count();
    ElementKey::new((path[index].clone(), before))
}

impl<C, T, P> DeferredSource for Stack<C, T, P>
where
    C: 'static,
    T: Component<Command = C>,
    P: CommandArg + Eq + Hash,
{
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any, ask: &Ask) -> Option<Rc<Node>> {
        let owner = owner.downcast_ref::<T>()?;
        let forward = ahead(ask.serial, &self.path).into_iter().next();
        let page = |page: &P| (self.page)(owner, page);
        Some(flow_node(&self.path, forward, &*self.make, &page, self.flow.as_ref()))
    }

    fn rebuild(&self, _used: &Ask, _now: crate::layout::Size) -> bool {
        false
    }
}

/// The node of a stack over `path`: the page `page_of` makes for its last
/// value and the title of the one below. `forward` is the page Forward puts
/// back, and `make` gives the command that sets the path. An empty path
/// is a stack with no page.
pub(crate) fn stack_node<C, P>(
    path: &[P],
    forward: Option<P>,
    make: &dyn Fn(Vec<P>) -> Act,
    page_of: &dyn Fn(&P) -> Page<C>,
) -> Rc<Node>
where
    C: 'static,
    P: Clone + Eq + Hash + std::fmt::Debug + 'static,
{
    flow_node(path, forward, make, page_of, None)
}

/// [`stack_node`], with the steps of `flow` above it where there is one.
fn flow_node<C, P>(
    path: &[P],
    forward: Option<P>,
    make: &dyn Fn(Vec<P>) -> Act,
    page_of: &dyn Fn(&P) -> Page<C>,
    flow: Option<&Flow>,
) -> Rc<Node>
where
    C: 'static,
    P: Clone + Eq + Hash + std::fmt::Debug + 'static,
{
    let Some(shown) = path.len().checked_sub(1) else {
        let kind = StackKind {
            keys: Vec::new(),
            title: None,
            content: 0,
            back: None,
            forward: None,
            next: None,
            leave: None,
        };
        return Element::<C>::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
            .clip(Outline::Rect)
            .node;
    };
    let mut page = page_of(&path[shown]);
    let next = page.next.as_ref().and_then(|button| match &button.node.kind {
        Kind::Widget(kind) => kind.command().cloned(),
        Kind::Empty | Kind::Part(_) => None,
    });
    // The steps name the pages of a flow and its buttons go back.
    let titles = flow.map(|flow| Rc::clone(&flow.titles)).filter(|titles| !titles.is_empty());
    page.header &= titles.is_none();
    let below = shown.checked_sub(1).map(|index| page_of(&path[index]).title);
    let back = below.as_ref().map(|_| make(path[..shown].to_vec()));
    let forward = forward.map(|next| {
        let mut path = path.to_vec();
        path.push(next);
        make(path)
    });
    let from = path.len().saturating_sub(DEEPEST);
    let keys: Vec<ElementKey> = (from..=shown).map(|index| key_of(path, index)).collect();
    let transition = if system::accessibility().reduce_motion() {
        Transition::Fade
    } else {
        Transition::SlideFrom(Edge::End)
    };
    let content = usize::from(page.header);
    let title = Some(page.title.clone());
    let foot_back = titles.as_ref().and(back.clone());
    let key = key_of(path, shown);
    let page = page_node(page, below, back.clone(), forward.clone(), foot_back).key_node(key);
    let page = Element::<C>::from_rc(page).transition(transition);
    let leave = flow.and_then(|flow| flow.leave.clone());
    let kind = StackKind { keys, title, content, back, forward, next, leave };
    // A page slides within the stack's place, not over its neighbors, as
    // in a split's pane.
    let stack = Element::<C>::new(Kind::Widget(Rc::new(kind)), vec![page], false);
    let stack = stack.clip(Outline::Rect);
    let Some(titles) = titles else { return stack.node };
    let steps = StepsKind { titles, now: shown };
    let steps = Element::<C>::new(Kind::Widget(Rc::new(steps)), Vec::new(), false);
    let flow = FlowKind;
    Element::<C>::new(Kind::Widget(Rc::new(flow)), vec![steps, stack], false).node
}

/// The node of `page`, with the header's buttons for `back` and `forward`.
fn page_node<C>(
    page: Page<C>,
    below: Option<Text>,
    back: Option<Act>,
    forward: Option<Act>,
    foot_back: Option<Act>,
) -> Node {
    let Page { title, body, actions, header, next } = page;
    let mut children = Vec::new();
    if header {
        let mut parts: Vec<Element<C>> = Vec::new();
        if let (Some(act), Some(page)) = (back, below) {
            parts.push(nav_button(Way::Back, act, Some(page)));
        }
        if let Some(act) = forward {
            parts.push(nav_button(Way::Forward, act, None));
        }
        let navs = parts.len();
        parts.extend(actions);
        parts.push(text(title.clone()).heading().single_line().into_element());
        children.push(Element::new(Kind::Widget(Rc::new(HeaderKind { navs })), parts, false));
    }
    children.push(body);
    let foot = next.is_some();
    if let Some(next) = next {
        let mut buttons = Vec::new();
        if let Some(act) = foot_back {
            buttons.push(nav_button(Way::StepBack, act, None));
        }
        buttons.push(next);
        children.push(Element::new(Kind::Widget(Rc::new(FootKind)), buttons, false));
    }
    let kind = PageKind { title, header, foot };
    Node::clone(&Element::new(Kind::Widget(Rc::new(kind)), children, false).node)
}

impl Node {
    /// This node, keyed.
    fn key_node(mut self, key: ElementKey) -> Rc<Node> {
        self.key = Some(key);
        Rc::new(self)
    }
}

#[track_caller]
fn nav_button<C>(way: Way, act: Act, page: Option<Text>) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(NavKind { way, act, page })), Vec::new(), false)
}

/// The stack: one child, the page shown, with the pages below it kept.
#[derive(Clone)]
struct StackKind {
    /// The keys of the pages kept, the one shown last.
    keys: Vec<ElementKey>,
    /// The title of the page shown, which the screen reader hears when the
    /// focus does not move into the page.
    title: Option<Text>,
    /// The index, among the page's children, of its content: 1 after a
    /// header, else 0.
    content: usize,
    back: Option<Act>,
    forward: Option<Act>,
    /// The command of a flow's main button, which Enter presses.
    next: Option<Act>,
    /// The command that leaves a flow with something to lose.
    leave: Option<Act>,
}

impl ElementKind for StackKind {
    fn name(&self) -> &'static str {
        "pages"
    }

    fn keeps(&self) -> Option<&[ElementKey]> {
        Some(&self.keys)
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(StackWidget { kind: self.clone(), under: None })
    }
}

struct StackWidget {
    kind: StackKind,
    /// The page that was on top when the one shown came, which the stack
    /// draws under it while it slides in.
    under: Option<ElementKey>,
}

impl AnyWidget for StackWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<StackKind>() else { return };
        let shown = |kind: &StackKind| kind.keys.last().cloned();
        let was = shown(&self.kind);
        if shown(kind) != was {
            // A page the stack had is a Back, which returns the focus to
            // where it was in that page.
            let back = shown(kind).filter(|key| self.kind.keys.contains(key));
            self.under = was.filter(|key| kind.keys.contains(key));
            let (content, title) = (kind.content, kind.title.clone());
            cx.effects.push(Effect::FocusPage { back, content, title });
        }
        self.kind = kind.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        // An axis nothing bounds, as a scroll's length, takes the page's
        // size there.
        let all = |most: f64| if most.is_finite() { most } else { 0.0 };
        let least = room.fit(Size::new(all(room.max.width), all(room.max.height)));
        if cx.len() == 0 {
            return least;
        }
        let page = cx.measure(0, Constraints { min: least, max: room.max });
        cx.place(0, Point::new(0.0, 0.0), page);
        room.fit(page)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if let Some(under) = &self.under
            && cx.moving(0)
        {
            cx.paint_stashed(under, painter);
        }
        cx.paint_children(painter);
    }

    fn wants_window(&self) -> bool {
        self.kind.leave.is_some()
    }

    fn close_guard(&self) -> Option<Act> {
        self.kind.leave.clone()
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        if self.kind.keys.is_empty() {
            return Vec::new();
        }
        let state = |act: &Option<Act>, reason: &'static str| match act {
            Some(_) => CommandState::available(),
            None => CommandState::unavailable(Text::message(reason)),
        };
        vec![
            (Standard::Back, state(&self.kind.back, "dukui-pages-first")),
            (Standard::Forward, state(&self.kind.forward, "dukui-pages-last")),
        ]
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let act = match event {
            Event::Standard(Standard::Back) => self.kind.back.as_ref(),
            Event::Standard(Standard::Forward) => self.kind.forward.as_ref(),
            Event::Key(key) if key.phase() == KeyPhase::Down => {
                let held = key.modifiers();
                let plain = !held.alt && !held.control && !held.shift && !held.logo;
                match key.key() {
                    Key::Named(Named::Escape) if plain => self.kind.back.as_ref(),
                    // A button that is dim stays unsent: the runtime
                    // refuses what its command's state does.
                    Key::Named(Named::Enter) if plain => self.kind.next.as_ref(),
                    _ => None,
                }
            }
            Event::Pointer(pointer) if pointer.phase() == PointerPhase::Down => {
                match pointer.button() {
                    Some(PointerButton::Back) => self.kind.back.as_ref(),
                    Some(PointerButton::Forward) => self.kind.forward.as_ref(),
                    _ => None,
                }
            }
            _ => None,
        };
        let Some(act) = act else { return Handled::No };
        cx.send(act.clone());
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// A flow: its steps and, in the room below, its stack.
#[derive(Clone)]
struct FlowKind;

impl ElementKind for FlowKind {
    fn name(&self) -> &'static str {
        "flow"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(FlowWidget)
    }
}

struct FlowWidget;

impl AnyWidget for FlowWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { 0.0 };
        let steps = cx.measure(0, Constraints::loose(Size::new(room.max.width, f64::INFINITY)));
        cx.place(0, Point::new(0.0, 0.0), steps);
        let fills = room.max.height.is_finite();
        let left = if fills { (room.max.height - steps.height).max(0.0) } else { 0.0 };
        let own = Constraints {
            min: Size::new(width.max(steps.width), left),
            max: Size::new(room.max.width, if fills { left } else { f64::INFINITY }),
        };
        let stack = cx.measure(1, own);
        cx.place(1, Point::new(0.0, steps.height), stack);
        room.fit(Size::new(stack.width.max(steps.width), steps.height + stack.height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// The foot of a flow's page: Back and the main button, at its end.
#[derive(Clone)]
struct FootKind;

impl ElementKind for FootKind {
    fn name(&self) -> &'static str {
        "step_buttons"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(FootWidget)
    }
}

struct FootWidget;

impl AnyWidget for FootWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let gap = cx.space(Space::Related);
        let width = if room.max.width.is_finite() { room.max.width } else { 0.0 };
        let loose = Constraints::loose(Size::new(width, f64::INFINITY));
        let sizes: Vec<Size> = (0..cx.len()).map(|index| cx.measure(index, loose)).collect();
        let row = sizes.iter().fold(0.0_f64, |row, size| row.max(size.height));
        let mut end = width - HEADER_SIDE;
        for (index, size) in sizes.iter().enumerate().rev() {
            end -= size.width;
            cx.place(index, Point::new(end, HEADER_FOOT), *size);
            end -= gap;
        }
        room.fit(Size::new(width, row + 2.0 * HEADER_FOOT))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// A page: its header, when it has one, and its body.
#[derive(Clone)]
struct PageKind {
    title: Text,
    header: bool,
    /// Whether the last child is the foot of a flow's page.
    foot: bool,
}

impl ElementKind for PageKind {
    fn name(&self) -> &'static str {
        "page"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PageWidget { kind: self.clone() })
    }
}

struct PageWidget {
    kind: PageKind,
}

impl AnyWidget for PageWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<PageKind>() {
            let named = kind.title != self.kind.title;
            self.kind = kind.clone();
            if named {
                cx.accessibility_changed();
            }
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let all = |most: f64| if most.is_finite() { most } else { 0.0 };
        let width = all(room.max.width);
        let mut top = 0.0;
        let mut content = 0.0_f64;
        let mut body = 0;
        let mut foot = Size::default();
        let foot_at = cx.len().checked_sub(1).filter(|_| self.kind.foot);
        if let Some(at) = foot_at {
            let wide = Size::new(width, 0.0);
            foot = cx.measure(at, Constraints { min: wide, max: Size::new(width, f64::INFINITY) });
        }
        if self.kind.header {
            let header = cx.measure(
                0,
                Constraints { min: Size::new(width, 0.0), max: Size::new(width, f64::INFINITY) },
            );
            cx.place(0, Point::new(0.0, 0.0), header);
            top = header.height;
            content = header.width;
            body = 1;
        }
        if cx.len() - usize::from(self.kind.foot) > body {
            let taken = top + foot.height;
            let left =
                if room.max.height.is_finite() { (room.max.height - taken).max(0.0) } else { 0.0 };
            let fills = room.max.height.is_finite();
            let own = Constraints {
                min: Size::new(width, if fills { left } else { 0.0 }),
                max: Size::new(room.max.width, if fills { left } else { f64::INFINITY }),
            };
            let size = cx.measure(body, own);
            cx.place(body, Point::new(0.0, top), size);
            top += size.height;
            content = content.max(size.width);
        }
        if let Some(at) = foot_at {
            cx.place(at, Point::new(0.0, top), foot);
            top += foot.height;
        }
        room.fit(Size::new(content.max(width), top))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        // A page hides the one below it while it slides in over it.
        painter.fill(&cx.bounds(), cx.color(Token::Background));
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(self.kind.title.clone());
    }
}

/// A page's header: Back and Forward at the start and the actions at the
/// end of one row, and the title as a heading on a row of its own below,
/// shortened with an ellipsis when it does not fit (sheet 7).
#[derive(Clone)]
struct HeaderKind {
    /// How many children come first, from the start edge: Back and
    /// Forward. The actions follow, and the title is the last child.
    navs: usize,
}

impl ElementKind for HeaderKind {
    fn name(&self) -> &'static str {
        "page_header"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(HeaderWidget { kind: self.clone() })
    }
}

struct HeaderWidget {
    kind: HeaderKind,
}

impl AnyWidget for HeaderWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<HeaderKind>() {
            if kind.navs != self.kind.navs {
                cx.relayout();
            }
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let gap = cx.space(Space::Related);
        let width = if room.max.width.is_finite() { room.max.width } else { 0.0 };
        let inner = (width - 2.0 * HEADER_SIDE).max(0.0);
        let Some(title) = cx.len().checked_sub(1) else { return room.fit(Size::default()) };
        let navs = self.kind.navs.min(title);
        let mut row = control_height(cx.inherited.tokens, cx.control_size());
        // The actions take their room first; Forward and then Back take
        // what is left, so Back names the page below only when it fits.
        let mut left = inner;
        let mut sizes = vec![Size::default(); title];
        for index in (navs..title).chain((0..navs).rev()) {
            let size = cx.measure(index, Constraints::loose(Size::new(left, f64::INFINITY)));
            left = (left - size.width - gap).max(0.0);
            row = row.max(size.height);
            sizes[index] = size;
        }
        let middle = |size: Size| HEADER_TOP + (row - size.height) / 2.0;
        let mut start = HEADER_SIDE;
        for (index, size) in sizes.iter().enumerate().take(navs) {
            cx.place(index, Point::new(start, middle(*size)), *size);
            start += size.width + gap;
        }
        let mut end = width - HEADER_SIDE;
        for (index, size) in sizes.iter().enumerate().skip(navs).rev() {
            end -= size.width;
            cx.place(index, Point::new(end, middle(*size)), *size);
            end -= gap;
        }
        let heading = cx.measure(title, Constraints::loose(Size::new(inner, f64::INFINITY)));
        let below = HEADER_TOP + row + HEADER_GAP;
        cx.place(title, Point::new(HEADER_SIDE, below), heading);
        room.fit(Size::new(width, below + heading.height + HEADER_FOOT))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let shade = Gradient::linear(
            Point::new(0.0, bounds.top()),
            Point::new(0.0, bounds.bottom()),
            [(0.0, cx.color(Token::Background)), (1.0, cx.color(Token::Pane))],
        );
        painter.fill(&bounds, shade);
        let line = Rect::new(
            Point::new(bounds.left(), bounds.bottom() - 1.0),
            Size::new(bounds.width(), 1.0),
        );
        painter.fill(&line, cx.color(Token::Border));
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Toolbar);
    }
}

/// Which way a navigation button goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Back,
    Forward,
    /// Back at the foot of a flow's page, a button like the one beside it.
    StepBack,
}

/// Back or Forward in a header.
#[derive(Clone)]
struct NavKind {
    way: Way,
    act: Act,
    /// The page Back leads to, whose title names the button.
    page: Option<Text>,
}

impl ElementKind for NavKind {
    fn name(&self) -> &'static str {
        "page_button"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.act)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let mut widget = NavWidget {
            kind: self.clone(),
            visible: String::new(),
            spoken: String::new(),
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
        };
        widget.read(cx.env);
        Box::new(widget)
    }
}

struct NavWidget {
    kind: NavKind,
    /// The words on the button when its name does not fit: "Back" or
    /// "Forward".
    visible: String,
    /// The name the screen reader hears, and the words on the button when
    /// they fit: "Back to Network".
    spoken: String,
    shown: Shown,
    touch: Touch,
    text: Option<std::sync::Arc<Laid>>,
}

impl NavWidget {
    fn read(&mut self, env: &Env) {
        let (word, long) = match self.kind.way {
            Way::StepBack => ("dukui-standard-navigate-back", "dukui-standard-navigate-back"),
            Way::Back => ("dukui-standard-navigate-back", "dukui-pages-back-to"),
            Way::Forward => ("dukui-standard-navigate-forward", "dukui-standard-navigate-forward"),
        };
        self.visible = env.text(&Text::message(word));
        self.spoken = match &self.kind.page {
            Some(page) => env.text(&Text::message(long).arg("page", env.text(page))),
            None => self.visible.clone(),
        };
        self.shown = Shown::of(env, &self.kind.act);
    }
}

impl AnyWidget for NavWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<NavKind>() else { return };
        let spoken = self.spoken.clone();
        let (available, reason) = (self.shown.available, self.shown.reason.clone());
        self.kind = kind.clone();
        self.read(cx.env);
        if spoken != self.spoken || available != self.shown.available || reason != self.shown.reason
        {
            cx.accessibility_changed();
        }
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let chevron = if self.kind.way == Way::StepBack { 0.0 } else { CHEVRON.1 + 4.0 };
        let chrome = 2.0 * PADDING + chevron;
        let available = room.max.width.is_finite().then(|| (room.max.width - chrome).max(0.0));
        let named = cx.line(&self.spoken, &TextStyle::body(), None);
        let laid = if available.is_none_or(|most| named.size().width <= most) {
            named
        } else {
            cx.line(&self.visible, &TextStyle::body(), available)
        };
        let width = laid.size().width + chrome;
        self.text = Some(laid);
        let least = if self.kind.way == Way::StepBack { STEP_BUTTON } else { 0.0 };
        room.fit(Size::new(width.max(least), height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let face = if self.shown.available { self.touch.face() } else { super::look::Face::Rest };
        button_face(cx, painter, bounds, face, Emphasis::Plain);
        let Some(laid) = &self.text else { return };
        let direction = cx.direction();
        let color = face_ink(cx, face, self.shown.available);
        // The chevron points the way the button goes: toward the start for
        // Back, and toward the end for Forward.
        if self.kind.way == Way::StepBack {
            let left = bounds.left() + (bounds.width() - laid.size().width) / 2.0;
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            laid.paint(painter, Point::new(left.round(), top), color, Antialias::Gray);
            return;
        }
        let toward_start = (self.kind.way == Way::Back) == (direction == Direction::LeftToRight);
        let (tall, wide) = CHEVRON;
        let (chevron, label) = match self.kind.way {
            Way::Back | Way::StepBack => (PADDING, PADDING + wide + 4.0),
            Way::Forward => (PADDING + laid.size().width + 4.0, PADDING),
        };
        let x = from_start(bounds, direction, chevron, wide);
        let middle = bounds.top() + bounds.height() / 2.0;
        let (near, far) = if toward_start { (x + wide, x) } else { (x, x + wide) };
        let mut path = Path::new();
        path.move_to(Point::new(near, middle - tall / 2.0));
        path.line_to(Point::new(far, middle));
        path.line_to(Point::new(near, middle + tall / 2.0));
        painter.stroke(&path, color, &StrokeStyle::new(1.5));
        let left = from_start(bounds, direction, label, laid.size().width);
        let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
        laid.paint(painter, Point::new(left, top), color, Antialias::Gray);
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated && self.shown.available {
            cx.send(self.kind.act.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(Text::data(&self.spoken));
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "testing"))]
mod golden;

#[cfg(all(test, feature = "testing"))]
mod steps_tests;
