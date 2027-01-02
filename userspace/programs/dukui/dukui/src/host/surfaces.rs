// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The surfaces of their own the window's widgets show: popups placed
//! against a widget (menus, popovers, tooltips; section 20.2 of the
//! design) and dialogs (section 20.3).
//!
//! A widget answers [`AnyWidget::surface`](crate::widget::AnyWidget::surface)
//! while one is open. After each layout the host asks the tree which
//! widgets answer, and keeps a surface layer for each: a child of the
//! window's root stack, after the app's view and the dock's slot, that
//! holds the content, so the content's state, focus, commands and
//! screen-reader nodes stay the window's. The layers are stacked in the
//! order their surfaces opened, the newest last, and each keeps its
//! place in the stack while it is open: one that closes while a later
//! one is open leaves an empty place, so the paths into the later ones,
//! which the focus and their owners are, still hold. The layer lays its content out
//! once with no bound to learn its size, the host opens a platform surface
//! of that size placed against the widget, and the window server says
//! where it went; the layer then lays the content out at that size and
//! place, in the window's coordinates, which are where the surface is on
//! the screen against the window, so the reader's bounds are right as
//! they are. Each surface is painted from its layer alone and handed to
//! the render thread as a window of its own; a popup draws on its
//! parent's frame clock, as windowd times only toplevels.
//!
//! The pointer over a surface is hit-tested in its layer alone; a tooltip
//! takes none, so the window server sends it on to the window under the
//! tooltip, and a hover card takes it without the keyboard. A key goes to
//! the focus, which a popup that grabs and a dialog take into their layer
//! and give back when they close; a surface that closes while a later
//! one holds the focus hands where it would give it back to on to that
//! one. A surface closes when its widget no longer answers one; the
//! widget is told to close it ([`PopupEvent::Dismiss`]) when the window
//! server dismisses a popup, when an Escape no widget took is pressed
//! over one that takes input (`keys.rs` says who is sent Escape first),
//! when the person presses outside a popup that grabs in the app's own
//! windows (which the window server leaves to the app), and when the
//! person closes a dialog. A menu or a popover, a popup that grabs, fades
//! in as it opens (section 19.1), its layer's opacity drawn over the whole
//! surface. A popup closes at once; a dialog stays until its widget stops
//! answering, as its `on_cancel` decides. While a modal
//! dialog shows, the window and the surfaces opened before it take no
//! input: windowd refuses it, and so does the host, for a platform that
//! sends it anyway and for the screen reader's requests.
//!
//! When a surface shows in the wrong place, compare its layer's place with
//! the platform's `Placed`; when the pointer reaches the wrong widget,
//! compare the layer's index among the root's children with `FIRST`.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{
    Area, Around, Claim, Edge, Event as PlatformEvent, FrameTiming, Placement, Platform,
    PointerEvent, PointerKind, Role, Size as Points, WindowId, WindowOptions, WindowState,
};

use super::palette::layer;
use super::title_bar::TITLE;
use super::windows::nanos;
use super::{Common, Drawn, WindowHost};
use crate::access;
use crate::access::Politeness;
use crate::context;
use crate::controls::menu;
use crate::controls::own::OwnCommand;
use crate::dialog::{open_of, shows_dialog};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, Node};
use crate::holders::Holders;
use crate::ids::InstanceId;
#[cfg(feature = "testing")]
use crate::layout::Vector;
use crate::layout::{Point, Rect, Size, Space};
use crate::log;
use crate::motion::Transition;
use crate::popover::is_panel;
use crate::render::{Frame, Note, Painter};
use crate::style::Scheme;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx,
    PopupEvent, Surface, SurfaceKind, UpdateCx,
};
use crate::window_tree::floating::shadow_room;
use crate::window_tree::{Damaged, Declared, NodeRef, WindowTree, popover_surface};

/// The index of the first surface layer among the root stack's children:
/// after the app's view, the dock, the notice and the title bar's content
/// (`layer::framed`).
pub(super) const FIRST: usize = super::title_bar::TITLE + 1;

/// How long after its first frame a window that comes up in front has been
/// given the keyboard.
const KEYS_WITHIN: Duration = Duration::from_secs(1);

/// The largest side a surface's content is measured at, in logical
/// pixels, where the screen's size is not known: content that fills what
/// it is given takes this. A popup is placed against its widget, not
/// within the window, so the window does not bound it; the screen does.
const MOST: f64 = 8192.0;

/// A surface a widget shows, as the host keeps it.
pub(super) struct Layer {
    /// The path of the widget that shows it, in the view shown last; empty
    /// for a surface of the host's own.
    owner: Vec<usize>,
    /// The serial of that widget, which the surface stays open with
    /// wherever a later view has it.
    owner_serial: u64,
    /// Its number, unique in the window, which keys its layer in the
    /// stack so the layer keeps its widgets whatever closes before it.
    id: u64,
    version: u64,
    kind: SurfaceKind,
    content: Rc<Node>,
    /// Whose view that widget is in, and so whose the content is.
    holders: Holders,
    /// The rectangle it is placed against, in the window's logical
    /// pixels.
    anchor: Rect,
    /// The place of the layer it is placed against, when its widget is in
    /// another surface: a submenu's menu, a list's dialog.
    parent: Option<usize>,
    /// The size its content asks, in logical pixels, once laid out.
    measured: Rc<Cell<Option<Size>>>,
    /// Its window on the platform, once opened.
    window: Option<WindowId>,
    /// The placement it was last opened or moved with.
    asked: Option<Placement>,
    /// Where it is, in the window's logical pixels, once the window
    /// server said.
    place: Option<Point>,
    /// Its size in points, as last configured. It is drawn at the
    /// window's scale, as its content is laid out in the window's tree.
    size: Option<Points>,
    /// The size a dialog last asked the window server for.
    asked_size: Option<Points>,
    /// The side of its anchor the window server placed it on, once it
    /// said, as its content was told.
    side: Option<Edge>,
    /// Where along that side the middle of the anchor is, as its content
    /// was told.
    aim: Option<i32>,
    /// The configure its next frame answers.
    configure: Option<u32>,
    /// When the earliest configure that gave it another size, and that no
    /// frame answers yet, came.
    resized_at: Option<u64>,
    /// It is to be drawn.
    due: bool,
    /// The number of its last frame.
    serial: u64,
    /// Its next frame draws all of it: its first, or one after a change
    /// it could not draw.
    whole: bool,
    /// Its pixels as last handed over.
    drawn: Option<Drawn>,
    /// The widget the focus goes back to when it closes, or none where no
    /// widget had it, if it took the focus.
    restore: Option<Option<NodeRef>>,
    /// Whether a screen reader listens to a dialog's window.
    reader: bool,
    /// The scheme of the region its widget is in, which a popup is drawn in.
    /// A dialog has a window of its own, in the person's.
    scheme: Scheme,
}

impl Layer {
    /// Its window on the platform is gone, with all the window server said
    /// of it: it is opened again.
    fn closed(&mut self) {
        self.window = None;
        self.asked = None;
        self.place = None;
        self.side = None;
        self.size = None;
        self.asked_size = None;
        self.configure = None;
        self.resized_at = None;
        self.whole = true;
        self.reader = false;
    }

    /// Whether it takes the keyboard and pointer.
    fn takes_input(&self) -> bool {
        match self.kind {
            SurfaceKind::Popup { grab, .. } => grab,
            SurfaceKind::Dialog { .. } => true,
        }
    }

    /// Whether the widget that shows it keeps the keyboard's focus and
    /// is sent the keys, as a combo box does for its list.
    fn keeps_focus(&self) -> bool {
        self.content.kind.name() == super::popup::LIST
    }

    /// Whether the pointer over it reaches its content: one that takes
    /// input does, and so does a hover card; a tooltip lets it through.
    fn takes_pointer(&self) -> bool {
        self.takes_input() || matches!(self.kind, SurfaceKind::Popup { pointer: true, .. })
    }

    /// Whether it is a popup that grabs, which a press outside it in
    /// the app's windows dismisses.
    fn grabs(&self) -> bool {
        matches!(self.kind, SurfaceKind::Popup { grab: true, .. })
    }

    /// Whether it is a dialog that keeps the person from the window
    /// while it is open.
    fn modal(&self) -> bool {
        matches!(self.kind, SurfaceKind::Dialog { modal: true, .. })
    }

    /// Whether it is a popover that leaves the keyboard where it is, whose
    /// controls Tab reaches as part of what it is about.
    fn is_beside(&self) -> bool {
        !self.takes_input() && self.takes_pointer() && is_panel(&self.content)
    }

    /// Whether it is a menu.
    fn is_menu(&self) -> bool {
        self.content.kind.name() == menu::MENU
    }

    /// Whether it goes on showing what its widget shows now, as `surface`:
    /// a dialog a dialog, and a popup one that takes the same input, as a
    /// tooltip and a popover of one button do not.
    fn goes_on(&self, surface: &Surface) -> bool {
        let same_input = match (self.kind, surface.kind) {
            (
                SurfaceKind::Popup { grab, pointer, .. },
                SurfaceKind::Popup { grab: grabs, pointer: points, .. },
            ) => grab == grabs && pointer == points,
            (SurfaceKind::Dialog { .. }, SurfaceKind::Dialog { .. }) => true,
            _ => false,
        };
        same_input && is_panel(&self.content) == is_panel(&surface.content)
    }

    /// Whether, while it has the keyboard, a key reaches only the
    /// commands in it: a modal dialog's or a popup's that grabs.
    fn holds_keys(&self) -> bool {
        self.modal() || self.grabs()
    }

    /// Finds its widget's element in `view`, the view of `root` that `tree`
    /// shows next, and takes from it whose view it is in, and what the
    /// dialog or the popover there shows. The rest of what widgets show
    /// (menus, lists) they make themselves, and `sync_surfaces` asks them
    /// for it, as it closes a layer whose widget has gone.
    fn follow(&mut self, root: InstanceId, tree: &WindowTree, view: &Node) {
        let Some(owner) = tree.path_in(view, &self.owner) else { return };
        let direction = tree.direction_at(&self.owner);
        self.owner = owner;
        let (holders, Some(widget)) = Holders::along(root, view, &self.owner) else { return };
        self.holders = holders;
        if matches!(self.kind, SurfaceKind::Dialog { .. }) {
            if let Some(open) = open_of(widget) {
                self.content = Rc::clone(&open.content);
            }
        } else if is_panel(&self.content)
            && let Some(popover) = &widget.modifiers.popover
        {
            let Surface { content, version, kind } = popover_surface(popover, direction);
            if version != self.version {
                (self.content, self.version, self.kind) = (content, version, kind);
            }
        }
    }

    /// Its layer's element, at the window's `text_size` points to a
    /// logical pixel, laid out in a room no larger than `screen`, and a
    /// dialog or a menu in one no larger than `beside`, the room its window
    /// has beside the taskbar, if it is known.
    fn node(&self, text_size: f64, screen: Option<Points>, beside: Option<Points>) -> Rc<Node> {
        let place = match self.kind {
            SurfaceKind::Popup { .. } => self.place,
            SurfaceKind::Dialog { .. } => Some(Point::default()),
        };
        let logical = |points: u32| f64::from(points) / text_size;
        let dialog = matches!(self.kind, SurfaceKind::Dialog { .. });
        let kind = LayerKind {
            place,
            size: self.size.map(|size| Size::new(logical(size.width), logical(size.height))),
            measured: Rc::clone(&self.measured),
            dialog,
            screen: beside.filter(|_| dialog || self.is_menu()).or(screen),
            holders: self.holders.clone(),
        };
        let children = vec![Element::<()>::from_rc(Rc::clone(&self.content))];
        let layer = Element::<()>::new(Kind::Widget(Rc::new(kind)), children, false).key(self.id);
        let layer = if dialog { layer } else { layer.scheme(self.scheme) };
        // A menu or a popover fades in over `Motion::Medium` as it opens,
        // over `Motion::Short` while the person reduces motion, and closes
        // at once (section 19.1).
        if self.grabs() { layer.transition(Transition::fade_in()).node } else { layer.node }
    }
}

/// The surfaces the window's widgets show, and what the window server
/// said of them.
#[derive(Default)]
pub(super) struct Surfaces {
    /// The open ones, in the order they opened, each at its place in the
    /// stack: the root's child `FIRST` and on. A place whose surface
    /// closed while a later one is open is empty until the later ones
    /// close.
    layers: Vec<Option<Layer>>,
    /// The number the next layer opened is given.
    next_id: u64,
    /// The app's window or surface that has the keyboard, as the
    /// platform last said.
    keyboard: Option<WindowId>,
    /// The keyboard left one of the app's windows since the platform's
    /// events were last handled: unless another of them has it once they
    /// are, it left the app.
    keyboard_leaving: bool,
    /// The surfaces dismissed whose widgets still answer them, by the
    /// widget's serial and the version: they stay closed until the widget
    /// answers another.
    dismissed: Vec<(u64, u64)>,
    /// A modal dialog opened, which what was under way behind it is still
    /// to be ended for (`behind_dialog`).
    modal_opened: bool,
    /// The room the window had beside the taskbar as the stack last showed,
    /// which its dialogs and its menus were laid out in.
    beside: Option<Points>,
    /// The window's frame timing, which its popups are drawn by.
    timing: Option<FrameTiming>,
    /// The standard command a menu item chose, which runs once the menus
    /// have closed and the focus is back (`host/menus.rs`).
    pub(super) chosen: Option<crate::standard::Standard>,
    /// What the palette or the emoji picker shows, while one is open: a
    /// surface the host itself owns, whose owner is the empty path.
    pub(super) overlay: Option<Overlay>,
    /// The number of the overlay's content, which differs whenever the
    /// content does.
    pub(super) overlay_version: u64,
}

/// The surface of the palette, the shortcuts window or the emoji picker.
pub(super) struct Overlay {
    pub(super) content: Rc<Node>,
    /// What it is placed against, in the window's logical pixels.
    pub(super) anchor: Rect,
    /// The root's child of the surface it opens over, a dialog or a
    /// popup the focus was in; none for the window.
    pub(super) within: Option<usize>,
    pub(super) kind: SurfaceKind,
}

impl Surfaces {
    /// Whether the window or a surface of its has the keyboard.
    pub(super) fn has_keyboard(&self) -> bool {
        self.keyboard.is_some()
    }

    /// The layer at place `index`, if it is open.
    fn get(&self, index: usize) -> Option<&Layer> {
        self.layers.get(index)?.as_ref()
    }

    /// The layer at place `index`, if it is open, to change.
    fn get_mut(&mut self, index: usize) -> Option<&mut Layer> {
        self.layers.get_mut(index)?.as_mut()
    }

    /// The open layers with their places, the first opened first.
    fn open(&self) -> impl DoubleEndedIterator<Item = (usize, &Layer)> {
        self.layers.iter().enumerate().filter_map(|(index, layer)| Some((index, layer.as_ref()?)))
    }

    /// The root's children that hold the open surfaces.
    pub(super) fn roots(&self) -> Vec<usize> {
        self.open().map(|(index, _)| FIRST + index).collect()
    }

    /// Whether a surface that takes the keyboard is open: a dialog, or a
    /// popup that grabs. A tooltip or a hover card is not one.
    pub(super) fn takes_input(&self) -> bool {
        self.open().any(|(_, layer)| layer.takes_input())
    }

    /// Whether a popup that grabs is open, as a menu is.
    pub(super) fn grabbing(&self) -> bool {
        self.open().any(|(_, layer)| layer.grabs())
    }

    /// The path of the widget whose menu is open: a submenu is its menu's.
    pub(super) fn menu_owner(&self) -> Option<&[usize]> {
        let (_, menu) = self.open().find(|(_, layer)| layer.is_menu())?;
        Some(&menu.owner)
    }

    /// The widget that had the focus before the menus it is in, at
    /// `focus`, took it, or none if nothing had it. None at all where it is
    /// in no menu.
    pub(super) fn before_menus(&self, focus: &[usize]) -> Option<Option<&NodeRef>> {
        let mut found: Option<&NodeRef> = None;
        // A chain of menus is no longer than the layers there are.
        for _ in 0..self.layers.len() {
            let at = found.map_or(focus, NodeRef::path);
            let layer = at.first().and_then(|root| self.get(root.checked_sub(FIRST)?));
            match layer.filter(|layer| layer.is_menu()).and_then(|layer| layer.restore.as_ref()) {
                Some(Some(before)) => found = Some(before),
                Some(None) => return Some(None),
                None => break,
            }
        }
        found.map(Some)
    }

    /// The path of the widget whose surface the surface that the widget
    /// at `asker`, in a layer, is in hangs from at the bottom of its
    /// chain: a menu's bar.
    pub(super) fn bar_of(&self, asker: &[usize]) -> Option<Vec<usize>> {
        let mut layer = self.get(asker.first()?.checked_sub(FIRST)?)?;
        // A chain of layers is no longer than the layers there are.
        for _ in 0..self.layers.len() {
            let Some(parent) = layer.parent else { break };
            layer = self.get(parent)?;
        }
        Some(layer.owner.clone())
    }

    /// Whether the layer at `index` is placed against the one at
    /// `within`, or against one that is, and so on.
    fn placed_within(&self, index: usize, within: usize) -> bool {
        let mut at = self.get(index).and_then(|layer| layer.parent);
        for _ in 0..self.layers.len() {
            match at {
                Some(parent) if parent == within => return true,
                Some(parent) => at = self.get(parent).and_then(|layer| layer.parent),
                None => return false,
            }
        }
        false
    }

    /// The place of the dialog the layer at `index` is placed against, or
    /// against a popup of: the window that shows it, and the reader's tree
    /// it is read in.
    fn dialog_of(&self, index: usize) -> Option<usize> {
        let mut at = self.get(index)?.parent;
        for _ in 0..self.layers.len() {
            let layer = self.get(at?)?;
            if matches!(layer.kind, SurfaceKind::Dialog { .. }) {
                return at;
            }
            at = layer.parent;
        }
        None
    }

    /// Has the surfaces that took the focus from the one on the root's
    /// child `closing`, which closes, give it back where this one would
    /// have, to `restore`.
    pub(super) fn hand_on(&mut self, closing: usize, restore: Option<&NodeRef>) {
        for later in self.layers.iter_mut().flatten() {
            if let Some(Some(before)) = &later.restore
                && before.path().first() == Some(&closing)
            {
                later.restore = Some(restore.cloned());
            }
        }
    }

    /// The place of the last modal dialog opened, while one is open: the
    /// window and the surfaces opened before it take no input.
    pub(super) fn modal(&self) -> Option<usize> {
        self.open().rev().find(|(_, layer)| layer.modal()).map(|(index, _)| index)
    }

    /// Whether a modal dialog waits for the person's answer.
    pub(super) fn asks(&self) -> bool {
        self.modal().is_some()
    }

    /// Whether the widget at `path` is kept from the person by a modal
    /// dialog: it is in the window, or in a surface opened before the
    /// dialog.
    pub(super) fn blocked(&self, path: &[usize]) -> bool {
        let Some(modal) = self.modal() else { return false };
        path.first().and_then(|root| root.checked_sub(FIRST)).is_none_or(|index| index < modal)
    }

    /// The root's child whose commands alone a key reaches, while a
    /// surface that holds the keys has the keyboard: the last opened,
    /// but for the palette's, which takes its keys first.
    pub(super) fn key_scope(&self) -> Option<usize> {
        let (index, _) =
            self.open().rev().find(|(_, layer)| layer.holds_keys() && !layer.owner.is_empty())?;
        Some(FIRST + index)
    }

    /// The number of the modal dialog that keeps the keys from what is under
    /// it, unique in the window.
    pub(super) fn modal_dialog(&self) -> Option<u64> {
        self.modal().and_then(|index| self.get(index)).map(|layer| layer.id)
    }

    /// Whether the root's child `root` holds a dialog.
    pub(super) fn is_dialog(&self, root: usize) -> bool {
        let layer = root.checked_sub(FIRST).and_then(|index| self.get(index));
        layer.is_some_and(|layer| matches!(layer.kind, SurfaceKind::Dialog { .. }))
    }

    /// The root's child whose commands alone are reached as if the focus
    /// were at `focus`: the surface it is in, if that holds the keys,
    /// or else the last modal dialog.
    pub(super) fn scope_of(&self, focus: &[usize]) -> Option<usize> {
        let index = focus.first().and_then(|root| root.checked_sub(FIRST));
        if let Some(index) = index
            && self.get(index).is_some_and(|layer| layer.holds_keys() && !layer.owner.is_empty())
        {
            return Some(FIRST + index);
        }
        let modal = self.modal()?;
        // A layer opened after the dialog, as its own popups are, is
        // within reach of it.
        Some(
            FIRST
                + index
                    .filter(|index| *index > modal && self.get(*index).is_some())
                    .unwrap_or(modal),
        )
    }
}

impl WindowHost {
    /// The stack the tree shows: the app's view `shown`, the dock's slot
    /// and the notice's, then the layer of each surface, an empty element in
    /// the place of each that closed before a later one. Its deferred views
    /// are built and its lists filled, from their items read again when
    /// `fresh`.
    ///
    /// A layer is stacked once what is before it is whole, since its widget
    /// may be in a list's row or in an earlier layer. It gets what the
    /// dialog or the popover shows in this very view: a field shown its old
    /// value for one frame would move its caret back.
    pub(super) fn stacked<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        shown: &Rc<Node>,
        fresh: bool,
    ) -> Rc<Node> {
        let text_size = self.tree.env().text_size;
        let (screen, beside) = (app.platform.screen(), self.sizes.room);
        self.surfaces.beside = beside;
        let count = self.surfaces.layers.len();
        // A window of the app's past has no other notice, for nothing goes on
        // in it.
        let past = app.past_in(self.root).map(|past| past.bar());
        let on_top = past.is_some();
        let notice = past.or_else(|| self.notice_node());
        let bar = self.shared_bar();
        let framed = layer::framed(shown, self.dock_node(), notice, bar, on_top);
        let mut view = self.fill_all(app, &framed, &mut Vec::new(), fresh);
        if let Some(title) = self.title_node(&view) {
            let title = self.fill_all(app, &title, &mut vec![TITLE], fresh);
            layer::put(&mut view, TITLE, title);
        }
        for index in 0..count {
            let node = match self.surfaces.get_mut(index) {
                Some(layer) => {
                    layer.follow(self.root, &self.tree, &view);
                    layer.node(text_size, screen, beside)
                }
                None => Element::<()>::empty().node,
            };
            let filled = self.fill_all(app, &node, &mut vec![FIRST + index], fresh);
            layer::put(&mut view, FIRST + index, filled);
        }
        view
    }

    /// Learns which widgets show a surface, and keeps a layer for each:
    /// new ones are stacked after the open ones, to be laid out, and gone
    /// ones closed. Returns whether the stack changed.
    pub(super) fn sync_surfaces<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let mut declared = self.tree.surfaces();
        declared.extend(self.host_declared());
        let named = |shown: &Declared| (shown.serial, shown.surface.version);
        self.surfaces.dismissed.retain(|gone| declared.iter().any(|shown| named(shown) == *gone));
        declared.retain(|shown| !self.surfaces.dismissed.contains(&named(shown)));
        let Some(view) = self.view.clone() else { return false };
        let mut changed = false;
        // A dialog's new content keeps the focus on the control it was on
        // when that control is still there, as a keyed row that moved is.
        let mut refocus = false;
        // One that is at another step takes the focus as if it opened.
        let mut stepped = None;
        let mut old = std::mem::take(&mut self.surfaces.layers);
        let mut kept: Vec<Option<Layer>> = old.iter().map(|_| None).collect();
        let was_open: Vec<bool> = old.iter().map(Option::is_some).collect();
        let mut opening = Vec::new();
        for shown in declared {
            // A widget in a surface is under that surface's layer, which
            // keeps its place while it is open.
            let within = match shown.owner.first() {
                Some(root) => Some(*root),
                None => self.surfaces.overlay.as_ref().and_then(|overlay| overlay.within),
            };
            // What a panel of the desktop opens lies over the screen, and not
            // over the ground that the panel's own scheme is for.
            let scheme = match self.mods.place {
                Some(_) => self.tree.env().scheme,
                None => self.tree.scheme_at(&shown.owner),
            };
            let parent = within
                .and_then(|root| root.checked_sub(FIRST))
                .filter(|index| was_open.get(*index).copied().unwrap_or(false));
            let same = old.iter().position(|layer| {
                layer.as_ref().is_some_and(|layer| {
                    layer.owner_serial == shown.serial && layer.goes_on(&shown.surface)
                })
            });
            let mut layer = match same.and_then(|at| old[at].take().map(|layer| (at, layer))) {
                Some(found) => Ok(found),
                None => {
                    changed = true;
                    self.surfaces.next_id += 1;
                    Err(Layer {
                        owner: shown.owner.clone(),
                        owner_serial: shown.serial,
                        id: self.surfaces.next_id,
                        version: shown.surface.version,
                        kind: shown.surface.kind,
                        content: Rc::clone(&shown.surface.content),
                        holders: Holders::along(self.root, &view, &shown.owner).0,
                        anchor: shown.anchor,
                        parent: None,
                        measured: Rc::default(),
                        window: None,
                        asked: None,
                        place: None,
                        size: None,
                        asked_size: None,
                        side: None,
                        aim: None,
                        configure: None,
                        resized_at: None,
                        due: false,
                        serial: 0,
                        whole: true,
                        drawn: None,
                        restore: None,
                        reader: false,
                        scheme,
                    })
                }
            };
            let shown_layer = match &mut layer {
                Ok((_, layer)) | Err(layer) => layer,
            };
            if shown_layer.version != shown.surface.version {
                // Content laid out again for a new size is measured again
                // before the surface opens or moves; the size it had
                // holds for content that did not change it.
                let is_dialog = matches!(shown.surface.kind, SurfaceKind::Dialog { .. });
                refocus |= is_dialog;
                if is_dialog && shown_layer.kind != shown.surface.kind {
                    stepped = Some(shown_layer.id);
                }
                // A dialog's new content is stacked with the view that
                // describes it, before its widget is asked.
                changed |= shown_layer.kind != shown.surface.kind
                    || !Rc::ptr_eq(&shown_layer.content, &shown.surface.content);
                shown_layer.version = shown.surface.version;
                shown_layer.kind = shown.surface.kind;
                shown_layer.content = Rc::clone(&shown.surface.content);
            }
            changed |= shown_layer.scheme != scheme;
            shown_layer.scheme = scheme;
            shown_layer.owner = shown.owner;
            shown_layer.anchor = shown.anchor;
            shown_layer.parent = parent;
            match layer {
                Ok((at, layer)) => kept[at] = Some(layer),
                Err(layer) => opening.push(layer),
            }
        }
        self.surfaces.layers = kept;
        // What is left closes, the last opened first, as a popup's
        // children close before it; the layers kept see it close.
        for (index, layer) in old.into_iter().enumerate().rev() {
            if let Some(layer) = layer {
                changed = true;
                self.surfaces.layers[index] = None;
                self.close_layer(app, index, layer);
            }
        }
        for layer in &opening {
            if let Some(said) = self.tree.hint_announcement(&layer.owner) {
                let words = self.tree.env().text(&said);
                self.tree.say(words, Politeness::Polite);
            }
        }
        // New ones open after every open one, in the order they opened.
        self.trim_layers();
        self.surfaces.layers.extend(opening.into_iter().map(Some));
        if changed {
            self.restack(app);
        }
        let modal = self.surfaces.modal();
        let id = modal.and_then(|index| self.surfaces.get(index)).map(|layer| layer.id);
        match modal {
            Some(index) if stepped.is_some() && stepped == id => {
                self.tree.focus_dialog(&[FIRST + index]);
            }
            _ if refocus => {
                self.refocus();
            }
            _ => {}
        }
        changed
    }

    /// Drops the empty places after the last open layer.
    fn trim_layers(&mut self) {
        while self.surfaces.layers.last().is_some_and(Option::is_none) {
            self.surfaces.layers.pop();
        }
    }

    /// Opens a platform surface for each layer whose content was laid out
    /// and whose parent is open, and moves the open popups whose anchor
    /// or size changed.
    pub(super) fn open_surfaces<P: Platform>(&mut self, app: &mut Common<P>) {
        let text_size = self.tree.env().text_size;
        for index in 0..self.surfaces.layers.len() {
            let parent = self.parent_of(index);
            let Some(layer) = self.surfaces.get(index) else { continue };
            let Some(measured) = layer.measured.get() else { continue };
            let Some((parent_window, parent_origin)) = parent else { continue };
            let size = points_of(measured, text_size);
            let options = match layer.kind {
                SurfaceKind::Popup { anchor_edge, gravity, offset, grab, pointer, .. } => {
                    let anchor = Rect::new(
                        Point::new(
                            layer.anchor.origin.x - parent_origin.x,
                            layer.anchor.origin.y - parent_origin.y,
                        ),
                        layer.anchor.size,
                    );
                    let placement = Placement {
                        anchor: area_of(anchor, text_size),
                        size,
                        anchor_edge,
                        gravity,
                        offset: (rounded(offset.0 * text_size), rounded(offset.1 * text_size)),
                        flip: true,
                        slide: true,
                        around: shadow_room(self.tree.env().tokens_in(layer.scheme), text_size),
                    };
                    let opener = self.panel.filter(|_| parent_window == self.id).and_then(|bar| {
                        Some((bar, area_of(self.tree.place_of(&layer.owner)?, text_size)))
                    });
                    let placement = match opener {
                        Some((bar, opener)) => bar.beside(self.size, opener, placement),
                        None => placement,
                    };
                    if layer.asked == Some(placement) {
                        continue;
                    }
                    if let Some(window) = layer.window {
                        match app.platform.reposition(window, &placement) {
                            Ok(()) => {
                                if let Some(layer) = self.surfaces.get_mut(index) {
                                    layer.asked = Some(placement);
                                }
                                continue;
                            }
                            Err(error) => {
                                // A window server that cannot move a popup
                                // has it closed and opened again where it
                                // now goes.
                                log::info(format_args!("a popup could not be moved: {error}"));
                                self.reopen(app, index);
                            }
                        }
                    }
                    if self.surfaces.get(index).is_some_and(|layer| layer.window.is_some()) {
                        continue;
                    }
                    let role = Role::Popup { parent: parent_window, placement, grab, pointer };
                    if let Some(layer) = self.surfaces.get_mut(index) {
                        layer.asked = Some(placement);
                    }
                    WindowOptions { size, role, ..WindowOptions::default() }
                }
                SurfaceKind::Dialog { modal, .. } => {
                    if let Some(window) = layer.window {
                        // A dialog whose content grew or shrank, as a task
                        // dialog's details do, asks for the size it needs.
                        if layer.size != Some(size) && layer.asked_size != Some(size) {
                            if let Some(layer) = self.surfaces.get_mut(index) {
                                layer.asked_size = Some(size);
                            }
                            if let Err(error) = app.platform.resize(window, size) {
                                log::info(format_args!("a dialog could not be resized: {error}"));
                            }
                        }
                        continue;
                    }
                    let role = Role::Dialog { parent: self.id, modal };
                    // With the person at work in another program, the
                    // window server gives the dialog the keyboard only for
                    // what they just did here, as the press of the close
                    // button of a window that has no keyboard. Else it has
                    // it once they come back to the window.
                    let claim = self.is_unattended(app).then_some(Claim::Person);
                    // The window server knows by the ID whose dialog it is.
                    let (app_id, title) = (self.app_id.clone(), self.title.clone());
                    WindowOptions { app_id, title, size, role, claim, ..WindowOptions::default() }
                }
            };
            match app.platform.open(&options) {
                Ok(window) => self.opened(app, index, window),
                Err(error) => log::info(format_args!("a surface could not be opened: {error}")),
            }
        }
    }

    /// Whether the person works in another program: they went there from
    /// the app, or the window came up behind it and never had the keyboard,
    /// which one that comes up in front has within [`KEYS_WITHIN`].
    fn is_unattended<P: Platform>(&self, app: &Common<P>) -> bool {
        let long_shown = |at: u64| (app.clock)().saturating_sub(at) >= nanos(KEYS_WITHIN);
        context::person_is_elsewhere()
            || (!context::has_keyboard() && self.drawn.is_some_and(long_shown))
    }

    /// Closes the platform's surface of the popup of layer `index`, which
    /// the window server could not move, and has it opened again at once
    /// where it now goes; the layer, its content and the focus in it stay.
    fn reopen<P: Platform>(&mut self, app: &mut Common<P>, index: usize) {
        let Some(layer) = self.surfaces.get_mut(index) else { return };
        let Some(window) = layer.window else { return };
        layer.closed();
        app.platform.close(window);
        app.render.note(Note::Closed(window));
        self.forget_text_input(window);
        // Its popups were placed against the window that closed.
        let later: Vec<usize> = (index + 1..self.surfaces.layers.len())
            .filter(|later| self.surfaces.placed_within(*later, index))
            .collect();
        for later in later.into_iter().rev() {
            self.reopen(app, later);
        }
    }

    /// The layer `index` opened as `window`: it is drawn on its parent's
    /// clock, and takes the focus if it takes input, unless it opened
    /// again in the place of its own surface.
    fn opened<P: Platform>(&mut self, app: &mut Common<P>, index: usize, window: WindowId) {
        let timing = self.surfaces.timing;
        let Some(layer) = self.surfaces.get_mut(index) else { return };
        let again = layer.restore.is_some();
        layer.window = Some(window);
        if matches!(layer.kind, SurfaceKind::Popup { .. })
            && let Some(timing) = timing
        {
            app.render.note(Note::Timing(window, timing));
        }
        if layer.takes_input() && !layer.keeps_focus() && !again {
            // The palette and the picker give the focus back themselves.
            if !layer.owner.is_empty() {
                // A surface that closed in the same turn (the menu whose item
                // opened this dialog) has not given its focus back yet: where
                // that was is where this one gives it back to, and the dialog
                // keeps the focus it takes now.
                let before = self.focus_back.take();
                layer.restore = Some(before.unwrap_or_else(|| self.tree.focused_ref()));
            }
            if matches!(layer.kind, SurfaceKind::Dialog { .. }) {
                self.surfaces.modal_opened |= layer.modal();
                self.tree.focus_dialog(&[FIRST + index]);
            } else {
                self.tree.focus_popup(&[FIRST + index]);
                // A menu that a key opened shows where the next key goes on
                // from.
                if self.keys.used {
                    self.tree.show_ring(true);
                }
            }
        }
    }

    /// Ends what was under way behind a modal dialog that has opened, as
    /// the person is kept from it until they answer: a drag, a row about
    /// to be renamed, a finger held for a context menu, and the palette or
    /// the emoji picker, whose keys are the dialog's now.
    pub(super) fn behind_dialog<P: Platform>(&mut self, app: &mut Common<P>) {
        if !std::mem::take(&mut self.surfaces.modal_opened) {
            return;
        }
        self.tree.each_list(|_, list| list.forget_slow_click());
        self.pointer.held_for_nothing();
        self.tree.set_long_press(None);
        self.end_drag_behind(app);
        self.cancel_pan(app);
        if self.overlay_layer().is_some_and(|layer| self.surfaces.blocked(&[layer])) {
            self.close_overlay_surface(app);
        }
    }

    /// Gives the focus to the widget at `path`, and not back to where a
    /// surface that just closed took it from: a menu whose command asked
    /// for this. One behind a modal dialog has it once the dialog, or what
    /// else took the focus from there, closes.
    pub(super) fn ask_focus(&mut self, path: Vec<usize>) {
        if !self.surfaces.blocked(&path) {
            self.focus_back = None;
            self.tree.set_focus(Some(path));
            return;
        }
        let Some(wanted) = self.tree.node_ref(&path) else { return };
        // The window's own children are one place; each surface is one.
        let place = |path: &[usize]| path.first().and_then(|root| root.checked_sub(FIRST));
        let from_there = |layer: &&mut Layer| match &layer.restore {
            Some(Some(before)) => place(before.path()) == place(&path),
            Some(None) => place(&path).is_none(),
            None => false,
        };
        if let Some(layer) = self.surfaces.layers.iter_mut().flatten().find(from_there) {
            layer.restore = Some(Some(wanted));
        }
    }

    /// The platform's window a layer is placed against and where that
    /// window's content is in the window, in logical pixels, if it is
    /// open and placed: a popup's place, or a dialog's corner.
    fn parent_of(&self, index: usize) -> Option<(WindowId, Point)> {
        let layer = self.surfaces.get(index)?;
        let Some(parent) = layer.parent else { return Some((self.id, Point::default())) };
        let window = self.surfaces.get(parent)?.window?;
        Some((window, self.layer_place(parent)?))
    }

    /// Closes the surface of `layer`, which was at place `index`, and
    /// gives the focus it took back: to where it was when it opened, or,
    /// while a later surface that takes input holds the focus, to that
    /// one, which then gives it back there when it closes.
    fn close_layer<P: Platform>(&mut self, app: &mut Common<P>, index: usize, layer: Layer) {
        if let Some(window) = layer.window {
            // The platform tells of the window it was opened from next.
            self.surfaces.keyboard.take_if(|had| *had == window);
            app.platform.close(window);
            app.render.note(Note::Closed(window));
            // What its field was told ends with it, and what its reader
            // was.
            self.forget_text_input(window);
            self.tree.forget_dialog(window);
        }
        let focused = self.tree.focus().and_then(|path| path.first()?.checked_sub(FIRST));
        let Some(restore) = layer.restore else {
            // A press gave the focus to a control in a hover card, which
            // took none itself: it goes to the card's element.
            if focused == Some(index) && !layer.owner.is_empty() {
                self.focus_back = Some(self.tree.node_ref(&layer.owner));
            }
            return;
        };
        self.surfaces.hand_on(FIRST + index, restore.as_ref());
        let held = focused
            .filter(|at| *at > index && self.surfaces.get(*at).is_some_and(Layer::takes_input));
        if held.is_none() {
            self.focus_back = Some(restore);
        }
    }

    /// Shows the stack again with the layers as they are now, and has the
    /// tree pass them by when it hit-tests the window.
    fn restack<P: Platform>(&mut self, app: &mut Common<P>) {
        let first = (!self.surfaces.layers.is_empty()).then_some(FIRST);
        self.tree.set_surfaces_from(first, self.surfaces.modal().map(|modal| FIRST + modal));
        let beside = self.surfaces.open().filter(|(_, layer)| layer.is_beside());
        self.tree
            .set_beside(beside.map(|(index, layer)| (FIRST + index, layer.owner_serial)).collect());
        self.show_stack(app);
    }

    /// The platform's window of the popup opened last, and its corner in the
    /// window's logical pixels.
    #[cfg(test)]
    pub(super) fn last_popup(&self) -> Option<(WindowId, Point)> {
        let (index, layer) = self.surfaces.open().next_back()?;
        Some((layer.window?, self.layer_place(index)?))
    }

    /// The layer of the platform's window `window`, if it is one.
    fn layer_of(&self, window: WindowId) -> Option<usize> {
        self.surfaces.open().find(|(_, layer)| layer.window == Some(window)).map(|(index, _)| index)
    }

    /// Whether the person's input to `window`, the window's own or one of
    /// its surfaces', is refused, as a modal dialog shows over it.
    pub(super) fn window_blocked(&self, window: WindowId) -> bool {
        let Some(modal) = self.surfaces.modal() else { return false };
        window == self.id || self.layer_of(window).is_some_and(|index| index < modal)
    }

    /// Whether the pointer's `event` is refused, as it is over a window a
    /// modal dialog keeps the person from: all but its leaving, and what a
    /// press that began before the dialog opened still does.
    fn pointer_refused(&self, event: &PointerEvent) -> bool {
        self.window_blocked(event.window)
            && !matches!(event.kind, PointerKind::Leave)
            && !self.pointer.holds_press()
    }

    /// Whether the screen reader's `request`, made of `window`, is refused:
    /// it acts on a widget a modal dialog keeps the person from, as the
    /// pointer's press there is, or on one that is only to be looked at.
    fn act_refused(&self, window: WindowId, request: &accesskit::ActionRequest) -> bool {
        if !self.shows_window(window) {
            return false;
        }
        match self.tree.path_of(request.target_node) {
            Some(path) => {
                let blocked = self.surfaces.modal().is_some() && self.surfaces.blocked(&path);
                blocked || self.tree.is_in_still(&path)
            }
            None => self.surfaces.modal().is_some(),
        }
    }

    /// After the platform's events were handled: the keyboard that left
    /// one of the app's windows and went to none of them left the app,
    /// which ends what it held (`keys.rs`).
    pub(super) fn keyboard_settled<P: Platform>(&mut self, app: &mut Common<P>) {
        if std::mem::take(&mut self.surfaces.keyboard_leaving) && self.surfaces.keyboard.is_none() {
            self.keyboard_left(app);
            self.tree.keyboard_away(true);
            self.tell_focus_within(app);
        }
    }

    /// Handles a platform event for one of the window's surfaces. Returns
    /// the event when it is not for one.
    pub(super) fn surface_event<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        event: PlatformEvent,
    ) -> Option<PlatformEvent> {
        match event {
            PlatformEvent::Timing { window, timing } if window == self.id => {
                self.surfaces.timing = Some(timing);
                for (_, layer) in self.surfaces.open() {
                    if let (Some(popup), SurfaceKind::Popup { .. }) = (layer.window, layer.kind) {
                        app.render.note(Note::Timing(popup, timing));
                    }
                }
                Some(event)
            }
            PlatformEvent::Focus { window, focused } if self.shows_window(window) => {
                // The keyboard moves among the app's windows, as from the
                // window to a popup that grabs, which keeps the focused
                // widget for it: only once none has it did it leave.
                if focused {
                    if !self.surfaces.has_keyboard() && !self.surfaces.keyboard_leaving {
                        self.keyboard.came((app.clock)());
                    }
                    self.surfaces.keyboard = Some(window);
                    self.guard.keyboard_came(super::guard::now(app));
                    self.tree.keyboard_away(false);
                    self.tell_focus_within(app);
                } else if self.surfaces.keyboard.is_none_or(|had| had == window) {
                    self.surfaces.keyboard = None;
                    self.surfaces.keyboard_leaving = true;
                }
                None
            }
            PlatformEvent::Pointer(pointer) if self.pointer_refused(&pointer) => None,
            PlatformEvent::Act { window, request } if self.act_refused(window, &request) => None,
            PlatformEvent::Placed { window, rect } => {
                self.surface_placed(app, window, rect);
                None
            }
            PlatformEvent::Dismissed { window } if window != self.id => {
                if let Some(index) = self.layer_of(window) {
                    self.dismiss(app, index);
                }
                None
            }
            PlatformEvent::Configure { window, size, state, serial, .. } if window != self.id => {
                self.surface_configured(app, window, size, state, serial);
                None
            }
            // A surface is as large as its content, which is never the
            // whole room.
            PlatformEvent::Room { window, .. } if window != self.id => None,
            PlatformEvent::Close(window) if window != self.id => {
                if let Some(index) = self.layer_of(window) {
                    self.dismiss(app, index);
                }
                None
            }
            PlatformEvent::Pointer(pointer) if pointer.window != self.id => {
                self.surface_pointer(app, &pointer).map(PlatformEvent::Pointer)
            }
            PlatformEvent::Timing { window, timing } => {
                // A dialog has a clock of its own. One that has closed
                // draws no more, and the render thread has let go of it.
                if self.layer_of(window).is_some() {
                    app.render.note(Note::Timing(window, timing));
                }
                None
            }
            PlatformEvent::TreeWanted { window, wanted } if window != self.id => {
                if let Some(index) = self.layer_of(window)
                    && let Some(layer) = self.surfaces.get_mut(index)
                {
                    layer.reader = wanted;
                    if wanted {
                        self.tree.restart_dialog_access(window);
                    }
                }
                None
            }
            // A dialog's node is a widget of the window's one tree, which
            // its number names, so the reader's ask of it is the window's.
            PlatformEvent::Act { window, .. } if window != self.id => Some(event),
            PlatformEvent::AboutToShow(window) | PlatformEvent::ShowCanceled(window)
                if window != self.id =>
            {
                let note = match event {
                    PlatformEvent::AboutToShow(_) => Note::AboutToShow(window),
                    _ => Note::ShowCanceled(window),
                };
                if self.layer_of(window).is_some() {
                    app.render.note(note);
                }
                None
            }
            event => Some(event),
        }
    }

    /// The window server placed the popup `window` at `rect` against its
    /// parent.
    fn surface_placed<P: Platform>(&mut self, app: &mut Common<P>, window: WindowId, rect: Area) {
        let Some(index) = self.layer_of(window) else { return };
        let Some((_, origin)) = self.parent_of(index) else { return };
        let text_size = self.tree.env().text_size;
        let place = Point::new(
            origin.x + f64::from(rect.x) / text_size,
            origin.y + f64::from(rect.y) / text_size,
        );
        let Some(layer) = self.surfaces.get_mut(index) else { return };
        let side = layer.asked.and_then(|asked| side_of(rect, &asked));
        let turned = side.filter(|side| layer.side != Some(*side));
        layer.side = side.or(layer.side);
        let aim = layer
            .asked
            .zip(layer.side)
            .map(|(asked, side)| rounded(aim_of(rect, &asked, side) / text_size));
        let aimed = aim.filter(|aim| layer.aim != Some(*aim));
        layer.aim = aim.or(layer.aim);
        let moved = layer.place != Some(place);
        if moved {
            layer.place = Some(place);
            layer.due = true;
        }
        if let Some(side) = turned {
            let content = vec![FIRST + index, 0];
            self.tree.deliver(&[content], &Event::Popup(PopupEvent::Placed(side)));
        }
        if let Some(aim) = aimed {
            let content = vec![FIRST + index, 0];
            self.tree.deliver(&[content], &Event::Popup(PopupEvent::Aimed(aim)));
        }
        if moved {
            self.show_stack(app);
        }
    }

    /// Lays the window's open dialogs out again if it has another room
    /// beside the taskbar than they were laid out in. The window server says
    /// the room before each size.
    pub(super) fn keep_dialogs_within_room<P: Platform>(&mut self, app: &mut Common<P>) {
        if self.surfaces.asks() && self.surfaces.beside != self.sizes.room {
            self.show_stack(app);
        }
    }

    /// The window server has the surface `window` be `size`, or leaves its
    /// size to the app.
    fn surface_configured<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        window: WindowId,
        size: Option<Points>,
        state: WindowState,
        serial: Option<u32>,
    ) {
        let Some(index) = self.layer_of(window) else { return };
        let text_size = self.tree.env().text_size;
        let Some(layer) = self.surfaces.get_mut(index) else { return };
        let size = size
            .or(layer.size)
            .or_else(|| layer.measured.get().map(|measured| points_of(measured, text_size)));
        let resized = size != layer.size;
        if resized {
            layer.resized_at.get_or_insert((app.clock)());
        }
        layer.size = size;
        layer.configure = serial.or(layer.configure);
        layer.due = true;
        app.render.note(Note::State(window, state, serial));
        if resized {
            self.show_stack(app);
        }
    }

    /// The pointer's `event` over the surface `event.window`, as an event
    /// of the window's, from where the surface is in it: it is hit-tested
    /// in the surface's layer alone while the host handles it. A press
    /// there dismisses the popups opened after it.
    fn surface_pointer<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        event: &PointerEvent,
    ) -> Option<PointerEvent> {
        let index = self.layer_of(event.window)?;
        if matches!(event.kind, PointerKind::Button { pressed: true, .. }) {
            self.dismiss_after(app, index);
        }
        let place = self.layer_place(index)?;
        let text_size = self.tree.env().text_size;
        self.pointer_layer = Some(FIRST + index);
        Some(PointerEvent {
            window: self.id,
            x: event.x + place.x * text_size,
            y: event.y + place.y * text_size,
            ..*event
        })
    }

    /// A press or a touch on the surface of layer `index` dismisses the
    /// popups opened after it, the last first: a dialog opened after it
    /// stays, as only its own `on_cancel` closes it.
    fn dismiss_after<P: Platform>(&mut self, app: &mut Common<P>, index: usize) {
        for later in (index + 1..self.surfaces.layers.len()).rev() {
            let popup = self
                .surfaces
                .get(later)
                .is_some_and(|layer| matches!(layer.kind, SurfaceKind::Popup { .. }));
            if popup {
                self.dismiss(app, later);
            }
        }
    }

    /// The root's child a finger's touch on the platform's window `window`
    /// is hit-tested in, none for the window itself, and where that
    /// window's corner is in the window, in logical pixels. A touch down
    /// on a surface dismisses the popups opened after it, as a press
    /// does. None for a window that is neither the window nor one of its
    /// surfaces, and for one a modal dialog keeps the person from.
    pub(super) fn touched_surface<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        window: WindowId,
        down: bool,
    ) -> Option<(Option<usize>, Point)> {
        // A touch that began before a modal dialog opened keeps its
        // widgets (`touch`); any other touch on what the dialog keeps the
        // person from is refused.
        if self.window_blocked(window) {
            return None;
        }
        if window == self.id {
            return Some((None, Point::default()));
        }
        let index = self.layer_of(window)?;
        if down {
            self.dismiss_after(app, index);
        }
        Some((Some(FIRST + index), self.layer_place(index)?))
    }

    /// Where the layer `index`'s content is in the window, in logical
    /// pixels.
    fn layer_place(&self, index: usize) -> Option<Point> {
        let layer = self.surfaces.get(index)?;
        match layer.kind {
            SurfaceKind::Popup { .. } => layer.place,
            SurfaceKind::Dialog { .. } => Some(Point::default()),
        }
    }

    /// A press in the window itself: the popups that grab are dismissed,
    /// the last opened first, and the press goes no further. Returns
    /// whether it was taken.
    pub(super) fn pressed_outside_surfaces<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let grabbing: Vec<usize> = self
            .surfaces
            .open()
            .filter(|(_, layer)| layer.grabs())
            .map(|(index, _)| index)
            .collect();
        for index in grabbing.iter().rev() {
            self.dismiss(app, *index);
        }
        !grabbing.is_empty()
    }

    /// The platform's window of the modal dialog that the person is to answer
    /// first, if one shows.
    pub(super) fn asking(&self) -> Option<WindowId> {
        self.surfaces.get(self.surfaces.modal()?)?.window
    }

    /// The screen reader's `request` is about to be done. One that opens a
    /// menu or a list of a widget in the window itself dismisses the popups
    /// that grab, as a press there does, and goes on: the menu takes the
    /// keyboard from them, and is about the window and not about them.
    pub(super) fn reader_opens<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        request: &accesskit::ActionRequest,
    ) {
        use accesskit::Action::{Expand, ShowContextMenu};
        let opens = matches!(request.action, Expand | ShowContextMenu);
        let in_window = |path: Vec<usize>| path.first().is_none_or(|root| *root < FIRST);
        if opens && self.tree.path_of(request.target_node).is_some_and(in_window) {
            self.pressed_outside_surfaces(app);
        }
    }

    /// Whether the window has the person answer a modal dialog. One opens
    /// only as the window is laid out, for a frame that may be a refresh
    /// away and that a hidden window does not get: until then the view
    /// tells of it.
    pub(super) fn asks(&self) -> bool {
        self.surfaces.asks()
            || (self.tree.needs_layout() && self.view.as_deref().is_some_and(shows_dialog))
    }

    /// Whether a surface that takes input is open, which an Escape no
    /// widget takes closes.
    pub(super) fn escape_closes_surface(&self) -> bool {
        self.surfaces.takes_input() || self.focused_beside().is_some()
    }

    /// The place of the popover that leaves the keyboard alone and that Tab
    /// took the focus into, which an Escape no widget takes closes.
    fn focused_beside(&self) -> Option<usize> {
        let layer = self.tree.focus()?.first()?.checked_sub(FIRST)?;
        self.surfaces.get(layer).is_some_and(Layer::is_beside).then_some(layer)
    }

    /// The place of the last opened surface that takes input.
    fn last_taking_input(&self) -> Option<usize> {
        self.surfaces.open().rev().find(|(_, layer)| layer.takes_input()).map(|(index, _)| index)
    }

    /// Whether the last opened surface that takes input is a menu.
    pub(super) fn a_menu_takes_input(&self) -> bool {
        self.last_taking_input()
            .and_then(|index| self.surfaces.get(index))
            .is_some_and(Layer::is_menu)
    }

    /// Whether the focused widget is sent Escape before the last opened
    /// surface that takes input closes: when the focus is in that
    /// surface, or stays with the widget that shows it, as a combo box's
    /// does. A surface that has the keyboard while the focus is
    /// elsewhere (a popover with nothing to focus) closes first, so
    /// Escape never reaches a widget the person cannot see is typed to.
    pub(super) fn escape_reaches_focus(&self) -> bool {
        let Some(index) = self.last_taking_input() else { return true };
        let in_layer = self.tree.focus().and_then(<[usize]>::first) == Some(&(FIRST + index));
        in_layer || self.surfaces.get(index).is_some_and(Layer::keeps_focus)
    }

    /// Escape in a popover that leaves the keyboard alone dismisses it, and
    /// over a surface that takes input the last opened. Returns whether one
    /// was open: a dialog with no `on_cancel` takes the Escape and stays.
    pub(super) fn escape_surface<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let Some(index) = self.focused_beside().or_else(|| self.last_taking_input()) else {
            return false;
        };
        self.dismiss(app, index);
        true
    }

    /// Tells the widget of layer `index` to close its surface. A popup
    /// closes at once and stays closed until the widget answers another;
    /// a dialog stays until its widget stops answering, as its
    /// `on_cancel` may keep it open or there may be none.
    fn dismiss<P: Platform>(&mut self, app: &mut Common<P>, index: usize) {
        if self.surfaces.get(index).is_none() {
            return;
        }
        // The surfaces placed against it, or against those, go first.
        for later in (index + 1..self.surfaces.layers.len()).rev() {
            if self.surfaces.placed_within(later, index) {
                self.dismiss(app, later);
            }
        }
        let Some(slot) = self.surfaces.layers.get_mut(index) else { return };
        if let Some(Layer { kind: SurfaceKind::Dialog { .. }, owner, .. }) = slot.as_ref() {
            let owner = owner.clone();
            let dispatched =
                self.tree.deliver(std::slice::from_ref(&owner), &Event::Popup(PopupEvent::Dismiss));
            self.send(app, &dispatched.sent);
            self.lay_out(app);
            return;
        }
        let Some(layer) = slot.take() else { return };
        self.trim_layers();
        let owner = layer.owner.clone();
        let kind = layer.kind;
        self.surfaces.dismissed.push((layer.owner_serial, layer.version));
        self.close_layer(app, index, layer);
        if owner.is_empty() {
            self.close_overlay_surface(app);
        } else if self.dismiss_tip(&owner, kind) {
            self.restack(app);
        } else {
            let popover = self.tree.popover_dismissal(&owner);
            let dispatched =
                self.tree.deliver(std::slice::from_ref(&owner), &Event::Popup(PopupEvent::Dismiss));
            self.send(app, &dispatched.sent);
            if let Some(act) = popover {
                self.send(app, &[(owner, act)]);
            }
            self.restack(app);
        }
        self.lay_out(app);
    }

    /// Hands `act`, which the element at `path` on a control's own popup
    /// sent, to that control (`controls::own`), and sends what the control
    /// has for the app. The popup shows what the control holds after it from
    /// here on: a field on it that was shown its old text for one frame
    /// would move its caret back. What is sent from the window itself, as by
    /// a drop on a control, is for the widget at `path`.
    pub(super) fn tell_shower<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        path: &[usize],
        act: &Act,
    ) {
        let event = Event::Own(OwnCommand::new(Rc::clone(&act.command)));
        let index = path.first().and_then(|root| root.checked_sub(FIRST));
        let Some(index) = index else {
            let dispatched = self.tree.deliver(&[path.to_vec()], &event);
            self.send(app, &dispatched.sent);
            self.carry_out_effects(app);
            return;
        };
        let Some(layer) = self.surfaces.get(index) else { return };
        let (owner, id) = (layer.owner.clone(), layer.id);
        let dispatched = self.tree.deliver(std::slice::from_ref(&owner), &event);
        let shown = self.tree.node(&owner).and_then(|node| node.state.as_ref()?.surface());
        if let Some(Surface { content, version, kind }) = shown
            && let Some(layer) = self.surfaces.get_mut(index).filter(|layer| layer.id == id)
            && layer.version != version
        {
            (layer.content, layer.version, layer.kind) = (content, version, kind);
            self.restack(app);
        }
        self.send(app, &dispatched.sent);
        self.carry_out_effects(app);
    }

    /// The surfaces the host shows itself: the palette's or the emoji
    /// picker's, then the tip or the details of an element.
    fn host_declared(&mut self) -> Vec<Declared> {
        let mut found = Vec::new();
        if let Some(overlay) = &self.surfaces.overlay {
            found.push(Declared {
                owner: Vec::new(),
                serial: 0,
                anchor: overlay.anchor,
                surface: Surface {
                    content: Rc::clone(&overlay.content),
                    version: self.surfaces.overlay_version,
                    kind: overlay.kind,
                },
            });
        }
        found.extend(self.tip_declared());
        found
    }

    /// The root's child of the open surface the widget at `path` is in, a
    /// dialog's or a popup's; none for one in the window.
    pub(super) fn surface_of(&self, path: Option<&[usize]>) -> Option<usize> {
        let root = *path?.first()?;
        self.surfaces.get(root.checked_sub(FIRST)?)?;
        Some(root)
    }

    /// The rectangle the surface of the root's child `root` shows of the
    /// window's tree, in its logical pixels, once it has a size.
    pub(super) fn surface_area(&self, root: usize) -> Option<Rect> {
        let index = root.checked_sub(FIRST)?;
        let size = self.surfaces.get(index)?.size?;
        let text_size = self.tree.env().text_size;
        let logical = |points: u32| f64::from(points) / text_size;
        Some(Rect::new(
            self.layer_place(index)?,
            Size::new(logical(size.width), logical(size.height)),
        ))
    }

    /// The root's child that holds the overlay's surface, if it is open.
    pub(super) fn overlay_layer(&self) -> Option<usize> {
        let (at, _) = self.surfaces.open().find(|(_, layer)| layer.owner.is_empty())?;
        Some(FIRST + at)
    }

    /// The paths of the widgets at `at` in the overlay's surface, as paths
    /// under the overlay's sheet: its first element is `palette::OVERLAY`
    /// where the surface's own child is.
    pub(super) fn overlay_hits(&self, at: Point) -> Vec<Vec<usize>> {
        let Some(layer) = self.overlay_layer() else { return Vec::new() };
        self.tree
            .hit_layer(layer, at)
            .into_iter()
            .filter(|path| path.starts_with(&[layer, 0]))
            .map(|path| {
                std::iter::once(super::palette::OVERLAY).chain(path[2..].iter().copied()).collect()
            })
            .collect()
    }

    /// Whether the pointer event being handled is over the overlay's
    /// surface.
    pub(super) fn pointer_in_overlay(&self) -> bool {
        self.pointer_layer.is_some() && self.pointer_layer == self.overlay_layer()
    }

    /// The root's child that holds the surface the widget at `owner`
    /// shows, a popup that grabs or one that does not: a hover card and
    /// its details have one owner.
    pub(super) fn surface_layer_of(&self, owner: &[usize], grabs: bool) -> Option<usize> {
        let (at, _) = self.surfaces.open().find(|(_, layer)| {
            layer.owner == owner
                && matches!(layer.kind, SurfaceKind::Popup { grab, .. } if grab == grabs)
        })?;
        Some(FIRST + at)
    }

    /// Whether the pointer event being handled is over the list a combo
    /// box shows, which is its layer.
    pub(super) fn pointer_list(&self) -> Option<(usize, Vec<usize>)> {
        let layer = self.pointer_layer?;
        Some((layer, self.list_owner(layer)?))
    }

    /// The widget whose list is the layer at `layer`, when that layer is
    /// one.
    pub(super) fn list_owner(&self, layer: usize) -> Option<Vec<usize>> {
        let shown = self.surfaces.get(layer.checked_sub(FIRST)?)?;
        shown.keeps_focus().then(|| shown.owner.clone())
    }

    /// Gives the focus back where a closed surface took it from, once the
    /// window is laid out without it.
    pub(super) fn give_focus_back(&mut self) {
        if self.tree.needs_layout() {
            return;
        }
        let Some(restore) = self.focus_back.take() else { return };
        match restore {
            Some(before) => self.tree.return_focus(&before),
            None => self.tree.set_focus(None),
        };
    }

    /// The pointer's hits at `at` in the window's logical pixels: in the
    /// surface it is over, or in the window without its surfaces. While a
    /// game's view holds the pointer, it is over that view wherever it was.
    pub(super) fn hit_at(&self, at: Point) -> Vec<Vec<usize>> {
        if let Some(view) = self.pointer_lock.holder() {
            return self.tree.chain_of_serial(view);
        }
        match self.pointer_layer {
            Some(layer) => self.tree.hit_layer(layer, at),
            None => self.tree.hit(at),
        }
    }

    /// The pointer's hits at `at` for a turn of the wheel there.
    pub(super) fn hit_to_scroll(&self, at: Point) -> Vec<Vec<usize>> {
        self.tree.hit_to_scroll(self.pointer_layer, at)
    }

    /// The path of the deepest element at `at` of the platform's window
    /// `window`, in its points: of the window's own, or of a surface's.
    pub(super) fn path_under(&self, window: WindowId, at: Point) -> Option<Vec<usize>> {
        let text_size = self.tree.env().text_size;
        let at = Point::new(at.x / text_size, at.y / text_size);
        let under = match self.layer_of(window) {
            Some(index) => {
                let place = self.layer_place(index)?;
                self.tree.hit_layer(FIRST + index, Point::new(at.x + place.x, at.y + place.y))
            }
            None => self.tree.hit(at),
        };
        under.into_iter().next()
    }

    /// For the path of an element in a surface: the path of the element that
    /// shows the surface, the surface's content, and the path in that.
    pub(super) fn surface_around<'a>(
        &self,
        path: &'a [usize],
    ) -> Option<(&[usize], &Node, &'a [usize])> {
        let (first, inside) = path.split_first()?;
        let layer = self.surfaces.get(first.checked_sub(FIRST)?)?;
        // The content is its layer's only child.
        Some((&layer.owner, &layer.content, inside.get(1..).unwrap_or_default()))
    }

    /// Whether an open menu holds the pointer: a press outside it only
    /// closes it. The titles of a menu bar open its menus in turn, so a
    /// bar's menu does not.
    pub(super) fn under_menu(&self) -> bool {
        let owner = self.surfaces.menu_owner();
        owner.is_some_and(|owner| self.tree.menu_bar_path().as_deref() != Some(owner))
    }

    /// The widgets the pointer lights and rests on at `at`. None under an
    /// open menu, away from the menu itself: what it lit as the menu
    /// opened stays lit, and hears of no move.
    pub(super) fn lit_at(&self, at: Point) -> Option<Vec<Vec<usize>>> {
        let on_menu = self.pointer_layer.is_some_and(|layer| self.on_menu(layer));
        (on_menu || !self.under_menu()).then(|| self.hit_at(at))
    }

    /// Whether the root's child `root` is an open menu.
    pub(super) fn on_menu(&self, root: usize) -> bool {
        let layer = root.checked_sub(FIRST).and_then(|index| self.surfaces.get(index));
        layer.is_some_and(Layer::is_menu)
    }

    /// Whether the surface that is the root's child `root` is open.
    pub(super) fn shows_layer(&self, root: usize) -> bool {
        root.checked_sub(FIRST).and_then(|index| self.surfaces.get(index)).is_some()
    }

    /// The platform's window the pointer event being handled is over: a
    /// surface's, or the window's own.
    pub(super) fn pointer_window(&self) -> WindowId {
        self.pointer_layer
            .and_then(|layer| self.surfaces.get(layer.checked_sub(FIRST)?)?.window)
            .unwrap_or(self.id)
    }

    /// The platform's window the focus is in, a surface's or the window's
    /// own, and where its corner is in the window, in logical pixels.
    pub(super) fn focus_surface(&self) -> (WindowId, Point) {
        let index = self.tree.focus().and_then(|path| path.first()?.checked_sub(FIRST));
        index
            .and_then(|index| {
                let window = self.surfaces.get(index)?.window?;
                Some((window, self.layer_place(index)?))
            })
            .unwrap_or((self.id, Point::default()))
    }

    /// The platform's window the focus is in, a surface's or the window's
    /// own, and the rectangle that window shows of the window's tree, in
    /// its logical pixels: a surface's place and size.
    pub(super) fn focus_area(&self) -> (WindowId, Rect) {
        let (window, corner) = self.focus_surface();
        if window == self.id {
            return (window, self.tree.area());
        }
        let text_size = self.tree.env().text_size;
        let size = self.layer_of(window).and_then(|index| self.surfaces.get(index)?.size);
        let logical = |points: u32| f64::from(points) / text_size;
        let size = size.map_or_else(Size::default, |size| {
            Size::new(logical(size.width), logical(size.height))
        });
        (window, Rect::new(corner, size))
    }

    /// Whether `window` is the window's own or one of its open surfaces.
    pub(super) fn shows_window(&self, window: WindowId) -> bool {
        window == self.id || self.layer_of(window).is_some()
    }

    /// Has the window's own tree for the screen reader leave out the
    /// dialogs, which are read as windows of their own with their popups,
    /// and the popups not placed yet, which are nowhere yet; and has each
    /// element whose tooltip shows be described by it. A popup that is
    /// placed is read in the tree of the window or the dialog it opened
    /// from, at its place against it, as `dukovo_accessibility_v1`
    /// describes a toplevel with its popups.
    pub(super) fn read_layers(&mut self) {
        let mut apart = Vec::new();
        let mut tips = Vec::new();
        for (index, layer) in self.surfaces.open() {
            let placed = layer.window.is_some() && self.layer_place(index).is_some();
            let is_dialog = matches!(layer.kind, SurfaceKind::Dialog { .. });
            if is_dialog || !placed || self.surfaces.dialog_of(index).is_some() {
                apart.push(FIRST + index);
            }
            if placed && !is_dialog && !layer.takes_input() && !layer.owner.is_empty() {
                tips.push((layer.owner.clone(), FIRST + index));
            }
        }
        self.tree.set_layers_read(apart, tips);
    }

    /// Hands the screen reader of each dialog's window what changed of
    /// the dialog's tree, while one listens to it: a dialog is read as a
    /// window of its own, in its own points.
    pub(super) fn describe_dialogs<P: Platform>(&mut self, app: &mut Common<P>) {
        for index in 0..self.surfaces.layers.len() {
            let Some(layer) = self.surfaces.get(index) else { continue };
            let (Some(window), SurfaceKind::Dialog { modal, .. }) = (layer.window, layer.kind)
            else {
                continue;
            };
            if !layer.reader {
                continue;
            }
            let popups = self.popups_of(index);
            let shown = (self.title.as_str(), modal);
            let Some(update) = self.tree.dialog_access(window, FIRST + index, &popups, shown)
            else {
                continue;
            };
            if let Err(error) = app.platform.access(window, update) {
                log::info(format_args!("the screen reader could not be told of a dialog: {error}"));
            }
        }
    }

    /// The root's children that hold the popups open from the dialog
    /// `index`, which are read with it.
    pub(super) fn popups_of(&self, index: usize) -> Vec<usize> {
        let from_it = |(at, popup): &(usize, &Layer)| {
            popup.window.is_some()
                && self.layer_place(*at).is_some()
                && !matches!(popup.kind, SurfaceKind::Dialog { .. })
                && self.surfaces.dialog_of(*at) == Some(index)
        };
        self.surfaces.open().filter(from_it).map(|(at, _)| FIRST + at).collect()
    }

    /// Closes every surface, the last opened first, as the window closes.
    pub(super) fn close_surfaces<P: Platform>(&mut self, app: &mut Common<P>) {
        while let Some(layer) = self.surfaces.layers.pop() {
            if let Some(layer) = layer {
                let index = self.surfaces.layers.len();
                self.close_layer(app, index, layer);
            }
        }
        self.focus_back = None;
    }

    /// Closes the popups, the last opened first, as the window server
    /// dismisses them, once the connection they were on ended; and has no
    /// reader listen to the dialogs, which stay. The keyboard is in none
    /// of them.
    pub(super) fn dismiss_popups<P: Platform>(&mut self, app: &mut Common<P>) {
        self.surfaces.keyboard = None;
        self.surfaces.keyboard_leaving = false;
        self.keyboard_left(app);
        for index in (0..self.surfaces.layers.len()).rev() {
            let Some(layer) = self.surfaces.get_mut(index) else { continue };
            if matches!(layer.kind, SurfaceKind::Popup { .. }) {
                self.dismiss(app, index);
                continue;
            }
            layer.reader = false;
            if let Some(window) = layer.window {
                self.tree.forget_dialog(window);
            }
        }
    }

    /// Has each surface opened on the window, which was itself opened on a
    /// new connection: the dialogs stay as they are, and what else opened
    /// meanwhile opens now.
    pub(super) fn surfaces_again<P: Platform>(&mut self, app: &mut Common<P>) {
        self.surfaces.timing = None;
        for layer in self.surfaces.layers.iter_mut().flatten() {
            layer.closed();
        }
        self.open_surfaces(app);
    }

    /// Whether a surface waits for a frame.
    pub(super) fn surfaces_due(&self) -> bool {
        self.surfaces
            .open()
            .any(|(_, layer)| layer.window.is_some() && layer.due && layer.size.is_some())
    }

    /// Paints each open surface whose content changed, or that waits for
    /// a frame, and hands it to the render thread as its window's frame,
    /// built from `start` to `end`, with what `damaged` says changed of
    /// it: a surface draws only that, as the window does, and one in which
    /// nothing changed is neither painted nor drawn.
    pub(super) fn draw_surfaces<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        (start, end): (u64, u64),
        damaged: &Damaged,
    ) {
        for index in 0..self.surfaces.layers.len() {
            let Some(layer) = self.surfaces.get(index) else { continue };
            let (Some(window), Some(size)) = (layer.window, layer.size) else { continue };
            if !(layer.whole || layer.due || damaged.surface(FIRST + index)) {
                continue;
            }
            if (layer.whole || damaged.anew())
                && let Some(layer) = self.surfaces.get_mut(index)
            {
                layer.drawn = None;
            }
            let drawn = self.draw_surface(app, index, (window, size), (start, end));
            if let Some(layer) = self.surfaces.get_mut(index) {
                layer.whole = !drawn;
            }
        }
    }

    /// Hands the render thread a frame of layer `index`, whose surface is
    /// `window` of `size`, that draws what looks different from its last
    /// frame. Returns whether it could: a popup not yet placed is not drawn.
    fn draw_surface<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        index: usize,
        (window, size): (WindowId, Points),
        built: (u64, u64),
    ) -> bool {
        if self.layer_place(index).is_none() {
            return false;
        }
        let content = [FIRST + index, 0];
        let Some((place, around)) = self.with_room(index) else { return false };
        let pixels = around.of(size).pixels(self.scale);
        let side = |pixels: u32| u16::try_from(pixels).ok().filter(|side| *side > 0);
        let (Some(width), Some(height)) = (side(pixels.width), side(pixels.height)) else {
            return false;
        };
        let Some(scene) = self.tree.paint_surface(&content, place) else { return false };
        let Some(layer) = self.surfaces.get_mut(index) else { return false };
        let scene = Arc::new(scene);
        let drawn = Drawn { size: (width, height), scene: Arc::clone(&scene) };
        let damage = drawn.changes_from(layer.drawn.as_ref());
        layer.drawn = Some(drawn);
        let mut frame = Frame::new((width, height), self.scale, built);
        frame.base = Some((scene, damage));
        frame.configure = layer.configure.take();
        frame.configured = layer.resized_at.take();
        layer.serial += 1;
        frame.serial = layer.serial;
        layer.due = false;
        #[cfg(feature = "testing")]
        self.handing(window, &frame);
        app.render.put(window, frame);
        true
    }

    /// Where the content of layer `index` is in the window, in logical
    /// pixels, with the room its shadow falls in, and that room in points: as
    /// its popup was last placed, or none for a dialog, whose frame the window
    /// server draws.
    fn with_room(&self, index: usize) -> Option<(Rect, Around)> {
        let place = self.tree.place_of(&[FIRST + index, 0])?;
        let asked = self.surfaces.get(index)?.asked;
        let around = asked.map_or_default(|asked| asked.around);
        let logical = |points: u32| f64::from(points) / self.tree.env().text_size;
        let (left, top) = (logical(around.left), logical(around.top));
        let corner = Point::new(place.left() - left, place.top() - top);
        let width = left + place.width() + logical(around.right);
        let height = top + place.height() + logical(around.bottom);
        Some((Rect::new(corner, Size::new(width, height)), around))
    }

    /// The scenes of the open surfaces, each with where it is in the
    /// window in logical pixels, the room for its shadow included, a dialog
    /// at the window's own corner.
    #[cfg(feature = "testing")]
    pub(crate) fn surface_scenes(&self) -> Vec<(dukui_render::scene::Scene, Rect)> {
        self.surfaces
            .open()
            .filter_map(|(index, layer)| {
                let (place, _) = self.with_room(index)?;
                layer.window?;
                Some((self.tree.paint_surface(&[FIRST + index, 0], place)?, place))
            })
            .collect()
    }

    /// The scenes of the open surfaces where the screen has them, for
    /// `TestApp`'s pictures: as [`WindowHost::surface_scenes`], each moved by
    /// what [`WindowHost::hangs`] says.
    #[cfg(feature = "testing")]
    pub(crate) fn hung_scenes(&self) -> Vec<(dukui_render::scene::Scene, Rect)> {
        let open = self.surfaces.open().map(|(index, _)| index);
        open.filter_map(|index| {
            let root = [FIRST + index, 0];
            let (place, _) = self.with_room(index)?;
            self.surfaces.get(index)?.window?;
            let hung = Rect::new(place.origin + self.hangs(&root), place.size);
            Some((self.tree.paint_surface(&root, place)?, hung))
        })
        .collect()
    }

    /// How far from the window's corner windowd puts the dialog that the
    /// element at `path` is in, or that opened the popup it is in: one that
    /// is modal hangs from the middle of its window's upper edge, and
    /// another is over its window's middle. Nothing for the window itself.
    #[cfg(feature = "testing")]
    pub(crate) fn hangs(&self, path: &[usize]) -> Vector {
        let index = path.first().and_then(|first| first.checked_sub(FIRST));
        let Some((index, layer)) = index.and_then(|index| Some((index, self.surfaces.get(index)?)))
        else {
            return Vector::default();
        };
        let around = layer.parent.map(|parent| [FIRST + parent, 0]);
        let from = around.map_or_default(|around| self.hangs(&around));
        let SurfaceKind::Dialog { modal, .. } = layer.kind else { return from };
        let text_size = self.tree.env().text_size;
        let window = Size::new(f64::from(self.size.width), f64::from(self.size.height));
        let size = |path: &[usize]| self.tree.place_of(path).map(|place| place.size);
        let over = around.and_then(|around| size(&around));
        let over = over.unwrap_or(Size::new(window.width / text_size, window.height / text_size));
        let Some(own) = size(&[FIRST + index, 0]) else { return from };
        // windowd halves whole points.
        let half = |points: f64| (points * text_size / 2.0).trunc() / text_size;
        let down = if modal { 0.0 } else { half(over.height - own.height) };
        from + Vector::new(half(over.width - own.width), down)
    }

    /// The size the surface `window` was last configured to, in points,
    /// for `TestApp`.
    #[cfg(feature = "testing")]
    pub(crate) fn surface_size(&self, window: WindowId) -> Option<Points> {
        self.surfaces.get(self.layer_of(window)?)?.size
    }

    /// The platform's windows of the open surfaces, in the order they
    /// opened, for `TestApp`.
    #[cfg(feature = "testing")]
    pub(crate) fn surface_windows(&self) -> Vec<WindowId> {
        self.surfaces.open().filter_map(|(_, layer)| layer.window).collect()
    }

    /// Whether `(x, y)`, in the window's points, is in the window.
    #[cfg(feature = "testing")]
    pub(crate) fn holds(&self, (x, y): (f64, f64)) -> bool {
        let size = self.size;
        (0.0..f64::from(size.width)).contains(&x) && (0.0..f64::from(size.height)).contains(&y)
    }

    /// The surface that takes the pointer at `(x, y)` in the window's
    /// points, the last opened first, with its corner in those points:
    /// where windowd would send the pointer there, through a tooltip.
    #[cfg(feature = "testing")]
    pub(crate) fn surface_at(&self, (x, y): (f64, f64)) -> Option<(WindowId, (f64, f64))> {
        let text_size = self.tree.env().text_size;
        self.surfaces.open().rev().find_map(|(index, layer)| {
            let (window, size) = (layer.window?, layer.size?);
            let place = self.layer_place(index).filter(|_| layer.takes_pointer())?;
            let (left, top) = (place.x * text_size, place.y * text_size);
            let across = (left..left + f64::from(size.width)).contains(&x);
            let down = (top..top + f64::from(size.height)).contains(&y);
            (across && down).then_some((window, (left, top)))
        })
    }
}

/// `size` in logical pixels as points at `text_size`, a part of a point
/// rounded up so the content fits.
fn points_of(size: Size, text_size: f64) -> Points {
    let side = |logical: f64| {
        let points = (logical * text_size).ceil();
        if points >= f64::from(u32::MAX) { u32::MAX } else { points.max(1.0) as u32 }
    };
    Points { width: side(size.width), height: side(size.height) }
}

/// `rect` in logical pixels as an area of points at `text_size`.
pub(super) fn area_of(rect: Rect, text_size: f64) -> Area {
    Area {
        x: rounded(rect.origin.x * text_size),
        y: rounded(rect.origin.y * text_size),
        width: points_of(rect.size, text_size).width,
        height: points_of(rect.size, text_size).height,
    }
}

/// The side of its anchor that `rect`, where the window server placed a
/// popup asked for as `asked`, is on, both in the parent's points: the
/// side asked for or the one opposite, which a flip gives. None where the
/// popup lies over its anchor, slid there, and has no side.
fn side_of(rect: Area, asked: &Placement) -> Option<Edge> {
    let anchor = asked.anchor;
    let (top, left) = (i64::from(rect.y), i64::from(rect.x));
    let (bottom, right) = (top + i64::from(rect.height), left + i64::from(rect.width));
    let below = top >= i64::from(anchor.y) + i64::from(anchor.height);
    let above = bottom <= i64::from(anchor.y);
    let after = left >= i64::from(anchor.x) + i64::from(anchor.width);
    let before = right <= i64::from(anchor.x);
    match asked.anchor_edge {
        Edge::Top | Edge::Bottom => {
            if below {
                Some(Edge::Bottom)
            } else if above {
                Some(Edge::Top)
            } else {
                None
            }
        }
        Edge::Left | Edge::Right => {
            if after {
                Some(Edge::Right)
            } else if before {
                Some(Edge::Left)
            } else {
                None
            }
        }
        // A popup placed from a corner or the middle has no one side.
        _ => None,
    }
}

/// How far along the `side` of `rect`, a popup asked for as `asked`, the
/// middle of its anchor is, in points: from the popup's left edge above or
/// below the anchor, and from its top edge beside it.
fn aim_of(rect: Area, asked: &Placement, side: Edge) -> f64 {
    let anchor = asked.anchor;
    let (from, length, popup) = match side {
        Edge::Left | Edge::Right => (anchor.y, anchor.height, rect.y),
        _ => (anchor.x, anchor.width, rect.x),
    };
    f64::from(from) + f64::from(length) / 2.0 - f64::from(popup)
}

/// A coordinate in points, to the nearest.
fn rounded(points: f64) -> i32 {
    points.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// A surface layer: the whole window, with its one child, the content,
/// at `place` in the window and `size`, or laid out in the room its kind
/// has to learn its size while it has none.
#[derive(Clone)]
struct LayerKind {
    place: Option<Point>,
    size: Option<Size>,
    measured: Rc<Cell<Option<Size>>>,
    /// Whether it is a dialog's, which is measured within its window.
    dialog: bool,
    /// The screen's size in points, or what a dialog or a menu has of it
    /// beside the taskbar, which no surface is larger than,
    /// where the platform knows it.
    screen: Option<Points>,
    /// Whose view the widget that shows the surface is in.
    holders: Holders,
}

impl PartialEq for LayerKind {
    fn eq(&self, other: &LayerKind) -> bool {
        self.place == other.place
            && self.size == other.size
            && self.dialog == other.dialog
            && self.screen == other.screen
            && Rc::ptr_eq(&self.measured, &other.measured)
    }
}

impl ElementKind for LayerKind {
    fn name(&self) -> &'static str {
        "surface"
    }

    fn holders(&self) -> Option<&Holders> {
        Some(&self.holders)
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(LayerWidget { layer: self.clone() })
    }
}

struct LayerWidget {
    layer: LayerKind,
}

impl AnyWidget for LayerWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(layer) = element.downcast_ref::<LayerKind>() else { return };
        if *layer != self.layer {
            self.layer = layer.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        // A panel that is as high as its view is measured without a height,
        // to which what opens over it adds nothing.
        let height = if room.max.height.is_finite() { room.max.height } else { 0.0 };
        let window = room.fit(Size::new(room.max.width, height));
        if cx.len() == 0 {
            return window;
        }
        // The surface's place is in the window's own coordinates, so the
        // content is placed in them too, whichever way the window reads.
        cx.keep_places();
        let text_size = cx.env().text_size;
        let screen = self.layer.screen.map_or(Size::new(MOST, MOST), |screen| {
            let logical = |points: u32| (f64::from(points) / text_size).min(MOST);
            Size::new(logical(screen.width), logical(screen.height))
        });
        let reach = if self.layer.dialog {
            // An attached dialog shows over its window, under the title
            // bar, so it is no wider than the window less the margin a
            // window's content keeps from its sides: text in it wraps
            // there, and a dialog's own width shrinks to fit. It is as
            // tall as its content asks, which windowd keeps on the
            // screen, and scrolls what is above its buttons only where the
            // screen is lower.
            let margins = 2.0 * cx.space(Space::Margin);
            Size::new((window.width - margins).max(0.0), screen.height)
        } else {
            screen
        };
        let wanted = cx.measure(0, Constraints::loose(reach));
        self.layer.measured.set(Some(wanted));
        let size = match self.layer.size {
            Some(size) => cx.measure(0, Constraints { min: size, max: size }),
            None => wanted,
        };
        cx.place(0, self.layer.place.unwrap_or_default(), size);
        window
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {
        // The content is drawn on its surface, not in the window.
    }

    fn apart(&self) -> bool {
        true
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

#[cfg(test)]
mod aim_tests {
    use super::*;

    fn asked(anchor_edge: Edge) -> Placement {
        Placement {
            anchor: Area { x: 4, y: 10, width: 40, height: 20 },
            size: Points { width: 360, height: 200 },
            anchor_edge,
            gravity: anchor_edge,
            offset: (0, 0),
            flip: true,
            slide: true,
            around: Around::default(),
        }
    }

    #[test]
    fn a_popup_that_slid_is_aimed_at_the_middle_of_its_anchor_and_not_at_its_own() {
        // Below the anchor and slid right, to stay on the screen.
        let below = Area { x: 0, y: 30, width: 360, height: 200 };
        assert_eq!(aim_of(below, &asked(Edge::Bottom), Edge::Bottom), 24.0);
        let beside = Area { x: 44, y: 0, width: 360, height: 200 };
        assert_eq!(aim_of(beside, &asked(Edge::Right), Edge::Right), 20.0);
    }
}
