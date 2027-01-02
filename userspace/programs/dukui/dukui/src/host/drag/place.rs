// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a drag would drop (section 16.4 of the design): the place under
//! the pointer, asked again at each move, what a drop does there, and what
//! the window shows of it, the highlight, the pointer's shape and the
//! caption under what is dragged.
//!
//! The rows of a collection with `.reorder` have a second kind of place:
//! between the rows of their own list, where a drop moves them and serves
//! no data. The list is asked for those itself, after the app was asked
//! whether it takes the rows onto the one under the pointer, as a folder
//! does.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::{Modifiers, Platform};

use crate::drag::{DataKind, Dragging, DropOffer, DropOperation, OwnDrop, PlaceAny};
use crate::element::Node;
use crate::key::ElementKey;
use crate::layout::{Point, Rect};
use crate::window_tree::Caption;
use crate::{Text, log};

use super::super::keys::owner_at;
use super::super::{Common, WindowHost};
use super::pace::Rest;
use super::{Carrier, State, dragging_at, shape};

/// A drop target under the pointer.
pub(super) struct Over {
    pub(super) path: Vec<usize>,
    /// What the reader names the target by: the row a drop onto a row
    /// goes into, else the target.
    pub(super) named: Vec<usize>,
    pub(super) place: PlaceAny,
    /// The point under the pointer, from the target's corner.
    pub(super) point: Point,
    /// What a drop here performs; none when it is refused here.
    pub(super) operation: Option<DropOperation>,
    /// What is highlighted, in the window, where it shows.
    highlight: Option<Rect>,
    /// The item a rest here opens.
    pub(super) spring: Option<ElementKey>,
    /// Whether a drop here puts the rows elsewhere in their own list.
    pub(super) own: bool,
}

/// A place between two rows, and what shows of the line drawn there.
type Between = (PlaceAny, Option<Rect>);

/// An element that a drag may be dropped on.
struct Target {
    path: Vec<usize>,
    dragging: Dragging,
    /// Whether it takes one of the kinds dragged.
    takes: bool,
    /// The keys of the rows dragged, where they are its own and it lets
    /// the person put them in another order.
    moved: Option<Rc<dyn Any>>,
}

/// What a drag offers wherever it is.
struct Offered {
    kinds: Vec<DataKind>,
    allowed: Vec<DropOperation>,
    modifiers: Modifiers,
    asks: bool,
    /// Whether another program offers it.
    brought: bool,
}

impl Offered {
    /// The offer of a drop at `place` that would do `proposed`.
    fn at(&self, (place, point): (&PlaceAny, Point), proposed: DropOperation) -> DropOffer {
        DropOffer {
            kinds: self.kinds.clone(),
            place: place.clone(),
            proposed,
            modifiers: self.modifiers,
            asks: self.asks,
            point,
            allowed: self.allowed.clone(),
        }
    }
}

/// The operation the platform's rules propose (section 16.4) for the
/// modifiers held, among those both `source` and `target` allow: a move
/// within the app and a copy of what another program `brought`, Ctrl a
/// copy, Shift a move, Ctrl+Shift a link. A combination asked for that one
/// side refuses proposes nothing; with no modifiers, the first both allow
/// of move, copy and link, or of copy, move and link for another program's.
pub(super) fn propose(
    modifiers: Modifiers,
    (source, brought): (&[DropOperation], bool),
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
        None if brought && both(&DropOperation::Copy) => Some(DropOperation::Copy),
        None => DropOperation::ALL.into_iter().find(both),
    }
}

impl WindowHost {
    /// The pointer is at `at` with `modifiers` held: finds the place there
    /// that a drop would go to, and what it would do, and shows it.
    pub(super) fn drag_moved<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        at: Point,
        modifiers: Modifiers,
    ) {
        self.ask_place(app, at, modifiers, true);
    }

    /// [`WindowHost::drag_moved`], or, where the pointer has not `moved`,
    /// the same place asked again after what is under it changed. What
    /// comes under a still pointer does not begin to open: the person has
    /// not pointed at it.
    pub(super) fn ask_place<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        at: Point,
        modifiers: Modifiers,
        moved: bool,
    ) {
        let Some(view) = self.view.clone() else { return };
        let State::Dragging(session) = &self.drag.state else { return };
        let carrier = session.carrier;
        let offered = Offered {
            kinds: session.kinds.clone(),
            allowed: session.data.allowed().to_vec(),
            modifiers,
            asks: session.asks(),
            brought: session.brought,
        };
        let chain = self.hit_at(at);
        let over = self.over_at(app, &view, (&chain, at), &offered);
        let operation = over.as_ref().and_then(|over| over.operation);
        if carrier == Carrier::Desktop {
            app.platform.set_drop(operation.map(DropOperation::effect));
        } else {
            self.set_cursor(app, shape(operation));
        }
        let taken = over.as_ref().filter(|over| over.operation.is_some());
        self.tree.set_drop_highlight(taken.and_then(|over| over.highlight));
        let caption = taken.and_then(|over| self.caption_of(app, &view, over, &offered));
        let rests = self.rest_on(app, &view, (&chain, &offered.kinds), over.as_ref());
        let edge = self.edge_under(&chain, at);
        let now = self.tip_now(app);
        if let State::Dragging(session) = &mut self.drag.state {
            let grab = session.grab;
            self.tree.move_drag_preview(Point::new(at.x - grab.x, at.y - grab.y));
            session.pointer = at;
            session.modifiers = modifiers;
            session.asked_of = Rc::clone(&view);
            session.over = over;
            session.edging(edge, now);
            if session.rest.as_ref().map(Rest::on) != rests.as_ref().map(|(on, _)| on) {
                session.rest = rests.filter(|_| moved).map(|springs| Rest::begin(springs, now));
            }
        }
        let target = match &self.drag.state {
            State::Dragging(session) => session.over.as_ref(),
            _ => None,
        };
        let target = target.and_then(|over| self.tree.serial_at(&over.path));
        if self.drag.asked.as_ref().is_some_and(|(asked, _)| Some(*asked) != target) {
            self.drag.leave_target();
        }
        self.tree.set_drag_caption(caption);
        self.show_ring(now);
        self.leave_sprung(app, &chain);
    }

    /// The place in the window at `at` that a drop goes to, in the deepest
    /// target of `chain`, and what it does there.
    fn over_at<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        (chain, at): (&[Vec<usize>], Point),
        offered: &Offered,
    ) -> Option<Over> {
        let target = self.target_of(view, chain, offered)?;
        let (over, between) = self.pointed_at(&target, at)?;
        let Target { path, dragging, takes, moved } = target;
        // Rows of the target's own list are offered to it only where they
        // go onto a row; between its rows they are put in another order.
        let onto = over.named != path;
        let target = (view, &path[..], &dragging);
        if takes && (onto || moved.is_none()) {
            let operation = self.asked(app, target, offered, (&over.place, over.point));
            if operation.is_some() {
                return Some(Over { operation, ..over });
            }
        }
        if let Some(keys) = &moved
            && let Some(put) = self.reordered(&over, offered.modifiers, &**keys)
        {
            return Some(put);
        }
        if takes && !onto && moved.is_some() {
            let operation = self.asked(app, target, offered, (&over.place, over.point));
            return Some(Over { operation, ..over });
        }
        // A drop onto a row the target refuses goes between rows, if the
        // target takes it there.
        if takes
            && let Some((place, highlight)) = between
            && let Some(taken) = self.asked(app, target, offered, (&place, over.point))
        {
            let operation = Some(taken);
            return Some(Over { operation, place, highlight, named: path, ..over });
        }
        Some(over)
    }

    /// The deepest element of `chain` that takes one of the kinds
    /// `offered`, or that the dragged rows are of and that lets them be
    /// put in another order.
    fn target_of(
        &self,
        view: &Rc<Node>,
        chain: &[Vec<usize>],
        offered: &Offered,
    ) -> Option<Target> {
        let State::Dragging(session) = &self.drag.state else { return None };
        let home = session.home.as_ref().filter(|_| session.root == self.root);
        let home = home.and_then(|home| self.tree.find(home));
        chain.iter().find_map(|path| {
            let dragging = dragging_at(view, path)?;
            let takes = dragging
                .drop
                .as_ref()
                .is_some_and(|spec| spec.kinds.iter().any(|kind| offered.kinds.contains(kind)));
            let moved = session.keys.clone().filter(|_| home.as_ref() == Some(path));
            (takes || moved.is_some()).then(|| Target {
                path: path.clone(),
                dragging: dragging.clone(),
                takes,
                moved,
            })
        })
    }

    /// The place at `at` of `target`, with no operation yet, and for a
    /// place on a row the one between rows nearest to it, with its
    /// highlight.
    fn pointed_at(&self, target: &Target, at: Point) -> Option<(Over, Option<Between>)> {
        let path = &target.path[..];
        let point = self.tree.local_point(path, at)?;
        let whole = (!target.dragging.unmarked).then(|| self.tree.window_place(path));
        let mut over = Over {
            path: path.to_vec(),
            named: path.to_vec(),
            place: PlaceAny::default(),
            point,
            operation: None,
            highlight: whole.flatten(),
            spring: None,
            own: false,
        };
        let Some(found) = self.tree.drop_place(path, point) else { return Some((over, None)) };
        over.place = found.place;
        over.highlight = self.shown_of(path, found.highlight);
        over.spring = found.spring;
        over.named.extend(found.onto.into_iter().flatten());
        let between = found.between.map(|(place, line)| (place, self.shown_of(path, line)));
        Some((over, between))
    }

    /// What shows of `rect`, from the corner of the element at `path`, in
    /// the window: a row partly scrolled out has its outline only where
    /// the row shows.
    fn shown_of(&self, path: &[usize], rect: Rect) -> Option<Rect> {
        let content = self.tree.window_content(path)?;
        let corner = Point::new(content.left() + rect.left(), content.top() + rect.top());
        Rect::new(corner, rect.size).intersect(&content)
    }

    /// The drop at `over` that puts the rows of `keys` elsewhere in their
    /// own list, if they may go there and no key asks for a copy.
    fn reordered(&self, over: &Over, modifiers: Modifiers, keys: &dyn Any) -> Option<Over> {
        let moves = [DropOperation::Move];
        let operation = Some(propose(modifiers, (&moves, false), &moves)?);
        let highlight = match self.tree.reorder_place(&over.path, over.point, keys)? {
            OwnDrop::At(line) => self.shown_of(&over.path, line),
            OwnDrop::Same => None,
        };
        Some(Over {
            path: over.path.clone(),
            named: over.path.clone(),
            place: PlaceAny::default(),
            point: over.point,
            operation,
            highlight,
            spring: over.spring.clone(),
            own: true,
        })
    }

    /// What the target at `path` of `view`, with the drag modifiers
    /// `dragging`, does with a drop of what is `offered` at `place`: none
    /// where it refuses it.
    fn asked<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        (view, path, dragging): (&Rc<Node>, &[usize], &Dragging),
        offered: &Offered,
        place: (&PlaceAny, Point),
    ) -> Option<DropOperation> {
        let proposed =
            propose(offered.modifiers, (&offered.allowed, offered.brought), dragging.supports())?;
        let offer = offered.at(place, proposed);
        self.accepted(app, (view, path), (dragging, &offered.allowed), &offer)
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
        if let Some(target) = self.tree.serial_at(path) {
            self.drag.asks(target, accepts);
        }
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

    /// What is said under what is dragged of a drop at `over`: the words
    /// its `.drop_words` method gives, and the key that would have the
    /// drop do another thing, while none is held.
    fn caption_of<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        over: &Over,
        offered: &Offered,
    ) -> Option<Caption> {
        let operation = over.operation.filter(|_| !over.own)?;
        let dragging = dragging_at(view, &over.path)?.clone();
        let words = dragging.words.as_ref()?;
        let offer = offered.at((&over.place, over.point), operation);
        let owner = owner_at(view, self.root, &over.path);
        let said = app.runtime.with_component(owner, |component| words.words(component, &offer));
        let Some(said) = said.flatten() else {
            log::bug(format_args!(
                "`.drop_words` has a method of {}, but its element is in the view of another \
                 component",
                words.owner_type()
            ));
            return None;
        };
        let does = self.tree.env().text(&said);
        if does.is_empty() {
            return None;
        }
        let (key, other, id) = match operation {
            DropOperation::Move => ("Ctrl", DropOperation::Copy, "dukui-drag-key-copies"),
            DropOperation::Copy => ("Shift", DropOperation::Move, "dukui-drag-key-moves"),
            DropOperation::Link => {
                return Some(Caption { does, target: self.tree.name_at(&over.named), hint: None });
            }
        };
        let held = offered.modifiers.control || offered.modifiers.shift;
        // What the drop would do with the key held, for an app that goes by
        // the keys.
        let mut with_key = offered.at((&over.place, over.point), other);
        with_key.modifiers.control = other == DropOperation::Copy;
        with_key.modifiers.shift = other == DropOperation::Move;
        let both = offered.allowed.contains(&other) && dragging.supports().contains(&other);
        let taken = !(offered.asks || held)
            && both
            && self.accepted(app, (view, &over.path), (&dragging, &offered.allowed), &with_key)
                == Some(other);
        let hint = taken.then(|| self.tree.env().text(&Text::message(id).arg("key", key)));
        Some(Caption { does, target: self.tree.name_at(&over.named), hint })
    }
}
