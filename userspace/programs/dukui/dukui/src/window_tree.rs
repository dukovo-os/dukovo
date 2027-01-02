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
//! The tree keeps which parts of the window may look different since its
//! last paint ([`WindowTree::take_damage`]), by the root's child they are
//! in, so that a surface whose content did not change is not painted. Which
//! of their pixels do, the host finds by comparing the scenes.
//!
//! Nodes are named by their path, the child indexes from the root. A part
//! shows its own view where its holder's view places it: the launch puts
//! the part's view in as the part node's one child, which is laid out as
//! a stack. When a window shows something wrong, compare its access nodes
//! and the places of `node(path)` with what the view describes; a debug
//! build's log names every element that does not fit, once.

pub(crate) mod access;
mod adapter;
pub(crate) mod apart;
mod columns;
pub(crate) mod drawings;
#[cfg(feature = "preview")]
pub(crate) mod drawn;
pub(crate) mod env;
pub(crate) mod floating;
pub(crate) mod focus;
mod hand;
mod hit;
pub(crate) mod inspected;
mod kept;
mod lists;
pub(crate) mod live;
mod menus;
pub(crate) mod motion;
pub(crate) mod paint;
pub(crate) mod pass;
mod paths;
mod pressed;
mod preview;
mod scrolls;
mod shows;
mod surfaces;
mod touch;
mod waits;
pub(crate) mod window_mods;

pub(crate) use focus::NodeRef;
pub(crate) use preview::Caption;
pub(crate) use surfaces::{Declared, popover_surface};
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::marker::PhantomData;
use std::rc::Rc;
use std::time::Duration;

use accesskit::{Action as Asks, ActionData, ActionRequest, NodeId, TreeUpdate};
use dukui_platform::{CursorShape, WindowId};
use dukui_render::geometry::{self, Point, Rect, Size, Vector};
use dukui_render::scene::Scene;
use dukui_tokens::Token;

use crate::access::{Action, Politeness};
use crate::access_keys::AccessKey;
use crate::command::Route;
use crate::controls::look::Shown;
use crate::element::{Act, Kind, Node};
use crate::game::link::{self, Game};
use crate::keep::Place;
use crate::key::ElementKey;
use crate::layout::Layers;
use crate::modifiers::{Modifiers, OnEscape, PressOutside};
use crate::reconcile::{
    Retained, StashKey, path_in, reconcile_keeping, warn_of_shared_transition_ids,
};
use crate::render::Painter;
use crate::style::{ControlSize, Scheme};
use crate::widget::{
    AnyWidget, BuildCx, Constraints, Dirty, Effect, Event, EventCx, Handled, KeyCode, KeyEvent,
    Loop, PointerButton, PointerPhase, TextInputState, UpdateCx,
};
use access::{AccessNode, Describing, Numbers};
use adapter::Adapter;
use env::{CommandStates, Env, Inherited};
use motion::MotionBook;
use pass::Pass;

/// The height that a window keeps for its content whatever covers it.
const LEAST_ROOM: f64 = 96.0;

/// A window's widgets.
pub(crate) struct WindowTree {
    env: Env,
    root: Option<Retained>,
    /// Where `root` has the widgets asked for many times a frame.
    paths: paths::Paths,
    /// The view `root` shows, which its widgets read again when the
    /// person's languages change.
    view: Option<Rc<Node>>,
    /// The window's size in logical pixels at the last layout.
    size: Size,
    /// The logical pixels at the window's foot that are covered, which the
    /// content gets no room in.
    covered: f64,
    /// Whether this frame may lay out again: what does not fit is not told
    /// until its layout stands, as a page that is built for its room is built
    /// again for the one it got.
    is_laying: bool,
    /// Whether what has the keyboard is to be scrolled above the cover at
    /// the next layout.
    lift_due: bool,
    /// The scrolls moved for the cover, each by its path, where it was and
    /// where it went.
    lifted: Vec<(Vec<usize>, Vector, Vector)>,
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
    /// What may look different since its last paint.
    damaged: Damaged,
    /// What the widgets' events asked of the host beyond their commands,
    /// each with the serial of the widget that asked, in order.
    effects: Vec<(u64, Effect)>,
    /// The commands widgets sent as their time came, for the host to take.
    fired: Vec<(Vec<usize>, Act)>,
    /// The app's clock, which the events delivered next carry.
    time: Duration,
    /// Whether lists draw their rows into layers of their own.
    layered: bool,
    /// Whether each frame draws everything anew, for a check of its words.
    #[cfg(feature = "preview")]
    tells_words: bool,
    /// Whether what lies behind the window shows where its view draws
    /// nothing, as in a panel of the desktop's.
    clear: bool,
    /// How far down the window lies over its own frame, in logical pixels:
    /// its ground starts below, and what the view leaves clear above shows
    /// the frame.
    over_frame: f64,
    /// The layers the last paint's lists drew into.
    scroll_layers: Vec<crate::render::ScrollLayer>,
    /// The lists and scrolls the last paint found something drawn over,
    /// which draw into the window's scene.
    flat_scrolls: HashSet<u64>,
    /// The layers the last paint lifted moving elements into.
    element_layers: Vec<crate::render::ElementLayer>,
    /// The first of the root's children that are drawn on surfaces of
    /// their own, if any are.
    surfaces_from: Option<usize>,
    /// Those that Tab goes through as part of the window, each with the
    /// serial of the widget it comes after.
    beside: Vec<(usize, u64)>,
    /// The root's child a modal dialog is on, while one shows: the person
    /// is kept from what is on those before it.
    modal: Option<usize>,
    /// The root's children the window's own tree for the screen reader
    /// leaves out: dialogs', which are read as windows of their own, and
    /// popups' not yet placed, which are nowhere yet.
    read_apart: Vec<usize>,
    /// The tooltips that show, each with the path of its element and the
    /// root's child it is on: the element is described by it.
    tips: Vec<(Vec<usize>, usize)>,
    /// The adapters of the window's dialogs, each by its window.
    dialogs: Vec<(WindowId, Adapter)>,
    /// What its moving elements last showed, and the nodes leaving.
    motion: MotionBook,
    /// For each child a parent keeps out of the view, by the parent's
    /// serial and the child's key: the serial of the widget in it that had
    /// the focus when it left, kept while the child is stashed and after
    /// it comes back, until it is stashed again or dropped.
    stashed_focus: HashMap<StashKey, u64>,
    /// Where a drag under way would drop, outlined over the window.
    drop_highlight: Option<Rect>,
    /// What a drag under way shows at the pointer.
    preview: Option<Box<preview::Preview>>,
    /// Where a finger rests that may become a long press, and for which share
    /// of its time.
    long_press: Option<(Point, f64)>,
    /// The nodes the last paint drew above all else, in that order.
    raised: Vec<u64>,
    /// Those of them in the hand, with where the corner of each one's layer
    /// was before the hand moved it, in the window's device pixels.
    held: Vec<(u64, [f64; 2])>,
    /// Whether the hand moved them since the last paint.
    hand_moved: bool,
    /// Whether some of what is in the hand is drawn among its neighbors, so
    /// that a move of the hand paints it again.
    holds_drawn_in: bool,
    /// The view last measured by itself, at which width, and how high it is
    /// there.
    measured: Option<(Rc<Node>, f64, f64)>,
    /// What the inspector shows over the window.
    marks: inspected::Marks,
    /// The marks changed since the last paint.
    marked: bool,
    /// How many announcements the window has made.
    announced: u64,
    /// What the window's last run kept for elements that have not shown
    /// yet.
    returning: Place,
    /// The serial the first node made since `give_kept` last ran has, or
    /// one before it.
    given_to: u64,
}

/// How thick the drop highlight is, in logical pixels: an insertion line
/// between rows, an outline around a row or an element.
pub(crate) const DROP_LINE: f64 = 2.0;

/// How much of the accent color lies over the place a drop goes to.
const DROP_GROUND: f32 = 0.18;

/// Which parts of a window may look different from its last paint, each to be
/// painted again. Where they do, the scenes tell: `Scene::changes_from`.
#[derive(Debug, Default)]
pub(crate) struct Damaged {
    /// All of it, whatever it looked like: the render thread may have
    /// nothing of it.
    anew: bool,
    /// The first of the root's children drawn on surfaces of their own, in
    /// what [`WindowTree::take_damage`] took.
    first: Option<usize>,
    /// The root's children that something changed in: none for the root's
    /// own look, which is the window's ground.
    children: BTreeSet<Option<usize>>,
}

impl Damaged {
    /// Has the widget at `path` look different.
    fn mark(&mut self, path: &[usize]) {
        self.children.insert(path.first().copied());
    }

    /// Whether all of it is to be drawn again, whatever it looked like.
    pub(crate) fn anew(&self) -> bool {
        self.anew
    }

    /// Whether the window's own pixels may look different, its surfaces'
    /// left out.
    pub(crate) fn window(&self) -> bool {
        let own =
            |child: &Option<usize>| child.is_none() || self.first.is_none() || *child < self.first;
        self.anew || self.children.iter().any(own)
    }

    /// Whether the surface drawn from the root's child `layer` may.
    pub(crate) fn surface(&self, layer: usize) -> bool {
        self.anew || self.children.contains(&Some(layer))
    }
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
    /// The path of the widget that handled it, if one did.
    pub(crate) by: Option<Vec<usize>>,
}

impl WindowTree {
    pub(crate) fn new(env: Env) -> WindowTree {
        let motion = MotionBook::new(env.reduce_motion);
        WindowTree {
            env,
            root: None,
            paths: paths::Paths::default(),
            view: None,
            size: Size::default(),
            covered: 0.0,
            is_laying: false,
            lift_due: false,
            lifted: Vec::new(),
            pass: 0,
            focus: focus::Held::default(),
            hover: Vec::new(),
            numbers: Numbers::new(),
            adapter: Adapter::new(),
            #[cfg(feature = "testing")]
            said: Vec::new(),
            damaged: Damaged { anew: true, ..Damaged::default() },
            effects: Vec::new(),
            fired: Vec::new(),
            time: Duration::ZERO,
            layered: false,
            #[cfg(feature = "preview")]
            tells_words: false,
            clear: false,
            over_frame: 0.0,
            scroll_layers: Vec::new(),
            flat_scrolls: HashSet::new(),
            element_layers: Vec::new(),
            surfaces_from: None,
            beside: Vec::new(),
            modal: None,
            read_apart: Vec::new(),
            tips: Vec::new(),
            dialogs: Vec::new(),
            motion,
            stashed_focus: HashMap::new(),
            drop_highlight: None,
            preview: None,
            long_press: None,
            raised: Vec::new(),
            held: Vec::new(),
            hand_moved: false,
            holds_drawn_in: false,
            measured: None,
            marks: inspected::Marks::default(),
            marked: false,
            announced: 0,
            returning: Place::default(),
            given_to: 0,
        }
    }

    /// Takes a changed environment (a scale, a text size, a direction, a
    /// scheme, the person's languages), after which everything is laid
    /// out and painted again. Other languages come as another
    /// `Rc<Translations>`: the widgets are given the view they show once
    /// more, so each formats its words in the person's languages.
    pub(crate) fn set_env(&mut self, env: Env) {
        let env = env.counting_with(&self.env);
        let retranslated = !Rc::ptr_eq(&self.env.translations, &env.translations);
        self.motion.reduce = env.reduce_motion;
        // Another text size, scale or direction moves every element: the
        // layout that follows shows them where they go at once.
        self.motion.instant = true;
        self.env = env;
        self.damaged.anew = true;
        self.measured = None;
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
            paths.iter().for_each(|path| self.damage_path(path));
        }
    }

    /// Shows the access keys, underlined in the buttons at `paths`, while
    /// Alt is held.
    pub(crate) fn show_access_keys(&mut self, shown: bool, paths: &[Vec<usize>]) {
        if self.env.access_keys_shown() != shown {
            self.env.set_access_keys_shown(shown);
            paths.iter().for_each(|path| self.damage_path(path));
        }
    }

    /// Has the window draw no ground of its own, before its first paint.
    pub(crate) fn clear_ground(&mut self) {
        self.clear = true;
    }

    /// Has the window lie over its frame for its first `rows` logical
    /// pixels.
    pub(crate) fn set_over_frame(&mut self, rows: f64) {
        if rows != self.over_frame {
            self.over_frame = rows;
            self.draw_anew();
        }
    }

    /// How far below `top` the element of the view goes that extends the
    /// frame's glass (`.extend_glass()`): one as wide as the window that
    /// starts there, in logical pixels.
    pub(crate) fn glass_below(&self, top: f64) -> f64 {
        /// How far two edges that meet may be apart.
        const MEET: f64 = 0.5;
        fn bottom(node: &Retained, top: f64, width: f64) -> Option<f64> {
            let place = node.place;
            if !node.laid.placed || place.top() > top + MEET || place.width() < width - MEET {
                return None;
            }
            if node.modifiers.glass {
                return Some(place.bottom());
            }
            node.children.iter().find_map(|child| bottom(child, top, width))
        }
        let view = self.root.as_ref().and_then(|root| root.children.first());
        view.and_then(|view| bottom(view, top, self.size.width))
            .map_or(0.0, |bottom| (bottom - top).max(0.0))
    }

    /// Has the window's lists draw their rows into layers of their own,
    /// which the render thread scrolls (`layered`), or into the window's
    /// scene. Returns whether that is a change.
    pub(crate) fn set_layered(&mut self, layered: bool) -> bool {
        let changes = layered != std::mem::replace(&mut self.layered, layered);
        // The lists' rows leave the window's scene, or come back to it.
        self.damaged.anew |= changes;
        changes
    }

    /// Has the next frames draw everything anew: a scene does not tell the
    /// words of what it draws again.
    #[cfg(feature = "preview")]
    pub(crate) fn tell_words(&mut self) {
        self.tells_words = true;
        self.damaged.anew = true;
    }

    /// Has the next frame draw the whole window, for a render thread that
    /// has nothing of it.
    pub(crate) fn draw_anew(&mut self) {
        self.damaged.anew = true;
    }

    /// The layers the last paint's lists drew into, in paint order.
    pub(crate) fn take_scroll_layers(&mut self) -> Vec<crate::render::ScrollLayer> {
        std::mem::take(&mut self.scroll_layers)
    }

    /// The layers the last paint lifted moving elements into, in paint
    /// order.
    pub(crate) fn take_element_layers(&mut self) -> Vec<crate::render::ElementLayer> {
        std::mem::take(&mut self.element_layers)
    }

    /// Has an element that moves at the window's top level be lifted into
    /// a layer of its own, which the render thread moves, or be painted
    /// flat at each frame, as a test's animation clock has it. Returns
    /// whether that is a change.
    pub(crate) fn set_lifting(&mut self, lifts: bool) -> bool {
        lifts != std::mem::replace(&mut self.motion.lifting, lifts)
    }

    /// The environment the widgets read.
    pub(crate) fn env(&self) -> &Env {
        &self.env
    }

    /// Shows the view whose root is `root`. The last view's nodes it no
    /// longer has leave with their transitions.
    pub(crate) fn show(&mut self, root: &Rc<Node>) {
        warn_of_shared_transition_ids(root);
        let focused = self.focused_serial();
        let mut left = Vec::new();
        let (mut retained, kept) =
            reconcile_keeping(self.root.take(), root, "the window", focused, &mut left);
        for (key, serial) in kept.stashed {
            match serial {
                Some(serial) => self.stashed_focus.insert(key, serial),
                None => self.stashed_focus.remove(&key),
            };
        }
        for key in kept.dropped {
            self.stashed_focus.remove(&key);
        }
        let mut repainted = Vec::new();
        update(&mut retained, root, &self.env, &mut Vec::new(), &mut repainted, &mut self.effects);
        repainted.iter().for_each(|path| self.damaged.mark(path));
        self.paths = paths::Paths::of(&mut retained);
        self.root = Some(retained);
        self.view = Some(Rc::clone(root));
        self.motion.leave(left, self.env.device_scale());
        self.give_kept();
        self.drop_orphans();
        self.say_live();
    }

    /// Where in `view`, which the window shows next, the element is that
    /// the widget at `path` goes on to show, if one is.
    pub(crate) fn path_in(&self, view: &Node, path: &[usize]) -> Option<Vec<usize>> {
        path_in(self.root.as_ref()?, view, path)
    }

    /// Whether a layout pass has work to do.
    pub(crate) fn needs_layout(&self) -> bool {
        self.root.as_ref().is_some_and(|root| root.dirty.layout)
    }

    /// Whether the window was laid out since it got its root.
    pub(crate) fn is_laid_out(&self) -> bool {
        self.root.as_ref().is_some_and(|root| root.laid.placed)
    }

    /// Whether the window looks different from its last paint.
    pub(crate) fn needs_paint(&self) -> bool {
        self.root.as_ref().is_some_and(|root| root.dirty.paint)
    }

    /// Lays the window out at `size` logical pixels. Returns whether it
    /// was laid out anew, as after a change or at another size, which may
    /// show other nodes.
    pub(crate) fn layout(&mut self, window: Size) -> bool {
        // Some room stays whatever is said to be covered.
        let least = window.height.min(LEAST_ROOM);
        let size = Size::new(window.width, (window.height - self.covered).max(least));
        let Some(root) = &mut self.root else { return false };
        if !root.dirty.layout && size == self.size {
            return false;
        }
        let resized = size != self.size;
        // A resize is no change of view: what the new size moves, such as
        // centered content and the wrap of text, goes there at once.
        self.motion.instant |= resized;
        // Where the root placed each child that is not to be laid out
        // again, and the room it was given: one laid out again, given
        // other room or placed elsewhere may look different anywhere, and
        // one placed where it was in the same room, with nothing in it
        // laid out, looks as it did.
        let arranged = |child: &Retained| (child.laid.relative, child.laid.arranged);
        let kept: Vec<_> = root
            .children
            .iter()
            .map(|child| (child.laid.placed && !child.dirty.layout).then(|| arranged(child)))
            .collect();
        self.size = size;
        self.motion.window = size;
        self.pass += 1;
        let pass = Pass { env: &self.env, number: self.pass, motion: &self.motion };
        let around = Inherited::root(&self.env);
        let measure = pass::measure(&pass, root, Constraints::tight(size), around);
        let place = Rect::new(Point::new(0.0, 0.0), measure.size);
        root.laid.relative = place;
        root.laid.placed = true;
        self.motion.running.clear();
        let corner = Point::new(0.0, 0.0);
        pass::settle(
            &mut self.motion,
            root,
            (place, corner),
            self.env.device_scale(),
            self.env.direction,
        );
        self.motion.first_view = false;
        self.motion.instant = false;
        self.motion.thrown = None;
        self.damaged.anew |= resized;
        for (index, (child, kept)) in root.children.iter().zip(kept).enumerate() {
            if kept != Some(arranged(child)) || !child.laid.placed {
                self.damaged.mark(&[index]);
            }
        }
        if !self.is_laying {
            pass::note_overflows(root);
        }
        true
    }

    /// The layouts until [`WindowTree::laid`] are of one frame.
    pub(crate) fn begin_laying(&mut self) {
        self.is_laying = true;
    }

    /// The layout of the frame stands, which `relaid` says is another one.
    pub(crate) fn laid(&mut self, relaid: bool) {
        self.is_laying = false;
        if let Some(root) = self.root.as_mut().filter(|_| relaid) {
            pass::note_overflows(root);
        }
    }

    /// Records the window, its ground and its widgets, into a scene at the
    /// window's device scale.
    pub(crate) fn paint(&mut self) -> Scene {
        #[cfg(feature = "preview")]
        if self.tells_words {
            return self.paint_with(None);
        }
        self.paint_with(Some(&drawings::Stamps::default()))
    }

    /// Records the window as [`WindowTree::paint`] does with everything
    /// drawn anew, for a test of what is drawn again ([`drawings`]) and for
    /// one that reads the words it draws.
    #[cfg(feature = "testing")]
    pub(crate) fn paint_anew(&mut self) -> Scene {
        self.paint_with(None)
    }

    fn paint_with(&mut self, stamps: Option<&drawings::Stamps>) -> Scene {
        self.motion.start_leaving(self.motion.now);
        self.motion.keep_held_flat();
        if let Some(root) = &mut self.root {
            drawings::forget_changed(root);
        }
        // A layer is drawn over all of the window's scene. An element that
        // later content covers where it moves keeps its place among the
        // content, painted flat until its motion ends, and a list or a
        // scroll that something is drawn over does until nothing is.
        let raised = hand::Raised::default();
        let (mut scene, (layers, over_rows), lifting) = loop {
            raised.borrow_mut().clear();
            let (scene, layers, lifting) = self.paint_walk(stamps, &raised);
            let (elements, scrolls) = (lifting.covered(), layers.covered());
            if elements.is_empty() && scrolls == self.flat_scrolls {
                break (scene, layers.into_layers(), lifting);
            }
            self.motion.held_flat.extend(elements);
            self.flat_scrolls = scrolls;
        };
        let window = Rect::new(Point::new(0.0, 0.0), self.size);
        let raised = raised.into_inner();
        let mut elements = lifting.into_layers();
        elements.extend(over_rows);
        if self.layered {
            let above = self.raised_layers(&self.walk(None), &raised);
            self.note_raised(&raised, &above);
            elements.extend(above);
        } else {
            self.paint_raised(&self.walk(None), &raised, &mut Painter::new(&mut scene, window));
            self.note_raised(&raised, &[]);
        }
        if let Some(root) = &mut self.root {
            clear(root, |dirty| dirty.paint = false);
        }
        let over = self.drop_highlight.is_some() || self.preview.is_some() || self.marks.show();
        if self.layered && over {
            // Over every scroll and element layer, as the render thread
            // draws its layers over the window's scene, and under the
            // surfaces the window's popups are drawn on.
            let scale = self.env.device_scale();
            let over = paint::still_layer(scale, OVERLAY, usize::MAX, window, |over| {
                self.paint_over(over);
            });
            elements.push(over);
        } else {
            self.paint_over(&mut Painter::new(&mut scene, window));
        }
        if self.layered {
            elements.extend(self.long_press_layer());
        } else {
            self.paint_long_press(&mut Painter::new(&mut scene, window));
        }
        self.scroll_layers = layers;
        self.motion.layer_scenes =
            elements.iter().map(|layer| (layer.serial, layer.clone())).collect();
        self.element_layers = elements;
        self.relift();
        scene
    }

    /// Records the window's ground, unless it has none, and its widgets: the scene, the scroll
    /// layers and the elements lifted into layers of their own.
    fn paint_walk(
        &self,
        stamps: Option<&drawings::Stamps>,
        raised: &hand::Raised,
    ) -> (Scene, paint::Scrolls, paint::Lifting) {
        let mut scene = Scene::new(self.env.device_scale());
        let window = Rect::new(Point::new(0.0, 0.0), self.size);
        let mut painter = Painter::new(&mut scene, window);
        // A point past the edges: a window whose size is no whole number of
        // pixels is shown in the next whole one, whose last pixel is covered.
        if !self.clear {
            let mut all = window.outset(1.0);
            // The ground goes on under what covers the window's foot.
            all.size.height += self.covered;
            let top = if self.over_frame > 0.0 { self.over_frame } else { all.top() };
            let ground = Rect::from_points(
                Point::new(all.left(), top.min(all.bottom())),
                Point::new(all.right(), all.bottom()),
            );
            painter.fill(&ground, paint::color(self.env.tokens().color(Token::Background)));
        }
        let layers = paint::Scrolls::new(self.flat_scrolls.clone());
        let lifting = paint::Lifting::default();
        if let Some(root) = &self.root {
            let layers = self.layered.then_some(&layers);
            let walk = paint::PaintWalk {
                layers,
                elements: Some(&lifting),
                raised: Some(raised),
                ..self.walk(stamps)
            };
            paint::paint_node(&walk, root, &mut painter, Inherited::root(&self.env));
        }
        (scene, layers, lifting)
    }

    /// A walk that draws what it paints as it comes, into no layers.
    fn walk<'w>(&'w self, stamps: Option<&'w drawings::Stamps>) -> paint::PaintWalk<'w> {
        let ring = match (&self.root, self.focus()) {
            (Some(root), Some(path)) if self.ring_shown() => {
                focus::node_at(root, path).map(|node| node.serial)
            }
            _ => None,
        };
        paint::PaintWalk {
            env: &self.env,
            ring,
            layers: None,
            elements: None,
            raised: None,
            over: None,
            motion: &self.motion,
            over_frame: self.over_frame,
            stamps,
        }
    }

    /// Draws what shows over the window's content: what the inspector
    /// marks, and of a drag under way the place a drop goes to and the
    /// preview at the pointer.
    fn paint_over(&self, painter: &mut Painter<'_>) {
        self.paint_marks(painter);
        if let Some(highlight) = self.drop_highlight {
            // The outline follows the focus ring's look, around a ground in
            // the accent color, so the place reads as the one a drop goes
            // to. A place no thicker than the outline is a line between two
            // rows, which is filled.
            // In the scheme of the region it is in.
            let under = self.hit(highlight.center()).into_iter().next();
            let region = under.and_then(|path| self.region_in(&path));
            let tokens = region.map_or(self.env.tokens(), |region| region.tokens);
            let color = paint::color_named(tokens, "focus");
            if highlight.width().min(highlight.height()) <= DROP_LINE {
                painter.fill(&highlight, color);
            } else {
                let style = dukui_render::stroke::StrokeStyle::new(DROP_LINE);
                let ground = paint::color_named(tokens, "accent").with_alpha(DROP_GROUND);
                painter.fill(&highlight, ground);
                painter.stroke(&highlight.inset(1.0), color, &style);
            }
        }
        self.paint_preview(painter);
    }

    /// What may look different since the last paint. The next change is
    /// counted from here.
    pub(crate) fn take_damage(&mut self) -> Damaged {
        Damaged { first: self.surfaces_from, ..std::mem::take(&mut self.damaged) }
    }

    /// The paths of the widgets under `point`, in the window's logical
    /// pixels: the deepest first, then each one above it to the root.
    /// The surfaces the window's widgets show are passed by: they are
    /// hit-tested alone ([`WindowTree::hit_layer`]).
    pub(crate) fn hit(&self, point: Point) -> Vec<Vec<usize>> {
        self.out_of_still(self.hit_within(point, None))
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
        if let Event::Key(key) = event
            && let Some(first) = self.wanted_first(key)
        {
            let dispatched = self.deliver(&[first], event);
            if dispatched.handled {
                return dispatched;
            }
        }
        let mut left = Dispatched::default();
        if matches!(event, Event::Pointer(_)) {
            let over = if event.is_leave() { Vec::new() } else { chain.clone() };
            for gone in std::mem::replace(&mut self.hover, over.clone()) {
                if !over.contains(&gone) {
                    let mut sent = Vec::new();
                    self.deliver_one(
                        &gone,
                        (&[], None),
                        &Event::left(),
                        &mut sent,
                        &mut left.cursor,
                    );
                    left.sent.extend(sent.into_iter().map(|act| (gone.clone(), act)));
                }
            }
        }
        let mut dispatched = self.deliver(&chain, event);
        left.sent.append(&mut dispatched.sent);
        dispatched.sent = left.sent;
        dispatched
    }

    /// The path of the widget furthest around the focused one that wants
    /// `key` before it ([`AnyWidget::wants_first`]).
    fn wanted_first(&self, key: &KeyEvent) -> Option<Vec<usize>> {
        let path = self.focus.path.as_deref()?;
        let mut node = self.root.as_ref()?;
        for (depth, &index) in path.iter().enumerate() {
            if node.state.as_ref().is_some_and(|widget| widget.wants_first(key)) {
                return Some(path[..depth].to_vec());
            }
            node = node.children.get(index)?;
        }
        None
    }

    /// Sends the screen reader's `action` to the widget whose node is
    /// `node`, and up from it: nothing when the node does not offer the
    /// action, as a reader's mistake is dropped.
    pub(crate) fn act(&mut self, node: NodeId, action: Action) -> Dispatched {
        let Some((path, part)) =
            self.part_of(node).filter(|_| self.adapter_of(node).takes(node, &action))
        else {
            return Dispatched::default();
        };
        if action == Action::Focus {
            // The reader's focus is the keyboard's (section 17.1): a row of
            // a list takes none, so the list around it does, and the
            // action tells the list which row.
            self.focus_at_or_around(&path);
        }
        if action == Action::ScrollIntoView {
            // The scrolls around the node bring it into sight. A part can be
            // scrolled in its widget besides, which only that one knows.
            self.reveal(&path);
            if part.is_some() {
                let chain = [path];
                let own = self.deliver_to_part(&chain, part, &Event::Action(action));
                return Dispatched { handled: true, ..own };
            }
            return Dispatched { handled: true, ..Dispatched::default() };
        }
        if action == Action::ShowMenu && part.is_none() {
            return self.show_menu_of_node(path);
        }
        let chain = above(&path);
        if action == Action::ShowMenu {
            return self.show_menu_of(&chain, part);
        }
        self.deliver_to_part(&chain, part, &Event::Action(action))
    }

    /// Asks for the menu of the widget at `path`, or of what it is read as one
    /// with, and else for the nearest around it.
    fn show_menu_of_node(&mut self, mut path: Vec<usize>) -> Dispatched {
        let within = self.node(&path).filter(|node| node.modifiers.read_as_one);
        if let Some(menu) = within.and_then(|node| access::menu_within(node, &self.env.keymap)) {
            path.extend(menu);
        }
        self.deliver(&above(&path), &Event::Action(Action::ShowMenu))
    }

    /// Asks for the menu of the part `part` of the first widget of `chain`:
    /// the widget's own answer for it, or the menu around the widget, as a
    /// press of the secondary button in the part's middle opens it.
    fn show_menu_of(&mut self, chain: &[Vec<usize>], part: Option<u64>) -> Dispatched {
        let own = self.deliver_to_part(&chain[..1], part, &Event::Action(Action::ShowMenu));
        if own.handled {
            return own;
        }
        let place = self.root.as_ref().and_then(|root| part_place(root, &chain[0], part));
        let Some(place) = place else { return own };
        self.deliver(chain, &Event::MenuAt(place.center()))
    }

    /// Opens the menu of the widget at `path`, or of the nearest one around
    /// it that has one: at the point `at` of the window, or as the Menu key
    /// does.
    pub(crate) fn show_menu(&mut self, path: &[usize], at: Option<Point>) -> Dispatched {
        let event = at.map_or(Event::Action(Action::ShowMenu), Event::MenuAt);
        self.deliver(&above(path), &event)
    }

    /// The path of the widget whose node is `node`, as the tree holds it:
    /// a view shown since the reader was last told may have moved it.
    pub(crate) fn path_of(&self, node: NodeId) -> Option<Vec<usize>> {
        self.part_of(node).map(|(path, _)| path)
    }

    /// The path of the widget whose node, or whose part's node, is
    /// `node`, with the part's key for a part's.
    fn part_of(&self, node: NodeId) -> Option<(Vec<usize>, Option<u64>)> {
        fn find(node: &Retained, id: u32, path: &mut Vec<usize>) -> Option<Option<u64>> {
            if node.access_id == Some(id) {
                return Some(None);
            }
            if let Some((key, _)) = node.part_ids.iter().find(|(_, part)| *part == id) {
                return Some(Some(*key));
            }
            // A node the last layout left unplaced, and everything in it,
            // is out of the reader's tree, whatever number it kept.
            let placed = node.children.iter().enumerate().filter(|(_, child)| child.laid.placed);
            for (index, child) in placed {
                path.push(index);
                if let Some(part) = find(child, id, path) {
                    return Some(part);
                }
                path.pop();
            }
            None
        }
        let id = u32::try_from(node.0).ok()?;
        let mut path = Vec::new();
        let part = find(self.root.as_ref()?, id, &mut path)?;
        Some((path, part))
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
            (Asks::SetValue, Some(ActionData::Value(text)))
                if !self.adapter_of(node).is_numeric(node) =>
            {
                Action::SetText(text.to_string())
            }
            (Asks::SetValue, Some(ActionData::Value(value))) => match value.trim().parse::<f64>() {
                Ok(value) if value.is_finite() => Action::SetValue(value),
                _ => return Dispatched::default(),
            },
            (Asks::SetTextSelection, Some(ActionData::SetTextSelection(selection))) => {
                match self.adapter_of(node).selection(node, selection) {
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
        let (Some(path), Some(id)) =
            (self.path_of(node), self.adapter_of(node).command(node, number))
        else {
            return Dispatched::default();
        };
        let id = id.to_owned();
        let asked = match id.as_str() {
            crate::access::PLAY_ID => Some(Action::Play),
            crate::access::PAUSE_ID => Some(Action::Pause),
            crate::access::TABLE_ID => Some(Action::ShowTable),
            crate::access::TICK_ID => Some(Action::Tick),
            crate::access::CLOSER_ID => Some(Action::Increment),
            crate::access::FARTHER_ID => Some(Action::Decrement),
            _ => None,
        };
        if let Some(action) = asked {
            return self.deliver(&above(&path), &Event::Action(action));
        }
        if let Some(within) = access::pressed_within(&id) {
            let at = [path, within].concat();
            return self.deliver(&above(&at), &Event::Action(Action::Default));
        }
        if let Some(group) = self.node(&path).filter(|group| group.modifiers.read_as_one) {
            let mut at = path.clone();
            match inside(group, &id, &self.env.keymap, &mut at) {
                Some(Inside::Offer(offer)) => {
                    return Dispatched {
                        handled: true,
                        sent: vec![(at, offer)],
                        ..Dispatched::default()
                    };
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
        Dispatched {
            handled: offered.is_some(),
            sent: offered.into_iter().collect(),
            ..Dispatched::default()
        }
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
                self.dialogs.iter_mut().for_each(|(_, adapter)| adapter.restart());
            }
            let window = geometry::Transform::scale(self.env.text_size);
            let focus = self.focus.path.as_deref();
            let (keymap, numbers) = (&self.env.keymap, &mut self.numbers);
            let mut by = Describing { keymap, numbers, focus };
            if self.read_apart.is_empty() {
                access::describe(root, window, &mut Vec::new(), &mut by, false, &mut nodes);
            } else {
                // The root is the host's stack, which is neither moved nor
                // read itself, so its children are described as it would
                // describe them.
                for (index, child) in root.children.iter_mut().enumerate() {
                    if child.laid.placed && !self.read_apart.contains(&index) {
                        let mut path = vec![index];
                        access::describe(child, window, &mut path, &mut by, false, &mut nodes);
                    }
                }
            }
            clear(root, |dirty| dirty.access = false);
        }
        link_tips(&mut nodes, &self.tips);
        nodes
    }

    /// Has the window's own tree for the screen reader leave out the
    /// root's children `apart`, and has the element at the first path of
    /// each of `tips` be described by the tooltip on the root's child
    /// that is its second.
    pub(crate) fn set_layers_read(&mut self, apart: Vec<usize>, tips: Vec<(Vec<usize>, usize)>) {
        self.read_apart = apart;
        self.tips = tips;
    }

    /// The tree of the dialog on the root's child `layer`, shown on the
    /// platform's window `window` titled `title`, and `modal` or not, for
    /// the screen reader, as
    /// [`WindowTree::access`] gives the window's, with the popups that
    /// opened from it, on the root's children `popups`: its bounds are in
    /// the dialog's points, as its content and theirs are laid out from
    /// the window's corner.
    pub(crate) fn dialog_access(
        &mut self,
        window: WindowId,
        layer: usize,
        popups: &[usize],
        (title, modal): (&str, bool),
    ) -> Option<TreeUpdate> {
        let focus_path = self.focus_path();
        let (nodes, own) = self.dialog_nodes(layer, popups)?;
        let focus = focus_path.as_deref().and_then(|path| focused(&nodes, path));
        let at = match self.dialogs.iter().position(|(shown, _)| *shown == window) {
            Some(at) => at,
            None => {
                self.dialogs.push((window, Adapter::new()));
                self.dialogs.len() - 1
            }
        };
        let (content, popups) = nodes.split_at(own);
        self.dialogs[at].1.update_dialog(content, popups, (title, modal), focus, &self.env)
    }

    /// A dialog's window closed: its tree is forgotten.
    pub(crate) fn forget_dialog(&mut self, window: WindowId) {
        self.dialogs.retain(|(shown, _)| *shown != window);
    }

    /// A screen reader begins to listen to the dialog's window `window`:
    /// its next update holds its whole tree.
    pub(crate) fn restart_dialog_access(&mut self, window: WindowId) {
        for (_, adapter) in self.dialogs.iter_mut().filter(|(shown, _)| *shown == window) {
            adapter.listened_to();
        }
    }

    /// The adapter whose tree holds the node `node`: a dialog's, or the
    /// window's.
    fn adapter_of(&self, node: NodeId) -> &Adapter {
        let dialog = self.dialogs.iter().find(|(_, adapter)| adapter.holds(node));
        dialog.map_or(&self.adapter, |(_, adapter)| adapter)
    }

    /// The path of the node the reader's focus is on: the focused
    /// widget's, or the part of it the keyboard is on, as a list's row.
    fn focus_path(&self) -> Option<Vec<usize>> {
        let mut path = self.focus.path.clone()?;
        let widget = self.node(&path).and_then(|node| node.state.as_ref());
        path.extend(widget.map_or_default(|widget| widget.focused_path()));
        Some(path)
    }

    /// The words the screen reader knows the widget at `path` by, in the
    /// person's language. One the last layout did not place has none.
    pub(crate) fn name_at(&mut self, path: &[usize]) -> Option<String> {
        let mut node = self.root.as_mut()?;
        for &index in path {
            node = node.children.get_mut(index)?;
        }
        if !node.laid.placed {
            return None;
        }
        let mut nodes = Vec::new();
        let window = geometry::Transform::identity();
        let (keymap, numbers) = (&self.env.keymap, &mut self.numbers);
        let mut by = Describing { keymap, numbers, focus: None };
        access::describe(node, window, &mut path.to_vec(), &mut by, false, &mut nodes);
        let [node] = nodes.as_slice() else { return None };
        node.node.words(&self.env).filter(|words| !words.trim().is_empty())
    }

    /// The names the screen reader reads for the children of the widget at
    /// `path`, in the person's language, as typing to find reads a list's
    /// rows by them: the first one a child shows, as that of a table's first
    /// cell, or the first of each of its `cells`. A child the last layout
    /// did not place has none.
    pub(crate) fn child_names(&mut self, path: &[usize], cells: bool) -> Vec<Vec<Option<String>>> {
        let Some(mut node) = self.root.as_mut() else { return Vec::new() };
        for &index in path {
            let Some(child) = node.children.get_mut(index) else { return Vec::new() };
            node = child;
        }
        let (numbers, env) = (&mut self.numbers, &self.env);
        let mut by = Describing { keymap: &env.keymap, numbers, focus: None };
        let mut at = path.to_vec();
        let mut names = Vec::with_capacity(node.children.len());
        for (index, child) in node.children.iter_mut().enumerate() {
            let mut nodes = Vec::new();
            if child.laid.placed {
                at.push(index);
                let window = geometry::Transform::identity();
                access::describe(child, window, &mut at, &mut by, false, &mut nodes);
                at.pop();
            }
            let name = |node| access::first_words(node, env);
            names.push(match nodes.as_slice() {
                [row] if cells => row.children.iter().map(name).collect(),
                [row] => vec![name(row)],
                _ => Vec::new(),
            });
        }
        names
    }

    /// The motions the placed widgets run over and over on the render
    /// thread, with where the part that moves is in the window: while the
    /// person reduces motion, only those that show work going on.
    pub(crate) fn loops(&self) -> Vec<Loop> {
        fn walk(node: &Retained, still: bool, out: &mut Vec<Loop>) {
            if let Some(widget) = &node.state {
                let loops = widget.loops(node.content).into_iter();
                out.extend(loops.filter(|motion| motion.while_reduced || !still));
            }
            for child in node.children.iter().filter(|child| child.laid.placed) {
                walk(child, still, out);
            }
        }
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            walk(root, self.env.reduce_motion, &mut found);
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
        let focus_path = self.focus_path();
        let focus = focus_path.as_deref().and_then(|path| focused(&nodes, path));
        self.adapter.update(&nodes, (title, self.size), focus, &self.env)
    }

    /// How many nodes the last update for the screen reader made anew.
    #[cfg(test)]
    pub(crate) fn access_made(&self) -> usize {
        self.adapter.made()
    }

    /// Has the screen reader say `words`: why a key's command cannot run,
    /// or what an app announced. The reader speaks what the window with the
    /// keyboard says, which one of its dialogs may be, so each of them says
    /// it.
    pub(crate) fn say(&mut self, words: String, politeness: Politeness) {
        #[cfg(feature = "testing")]
        self.note_said(words.clone(), politeness);
        for (_, adapter) in &mut self.dialogs {
            adapter.say(words.clone(), politeness);
        }
        self.adapter.say(words, politeness);
        self.announced += 1;
    }

    /// Keeps `words` for a test among what the window had the screen reader
    /// say.
    #[cfg(feature = "testing")]
    pub(crate) fn note_said(&mut self, words: String, politeness: Politeness) {
        self.said.push((words, politeness));
    }

    /// How many announcements the window has made.
    pub(crate) fn announced(&self) -> u64 {
        self.announced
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
        self.adapter.listened_to();
    }

    /// The serial of the widget that had the focus inside the child keyed
    /// `key` when its parent, numbered `parent`, last kept it out of the
    /// view, while that child is stashed and once it is back: what the
    /// focus returns to as a page stack goes back (section 11.9).
    pub(crate) fn stashed_focus(&self, parent: u64, key: &ElementKey) -> Option<u64> {
        self.stashed_focus.get(&(parent, key.clone())).copied()
    }

    /// The widget at `path`, when it is a `W`.
    pub(crate) fn widget_at<W: AnyWidget>(&self, path: &[usize]) -> Option<&W> {
        let widget: &dyn std::any::Any = &**self.node(path)?.state.as_ref()?;
        widget.downcast_ref::<W>()
    }

    /// `point`, in the window's logical pixels, from the corner of the
    /// content of the widget at `path`.
    pub(crate) fn local_point(&self, path: &[usize], point: Point) -> Option<Point> {
        self.local(path, point)
    }

    /// Where the node at `path` is in the window, after every transform,
    /// if the last layout placed it.
    pub(crate) fn window_place(&self, path: &[usize]) -> Option<Rect> {
        window_place(self.root.as_ref()?, path)
    }

    /// Where the content of the node at `path`, inside its padding and
    /// border, is in the window, as [`WindowTree::window_place`].
    pub(crate) fn window_content(&self, path: &[usize]) -> Option<Rect> {
        window_rect(self.root.as_ref()?, path, |node| node.content)
    }

    /// The place a drop at `point`, from the corner of the widget at
    /// `path`, goes to, as the widget says; none for the whole widget.
    pub(crate) fn drop_place(
        &self,
        path: &[usize],
        point: Point,
    ) -> Option<crate::drag::DropPlace> {
        self.node(path)?.state.as_ref()?.drop_place(point)
    }

    /// Has the widget at `path` open its item `item`, which a drag rested
    /// on, or note that the app was `sent` the command that does. Returns
    /// whether there is something to close again.
    pub(crate) fn spring_open(&mut self, path: &[usize], item: &ElementKey, sent: bool) -> bool {
        self.change_at(path, |widget| widget.spring_open(item, sent))
    }

    /// Has the widget at `path` keep what a rest opened of it, where
    /// something was `dropped` there, or close it again. Returns whether
    /// what it shows changed.
    pub(crate) fn spring_end(&mut self, path: &[usize], dropped: bool) -> bool {
        self.change_at(path, |widget| widget.spring_end(dropped))
    }

    /// What a drop at `point` between the rows of the widget at `path`
    /// does with its rows of `keys`, dragged from it; none where they may
    /// not go.
    pub(crate) fn reorder_place(
        &self,
        path: &[usize],
        point: Point,
        keys: &dyn std::any::Any,
    ) -> Option<crate::drag::OwnDrop> {
        self.node(path)?.state.as_ref()?.reorder_place(point, keys)
    }

    /// Has the widget at `path` tell the app that its rows of `keys` were
    /// dropped at `point`. Returns whether they go anywhere.
    pub(crate) fn reorder_dropped(
        &mut self,
        path: &[usize],
        point: Point,
        keys: &dyn std::any::Any,
    ) -> bool {
        self.change_at(path, |widget| widget.reorder_dropped(point, keys))
    }

    /// How fast a drag at `point` of the widget at `path` scrolls it, near
    /// an edge of it, in logical pixels a second.
    pub(crate) fn drag_scrolls(&self, path: &[usize], point: Point) -> Option<Vector> {
        self.node(path)?.state.as_ref()?.drag_scrolls(point)
    }

    /// Scrolls the widget at `path` by `by`, as a drag near its edge does.
    pub(crate) fn drag_scroll(&mut self, path: &[usize], by: Vector) {
        self.change_at(path, |widget| {
            widget.drag_scroll(by);
            true
        });
    }

    /// Lays the widget at `path` out again if `change`, which it is given,
    /// says that it changed. Returns whether it did.
    fn change_at(
        &mut self,
        path: &[usize],
        change: impl FnOnce(&mut dyn crate::widget::AnyWidget) -> bool,
    ) -> bool {
        let Some(root) = &mut self.root else { return false };
        let Some(node) = node_at_mut(root, path) else { return false };
        let changed = node.state.as_deref_mut().is_some_and(change);
        if changed {
            mark_path(root, path, Dirty::ALL);
        }
        changed
    }

    /// The keys of the rows a drag of `part`, the path of a node below the
    /// widget at `path`, takes, as the widget says.
    pub(crate) fn drag_keys(
        &self,
        path: &[usize],
        part: &[usize],
    ) -> Option<Rc<dyn std::any::Any>> {
        self.node(path)?.state.as_ref()?.drag_keys(part)
    }

    /// The path, below the widget at `path`, of the node a drag from
    /// `point`, from the corner of its content, shows, as the widget says.
    pub(crate) fn drag_part(&self, path: &[usize], point: Point) -> Option<Vec<usize>> {
        self.node(path)?.state.as_ref()?.drag_part(point)
    }

    /// Outlines `highlight`, in the window, where a drag would drop, or
    /// nothing: the window is painted again.
    pub(crate) fn set_drop_highlight(&mut self, highlight: Option<Rect>) {
        if self.drop_highlight != highlight {
            self.drop_highlight = highlight;
            self.repaint_over();
        }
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

    /// Whether the widget with the focus takes every key
    /// ([`AnyWidget::holds_keys`](crate::widget::AnyWidget::holds_keys)).
    pub(crate) fn focus_holds_keys(&self) -> bool {
        let focused = self.focus().and_then(|path| self.node(path));
        focused.and_then(|node| node.state.as_ref()).is_some_and(|state| state.holds_keys())
    }

    /// Whether the pointer is over the widget numbered `serial`.
    pub(crate) fn hovers(&self, serial: u64) -> bool {
        self.path_of_serial(serial).is_some_and(|path| self.hover.contains(&path))
    }

    /// The widget with the focus, by its serial, if it wants the pointer held
    /// for it ([`AnyWidget::locks_pointer`](crate::widget::AnyWidget::locks_pointer)).
    pub(crate) fn locks_pointer(&self) -> Option<u64> {
        let focused = self.node(self.focus()?)?;
        focused.state.as_ref()?.locks_pointer().then_some(focused.serial)
    }

    /// Whether the widget with the focus takes `key` before the
    /// window does ([`AnyWidget::captures`](crate::widget::AnyWidget::captures)).
    pub(crate) fn focus_captures(&self, key: &dukui_platform::KeyEvent) -> bool {
        let focused = self.focus().and_then(|path| self.node(path));
        focused.and_then(|node| node.state.as_ref()).is_some_and(|state| state.captures(key))
    }

    /// Whether Tab is the focused widget's own, and F6 leads out of it
    /// ([`AnyWidget::keeps_tab`](crate::widget::AnyWidget::keeps_tab)).
    pub(crate) fn focus_keeps_tab(&self) -> bool {
        let focused = self.focus().and_then(|path| self.node(path));
        focused.and_then(|node| node.state.as_ref()).is_some_and(|state| state.keeps_tab())
    }

    /// Whether the widget with the focus is a game's view.
    pub(crate) fn focus_plays(&self) -> bool {
        let focused = self.focus().and_then(|path| self.node(path));
        focused.and_then(|node| node.state.as_ref()).is_some_and(|state| state.plays())
    }

    /// The games' views in the window, those of a page that doesn't show
    /// now too.
    pub(crate) fn games(&self) -> Vec<Game> {
        fn walk(node: &Retained, path: &mut Vec<usize>, found: &mut Vec<Game>) {
            if let Some(link) = node.state.as_ref().and_then(|state| state.game()) {
                found.push(Game { serial: node.serial, path: path.clone(), link: link.clone() });
            }
            for (index, child) in node.children.iter().enumerate() {
                path.push(index);
                walk(child, path, found);
                path.pop();
            }
        }
        let mut found = Vec::new();
        if let Some(root) = &self.root
            && link::any()
        {
            walk(root, &mut Vec::new(), &mut found);
        }
        found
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

    /// Tells the widgets that overhear ([`AnyWidget::overhears`]) whether
    /// the keyboard is in them, for a window that has it or not. While what
    /// the person opened `over` the window has it, it counts as in each, but
    /// as in no game's view, which pauses for it.
    pub(crate) fn tell_focus_within(&mut self, keyboard: bool, over: bool) -> Dispatched {
        let mut told = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, path| {
                let Some(widget) = &node.state else { return };
                if widget.overhears() || widget.plays() {
                    let within = self.focus().is_some_and(|focus| focus.starts_with(path));
                    let within = if widget.plays() {
                        within && keyboard && !over
                    } else {
                        over || keyboard && within
                    };
                    told.push((path.to_vec(), within));
                }
            });
        }
        let mut dispatched = Dispatched::default();
        for (path, within) in told {
            dispatched.sent.append(&mut self.deliver(&[path], &Event::Focus(within)).sent);
        }
        dispatched
    }

    fn overhears(&self, path: &[usize]) -> bool {
        self.node(path)
            .is_some_and(|node| node.state.as_ref().is_some_and(|widget| widget.overhears()))
    }

    /// Has the events delivered next carry `now`, the app's clock.
    pub(crate) fn set_time(&mut self, now: Duration) {
        self.time = now;
        self.env.pictures.set_time(now);
    }

    /// The app's clock as last set.
    pub(crate) fn time(&self) -> Duration {
        self.time
    }

    /// Paints again the widget numbered `serial`, as when its animated
    /// picture's next frame is due; nothing where it is gone.
    pub(crate) fn repaint_serial(&mut self, serial: u64) {
        if let Some(path) = self.path_of_serial(serial) {
            self.damage_path(&path);
        }
    }

    /// What the widgets' events asked of the host since this was last
    /// asked, each with the serial of the widget that asked, in order.
    pub(crate) fn take_effects(&mut self) -> Vec<(u64, Effect)> {
        std::mem::take(&mut self.effects)
    }

    /// Sends `event` to the widgets of `chain` in turn, the first first,
    /// until one handles it, and then to those that overhear it
    /// ([`AnyWidget::overhears`]): a pointer's event made the widget's own. Each
    /// widget after the first learns which of its children the event comes
    /// up from.
    pub(crate) fn deliver(&mut self, chain: &[Vec<usize>], event: &Event) -> Dispatched {
        self.deliver_to_part(chain, None, event)
    }

    /// Sends `event` as [`WindowTree::deliver`] does, the first widget of
    /// `chain` learning that it is for its part keyed `part`, as the
    /// reader's action on a part's node is.
    pub(crate) fn deliver_to_part(
        &mut self,
        chain: &[Vec<usize>],
        part: Option<u64>,
        event: &Event,
    ) -> Dispatched {
        let mut dispatched = Dispatched::default();
        let target = chain.first().cloned().unwrap_or_default();
        for path in chain {
            if dispatched.handled && !(event.is_overheard() && self.overhears(path)) {
                continue;
            }
            let mut event = match (event, event.position()) {
                (Event::Pointer(pointer), _) => {
                    Event::Pointer(pointer.clone().placed(|point| self.local(path, point)))
                }
                (_, Some(point)) => {
                    self.local(path, point).map_or(event.clone(), |at| event.at(at))
                }
                (_, None) => event.clone(),
            };
            if let (Event::Pointer(pointer), Some(node)) = (&mut event, self.node(path)) {
                pointer.is_for(node.content.size, node.laid.direction);
            }
            let mut sent = Vec::new();
            let below = target.strip_prefix(path.as_slice()).unwrap_or_default();
            let part = part.filter(|_| below.is_empty());
            let handled =
                self.deliver_one(path, (below, part), &event, &mut sent, &mut dispatched.cursor);
            dispatched.sent.extend(sent.into_iter().map(|act| (path.clone(), act)));
            if handled == Handled::Yes && !dispatched.handled {
                dispatched.handled = true;
                dispatched.by = Some(path.clone());
            }
        }
        if !dispatched.handled && !chain.is_empty() && begins_press(event) {
            dispatched.sent.extend(self.pressed_outside(chain));
        }
        dispatched
    }

    /// The path and command of the element that an Escape goes to: the last
    /// that shows and can run of those `.on_escape(..)` names one for, which
    /// is the inmost, and of two beside each other the one on top. What a
    /// cover lies over doesn't hear it.
    pub(crate) fn escape_command(&self) -> Option<(Vec<usize>, Act)> {
        self.last_that_hears(&|modifiers| modifiers.on_escape.as_deref().map(|OnEscape(act)| act))
    }

    /// The same for the key at `code`, which `.on_key_of(..)` names.
    pub(crate) fn key_command(&self, code: KeyCode) -> Option<(Vec<usize>, Act)> {
        self.last_that_hears(&|modifiers| {
            let heard = modifiers.on_keys.iter().find(|heard| heard.keys.contains(&Some(code)));
            heard.map(|heard| &heard.act)
        })
    }

    fn last_that_hears(
        &self,
        hears: &dyn Fn(&Modifiers) -> Option<&Act>,
    ) -> Option<(Vec<usize>, Act)> {
        type Heard = Option<(Vec<usize>, Act)>;
        fn walk(
            node: &Retained,
            path: &mut Vec<usize>,
            env: &Env,
            hears: &dyn Fn(&Modifiers) -> Option<&Act>,
            found: &mut Heard,
        ) {
            if let Some(act) = hears(&node.modifiers).filter(|act| Shown::of(env, act).available) {
                *found = Some((path.clone(), act.clone()));
            }
            for (index, child) in focus::in_reach(node) {
                path.push(index);
                walk(child, path, env, hears, found);
                path.pop();
            }
        }
        let mut found = None;
        if let Some(root) = &self.root {
            walk(root, &mut Vec::new(), &self.env, hears, &mut found);
        }
        found
    }

    /// The commands of the elements that `.on_press_outside(..)` names one
    /// for and that are not in `chain`, which a press went to and nobody
    /// took. A press on a surface is outside of what is on it alone, and one
    /// on a cover isn't outside of what the cover lies over.
    fn pressed_outside(&self, chain: &[Vec<usize>]) -> Vec<(Vec<usize>, Act)> {
        fn walk(
            node: &Retained,
            path: &mut Vec<usize>,
            found: &mut impl FnMut(&[usize], &PressOutside),
        ) {
            if let Some(outside) = &node.modifiers.press_outside {
                found(path, outside);
            }
            for (index, child) in focus::in_reach(node) {
                path.push(index);
                walk(child, path, found);
                path.pop();
            }
        }
        let mut sent = Vec::new();
        let layer = chain.first().and_then(|pressed| self.layer_of(pressed));
        if let Some(root) = &self.root {
            walk(root, &mut Vec::new(), &mut |path, PressOutside(act)| {
                if self.layer_of(path) == layer && !chain.iter().any(|pressed| pressed == path) {
                    sent.push((path.to_vec(), act.clone()));
                }
            });
        }
        sent
    }

    /// Sends `event` to the widget at `path`, coming up from the widget
    /// `below` it where it does, or for its part keyed `part`, and marks
    /// what it changed on it and every node above it.
    fn deliver_one(
        &mut self,
        path: &[usize],
        (below, part): (&[usize], Option<u64>),
        event: &Event,
        sent: &mut Vec<Act>,
        cursor: &mut Option<CursorShape>,
    ) -> Handled {
        let (reduce_motion, ring_shown) = (self.env.reduce_motion, self.ring_shown());
        let Some(root) = self.root.as_mut() else { return Handled::No };
        let target = target_place(root, path, below);
        let sought = sought_place(root, path, event);
        let fold = row_fold(root, path, below, event);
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
                ring_shown,
                below,
                target,
                sought,
                fold: fold.as_ref().map(|(at, open)| (at.as_slice(), *open)),
                part,
                route: Route::Own,
                _commands: PhantomData,
            };
            (widget.event(&mut cx, event), node.serial)
        };
        self.effects.extend(effects.into_iter().map(|effect| (serial, effect)));
        mark_path(root, path, dirty);
        if dirty.paint && !dirty.layout {
            self.damaged.mark(path);
        }
        handled
    }

    /// Lays out and paints again the widget numbered `serial`, as when a
    /// picture it waited for arrives; nothing where it is gone.
    pub(crate) fn relayout_serial(&mut self, serial: u64) {
        let Some(path) = self.path_of_serial(serial) else { return };
        let Some(root) = &mut self.root else { return };
        mark_path(root, &path, Dirty::ALL);
    }

    /// Has the node at `path` drawn again, and read again by the screen
    /// reader.
    pub(crate) fn renew_path(&mut self, path: &[usize]) {
        self.damage_path(path);
        if let Some(root) = &mut self.root
            && focus::node_at(root, path).is_some()
        {
            mark_path(root, path, Dirty { layout: false, paint: false, access: true });
        }
    }

    /// Marks the widget at `path` to be painted again where it is, as when
    /// the focus ring comes to it or leaves it.
    pub(crate) fn damage_path(&mut self, path: &[usize]) {
        let Some(root) = &mut self.root else { return };
        if focus::node_at(root, path).is_none() {
            return;
        }
        mark_path(root, path, Dirty { layout: false, paint: true, access: false });
        self.damaged.mark(path);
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

/// Has each element of `tips` be described by its tooltip: the first
/// node on the root's child the tooltip is on describes the element's
/// node, or the first node within the element where it has none.
fn link_tips(nodes: &mut [AccessNode], tips: &[(Vec<usize>, usize)]) {
    for (element, layer) in tips {
        let Some(tip) = first_within(nodes, &[*layer]).map(|tip| tip.id) else { continue };
        let exact = find_mut(nodes, &|node| node.path == *element && !Numbers::is_group(node.id));
        let found = match exact {
            Some(found) => Some(found),
            None => find_mut(nodes, &|node| node.path.starts_with(element)),
        };
        if let Some(node) = found {
            Rc::make_mut(&mut node.node).set_described_by(tip);
        }
    }
}

/// The first of `nodes` and the nodes within them whose path begins with
/// `path`, in reading order.
fn first_within<'n>(nodes: &'n [AccessNode], path: &[usize]) -> Option<&'n AccessNode> {
    nodes.iter().find_map(|node| {
        if node.path.starts_with(path) { Some(node) } else { first_within(&node.children, path) }
    })
}

/// The first of `nodes` and the nodes within them that `wanted` takes, in
/// reading order.
fn find_mut<'n>(
    nodes: &'n mut [AccessNode],
    wanted: &dyn Fn(&AccessNode) -> bool,
) -> Option<&'n mut AccessNode> {
    for node in nodes {
        if wanted(node) {
            return Some(node);
        }
        if let Some(found) = find_mut(&mut node.children, wanted) {
            return Some(found);
        }
    }
    None
}

/// The number of the node of the widget at `path`, or of the nearest one
/// above it that has a node.
fn focused(nodes: &[AccessNode], path: &[usize]) -> Option<u32> {
    nodes.iter().find_map(|node| {
        if !path.starts_with(&node.path) {
            return None;
        }
        // A part's node shares its widget's path: the focus is the
        // widget's.
        if node.part.is_some() {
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
/// `id` or is a control that a press has send it; `path` is `node`'s, and
/// becomes the part's.
fn inside(
    node: &Retained,
    id: &str,
    keymap: &crate::keymap::Keymap,
    path: &mut Vec<usize>,
) -> Option<Inside> {
    for (index, child) in node.children.iter().enumerate() {
        if !child.laid.placed {
            continue;
        }
        path.push(index);
        if let Some(offer) = child.offers.iter().find(|offer| offer.command.id() == id) {
            return Some(Inside::Offer(offer.clone()));
        }
        if child.sends.as_ref().is_some_and(|act| act.command.id() == id)
            && access::takes_press(child, keymap)
        {
            return Some(Inside::Control);
        }
        if let Some(found) = inside(child, id, keymap, path) {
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

/// Builds the widget of a node of `kind`; what it asks of the window as
/// it first shows goes to `effects`.
fn build(kind: &Kind, env: &Env, effects: &mut Vec<Effect>) -> Box<dyn AnyWidget> {
    match kind {
        Kind::Widget(kind) => kind.build(&mut BuildCx { env, effects }),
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
            let mut asked = Vec::new();
            node.state = Some(build(kind, env, &mut asked));
            effects.extend(asked.into_iter().map(|effect| (node.serial, effect)));
            dirty = Dirty::ALL;
        }
    }
    if !Rc::ptr_eq(&node.modifiers, &element.modifiers) && node.modifiers != element.modifiers {
        // The widgets below read the scheme, the direction and the control
        // size this node's modifiers set, so they are laid out and drawn
        // again too.
        if passes_down(&node.modifiers) != passes_down(&element.modifiers) {
            node.children.iter_mut().for_each(mark_all);
        }
        dirty.merge(if node.modifiers.looks_as(&element.modifiers) {
            Dirty { layout: false, paint: false, access: true }
        } else {
            Dirty::ALL
        });
        node.modifiers = Rc::clone(&element.modifiers);
    }
    node.made = element.made;
    live::Live::take(&mut node.live, element, env);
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
    if std::mem::take(&mut node.rearranged) {
        dirty = Dirty::ALL;
    }
    node.dirty.merge(dirty);
    // Not all of `node.dirty`: what was due in it before this view is known
    // above it, unless its parent was done without it, as a version of a part
    // that is not the one shown.
    dirty
}

/// Whether `event` is the first button of a mouse going down, or a finger
/// or a pen.
fn begins_press(event: &Event) -> bool {
    let Event::Pointer(pointer) = event else { return false };
    pointer.phase() == PointerPhase::Down
        && matches!(pointer.button(), None | Some(PointerButton::Primary))
}

/// Whether `kept` and `offered` are the same commands, in the same order.
fn same_offers(kept: &[Act], offered: &[Act]) -> bool {
    kept.len() == offered.len()
        && kept.iter().zip(offered).all(|(kept, offered)| kept.command.same(&*offered.command))
}

/// The serial of the layer a drag's drop place and preview are drawn in,
/// which no node has.
const OVERLAY: u64 = u64::MAX;

/// Where the node at `path` is in the window after every transform, if the
/// last layout placed it and every node above it.
fn window_place(root: &Retained, path: &[usize]) -> Option<Rect> {
    window_rect(root, path, |node| node.place)
}

/// Where the rectangle `rect` gives of the node at `path` is in the window,
/// as [`window_place`].
fn window_rect(root: &Retained, path: &[usize], rect: fn(&Retained) -> Rect) -> Option<Rect> {
    let (to_window, node) = placed(root, path)?;
    Some(access::bounds(to_window, rect(node)))
}

/// The node at `path`, if it shows, and what moves its place to the window.
fn placed<'a>(root: &'a Retained, path: &[usize]) -> Option<(geometry::Transform, &'a Retained)> {
    let mut node = root;
    let mut to_window = geometry::Transform::identity();
    for &index in path {
        let own = node.transform.map_or(to_window, |transform| transform.then(&to_window));
        to_window = node.turn.map_or(own, |turn| turn.then(&own));
        node = node.children.get(index).filter(|child| child.laid.placed)?;
    }
    Some((node.transform.map_or(to_window, |transform| transform.then(&to_window)), node))
}

/// Where the widget the event for `path` was meant for is, from the corner
/// of the widget at `path`: the widget at `below` under it, or the part of
/// it the keyboard is on (a list's row) when that part shows. None when
/// the event was meant for the widget itself.
fn target_place(root: &Retained, path: &[usize], below: &[usize]) -> Option<Rect> {
    if below.is_empty() {
        return None;
    }
    let own = window_place(root, path)?;
    let inner: Vec<usize> = path.iter().chain(below).copied().collect();
    let focused = focus::node_at(root, &inner)
        .and_then(|node| node.state.as_ref())
        .map(|widget| widget.focused_path())
        .and_then(|within| {
            let mut deeper = inner.clone();
            deeper.extend(within);
            window_place(root, &deeper)
        });
    let place = part_place(root, &inner, None).or(focused);
    let place = match place {
        Some(place) => place,
        None => window_place(root, &inner)?,
    };
    Some(Rect::new(Point::new(place.left() - own.left(), place.top() - own.top()), place.size))
}

/// Where the part `part` of the widget at `path` is in the window, or, with
/// none named, the part that the keyboard is on ([`AnyWidget::part_place`]).
fn part_place(root: &Retained, path: &[usize], part: Option<u64>) -> Option<Rect> {
    let place = focus::node_at(root, path)?.state.as_ref()?.part_place(part)?;
    let (to_window, node) = placed(root, path)?;
    let corner = node.content.origin - Point::default();
    Some(access::bounds(to_window, Rect::new(place.origin + corner, place.size)))
}

/// Where the widget under the one at `path` is whose place that one asks for
/// as it is given `event` ([`AnyWidget::seeks`]), from its corner: a text's
/// words, not the room it was given.
fn sought_place(root: &Retained, path: &[usize], event: &Event) -> Option<Rect> {
    let sought = focus::node_at(root, path)?.state.as_ref()?.seeks(event)?;
    let own = window_place(root, path)?;
    let inner: Vec<usize> = path.iter().copied().chain(sought).collect();
    let mut place = window_place(root, &inner)?;
    let sought = focus::node_at(root, &inner)?.state.as_ref()?;
    if let Some(words) = crate::controls::extent(sought.as_ref()) {
        let corner = Point::new(place.left() + words.left(), place.top() + words.top());
        place = Rect::new(corner, words.size);
    }
    Some(Rect::new(Point::new(place.left() - own.left(), place.top() - own.top()), place.size))
}

/// The first part of what the widget at `path` asks about as it is given
/// `event`, which comes up from `below` it ([`AnyWidget::seeks_fold`]), that
/// opens and closes a list's row: its path from that widget down, and whether
/// it is open.
fn row_fold(
    root: &Retained,
    path: &[usize],
    below: &[usize],
    event: &Event,
) -> Option<(Vec<usize>, bool)> {
    fn first(node: &Retained, at: &mut Vec<usize>) -> Option<bool> {
        if !node.laid.placed || node.modifiers.still {
            return None;
        }
        if let Some(open) = node.state.as_ref().and_then(|widget| widget.folds_row()) {
            return Some(open);
        }
        for (index, child) in node.children.iter().enumerate() {
            at.push(index);
            if let Some(open) = first(child, at) {
                return Some(open);
            }
            at.pop();
        }
        None
    }
    let widget = focus::node_at(root, path)?;
    let mut at = widget.state.as_ref()?.seeks_fold(event, below)?;
    let open = first(focus::node_at(widget, &at)?, &mut at)?;
    Some((at, open))
}

/// The node at `path` under `root`.
fn node_at_mut<'a>(root: &'a mut Retained, path: &[usize]) -> Option<&'a mut Retained> {
    let mut node = root;
    for &index in path {
        node = node.children.get_mut(index)?;
    }
    Some(node)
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

/// What of `modifiers` the node's subtree inherits (`Inherited::inside`).
fn passes_down(modifiers: &Modifiers) -> (Option<Scheme>, bool, Option<ControlSize>) {
    (modifiers.scheme, modifiers.keep_direction, modifiers.control_size)
}

/// Marks everything in `node`'s subtree to be done again.
fn mark_all(node: &mut Retained) {
    mark_each(node, Dirty::ALL);
}

/// Marks each node of `node`'s subtree with `dirty`.
fn mark_each(node: &mut Retained, dirty: Dirty) {
    node.dirty.merge(dirty);
    node.children.iter_mut().for_each(|child| mark_each(child, dirty));
}

/// Clears a bit of `node`'s subtree's dirty marks.
fn clear(node: &mut Retained, bit: fn(&mut Dirty)) {
    bit(&mut node.dirty);
    for child in &mut node.children {
        clear(child, bit);
    }
}

impl WindowTree {
    /// Has the last `covered` logical pixels of the window be covered: the
    /// next layout has the room above them. What a scroll was moved by for a
    /// cover that goes is moved back, unless the person scrolled it since.
    pub(crate) fn set_covered(&mut self, covered: f64) {
        if covered == self.covered {
            return;
        }
        self.lift_due = covered > self.covered;
        self.covered = covered;
        if covered == 0.0 {
            for (path, before, after) in std::mem::take(&mut self.lifted) {
                if self.scroll_offset(&path) == Some(after) {
                    self.put_scroll_back(&path, before);
                }
            }
        }
    }

    /// Scrolls what has the keyboard into the room left above a cover that
    /// has just grown.
    pub(crate) fn lift_focus(&mut self) {
        if !std::mem::take(&mut self.lift_due) {
            return;
        }
        let Some(path) = self.focus_path() else { return };
        let before: Vec<_> = (0..path.len())
            .filter_map(|depth| {
                let around = path[..depth].to_vec();
                self.scroll_offset(&around).map(|offset| (around, offset))
            })
            .collect();
        self.reveal(&path);
        for (path, from) in before {
            let Some(to) = self.scroll_offset(&path).filter(|to| *to != from) else { continue };
            // A cover that grows again keeps where the scroll was first.
            match self.lifted.iter_mut().find(|(known, ..)| *known == path) {
                Some(known) => known.2 = to,
                None => self.lifted.push((path, from, to)),
            }
        }
    }
}
