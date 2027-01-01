// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person points at a color for a program that asked for one
//! ([`Eyedropper`], ADR 1274).
//!
//! It is a [`Stage`] as marking a picture is, so that the screens stand still
//! and every key and press is the eyedropper's. It ends with the color or
//! Escape, and by itself with the lock, with the window that the color is for
//! and with the program's request. `log desktop windowd` has a line that
//! begins with `capture:` for a program that is given none.

use input::abi::BTN_LEFT;
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use window_protocols::capture::Reason;

use super::Desktop;
use crate::capture::color::Wanted;
use crate::capture::picker::whose;
use crate::link::Link;
use crate::picture::Picture;
use crate::scene::leave_out::{For, leaves};
use crate::screen_picture::Stage;
use crate::screen_picture::eyedropper::{Asker, Does, Eyedropper, Still};

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Has the person point at the color that a program wants, if one does
    /// and they do not point yet.
    pub(super) fn settle_eyedropper(&mut self) {
        let Some(wanted) = self.shell.captures.color() else { return };
        if self.picturing.for_app.as_ref() == Some(&wanted.object) {
            return;
        }
        let wanted = wanted.clone();
        if !self.lets_picture() {
            return self.shell.captures.end_color(&wanted.object, Reason::NotNow);
        }
        if let Err(why) = self.point_for(&wanted) {
            self.shell.captures.end_color(&wanted.object, Reason::Failed);
            self.say_failed(Err(why));
        }
    }

    /// Has the screens stand still, as others may have them, for the person
    /// to point at what is `wanted`.
    fn point_for(&mut self, wanted: &Wanted) -> Result<(), PixmanError> {
        let on = self.screens.as_pictured();
        if on.is_empty() {
            self.shell.captures.end_color(&wanted.object, Reason::Failed);
            return Ok(());
        }
        let pictures = self.stills(&on, For::Others, false)?;
        let stills = on.iter().zip(pictures).map(|(on, pixels)| Still {
            on: *on,
            picture: Picture::of_screen(on.zoom, on.size, &pixels.bytes),
        });
        let (windows, desktopd) = (&self.shell.windows, &self.shell.desktopd);
        // A program is called what bundled says of it, or else what its
        // window belongs to.
        let named = self.shell.permissions.name_of(wanted.process).map(str::to_owned);
        let framed = windows
            .by_use()
            .into_iter()
            .find(|framed| framed.window.wl_surface().is_some_and(|own| own.id() == wanted.window));
        let of_window = || Some(whose(&desktopd.owners, framed?.window.toplevel()?));
        let name = named.or_else(of_window).unwrap_or_else(|| "A program".to_owned());
        let asker = Asker { name: &name, reason: &wanted.reason };
        let at = self.shell.pointer_at();
        let stills = stills.collect();
        let dropper = Eyedropper::new(windows.dress(), asker, stills, self.lies(), at);
        self.picturing.held_at = self.holds_pointer().then_some(at);
        self.picturing.for_app = Some(wanted.object.clone());
        self.shell.reader.did(&format!("Point at a color for {name}. {}", dropper.says()));
        self.picturing.stage = Some(Stage::Pointing(Box::new(dropper)));
        self.shell.changed.windows = true;
        Ok(())
    }

    /// What lies on the desktop, from the front to the back, and whether a
    /// picture for others has a plate for it.
    fn lies(&self) -> Vec<(Rectangle<i32, Logical>, bool)> {
        let windows = &self.shell.windows;
        // What notifications say is for the person alone.
        let banners = self.banners.areas().map(|area| (area, true));
        let over = self.over_windows().into_iter().map(|area| (area, false));
        let seen = windows.seen().into_iter();
        let seen = seen.map(|(framed, at)| (at, leaves(windows, &framed.window, For::Others)));
        banners.chain(over).chain(seen).collect()
    }

    /// The person points, if they do.
    #[cfg(test)]
    pub fn eyedropper(&self) -> Option<&Eyedropper> {
        match &self.picturing.stage {
            Some(Stage::Pointing(dropper)) => Some(dropper),
            _ => None,
        }
    }

    /// The key `code` went down while the person points, or goes on. With
    /// `says` the screen reader says the color that it leads to.
    pub(super) fn pointing_key(&mut self, time_ns: u64, code: u16, shift: bool, says: bool) {
        self.points_on(time_ns, |dropper| dropper.key(time_ns, code, shift), says);
    }

    /// The button `code` went down or up with the pointer where it is, while
    /// the person points.
    pub(super) fn pointing_button(&mut self, time_ns: u64, code: u16, pressed: bool) {
        let at = self.shell.pointer_at();
        let does = |dropper: &mut Eyedropper| {
            if pressed { dropper.pressed(time_ns, at) } else { dropper.released(at) }
        };
        if code == BTN_LEFT {
            self.points_on(time_ns, does, false);
        }
    }

    /// The pointer went to where it is while the person points.
    pub(super) fn pointing_moves(&mut self, time_ns: u64) {
        let at = self.shell.pointer_at();
        self.points_on(time_ns, |dropper| dropper.moved(at), false);
    }

    /// Does what follows from `input` to the eyedropper. With `says` the
    /// screen reader says the color that is pointed at then, as after a key.
    fn points_on(&mut self, time_ns: u64, input: impl FnOnce(&mut Eyedropper) -> Does, says: bool) {
        // A color is the person's to give, and no program's that acts for
        // them.
        if self.shell.clipboard.inputs.driven {
            return;
        }
        let Some(Stage::Pointing(dropper)) = &mut self.picturing.stage else { return };
        match input(dropper) {
            Does::Nothing => {}
            Does::Changed => {
                dropper.settle(self.shell.windows.dress());
                self.screens.stale();
            }
            Does::Goes(at) => {
                dropper.settle(self.shell.windows.dress());
                if says {
                    self.shell.reader.did(&dropper.says());
                }
                self.screens.stale();
                self.put(time_ns, at);
            }
            Does::Refuses => self.shell.reader.did("Hidden. No app is told this color."),
            Does::Takes(color) => {
                let says = format!("{}, taken", dropper.says());
                self.picturing.stage = None;
                if let Some(object) = self.picturing.for_app.take() {
                    self.shell.captures.give_color(&object, color);
                }
                self.shell.reader.did(&says);
                self.end_marking(time_ns);
            }
            Does::Leaves => {
                self.picturing.stage = None;
                if let Some(object) = self.picturing.for_app.take() {
                    self.shell.captures.end_color(&object, Reason::Canceled);
                }
                self.shell.reader.did("No color taken");
                self.end_marking(time_ns);
            }
        }
        self.settle();
    }
}
