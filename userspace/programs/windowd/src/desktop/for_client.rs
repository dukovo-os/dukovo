// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does for the person's AI clients (ADR 1271).
//!
//! **One rule.** Nothing is done for a client that the person did not say
//! yes to: on a card that windowd drew, for the very windows and values it
//! named, or before, when they chose not to be asked again about something
//! that may be loosened ([`Act::may_be_loosened`]). Neither desktopd nor
//! actionsd is believed about it. What was said yes to stands in
//! [`ForClients`] under a serial of windowd's own, which comes from the
//! counter that numbers the input events and so is none's. desktopd names
//! the serial and nothing else, and windowd does what stands there: all of
//! it or nothing, once, within [`GOOD_FOR`] of the yes.
//!
//! **What is never touched** is decided in one place, [`Shell::allows`],
//! which is asked before a card shows, while it shows, as it is answered and
//! right before the act: a window that is gone, private or elevated, a
//! dialog, such as a chooser of files, and a window with a private or an
//! elevated dialog. A card, a panel, the lock screen and the secure screen
//! are no windows here and have no number.
//!
//! **A hand on the pointer comes first.** An act nobody was asked about
//! ([`Yes::Before`]) comes at a moment the client chose, so it does nothing to
//! windows while a button is held, and nothing that puts another window under
//! the pointer until the hand has rested ([`Shell::meets_a_hand`]): the click
//! that is on its way would land there. The client hears that the person is
//! busy, and may try again.
//!
//! **How a call gets there.** desktopd offers commands as any app does.
//! windowd started both it and actionsd, so it makes the two ends of the
//! connection between them itself ([`Shell::join_the_desktop`]): neither has
//! a name that another program could take for its own.
//!
//! The table is empty while the session is locked, and after a Stop
//! ([`crate::consent`]). A client that did not get its way is told nothing
//! but that the system does not allow it. The log says why: "an AI client's
//! act was not done". The tests are in `tests/for_client.rs`.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use consent::{Act, DESKTOP, Desktop, plain};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::backend::protocol::Argument;
use smithay::utils::SERIAL_COUNTER;
use sysapi::time::{monotonic_ns, since_start};
use window_protocols::consent::object;
use window_protocols::shell::{Acted, manager};

use crate::manager::close;
use crate::presses::uppermost;
use crate::shell::Shell;
use crate::shell_protocol::serials::STARTS_MOST;
use crate::windows::Windows;
use crate::windows::desks::{self, Desk};
use crate::windows::layouts::Layout;

/// How long a serial is good: long enough for a busy machine to bring the
/// yes to desktopd, and too short for a person to have gone on to something
/// else.
pub const GOOD_FOR: Duration = Duration::from_secs(10);

/// The most serials that stand at once. A client waits for its answer before
/// it asks for more, so more than these are of clients that run in a circle.
pub const GIVEN_MOST: usize = 32;

/// How long the person has not pressed a key or a button before something
/// they were not asked about takes the keyboard from where they work.
const PAUSES_NS: u64 = 2_000_000_000;

/// How the person said yes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Yes {
    /// On a card, just now.
    OnCard,
    /// Before: they chose not to be asked again.
    Before,
}

/// Acts that the person said yes to and that were not done yet.
#[derive(Debug)]
struct Given {
    serial: u32,
    /// The client's number.
    client: u32,
    /// What it is called.
    name: String,
    acts: Vec<Act>,
    yes: Yes,
    /// When, on the clock that goes on while the machine sleeps.
    at: Duration,
}

/// What may be done for the AI clients now.
#[derive(Debug, Default)]
pub struct ForClients {
    given: Vec<Given>,
}

impl ForClients {
    /// The serial under which `acts` of the client `client`, called `name`,
    /// may be done from `now` on, or none while [`GIVEN_MOST`] stand.
    pub fn give(
        &mut self,
        (client, name): (u32, &str),
        acts: Vec<Act>,
        yes: Yes,
        now: Duration,
    ) -> Option<u32> {
        self.given.retain(|given| now.saturating_sub(given.at) <= GOOD_FOR);
        if self.given.len() >= GIVEN_MOST {
            return None;
        }
        let serial = u32::from(SERIAL_COUNTER.next_serial());
        let name = name.to_owned();
        self.given.push(Given { serial, client, name, acts, yes, at: now });
        Some(serial)
    }

    /// What may be done under `serial` at `now`. It is taken with the answer.
    fn take(&mut self, serial: u32, now: Duration) -> Option<Given> {
        let at = self.given.iter().position(|given| given.serial == serial)?;
        let given = self.given.swap_remove(at);
        Some(given).filter(|given| now.saturating_sub(given.at) <= GOOD_FOR)
    }

    /// The client `client` is gone: nothing more is done for it.
    pub fn forget(&mut self, client: u32) {
        self.given.retain(|given| given.client != client);
    }

    /// Nothing that was said yes to is done any more.
    pub fn empty(&mut self) {
        self.given.clear();
    }
}

/// The layout that a client names `layout`.
pub fn layout_of(layout: consent::Layout) -> Layout {
    match layout {
        consent::Layout::Halves => Layout::Halves,
        consent::Layout::TwoThirds => Layout::TwoThirds,
        consent::Layout::Columns => Layout::Columns,
        consent::Layout::Quarters => Layout::Quarters,
        consent::Layout::Stacked => Layout::Stacked,
        consent::Layout::Middle => Layout::Middle,
    }
}

/// Whether `windows` has a screen of the name `screen`.
fn has_screen(windows: &Windows, screen: &str) -> bool {
    windows.screens().iter().any(|(name, _)| name == screen)
}

/// The place in its screen's row of the desktop `desktop`, if it is there.
pub fn place_of(windows: &Windows, desktop: &Desktop) -> Option<usize> {
    let Desktop { screen, number } = desktop;
    let row = windows.desks().row(screen);
    row.place_of(*number).filter(|_| has_screen(windows, screen))
}

impl Shell {
    /// Gives actionsd and desktopd an end each of a connection of their own,
    /// if both are there. It is asked as either comes, so that the newer has
    /// a new one: the end of one that is gone says so to the other.
    pub fn join_the_desktop(&mut self) {
        if !self.consents.is_there() || !self.desktopd.is_there() {
            return;
        }
        // With no descriptor left the desktop's commands are not offered, and
        // everything else goes on.
        let (calls, serves) = match UnixStream::pair() {
            Ok(pair) => pair,
            Err(why) => {
                return self.desktopd.pass_over(&format!("no connection for AI clients: {why}"));
            }
        };
        let app = CString::new(DESKTOP).unwrap_or_default();
        let app = Argument::Str(Some(Box::new(app)));
        self.consents.tell(object::APP_CONNECTION, [app, Argument::Fd(calls.as_raw_fd())]);
        self.desktopd.tell(manager::CALLS, [Argument::Fd(serves.as_raw_fd())]);
    }

    /// Whether `acts` can be done for a client as things are, one after the
    /// other, and touch nothing that no client may touch.
    pub fn allows(&self, acts: &[Act]) -> bool {
        // How many desktops each screen has once the acts so far were done.
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        let opens = acts.iter().filter(|act| matches!(act, Act::OpenApp { .. })).count();
        opens <= STARTS_MOST && acts.iter().all(|act| self.allows_one(act, &mut counts))
    }

    fn allows_one<'a>(&self, act: &'a Act, counts: &mut BTreeMap<&'a str, usize>) -> bool {
        let windows = &self.windows;
        if !act.windows().iter().all(|number| windows.for_client(*number).is_some()) {
            return false;
        }
        match act {
            Act::Show { .. } | Act::Minimize { .. } | Act::Close { .. } => true,
            Act::MoveToDesktop { to, .. } | Act::SwitchDesktop { to } => {
                place_of(windows, to).is_some()
            }
            // A window that fills its screen lies in no place, and one that
            // another tab stands before lies where that one does.
            Act::Arrange { screen, windows: laid, .. } => {
                let lies = |number| {
                    windows.for_client(number).is_some_and(|it| !it.is_full() && !it.behind())
                };
                has_screen(windows, screen) && laid.iter().all(|number| lies(*number))
            }
            Act::NewDesktop { screen } => {
                let count =
                    counts.entry(screen).or_insert_with(|| windows.desks().row(screen).count());
                *count += 1;
                has_screen(windows, screen) && *count <= desks::MOST
            }
            // The card says a name as it is, so one that would have to be
            // written otherwise there is none.
            Act::NameDesktop { desktop, name } => {
                place_of(windows, desktop).is_some() && plain(name) == *name
            }
            Act::OpenApp { launcher } => self.desktopd.opens_for_client(launcher),
            Act::Lock
            | Act::SignOut
            | Act::Restart
            | Act::ShutDown
            | Act::PutOnClipboard { .. }
            | Act::ChoosePicture { .. } => true,
        }
    }

    /// The serial under which desktopd has `acts` done, which the person need
    /// not be asked about: none if the system does not allow them now.
    pub fn loosened(&mut self, client: u32, acts: Vec<Act>) -> Option<u32> {
        let consents = &self.consents;
        let may = consents.acting.name_of(client).is_some() && !consents.is_stopped();
        if !may || self.desktopd.may_start().is_err() || !self.allows(&acts) {
            return None;
        }
        let name = self.consents.acting.name_of(client)?.to_owned();
        self.consents.for_clients.give((client, &name), acts, Yes::Before, since_start())
    }

    /// Does what the person said yes to under `serial`, as desktopd asks, and
    /// tells it what came of that.
    pub fn act_for_client(&mut self, serial: u32) {
        let outcome = match self.consents.for_clients.take(serial, since_start()) {
            None => Err("its serial is not good, or no longer"),
            Some(_) if self.desktopd.may_start().is_err() => Err("the session is not in use"),
            Some(given) if !self.allows(&given.acts) => Err("it cannot be done any more"),
            Some(given) if given.yes == Yes::Before && self.meets_a_hand(&given.acts) => {
                return self.desktopd.say_acted(serial, Acted::Busy);
            }
            Some(given) => Ok(given),
        };
        let Given { acts, yes, name, client, .. } = match outcome {
            Ok(good) => good,
            Err(why) => {
                self.desktopd.pass_over(&format!("an AI client's act was not done: {why}"));
                return self.desktopd.say_acted(serial, Acted::Refused);
            }
        };
        if matches!(acts[..], [Act::ChoosePicture { .. }]) {
            // The person marks it themselves, which desktopd hears of once
            // they have: they said yes to nothing yet but to be asked.
            let whose = (client, &*name);
            let wants =
                yes == Yes::OnCard && self.consents.pictures.want(serial, whose, since_start());
            if !wants {
                self.desktopd.pass_over("a client that wants another picture gets none now");
                self.desktopd.say_acted(serial, Acted::Refused);
            }
            return;
        }
        for act in &acts {
            self.do_for_client(act, yes, &name);
        }
        let is_desktops = |act: &Act| {
            matches!(
                act,
                Act::NameDesktop { .. } | Act::Lock | Act::SignOut | Act::Restart | Act::ShutDown
            )
        };
        let done = if acts.iter().any(is_desktops) { Acted::Yours } else { Acted::Done };
        let opens = acts.into_iter().filter_map(|act| match act {
            Act::OpenApp { launcher } => Some(launcher),
            _ => None,
        });
        // An app opens where the person looks only where they just said so.
        self.desktopd.open_for_client(serial, opens.collect(), yes == Yes::OnCard, done);
        self.changed.windows = true;
    }

    /// Does `act`, which [`Shell::allows`] found good, for the client called
    /// `whose`. Of several, the one before may have closed what this is for:
    /// then nothing is done.
    fn do_for_client(&mut self, act: &Act, yes: Yes, whose: &str) {
        let of = |shell: &Shell, number| Some(shell.windows.for_client(number)?.window.clone());
        match act {
            Act::Show { window } => {
                if let Some(window) = of(self, *window) {
                    self.show_for_client(&window, yes);
                }
            }
            Act::Minimize { window } => {
                if let Some(window) = of(self, *window) {
                    self.windows.minimize(&window);
                    self.pass_on_for_client(yes);
                }
            }
            Act::Close { window } => {
                if let Some(window) = of(self, *window) {
                    close(self, &window);
                }
            }
            Act::MoveToDesktop { window, to } => {
                if let (Some(window), Some(desk)) = (of(self, *window), place_of(&self.windows, to))
                {
                    self.windows.move_to_desk(&window, &to.screen, desk);
                    self.pass_on_for_client(yes);
                }
            }
            Act::Arrange { screen, layout, windows } => {
                let windows: Vec<Window> =
                    windows.iter().filter_map(|number| of(self, *number)).collect();
                self.windows.arrange_these(screen, layout_of(*layout), &windows);
                self.pass_on_for_client(yes);
            }
            Act::NewDesktop { screen } => self.change_desks(screen, Desk::Append, None),
            Act::SwitchDesktop { to } => {
                if let Some(desk) = place_of(&self.windows, to) {
                    if self.may_take_keys(yes) {
                        self.change_desks(&to.screen, Desk::Show(desk), None);
                    } else {
                        self.show_desk(&to.screen, desk);
                    }
                }
            }
            Act::NameDesktop { desktop, name } => {
                if let Some(desk) = place_of(&self.windows, desktop) {
                    self.windows.call_desk(&desktop.screen, desk, name);
                }
            }
            Act::PutOnClipboard { text } => self.clipboard.copy_of_client(text, whose),
            // The apps are opened together, the picture is the person's to
            // mark, and the rest is not windowd's.
            Act::OpenApp { .. }
            | Act::Lock
            | Act::SignOut
            | Act::Restart
            | Act::ShutDown
            | Act::ChoosePicture { .. } => {}
        }
    }

    /// Whether an act to which the person said `yes` may take the keyboard
    /// from where they work: not while they type and were not asked, or what
    /// they type would go where they do not look for it. A card that has the
    /// keyboard keeps it however long they read, and whatever they said yes to
    /// before: the Enter that is to answer it would go to a window.
    fn may_take_keys(&self, yes: Yes) -> bool {
        let since = monotonic_ns().saturating_sub(PAUSES_NS);
        let is_at_work = self.clipboard.inputs.is_at_work_since(since);
        !self.cards.takes_keys() && (yes == Yes::OnCard || !is_at_work)
    }

    /// Whether one of `acts`, which nobody was asked about, has to wait for the
    /// person's hand: any that is for windows while a button is held, since a
    /// press under way is for what was there as it began; and, until the hand
    /// has rested for [`PAUSES_NS`], one that has another window lie under the
    /// pointer, where the next click would land.
    fn meets_a_hand(&self, acts: &[Act]) -> bool {
        let hand = &self.clipboard.inputs.hand;
        if hand.holds || self.clipboard.drags() {
            return acts.iter().any(is_for_windows);
        }
        let since = monotonic_ns().saturating_sub(PAUSES_NS);
        hand.last.is_some_and(|at| at > since) && acts.iter().any(|act| self.swaps_pointed(act))
    }

    /// Whether `act` can have another window lie under the pointer.
    fn swaps_pointed(&self, act: &Act) -> bool {
        let windows = &self.windows;
        let at = self.pointer_at();
        let under = uppermost(windows, at);
        let is_pointed_at = |window: &Window| {
            under.as_ref().is_some_and(|under| windows.root(under) == windows.root(window))
        };
        let points_on = |screen: &str| windows.screen_name_at(at).is_none_or(|on| on == screen);
        let comes = |desktop: &Desktop| {
            let shown = windows.shown_desk(&desktop.screen);
            points_on(&desktop.screen) && place_of(windows, desktop) != Some(shown)
        };
        match act {
            Act::Show { window } => windows.for_client(*window).is_some_and(|framed| {
                let shows = windows.shown_desk(framed.screen()) == framed.desk();
                let covers = || windows.family_covers(&framed.window, at);
                !is_pointed_at(&framed.window)
                    && ((!shows && points_on(framed.screen())) || covers())
            }),
            Act::Minimize { window } | Act::Close { window } => {
                windows.for_client(*window).is_some_and(|framed| is_pointed_at(&framed.window))
            }
            Act::MoveToDesktop { window, .. } => {
                windows.for_client(*window).is_some_and(|framed| {
                    is_pointed_at(&framed.window) || windows.family_covers(&framed.window, at)
                })
            }
            Act::Arrange { screen, .. } => points_on(screen),
            Act::SwitchDesktop { to } => comes(to),
            _ => false,
        }
    }

    /// Gives the keyboard to the next window if the one that has it shows no
    /// more, where an act to which the person said `yes` may. Else that one
    /// keeps it: what they type stays in the window they type it for.
    fn pass_on_for_client(&mut self, yes: Yes) {
        if self.may_take_keys(yes) {
            self.pass_on();
        }
    }

    /// Shows `window` on its desktop, in front of the others, and gives it
    /// the keyboard where it may have it.
    fn show_for_client(&mut self, window: &Window, yes: Yes) {
        if self.may_take_keys(yes) {
            return self.go_to(window);
        }
        let Some(framed) = self.windows.framed(window) else { return };
        let (screen, desk) = (framed.screen().to_owned(), framed.desk());
        self.show_desk(&screen, desk);
        self.windows.unminimize(window);
        self.windows.raise_family(window);
    }
}

/// Whether `act` is one for windows and desktops, which a hand that holds a
/// button may be moving.
const fn is_for_windows(act: &Act) -> bool {
    match act {
        Act::Show { .. }
        | Act::Minimize { .. }
        | Act::MoveToDesktop { .. }
        | Act::Arrange { .. }
        | Act::NewDesktop { .. }
        | Act::SwitchDesktop { .. }
        | Act::OpenApp { .. }
        | Act::Close { .. } => true,
        Act::NameDesktop { .. }
        | Act::PutOnClipboard { .. }
        | Act::ChoosePicture { .. }
        | Act::Lock
        | Act::SignOut
        | Act::Restart
        | Act::ShutDown => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOW: Act = Act::Show { window: 7 };

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn give(table: &mut ForClients, client: u32, now: Duration) -> Option<u32> {
        table.give((client, "Assistant"), vec![SHOW], Yes::OnCard, now)
    }

    #[test]
    fn a_serial_is_good_once_for_ten_seconds() {
        let mut table = ForClients::default();
        let [one, late] = [at(100), at(100)].map(|now| give(&mut table, 1, now).unwrap());
        let given = table.take(one, at(110)).unwrap();
        assert_eq!((given.acts, given.yes, &*given.name), (vec![SHOW], Yes::OnCard, "Assistant"));
        assert!(table.take(one, at(110)).is_none(), "it was used");
        assert!(table.take(late, at(110) + Duration::from_nanos(1)).is_none(), "it is late");
        assert!(table.take(late, at(100)).is_none(), "a late one is gone for good");
        assert!(table.take(0, at(100)).is_none(), "the serial of no event is none of these");
    }

    #[test]
    fn a_serial_is_no_events_and_no_other_clients() {
        let mut table = ForClients::default();
        let before = u32::from(SERIAL_COUNTER.next_serial());
        let [one, other] = [1, 2].map(|client| give(&mut table, client, at(1)).unwrap());
        let after = u32::from(SERIAL_COUNTER.next_serial());
        assert!(before != one && one != other && other != after);
        table.forget(1);
        assert!(table.take(one, at(1)).is_none(), "its client is gone");
        assert!(table.take(other, at(1)).is_some());
        let third = give(&mut table, 3, at(1)).unwrap();
        table.empty();
        assert!(table.take(third, at(1)).is_none());
    }

    #[test]
    fn a_full_table_gives_no_serial_until_one_is_used_or_late() {
        let mut table = ForClients::default();
        let given: Vec<u32> =
            (0..32).map(|client| give(&mut table, client, at(1)).unwrap()).collect();
        assert_eq!(give(&mut table, 1, at(1)), None);
        assert!(table.take(given[5], at(1)).is_some());
        assert!(give(&mut table, 1, at(1)).is_some());
        assert_eq!(give(&mut table, 1, at(11)), None);
        assert!(give(&mut table, 1, at(12)).is_some());
    }
}
