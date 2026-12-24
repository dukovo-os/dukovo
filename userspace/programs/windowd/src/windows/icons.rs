// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps' own icons in the title bars of their windows (ADR 1260).
//!
//! windowd decodes no picture. Where a frame has room for an icon of so
//! many pixels, desktopd is asked for it once ([`Windows::icons_to_ask`])
//! and gives it drawn for that size ([`Windows::give_icon`]). Until then
//! the icon at another size stands in for it, resized, or else the general
//! one, which an app without an icon keeps. An app's icons are kept as long
//! as it has a window, also when desktopd ends.
//!
//! An elevated program's window belongs to no launcher here: it has the
//! shield.

use std::rc::Rc;

use smithay::desktop::Window;
use smithay::utils::{Logical, Point};
use window_frame::AppIcon;
use window_protocols::shell::ICON_SIDE_MOST;

use super::{Framed, Windows};

/// The most sizes that an app's icon is kept at: more than there are
/// zooms, all of which the magnifier can go through.
const SIZES_MOST: usize = 16;

/// An icon at one size.
#[derive(Debug)]
struct AtSide {
    side: i32,
    /// Whether desktopd was asked for it.
    asked: bool,
    /// What shows at this size, if there is anything.
    shows: Option<Rc<AppIcon>>,
}

/// The icon of the app of the launcher `launcher`, at each size it shows
/// at, those that showed first first.
#[derive(Debug)]
struct OfApp {
    launcher: String,
    sizes: Vec<AtSide>,
    /// Whether a window of the app is about to show that is not there yet.
    /// One that never comes leaves this so until the app has another.
    awaited: bool,
}

/// The icons of the apps that have windows.
#[derive(Debug, Default)]
pub struct Icons {
    apps: Vec<OfApp>,
    /// Whether there is one that desktopd was not asked for.
    asks: bool,
}

impl Icons {
    /// What shows as the icon of the app of the launcher `launcher` at
    /// `side` pixels, which desktopd is asked for from now on. A window has
    /// it, unless that is only `awaited`.
    pub fn show(&mut self, launcher: &str, side: i32, awaited: bool) -> Option<Rc<AppIcon>> {
        let at = self.apps.iter().position(|app| app.launcher == launcher).unwrap_or_else(|| {
            let launcher = launcher.to_owned();
            self.apps.push(OfApp { launcher, sizes: Vec::new(), awaited });
            self.apps.len() - 1
        });
        self.apps[at].awaited = awaited;
        let sizes = &mut self.apps[at].sizes;
        if let Some(there) = sizes.iter().find(|size| size.side == side) {
            return there.shows.clone();
        }
        let largest = sizes.iter().filter_map(|size| size.shows.as_ref());
        let largest = largest.max_by_key(|icon| icon.side());
        let shows = largest.filter(|_| side > 0).map(|icon| Rc::new(icon.resized(side)));
        if sizes.len() == SIZES_MOST {
            sizes.remove(0);
        }
        sizes.push(AtSide { side, asked: false, shows: shows.clone() });
        self.asks = true;
        shows
    }

    /// Whether the icon of the app of the launcher `launcher` shows at
    /// `side` pixels.
    fn uses(&self, launcher: &str, side: i32) -> bool {
        let mut apps = self.apps.iter().filter(|app| app.launcher == launcher);
        apps.any(|app| app.sizes.iter().any(|size| size.side == side))
    }

    /// The icon of the app of the launcher `launcher` is `icon`, at its
    /// size. Returns whether it is to show.
    fn give(&mut self, launcher: &str, icon: AppIcon) -> bool {
        let app = self.apps.iter_mut().find(|app| app.launcher == launcher);
        let mut sizes = app.into_iter().flat_map(|app| &mut app.sizes);
        let Some(size) = sizes.find(|size| size.side == icon.side()) else { return false };
        size.shows = Some(Rc::new(icon));
        true
    }

    /// The app of the launcher `launcher` has no icon. Returns whether one
    /// showed.
    fn remove(&mut self, launcher: &str) -> bool {
        let app = self.apps.iter_mut().find(|app| app.launcher == launcher);
        let sizes = app.into_iter().flat_map(|app| &mut app.sizes);
        sizes.fold(false, |showed, size| size.shows.take().is_some() | showed)
    }

    /// The icons that desktopd was not asked for, which it is now: each
    /// app's launcher and the side in pixels.
    fn take_asks(&mut self) -> Vec<(String, u32)> {
        if !std::mem::take(&mut self.asks) {
            return Vec::new();
        }
        let mut asks = Vec::new();
        for app in &mut self.apps {
            for size in app.sizes.iter_mut().filter(|size| !size.asked) {
                size.asked = true;
                // A side that nothing is drawn at is asked for in vain.
                let side = u32::try_from(size.side).unwrap_or_default();
                if (1..=ICON_SIDE_MOST).contains(&side) {
                    asks.push((app.launcher.clone(), side));
                }
            }
        }
        asks
    }

    /// Another desktopd is there, which was asked for nothing.
    fn ask_anew(&mut self) {
        let sizes = self.apps.iter_mut().flat_map(|app| &mut app.sizes);
        sizes.for_each(|size| size.asked = false);
        self.asks = !self.apps.is_empty();
    }
}

impl Windows {
    /// Has every window whose app is not known, or every one there is if
    /// `anew`, be one of the app whose launcher `whose` names, if it names
    /// one.
    pub fn name_apps(&mut self, anew: bool, whose: impl Fn(&Window) -> Option<String>) {
        for framed in self.framed.iter_mut().filter(|framed| anew || !framed.named) {
            framed.launcher = whose(&framed.window);
            framed.named = true;
        }
        if anew {
            self.forget_icons();
        }
    }

    /// Lets go of the icons of the apps that have no window any more, and
    /// are to have none.
    pub(super) fn forget_icons(&mut self) {
        let framed = &self.framed;
        let has_one = |app: &OfApp| {
            let of = |framed: &Framed| framed.launcher.as_ref() == Some(&app.launcher);
            app.awaited || framed.iter().any(of)
        };
        self.icons.apps.retain(has_one);
    }

    /// A window of the app of the launcher `launcher` is about to show on
    /// the screen at `at`: its icon is asked for, so that it is there with
    /// the window.
    pub fn expect_icon(&mut self, launcher: &str, at: Point<f64, Logical>) {
        let (_, zoom) = self.on_at(at);
        let side = self.dress.theme.zoomed(zoom).icon_side;
        self.icons.show(launcher, side, true);
    }

    /// Whether the icon of the app of the launcher `launcher` shows, or is
    /// to, `side` pixels wide and high.
    pub fn uses_icon(&self, launcher: &str, side: i32) -> bool {
        self.icons.uses(launcher, side)
    }

    /// The icon of the app of the launcher `launcher` is `icon`, at its
    /// size. Returns whether it is to show.
    pub fn give_icon(&mut self, launcher: &str, icon: AppIcon) -> bool {
        self.icons.give(launcher, icon)
    }

    /// The app of the launcher `launcher` has no icon. Returns whether one
    /// showed.
    pub fn no_icon(&mut self, launcher: &str) -> bool {
        self.icons.remove(launcher)
    }

    /// The icons that desktopd was not asked for, which it is now: each
    /// app's launcher and the side in pixels.
    pub fn icons_to_ask(&mut self) -> Vec<(String, u32)> {
        self.icons.take_asks()
    }

    /// Another desktopd is there, which was asked for no icon.
    pub fn ask_icons_anew(&mut self) {
        self.icons.ask_anew();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "org.example.notes/main";

    fn icon(side: i32) -> AppIcon {
        AppIcon::new(side, vec![255; (side * side * 4) as usize]).unwrap()
    }

    #[test]
    fn an_app_s_icon_is_kept_at_so_many_sizes_and_the_first_goes_for_another() {
        let mut icons = Icons::default();
        for side in 1..=SIZES_MOST as i32 {
            icons.show(APP, side, false);
        }
        assert_eq!(icons.take_asks().len(), SIZES_MOST);
        assert!(icons.give(APP, icon(2)));
        icons.show(APP, 100, false);
        assert_eq!(icons.take_asks(), [(APP.to_owned(), 100)]);
        assert!(!icons.uses(APP, 1) && icons.uses(APP, 2) && icons.uses(APP, 100));
        assert!(!icons.give(APP, icon(1)));
    }

    #[test]
    fn a_size_that_no_icon_is_given_at_is_not_asked_for() {
        let mut icons = Icons::default();
        for side in [0, -1, ICON_SIDE_MOST as i32 + 1] {
            assert_eq!(icons.show(APP, side, false), None);
        }
        assert_eq!(icons.take_asks(), []);
    }
}
