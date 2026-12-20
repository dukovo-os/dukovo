// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One window's tree of widgets: the views shown in it, laid out, painted,
//! hit-tested, sent events and described to the screen reader.
//!
//! [`WindowTree::show`] matches a view's elements to the last view's
//! (`reconcile`), builds the widgets of new nodes and gives the others
//! their new elements, marking what must be laid out, painted or described
//! again. [`WindowTree::layout`] runs a pass (`pass`) over what changed;
//! [`WindowTree::paint`] records the window into a scene;
//! [`WindowTree::hit`] and [`WindowTree::event`] follow every transform
//! and clip to the widgets under a point; [`WindowTree::access_nodes`]
//! gives each widget's accessibility node with its bounds, and
//! [`WindowTree::access`] the AccessKit tree they make (`adapter`), whose
//! nodes the screen reader's requests name ([`WindowTree::perform`]).
//!
//! The tree keeps what changed of the window's pixels since its last
//! paint ([`WindowTree::take_damage`]): the places of the widgets whose
//! own look changed, as their updates and events said, or the whole
//! window once anything is laid out again or the environment changes.
//!
//! Nodes are named by their path, the child indexes from the root. A part
//! shows its own view where its holder's view places it: the launch puts
//! the part's view in as the part node's one child, which is laid out as
//! a stack. When a window shows something wrong, compare its access nodes
//! and the places of `node(path)` with what the view describes; a debug
//! build's log names every element that does not fit, once.

pub(crate) mod access;
mod adapter;
pub(crate) mod env;
pub(crate) mod focus;
mod hit;
mod lists;
pub(crate) mod paint;
pub(crate) mod pass;
mod scrolls;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use accesskit::{Action as Asks, ActionData, ActionRequest, NodeId, TreeUpdate};
use dukui_platform::CursorShape;
use dukui_render::geometry::{self, Point, Rect, Size};
use dukui_render::scene::Scene;
use dukui_tokens::Token;

use crate::CommandState;
use crate::access::{Action, Politeness};
use crate::access_keys::AccessKey;
use crate::element::{Act, Kind, Node};
use crate::layout::Layers;
use crate::modifiers::Modifiers;
use crate::reconcile::{Retained, reconcile};
use crate::render::Painter;
use crate::standard::Standard;
use crate::style::{ControlSize, Scheme};
use crate::widget::{
    BuildCx, Constraints, Dirty, Effect, Event, EventCx, Handled, Loop, Popup, TextInputState,
    UpdateCx, Widget,
};
use access::{AccessNode, Numbers};
use adapter::Adapter;
use env::{CommandStates, Env, Inherited};
use focus::Focus;
use pass::Pass;

/// A window's widgets.
pub(crate) struct WindowTree {
    env: Env,
    root: Option<Retained>,
    /// The view `root` shows, which its widgets read again when the
    /// person's languages change.
    view: Option<Rc<Node>>,
    /// The window's size in logical pixels at the last layout.
    size: Size,
    /// The number of the last layout pass.
    pass: u64,
    /// The keyboard's focus.
    focus: focus::Held,
    /// The paths of the widgets the pointer was last over, the deepest
    /// first.
    hover: Vec<Vec<usize>>,
    /// The numbers its widgets' accessibility nodes take.
    numbers: Numbers,
    adapter: Adapter,
    /// What the window had the reader say, which a test reads back.
    #[cfg(feature = "testing")]
    said: Vec<(String, Politeness)>,
    /// What changed of the window's pixels since its last paint.
    damage: Damage,
    /// What the widgets' events asked of the host beyond their commands,
    /// each with the serial of the widget that asked, in order.
    effects: Vec<(u64, Effect)>,
    /// The app's clock, which the events delivered next carry.
    time: Duration,
    /// Whether lists draw their rows into layers of their own.
    layered: bool,
    /// The layers the last paint's lists drew into.
    scroll_layers: Vec<crate::render::ScrollLayer>,
}

/// What changed of a window's pixels.
enum Damage {
    /// The widgets at these paths look different where they are.
    Widgets(Vec<Vec<usize>>),
    /// The whole window may.
    All,
}

/// The list a widget of the window shows over it while it is open.
pub(crate) struct Shown {
    /// The path of the widget that shows it, which it sends events to.
    pub(crate) owner: Vec<usize>,
    /// Where that widget is in the window.
    pub(crate) anchor: Rect,
    pub(crate) popup: Popup,
}

/// What an event did.
#[derive(Default)]
pub(crate) struct Dispatched {
    /// Whether a widget handled it.
    pub(crate) handled: bool,
    /// The commands the widgets sent, in order, each with the path of the
    /// widget that sent it.
    pub(crate) sent: Vec<(Vec<usize>, Act)>,
    /// The pointer's shape the deepest widget that named one asked for.
    pub(crate) cursor: Option<CursorShape>,
}

impl WindowTree {
    pub(crate) fn new(env: Env) -> WindowTree {
        WindowTree {
            env,
            root: None,
            view: None,
            size: Size::default(),
            pass: 0,
            focus: focus::Held::default(),
            hover: Vec::new(),
            numbers: Numbers::new(),
            adapter: Adapter::new(),
            #[cfg(feature = "testing")]
            said: Vec::new(),
            damage: Damage::All,
            effects: Vec::new(),
            time: Duration::ZERO,
            layered: false,
            scroll_layers: Vec::new(),
        }
    }

    /// Takes a changed environment (a scale, a text size, a direction, a
    /// scheme, the person's languages), after which everything is laid
    /// out and painted again. Other languages come as another
    /// `Rc<Translations>`: the widgets are given the view they show once
    /// more, so each formats its words in the person's languages.
    pub(crate) fn set_env(&mut self, env: Env) {
        let retranslated = !Rc::ptr_eq(&self.env.translations, &env.translations);
        self.env = env;
        self.damage = Damage::All;
        let Some(root) = &mut self.root else { return };
        mark_all(root);
        if retranslated && let Some(view) = &self.view {
            update(root, view, &self.env, &mut Vec::new(), &mut Vec::new(), &mut self.effects);
        }
    }

    /// Gives the widgets the answers of `command_state`, which they read
    /// when the next view is shown.
    pub(crate) fn set_command_states(&mut self, states: CommandStates) {
        self.env.set_command_states(states);
    }

    /// Gives the buttons the access keys the window's buttons were
    /// assigned, and paints again the buttons at `paths` when they show.
    pub(crate) fn set_access_keys(
        &mut self,
        keys: HashMap<&'static str, AccessKey>,
        paths: &[Vec<usize>],
    ) {
        self.env.set_access_keys(keys);
        if self.env.access_keys_shown() {
            paths.iter().for_each(|path| self.damage_path(path.clone()));
        }
    }

    /// Shows the access keys, underlined in the buttons at `paths`, while
    /// Alt is held.
    pub(crate) fn show_access_keys(&mut self, shown: bool, paths: &[Vec<usize>]) {
        if self.env.access_keys_shown() != shown {
            self.env.set_access_keys_shown(shown);
            paths.iter().for_each(|path| self.damage_path(path.clone()));
        }
    }

    /// Has the window's lists draw their rows into layers of their own,
    /// which the render thread scrolls (`layered`), or into the window's
    /// scene, as while an overlay is drawn over them.
    pub(crate) fn set_layered(&mut self, layered: bool) {
        if layered != self.layered {
            self.layered = layered;
            // The lists' rows leave the window's scene, or come back to it.
            self.damage = Damage::All;
        }
    }

    /// The layers the last paint's lists drew into, in paint order.
    pub(crate) fn take_scroll_layers(&mut self) -> Vec<crate::render::ScrollLayer> {
        std::mem::take(&mut self.scroll_layers)
    }

    /// The environment the widgets read.
    pub(crate) fn env(&self) -> &Env {
        &self.env
    }

    /// Shows the view whose root is `root`.
    pub(crate) fn show(&mut self, root: &Rc<Node>) {
        let mut retained = reconcile(self.root.take(), root, "the window");
        let mut repainted = Vec::new();
        update(&mut retained, root, &self.env, &mut Vec::new(), &mut repainted, &mut self.effects);
        if let Damage::Widgets(paths) = &mut self.damage {
            paths.append(&mut repainted);
        }
        self.root = Some(retained);
        self.view = Some(Rc::clone(root));
    }

    /// Whether a layout pass has work to do.
    pub(crate) fn needs_layout(&self) -> bool {
        self.root.as_ref().is_some_and(|root| root.dirty.layout)
    }

    /// Whether the window looks different from its last paint.
    pub(crate) fn needs_paint(&self) -> bool {
        self.root.as_ref().is_some_and(|root| root.dirty.paint)
    }

    /// Lays the window out at `size` logical pixels. Returns whether it
    /// was laid out anew, as after a change or at another size, which may
    /// show other nodes.
    pub(crate) fn layout(&mut self, size: Size) -> bool {
        let Some(root) = &mut self.root else { return false };
        if !root.dirty.layout && size == self.size {
            return false;
        }
        self.size = size;
        self.pass += 1;
        self.damage = Damage::All;
        let pass = Pass { env: &self.env, number: self.pass };
        let around = Inherited::root(&self.env);
        let measure = pass::measure(&pass, root, Constraints::tight(size), around);
        let place = Rect::new(Point::new(0.0, 0.0), measure.size);
        root.laid.relative = place;
        root.laid.placed = true;
        pass::settle(root, place, self.env.device_scale(), self.env.direction);
        true
    }

    /// Records the window, its ground and its widgets, into a scene at the
    /// window's device scale.
    pub(crate) fn paint(&mut self) -> Scene {
        let mut scene = Scene::new(self.env.device_scale());
        let window = Rect::new(Point::new(0.0, 0.0), self.size);
        let mut painter = Painter::new(&mut scene, window);
        painter.fill(&window, paint::color(self.env.tokens().color(Token::Background)));
        let ring = match (&self.root, self.focus()) {
            (Some(root), Some(path)) if self.ring_shown() => {
                focus::node_at(root, path).map(|node| node.serial)
            }
            _ => None,
        };
        let layers = std::cell::RefCell::new(Vec::new());
        if let Some(root) = &mut self.root {
            let layers = self.layered.then_some(&layers);
            let walk = paint::PaintWalk { env: &self.env, ring, layers };
            paint::paint_node(&walk, root, &mut painter, Inherited::root(&self.env));
            clear(root, |dirty| dirty.paint = false);
        }
        self.scroll_layers = layers.into_inner();
        scene
    }

    /// What changed of the window's pixels since the last paint, in its
    /// logical pixels, a little beyond each widget's place for what it
    /// draws around itself (a focus ring, a shadow's edge); none for all of
    /// it. The next change is counted from here.
    pub(crate) fn take_damage(&mut self) -> Option<Vec<Rect>> {
        let Damage::Widgets(paths) =
            std::mem::replace(&mut self.damage, Damage::Widgets(Vec::new()))
        else {
            return None;
        };
        let root = self.root.as_ref()?;
        Some(
            paths
                .iter()
                .filter_map(|path| window_place(root, path))
                .map(|place| place.outset(AROUND))
                .collect(),
        )
    }

    /// The paths of the widgets under `point`, in the window's logical
    /// pixels: the deepest first, then each one above it to the root.
    pub(crate) fn hit(&self, point: Point) -> Vec<Vec<usize>> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            hit::hit(&self.env, root, point, &mut Vec::new(), &mut found);
        }
        found
    }

    /// The widgets a touch at `point` is for, the deepest first: those
    /// under it, unless a control's touch target holds the point, 40 by
    /// 40 logical pixels around its center and never smaller than the
    /// control, where a finger's touch lands (section 16.3); where two
    /// targets meet, the control whose center is nearer wins. Returns them
    /// with the place the touch lands on: the control's center when its
    /// target took a touch beside it.
    pub(crate) fn hit_touch(&self, point: Point) -> (Vec<Vec<usize>>, Point) {
        let Some(root) = &self.root else { return (Vec::new(), point) };
        let mut nearest: Option<(f64, Point)> = None;
        focus::walk(root, &mut Vec::new(), &mut |node, path| {
            if focus::focusable(node) != Focus::Stop {
                return;
            }
            let Some(place) = window_place(root, path) else { return };
            let center = place.center();
            let half =
                (place.width().max(TOUCH_TARGET) / 2.0, place.height().max(TOUCH_TARGET) / 2.0);
            let (dx, dy) = ((point.x - center.x).abs(), (point.y - center.y).abs());
            if dx > half.0 || dy > half.1 {
                return;
            }
            let distance = dx.hypot(dy);
            if nearest.is_none_or(|(kept, _)| distance < kept) {
                nearest = Some((distance, center));
            }
        });
        let under = self.hit(point);
        match nearest {
            // A touch on a control lands on it, as a click does.
            Some(_) if under.iter().any(|path| self.takes_focus(path)) => (under, point),
            Some((_, center)) => (self.hit(center), center),
            None => (under, point),
        }
    }

    /// Whether the widget at `path` takes the keyboard's focus.
    fn takes_focus(&self, path: &[usize]) -> bool {
        self.node(path).is_some_and(|node| focus::focusable(node) == Focus::Stop)
    }

    /// Sends `event` to the widget it is for and up through the widgets
    /// above it until one handles it: a pointer's and a scroll's to the
    /// widgets under the pointer, a key's and an action's to the focus.
    ///
    /// A widget the pointer has gone from is sent a pointer event of phase
    /// `Leave`, so its hover look ends when the pointer moves onto another
    /// widget or out of the window.
    pub(crate) fn event(&mut self, event: &Event) -> Dispatched {
        let chain = match event.position() {
            Some(point) => self.hit(point),
            None => self.focus.path.as_deref().map_or_else(Vec::new, above),
        };
        let mut left = Dispatched::default();
        if matches!(event, Event::Pointer(_)) {
            let over = if event.is_leave() { Vec::new() } else { chain.clone() };
            for gone in std::mem::replace(&mut self.hover, over.clone()) {
                if !over.contains(&gone) {
                    let mut sent = Vec::new();
                    self.deliver_one(&gone, &[], &Event::left(), &mut sent, &mut left.cursor);
                    left.sent.extend(sent.into_iter().map(|act| (gone.clone(), act)));
                }
            }
        }
        let mut dispatched = self.deliver(&chain, event);
        left.sent.append(&mut dispatched.sent);
        dispatched.sent = left.sent;
        dispatched
    }

    /// The list the first widget in reading order that has one open shows
    /// over the window.
    pub(crate) fn popup(&self) -> Option<Shown> {
        let root = self.root.as_ref()?;
        let mut found = None;
        focus::walk(root, &mut Vec::new(), &mut |node, path| {
            if found.is_none()
                && let Some(popup) = node.state.as_ref().and_then(|widget| widget.popup())
            {
                found = Some((path.to_vec(), popup));
            }
        });
        let (owner, popup) = found?;
        let anchor = window_place(root, &owner)?;
        Some(Shown { owner, anchor, popup })
    }

    /// Sends the screen reader's `action` to the widget whose node is
    /// `node`, and up from it: nothing when the node does not offer the
    /// action, as a reader's mistake is dropped.
    pub(crate) fn act(&mut self, node: NodeId, action: Action) -> Dispatched {
        let Some(path) = self.path_of(node).filter(|_| self.adapter.takes(node, &action)) else {
            return Dispatched::default();
        };
        if action == Action::Focus {
            // The reader's focus is the keyboard's (section 17.1): a row of
            // a list takes none, so the list around it does, and the
            // action tells the list which row.
            self.focus_at_or_around(&path);
        }
        if action == Action::ScrollIntoView {
            // The scrolls around the node bring it into sight; the widget
            // itself has nothing to do.
            self.reveal(&path);
            return Dispatched { handled: true, ..Dispatched::default() };
        }
        let chain = above(&path);
        self.deliver(&chain, &Event::Action(action))
    }

    /// The path of the widget whose node is `node`, as the tree holds it:
    /// a view shown since the reader was last told may have moved it.
    fn path_of(&self, node: NodeId) -> Option<Vec<usize>> {
        fn find(node: &Retained, id: u32, path: &mut Vec<usize>) -> bool {
            if node.access_id == Some(id) {
                return true;
            }
            for (index, child) in node.children.iter().enumerate() {
                path.push(index);
                if find(child, id, path) {
                    return true;
                }
                path.pop();
            }
            false
        }
        let id = u32::try_from(node.0).ok()?;
        let mut path = Vec::new();
        find(self.root.as_ref()?, id, &mut path).then_some(path)
    }

    /// Does what the screen reader's `request` asks: an action goes to the
    /// widget of the node it names ([`WindowTree::act`]), and a named
    /// command is the one the node's element offers, sent as the widget
    /// would send it. A value that is no number, and a request DukUI has
    /// no action for, do nothing.
    pub(crate) fn perform(&mut self, request: &ActionRequest) -> Dispatched {
        let node = request.target_node;
        let action = match (request.action, &request.data) {
            (Asks::CustomAction, Some(ActionData::CustomAction(number))) => {
                return self.run_offered(node, *number);
            }
            (Asks::Click, _) => Action::Default,
            (Asks::Focus, _) => Action::Focus,
            (Asks::ScrollIntoView, _) => Action::ScrollIntoView,
            (Asks::Increment, _) => Action::Increment,
            (Asks::Decrement, _) => Action::Decrement,
            (Asks::Expand, _) => Action::Expand,
            (Asks::Collapse, _) => Action::Collapse,
            (Asks::ShowContextMenu, _) => Action::ShowMenu,
            (Asks::SetValue, Some(ActionData::NumericValue(value))) if value.is_finite() => {
                Action::SetValue(*value)
            }
            (Asks::SetValue, Some(ActionData::Value(value))) => match value.trim().parse::<f64>() {
                Ok(value) if value.is_finite() => Action::SetValue(value),
                _ => return Dispatched::default(),
            },
            (Asks::SetTextSelection, Some(ActionData::SetTextSelection(selection))) => {
                match self.adapter.selection(node, selection) {
                    Some(bytes) => Action::SetSelection(bytes),
                    None => return Dispatched::default(),
                }
            }
            _ => return Dispatched::default(),
        };
        self.act(node, action)
    }

    /// Runs the command whose custom action is `number` on the node
    /// `node`. In a group read as one, that is first a command a part of
    /// it offers, or a control in it, which is pressed as the reader would
    /// press it (section 17.2); then the first command the node's element,
    /// or one above it, offers, sent as the widget would send it.
    fn run_offered(&mut self, node: NodeId, number: i32) -> Dispatched {
        let (Some(path), Some(id)) = (self.path_of(node), self.adapter.command(node, number))
        else {
            return Dispatched::default();
        };
        let id = id.to_owned();
        if let Some(group) = self.node(&path).filter(|group| group.modifiers.read_as_one) {
            let mut at = path.clone();
            match inside(group, &id, &mut at) {
                Some(Inside::Offer(offer)) => {
                    return Dispatched { handled: true, sent: vec![(at, offer)], cursor: None };
                }
                Some(Inside::Control) => {
                    return self.deliver(&above(&at), &Event::Action(Action::Default));
                }
                None => {}
            }
        }
        let offered = above(&path).into_iter().find_map(|path| {
            let offers = &self.node(&path)?.offers;
            let offer = offers.iter().find(|offer| offer.command.id() == id).cloned()?;
            Some((path, offer))
        });
        Dispatched { handled: offered.is_some(), sent: offered.into_iter().collect(), cursor: None }
    }

    /// Each widget's accessibility node, with its bounds and children.
    /// Bounds and text runs are in the window's points, as
    /// dukovo-accessibility(7) and the test driver read them: logical
    /// pixels times the text size.
    pub(crate) fn access_nodes(&mut self) -> Vec<AccessNode> {
        let mut nodes = Vec::new();
        if let Some(root) = &mut self.root {
            if self.numbers.spent() {
                access::forget_numbers(root);
                self.numbers = Numbers::new();
                self.adapter.restart();
            }
            let window = geometry::Transform::scale(self.env.text_size);
            access::describe(root, window, &mut Vec::new(), &mut self.numbers, &mut nodes);
            clear(root, |dirty| dirty.access = false);
        }
        nodes
    }

    /// The names the screen reader reads for the children of the widget at
    /// `path`, in the person's language, as typing to find reads a list's
    /// rows by them. A child the last layout did not place has none.
    pub(crate) fn child_names(&mut self, path: &[usize]) -> Vec<Option<String>> {
        let Some(mut node) = self.root.as_mut() else { return Vec::new() };
        for &index in path {
            let Some(child) = node.children.get_mut(index) else { return Vec::new() };
            node = child;
        }
        let (numbers, env) = (&mut self.numbers, &self.env);
        let mut at = path.to_vec();
        let mut names = Vec::with_capacity(node.children.len());
        for (index, child) in node.children.iter_mut().enumerate() {
            let mut nodes = Vec::new();
            if child.laid.placed {
                at.push(index);
                let window = geometry::Transform::identity();
                access::describe(child, window, &mut at, numbers, &mut nodes);
                at.pop();
            }
            let name = match nodes.as_slice() {
                [row] => row.node.name().map(|name| env.text(name)),
                _ => None,
            };
            names.push(name);
        }
        names
    }

    /// The motions the placed widgets run over and over on the render
    /// thread, with where the part that moves is in the window.
    pub(crate) fn loops(&self) -> Vec<Loop> {
        fn walk(node: &Retained, out: &mut Vec<Loop>) {
            if let Some(widget) = &node.state {
                out.extend(widget.loops(node.content));
            }
            for child in node.children.iter().filter(|child| child.laid.placed) {
                walk(child, out);
            }
        }
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            walk(root, &mut found);
        }
        found
    }

    /// The window's tree for the screen reader, for a window titled
    /// `title`: the whole tree after [`WindowTree::restart_access`] and the
    /// first time, and then what changed, or none when nothing did.
    pub(crate) fn access(&mut self, title: &str) -> Option<TreeUpdate> {
        let nodes = self.access_nodes();
        // A widget that is one stop with parts the keyboard moves among,
        // as a list's rows, has the reader's focus on the part.
        let focus_path = self.focus.path.as_deref().map(|path| {
            let mut path = path.to_vec();
            let widget = self.node(&path).and_then(|node| node.state.as_ref());
            path.extend(widget.map_or_default(|widget| widget.focused_path()));
            path
        });
        let focus = focus_path.as_deref().and_then(|path| focused(&nodes, path));
        self.adapter.update(&nodes, title, focus, &self.env)
    }

    /// Has the screen reader say `words`: why a key's command cannot run,
    /// or what an app announced.
    pub(crate) fn say(&mut self, words: String, politeness: Politeness) {
        #[cfg(feature = "testing")]
        self.said.push((words.clone(), politeness));
        self.adapter.say(words, politeness);
    }

    /// Everything the window had the screen reader say, in order, with how
    /// soon.
    #[cfg(feature = "testing")]
    pub(crate) fn said(&self) -> &[(String, Politeness)] {
        &self.said
    }

    /// A screen reader begins to listen: the next update holds the whole
    /// tree.
    pub(crate) fn restart_access(&mut self) {
        self.adapter.restart();
    }

    /// The node at `path`.
    pub(crate) fn node(&self, path: &[usize]) -> Option<&Retained> {
        let mut node = self.root.as_ref()?;
        for &index in path {
            node = node.children.get(index)?;
        }
        Some(node)
    }

    /// Where the caret of the widget with the focus is in the window, in
    /// logical pixels, when that widget takes typed text.
    pub(crate) fn focused_caret(&self) -> Option<Rect> {
        let (state, origin) = self.focused_text_input()?;
        Some(Rect::new(
            Point::new(origin.x + state.caret.left(), origin.y + state.caret.top()),
            state.caret.size,
        ))
    }

    /// What the widget with the focus tells the input method, when it
    /// takes typed text, with where its content's top-left corner is in
    /// the window, in logical pixels, as last laid out.
    pub(crate) fn focused_text_input(&self) -> Option<(TextInputState, Point)> {
        let node = self.node(self.focus()?)?;
        let state = node.state.as_ref()?.text_input()?;
        Some((state, Point::new(node.content.left(), node.content.top())))
    }

    /// The edit commands the widget with the focus handles, each with
    /// whether it can run now.
    pub(crate) fn focused_standards(&self) -> Vec<(Standard, CommandState)> {
        self.focus()
            .and_then(|path| self.node(path))
            .and_then(|node| node.state.as_ref())
            .map_or_else(Vec::new, |widget| widget.standards())
    }

    /// The serial of the widget with the focus, which stays its own while
    /// the views around it change.
    pub(crate) fn focused_serial(&self) -> Option<u64> {
        Some(self.node(self.focus()?)?.serial)
    }

    /// The path of the widget whose serial is `serial`, if it still shows.
    pub(crate) fn path_of_serial(&self, serial: u64) -> Option<Vec<usize>> {
        focus::find_serial(self.root.as_ref()?, serial)
    }

    /// The serial of the widget at `path`.
    pub(crate) fn serial_at(&self, path: &[usize]) -> Option<u64> {
        Some(self.node(path)?.serial)
    }

    /// The paths of the widget whose serial is `serial` and of each above
    /// it, the widget's first, as a key's event goes up them; none when it
    /// no longer shows.
    pub(crate) fn chain_of_serial(&self, serial: u64) -> Vec<Vec<usize>> {
        self.path_of_serial(serial).map_or_else(Vec::new, |path| above(&path))
    }

    /// The whole window, in logical pixels, as last laid out.
    pub(crate) fn area(&self) -> Rect {
        Rect::new(Point::new(0.0, 0.0), self.size)
    }

    /// Where the widget with the focus is in the window, in logical pixels.
    pub(crate) fn focused_place(&self) -> Option<Rect> {
        Some(self.node(self.focus()?)?.place)
    }

    /// Sends `event` to the widget with the focus alone, as the input
    /// method's text and an edit command are: no widget above it takes
    /// what the focused one leaves.
    pub(crate) fn deliver_focused(&mut self, event: &Event) -> Dispatched {
        let Some(path) = self.focus().map(<[usize]>::to_vec) else { return Dispatched::default() };
        self.deliver(&[path], event)
    }

    /// Sends `event` to the widget whose serial is `serial` alone, as the
    /// answer to what it asked; nothing when it no longer shows.
    pub(crate) fn deliver_to_serial(&mut self, serial: u64, event: &Event) -> Dispatched {
        let Some(path) = self.path_of_serial(serial) else { return Dispatched::default() };
        self.deliver(&[path], event)
    }

    /// Has the events delivered next carry `now`, the app's clock.
    pub(crate) fn set_time(&mut self, now: Duration) {
        self.time = now;
    }

    /// What the widgets' events asked of the host since this was last
    /// asked, each with the serial of the widget that asked, in order.
    pub(crate) fn take_effects(&mut self) -> Vec<(u64, Effect)> {
        std::mem::take(&mut self.effects)
    }

    /// The numbers the screen reader knows the widgets by that the
    /// keyboard's focus can land on, in view order, which is the focus
    /// order.
    #[cfg(feature = "testing")]
    pub(crate) fn focusable_numbers(&self) -> Vec<u32> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, _| {
                if focus::focusable(node) != focus::Focus::None
                    && let Some(id) = node.access_id
                {
                    found.push(id);
                }
            });
        }
        found
    }

    /// For each widget whose element carries `.accessible_name`: its
    /// number, the name it was given, and the label its widget shows, as
    /// the person reads them.
    #[cfg(feature = "testing")]
    pub(crate) fn given_names(&self) -> Vec<(u32, String, String)> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, _| {
                let (Some(id), Some(given), Some(widget)) =
                    (node.access_id, &node.modifiers.accessible_name, &node.state)
                else {
                    return;
                };
                let mut written = crate::access::Node::default();
                widget
                    .accessibility(&crate::widget::AccessCx { bounds: node.content }, &mut written);
                if written.reads_content() {
                    return;
                }
                if let Some(shown) = written.name() {
                    found.push((id, self.env.text(given), self.env.text(shown)));
                }
            });
        }
        found
    }

    /// Sends `event` to the widgets of `chain` in turn, the first first,
    /// until one handles it: a pointer's event made the widget's own. Each
    /// widget after the first learns which of its children the event comes
    /// up from.
    pub(crate) fn deliver(&mut self, chain: &[Vec<usize>], event: &Event) -> Dispatched {
        let mut dispatched = Dispatched::default();
        let target = chain.first().cloned().unwrap_or_default();
        for path in chain {
            let event = match event.position().and_then(|point| self.local(path, point)) {
                Some(local) => event.at(local),
                None => event.clone(),
            };
            let mut sent = Vec::new();
            let below = target.strip_prefix(path.as_slice()).unwrap_or_default();
            let handled = self.deliver_one(path, below, &event, &mut sent, &mut dispatched.cursor);
            dispatched.sent.extend(sent.into_iter().map(|act| (path.clone(), act)));
            if handled == Handled::Yes {
                dispatched.handled = true;
                break;
            }
        }
        dispatched
    }

    /// Sends `event` to the widget at `path`, coming up from the widget
    /// `below` it where it does, and marks what it changed on it and every
    /// node above it.
    fn deliver_one(
        &mut self,
        path: &[usize],
        below: &[usize],
        event: &Event,
        sent: &mut Vec<Act>,
        cursor: &mut Option<CursorShape>,
    ) -> Handled {
        let reduce_motion = self.env.reduce_motion;
        let Some(root) = self.root.as_mut() else { return Handled::No };
        let mut dirty = Dirty::default();
        let mut effects = Vec::new();
        let (handled, serial) = {
            let mut node = &mut *root;
            for &index in path {
                let Some(child) = node.children.get_mut(index) else { return Handled::No };
                node = child;
            }
            let Some(widget) = &mut node.state else { return Handled::No };
            let mut cx = EventCx {
                size: node.content.size,
                direction: node.laid.direction,
                sent,
                effects: &mut effects,
                dirty: &mut dirty,
                cursor,
                now: self.time,
                reduce_motion,
                below,
            };
            (widget.event(&mut cx, event), node.serial)
        };
        self.effects.extend(effects.into_iter().map(|effect| (serial, effect)));
        mark_path(root, path, dirty);
        if dirty.paint
            && !dirty.layout
            && let Damage::Widgets(paths) = &mut self.damage
        {
            paths.push(path.to_vec());
        }
        handled
    }

    /// Marks the widget at `path` to be painted again where it is, as when
    /// the focus ring comes to it or leaves it.
    pub(crate) fn damage_path(&mut self, path: Vec<usize>) {
        let Some(root) = &mut self.root else { return };
        if focus::node_at(root, &path).is_none() {
            return;
        }
        mark_path(root, &path, Dirty { layout: false, paint: true, access: false });
        if let Damage::Widgets(paths) = &mut self.damage {
            paths.push(path);
        }
    }

    /// `point`, in the window, from the top-left corner of the content of
    /// the widget at `path`, before its transforms.
    fn local(&self, path: &[usize], point: Point) -> Option<Point> {
        let mut node = self.root.as_ref()?;
        let mut point = hit::untransformed(node, point)?;
        for &index in path {
            point = hit::unturned(node, point);
            node = node.children.get(index)?;
            point = hit::untransformed(node, point)?;
        }
        let point = hit::unturned(node, point);
        Some(Point::new(point.x - node.content.left(), point.y - node.content.top()))
    }
}

/// The number of the node of the widget at `path`, or of the nearest one
/// above it that has a node.
fn focused(nodes: &[AccessNode], path: &[usize]) -> Option<u32> {
    nodes.iter().find_map(|node| {
        if !path.starts_with(&node.path) {
            return None;
        }
        let inner = focused(&node.children, path);
        // A group around a section shares the list's path, so it holds the
        // focus only through one of its members.
        inner.or((!Numbers::is_group(node.id)).then_some(node.id))
    })
}

/// What in a group read as one runs a command by its ID.
enum Inside {
    /// A part offers it.
    Offer(Act),
    /// A control sends it when pressed.
    Control,
}

/// The first part of `node`'s subtree, below it, that offers the command
/// `id` or is a control that sends it; `path` is `node`'s, and becomes the
/// part's.
fn inside(node: &Retained, id: &str, path: &mut Vec<usize>) -> Option<Inside> {
    for (index, child) in node.children.iter().enumerate() {
        if !child.laid.placed {
            continue;
        }
        path.push(index);
        if let Some(offer) = child.offers.iter().find(|offer| offer.command.id() == id) {
            return Some(Inside::Offer(offer.clone()));
        }
        if child.sends.as_ref().is_some_and(|act| act.command.id() == id) {
            return Some(Inside::Control);
        }
        if let Some(found) = inside(child, id, path) {
            return Some(found);
        }
        path.pop();
    }
    None
}

/// `path` and the paths above it, to the root's.
fn above(path: &[usize]) -> Vec<Vec<usize>> {
    (0..=path.len()).rev().map(|end| path[..end].to_vec()).collect()
}

/// Builds the widget of a node of `kind`.
fn build(kind: &Kind, env: &Env) -> Box<dyn Widget> {
    match kind {
        Kind::Widget(kind) => kind.build(&mut BuildCx { env }),
        Kind::Empty | Kind::Part(_) => Box::new(Layers),
    }
}

/// Builds or updates the widgets of `node`'s subtree from `element`'s, and
/// returns what must be done again in it. The paths of the widgets whose own
/// look changed go to `repainted`, and what the widgets asked of the window
/// to `effects`, each with its widget's serial; `node` is at `path`.
fn update(
    node: &mut Retained,
    element: &Node,
    env: &Env,
    path: &mut Vec<usize>,
    repainted: &mut Vec<Vec<usize>>,
    effects: &mut Vec<(u64, Effect)>,
) -> Dirty {
    let mut dirty = Dirty::default();
    match (&mut node.state, &element.kind) {
        (Some(widget), Kind::Widget(kind)) => {
            let mut asked = Vec::new();
            widget.update(&**kind, &mut UpdateCx { dirty: &mut dirty, effects: &mut asked, env });
            effects.extend(asked.into_iter().map(|effect| (node.serial, effect)));
        }
        (Some(_), Kind::Empty | Kind::Part(_)) => {}
        (None, kind) => {
            node.state = Some(build(kind, env));
            dirty = Dirty::ALL;
        }
    }
    if *node.modifiers != *element.modifiers {
        // The widgets below read the scheme, the direction and the control
        // size this node's modifiers set, so they are laid out and drawn
        // again too.
        if passes_down(&node.modifiers) != passes_down(&element.modifiers) {
            node.children.iter_mut().for_each(mark_all);
        }
        node.modifiers = Rc::clone(&element.modifiers);
        dirty = Dirty::ALL;
    }
    if !same_offers(&node.offers, &element.offers) {
        node.offers.clone_from(&element.offers);
        dirty.access = true;
    }
    node.sends = match &element.kind {
        Kind::Widget(kind) => kind.command().cloned(),
        Kind::Empty | Kind::Part(_) => None,
    };
    if node.laid.children != element.children.len() {
        dirty.merge(Dirty::ALL);
    }
    if dirty.paint {
        repainted.push(path.clone());
    }
    for (index, (child, child_element)) in
        node.children.iter_mut().zip(&element.children).enumerate()
    {
        path.push(index);
        dirty.merge(update(child, child_element, env, path, repainted, effects));
        path.pop();
    }
    node.dirty.merge(dirty);
    node.dirty
}

/// Whether `kept` and `offered` are the same commands, in the same order.
fn same_offers(kept: &[Act], offered: &[Act]) -> bool {
    kept.len() == offered.len()
        && kept.iter().zip(offered).all(|(kept, offered)| kept.command.same(&*offered.command))
}

/// The least width and height of a control's touch target, in logical
/// pixels (section 16.3).
const TOUCH_TARGET: f64 = 40.0;

/// How far past a widget's place a change of its look may draw, in logical
/// pixels: the spec's 2 px focus ring and its gap, and antialiasing.
const AROUND: f64 = 4.0;

/// Where the node at `path` is in the window after every transform, if the
/// last layout placed it and every node above it.
fn window_place(root: &Retained, path: &[usize]) -> Option<Rect> {
    let mut node = root;
    let mut to_window = geometry::Transform::identity();
    for &index in path {
        let own = node.transform.map_or(to_window, |transform| transform.then(&to_window));
        to_window = node.turn.map_or(own, |turn| turn.then(&own));
        node = node.children.get(index).filter(|child| child.laid.placed)?;
    }
    let own = node.transform.map_or(to_window, |transform| transform.then(&to_window));
    Some(access::bounds(own, node.place))
}

/// Marks `dirty` on the nodes from `root` along `path`.
fn mark_path(root: &mut Retained, path: &[usize], dirty: Dirty) {
    let mut node = root;
    node.dirty.merge(dirty);
    for &index in path {
        node = &mut node.children[index];
        node.dirty.merge(dirty);
    }
}

/// Marks everything in `node`'s subtree to be done again.
/// What of `modifiers` the node's subtree inherits (`Inherited::inside`).
fn passes_down(modifiers: &Modifiers) -> (Option<Scheme>, bool, Option<ControlSize>) {
    (modifiers.scheme, modifiers.keep_direction, modifiers.control_size)
}

fn mark_all(node: &mut Retained) {
    node.dirty = Dirty::ALL;
    node.children.iter_mut().for_each(mark_all);
}

/// Clears a bit of `node`'s subtree's dirty marks.
fn clear(node: &mut Retained, bit: fn(&mut Dirty)) {
    bit(&mut node.dirty);
    for child in &mut node.children {
        clear(child, bit);
    }
}
