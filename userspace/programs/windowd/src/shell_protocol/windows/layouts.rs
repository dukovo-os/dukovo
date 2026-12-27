// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What desktopd is told and asks of windows that lie side by side: the
//! group each is in ([`crate::windows::groups`]), which layouts suit a
//! screen, and whether its windows lie as they were arranged into one
//! ([`crate::windows::arrange`]).

use std::os::fd::OwnedFd;

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::Argument;
use smithay::reexports::wayland_server::backend::{Handle, ObjectId};
use window_protocols::shell::{self, window, windows};

use super::super::serials::Use;
use super::super::{screen_of, send};
use super::{Screen, Shown, Told};
use crate::shell::Shell;
use crate::windows::layouts::Layout;

/// What desktopd is told of a screen's layouts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Offer {
    output: ObjectId,
    /// Whether the windows lie as they were arranged.
    arranged: bool,
    /// The bits of the layouts that suit the screen.
    layouts: u32,
}

/// `layout` as desktopd names it.
fn named(layout: Layout) -> shell::Layout {
    match layout {
        Layout::Halves => shell::Layout::Halves,
        Layout::TwoThirds => shell::Layout::TwoThirds,
        Layout::Columns => shell::Layout::Columns,
        Layout::Quarters => shell::Layout::Quarters,
        Layout::Stacked => shell::Layout::Stacked,
        Layout::Middle => shell::Layout::Middle,
    }
}

impl Shown {
    /// Says which group the window is in, `group`, where that is another than
    /// was said. Nothing is said of a window that never was in one. Returns
    /// whether something was.
    pub(super) fn say_group(&mut self, display: &DisplayHandle, group: u32) -> bool {
        let Some(object) = self.object.as_ref().filter(|_| self.group != group) else {
            return false;
        };
        send(display, object, window::GROUP, [Argument::Uint(group)]);
        self.group = group;
        true
    }
}

impl Told {
    /// Says of each of `screens` which layouts suit it and whether its
    /// windows can be put back, where that is not what was said. Returns
    /// whether anything was.
    pub(super) fn say_arranged(
        &mut self,
        shell: &Shell,
        list: &ObjectId,
        screens: &[Screen],
    ) -> bool {
        let mut said = false;
        self.offers.retain(|told| screens.iter().any(|screen| screen.output == told.output));
        for Screen { output, name, area } in screens {
            let work = shell.windows.work_of(&(name.clone(), *area));
            let now = Offer {
                output: output.clone(),
                arranged: shell.windows.arranged(name),
                layouts: Layout::offered(work.size)
                    .into_iter()
                    .fold(0, |bits, layout| bits | named(layout).bit()),
            };
            if self.offers.contains(&now) {
                continue;
            }
            let args = [
                Argument::Object(output.clone()),
                Argument::Uint(u32::from(now.arranged)),
                Argument::Uint(now.layouts),
            ];
            send(&shell.desktopd.display, list, windows::ARRANGED, args);
            self.offers.retain(|told| told.output != *output);
            self.offers.push(now);
            said = true;
        }
        said
    }
}

impl Shell {
    /// Does the request `opcode` with `args` if it is one of the layouts'.
    pub(super) fn lay(
        &mut self,
        handle: &Handle,
        opcode: u16,
        args: &[Argument<ObjectId, OwnedFd>],
    ) {
        match (opcode, args) {
            (windows::ARRANGE, [Argument::Object(output), Argument::Uint(number)]) => {
                let layout = Layout::ALL.into_iter().find(|one| named(*one) as u32 == *number);
                // A later desktop may name one that there is not here.
                if (*number == 0 || layout.is_some())
                    && let Some(screen) = screen_of(handle, output)
                {
                    self.arrange(&screen, layout);
                }
            }
            (windows::SHOW_GROUP, &[Argument::Uint(group), Argument::Uint(serial)]) => {
                if self.person_carried()
                    || self.person_has(serial, Use::Request, "show windows side by side")
                {
                    self.show_group(group);
                    // What was typed after the key that led here is theirs.
                    self.held_keys_go();
                }
            }
            _ => {}
        }
    }
}
