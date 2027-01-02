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
//! So where the drag has something for another program, or the app has
//! another window open, windowd is asked to carry it
//! ([`Carrier::Desktop`]) as soon as it starts, or as soon as that other
//! window opens: it says which of the app's windows the pointer is over,
//! the one the drag began in included (ADR 0844). The session goes from
//! window to window with it (`AppHost::drag_over`), waiting in [`AppDrag`]
//! between them, and shows its preview in the one that has it. What other
//! programs are offered, and what they drag here, is in `across`. When a drop
//! goes astray, compare the offers a target's `.accepts` was asked with
//! its answers; the log names a drop whose data could not be made, and a
//! test reads `drag_outcome`.
//!
//! `place` finds where a drop would go and shows it, and `pace` does what
//! a drag does as time goes by: opening what it rests on, and scrolling a
//! list it is held near the edge of.
//!
//! The rows of a collection with `.reorder` are dragged as well, to put
//! them in another order: over their own list such a drop is the list's
//! own, which sends the app its `Move`, and over anything else the drag
//! carries what the collection's `.drag` gave, or nothing.
//!
//! Where a collection or an element lets the secondary button drag
//! (`.drag_with_secondary`), the menu a press of it opens waits for its
//! release: the press is held here, and given to the widgets when the
//! button comes up where it went down.

mod across;
mod pace;
mod place;

use std::any::Any;
use std::mem;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use dukui_platform::{
    Button, CursorShape, DragEvent, DragOut, Incoming, Modifiers, Platform, PointerEvent,
    PointerKind, WindowId,
};

use crate::access::Politeness;
use crate::clipboard::ClipboardData;
use crate::command::Route;
use crate::controls::badge;
use crate::drag::{
    AcceptSource, Begun, DataKind, DragData, Dragging, DropOperation, DropSpec, Landed, Secondary,
    Wanted,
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
use super::keys::{node_at, owner_at};
use super::{Common, WindowHost};
use pace::{Edging, Rest};
use place::Over;
#[cfg(test)]
use place::propose;

/// How far a press moves, in logical pixels, before it becomes a drag.
pub(crate) const START: f64 = 4.0;

/// What the window's drag is doing.
#[derive(Default)]
pub(super) struct Drag {
    state: State,
    /// Drops waiting for their source's `later` data.
    waiting: Vec<Waiting>,
    /// A press of the secondary button that may still begin a drag, which
    /// the widgets are given when the button comes up instead.
    held_back: Option<Event>,
    /// The target whose `.accepts` was asked last, and that, which hears when
    /// the drag leaves it.
    asked: Option<(u64, Rc<dyn AcceptSource>)>,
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
    button: Button,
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
    /// The modifiers held as the place under the pointer was asked last.
    modifiers: Modifiers,
    /// The view the place under the pointer was asked of.
    asked_of: Rc<Node>,
    /// What the pointer has rested on, which springs once it has rested
    /// long enough.
    rest: Option<Rest>,
    /// What scrolls because the drag is near an edge of it.
    edge: Option<Edging>,
    /// The elements that opened something the drag rested on, and close it
    /// again when the drag leaves them.
    sprung: Vec<NodeRef>,
    /// The collection the rows dragged are of, where it lets the person
    /// put them in another order.
    home: Option<NodeRef>,
    /// The keys of the rows dragged, where a collection's are.
    keys: Option<Rc<dyn Any>>,
    /// The button that is held, whose release drops: the secondary one asks
    /// the person what the drop does.
    button: Button,
    carrier: Carrier,
    /// Whether another program started it.
    brought: bool,
}

impl Session {
    /// A drag of `data` that began in the window of `root` showing `view`,
    /// at `pointer`, with nothing at the pointer yet.
    fn new(root: InstanceId, view: Rc<Node>, data: DragData, pointer: Point) -> Session {
        Session {
            root,
            asked_of: Rc::clone(&view),
            view,
            source: Vec::new(),
            kinds: data.kinds(),
            data,
            over: None,
            preview: None,
            grab: Point::default(),
            pointer,
            modifiers: Modifiers::default(),
            rest: None,
            edge: None,
            sprung: Vec::new(),
            home: None,
            keys: None,
            button: Button::Primary,
            carrier: Carrier::Pointer,
            brought: false,
        }
    }

    /// Whether the person is to be asked what a drop does.
    fn asks(&self) -> bool {
        self.button == Button::Secondary
    }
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

/// What a drag shows at the pointer.
struct Preview {
    node: Rc<Node>,
    /// The size it is laid out in, or none for a picture the app made,
    /// which takes its own.
    size: Option<Size>,
}

/// A drag that windowd carries over the app's windows.
pub(crate) struct AppDrag {
    pub(super) from: Whose,
    /// The drag, while it is over none of the app's windows.
    pub(super) session: Option<Box<Session>>,
    /// The modifiers held, which the operation proposed follows: the
    /// window with the keyboard hears of them, whichever has the drag.
    pub(super) modifiers: Modifiers,
}

/// Where a drag that windowd carries began.
pub(super) enum Whose {
    /// In this window of the app's, whose data stays here.
    Own(WindowId),
    /// In another program.
    Theirs(Incoming),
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
    /// What hears that the data never came, where the target has one.
    asked: Option<Rc<dyn AcceptSource>>,
}

impl Drag {
    /// Whether a drag is under way.
    pub(super) fn dragging(&self) -> bool {
        matches!(self.state, State::Dragging(_))
    }

    /// The target numbered `target` is asked through `accepts` now.
    fn asks(&mut self, target: u64, accepts: &Rc<dyn AcceptSource>) {
        if self.asked.as_ref().is_some_and(|(asked, _)| *asked != target) {
            self.leave_target();
        }
        self.asked = Some((target, Rc::clone(accepts)));
    }

    /// The drag is not over the target that was asked last any more.
    fn leave_target(&mut self) {
        if let Some((_, accepts)) = self.asked.take() {
            accepts.left();
        }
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

/// Whether the element at `path` of `view` is one the person drags.
pub(super) fn drags_at(view: &Node, path: &[usize]) -> bool {
    dragging_at(view, path)
        .is_some_and(|dragging| dragging.source.is_some() || dragging.reorder.is_some())
}

/// The path of the element that the wrappers at `path` of `view`, as a context
/// menu's is, stand for.
pub(super) fn behind_wrappers(view: &Node, path: &[usize]) -> Vec<usize> {
    let mut path = path.to_vec();
    let mut node = node_at(view, &path);
    while let Some(wrapper) = node.filter(|node| node.wraps()) {
        path.push(0);
        node = wrapper.children.first().map(|wrapped| &**wrapped);
    }
    path
}

/// Whether a widget inside the element at `source` of `view` took a press,
/// the one at `taken_by`. The element behind the wrappers there is not inside
/// it: its press is the whole element's.
pub(super) fn is_taken_inside(view: &Node, source: &[usize], taken_by: Option<&[usize]>) -> bool {
    taken_by.is_some_and(|taken| taken.len() > behind_wrappers(view, source).len())
}

/// The node at `path` of `view`.
fn node_of(view: &Rc<Node>, path: &[usize]) -> Option<Rc<Node>> {
    let mut node = view;
    for &index in path {
        node = node.children.get(index)?;
    }
    Some(Rc::clone(node))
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

impl WindowHost {
    /// The serial of each element with `.drag` from which no Cut, Copy or
    /// Move To command is reached by keyboard, in the view, a menu or a
    /// shortcut, and what names it, or where it is in points: every drag
    /// has such a twin (section 16.4), which the accessibility check asks
    /// for. Behind a modal dialog nothing drags.
    pub(crate) fn drags_without_twin<P: Platform>(
        &mut self,
        app: &mut Common<P>,
    ) -> Vec<(u64, String)> {
        use super::keys::Reached;
        use crate::{Commands, Standard};
        let view = self.view.clone().filter(|_| self.surfaces.modal().is_none());
        let Some(view) = view else { return Vec::new() };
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
        sources.into_iter().filter_map(|path| self.named_at(&path)).collect()
    }

    /// The serial of the element at `path`, and what names it, or where it is
    /// in points, for what an accessibility check says of it.
    pub(super) fn named_at(&mut self, path: &[usize]) -> Option<(u64, String)> {
        let name = match self.tree.name_at(path) {
            Some(name) => format!("{name:?}"),
            None => {
                let text_size = self.tree.env().text_size;
                let corner = self.tree.window_place(path)?.origin;
                let points = |logical: f64| (logical * text_size).round();
                format!("the element at {},{}", points(corner.x), points(corner.y))
            }
        };
        Some((self.tree.serial_at(path)?, name))
    }

    /// The press of `button` that `chain` was given in the window, at `at`
    /// in its logical pixels, which the widget at `taken_by` handled, if
    /// one did: it may become a drag of the deepest element in the chain
    /// that drags with that button, unless a widget inside that element
    /// took the press for itself. Returns whether it may.
    pub(super) fn drag_pressed(
        &mut self,
        chain: &[Vec<usize>],
        at: Point,
        taken_by: Option<&[usize]>,
        button: Button,
    ) -> bool {
        self.drag.state = State::Idle;
        let Some(view) = self.view.clone() else { return false };
        let drags = |dragging: &Dragging| {
            let source = dragging.source.is_some() || dragging.reorder.is_some();
            source && (button == Button::Primary || dragging.secondary != Secondary::Nothing)
        };
        let Some(source) = chain.iter().find(|path| dragging_at(&view, path).is_some_and(drags))
        else {
            return false;
        };
        if is_taken_inside(&view, source, taken_by) {
            return false;
        }
        let (Some(noted), Some(local)) =
            (self.tree.node_ref(source), self.tree.local_point(source, at))
        else {
            return false;
        };
        let part = self.tree.drag_part(source, local).map(|below| [source, &below[..]].concat());
        let shown = part.as_deref().unwrap_or(source);
        let corner = self.tree.window_place(shown).map_or(at, |place| place.origin);
        let grab = Point::new(at.x - corner.x, at.y - corner.y);
        let whole = dragging_at(&view, source).is_some_and(|its| its.secondary == Secondary::Whole);
        let dragged = part.is_some() || whole;
        let part = part.and_then(|part| self.tree.node_ref(&part));
        self.drag.state = State::Pressed(Press { at, source: noted, part, grab, button });
        dragged
    }

    /// Holds back the press `event` of the secondary button, at `at` in
    /// the window over `chain`, where it may begin a drag of a row or of an
    /// element: the collection or the element hears of it, to choose what is
    /// pressed at once, and the rest of what the press
    /// does, as opening a menu, waits for the button to come up. Returns
    /// the commands it sent, or none where the press is not held back.
    pub(super) fn hold_back_press(
        &mut self,
        chain: &[Vec<usize>],
        at: Point,
        event: &Event,
    ) -> Option<Vec<(Vec<usize>, Act)>> {
        if !self.drag_pressed(chain, at, None, Button::Secondary) {
            self.drag.state = State::Idle;
            return None;
        }
        let State::Pressed(press) = &self.drag.state else { return None };
        let source = self.tree.find(&press.source)?;
        self.drag.held_back = Some(event.clone());
        Some(self.tree.deliver(&[source], event).sent)
    }

    /// The press held back for a drag that did not begin, as the button
    /// comes up.
    pub(super) fn take_held_back(&mut self) -> Option<Event> {
        self.drag.held_back.take()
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
                if event.kind == PointerKind::Leave {
                    self.drag.held_back = None;
                }
                false
            }
            (State::Pressed(_), _) => false,
            (State::Dragging(_), PointerKind::Move | PointerKind::Enter) => {
                if !self.hand_to_desktop(app, event.modifiers) {
                    self.drag_moved(app, at, event.modifiers);
                }
                true
            }
            (State::Dragging(session), PointerKind::Button { button, pressed: false })
                if button == session.button =>
            {
                self.drag_moved(app, at, event.modifiers);
                let window = self.window_size();
                let outside =
                    at.x < 0.0 || at.y < 0.0 || at.x > window.width || at.y > window.height;
                if outside && let Some(session) = self.take_dragging(app) {
                    self.let_go_outside(app, session);
                } else {
                    self.drop_here(app);
                }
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

    /// Holds `paths` from outside the app over the element at `at`, in the
    /// window's logical pixels, as a file manager's drag does: the files
    /// are copies, and no element of the window is told how it ends.
    #[cfg(feature = "testing")]
    pub(crate) fn hold_files<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        at: Point,
        paths: &[std::path::PathBuf],
    ) {
        let Some(view) = self.view.clone() else { return };
        let files = paths.iter().map(crate::FileRef::at);
        let data = DragData::files(files).operations(&[DropOperation::Copy, DropOperation::Link]);
        let mut session = Session::new(self.root, view, data, at);
        session.carrier = Carrier::PointerAlone;
        self.drag.state = State::Dragging(Box::new(session));
        self.drag_moved(app, at, Modifiers::default());
    }

    /// Lets go of what [`WindowHost::hold_files`] holds.
    #[cfg(feature = "testing")]
    pub(crate) fn drop_held<P: Platform>(&mut self, app: &mut Common<P>) {
        self.drop_here(app);
    }

    /// The modifiers held changed to `modifiers` while the window has a
    /// drag under way: the place under the pointer is asked again, as the operation
    /// they propose may differ.
    pub(super) fn drag_modifiers<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        modifiers: Modifiers,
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

    /// Has the list at `source` learn which of the items it has selected
    /// are busy, out of view too: those are not dragged.
    fn note_busy<P: Platform>(&mut self, app: &mut Common<P>, view: &Rc<Node>, source: &[usize]) {
        let Some(list) = self.tree.list_mut(source) else { return };
        let Some(snapshot) = list.snapshot().cloned() else { return };
        let (rows, chosen) = (Rc::clone(list.source()), list.chosen());
        let owner = owner_at(view, self.root, source);
        let busy =
            app.runtime.with_component(owner, |component| rows.busy(component, &snapshot, &chosen));
        list.note_busy(busy.unwrap_or_default());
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
        let Some(dragging) = dragging_at(&view, &source).cloned() else { return false };
        // The rows of a list that only puts them in another order carry
        // nothing that another element takes.
        let carries = dragging.source.is_some();
        let Some(method) = dragging.source.or_else(|| dragging.reorder.clone()) else {
            return false;
        };
        self.note_busy(app, &view, &source);
        let below = part.as_deref().and_then(|part| part.strip_prefix(&source[..]));
        let keys = below.and_then(|below| self.tree.drag_keys(&source, below));
        let owner = owner_at(&view, self.root, &source);
        let built = app
            .runtime
            .with_component(owner, |component| method.build(component, keys.as_deref()))
            .flatten();
        let data = match built {
            Some(Some(data)) if carries && data.kinds().is_empty() => return false,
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
        self.drag.held_back = None;
        let count = data.how_many();
        let rows = (&source[..], part.as_deref(), keys.as_deref());
        let shown = self.show_preview(app, &view, rows, count, (at, press.grab));
        let mut session = Session::new(self.root, view, data, at);
        session.home = dragging.reorder.and_then(|_| self.tree.node_ref(&source));
        (session.source, session.keys, session.button) = (source, keys, press.button);
        self.begin_session(app, session, shown, event.modifiers);
        true
    }

    /// Begins `drag`, which the widget numbered `serial` has the person drag
    /// out of it, if their press is still on it and drags nothing yet.
    pub(super) fn begin_drag<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        drag: Begun,
    ) {
        let Some(mut data) = drag.data.borrow_mut().take() else { return };
        let place = self.pointer.pressed_place(self.tree.env().text_size);
        let is_free = matches!(self.drag.state, State::Idle | State::Pressed(_));
        let (Some((at, modifiers)), Some(view), Some(source), true) =
            (place, self.view.clone(), self.tree.path_of_serial(serial), is_free)
        else {
            data.take_done(None);
            return;
        };
        self.drag.state = State::Idle;
        let moved = self.pointer.held_moved((at, Duration::ZERO), modifiers, Default::default());
        if let Some((chain, cancel)) = self.pointer.give_up_press(&moved) {
            let sent = self.tree.deliver(&self.tree.find_all(&chain), &cancel).sent;
            self.send(app, &sent);
        }
        let shown = match drag.picture {
            Some(node) => {
                let preview = Preview { node, size: None };
                let grab = self.show_in_hand(&preview, 1, (at, drag.grab));
                (Some(preview), grab)
            }
            None => (None, Point::default()),
        };
        let mut session = Session::new(self.root, view, data, at);
        session.source = source;
        self.begin_session(app, session, shown, modifiers);
    }

    /// `session` is under way, with what it shows at the pointer, and where
    /// in that the pointer is.
    fn begin_session<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        mut session: Session,
        (preview, grab): (Option<Preview>, Point),
        modifiers: Modifiers,
    ) {
        let (at, count) = (session.pointer, session.data.how_many());
        (session.preview, session.grab) = (preview, grab);
        self.drag.state = State::Dragging(Box::new(session));
        let started = Text::message("dukui-drag-started").arg("count", count);
        let words = self.tree.env().text(&started);
        self.tree.say(words, Politeness::Assertive);
        if !self.hand_to_desktop(app, modifiers) {
            self.drag_moved(app, at, modifiers);
        }
    }

    /// The place under the pointer is asked again, as what a target there
    /// answers is another now.
    pub(super) fn drag_asks_again<P: Platform>(&mut self, app: &mut Common<P>) {
        let State::Dragging(session) = &self.drag.state else { return };
        let (at, modifiers) = (session.pointer, session.modifiers);
        self.ask_place(app, at, modifiers, false);
    }

    /// Shows what is dragged at the pointer, at `at` with the press `grab`
    /// from the corner of what it shows: the element `.drag_preview`
    /// makes, given the `keys` of the rows, at the size it takes and with
    /// `count` past one at its corner; else the row or cell of the
    /// collection the press was on (`part`), else the dragged element
    /// itself, with a badge of the count at its end. Returns the preview,
    /// and where the pointer is from its corner.
    fn show_preview<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        (source, part, keys): (&[usize], Option<&[usize]>, Option<&dyn Any>),
        count: usize,
        (at, grab): (Point, Point),
    ) -> (Option<Preview>, Point) {
        let owner = owner_at(view, self.root, source);
        let made = dragging_at(view, source)
            .and_then(|dragging| dragging.preview.clone())
            .and_then(|preview| {
                app.runtime
                    .with_component(owner, |component| preview.build(component, keys))
                    .flatten()
            });
        let preview = match made {
            Some(node) => Preview { node, size: None },
            None => {
                let shown = part.unwrap_or(source);
                let (Some(place), Some(node)) =
                    (self.tree.window_place(shown), node_of(view, shown))
                else {
                    return (None, grab);
                };
                let mut element = Element::<()>::from_node(Node::clone(&node));
                if count > 1 {
                    element = badge::counted(element, u32::try_from(count).unwrap_or(u32::MAX));
                }
                Preview { node: element.node, size: Some(place.size) }
            }
        };
        let grab = self.show_in_hand(&preview, count, (at, grab));
        (Some(preview), grab)
    }

    /// Shows `preview` of `count` things with the pointer, at `at`, `grab`
    /// from its corner, or on its edge where it is not that large. Returns
    /// where in it the pointer is.
    fn show_in_hand(
        &mut self,
        preview: &Preview,
        count: usize,
        (at, grab): (Point, Point),
    ) -> Point {
        let corner = Point::new(at.x - grab.x, at.y - grab.y);
        let laid = self.tree.set_drag_preview(&preview.node, preview.size, corner);
        let grab = Point::new(grab.x.clamp(0.0, laid.width), grab.y.clamp(0.0, laid.height));
        self.tree.move_drag_preview(Point::new(at.x - grab.x, at.y - grab.y));
        self.tree.hold_drag_preview(grab, count);
        grab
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
            self.drag.leave_target();
            self.end_drag(app, *session);
            return;
        };
        let asked = self.drag.asked.take().map(|(_, asked)| asked);
        // What a rest opened of the target stays open with what was
        // dropped there.
        self.close_sprung(app, &mem::take(&mut session.sprung), true);
        if over.own {
            self.put_elsewhere(app, *session, &over);
            return;
        }
        let Some(spec) = dragging_at(&view, &over.path).and_then(|dragging| dragging.drop.clone())
        else {
            self.end_drag(app, *session);
            return;
        };
        let wanted: Vec<DataKind> =
            spec.kinds.iter().filter(|kind| session.kinds.contains(kind)).copied().collect();
        let landed = Landed {
            place: over.place,
            operation,
            point: over.point,
            in_window: session.pointer,
            asks: session.asks(),
        };
        let name = self.tree.name_at(&over.named);
        if session.data.needs_later(&wanted) {
            self.make_later(app, *session, (&over.path, spec, asked), (wanted, landed), name);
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

    /// Has the collection the rows dragged are of send the app where the
    /// person put them, at `over`. The rows are still the source's, which
    /// hears that nothing was dropped: `.reorder`'s command says it all.
    fn put_elsewhere<P: Platform>(&mut self, app: &mut Common<P>, session: Session, over: &Over) {
        let keys = session.keys.as_deref();
        if keys.is_some_and(|keys| self.tree.reorder_dropped(&over.path, over.point, keys)) {
            let moved =
                Text::message("dukui-drag-moved-nameless").arg("count", session.data.how_many());
            let words = self.tree.env().text(&moved);
            self.tree.say(words, Politeness::Assertive);
            self.lay_out(app);
            self.run_batch(app);
        }
        let mut data = session.data;
        self.tell_source(app, &mut data, (session.root, &session.view, &session.source), None);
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
        self.ask_confirm(app, held, act.emphasis());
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
        (target, spec, answers): (&[usize], DropSpec, Option<Rc<dyn AcceptSource>>),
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
        let asked = Wanted { kinds: wanted.clone(), change: session.modifiers.alt };
        let job = move || {
            // A window that closed meanwhile has no drop to serve.
            let _ = answer.send(task(&asked));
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
            asked: answers,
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
                        (waiting.data, waiting.asked),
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
                        (waiting.data, waiting.asked),
                        (waiting.root, &waiting.view, &waiting.source),
                        &failed,
                    );
                }
                (Err(error), _) => {
                    log::info(format_args!("a drop's data could not be made: {error}"));
                    let failed = Text::message("dukui-drag-failed").arg("reason", reason(&error));
                    self.drag_failed(
                        app,
                        (waiting.data, waiting.asked),
                        (waiting.root, &waiting.view, &waiting.source),
                        &failed,
                    );
                }
            }
        }
    }

    /// A drop whose data could not be made: the reader hears `why`, and
    /// the source is told nothing was dropped, as is the target, which `asked`
    /// answered for.
    fn drag_failed<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        (mut data, asked): (DragData, Option<Rc<dyn AcceptSource>>),
        source: (InstanceId, &Rc<Node>, &[usize]),
        why: &Text,
    ) {
        if let Some(asked) = asked {
            asked.left();
        }
        let words = self.tree.env().text(why);
        self.tree.say(words, Politeness::Assertive);
        self.tell_source(app, &mut data, source, None);
    }

    /// Cancels the drag under way, if one is.
    pub(super) fn cancel_drag<P: Platform>(&mut self, app: &mut Common<P>) {
        if let Some(session) = self.take_dragging(app) {
            self.end_drag(app, *session);
        }
    }

    /// Takes the drag under way, if one is, and what it shows.
    fn take_dragging<P: Platform>(&mut self, app: &mut Common<P>) -> Option<Box<Session>> {
        let State::Dragging(session) = mem::take(&mut self.drag.state) else { return None };
        self.tree.set_drop_highlight(None);
        self.tree.clear_drag_preview();
        self.set_cursor(app, CursorShape::Default);
        self.drag.leave_target();
        Some(session)
    }

    /// Ends `session`, which was let go off the app's windows where nothing
    /// takes it, and tells its source so.
    pub(in crate::host) fn let_go_outside<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        mut session: Box<Session>,
    ) {
        let outside = session.data.take_outside();
        let (root, view) = (session.root, Rc::clone(&session.view));
        let source = session.source.clone();
        self.end_drag(app, *session);
        if let Some(command) = outside {
            self.send_source(app, command, (root, &view, &source));
        }
    }

    /// Ends the drag for a modal dialog that opened over the window, or
    /// the press that could have become one, as the button that is still
    /// down comes up over what the person is kept from. One that windowd
    /// carries goes on over the app's other windows.
    pub(super) fn end_drag_behind<P: Platform>(&mut self, app: &mut Common<P>) {
        if let Some(session) = self.give_drag(app) {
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
        self.close_sprung(app, &mem::take(&mut session.sprung), false);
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
        if let Some(done) = data.take_done(operation) {
            self.send_source(app, done, (root, view, source));
        }
    }

    /// Sends `command` to the component of the element at `source` of the
    /// view of the window whose root is `root`, and runs what that sends.
    fn send_source<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        command: Box<dyn crate::command::AnyCommand>,
        (root, view, source): (InstanceId, &Rc<Node>, &[usize]),
    ) {
        let told = Act::new(Rc::from(command), Route::Own);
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

    /// Hands the drag under way to windowd, if it has something for other
    /// programs or the app has another window open for it to go to, and
    /// returns whether it did: windowd says at once which of the app's
    /// windows the pointer is over. A drag that windowd cannot carry stays
    /// with the pointer.
    fn hand_to_desktop<P: Platform>(&mut self, app: &mut Common<P>, modifiers: Modifiers) -> bool {
        let State::Dragging(session) = &mut self.drag.state else { return false };
        if session.carrier != Carrier::Pointer || app.drag.is_some() {
            return false;
        }
        let offer = session.data.offer(app.runtime.service());
        if app.open_windows < 2 && offer.contents.is_empty() {
            return false;
        }
        let effects = session.data.allowed().iter().copied().map(DropOperation::effect).collect();
        let picture = Some(()).filter(|()| !offer.contents.is_empty());
        let picture = picture.and_then(|()| self.tree.drag_picture());
        let out = DragOut { offer, effects, asks: session.asks(), picture };
        if let Err(error) = app.platform.start_drag(self.id, out) {
            log::info(format_args!("the drag stays in its window: {error}"));
            session.carrier = Carrier::PointerAlone;
            return false;
        }
        session.carrier = Carrier::Desktop;
        self.pointer.released_elsewhere();
        self.set_cursor(app, CursorShape::Default);
        let session = self.give_drag(app);
        app.drag = Some(AppDrag { from: Whose::Own(self.id), session, modifiers });
        true
    }

    /// Gives up the drag windowd carries, if the window has it, and shows
    /// nothing of it more.
    pub(super) fn give_drag<P: Platform>(&mut self, app: &mut Common<P>) -> Option<Box<Session>> {
        match &self.drag.state {
            State::Dragging(session) if session.carrier == Carrier::Desktop => {}
            _ => return None,
        }
        let State::Dragging(mut session) = mem::take(&mut self.drag.state) else { return None };
        self.tree.set_drop_highlight(None);
        self.tree.clear_drag_preview();
        (session.over, session.rest, session.edge) = (None, None, None);
        self.drag.leave_target();
        self.close_sprung(app, &mem::take(&mut session.sprung), false);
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
    pub(super) fn drag_carried<P: Platform>(&mut self, app: &mut Common<P>, event: &DragEvent) {
        let Some(drag) = app.drag.as_mut() else { return };
        let modifiers = drag.modifiers;
        let (&DragEvent::Enter { x, y, .. }
        | &DragEvent::Motion { x, y }
        | &DragEvent::Drop { x, y }) = event
        else {
            let given = self.give_drag(app);
            if let Some(drag) = app.drag.as_mut()
                && given.is_some()
            {
                drag.session = given;
            }
            return;
        };
        let text_size = self.tree.env().text_size;
        let at = Point::new(x / text_size, y / text_size);
        if !self.drag.dragging()
            && let Some(session) = drag.session.take().or_else(|| self.brought_here(app, at))
        {
            if let Some(preview) = &session.preview {
                let count = session.data.how_many();
                self.show_in_hand(preview, count, (at, session.grab));
            }
            self.drag.state = State::Dragging(session);
            self.show_beside(app, at);
        }
        self.drag_moved(app, at, modifiers);
        if matches!(event, DragEvent::Drop { .. }) {
            self.drop_here(app);
        }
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
