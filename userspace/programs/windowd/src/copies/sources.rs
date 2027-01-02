// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the copies are drawn from.
//!
//! A window's copy is drawn from the pieces the window is drawn from on its
//! screen. One that is minimized or on another desktop has them as they
//! were when it last showed. A desktop's copy has its windows as they lie
//! over one another, and its picture behind them. The panels are not in it:
//! they are the screen's, whichever desktop shows.
//!
//! Of a window that is private a desktop's copy has a plain plate in the
//! frame's color, so that the person sees where it is and nobody what is in
//! it.

use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{Logical, Physical, Rectangle};
use window_frame::Colour;

use super::plan::Plan;
use super::{Asked, Of};
use crate::scene::leave_out::{Hides, hides};
use crate::scene::{self, Onto, Piece};
use crate::shell_protocol::wallpaper::Wallpapers;
use crate::windows::glaze::solid;
use crate::windows::{Framed, Windows};

/// What the copies are drawn from.
#[derive(Clone, Copy, Debug)]
pub struct Sources<'a> {
    /// The windows.
    pub windows: &'a Windows,
    /// The pictures behind them.
    pub wallpapers: &'a Wallpapers,
}

/// What there is to draw a copy from: as long as it is the same, the copy
/// is.
#[derive(Debug, PartialEq)]
pub struct Told {
    plan: Plan,
    /// The desktop's own color and that of a private window's plate, which
    /// no piece tells of.
    colors: [Colour; 2],
    pieces: Vec<(Id, CommitCounter, Rectangle<i32, Physical>)>,
}

/// What a copy shows, whatever it was asked for as. While that is the same it
/// changes a few times a second at the most, and what is another is another
/// copy, which no frame shows as the one before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// This window.
    Window(Window),
    /// The desktop of this lasting number ([`Row::numbers`]) of this screen,
    /// whose place in the row may be another by now, with these of its
    /// windows private.
    ///
    /// [`Row::numbers`]: crate::windows::desks::Row::numbers
    Desktop(Output, u32, Vec<Window>),
}

/// What of the desktop the copy of `framed` shows: its frame, or the screen
/// that it fills.
fn area_of(framed: &Framed) -> Rectangle<i32, Logical> {
    framed.shows_within().unwrap_or(framed.frame())
}

impl Sources<'_> {
    /// Whether `screen` is one of the desktop's.
    pub fn has(self, screen: &Output) -> bool {
        self.windows.space.outputs().any(|output| output == screen)
    }

    /// The colors of the ground and of a plate.
    fn colors(self) -> [Colour; 2] {
        let theme = self.windows.theme();
        [theme.ground, theme.inactive.fill.top.covering(u8::MAX)]
    }

    /// What a copy of `of` has where nothing is.
    pub fn ground(self, of: &Of) -> Color32F {
        match of {
            Of::Window(_) => Color32F::TRANSPARENT,
            Of::Desktop(_) | Of::Screen(_) => solid(self.colors()[0]),
        }
    }

    /// The desktop that the copy `asked` for is of, if it is of one: its
    /// screen, and its place in the row of that.
    fn desk(self, asked: &Asked) -> Option<(&Output, usize)> {
        match &asked.of {
            Of::Window(_) => None,
            Of::Desktop(desk) => Some((&asked.screen, *desk)),
            Of::Screen(screen) => Some((screen, self.windows.shown_desk(&screen.name()))),
        }
    }

    /// What the copy `asked` for shows and how it is drawn, or `None` if
    /// there is none: the window is gone or private, or there is no such
    /// desktop.
    pub fn plan(self, asked: &Asked) -> Option<(Subject, Plan)> {
        let zoom_of = |screen: &Output| screen.current_scale().fractional_scale();
        let (windows, zoom) = (self.windows, zoom_of(&asked.screen));
        let (subject, shows) = match &asked.of {
            Of::Window(window) => {
                let framed = windows.framed(window).filter(|_| !windows.private(window))?;
                (Subject::Window(window.clone()), (area_of(framed), framed.zoom().number()))
            }
            Of::Desktop(_) | Of::Screen(_) => {
                let (screen, desk) = self.desk(asked)?;
                let name = screen.name();
                let number = *windows.desks().row(&name).numbers().get(desk)?;
                let its = windows.of_desk(&name, desk).into_iter();
                let private = its.map(|framed| &framed.window).filter(|its| windows.private(its));
                let subject = Subject::Desktop(screen.clone(), number, private.cloned().collect());
                (subject, (windows.space.output_geometry(screen)?, zoom_of(screen)))
            }
        };
        Some((subject, Plan::of(shows, (asked.room, zoom))?))
    }

    /// Why some pictures leave out the windows that show in the copy `asked`
    /// for. A private one shows in none: it is a plate in the copy of its
    /// desktop.
    pub fn hides(self, asked: &Asked) -> Vec<Hides> {
        let hides = |window| hides(self.windows, window).filter(|why| *why != Hides::Private);
        match &asked.of {
            Of::Window(window) => hides(window).into_iter().collect(),
            Of::Desktop(_) | Of::Screen(_) => {
                let its = self.desk(asked).map(|(on, desk)| self.windows.of_desk(&on.name(), desk));
                its.into_iter().flatten().filter_map(|framed| hides(&framed.window)).collect()
            }
        }
    }

    /// What there is to draw the copy `asked` for from as `plan` says.
    ///
    /// # Errors
    ///
    /// As [`Sources::pieces`].
    pub fn told(
        self,
        renderer: &mut PixmanRenderer,
        asked: &Asked,
        plan: &Plan,
    ) -> Result<Told, PixmanError> {
        let pieces = self.pieces(renderer, asked, plan)?;
        let pieces = pieces.iter().map(|piece| piece.told_by(plan.fine())).collect();
        Ok(Told { plan: *plan, colors: self.colors(), pieces })
    }

    /// What the copy `asked` for is drawn from as `plan` says, from the
    /// front to the back.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces(
        self,
        renderer: &mut PixmanRenderer,
        asked: &Asked,
        plan: &Plan,
    ) -> Result<Vec<Piece>, PixmanError> {
        let (mut pieces, on, theme) = (Vec::new(), (plan.area, plan.onto()), self.windows.theme());
        match &asked.of {
            Of::Window(window) => {
                if let Some(framed) = self.windows.framed(window) {
                    scene::of_window(renderer, theme, framed, on, &mut pieces)?;
                }
            }
            Of::Desktop(_) | Of::Screen(_) => {
                let Some((screen, desk)) = self.desk(asked) else { return Ok(pieces) };
                for framed in self.windows.of_desk(&screen.name(), desk) {
                    if self.windows.private(&framed.window) {
                        pieces.push(self.plate(framed, on.1));
                    } else {
                        scene::of_window(renderer, theme, framed, on, &mut pieces)?;
                    }
                }
                let on = (screen, plan.area);
                self.wallpapers.pieces(renderer, on, (desk, None), plan.onto(), &mut pieces)?;
            }
        }
        Ok(pieces)
    }

    /// What is in the place of a private window.
    fn plate(self, framed: &Framed, onto: Onto) -> Piece {
        let [_, plate] = self.colors();
        Piece::Solid(SolidColorRenderElement::new(
            framed.ground().clone(),
            onto.rect(area_of(framed)),
            CommitCounter::default(),
            solid(plate),
            Kind::Unspecified,
        ))
    }
}
