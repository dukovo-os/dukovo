// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A desktopd whose views the person drives by the keys and the fingers, for
//! the tests of both: it takes the desktop's keys, is told of the windows,
//! and shows a panel that has the keyboard.

use input::abi::{KEY_LEFTALT, KEY_LEFTMETA, KEY_X};
use window_protocols::client::{ShellKeys, ShellPressed, ShellTold, ShellWindows};
use window_protocols::shell::{Key, Phase};
use window_test::panels::{Backdrop, Ink, Keyboard, Layer};
use window_test::{Client, Heard};

use super::{Desk, corner};
use crate::shell_protocol::HANGS_NS;
use crate::tests::desks::{active, chord};
use crate::tests::desktopd::titled;
use crate::tests::{Program, World};

/// A key as desktopd is sent it: which, what became of it, and its number.
pub(super) type Sent = (Key, Phase, i32);

/// A desktop with such a desktopd, and windows on it.
pub(super) struct Driven {
    pub(super) world: World,
    /// The windows' programs, the one used last at the end.
    pub(super) programs: Vec<Program>,
    pub(super) desk: Desk,
    pub(super) windows: ShellWindows,
    pub(super) keys: ShellKeys,
}

impl Driven {
    /// One with a window for each of `titles`, which are used in their order,
    /// on the desktop that `world` is.
    pub(super) fn on(mut world: World, titles: &[&'static str]) -> Driven {
        let programs = titles.iter().map(|title| titled(&mut world, title)).collect();
        let desk = Desk::on(&mut world);
        let (windows, keys) = desk.does(&mut world, |client| {
            let shell = client.desktop()?;
            Ok((shell.windows()?, shell.keys()?))
        });
        let mut driven = Driven { world, programs, desk, windows, keys };
        driven.answers();
        driven
    }

    /// One with windows on one screen.
    pub(super) fn with(titles: &[&'static str]) -> Driven {
        Driven::on(World::one_screen(), titles)
    }

    /// Has desktopd answer whether it runs, wherever it is asked.
    pub(super) fn answers(&mut self) {
        self.desk.does(&mut self.world, |client| {
            client.caught_up()?;
            let shell = client.desktop()?;
            for told in shell.told() {
                if let ShellTold::Ping(serial) = told {
                    shell.pong(serial)?;
                }
            }
            client.caught_up()
        });
    }

    /// The keys that desktopd was sent since this was last asked. It does not
    /// answer whether it runs.
    pub(super) fn pressed(&mut self) -> Vec<ShellPressed> {
        self.desk.does(&mut self.world, Client::caught_up);
        self.keys.pressed()
    }

    /// Those, as they are told apart, with whether it runs answered.
    pub(super) fn sent(&mut self) -> Vec<Sent> {
        self.answers();
        self.pressed().iter().map(|key| (key.key, key.phase, key.number)).collect()
    }

    /// The serial of a key of desktopd's own that the person presses.
    pub(super) fn serial(&mut self) -> u32 {
        chord(&mut self.world, &[KEY_LEFTMETA], KEY_X);
        self.pressed().pop().unwrap().serial
    }

    /// Has `milliseconds` pass.
    pub(super) fn pass(&mut self, milliseconds: u64) {
        crate::tests::moving::pass(&mut self.world, milliseconds);
    }

    /// Has as much time pass as desktopd may take to answer.
    pub(super) fn hangs(&mut self) {
        self.pass(HANGS_NS / 1_000_000 + 10);
    }

    /// Alt goes down or up.
    pub(super) fn alt(&mut self, down: bool) {
        self.world.key(KEY_LEFTALT, down);
    }

    /// Has desktopd show a panel that asks for the keyboard for the key of
    /// `serial`, and returns its number.
    pub(super) fn shows_panel(&mut self, serial: u32) -> usize {
        self.desk.does(&mut self.world, move |client| {
            let panel = client.make_panel(0, Layer::Top, corner((200, 300)))?;
            client.behave_panel(panel, Keyboard::OnDemand, Backdrop::None, true)?;
            client.commit_panel(panel)?;
            client.panel_takes_keys(panel, Some(serial))?;
            client.draw_panel(panel, Ink::Pattern(2))?;
            Ok(panel)
        })
    }

    /// Whether a panel of desktopd's has the keyboard.
    pub(super) fn panel_has_keys(&mut self) -> bool {
        self.desk.does(&mut self.world, Client::keyboard_on_panel).is_some()
    }

    /// The window server's number of the window at place `at` of those that
    /// were opened.
    pub(super) fn number(&mut self, at: usize) -> u64 {
        self.answers();
        self.windows.list().windows[at].id
    }

    /// The place of the program in whose window the person works.
    pub(super) fn works_in(&mut self) -> Option<usize> {
        self.world.settle();
        (0..self.programs.len()).find(|&at| active(&mut self.world, &self.programs[at]))
    }

    /// The keys that the program at `at` was sent since this was last asked,
    /// each with whether it went down.
    pub(super) fn typed(&mut self, at: usize) -> Vec<(u16, bool)> {
        keys_of(&mut self.world, &self.programs[at])
    }

    /// Those that desktopd's panel was sent.
    pub(super) fn typed_on_panel(&mut self) -> Vec<(u16, bool)> {
        keys_of(&mut self.world, &self.desk.program)
    }

    /// Whether windowd's own list of the windows shows.
    pub(super) fn lists(&self) -> bool {
        self.world.desktop.shows_a_panel()
    }
}

/// Everything that `program` was told since this was last asked.
pub(super) fn heard_by(world: &mut World, program: &Program) -> Vec<Heard> {
    world.settle();
    world.ask(program, |client| {
        client.caught_up().unwrap();
        client.take_heard()
    })
}

/// The keys that `program` was sent since this was last asked.
fn keys_of(world: &mut World, program: &Program) -> Vec<(u16, bool)> {
    let heard = heard_by(world, program);
    let key = |heard: &Heard| match heard {
        Heard::Key { code, pressed } => Some((*code as u16, *pressed)),
        _ => None,
    };
    heard.iter().filter_map(key).collect()
}
