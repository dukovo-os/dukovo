// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures of the desktops' own: which of them the window server holds,
//! and that each goes with its desktop.
//!
//! A desktop keeps its number wherever it goes in its row, and the settings
//! have the pictures by the places. The window server has a picture go with
//! its desktop by itself, so the settings follow what it tells of the rows.

use dukui::shell::ShellDesktops;
use settings_file::desktop::place_now;

use super::*;

/// How many desktops of a screen with pictures of their own have them in the
/// window server, so that memory does not grow with the row.
const KEPT: usize = 4;

/// Which of the desktops `own`, by their places, have their pictures in the
/// window server while the one at `showing` shows and `had` had them: that
/// one, those beside it, which a slide goes to, and the last that showed.
pub(super) fn kept(own: &[u32], showing: u32, had: &[u32]) -> Vec<u32> {
    let near = [Some(showing), showing.checked_add(1), showing.checked_sub(1)];
    let mut kept = Vec::new();
    for desktop in near.into_iter().flatten().chain(had.iter().copied()) {
        if kept.len() < KEPT && own.contains(&desktop) && !kept.contains(&desktop) {
            kept.push(desktop);
        }
    }
    kept
}

/// Where the desktops numbered `before` are in the row `now`, or none if each
/// is where it was. Of a row that none is left of nothing is known: the last
/// desktop of a screen cannot be closed.
fn goes(before: &[u32], now: &[u32]) -> Option<Vec<Option<u32>>> {
    let place = |number| now.iter().position(|its| its == number);
    let goes: Vec<Option<u32>> =
        before.iter().map(|number| place(number).and_then(|at| at.try_into().ok())).collect();
    let stayed = (0u32..).zip(&goes).all(|(at, to)| *to == Some(at));
    (!stayed && goes.iter().any(Option::is_some)).then_some(goes)
}

impl Desk {
    /// The rows of the desktops are as `self.list` has them, and were as
    /// `before`: what a desktop has of its own goes with it. Returns whether
    /// one is elsewhere.
    pub(super) fn papers_go(&mut self, before: &[ShellDesktops], cx: &mut ModelCx<Desk>) -> bool {
        let mut went = false;
        for was in before {
            let row = self.list.desktops.iter().find(|now| now.screen == was.screen);
            let Some(goes) = row.and_then(|now| goes(&was.row, &now.row)) else { continue };
            let Some(name) = self.screen(was.screen).map(|screen| screen.name.clone()) else {
                continue;
            };
            went = true;
            if let Some(its) = self.brightness.get_mut(&was.screen) {
                let all = std::mem::take(its).into_iter();
                its.extend(all.filter_map(|(at, light)| Some((place_now(&goes, at)?, light))));
            }
            // They are given again: one that is being drawn may be for a place
            // that another desktop has by now.
            if let Some((_, papers)) = self.hung.get_mut(&was.screen) {
                papers.retain(|(desktop, _)| *desktop == EVERY_DESKTOP);
            }
            self.papered.remove(&was.screen);
            self.preferences.move_pictures(&name, goes);
        }
        if went {
            self.changed(Ok(()), cx);
        }
        went
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_that_shows_those_beside_it_and_the_last_ones_are_kept() {
        let own = [0, 1, 2, 3, 5, 6, 7];
        assert_eq!(kept(&own, 2, &[]), [2, 3, 1]);
        assert_eq!(kept(&own, 3, &[2, 3, 1]), [3, 2, 1]);
        // The one that shows has none of its own, and one beside it neither.
        assert_eq!(kept(&own, 4, &[3, 2, 1]), [5, 3, 2, 1]);
        assert_eq!(kept(&own, 7, &[5, 3, 2, 1]), [7, 6, 5, 3]);
        assert!(kept(&[], 0, &[1]).is_empty());
    }

    #[test]
    fn a_row_that_lost_or_moved_a_desktop_says_where_each_went() {
        assert_eq!(goes(&[1, 2, 3], &[1, 2, 3]), None);
        assert_eq!(goes(&[1, 2, 3], &[1, 2, 3, 4]), None);
        assert_eq!(goes(&[1, 2, 3], &[3, 1]), Some(vec![Some(1), None, Some(0)]));
        // Another row altogether.
        assert_eq!(goes(&[1, 2], &[7, 8]), None);
        assert_eq!(goes(&[], &[7, 8]), None);
    }
}
