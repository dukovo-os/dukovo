// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the screens stand once one of them has another size, as after a
//! change of its scale, its resolution or its turn: what was beside it or
//! under it stays at that side of it. Without this the corners that a layout
//! has would leave a gap or an overlap, and the screens would be side by
//! side in the order of their sockets.

use settings_file::screens::Area;

use crate::arrange::joined;

/// `before`, the areas of the screens in use, with each given its size in
/// `sizes`, in the same order.
pub(crate) fn kept(before: &[Area], sizes: &[(i32, i32)]) -> Vec<Area> {
    let mut after = before.to_vec();
    for (at, (&old, &(width, height))) in before.iter().zip(sizes).enumerate() {
        (after[at].width, after[at].height) = (width, height);
        for (other, was) in before.iter().enumerate() {
            if other != at && was.x >= old.right() {
                after[other].x += width - old.width;
            }
            if other != at && was.y >= old.bottom() {
                after[other].y += height - old.height;
            }
        }
        // One that was beside it or under it, and is past its end now that
        // it is smaller, comes in line with that end.
        let new = after[at];
        for (other, was) in before.iter().enumerate() {
            let one = &mut after[other];
            if other == at || !old.touches(*was) || new.touches(*one) {
                continue;
            }
            if was.right() == old.x || was.x == old.right() {
                one.y = new.bottom() - one.height;
            } else {
                one.x = new.right() - one.width;
            }
        }
    }
    joined(&after)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Area {
        Area { x, y, width, height }
    }

    #[test]
    fn what_stands_beside_or_under_a_screen_stays_there_as_its_size_changes() {
        // The second was dragged to the left of the first, and is made
        // smaller.
        let before = [rect(2560, 0, 1920, 1080), rect(0, 0, 2560, 1440)];
        let after = kept(&before, &[(1920, 1080), (1707, 960)]);
        assert_eq!(after, [rect(1707, 0, 1920, 1080), rect(0, 0, 1707, 960)]);
        let stacked = [rect(0, 0, 800, 600), rect(0, 600, 800, 600), rect(0, 1200, 800, 600)];
        let after = kept(&stacked, &[(800, 900), (800, 600), (800, 600)]);
        assert_eq!(after[1..], [rect(0, 900, 800, 600), rect(0, 1500, 800, 600)]);
    }

    #[test]
    fn a_screen_that_a_smaller_one_would_leave_alone_comes_to_it() {
        let before = [rect(0, 0, 1000, 800), rect(900, 800, 500, 400)];
        let after = kept(&before, &[(500, 800), (500, 400)]);
        assert_eq!(after, [rect(0, 0, 500, 800), rect(0, 800, 500, 400)]);
    }
}
