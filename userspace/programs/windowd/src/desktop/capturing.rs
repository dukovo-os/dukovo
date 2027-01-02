// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures that apps capture (ADR 1274), drawn after the screens are.
//!
//! Each is for others to see, so it goes through
//! [`crate::scene::leave_out`]: what lies beneath a frame of glass too.

use std::error::Error;

use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::{Bind, Color32F};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::{Physical, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use window_frame::Shape;
use window_protocols::capture::{Pointer, Reason};

use super::{Desktop, shown};
use crate::capture::Source;
use crate::capture::drawing::{Changed, Drawing, Plane, Pointed};
use crate::link::Link;
use crate::scene::leave_out::{For, LeaveOut};
use crate::scene::{Onto, Piece, solid};
use crate::screen_picture::taking::{On, pieces_of, pointer_over};
use crate::screens::Pointing;

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Gives each capture its next frame at `now_ns`, if one is due and what
    /// it is of changed. `drew` says whether a frame of the screens was drawn.
    pub(super) fn capture_step(&mut self, now_ns: u64, drew: bool) {
        // What may not go on has ended before a pixel is drawn for it.
        self.settle_captures();
        let at = self.shell.pointer_at();
        for (object, source, pointer) in self.shell.captures.take_stale(now_ns, drew, at) {
            let (mut drawing, most) = self.shell.captures.take_drawing(&object);
            let changed = self.captured((&source, pointer), &mut drawing, most);
            self.shell.captures.drawn(now_ns, &object, drawing, changed);
        }
    }

    /// Ends the captures that may not go on, and those of what is gone: at
    /// once, also while their app takes no frames.
    pub(super) fn settle_captures(&mut self) {
        let (locked, front) = (self.locked, self.screens.front());
        self.shell.captures.settle(&self.shell.permissions, locked, front);
        let gone = self.shell.captures.sources().filter(|(.., source)| match source {
            Source::Window(surface) => self.captured_by(surface).is_none(),
            Source::Screen(name) | Source::Area(name, _) => self.captured_on(name).is_none(),
        });
        let gone: Vec<_> = gone.map(|(object, ..)| object.clone()).collect();
        for object in gone {
            self.shell.captures.end(&object, Reason::Gone);
        }
        // Nor is there a color for a window that closed, or for none.
        let color = self.shell.captures.color();
        let color = color.filter(|wanted| self.captured_by(&wanted.window).is_none());
        if let Some(object) = color.map(|wanted| wanted.object.clone()) {
            self.shell.captures.end_color(&object, Reason::Gone);
        }
    }

    /// The window whose own surface is `surface`.
    fn captured_by(&self, surface: &ObjectId) -> Option<&Window> {
        let is = |window: &&Window| window.wl_surface().is_some_and(|it| it.id() == *surface);
        self.shell.windows.by_use().into_iter().map(|framed| &framed.window).find(is)
    }

    /// Has `drawing` be `source` as it is by now, with the pointer as
    /// `wants` has it, in no more than `most` bytes: what of it changed, or
    /// none if nothing did.
    fn captured(
        &mut self,
        (source, wants): (&Source, Pointer),
        drawing: &mut Drawing,
        most: usize,
    ) -> Result<Changed, Box<dyn Error>> {
        let secret = self.shell.text_input.takes_secrets();
        // It is kept, so that a plate is the same one in the next frame.
        let leaves = match self.shell.captures.leaves.take() {
            Some(mut leaves) => {
                leaves.renew(&self.shell.windows, secret);
                leaves
            }
            None => LeaveOut::new(&self.shell.windows, For::Others, secret),
        };
        self.glaze_over(&leaves)?;
        // What is gone has ended before.
        let changed = match source {
            Source::Window(surface) => {
                let window = self.captured_by(surface).cloned().ok_or("its window is gone")?;
                self.captured_window(&window, &leaves, wants, (drawing, most))
            }
            Source::Screen(name) => {
                let on = self.captured_on(name).ok_or("its screen is gone")?;
                self.captured_screen((&on, None), &leaves, wants, (drawing, most))
            }
            Source::Area(name, area) => {
                let on = self.captured_on(name).ok_or("its screen is gone")?;
                self.captured_screen((&on, Some(*area)), &leaves, wants, (drawing, most))
            }
        };
        self.shell.captures.leaves = Some(leaves);
        changed
    }

    /// The screen of the name `name`.
    fn captured_on(&self, name: &str) -> Option<On> {
        let screens = self.shell.windows.screens();
        let (_, area) = screens.iter().find(|(named, _)| named == name)?;
        self.screens.as_pictured().into_iter().find(|on| on.area == *area)
    }

    /// The pointer as it lies over a picture of `on`, and where it is in it,
    /// as `wants` has it: in the picture, or beside it.
    fn captured_pointer(&mut self, on: &On, wants: Pointer) -> Result<Pointed, PixmanError> {
        let pointing = Pointing {
            at: self.shell.pointer_at(),
            shown: shown(self.own, &self.shell),
            picture: self.pointer_picture,
            turn: self.turn,
            own: &self.pictures,
        };
        match wants {
            Pointer::Hidden => Ok((None, None)),
            Pointer::Drawn => Ok((pointer_over(&mut self.renderer, &pointing, on)?, None)),
            Pointer::Beside => {
                let within = on.area.to_f64().contains(pointing.at);
                let tip = (pointing.at - on.area.loc.to_f64()).to_physical(on.zoom.number());
                Ok((None, within.then(|| tip.to_i32_floor::<i32>().into())))
            }
        }
    }

    /// `window` by itself, wherever it is and whatever covers it, or its
    /// plate.
    fn captured_window(
        &mut self,
        window: &Window,
        leaves: &LeaveOut,
        wants: Pointer,
        (drawing, most): (&mut Drawing, usize),
    ) -> Result<Changed, Box<dyn Error>> {
        let windows = &self.shell.windows;
        // `windows` has it, so it has a frame.
        let framed = windows.framed(window).ok_or(PixmanError::Unsupported)?;
        // The magnifier has the frame drawn larger, and is the person's alone.
        let (zoom, normal) = (windows.zoom_under(framed), framed.drawn().shape == Shape::Normal);
        let seen = if zoom == framed.zoom() {
            let frame = framed.drawn().frame;
            Rectangle::new((frame.x, frame.y).into(), (frame.w, frame.h).into())
        } else {
            Onto::new(framed.frame(), zoom.number()).rect(framed.frame())
        };
        let radius = if normal { windows.theme().zoomed(zoom).radius } else { 0 };
        let plate = leaves.plate_of(window);
        let pieces = match plate {
            Some(plate) => {
                let corner = (0, 0).into();
                vec![Piece::Own(plate.laid(&mut self.renderer, corner, zoom.number())?)]
            }
            None => pieces_of(&mut self.renderer, windows, framed, zoom)?,
        };
        let on = On { area: framed.frame(), zoom, size: seen.size.into() };
        // Over a window that covers this one, or that is left out, the
        // pointer is not in the picture.
        let at = self.shell.pointer_at();
        let under = windows.space.element_under(at).is_some_and(|(under, _)| under == window);
        let wants = if under && plate.is_none() { wants } else { Pointer::Hidden };
        let pointed = self.captured_pointer(&on, wants)?;
        let plane = Plane { seen, zoom, ground: Color32F::TRANSPARENT, radius };
        drawing.renew(&mut self.renderer, &pieces, plane, (pointed, most))
    }

    /// The screen `on`, or these pixels of it.
    fn captured_screen(
        &mut self,
        (on, part): (&On, Option<Rectangle<i32, Physical>>),
        leaves: &LeaveOut,
        wants: Pointer,
        (drawing, most): (&mut Drawing, usize),
    ) -> Result<Changed, Box<dyn Error>> {
        // An area is a picture of something on the screen, and the pointer
        // that marked it is not part of it.
        let wants = if part.is_some() { Pointer::Hidden } else { wants };
        let pointed = self.captured_pointer(on, wants)?;
        let whole = Rectangle::from_size(on.size.into());
        let seen = part.map_or(Some(whole), |part| part.intersection(whole));
        let seen = seen.ok_or(PixmanError::Unsupported)?;
        self.with_scene(leaves, |renderer, scene, _| {
            let ground = solid(scene.windows.theme().ground.covering(u8::MAX));
            let onto = scene.onto(on.area, on.zoom.number());
            let pieces = scene.pieces(renderer, on.area, onto)?;
            let plane = Plane { seen, zoom: on.zoom, ground, radius: 0 };
            Ok(drawing.renew(renderer, &pieces, plane, (pointed, most)))
        })?
    }
}
