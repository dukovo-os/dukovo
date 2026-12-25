// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The icons of the apps for the title bars of their windows, which
//! desktopd is asked for and gives ([`crate::windows`], ADR 1260).

use std::os::fd::OwnedFd;

use smithay::desktop::Window;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::backend::protocol::Argument;
use smithay::wayland::seat::WaylandFocus;
use window_frame::AppIcon;
use window_protocols::shell::{ID_MOST, windows};

use super::super::pixels::InFile;
use super::super::{Fault, send, text_of};
use super::text;
use crate::shell::Shell;

/// How many bytes a pixel has.
const PIXEL: u32 = 4;

impl Shell {
    /// Has every window's title bar know the app it is of, before the title
    /// bars are drawn.
    pub fn name_apps(&mut self) {
        let anew = std::mem::take(&mut self.desktopd.owners_new);
        let owners = &self.desktopd.owners;
        let whose = |window: &Window| {
            let surface = window.wl_surface()?;
            owners.of_window(&surface).launcher()
        };
        self.windows.name_apps(anew, whose);
    }

    /// Asks desktopd for the icons that the title bars show and it was not
    /// asked for, if it is told of the windows. Until one is, they wait.
    pub fn ask_icons(&mut self) {
        let Some(list) = &self.desktopd.windows.object else { return };
        for (launcher, side) in self.windows.icons_to_ask() {
            let args = [text(&launcher), Argument::Uint(side)];
            send(&self.desktopd.display, list, windows::ICON_WANTED, args);
        }
    }

    /// Does the request `opcode` with `args`, which gives an app's icon or
    /// says that it has none.
    pub(super) fn take_icon(
        &mut self,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, OwnedFd>>,
    ) -> Result<(), Fault> {
        let mut args = args.into_iter();
        let Some(Argument::Str(Some(launcher))) = args.next() else { return Ok(()) };
        let launcher = text_of(&launcher, ID_MOST)?;
        let shows = match (opcode, args.next(), args.next()) {
            (windows::SET_ICON, Some(Argument::Uint(side)), Some(Argument::Fd(file))) => {
                let picture = InFile::new(file, (side, side), side.saturating_mul(PIXEL))?;
                let side = i32::try_from(side).unwrap_or(i32::MAX);
                // Before any pixel is read: only a size that was asked for
                // is held.
                if !self.windows.uses_icon(launcher, side) {
                    return Ok(());
                }
                let icon = AppIcon::new(side, picture.read()?);
                icon.is_some_and(|icon| self.windows.give_icon(launcher, icon))
            }
            _ => self.windows.no_icon(launcher),
        };
        self.changed.windows |= shows;
        Ok(())
    }
}
