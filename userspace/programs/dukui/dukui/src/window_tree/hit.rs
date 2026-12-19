// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Finding what is under a point, through every transform, quarter turn
//! and clip, as section 11.5 asks: hit-testing follows an element to where
//! it is drawn. A point outside a clip's outline reaches nothing inside it,
//! and later children, drawn over earlier ones, are asked first.

use dukui_render::geometry::Point;

use super::env::Env;
use super::paint::clip_of;
use crate::reconcile::Retained;

/// The paths of the nodes under `point`, given in `node`'s parent's
/// space: the deepest first, then each node above it up to `node`, whose
/// path is `path`.
pub(crate) fn hit(
    env: &Env,
    node: &Retained,
    point: Point,
    path: &mut Vec<usize>,
    found: &mut Vec<Vec<usize>>,
) -> bool {
    let Some(point) = untransformed(node, point) else { return false };
    let inside = node.modifiers.clip.unwrap_or_default().contains(node.place, env.tokens(), point);
    if !inside && clip_of(node).is_some() {
        return false;
    }
    let inner = unturned(node, point);
    for (index, child) in node.children.iter().enumerate().rev() {
        if !child.laid.placed {
            continue;
        }
        path.push(index);
        let below = hit(env, child, inner, path, found);
        path.pop();
        if below {
            found.push(path.clone());
            return true;
        }
    }
    if inside {
        found.push(path.clone());
    }
    inside
}

/// `point`, in `node`'s parent's space, in the node's own space before its
/// transform, or none when the transform flattens the node to a line.
pub(crate) fn untransformed(node: &Retained, point: Point) -> Option<Point> {
    match node.transform {
        Some(transform) => Some(transform.inverse()?.apply(point)),
        None => Some(point),
    }
}

/// `point`, in `node`'s own space, in the space its children are placed
/// in, before its quarter turns.
pub(crate) fn unturned(node: &Retained, point: Point) -> Point {
    match node.turn.and_then(|turn| turn.inverse()) {
        Some(inverse) => inverse.apply(point),
        None => point,
    }
}
