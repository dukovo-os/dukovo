// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small pictures of windows and desktops that desktopd has a panel
//! show, as a taskbar's previews and the overview do (`add_picture`,
//! `add_desktop_picture`).
//!
//! desktopd names the window and a box of the panel's surface, and windowd
//! draws the picture there, over the surface and under the panel's popups:
//! desktopd never has the pixels of a window. The pictures follow what they
//! are of with nothing asked of desktopd ([`crate::copies`]). They are a
//! part of what the surface's next commit brings.
//!
//! What cannot be shown is passed over, and is no error: a window may go
//! while desktopd asks for its picture.

use std::os::fd::OwnedFd;

use smithay::output::Output;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::backend::protocol::Argument;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size};
use window_protocols::shell::{LENGTH_MOST, PICTURES_MOST, WHOLE, surface};

use super::{Panel, Surfaces};
use crate::copies::{Asked, Copies, Of};
use crate::scene::{Onto, Piece};
use crate::shell::Shell;
use crate::windows::Windows;

/// A box of a panel's surface, as a request has it.
type Place = (i32, i32, u32, u32);

/// A picture in a panel.
#[derive(Clone, Debug)]
struct Pictured {
    of: Of,
    /// Its box, from the corner of the panel's surface.
    at: Rectangle<i32, Logical>,
    /// How much of it shows, of 1.
    strength: f32,
}

/// The pictures of a panel: those desktopd set, until and since the last
/// commit. A later one lies over an earlier one.
#[derive(Debug, Default)]
pub struct Pictures {
    pending: Vec<Pictured>,
    now: Vec<Pictured>,
}

/// The box `place` as a rectangle, if anything can show in it: a surface
/// is no larger than [`LENGTH_MOST`] and has nothing before its corner.
pub(super) fn box_of((x, y, width, height): Place) -> Option<Rectangle<i32, Logical>> {
    let most = LENGTH_MOST as i32;
    let length = |length: u32| (1..=LENGTH_MOST).contains(&length).then_some(length as i32);
    let size = (length(width)?, length(height)?);
    let near = [x, y].iter().all(|at| (-most..most).contains(at));
    near.then(|| Rectangle::new((x, y).into(), size.into()))
}

impl Pictures {
    /// Has one more from the next commit, if it can show.
    fn add(&mut self, of: Of, place: Place, strength: u32) {
        let Some(at) = box_of(place) else { return };
        if strength > 0 && self.pending.len() < PICTURES_MOST {
            let strength = strength.min(WHOLE) as f32 / WHOLE as f32;
            self.pending.push(Pictured { of, at, strength });
        }
    }

    /// The surface was committed.
    pub fn committed(&mut self) {
        self.now.clone_from(&self.pending);
    }

    /// Lets go of those of windows that are gone.
    fn refresh(&mut self, windows: &Windows) {
        let there = |pictured: &Pictured| match &pictured.of {
            Of::Window(window) => windows.framed(window).is_some(),
            Of::Desktop(_) | Of::Screen(_) => true,
        };
        self.pending.retain(there);
        self.now.retain(there);
    }

    /// Those that show in a surface of `size`, from the front to the back.
    fn shown(&self, size: Size<i32, Logical>) -> impl Iterator<Item = &Pictured> {
        let surface = Rectangle::from_size(size);
        self.now.iter().rev().filter(move |pictured| pictured.at.overlaps(surface))
    }
}

impl Panel {
    /// The copies its pictures are.
    fn asks(&self) -> impl Iterator<Item = Asked> {
        let shown = self.drawn_size().into_iter().flat_map(|size| self.pictures.shown(size));
        shown.map(|pictured| Asked::on(&self.screen, pictured.of.clone(), pictured.at.size))
    }

    /// Adds its pictures to `pieces`, from the front to the back, for a
    /// frame `onto` in which its corner is at the pixel `corner`.
    pub(super) fn picture_pieces(
        &self,
        copies: &Copies,
        (corner, onto): (Point<i32, Physical>, Onto),
        pieces: &mut Vec<Piece>,
    ) {
        let Some(size) = self.drawn_size() else { return };
        let zoom = onto.zoom();
        let surface = Rectangle::new(corner, size.to_physical_precise_round(zoom));
        pieces.extend(self.pictures.shown(size).filter_map(|pictured| {
            let from: Point<i32, Physical> = pictured.at.loc.to_physical_precise_round(zoom);
            let room = pictured.at.size.to_physical_precise_round(zoom);
            let asked = Asked::on(&self.screen, pictured.of.clone(), pictured.at.size);
            let lies = Rectangle::new(corner + from, room);
            copies.piece(&asked, lies, surface, (pictured.strength, onto.pictured()))
        }));
    }
}

impl Surfaces {
    /// The copies that the panels show on `screens`, as far as somebody can
    /// see them.
    pub fn asks(&self, screens: &[Output]) -> Vec<Asked> {
        let seen = |panel: &&Panel| screens.iter().any(|screen| panel.seen_on(screen));
        self.panels.iter().filter(seen).flat_map(Panel::asks).collect()
    }

    /// Lets go of the pictures of windows that are gone.
    pub(super) fn refresh_pictures(&mut self, windows: &Windows) {
        self.panels.iter_mut().for_each(|panel| panel.pictures.refresh(windows));
    }
}

impl Shell {
    /// Does what the request `opcode` with `args` asks of the pictures of
    /// the panel of `surface`, from its next commit.
    pub(super) fn set_pictures(
        &mut self,
        surface: &WlSurface,
        opcode: u16,
        args: &[Argument<ObjectId, OwnedFd>],
    ) {
        let Some(panel) = self.desktopd.surfaces.of_mut(surface) else { return };
        let (of, boxed) = match (opcode, args) {
            (surface::CLEAR_PICTURES, []) => return panel.pictures.pending.clear(),
            (surface::ADD_PICTURE, [Argument::Object(window), boxed @ ..]) => {
                (self.desktopd.windows.window(window).map(Of::Window), boxed)
            }
            (surface::ADD_DESKTOP_PICTURE, [Argument::Uint(desk), boxed @ ..]) => {
                (Some(Of::Desktop(*desk as usize)), boxed)
            }
            _ => return,
        };
        if let (
            Some(of),
            &[
                Argument::Int(x),
                Argument::Int(y),
                Argument::Uint(width),
                Argument::Uint(height),
                Argument::Uint(strength),
            ],
        ) = (of, boxed)
        {
            panel.pictures.add(of, (x, y, width, height), strength);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_of_no_size_or_one_that_no_surface_reaches_has_no_picture() {
        assert_eq!(box_of((5, -6, 7, 8)), Some(Rectangle::new((5, -6).into(), (7, 8).into())));
        assert!(box_of((0, 0, LENGTH_MOST, 1)).is_some());
        for none in [(0, 0, 0, 8), (0, 0, 8, 0), (0, 0, LENGTH_MOST + 1, 8), (0, 0, 8, u32::MAX)] {
            assert_eq!(box_of(none), None, "{none:?}");
        }
        assert_eq!(box_of((i32::MAX, 0, 8, 8)), None);
        assert_eq!(box_of((0, i32::MIN, 8, 8)), None);
    }

    #[test]
    fn a_panel_has_so_many_pictures_and_no_more_and_they_change_with_a_commit() {
        let mut pictures = Pictures::default();
        for desk in 0..PICTURES_MOST + 5 {
            pictures.add(Of::Desktop(desk), (0, 0, 8, 8), 2 * WHOLE);
        }
        pictures.add(Of::Desktop(0), (0, 0, 8, 8), 0);
        assert!(pictures.now.is_empty());
        pictures.committed();
        assert_eq!(pictures.now.len(), PICTURES_MOST);
        assert!(pictures.now.iter().all(|pictured| pictured.strength == 1.0));
        // The last lies in front.
        let first = pictures.shown((9, 9).into()).next().unwrap();
        assert_eq!(first.of, Of::Desktop(PICTURES_MOST - 1));
        pictures.pending.clear();
        assert_eq!(pictures.now.len(), PICTURES_MOST);
        pictures.committed();
        assert!(pictures.now.is_empty());
    }
}
