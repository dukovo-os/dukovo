// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How fast something that scrolls moves while a drag is held near an edge
//! of it (section 16.4 of the design): not at all in its middle, slowly
//! where the zone at the edge begins, and faster the nearer the pointer is
//! to the edge itself, so the person sets the pace. A list, a tree, a
//! grid and a plain `scroll()` ask here; the host calls them at each frame
//! (`host/drag/pace.rs`).

use std::ops::RangeInclusive;

/// How deep the zone at each edge is, in logical pixels, but never more
/// than a quarter of what shows.
const ZONE: f64 = 32.0;

/// How fast it scrolls where the zone begins and at the edge, in logical
/// pixels a second.
const SPEED: RangeInclusive<f64> = 90.0..=1_300.0;

/// How fast a drag at `at` of the `length` that shows scrolls along it,
/// below zero to its start, for a scroll that is at `offset` of `limit`:
/// none away from the edges, outside, and where nothing more is past the
/// edge.
pub(crate) fn edge_speed(at: f64, length: f64, (offset, limit): (f64, f64)) -> Option<f64> {
    let zone = ZONE.min(length / 4.0);
    if zone <= 0.0 || !(0.0..=length).contains(&at) {
        return None;
    }
    let (depth, way) = if at < zone {
        (zone - at, -1.0)
    } else if at > length - zone {
        (at - (length - zone), 1.0)
    } else {
        return None;
    };
    let more = if way < 0.0 { offset > 0.0 } else { offset < limit };
    let near = depth / zone;
    more.then(|| way * (SPEED.start() + (SPEED.end() - SPEED.start()) * near * near))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_scrolls_faster_the_nearer_it_is_to_an_edge_and_not_in_the_middle() {
        let speed = |at: f64| edge_speed(at, 400.0, (100.0, 1_000.0));
        assert_eq!(speed(200.0), None);
        assert_eq!(speed(0.0), Some(-SPEED.end()));
        assert_eq!(speed(400.0), Some(*SPEED.end()));
        let (far, near) = (speed(370.0).expect("in the zone"), speed(390.0).expect("in the zone"));
        assert!(*SPEED.start() < far && far < near, "{far} {near}");
        assert_eq!(speed(-1.0), None, "outside");
    }

    #[test]
    fn a_drag_scrolls_nothing_past_an_end_and_keeps_a_middle_in_a_low_list() {
        assert_eq!(edge_speed(0.0, 400.0, (0.0, 1_000.0)), None);
        assert_eq!(edge_speed(400.0, 400.0, (1_000.0, 1_000.0)), None);
        assert_eq!(edge_speed(20.0, 40.0, (10.0, 50.0)), None, "the zones never meet");
        assert_eq!(edge_speed(0.0, 0.0, (10.0, 50.0)), None);
    }
}
