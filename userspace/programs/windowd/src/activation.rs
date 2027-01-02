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
//! window of one: they are at work there, and a press in the desktop after
//! that changes nothing. An event from before they went is no reason for a
//! new token either.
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
//! in that program or the desktop, and shows behind otherwise.
//!
//! A program that runs already often takes the place of the one that is
//! started, which hands it what it was asked for and ends. So a start that the
//! person's input led to has a token too ([`Shell::token_of_start`]), which
//! the started program finds in its environment and hands over with the rest.
//! One start brings one window forward: the token goes with the first window
//! of the process that was started, and that window has no more of the start
//! once the token was named
//! ([`Desktopd::came`](crate::shell_protocol::Desktopd::came)). A start that
//! nobody pressed for, and one for an AI client, has none.
//!
//! What desktopd starts itself is what an app in a sandbox had opened, a file
//! or a link, with the token of the press that led to it. desktopd asks first
//! what that token is worth ([`Shell::opens_for`]): it has to be one that a
//! program of that very app was given, or another could sell its presses. The
//! token is spent with the answer, and the started program is given another
//! that is worth the same. A program that names none is held to the answer by
//! its bundle ([`Started::expect`](crate::shell_protocol::started::Started::expect)).
//! A program of the system's that names it is known by it for the launcher that
//! desktopd started.
//!
//! A menu of the desktop's keeps the keyboard when a window comes forward,
//! until it closes. Only the menu that the person chose the window in gives it
//! up ([`Forward::Chosen`]), as the notification center does for a press on a
//! notification.
//!
//! When a window does not come forward, `WAYLAND_DEBUG=1` in its program
//! shows the token's `set_serial`, if there was one, and the `activate`;
//! a token the window server does not know is ignored.
//!
//! [`Inputs::brought`]: crate::clipboard::input::Inputs::brought
//! [`Inputs::carries`]: crate::clipboard::input::Inputs::carries

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use smithay::delegate_xdg_activation;
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, Handle};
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
pub const LASTS_NS: u64 = LASTS.as_secs() * 1_000_000_000;

/// The most tokens of one program that are kept: a program has a use
/// for one or two at a time.
const MOST: usize = 16;

/// When a token was made, and whether it answers the person's input.
#[derive(Clone, Debug)]
struct Made {
    at_ns: u64,
    answers: bool,
    /// The menu of the desktop's that they did it in.
    menu: Option<WlSurface>,
}

impl Made {
    /// Whether the token is good for anything at `now_ns` still.
    fn lasts(&self, now_ns: u64) -> bool {
        now_ns.saturating_sub(self.at_ns) <= LASTS_NS
    }
}

/// How what desktopd starts for another program opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opens {
    /// Whether a press of the person's in that program led to it.
    pub pressed: bool,
    /// The token for the program that is started.
    pub token: String,
}

/// A token that a program named for a window of its own.
struct Token {
    data: XdgActivationTokenData,
    /// The program.
    by: Option<ClientId>,
    /// Whether the window is the one that a start waited for by this token.
    of_start: bool,
}

/// The token last named for a window that is not drawn yet. What it is worth
/// is told as the window shows: a slow program's may show long after, with the
/// person at work elsewhere.
#[derive(Default)]
struct Named(RefCell<Option<Token>>);

/// Where a token brings its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forward {
    /// In front, with the keyboard.
    First,
    /// In front, with the keyboard, which the menu that the person chose it
    /// in has still: they are done with that.
    Chosen,
    /// Behind the window the person works in.
    Behind,
}

impl Shell {
    /// How `window`, which shows for the first time, was asked to.
    pub fn first_shows(&mut self, window: &Window) -> Option<Forward> {
        let program = window.wl_surface().and_then(|surface| surface.client())?;
        let named = window.user_data().get::<Named>().and_then(|named| named.0.take());
        // Another start of the same bundle waits for a window of its own.
        let first = if named.as_ref().is_some_and(|named| named.of_start) {
            None
        } else {
            let who = &Peer::of(&program).who;
            let bundle = if let Kind::App(app) = &who.kind { Some(&*app.id) } else { None };
            self.desktopd.owners.started.first_of(who.process, bundle)
        };
        if let Some(token) = first.as_ref().and_then(|first| first.token.clone()) {
            self.activation.remove_token(&XdgActivationToken::from(token));
        }
        if let Some(Token { data, by, .. }) = named {
            return Some(self.brings(&data, by.as_ref(), monotonic_ns()));
        }
        Some(self.opens(&first?, &program.id(), monotonic_ns()))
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
            named.is_some_and(|named| named.as_ref().is_some_and(|named| answers(&named.data)));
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
    /// started as `first` says. One that ran already is started for once
    /// more, and the person may have pressed something in it since: the window
    /// is theirs then, whatever it was started for.
    fn opens(&self, first: &First, program: &ClientId, now_ns: u64) -> Forward {
        let inputs = &self.clipboard.inputs;
        let lasts = now_ns.saturating_sub(first.at_ns) <= LASTS_NS;
        let at_work_in_it = inputs.pressed_since(first.at_ns) == Some(program);
        // As it is for a token of a start ([`Shell::token_of_start`]).
        let counts_not =
            |other: &ClientId| other == program || Some(other) == self.desktopd.program();
        let at_work_elsewhere = || inputs.worked_elsewhere(first.at_ns, counts_not);
        if at_work_in_it || first.by_person && lasts && !at_work_elsewhere() {
            Forward::First
        } else {
            Forward::Behind
        }
    }

    /// Where the token of `data`, named by the program `by`, brings a
    /// window at `now_ns`.
    fn brings(&self, data: &XdgActivationTokenData, by: Option<&ClientId>, now_ns: u64) -> Forward {
        let Some(made) = data.user_data.get::<Made>() else { return Forward::Behind };
        let at_work_elsewhere = self.clipboard.inputs.worked_elsewhere(made.at_ns, |program| {
            Some(program) == data.client_id.as_ref() || Some(program) == by
        });
        if !made.answers || !made.lasts(now_ns) || at_work_elsewhere {
            return Forward::Behind;
        }
        // One who went on in the menu, as with an answer to another
        // notification, keeps it.
        let chose_last = !self.clipboard.inputs.is_at_work_since(made.at_ns);
        if chose_last && made.menu.is_some() && self.panel_with_keys() == made.menu.as_ref() {
            Forward::Chosen
        } else {
            Forward::First
        }
    }

    /// How the launcher `launcher` opens at `now_ns`, which desktopd is about
    /// to start for the bundle `app`, or for a program outside a sandbox
    /// without one, by the token `press`. The token is spent by that, whatever
    /// it was worth.
    pub fn opens_for(
        &mut self,
        handle: &Handle,
        launcher: &str,
        app: Option<&str>,
        press: &str,
        now_ns: u64,
    ) -> Opens {
        let press = XdgActivationToken::from(press.to_owned());
        let given = self.activation.data_for_token(&press).cloned();
        self.activation.remove_token(&press);
        let is_its = |program: &ClientId| {
            let data: Option<Arc<dyn ClientData>> = handle.get_client_data(program.clone()).ok();
            let peer = data.as_deref().and_then(|data| data.downcast_ref::<Peer>());
            peer.is_some_and(|peer| match (&peer.who.kind, app) {
                (Kind::App(its), Some(app)) => its.id == app,
                (Kind::Own, None) => true,
                _ => false,
            })
        };
        let given = given.filter(|data| data.client_id.as_ref().is_some_and(is_its));
        let pressed =
            given.as_ref().is_some_and(|data| self.brings(data, None, now_ns) != Forward::Behind);
        // A press in the program that asked, after this, is no work elsewhere:
        // a second click of the same finger.
        let made = Made { at_ns: now_ns, answers: pressed, menu: None };
        let token = self.make_token(given.and_then(|data| data.client_id), made);
        let first = First { by_person: pressed, at_ns: now_ns, token: Some(token.clone()) };
        self.desktopd.owners.started.expect(launcher, first);
        Opens { pressed, token }
    }

    /// The token by which the launcher `launcher` comes in front, which
    /// desktopd is about to start for the person's input in the desktop at
    /// `at_ns`.
    pub fn opens_here(&mut self, launcher: &str, at_ns: u64) -> String {
        let token = self.token_of_start(at_ns);
        let first = First { by_person: true, at_ns, token: Some(token.clone()) };
        self.desktopd.owners.started.expect(launcher, first);
        token
    }

    /// The token of a start that the person's input at `at_ns` led to. It
    /// counts as one that desktopd made: what they press there while the
    /// program starts is no work elsewhere.
    pub fn token_of_start(&mut self, at_ns: u64) -> String {
        let desktopd = self.desktopd.program().cloned();
        let menu = self.panel_with_keys().filter(|_| self.menu_has_keys()).cloned();
        self.make_token(desktopd, Made { at_ns, answers: true, menu })
    }

    /// A new token, as if the program `of` had `made` it so.
    fn make_token(&mut self, of: Option<ClientId>, made: Made) -> String {
        self.make_room(of.as_ref(), made.at_ns);
        let data = XdgActivationTokenData { client_id: of, ..XdgActivationTokenData::default() };
        data.user_data.insert_if_missing(|| made);
        String::from(self.activation.create_external_token(data).0.clone())
    }

    /// Forgets the tokens that are good no longer, and the oldest of
    /// `program`, or with none those that are of no program, until there is
    /// room for one more.
    fn make_room(&mut self, program: Option<&ClientId>, now_ns: u64) {
        let made = |data: &XdgActivationTokenData| data.user_data.get::<Made>().cloned();
        self.activation.retain_tokens(|_, data| made(data).is_some_and(|made| made.lasts(now_ns)));
        let own = self.activation.tokens().filter(|(_, data)| data.client_id.as_ref() == program);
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
        data.user_data.insert_if_missing(|| Made { at_ns, answers, menu: None });
        self.make_room(Some(program), at_ns);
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
        // The start that the token was for has come to its window.
        let who = surface.client().map(|client| Peer::of(&client).who.clone());
        let own = who.filter(|who| who.kind == Kind::Own).map(|who| who.process);
        let of_start = self.desktopd.came(&token, own, monotonic_ns());
        if self.windows.framed(&window).is_none() {
            let named = window.user_data().get_or_insert(Named::default);
            named.0.replace(Some(Token { data, by, of_start }));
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
            let now_ns = monotonic_ns();
            self.clipboard.inputs.brought(&program.id(), now_ns);
            self.acted_in(surface, now_ns);
        }
    }

    /// The person went to `window` with no press that its program is sent.
    pub fn went_to(&mut self, window: &Window) {
        if let Some(program) = window.wl_surface().and_then(|surface| surface.client()) {
            self.clipboard.inputs.went_to(&program.id(), monotonic_ns());
        }
    }

    /// Brings `window`, which has shown before, where `to` says. The person
    /// goes with it to the desktop that it is on: with the keyboard in it, it
    /// has to be seen. While a card has the keyboard none takes it from there,
    /// and a menu of the desktop's that they type in, or just opened, keeps it
    /// until it is closed, unless they chose the window in it.
    fn bring(&mut self, window: &Window, to: Forward) {
        if to != Forward::Behind && !self.cards.takes_keys() {
            if let Some(framed) = self.windows.framed(window) {
                let (screen, desk) = (framed.screen().to_owned(), framed.desk());
                self.show_desk(&screen, desk);
            }
            self.works_in_or_after_a_menu(window, to == Forward::Chosen);
        } else if self.active() != Some(window) {
            self.windows.unminimize(window);
            self.windows.comes_up(window);
            self.keep_in_front();
        }
    }

    /// Gives the keyboard to `window`, unless a menu of the desktop's has it
    /// that the person types in, or just opened, and did not choose the window
    /// in (`chosen`): then the window has it after.
    pub fn works_in_or_after_a_menu(&mut self, window: &Window, chosen: bool) {
        if !chosen && (self.menu_has_keys() || self.menu_is_to_have_keys()) {
            self.work_in(Some(window));
        } else {
            self.focus(Some(window));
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
