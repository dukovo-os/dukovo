// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which window comes forward because a program asks
//! (`xdg-activation-v1`, ADR 1040).
//!
//! The keyboard follows the person. A program that would bring a window
//! of its own forward names a token, and a token is good for the
//! keyboard only when it was made in answer to the person: with the
//! serial of a key or button event the token's program was sent in the
//! last second ([`Inputs::carries`]), as a copy to the clipboard is. A
//! token with any serial at all is as good within a second of an act of
//! the person's that reaches the program as no such event
//! ([`Inputs::brought`]): its global shortcut, a drop on its window, the
//! close button, or what their screen reader did for them. The token
//! may go to another program, as to one that is started to show a
//! file, so it stays good for [`LASTS`]. It is good once, and no longer
//! once the person pressed something in a third program, or went to a
//! window of one: they are at work there. An event from before they went
//! is no reason for a new token either.
//!
//! Every other token shows its window behind the one the person works
//! in, and leaves the keyboard where it is: a script's or a timer's
//! window can be found, and takes none of what the person types.
//!
//! A token named for a window that is not drawn yet says the same of its
//! first showing. A window whose program names none takes the keyboard as
//! it first shows, as the first window of a program the person started
//! from a terminal does.
//!
//! The first window of a program that desktopd had started, and that names
//! no token, is held to the start as to a token: it takes the keyboard if
//! the person's input led to the start and they pressed nothing since but
//! in that program, and shows behind otherwise.
//!
//! When a window does not come forward, `WAYLAND_DEBUG=1` in its program
//! shows the token's `set_serial`, if there was one, and the `activate`;
//! a token the window server does not know is ignored.
//!
//! [`Inputs::brought`]: crate::clipboard::input::Inputs::brought
//! [`Inputs::carries`]: crate::clipboard::input::Inputs::carries

use std::cell::RefCell;
use std::time::Duration;

use smithay::delegate_xdg_activation;
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};
use sysapi::time::monotonic_ns;

use crate::clients::{Kind, Peer, Who};
use crate::shell::Shell;
use crate::shell_protocol::started::First;

/// How long a token is good for: longer than a program takes to start
/// from a slow disk.
const LASTS: Duration = Duration::from_secs(30);

/// [`LASTS`] in nanoseconds, as the monotonic clock counts.
const LASTS_NS: u64 = LASTS.as_secs() * 1_000_000_000;

/// The most tokens of one program that are kept: a program has a use
/// for one or two at a time.
const MOST: usize = 16;

/// When a token was made, and whether it answers the person's input.
#[derive(Clone, Copy, Debug)]
struct Made {
    at_ns: u64,
    answers: bool,
}

impl Made {
    /// Whether the token is good for anything at `now_ns` still.
    fn lasts(self, now_ns: u64) -> bool {
        now_ns.saturating_sub(self.at_ns) <= LASTS_NS
    }
}

/// The token last named for a window that is not drawn yet, with the
/// program that named it. What it is worth is told as the window shows: a
/// slow program's may show long after, with the person at work elsewhere.
#[derive(Default)]
struct Named(RefCell<Option<(XdgActivationTokenData, Option<ClientId>)>>);

/// Where a token brings its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forward {
    /// In front, with the keyboard.
    First,
    /// Behind the window the person works in.
    Behind,
}

impl Shell {
    /// How `window`, which shows for the first time, was asked to.
    pub fn first_shows(&mut self, window: &Window) -> Option<Forward> {
        let program = window.wl_surface().and_then(|surface| surface.client())?;
        let who = &Peer::of(&program).who;
        let bundle = if let Kind::App(app) = &who.kind { Some(&*app.id) } else { None };
        let first = self.desktopd.owners.started.first_of(who.process, bundle);
        let named = window.user_data().get::<Named>().and_then(|named| named.0.take());
        if let Some((data, by)) = named {
            return Some(self.brings(&data, by.as_ref(), monotonic_ns()));
        }
        Some(self.opens(first?, &program.id(), monotonic_ns()))
    }

    /// Whether a sign-in brought `window`, which has not shown yet, to a
    /// desktop as the person left it: its program was started quietly, they
    /// have used none of its windows since, and it names no token that
    /// answers their input.
    pub fn comes_with_sign_in(&self, window: &Window) -> bool {
        let program = window.wl_surface().and_then(|surface| surface.client());
        let Some(program) = program.filter(|_| self.places.desks_stayed()) else { return false };
        let used = Peer::of(&program).was_used();
        let named = window.user_data().get::<Named>().map(|named| named.0.borrow());
        let answers = |data: &XdgActivationTokenData| {
            data.user_data.get::<Made>().is_some_and(|made| made.answers)
        };
        let asked =
            named.is_some_and(|named| named.as_ref().is_some_and(|(data, _)| answers(data)));
        self.is_of_quiet(window) && !used && !asked
    }

    /// Whether the program of `window` was started without the person asking
    /// for it, as at a sign-in or for an AI client's call.
    pub fn is_of_quiet(&self, window: &Window) -> bool {
        let program = window.wl_surface().and_then(|surface| surface.client());
        program.is_some_and(|program| match &Peer::of(&program).who {
            Who { kind: Kind::App(app), .. } => app.quiet,
            Who { process, .. } => self.desktopd.owners.started.is_quiet(*process),
        })
    }

    /// Where the first window of `program` opens at `now_ns`, which was
    /// started as `first` says.
    fn opens(&self, first: First, program: &ClientId, now_ns: u64) -> Forward {
        let lasts = now_ns.saturating_sub(first.at_ns) <= LASTS_NS;
        let pressed = self.clipboard.inputs.pressed_since(first.at_ns);
        let at_work_elsewhere = pressed.is_some_and(|pressed| pressed != program);
        if first.by_person && lasts && !at_work_elsewhere {
            Forward::First
        } else {
            Forward::Behind
        }
    }

    /// Where the token of `data`, named by the program `by`, brings a
    /// window at `now_ns`.
    fn brings(&self, data: &XdgActivationTokenData, by: Option<&ClientId>, now_ns: u64) -> Forward {
        let Some(made) = data.user_data.get::<Made>() else { return Forward::Behind };
        let at_work_elsewhere =
            self.clipboard.inputs.pressed_since(made.at_ns).is_some_and(|program| {
                Some(program) != data.client_id.as_ref() && Some(program) != by
            });
        if made.answers && made.lasts(now_ns) && !at_work_elsewhere {
            Forward::First
        } else {
            Forward::Behind
        }
    }

    /// Forgets the tokens that are good no longer, and the oldest of
    /// `program` until there is room for one more.
    fn make_room(&mut self, program: &ClientId, now_ns: u64) {
        let made = |data: &XdgActivationTokenData| data.user_data.get::<Made>().copied();
        self.activation.retain_tokens(|_, data| made(data).is_some_and(|made| made.lasts(now_ns)));
        let own =
            self.activation.tokens().filter(|(_, data)| data.client_id.as_ref() == Some(program));
        let mut own: Vec<_> =
            own.map(|(token, data)| (made(data).map(|made| made.at_ns), token.clone())).collect();
        own.sort_unstable_by_key(|(at_ns, _)| *at_ns);
        for (_, oldest) in own.iter().rev().skip(MOST - 1) {
            self.activation.remove_token(oldest);
        }
    }
}

impl XdgActivationHandler for Shell {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        let Some(program) = &data.client_id else { return false };
        let at_ns = monotonic_ns();
        let answers = data.serial.as_ref().is_some_and(|(serial, _)| {
            let inputs = &self.clipboard.inputs;
            let stayed = |since| inputs.pressed_since(since).is_none_or(|last| last == program);
            let event = inputs.carried_at(program, (*serial).into(), at_ns);
            event.is_some_and(stayed) || inputs.brought_at(program, at_ns).is_some_and(stayed)
        });
        data.user_data.insert_if_missing(|| Made { at_ns, answers });
        self.make_room(program, at_ns);
        true
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.activation.remove_token(&token);
        let Some(window) = self.window_with(&surface) else { return };
        let by = surface.client().map(|client| client.id());
        if self.windows.framed(&window).is_none() {
            let named = window.user_data().get_or_insert(Named::default);
            named.0.replace(Some((data, by)));
        } else {
            let to = self.brings(&data, by.as_ref(), monotonic_ns());
            self.bring(&window, to);
        }
    }
}

impl Shell {
    /// The person did something for the program of `surface` that reaches
    /// it as no key or button event.
    pub fn brought_to(&mut self, surface: &WlSurface) {
        if let Some(program) = surface.client() {
            self.clipboard.inputs.brought(&program.id(), monotonic_ns());
        }
    }

    /// The person went to `window` with no press that its program is sent.
    pub fn went_to(&mut self, window: &Window) {
        if let Some(program) = window.wl_surface().and_then(|surface| surface.client()) {
            self.clipboard.inputs.went_to(&program.id(), monotonic_ns());
        }
    }

    /// Brings `window`, which shows, where `to` says.
    fn bring(&mut self, window: &Window, to: Forward) {
        if to == Forward::First {
            self.focus(Some(window));
        } else if self.active() != Some(window) {
            self.windows.unminimize(window);
            self.windows.used(window);
            self.keep_in_front();
        }
    }

    /// Puts the window the person works in in front again, as it was
    /// before another came up.
    pub fn keep_in_front(&mut self) {
        if let Some(active) = self.active().cloned() {
            self.windows.used(&active);
        }
        self.changed.windows = true;
    }
}

delegate_xdg_activation!(Shell);
