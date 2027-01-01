// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picture of the screen that was taken last, while desktopd shows it
//! small at a corner (ADR 1317).
//!
//! It is on the clipboard by then, and its file is written once it goes from
//! there. The time is windowd's own, and so is the picture
//! ([`saving`](crate::screen_picture::saving) holds it), so that a desktopd
//! that ends or hangs costs nothing: the file is written when the time is
//! over. Where desktopd cannot show it, and while the session is locked, the
//! file is written at once. When a file comes late, look at
//! [`Desktop::is_shot_used`].

use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;

use super::Desktop;
use crate::link::Link;
use crate::screen_picture::saving::{Heard, Made};

/// How long it stands there.
const STANDS_NS: u64 = 5_000_000_000;

/// How long it does while a screen reader listens, which takes some ten seconds
/// to say what was taken and which key goes to the small picture.
const STANDS_HEARD_NS: u64 = 20_000_000_000;

/// How long it stays at the most once nobody uses it any more.
const AGAIN_NS: u64 = 1_500_000_000;

/// How long it stays in use, so that a pointer that rests there while the
/// person is away does not keep the file from the disk.
const MOST_NS: u64 = 120_000_000_000;

/// The picture that stands small on a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    number: u32,
    /// When it goes unless it is in use, and when it goes though it is, on the
    /// monotonic clock.
    until_ns: u64,
    most_ns: u64,
    /// Its file was asked for.
    is_saved: bool,
}

impl Standing {
    /// When it is due to go.
    pub fn due(&self) -> u64 {
        self.until_ns
    }
}

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// The thread that saves the pictures said `heard` at `now_ns`.
    pub fn picture_heard(&mut self, now_ns: u64, heard: Heard) {
        match heard {
            Heard::Copied(png) => self.copy_picture(png),
            Heard::Made(made) => self.stands(now_ns, &made),
            Heard::Written(number, path) => {
                self.shell.desktopd.tell_shot_saved(number, path.as_deref());
                self.settle();
            }
        }
    }

    /// Has desktopd show the picture `made` from `now_ns` on, in the place of
    /// the one before, whose file is written by then.
    fn stands(&mut self, now_ns: u64, made: &Made) {
        let number = made.number;
        self.picturing.standing = None;
        self.picturing.shot_was_given_keys = false;
        let screen = self.shell.windows.space.output_under(self.shell.pointer_at()).next().cloned();
        let shows = !self.locked
            && self.shell.desktopd.draws_shot_bar(now_ns)
            && screen.is_some_and(|screen| self.shell.desktopd.show_shot(&screen, made));
        if shows {
            let stands = if self.shell.reader.listens() { STANDS_HEARD_NS } else { STANDS_NS };
            self.picturing.standing = Some(Standing {
                number,
                until_ns: now_ns.saturating_add(self.shell.appearance.stays(stands)),
                most_ns: now_ns.saturating_add(MOST_NS),
                is_saved: false,
            });
            // The keys reach it as they do a card, and it goes in a moment.
            if let Some(keys) = self.shell.shortcuts.own.words("card", "Super+A") {
                self.shell.reader.did(&format!("{keys} goes to the small picture"));
            }
        } else {
            self.picturing.writes.push(number);
        }
        self.settle();
    }

    /// The person does something with the picture `number` that needs its file.
    pub(super) fn save_shot(&mut self, number: u32) {
        let standing = self.picturing.standing.as_mut();
        if let Some(standing) = standing.filter(|standing| standing.number == number)
            && !standing.is_saved
        {
            standing.is_saved = true;
            self.picturing.writes.push(number);
        }
    }

    /// Has the file of the small picture written as the session locks: the
    /// computer may sleep next, and nobody sees the picture.
    pub(super) fn save_standing(&mut self) {
        if let Some(standing) = self.picturing.standing {
            self.save_shot(standing.number);
        }
    }

    /// Has the file of the small picture written when the person begins to
    /// drag it: a window it is dropped on opens it there.
    pub(super) fn settle_shot_taken(&mut self) {
        if let Some(standing) = self.picturing.standing.filter(|its| !its.is_saved)
            && self.is_shot_dragged()
        {
            self.save_shot(standing.number);
        }
    }

    fn is_shot_dragged(&self) -> bool {
        let small = self.shell.desktopd.surfaces.shot_taken();
        let origin = self.shell.clipboard.drag_origin();
        small.zip(origin).is_some_and(|(small, origin)| small.has(origin))
    }

    /// Whether the person has the pointer or the keyboard on the small picture,
    /// a menu of it open, or drags it. A drag ends where the surface it began on goes.
    fn is_shot_used(&self) -> bool {
        let Some(small) = self.shell.desktopd.surfaces.shot_taken() else { return false };
        let on = self.shell.seat.get_pointer().and_then(|pointer| pointer.current_focus());
        let is_on = on.is_some_and(|on| small.has(&on));
        // A press on it has it have the keyboard too, which it gives back.
        let has_keys = self.picturing.shot_was_given_keys && self.shell.shot_has_keys();
        let is_used = is_on || has_keys || small.has_popup();
        !self.locked && (is_used || self.is_shot_dragged())
    }

    /// Puts the small picture away once its time is over at `now_ns`, and has
    /// its file written.
    pub(super) fn shot_stands_step(&mut self, now_ns: u64) {
        let Some(standing) = self.picturing.standing.filter(|its| its.until_ns <= now_ns) else {
            return;
        };
        if now_ns < standing.most_ns && self.is_shot_used() {
            let again_ns = self.shell.appearance.stays(AGAIN_NS);
            let until_ns = now_ns.saturating_add(again_ns).min(standing.most_ns);
            self.picturing.standing = Some(Standing { until_ns, ..standing });
            return;
        }
        self.save_shot(standing.number);
        self.picturing.standing = None;
        self.shell.desktopd.put_shot_away(standing.number);
        self.settle();
    }
}
