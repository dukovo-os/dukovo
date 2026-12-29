// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps of a picture that an AI client asked the person for, on the
//! screen ([`crate::consent::picture`]): the marking begins, what was marked
//! is taken, its card asks, and the person's word on it is done.
//!
//! The marking is the person's alone: [`Desktop::marks_on`] takes nothing from
//! what drives the desktop, an aid that presses for the person among it.

use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use sysapi::time::since_start;
use window_protocols::shell::Acted;

use super::Desktop;
use super::picturing::Whose;
use crate::cards::{Id, Owner, Place, Told};
use crate::link::Link;
use crate::scene::leave_out::{For, leaves};
use crate::screen_picture::Shown;
use crate::screen_picture::marking::Thing;
use crate::screen_picture::taking::Pixels;

/// What the reader says of a window that no client gets a picture of.
const NOT_FOR_IT: &str = "This window is in no picture for an AI client. Mark something else.";

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Goes on with the picture that the person is at, at `now_ns`, and tells
    /// desktopd of the calls that are over.
    pub(super) fn settle_asked_picture(&mut self, now_ns: u64) {
        let marks = self.shell.consents.pictures.marks();
        if self.picturing.for_client != marks {
            if marks {
                // The screens changed, or something else ended the marking.
                self.shell.consents.pictures.declined();
            } else {
                self.drop_marking();
            }
        }
        if let Some((client, sheet)) = self.shell.consents.pictures.next_to_show() {
            let id = self.shell.cards.ask(now_ns, Owner::Client(client), Place::Next, sheet);
            self.shell.cards.is_the_persons(id);
            self.shell.consents.pictures.shows_on(id);
        }
        if self.lets_picture()
            && let Some(name) = self.shell.consents.pictures.next_to_mark(since_start())
        {
            let says = format!("Mark what {name} gets");
            self.shell.reader.did(&says);
            self.mark_for_client();
        }
        self.tell_pictures_over(now_ns);
    }

    /// Has the person mark for the client whose turn it is.
    fn mark_for_client(&mut self) {
        let is_secret = self.shell.text_input.focused().is_some_and(|field| field.is_for_secrets());
        self.shell.windows.with_secret = self.shell.active().filter(|_| is_secret).cloned();
        let done = self.mark(self.shell.pointer_at(), Whose::Client);
        if self.picturing.for_client {
            self.shell.consents.pictures.marks_now();
        } else {
            self.shell.consents.pictures.declined();
        }
        self.say_failed(done);
    }

    fn tell_pictures_over(&mut self, now_ns: u64) {
        for over in self.shell.consents.pictures.take_over() {
            self.shell.desktopd.say_acted(over.serial, over.outcome);
            if let Some(card) = over.card {
                self.shell.cards.withdraw(self.shell.windows.dress(), now_ns, card);
                self.shell.changed.windows = true;
            }
        }
    }

    /// Whether the person who marks for a client may take `thing` of what
    /// `shown` has. The reader says it of a window that they may not.
    pub(super) fn client_may_have(&mut self, shown: &Shown, thing: Thing) -> bool {
        let Thing::Window(at) = thing else { return true };
        let left_out = leaves(&self.shell.windows, &shown.windows[at], For::Client);
        if left_out {
            self.shell.reader.did(NOT_FOR_IT);
        }
        !left_out
    }

    /// The person marked `thing` of what `shown` has for the client, or
    /// nothing.
    pub(super) fn marked_for_client(
        &mut self,
        marked: Option<(&Shown, Thing)>,
    ) -> Result<(), PixmanError> {
        let taken = match marked {
            None => None,
            Some((shown, thing @ Thing::Window(at))) if self.client_may_have(shown, thing) => {
                self.window_as_it_stood(shown, at)?.map(|pixels| (pixels, 0))
            }
            Some((_, Thing::Window(_))) => None,
            Some((shown, thing)) => shown.taken(thing),
        };
        let pictures = &mut self.shell.consents.pictures;
        match taken {
            Some((pixels, left_out)) => pictures.marked(pixels, left_out),
            None => pictures.declined(),
        }
        Ok(())
    }

    /// The window at `at` of the marking `shown`, as it was then and without
    /// its shadow, if it is still there.
    fn window_as_it_stood(
        &mut self,
        shown: &Shown,
        at: usize,
    ) -> Result<Option<Pixels>, PixmanError> {
        let window = shown.windows[at].clone();
        let taken = self.window_pixels(&window, For::Client, (Some(shown), false))?;
        Ok(taken.map(|(pixels, _)| pixels))
    }

    /// `told` became of the card `id` at `now_ns`. Returns whether it is one
    /// that shows a picture for a client.
    pub(super) fn asked_picture_told(&mut self, id: Id, told: Told) -> bool {
        let locked = self.locked;
        let consents = &mut self.shell.consents;
        let Some(sends) = consents.pictures.told((id, told), locked, since_start()) else {
            return false;
        };
        if let Some(sends) = sends {
            let outcome = if consents.send_picture(&sends) { Acted::Done } else { Acted::Refused };
            self.shell.desktopd.say_acted(sends.serial, outcome);
        }
        self.shell.changed.windows = true;
        true
    }
}
