// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows that are known again show where they were (ADR 0729).
//!
//! A window with a key ([`crate::places`]) has its place kept, and one
//! that shows with a key the table has a place for shows there: on the
//! screen it was on, at the corner and size its frame had, filling what
//! it filled, kept on top and on all desktops if it was. Its program is
//! asked for that size and shape in the window's first configure, so that
//! the first frame it draws is the one that shows.
//!
//! It shows on the desktop that shows, and never minimized: the person
//! who starts a program looks for its window where they are. A screen
//! that is not there is the screen's absence as everywhere
//! ([`Windows::screens_changed`]): the window shows as far across and
//! down the screen the pointer is on, and goes back when its own is
//! there again.
//!
//! A window that was open when a window server ended, and shows again
//! under the one started in its place, is put back as it was: on the
//! desktop it was on, whichever shows, and minimized if it was
//! (ADR 0848). The person did not start its program again; the program
//! found the desktop again. Nor did they start what a sign-in does, their
//! startup apps and what was open: where the desktops stayed as they were,
//! a window of these is on its own desktop too ([`PutBack`]).

use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::shell::xdg::ToplevelSurface;
use window_frame::{Bar, Shape};

use super::zones::Fills;
use super::{Home, Restore, Screen, Windows, inside, tiled};
use crate::places::{self, Key, Place};
use crate::screens::layout;
use crate::titlebar::TitleBar;

/// How much of how it was a window that is known again is put back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutBack {
    /// To its place on the screen, on the desktop the person is on.
    ToPlace,
    /// To its desktop too, and it shows there: a sign-in started its
    /// program.
    ToDesk,
    /// To its desktop, and minimized if it was: a window server was started
    /// again under it.
    Whole,
}

/// How a window that is known again shows.
#[derive(Clone, Copy, Debug)]
pub struct Known<'a> {
    /// Where it was.
    pub place: &'a Place,
    /// How much of that it is put back to.
    pub back: PutBack,
}

impl Windows {
    /// The screen a window that was at `place` shows on: the one it was
    /// on if that is there, and the one the pointer, at `pointer`, is
    /// on otherwise.
    pub(super) fn screen_for(&self, place: &Place, pointer: Point<f64, Logical>) -> Screen {
        let own = self.screens().into_iter().find(|(name, _)| *name == place.screen);
        own.unwrap_or_else(|| {
            (self.screen_name_at(pointer).unwrap_or_default(), self.screen_at(pointer))
        })
    }

    /// Where the corner of the frame of a window that was at `place`
    /// is on `screen`: as far across and down it as it was, with some
    /// of a title bar `width` wide in its work area. Nothing, for a window that never filled nothing.
    pub(super) fn corner_for(
        &self,
        place: &Place,
        screen: &Screen,
        width: i32,
    ) -> Option<Point<i32, Logical>> {
        let then = Rectangle::from_size(Size::from(place.screen_size));
        let at = layout::across(then, screen.1, Point::from(place.at?));
        Some(self.reachable_on(self.work_of(screen), at, width))
    }

    /// The desktop a window that is known again as `known` says is on,
    /// on the screen named `on`: the one it was on for a window that is
    /// put back to that on its own screen, or the nearest the screen has,
    /// and the one that shows for any other.
    pub(super) fn desk_for(&self, known: Option<Known<'_>>, on: &str) -> usize {
        let row = self.row(on);
        match known {
            Some(Known { place, back }) if back != PutBack::ToPlace && place.screen == on => {
                row.nearest(place.desk)
            }
            _ => row.shown(),
        }
    }

    /// Asks the program of `toplevel`, in the window's first configure,
    /// to draw the window as it was at the place of `known`: at that
    /// size, and maximized or tiled if it was. The window will be of
    /// `shape`, and its title bar is `bar`'s. Returns a place on the
    /// screen the window will show on.
    pub fn ask_as_before(
        &self,
        toplevel: &ToplevelSurface,
        known: Known<'_>,
        pointer: Point<f64, Logical>,
        shape: Shape,
        bar: Bar,
    ) -> Point<f64, Logical> {
        let place = known.place;
        let screen = self.screen_for(place, pointer);
        let (name, area) = (&screen.0, self.work_of(&screen));
        let room = inside(&self.dress.theme, shape, bar, area.size);
        // A dialog that is fastened to its window fills nothing.
        let fills = if shape == Shape::Attached { Fills::Nothing } else { place.fills };
        let size = match fills {
            Fills::All => Some(inside(&self.dress.theme, Shape::Maximized, bar, area.size)),
            Fills::Zone(zone) => {
                let desk = self.desk_for(Some(known), name);
                let fills = self.splits_of(name, desk).area(area, zone);
                Some(inside(&self.dress.theme, Shape::Normal, bar, fills.size))
            }
            Fills::Nothing | Fills::Screen => place.frame.map(|frame| {
                let own = inside(&self.dress.theme, shape, bar, Size::from(frame));
                Size::from((own.w.min(room.w), own.h.min(room.h)))
            }),
        };
        toplevel.with_pending_state(|state| {
            state.bounds = Some(room);
            state.size = size;
            match fills {
                Fills::All => {
                    state.states.set(State::Maximized);
                }
                Fills::Zone(zone) => tiled(&mut state.states, Some(zone)),
                Fills::Nothing | Fills::Screen => {}
            }
        });
        area.loc.to_f64() + area.size.to_f64().downscale(2.0).to_point()
    }

    /// The window at `index` first shows, on `screen`, and is known
    /// again as `known` says: it fills what it filled, and goes back to
    /// where it was before that when it fills it no more.
    pub(super) fn settle_known(&mut self, index: usize, known: Known<'_>, screen: &Screen) {
        let place = known.place;
        let frame = place.frame.map(Size::from);
        let width =
            frame.map_or(self.framed[index].layout.frame.w, |frame: Size<i32, Logical>| frame.w);
        let before = Restore { at: self.corner_for(place, screen, width), frame };
        let shape = self.framed[index].layout.shape;
        match place.fills {
            _ if shape == Shape::Full => {}
            Fills::All => {
                // A program that drew the window maximized as it was
                // asked has it so already.
                if shape == Shape::Normal {
                    self.maximize_on(index, self.work_of(screen));
                }
                self.framed[index].restore = before;
            }
            Fills::Zone(zone) if shape == Shape::Normal => {
                self.snap_on(index, screen, zone);
                self.framed[index].restore = before;
                self.restore_group(index, place.group);
            }
            Fills::Zone(_) | Fills::Nothing | Fills::Screen => {}
        }
        if screen.0 != place.screen {
            // Its own screen is not there: it goes back when it is.
            let then = Rectangle::from_size(Size::from(place.screen_size));
            let desk = self.desk_for(Some(known), &place.screen);
            let home = Home {
                screen: place.screen.clone(),
                area: then,
                at: place.at.map(Point::from),
                desk,
            };
            self.framed[index].home = Some(home);
        }
    }

    /// Each window with a key, and where it is now. A window that is
    /// full screen, or on another screen than its own while that is
    /// away, has no place now: where it was before is what is kept of
    /// it.
    pub fn placed(&self) -> Vec<(Key, Option<Place>)> {
        let keyed =
            self.framed.iter().filter_map(|framed| Some((framed, places::key_of(&framed.window)?)));
        let keyed: Vec<_> = keyed.collect();
        // This is asked whenever a window is drawn anew, and most
        // desktops have no window with a key.
        if keyed.is_empty() {
            return Vec::new();
        }
        let screens = self.screens();
        let mut placed: Vec<(Key, Option<Place>)> = Vec::new();
        for (framed, key) in keyed {
            // A key is one window's: the first that has it.
            if placed.iter().any(|(other, _)| *other == key) {
                continue;
            }
            let area =
                screens.iter().find(|(name, _)| *name == framed.screen).map(|(_, area)| area);
            let Some(area) = area.filter(|_| !framed.full && framed.home.is_none()) else {
                placed.push((key, None));
                continue;
            };
            let fills = framed.fills();
            let (at, frame) = match fills {
                Fills::Nothing => (Some(framed.at), Some(framed.frame().size)),
                _ => (framed.restore.at, framed.restore.frame),
            };
            let place = Place {
                screen: framed.screen.clone(),
                screen_size: area.size.into(),
                desk: framed.desk,
                at: at.map(|at| (at - area.loc).into()),
                frame: frame.map(Into::into),
                fills,
                minimized: framed.minimized,
                group: self.kept_group(self.front_tab(&framed.window)),
                tab: self.kept_tab(&framed.window),
                above: TitleBar::of(&framed.window).above_by_person(),
                everywhere: framed.everywhere(),
            };
            placed.push((key, Some(place)));
        }
        placed
    }
}
