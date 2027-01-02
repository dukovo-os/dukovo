// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Filling the window's deferred nodes (sections 11.7 and 11.9 of the
//! design, `deferred.rs`).
//!
//! Before the window tree shows a view from the runtime, the host finds
//! each deferred node in it and builds its child with the component whose
//! view holds it, as its lists' rows are described: for the room the node
//! had at the last layout, or the window's size on its first view. The
//! lists in what it built are filled after it, and the deferred nodes in
//! the rows those lists add are built in turn. After each layout that
//! ran, a node whose source says its room now needs another build, or
//! that was built for another idiom than the window's, is built again,
//! shown and laid out before the frame is drawn, at most [`REBUILDS`]
//! times a layout; a source that asks for more is a bug the log names by
//! its component and the class it was built for, and the next layout
//! builds it again.

use std::rc::Rc;

use dukui_platform::Platform;
use dukui_render::geometry::Size;

use crate::deferred::{Ask, DeferredKind, DeferredWidget, SizeClass, kind_of};
use crate::element::{Kind, Node};
use crate::holders::component_in;
use crate::ids::InstanceId;
use crate::inspector::Switches;
use crate::log;
use crate::system::WindowTraits;

use super::{Common, WindowHost};

/// How many times one layout builds its deferred views again, as it fills
/// its lists again at most `lists::REFILLS` times.
pub(crate) const REBUILDS: usize = super::lists::REFILLS;

impl WindowHost {
    /// `node`, at `path` of the window's stack, with its deferred nodes
    /// built and its lists filled, as [`WindowHost::fill_rows`] fills them.
    pub(super) fn fill_all<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        node: &Rc<Node>,
        path: &mut Vec<usize>,
        fresh: bool,
    ) -> Rc<Node> {
        let root = self.root;
        let built = self.fill_deferred_at(app, node, path, root, false);
        let filled = self.fill(app, &built, path, root, fresh);
        self.fill_deferred_at(app, &filled, path, root, false)
    }

    /// `view` with each deferred node that has no child yet built, as a
    /// view from the runtime has them, and with each built one whose room
    /// needs another build built again when `relaid`, after a layout.
    pub(super) fn fill_deferred<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        relaid: bool,
    ) -> Rc<Node> {
        let root = self.root;
        self.fill_deferred_at(app, view, &mut Vec::new(), root, relaid)
    }

    /// `view` with each list in it filled, as `fill_lists` fills it, and
    /// the deferred nodes in the rows the lists added built, as a
    /// `responsive` row's or a `pages` in a table's cell.
    pub(super) fn fill_rows<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        fresh: bool,
    ) -> Rc<Node> {
        let filled = self.fill_lists(app, view, fresh);
        self.fill_deferred(app, &filled, false)
    }

    fn fill_deferred_at<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        node: &Rc<Node>,
        path: &mut Vec<usize>,
        owner: InstanceId,
        relaid: bool,
    ) -> Rc<Node> {
        let holder = component_in(node, owner);
        // As for lists: nothing builds the view of a component that ended.
        if holder != owner && !app.runtime.has_instance(holder) {
            return Rc::clone(node);
        }
        let owner = holder;
        let node = match kind_of(node) {
            Some(kind) => self.build_deferred(app, node, kind, path, owner, relaid),
            None => Rc::clone(node),
        };
        let children: Vec<Rc<Node>> = node
            .children
            .iter()
            .enumerate()
            .map(|(index, child)| {
                path.push(index);
                let filled = self.fill_deferred_at(app, child, path, owner, relaid);
                path.pop();
                filled
            })
            .collect();
        if children.iter().zip(&node.children).all(|(new, old)| Rc::ptr_eq(new, old)) {
            return node;
        }
        Rc::new(Node { children, ..Node::clone(&node) })
    }

    /// The deferred node `node`, at `path`, with its child built if it
    /// has none or, when `relaid`, if its source wants another build for
    /// the room the last layout gave it.
    fn build_deferred<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        node: &Rc<Node>,
        kind: &DeferredKind,
        path: &[usize],
        owner: InstanceId,
        relaid: bool,
    ) -> Rc<Node> {
        let room = self.tree.widget_at::<DeferredWidget>(path).and_then(DeferredWidget::room);
        let wanted = match (&kind.built, room) {
            (None, _) => true,
            (Some(built), Some(now)) => relaid && self.wants_build(kind, built, now),
            (Some(_), None) => false,
        };
        if !wanted {
            return Rc::clone(node);
        }
        let window = self.logical_size();
        let ask = Ask {
            room,
            window,
            class: SizeClass::of(room.unwrap_or(window).width),
            scale: self.tree.env().device_scale(),
            idiom: crate::system::window_idiom(),
            serial: room.and_then(|_| self.tree.serial_at(path)),
        };
        let source = Rc::clone(&kind.source);
        let child =
            app.runtime.with_component(owner, |component| source.build(component, &ask)).flatten();
        let Some(child) = child else {
            log::bug(format_args!(
                "a deferred view of {} is in the view of another component, which cannot build it",
                kind.source.owner_type()
            ));
            return Rc::clone(node);
        };
        if let Some(part) = lost_part(&child, &|id| app.runtime.has_instance(id)) {
            log::bug(format_args!(
                "a part of type {part} stands in what a deferred view of {} built, and shows \
                 nothing there; show it with `part!` in a component's own view",
                source.owner_type()
            ));
        }
        let filled = DeferredKind { source, built: Some(ask) };
        Rc::new(Node {
            kind: Kind::Widget(Rc::new(filled)),
            children: vec![child],
            ..Node::clone(node)
        })
    }

    /// Builds again each deferred node whose room the layout changed so
    /// its source wants another build, or whose idiom or scale changed, and shows
    /// and lays out what they built at `size`, before the frame is drawn.
    /// Returns whether the window was laid out again.
    pub(super) fn rebuild_deferred<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        size: Size,
    ) -> bool {
        let mut relaid = false;
        for _ in 0..REBUILDS {
            if self.restless_deferred(app).is_none() {
                return relaid;
            }
            let Some(view) = self.view.clone() else { return relaid };
            let rebuilt = self.fill_deferred(app, &view, true);
            // A list in what was built may stand where another list stood,
            // so every list reads its items again.
            let filled = self.fill_rows(app, &rebuilt, true);
            self.show_whole(app, filled);
            // The focus follows its widget to the place the new build gave
            // it, and access keys go to the buttons it shows.
            self.focus_due.get_or_insert(false);
            self.keys.access_due = true;
            relaid |= self.tree.layout(size);
        }
        if let Some((owner, class)) = self.restless_deferred(app) {
            log::bug(format_args!(
                "a deferred view of {owner}, last built for a {class:?} room, asked to be built \
                 again after {REBUILDS} builds in one layout; its source's `rebuild` should \
                 settle on the room it was built for"
            ));
        }
        relaid
    }

    /// The type of the component whose view holds the first deferred node
    /// of the view shown that wants another build, and the class it was
    /// built for, as the bug line names them: the component's, as a split's
    /// compact pane is built by none of the app's own methods.
    fn restless_deferred<P: Platform>(&self, app: &Common<P>) -> Option<(&'static str, SizeClass)> {
        fn find(
            host: &WindowHost,
            runtime: &crate::runtime::Runtime,
            node: &Node,
            path: &mut Vec<usize>,
            owner: InstanceId,
        ) -> Option<(&'static str, SizeClass)> {
            let owner = component_in(node, owner);
            if let Some(kind) = kind_of(node)
                && let Some(built) = &kind.built
                && let Some(now) =
                    host.tree.widget_at::<DeferredWidget>(path).and_then(DeferredWidget::room)
                && host.wants_build(kind, built, now)
            {
                return Some((runtime.component_type(owner), built.class));
            }
            node.children.iter().enumerate().find_map(|(index, child)| {
                path.push(index);
                let found = find(host, runtime, child, path, owner);
                path.pop();
                found
            })
        }
        find(self, &app.runtime, self.view.as_deref()?, &mut Vec::new(), self.root)
    }

    /// Whether a deferred node built for `built` wants another build in a room
    /// of `now`: its source says so, or the window's idiom or its scale
    /// changed.
    fn wants_build(&self, kind: &DeferredKind, built: &Ask, now: Size) -> bool {
        built.idiom != crate::system::window_idiom()
            || built.scale != self.tree.env().device_scale()
            || kind.source.rebuild(built, now)
    }

    /// Tells the views of this thread the window's size class, the idiom and
    /// whether it is full screen, and has every view built again when one of
    /// them changed, as a view that read `system::size_class()`,
    /// `system::idiom()` or `system::is_full_screen()` needs.
    pub(super) fn sync_window_traits<P: Platform>(&mut self, app: &mut Common<P>) {
        let switched = self.switched(app);
        let class = switched.and_then(Switches::class);
        let class = class.unwrap_or_else(|| SizeClass::of(self.logical_size().width));
        let idiom = switched.and_then(Switches::idiom);
        let idiom = idiom.unwrap_or_else(crate::system::chosen_idiom);
        let points = super::windows::covered_at_foot(self.covered, self.size.height);
        let covered = (f64::from(points) / self.tree.env().text_size).round() as u32;
        self.traits = WindowTraits { class, idiom, full_screen: self.full_screen, covered };
        self.enter();
        app.runtime.set_window_traits(self.root, self.traits);
    }

    /// The window's size in logical pixels, which the window's first
    /// layout gives its content.
    pub(super) fn logical_size(&self) -> Size {
        let text_size = self.tree.env().text_size;
        let logical = |points: u32| f64::from(points) / text_size;
        Size::new(logical(self.size.width), logical(self.size.height))
    }
}

/// The type of the first part in `node`, which a deferred view built, that
/// `is_known` does not know: the runtime gives a part its view as it reads
/// the view that shows it, which is before a deferred view is built.
fn lost_part(node: &Node, is_known: &dyn Fn(InstanceId) -> bool) -> Option<&'static str> {
    match &node.kind {
        Kind::Part(part) if !is_known(part.id) => Some(part.type_name),
        _ => node.children.iter().find_map(|child| lost_part(child, is_known)),
    }
}
