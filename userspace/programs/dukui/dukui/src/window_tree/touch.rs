// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a finger's touch lands (section 16.3 of the design). A control
//! takes the touches in a target of 40 by 40 logical pixels around its
//! center, however small it is drawn, and where the targets of two
//! controls meet, the one whose center is nearer takes the touch. Of a
//! control that is cut off in part, only what shows counts. So a
//! control has too little room for a finger only where others crowd it,
//! which the accessibility check asks here
//! ([`WindowTree::rooms_for_a_finger`]).

use dukui_render::geometry::{Point, Rect, Size, Transform};

use super::focus::{self, Focus};
use super::paint::clip_of;
use super::{Retained, WindowTree, access};

/// The least width and height of a control's touch target, in logical
/// pixels.
const TARGET: f64 = 40.0;

impl WindowTree {
    /// The widgets a touch at `point` is for, the deepest first: those
    /// under it, unless a control's touch target holds the point, where a
    /// finger's touch lands. Returns them with the place the touch lands
    /// on: the control's center when its target took a touch beside it. A
    /// touch on a surface is in the root's child `within` alone, which
    /// holds the surface; one with no `within` is in the window without
    /// its surfaces, as a press is.
    pub(crate) fn hit_touch(
        &self,
        point: Point,
        within: Option<usize>,
    ) -> (Vec<Vec<usize>>, Point) {
        let under = self.hit_within(point, within);
        // A touch on a control lands on it, as a click does.
        if under.iter().any(|path| self.takes_touch(path)) {
            return (under, point);
        }
        let mut near: Vec<(f64, Point, Vec<usize>)> = Vec::new();
        self.each_control(&mut |path, place| {
            if self.layer_of(path) != within {
                return;
            }
            let center = place.shown.center();
            let target = target_of(place.shown.size);
            let (across, down) = ((point.x - center.x).abs(), (point.y - center.y).abs());
            if across <= target.width / 2.0 && down <= target.height / 2.0 {
                near.push((across.hypot(down), center, path.to_vec()));
            }
        });
        near.sort_by(|(one, ..), (other, ..)| one.total_cmp(other));
        // A control scrolled out of view, or covered, takes no touch.
        let taken = near.into_iter().find_map(|(_, center, path)| {
            let hit = self.hit_within(center, within);
            hit.contains(&path).then_some((hit, center))
        });
        taken.unwrap_or((under, point))
    }

    /// The width and height of the place where a touch is for each control
    /// that shows, by the number of its node: the whole of its target, or
    /// what the controls around it leave of that. It is measured along the
    /// two lines through the control's center.
    pub(crate) fn rooms_for_a_finger(&self) -> Vec<(u32, Size)> {
        let mut controls = Vec::new();
        self.each_control(&mut |path, place| {
            let layer = self.layer_of(path);
            let taken =
                |rect: Rect| self.hit_within(rect.center(), layer).iter().any(|hit| hit == path);
            if taken(place.shown) {
                // One that is cut off in the middle has its room once a
                // person scrolls to it.
                let number = self.node(path).and_then(|node| node.access_id);
                controls.push((layer, number.filter(|_| taken(place.whole)), place));
            }
        });
        let room = |at: usize| {
            let (layer, number, own) = controls[at];
            let others = controls.iter().enumerate();
            let others = others.filter(|(other, (within, ..))| *other != at && *within == layer);
            Some((number?, room_among(own.whole, others.map(|(_, (.., place))| place.shown))))
        };
        (0..controls.len()).filter_map(room).collect()
    }

    /// Calls `each` with the path and the place of every widget that takes
    /// the keyboard's focus and touches, and that shows.
    fn each_control(&self, each: &mut dyn FnMut(&[usize], Place)) {
        let Some(root) = &self.root else { return };
        focus::walk(root, &mut Vec::new(), &mut |node, path| {
            if takes_touches(node)
                && let Some(place) = place_of(root, path)
            {
                each(path, place);
            }
        });
    }

    /// The root's child that holds the surface the widget at `path` is on;
    /// none for the window's own content.
    pub(super) fn layer_of(&self, path: &[usize]) -> Option<usize> {
        let first = self.surfaces_from?;
        path.first().copied().filter(|index| *index >= first)
    }

    /// Whether the widget at `path` takes the touches on it.
    fn takes_touch(&self, path: &[usize]) -> bool {
        self.node(path).is_some_and(takes_touches)
    }
}

/// Whether a touch on the widget of `node` is for it: it takes the keyboard's
/// focus, and not for what is in it alone.
fn takes_touches(node: &Retained) -> bool {
    focus::focusable(node) == Focus::Stop
        && !node.state.as_ref().is_some_and(|widget| widget.leaves_touches())
}

/// Where a widget is in the window.
#[derive(Clone, Copy)]
struct Place {
    whole: Rect,
    /// Without what the widgets around it cut off, such as the rows of a
    /// list below the edge of what scrolls it.
    shown: Rect,
}

/// The place of the widget at `path`. None when all of it is cut off, or
/// nothing has placed it.
fn place_of(root: &Retained, path: &[usize]) -> Option<Place> {
    let mut node = root;
    let mut to_window = Transform::identity();
    let mut shows: Option<Rect> = None;
    for &index in path {
        let own = node.transform.map_or(to_window, |transform| transform.then(&to_window));
        if clip_of(node).is_some() {
            let inside = access::bounds(own, node.place);
            shows = Some(shows.map_or(Some(inside), |shows| shows.intersect(&inside))?);
        }
        to_window = node.turn.map_or(own, |turn| turn.then(&own));
        node = node.children.get(index).filter(|child| child.laid.placed)?;
    }
    let own = node.transform.map_or(to_window, |transform| transform.then(&to_window));
    let whole = access::bounds(own, node.place);
    let shown = shows.map_or(Some(whole), |shows| shows.intersect(&whole))?;
    Some(Place { whole, shown })
}

/// The touch target of a control of `size`.
fn target_of(size: Size) -> Size {
    Size::new(size.width.max(TARGET), size.height.max(TARGET))
}

/// The width and height of the place where a touch is for the control at
/// `own`, among the controls at `others`: a touch is for the control it is
/// on, and beside every control for the one whose center is nearest.
fn room_among(own: Rect, others: impl Iterator<Item = Rect>) -> Size {
    let axes = |rect: Rect| {
        let (center, target) = (rect.center(), target_of(rect.size));
        [
            (center.x, rect.width() / 2.0, target.width / 2.0),
            (center.y, rect.height() / 2.0, target.height / 2.0),
        ]
    };
    let mine = axes(own);
    // How far a touch is its own from its center: on each axis, toward the
    // start and toward the end.
    let mut reach = mine.map(|(_, _, target)| [target; 2]);
    for other in others.filter(|other| !holds(own, *other)) {
        if holds(other, own) {
            // The control around it takes what is beside it.
            return own.size;
        }
        let its = axes(other);
        for (axis, reach) in reach.iter_mut().enumerate() {
            let along = its[axis].0 - mine[axis].0;
            let aside = (its[1 - axis].0 - mine[1 - axis].0).abs();
            let reach = &mut reach[usize::from(along > 0.0)];
            let along = along.abs();
            if along == 0.0 || aside > its[1 - axis].2 {
                continue;
            }
            // Where the other's center is as near as its own.
            let middle = (along * along + aside * aside) / (2.0 * along);
            *reach = reach.min(middle.max(along - its[axis].2));
            if aside <= its[1 - axis].1 {
                *reach = reach.min(along - its[axis].1);
            }
        }
    }
    let [width, height] =
        [0, 1].map(|axis| reach[axis].iter().map(|side| side.max(mine[axis].1)).sum());
    Size::new(width, height)
}

/// Whether `inner` is wholly in `outer`.
fn holds(outer: Rect, inner: Rect) -> bool {
    outer.left() <= inner.left()
        && outer.top() <= inner.top()
        && outer.right() >= inner.right()
        && outer.bottom() >= inner.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at([x, y, width, height]: [f64; 4]) -> Rect {
        Rect::new(Point::new(x, y), Size::new(width, height))
    }

    /// The room of a control of 16 by 16 at 100,100 beside those at
    /// `others`.
    fn room<const N: usize>(others: [[f64; 4]; N]) -> [f64; 2] {
        let size = room_among(at([100.0, 100.0, 16.0, 16.0]), others.into_iter().map(at));
        [size.width, size.height]
    }

    #[test]
    fn a_control_alone_has_its_whole_target() {
        assert_eq!(room([]), [40.0, 40.0]);
        assert_eq!(room([[400.0, 400.0, 80.0, 24.0]]), [40.0, 40.0]);
        let wide = room_among(at([0.0, 0.0, 200.0, 24.0]), std::iter::empty());
        assert_eq!(wide, Size::new(200.0, 40.0));
    }

    #[test]
    fn two_controls_share_what_is_between_their_centers() {
        // Its own above, and half the way to the center below it.
        assert_eq!(room([[100.0, 116.0, 16.0, 16.0]]), [40.0, 28.0]);
        assert_eq!(room([[100.0, 84.0, 16.0, 16.0], [100.0, 116.0, 16.0, 16.0]]), [40.0, 16.0]);
    }

    #[test]
    fn a_touch_on_another_control_is_that_ones() {
        // Its edge is nearer than the middle of the way to its center.
        assert_eq!(room([[118.0, 60.0, 200.0, 96.0]])[0], 30.0);
    }

    #[test]
    fn a_control_in_another_has_only_itself() {
        assert_eq!(room([[60.0, 90.0, 80.0, 40.0]]), [16.0, 16.0]);
        // One inside it takes nothing beside it.
        assert_eq!(room([[104.0, 104.0, 8.0, 8.0]]), [40.0, 40.0]);
    }
}
