// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The drag session (section 16.4 of the design, `drag.rs`).
//!
//! A press of the primary button over an element with `.drag`, which no
//! widget inside it took for itself (a slider's thumb, a field's
//! selection), becomes a drag once the pointer moves [`START`] logical
//! pixels: the source's method is called with its component, the
//! widgets the press went to are told it was canceled, and the reader
//! hears what is dragged. At each move the host finds the deepest
//! element under the pointer whose `.drop` kinds meet the drag's, the
//! operation from the modifiers held and what both sides allow, and what
//! its `.accepts` method answers to a `DropOffer`, which never holds the
//! data. A release over a place that accepts serves the data once, to
//! that element alone (after the source's `later` task, on the blocking
//! pool), and tells the source the operation; anything else cancels, and
//! the source is told `None`. The drop's command, a spring's and the
//! source's `on_done` go the way a widget's commands go, so one marked
//! `confirm` asks first; a drop whose command asks tells the source and
//! the reader how the drag ended once the person answers.
//!
//! The pointer the press holds reaches the window it was made in alone.
//! So while the app has another window open, windowd is asked to carry
//! the drag ([`Carrier::Desktop`]) as soon as it starts, or as soon as
//! that other window opens: it says which of the app's windows the
//! pointer is over, the one the drag began in included, and offers it to
//! no other program's (ADR 0844). The session goes from window to window
//! with it (`AppHost::drag_over`), waiting in [`AppDrag`] between them,
//! and shows its preview in the one that has it. When a drop
//! goes astray, compare the offers a target's `.accepts` was asked with
//! its answers; the log names a drop whose data could not be made, and a
//! test reads `drag_outcome`.

use std::mem;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use dukui_platform::{
    Button, CursorShape, DragEvent, DropEffect, Platform, PointerEvent, PointerKind, WindowId,
};
use dukui_render::geometry::Rect;

use crate::access::Politeness;
use crate::clipboard::ClipboardData;
use crate::command::Route;
use crate::controls::badge;
use crate::drag::{
    DataKind, DragData, Dragging, DropOffer, DropOperation, DropSpec, Landed, PlaceAny,
};
use crate::element::{Act, Element, Node};
use crate::ids::{Address, InstanceId};
use crate::inspector::record::Via;
use crate::layout::{Axis, Point, Size};
use crate::pool::{self, BlockingKind};
use crate::widget::Event;
use crate::window_tree::NodeRef;
use crate::{Origin, Priority, Text, log};

use super::dock::Held;
use super::keys::owner_at;
use super::{Common, WindowHost};

/// How far a press moves, in logical pixels, before it becomes a drag.
pub(crate) const START: f64 = 4.0;

/// How long a drag rests over an element with `.spring_loaded`, or over a
/// place that opens, before it springs, as long as a hover card's rest.
const SPRING_REST: Duration = Duration::from_millis(700);

/// What the window's drag is doing.
#[derive(Default)]
pub(super) struct Drag {
    state: State,
    /// Drops waiting for their source's `later` data.
    waiting: Vec<Waiting>,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    /// A press on an element that drags, which a long enough move makes a
    /// drag.
    Pressed(Press),
    Dragging(Box<Session>),
}

/// A press that may become a drag. Its elements are followed from view to
/// view: the press's own commands, such as a list's change of
/// selection, rebuild the view before the pointer has moved far enough,
/// and may move them.
struct Press {
    /// Where the press was, in the window.
    at: Point,
    /// The element with `.drag`.
    source: NodeRef,
    /// The row or cell of a collection the press was on, which is dragged
    /// and which the preview shows.
    part: Option<NodeRef>,
    /// Where the press was from the corner of what the preview shows.
    grab: Point,
}

/// A drag under way.
pub(super) struct Session {
    /// The root of the window the drag began in, and the view it began
    /// in, in which `source` names the element whose component the drag's
    /// end is told.
    root: InstanceId,
    view: Rc<Node>,
    source: Vec<usize>,
    data: DragData,
    kinds: Vec<DataKind>,
    /// The place under the pointer a drop would go to, if any.
    over: Option<Over>,
    /// What shows at the pointer, if something does, which each of the
    /// app's windows the drag comes to shows.
    preview: Option<Preview>,
    /// How far the pointer is from the preview's corner.
    grab: Point,
    /// Where the pointer was last, in the window, where a change of the
    /// modifiers held asks the target again.
    pointer: Point,
    /// What the pointer has rested on, which springs once it has rested
    /// long enough.
    rest: Option<Rest>,
    carrier: Carrier,
}

/// What carries a drag from place to place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Carrier {
    /// The pointer, which the press holds for the window it was made in.
    Pointer,
    /// The pointer alone, whatever windows the app opens: windowd would
    /// not carry the drag.
    PointerAlone,
    /// windowd, over each of the app's windows.
    Desktop,
}

/// What a drag shows at the pointer, laid out in `size`.
struct Preview {
    node: Rc<Node>,
    size: Size,
}

/// A drag that windowd carries over the app's windows, while its data
/// stays here.
pub(crate) struct AppDrag {
    /// The window the drag began in, which windowd's drag is of.
    pub(super) from: WindowId,
    /// The drag, while it is over none of the app's windows.
    pub(super) session: Option<Box<Session>>,
    /// The modifiers held, which the operation proposed follows: the
    /// window with the keyboard hears of them, whichever has the drag.
    pub(super) modifiers: dukui_platform::Modifiers,
}

/// The element a drag rests on, and the place in it that opens, if one
/// does.
type RestOn = (NodeRef, Option<Rect>);

/// What a drag rests on that springs open, and since when.
struct Rest {
    on: RestOn,
    /// The pointer, from the element's corner.
    point: Point,
    since: u64,
    sprung: bool,
}

/// A drop target under the pointer.
struct Over {
    path: Vec<usize>,
    /// What the reader names the target by: the row a drop onto a row
    /// goes into, else the target.
    named: Vec<usize>,
    place: PlaceAny,
    /// The point under the pointer, from the target's corner.
    point: Point,
    /// What a drop here performs; none when it is refused here.
    operation: Option<DropOperation>,
    /// What is highlighted, in the window, where it shows.
    highlight: Option<Rect>,
    /// Whether a rest here opens what is there.
    spring: bool,
}

/// A drop served to its target, whose source and reader are told how the
/// drag ended once the target's command is sent: at once, or, for a
/// command marked `confirm`, when the person answers.
pub(super) struct HeldDrop {
    /// The source's `on_done`, alone.
    done: DragData,
    root: InstanceId,
    view: Rc<Node>,
    source: Vec<usize>,
    operation: DropOperation,
    count: usize,
    name: Option<String>,
}

/// A drop whose data the source's `later` task is making.
struct Waiting {
    data: DragData,
    root: InstanceId,
    view: Rc<Node>,
    source: Vec<usize>,
    /// The serial of the target's widget, which may move meanwhile.
    target: u64,
    spec: DropSpec,
    wanted: Vec<DataKind>,
    landed: Landed,
    name: Option<String>,
    made: Receiver<std::io::Result<ClipboardData>>,
}

impl Drag {
    /// Whether a drag is under way.
    pub(super) fn dragging(&self) -> bool {
        matches!(self.state, State::Dragging(_))
    }

    /// How many drops wait for their data.
    pub(super) fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

/// The drag and drop modifiers of the element at `path` of `view`.
fn dragging_at<'v>(view: &'v Node, path: &[usize]) -> Option<&'v Dragging> {
    let mut node = view;
    for &index in path {
        node = node.children.get(index)?;
    }
    node.modifiers.drag.as_deref()
}

/// The node at `path` of `view`.
fn node_of(view: &Rc<Node>, path: &[usize]) -> Option<Rc<Node>> {
    let mut node = view;
    for &index in path {
        node = node.children.get(index)?;
    }
    Some(Rc::clone(node))
}

/// The operation the platform's rules propose (section 16.4) for the
/// modifiers held, among those both `source` and `target` allow: a move
/// within the app, Ctrl a copy, Shift a move, Ctrl+Shift a link. A
/// combination asked for that one side refuses proposes nothing; with no
/// modifiers, the first both allow of move, copy and link.
pub(super) fn propose(
    modifiers: dukui_platform::Modifiers,
    source: &[DropOperation],
    target: &[DropOperation],
) -> Option<DropOperation> {
    let both = |operation: &DropOperation| source.contains(operation) && target.contains(operation);
    let asked = match (modifiers.control, modifiers.shift) {
        (true, true) => Some(DropOperation::Link),
        (true, false) => Some(DropOperation::Copy),
        (false, true) => Some(DropOperation::Move),
        (false, false) => None,
    };
    match asked {
        Some(asked) => Some(asked).filter(both),
        None => DropOperation::ALL.into_iter().find(both),
    }
}

/// How long a rest lasts before it springs, in nanoseconds, as long as the
/// person's accessibility settings make it.
fn spring_nanos() -> u64 {
    let rest = crate::system::accessibility().timeout(SPRING_REST);
    u64::try_from(rest.as_nanos()).unwrap_or(u64::MAX)
}

/// Adds the path of each element with `.drag` in `node`, at `path`, and
/// in what it holds, to `into`.
fn drag_sources(node: &Node, path: &mut Vec<usize>, into: &mut Vec<Vec<usize>>) {
    if node.modifiers.drag.as_ref().is_some_and(|dragging| dragging.source.is_some()) {
        into.push(path.clone());
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        drag_sources(child, path, into);
        path.pop();
    }
}

/// The pointer's shape for a drop of `operation`, or one refused.
fn shape(operation: Option<DropOperation>) -> CursorShape {
    match operation {
        Some(DropOperation::Copy) => CursorShape::Copy,
        Some(DropOperation::Move) => CursorShape::Move,
        Some(DropOperation::Link) => CursorShape::Link,
        None => CursorShape::NotAllowed,
    }
}

/// What windowd shows with the pointer for a drop of `operation`.
fn effect(operation: DropOperation) -> DropEffect {
    match operation {
        DropOperation::Copy => DropEffect::Copy,
        DropOperation::Move => DropEffect::Move,
        DropOperation::Link => DropEffect::Link,
    }
}

impl WindowHost {
    /// The serial of each element with `.drag` from which no Cut, Copy or
    /// Move To command is reached by keyboard, in the view, a menu or a
    /// shortcut, and what names it, or where it is in points: every drag
    /// has such a twin (section 16.4), which the accessibility check asks
    /// for.
    pub(crate) fn drags_without_twin<P: Platform>(
        &mut self,
        app: &mut Common<P>,
    ) -> Vec<(u64, String)> {
        use super::keys::Reached;
        use crate::{Commands, Standard};
        let Some(view) = self.view.clone() else { return Vec::new() };
        let mut sources = Vec::new();
        drag_sources(&view, &mut Vec::new(), &mut sources);
        let twins = [Standard::Cut, Standard::Copy, Standard::MoveTo].map(|twin| twin.id());
        sources.retain(|path| {
            !self.reachable_from(app, &view, path).iter().any(|found| {
                let standard = match &found.reached {
                    Reached::Standard(standard, _) => Some(standard.id()),
                    Reached::Act(_, act) => act.command.attributes().standard,
                    Reached::Keyed(_, command) => command.attributes().standard,
                    Reached::Own(_) => None,
                };
                standard.is_some_and(|id| twins.contains(&id))
            })
        });
        let named = |host: &mut Self, path: Vec<usize>| {
            let name = match host.tree.name_at(&path) {
                Some(name) => format!("{name:?}"),
                None => {
                    let text_size = host.tree.env().text_size;
                    let corner = host.tree.window_place(&path)?.origin;
                    let points = |logical: f64| (logical * text_size).round();
                    format!("the element at {},{}", points(corner.x), points(corner.y))
                }
            };
            Some((host.tree.serial_at(&path)?, name))
        };
        sources.into_iter().filter_map(|path| named(self, path)).collect()
    }

    /// The press `chain` was given in the window, at `at` in its logical
    /// pixels, which the widget at `taken_by` handled, if one did: it may
    /// become a drag of the deepest element in the chain with `.drag`,
    /// unless a widget inside that element took the press for itself.
    pub(super) fn drag_pressed(
        &mut self,
        chain: &[Vec<usize>],
        at: Point,
        taken_by: Option<&[usize]>,
    ) {
        self.drag.state = State::Idle;
        let Some(view) = self.view.clone() else { return };
        let Some(source) = chain.iter().find(|path| {
            dragging_at(&view, path).is_some_and(|dragging| dragging.source.is_some())
        }) else {
            return;
        };
        if taken_by.is_some_and(|taken| taken.len() > source.len()) {
            return;
        }
        let (Some(noted), Some(local)) =
            (self.tree.node_ref(source), self.tree.local_point(source, at))
        else {
            return;
        };
        let part = self.tree.drag_part(source, local).map(|below| [source, &below[..]].concat());
        let shown = part.as_deref().unwrap_or(source);
        let corner = self.tree.window_place(shown).map_or(at, |place| place.origin);
        let grab = Point::new(at.x - corner.x, at.y - corner.y);
        let part = part.and_then(|part| self.tree.node_ref(&part));
        self.drag.state = State::Pressed(Press { at, source: noted, part, grab });
    }

    /// Takes the pointer's `event`, at `at` in the window's logical
    /// pixels and made the widgets' as `widget_event`, for the drag, if
    /// one is pressed or under way: returns whether the drag took it, so
    /// no widget is sent it. Over a popup's surface (not `in_window`) a
    /// release still ends a press, and cancels a drag, but only a drag
    /// takes the event.
    pub(super) fn drag_pointer<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        event: &PointerEvent,
        at: Point,
        widget_event: &Event,
        in_window: bool,
    ) -> bool {
        let released = matches!(event.kind, PointerKind::Button { pressed: false, .. });
        if !in_window {
            return match &self.drag.state {
                State::Idle => false,
                State::Pressed(_) => {
                    if released {
                        self.drag.state = State::Idle;
                    }
                    false
                }
                State::Dragging(_) => {
                    if released {
                        self.cancel_drag(app);
                    }
                    true
                }
            };
        }
        match (&self.drag.state, event.kind) {
            (State::Idle, _) => false,
            // windowd took the pointer from the window to carry the drag.
            (State::Dragging(session), _) if session.carrier == Carrier::Desktop => false,
            (State::Pressed(press), PointerKind::Move) => {
                let (dx, dy) = (at.x - press.at.x, at.y - press.at.y);
                let along = if dy.abs() > dx.abs() { Axis::Down } else { Axis::Across };
                dx.hypot(dy) >= START
                    && self.drags_only(&press.source).is_none_or(|only| only == along)
                    && self.start_drag(app, event, at, widget_event)
            }
            (
                State::Pressed(_),
                PointerKind::Button { pressed: false, .. } | PointerKind::Leave,
            ) => {
                self.drag.state = State::Idle;
                false
            }
            (State::Pressed(_), _) => false,
            (State::Dragging(_), PointerKind::Move | PointerKind::Enter) => {
                if !self.hand_to_desktop(app, event.modifiers) {
                    self.drag_moved(app, at, event.modifiers);
                }
                true
            }
            (
                State::Dragging(_),
                PointerKind::Button { button: Button::Primary, pressed: false },
            ) => {
                self.drag_moved(app, at, event.modifiers);
                self.drop_here(app);
                true
            }
            (State::Dragging(_), PointerKind::Leave) => {
                self.cancel_drag(app);
                true
            }
            (State::Dragging(_), PointerKind::Scroll { .. }) => false,
            (State::Dragging(_), PointerKind::Button { .. }) => true,
        }
    }

    /// Drops `paths` from outside the app on the element at `at`, in the
    /// window's logical pixels, as a file manager's drag does: the files
    /// are copies, and no element of the window is told how it ended.
    #[cfg(feature = "testing")]
    pub(crate) fn drop_files<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        at: Point,
        paths: &[std::path::PathBuf],
    ) {
        let Some(view) = self.view.clone() else { return };
        let files = paths.iter().map(crate::FileRef::at);
        let data = DragData::files(files).operations(&[DropOperation::Copy, DropOperation::Link]);
        let kinds = data.kinds();
        self.drag.state = State::Dragging(Box::new(Session {
            root: self.root,
            view,
            source: Vec::new(),
            data,
            kinds,
            over: None,
            preview: None,
            grab: Point::new(0.0, 0.0),
            pointer: at,
            rest: None,
            carrier: Carrier::PointerAlone,
        }));
        self.drag_moved(app, at, dukui_platform::Modifiers::default());
        self.drop_here(app);
    }

    /// The modifiers held changed to `modifiers` while the window has a
    /// drag under way: the place under the pointer is asked again, as the operation
    /// they propose may differ.
    pub(super) fn drag_modifiers<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        modifiers: dukui_platform::Modifiers,
    ) {
        let State::Dragging(session) = &self.drag.state else { return };
        let pointer = session.pointer;
        self.drag_moved(app, pointer, modifiers);
    }

    /// Escape cancels a drag under way: returns whether one was.
    pub(super) fn drag_escape<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        if !self.drag.dragging() {
            return false;
        }
        self.cancel_drag(app);
        true
    }

    /// The one way that the element at `source` drags along, if it has one.
    fn drags_only(&self, source: &NodeRef) -> Option<Axis> {
        let found = self.tree.find(source);
        let view = self.view.as_ref().zip(found);
        view.and_then(|(view, path)| dragging_at(view, &path)).and_then(|dragging| dragging.only)
    }

    /// Begins the drag the press noted: the source's method gives what it
    /// carries, and the widgets the press went to lose it.
    fn start_drag<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        event: &PointerEvent,
        at: Point,
        widget_event: &Event,
    ) -> bool {
        let State::Pressed(press) = mem::take(&mut self.drag.state) else { return false };
        let Some(view) = self.view.clone() else { return false };
        let Some(source) = self.tree.find(&press.source) else { return false };
        // A row that has left the list since the press is not dragged, and
        // no other is in its place.
        let part = press.part.as_ref().map(|part| self.tree.find(part));
        if matches!(part, Some(None)) {
            return false;
        }
        let part = part.flatten();
        let Some(method) = dragging_at(&view, &source).and_then(|dragging| dragging.source.clone())
        else {
            return false;
        };
        let below = part.as_deref().and_then(|part| part.strip_prefix(&source[..]));
        let keys = below.and_then(|below| self.tree.drag_keys(&source, below));
        let owner = owner_at(&view, self.root, &source);
        let built = app
            .runtime
            .with_component(owner, |component| method.build(component, keys.as_deref()))
            .flatten();
        let data = match built {
            Some(Some(data)) if data.kinds().is_empty() => return false,
            Some(Some(data)) => data,
            // A press that carries nothing never becomes a drag.
            Some(None) => return false,
            None => {
                log::bug(format_args!(
                    "an element that drags with a method of {} is in the view of another \
                     component",
                    method.owner_type()
                ));
                return false;
            }
        };
        if let Some((chain, cancel)) = self.pointer.give_up_press(widget_event) {
            let sent = self.tree.deliver(&self.tree.find_all(&chain), &cancel).sent;
            self.send(app, &sent);
        }
        let count = data.how_many();
        let kinds = data.kinds();
        let (preview, grab) =
            self.show_preview(app, &view, (&source, part.as_deref()), count, (at, press.grab));
        self.drag.state = State::Dragging(Box::new(Session {
            root: self.root,
            view,
            source,
            data,
            kinds,
            over: None,
            preview,
            grab,
            pointer: at,
            rest: None,
            carrier: Carrier::Pointer,
        }));
        let started = Text::message("dukui-drag-started").arg("count", count);
        let words = self.tree.env().text(&started);
        self.tree.say(words, Politeness::Assertive);
        if !self.hand_to_desktop(app, event.modifiers) {
            self.drag_moved(app, at, event.modifiers);
        }
        true
    }

    /// Shows what is dragged at the pointer, at `at` with the press `grab`
    /// from the corner of what it shows: the element `.drag_preview`
    /// makes, at the size it takes, else the row or cell of the collection
    /// the press was on (`part`), else the dragged element itself, with a
    /// badge of `count` past one. Returns the preview, and where the
    /// pointer is from its corner.
    fn show_preview<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        (source, part): (&[usize], Option<&[usize]>),
        count: usize,
        (at, grab): (Point, Point),
    ) -> (Option<Preview>, Point) {
        let owner = owner_at(view, self.root, source);
        let made = dragging_at(view, source)
            .and_then(|dragging| dragging.preview.clone())
            .and_then(|preview| {
                app.runtime.with_component(owner, |component| preview.build(component)).flatten()
            });
        let shown = part.unwrap_or(source);
        let Some(place) = self.tree.window_place(shown) else { return (None, grab) };
        let size = if made.is_some() { None } else { Some(place.size) };
        let Some(node) = made.or_else(|| node_of(view, shown)) else {
            return (None, grab);
        };
        let mut element = Element::<()>::from_node(Node::clone(&node));
        if count > 1 {
            element = badge::counted(element, u32::try_from(count).unwrap_or(u32::MAX));
        }
        let corner = Point::new(at.x - grab.x, at.y - grab.y);
        let laid = self.tree.set_drag_preview(&element.node, size, corner);
        // A preview of another size than what was pressed keeps the
        // pointer over it.
        let grab = Point::new(grab.x.clamp(0.0, laid.width), grab.y.clamp(0.0, laid.height));
        (Some(Preview { node: element.node, size: laid }), grab)
    }

    /// Finds the place under the pointer at `at` that a drop would go to,
    /// and what it would do there with `modifiers` held, and shows it.
    fn drag_moved<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        at: Point,
        modifiers: dukui_platform::Modifiers,
    ) {
        let Some(view) = self.view.clone() else { return };
        let State::Dragging(session) = &self.drag.state else { return };
        let carrier = session.carrier;
        let kinds = session.kinds.clone();
        let allowed = session.data.allowed().to_vec();
        let target = self.hit_at(at).into_iter().find_map(|path| {
            let dragging = dragging_at(&view, &path)?;
            let spec = dragging.drop.as_ref()?;
            spec.kinds.iter().any(|kind| kinds.contains(kind)).then(|| (path, dragging.clone()))
        });
        let over = target.and_then(|(path, dragging)| {
            let point = self.tree.local_point(&path, at)?;
            let content = self.tree.window_content(&path)?;
            let in_window = |rect: Rect| {
                let corner = Point::new(content.left() + rect.left(), content.top() + rect.top());
                // A row partly scrolled out shows its outline only where
                // the row shows.
                Rect::new(corner, rect.size).intersect(&content)
            };
            let found = self.tree.drop_place(&path, point);
            let (place, highlight, spring, on) = match &found {
                Some(found) => {
                    let highlight = in_window(found.highlight);
                    (found.place.clone(), highlight, found.spring, found.onto.clone())
                }
                None => {
                    let whole = (!dragging.unmarked).then(|| self.tree.window_place(&path));
                    (PlaceAny::default(), whole.flatten(), false, None)
                }
            };
            let mut ask = |place: &PlaceAny| {
                let proposed = propose(modifiers, &allowed, dragging.supports())?;
                let offer =
                    DropOffer { kinds: kinds.clone(), place: place.clone(), proposed, modifiers };
                self.accepted(app, (&view, &path), (&dragging, &allowed), &offer)
            };
            let (mut place, mut highlight, mut on) = (place, highlight, on);
            let mut operation = ask(&place);
            // A drop onto a row the target refuses goes between rows, if
            // the target takes it there.
            if operation.is_none()
                && let Some((between, line)) = found.and_then(|found| found.between)
                && let Some(taken) = ask(&between)
            {
                (operation, place, highlight, on) = (Some(taken), between, in_window(line), None);
            }
            let named = on.map_or_else(|| path.clone(), |on| [&path[..], &on[..]].concat());
            Some(Over { path, named, place, point, operation, highlight, spring })
        });
        let operation = over.as_ref().and_then(|over| over.operation);
        if carrier == Carrier::Desktop {
            app.platform.set_drop(operation.map(effect));
        } else {
            self.set_cursor(app, shape(operation));
        }
        self.tree.set_drop_highlight(
            over.as_ref().filter(|over| over.operation.is_some()).and_then(|over| over.highlight),
        );
        let rests = self.rest_on(&view, at, over.as_ref());
        let since = self.tip_now(app);
        if let State::Dragging(session) = &mut self.drag.state {
            let grab = session.grab;
            self.tree.move_drag_preview(Point::new(at.x - grab.x, at.y - grab.y));
            session.pointer = at;
            session.over = over;
            if session.rest.as_ref().map(|rest| &rest.on) != rests.as_ref().map(|(on, _)| on) {
                session.rest = rests.map(|(on, point)| Rest { on, point, since, sprung: false });
            }
        }
    }

    /// What the target at `path` of `view`, with the drag modifiers
    /// `dragging`, answers to `offer`: its `.accepts` method's operation,
    /// when it is one the target and the source (`allowed`) both allow,
    /// or the proposed one when it has no `.accepts`.
    fn accepted<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        (view, path): (&Rc<Node>, &[usize]),
        (dragging, allowed): (&Dragging, &[DropOperation]),
        offer: &DropOffer,
    ) -> Option<DropOperation> {
        let Some(accepts) = &dragging.accepts else { return Some(offer.proposed) };
        let owner = owner_at(view, self.root, path);
        let answer =
            app.runtime.with_component(owner, |component| accepts.accepts(component, offer));
        let Some(answer) = answer.flatten() else {
            log::bug(format_args!(
                "a drop target that accepts with a method of {} is in the view of another \
                 component",
                accepts.owner_type()
            ));
            return None;
        };
        // An answer outside what both sides allow is refused.
        answer.filter(|answer| allowed.contains(answer) && dragging.supports().contains(answer))
    }

    /// What the pointer at `at` rests on that springs, and where in it:
    /// the place that opens under it, else the deepest element with
    /// `.spring_loaded`.
    fn rest_on(&self, view: &Rc<Node>, at: Point, over: Option<&Over>) -> Option<(RestOn, Point)> {
        if let Some(over) = over.filter(|over| over.spring) {
            let place = over.highlight.unwrap_or_default();
            return Some(((self.tree.node_ref(&over.path)?, Some(place)), over.point));
        }
        self.hit_at(at).into_iter().find_map(|path| {
            dragging_at(view, &path)?.spring.as_ref()?;
            let point = self.tree.local_point(&path, at)?;
            Some(((self.tree.node_ref(&path)?, None), point))
        })
    }

    /// Springs what the drag has rested on for long enough, once for a
    /// rest.
    pub(super) fn tick_drag<P: Platform>(&mut self, app: &mut Common<P>, now: u64) {
        let State::Dragging(session) = &mut self.drag.state else { return };
        let Some(rest) = &mut session.rest else { return };
        if rest.sprung || now.saturating_sub(rest.since) < spring_nanos() {
            return;
        }
        rest.sprung = true;
        let ((on, place), point) = (rest.on.clone(), rest.point);
        let (Some(view), Some(path)) = (self.view.clone(), self.tree.find(&on)) else { return };
        if place.is_none() {
            if let Some(spring) = dragging_at(&view, &path).and_then(|d| d.spring.clone()) {
                self.send_in(app, &view, &[(path, spring.act())]);
            }
            return;
        }
        if self.tree.spring_open(&path, point) {
            self.lay_out(app);
        }
        self.run_batch(app);
    }

    /// When the drag's rest springs, if it is resting on something that
    /// does, on the app's clock, as the tips go by.
    pub(super) fn drag_due(&self) -> Option<u64> {
        let State::Dragging(session) = &self.drag.state else { return None };
        let rest = session.rest.as_ref().filter(|rest| !rest.sprung)?;
        Some(rest.since.saturating_add(spring_nanos()))
    }

    /// Ends the drag with a drop where the pointer is, if the place there
    /// accepts it, and cancels it otherwise.
    fn drop_here<P: Platform>(&mut self, app: &mut Common<P>) {
        let State::Dragging(mut session) = mem::take(&mut self.drag.state) else { return };
        self.tree.set_drop_highlight(None);
        self.tree.clear_drag_preview();
        self.set_cursor(app, CursorShape::Default);
        let Some(view) = self.view.clone() else { return };
        let over = session.over.take();
        let Some((over, operation)) =
            over.and_then(|over| over.operation.map(|operation| (over, operation)))
        else {
            self.end_drag(app, *session);
            return;
        };
        let Some(spec) = dragging_at(&view, &over.path).and_then(|dragging| dragging.drop.clone())
        else {
            self.end_drag(app, *session);
            return;
        };
        let wanted: Vec<DataKind> =
            spec.kinds.iter().filter(|kind| session.kinds.contains(kind)).copied().collect();
        let landed = Landed { place: over.place, operation, point: over.point };
        let name = self.tree.name_at(&over.named);
        if session.data.needs_later(&wanted) {
            self.make_later(app, *session, (&over.path, spec), (wanted, landed), name);
            return;
        }
        self.serve(
            app,
            session.data,
            (session.root, &session.view, &session.source),
            (&over.path, spec),
            (wanted, None, landed),
            name,
        );
    }

    /// Serves `data` to the target at `target` alone, as its `spec` makes
    /// the command, and tells the source at `source` the operation. A
    /// command marked `confirm` is held for the person's answer, and the
    /// source and the reader hear how the drag ended only then.
    fn serve<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        mut data: DragData,
        (root, view, source): (InstanceId, &Rc<Node>, &[usize]),
        (target, spec): (&[usize], DropSpec),
        (wanted, made, landed): (Vec<DataKind>, Option<ClipboardData>, Landed),
        name: Option<String>,
    ) {
        app.runtime.arrives_by(Via::Drop);
        let operation = landed.operation;
        let count = data.how_many();
        let done = data.take_done_alone();
        let act = spec.act(data.serve(&wanted, made, landed));
        let mut drop = HeldDrop {
            done,
            root,
            view: Rc::clone(view),
            source: source.to_vec(),
            operation,
            count,
            name,
        };
        let Some(shown) = self.view.clone() else {
            self.nothing_dropped(app, &mut drop.done, (drop.root, &drop.view, &drop.source));
            return;
        };
        if !act.command.attributes().confirm {
            self.say_dropped(&mut drop);
            self.send_in(app, &shown, &[(target.to_vec(), act)]);
            self.tell_source(
                app,
                &mut drop.done,
                (drop.root, &drop.view, &drop.source),
                Some(operation),
            );
            return;
        }
        let Some(to) = app.runtime.address_of(self.root, &shown, target, &act) else {
            log::debug(format_args!(
                "{} needs a confirmation, but nothing receives it; the drop is dropped",
                act.command.id()
            ));
            self.nothing_dropped(app, &mut drop.done, (drop.root, &drop.view, &drop.source));
            return;
        };
        let held = Held { to, command: act.command.clone_command(), drop: Some(drop) };
        self.ask_confirm(app, held, &*act.command);
    }

    /// The person answered the question a drop's `command` asked: yes
    /// sends it to `to`, says where the items went and tells the source the
    /// operation; no tells the source nothing was dropped.
    pub(super) fn answer_drop<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        mut drop: HeldDrop,
        yes: bool,
        (to, command): (Address, Box<dyn crate::command::AnyCommand>),
    ) {
        if !yes {
            self.nothing_dropped(app, &mut drop.done, (drop.root, &drop.view, &drop.source));
            return;
        }
        self.say_dropped(&mut drop);
        self.send_to_confirmed(app, to, command);
        let operation = Some(drop.operation);
        self.tell_source(app, &mut drop.done, (drop.root, &drop.view, &drop.source), operation);
    }

    /// Tells the reader where the items of `drop` went.
    fn say_dropped(&mut self, drop: &mut HeldDrop) {
        let id = match (drop.operation, drop.name.is_some()) {
            (DropOperation::Copy, true) => "dukui-drag-copied",
            (DropOperation::Copy, false) => "dukui-drag-copied-nameless",
            (DropOperation::Move, true) => "dukui-drag-moved",
            (DropOperation::Move, false) => "dukui-drag-moved-nameless",
            (DropOperation::Link, true) => "dukui-drag-linked",
            (DropOperation::Link, false) => "dukui-drag-linked-nameless",
        };
        let mut words = Text::message(id).arg("count", drop.count);
        if let Some(name) = drop.name.take() {
            words = words.arg("target", name);
        }
        let words = self.tree.env().text(&words);
        self.tree.say(words, Politeness::Assertive);
    }

    /// Runs the source's `later` task on the blocking pool for a drop on
    /// the target at `target`, whose command waits for what it makes.
    fn make_later<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        mut session: Session,
        (target, spec): (&[usize], DropSpec),
        (wanted, landed): (Vec<DataKind>, Landed),
        name: Option<String>,
    ) {
        let (Some(task), Some(serial)) = (session.data.take_later(), self.tree.serial_at(target))
        else {
            self.end_drag(app, session);
            return;
        };
        let (answer, made) = mpsc::channel();
        let waker = app.event_loop.waker();
        let job = move || {
            // A window that closed meanwhile has no drop to serve.
            let _ = answer.send(task());
            waker.wake();
        };
        pool::pools().blocking.push(
            Priority::UserInitiated,
            BlockingKind::App,
            true,
            Box::new(job),
        );
        self.drag.waiting.push(Waiting {
            data: session.data,
            root: session.root,
            view: session.view,
            source: session.source,
            target: serial,
            spec,
            wanted,
            landed,
            name,
            made,
        });
    }

    /// Serves each drop whose `later` data was made since the last turn,
    /// or says why it failed.
    pub(super) fn deliver_drops<P: Platform>(&mut self, app: &mut Common<P>) {
        for waiting in mem::take(&mut self.drag.waiting) {
            let made = match waiting.made.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.drag.waiting.push(waiting);
                    continue;
                }
                // The task panicked, which dropped its sender.
                Err(TryRecvError::Disconnected) => {
                    log::info(format_args!("a drop's data could not be made: its task panicked"));
                    let failed = Text::message("dukui-drag-not-made");
                    self.drag_failed(
                        app,
                        waiting.data,
                        (waiting.root, &waiting.view, &waiting.source),
                        &failed,
                    );
                    continue;
                }
                Ok(made) => made,
            };
            self.lay_out(app);
            let target = self.tree.path_of_serial(waiting.target);
            match (made, target) {
                (Ok(made), Some(target)) => {
                    let wanted = waiting.wanted;
                    self.serve(
                        app,
                        waiting.data,
                        (waiting.root, &waiting.view, &waiting.source),
                        (&target, waiting.spec),
                        (wanted, Some(made), waiting.landed),
                        waiting.name,
                    );
                }
                (Ok(_), None) => {
                    log::info(format_args!("a drop's target closed before its data was made"));
                    let failed = Text::message("dukui-drag-gone");
                    self.drag_failed(
                        app,
                        waiting.data,
                        (waiting.root, &waiting.view, &waiting.source),
                        &failed,
                    );
                }
                (Err(error), _) => {
                    log::info(format_args!("a drop's data could not be made: {error}"));
                    let failed = Text::message("dukui-drag-failed").arg("reason", reason(&error));
                    self.drag_failed(
                        app,
                        waiting.data,
                        (waiting.root, &waiting.view, &waiting.source),
                        &failed,
                    );
                }
            }
        }
    }

    /// A drop whose data could not be made: the reader hears `why`, and
    /// the source is told nothing was dropped.
    fn drag_failed<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        mut data: DragData,
        source: (InstanceId, &Rc<Node>, &[usize]),
        why: &Text,
    ) {
        let words = self.tree.env().text(why);
        self.tree.say(words, Politeness::Assertive);
        self.tell_source(app, &mut data, source, None);
    }

    /// Cancels the drag under way, if one is.
    pub(super) fn cancel_drag<P: Platform>(&mut self, app: &mut Common<P>) {
        let State::Dragging(session) = mem::take(&mut self.drag.state) else { return };
        self.tree.set_drop_highlight(None);
        self.tree.clear_drag_preview();
        self.set_cursor(app, CursorShape::Default);
        self.end_drag(app, *session);
    }

    /// Ends the drag for a modal dialog that opened over the window, or
    /// the press that could have become one, as the button that is still
    /// down comes up over what the person is kept from. One that windowd
    /// carries goes on over the app's other windows.
    pub(super) fn end_drag_behind<P: Platform>(&mut self, app: &mut Common<P>) {
        if let Some(session) = self.give_drag() {
            if let Some(drag) = app.drag.as_mut() {
                drag.session = Some(session);
            }
            return;
        }
        if self.drag.dragging() {
            self.pointer.released_elsewhere();
        }
        self.cancel_drag(app);
        self.drag.state = State::Idle;
    }

    /// Ends `session` with nothing dropped.
    fn end_drag<P: Platform>(&mut self, app: &mut Common<P>, mut session: Session) {
        let source = (session.root, &session.view, &session.source[..]);
        self.nothing_dropped(app, &mut session.data, source);
    }

    /// Tells the reader, and the source of `data` at `source` of `view`,
    /// that nothing was dropped.
    fn nothing_dropped<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        data: &mut DragData,
        source: (InstanceId, &Rc<Node>, &[usize]),
    ) {
        let words = self.tree.env().text(&Text::message("dukui-drag-canceled"));
        self.tree.say(words, Politeness::Assertive);
        self.tell_source(app, data, source, None);
    }

    /// Tells the source of `data`, at `source` of the view of the window
    /// whose root is `root`, how its drag ended, and runs what that sends.
    /// A source in another of the app's windows hears it in this batch,
    /// and that window shows what it changed at the turn's end.
    fn tell_source<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        data: &mut DragData,
        (root, view, source): (InstanceId, &Rc<Node>, &[usize]),
        operation: Option<DropOperation>,
    ) {
        #[cfg(feature = "testing")]
        {
            app.drag_told = Some(operation);
        }
        let Some(done) = data.take_done(operation) else { return };
        let told = Act::new(Rc::from(done), Route::Own);
        if root == self.root {
            self.send_in(app, view, &[(source.to_vec(), told)]);
            return;
        }
        // The window the drag began in closed meanwhile: no one is told.
        if let Some(to) = app.runtime.address_of(root, view, source, &told) {
            app.runtime.send(to, told.command.clone_command(), Origin::Person);
            self.run_batch(app);
        }
    }

    /// Hands the drag under way to windowd, if the app has another window
    /// open for it to go to, and returns whether it did: windowd says at
    /// once which of the app's windows the pointer is over. A drag that
    /// windowd cannot carry stays with the pointer.
    fn hand_to_desktop<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        modifiers: dukui_platform::Modifiers,
    ) -> bool {
        let State::Dragging(session) = &mut self.drag.state else { return false };
        if session.carrier != Carrier::Pointer || app.open_windows < 2 || app.drag.is_some() {
            return false;
        }
        if let Err(error) = app.platform.start_drag(self.id) {
            log::info(format_args!("the drag stays in its window: {error}"));
            session.carrier = Carrier::PointerAlone;
            return false;
        }
        session.carrier = Carrier::Desktop;
        self.pointer.released_elsewhere();
        self.set_cursor(app, CursorShape::Default);
        app.drag = Some(AppDrag { from: self.id, session: self.give_drag(), modifiers });
        true
    }

    /// Gives up the drag windowd carries, if the window has it, and shows
    /// nothing of it more.
    pub(super) fn give_drag(&mut self) -> Option<Box<Session>> {
        match &self.drag.state {
            State::Dragging(session) if session.carrier == Carrier::Desktop => {}
            _ => return None,
        }
        let State::Dragging(mut session) = mem::take(&mut self.drag.state) else { return None };
        self.tree.set_drop_highlight(None);
        self.tree.clear_drag_preview();
        session.over = None;
        session.rest = None;
        Some(session)
    }

    /// Whether the drag windowd carries may be dropped on the app's
    /// `surface`, one of this window's: on the window itself, as a drag
    /// starts there alone, and not while a modal dialog keeps the person
    /// from it.
    pub(super) fn takes_drag(&self, surface: WindowId) -> bool {
        surface == self.id && !self.window_blocked(surface)
    }

    /// windowd's drag does `event` over the window, which takes it from
    /// the app's `drag` as it comes: the place under the pointer is
    /// asked as it is of a drag the pointer carries, and a drop goes
    /// there.
    pub(super) fn drag_carried<P: Platform>(&mut self, app: &mut Common<P>, event: DragEvent) {
        let Some(drag) = app.drag.as_mut() else { return };
        let modifiers = drag.modifiers;
        let (DragEvent::Enter { x, y } | DragEvent::Motion { x, y } | DragEvent::Drop { x, y }) =
            event
        else {
            if let Some(given) = self.give_drag() {
                drag.session = Some(given);
            }
            return;
        };
        let text_size = self.tree.env().text_size;
        let at = Point::new(x / text_size, y / text_size);
        if let Some(session) = drag.session.take() {
            if let Some(Preview { node, size }) = &session.preview {
                let corner = Point::new(at.x - session.grab.x, at.y - session.grab.y);
                self.tree.set_drag_preview(node, Some(*size), corner);
            }
            self.drag.state = State::Dragging(session);
        }
        self.drag_moved(app, at, modifiers);
        if matches!(event, DragEvent::Drop { .. }) {
            self.drop_here(app);
        }
    }

    /// The drag `session`, which began in this window, ended with
    /// nothing dropped after windowd carried it.
    pub(super) fn carried_nowhere<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        session: Box<Session>,
    ) {
        self.end_drag(app, *session);
    }
}

/// Why a `later` task failed, in the words the reader says: the error's
/// own, without the number of an operating system's error.
fn reason(error: &std::io::Error) -> String {
    let words = error.to_string();
    match words.rfind(" (os error ") {
        Some(tail) if error.raw_os_error().is_some() => words[..tail].to_owned(),
        _ => words,
    }
}

#[cfg(test)]
mod tests;
