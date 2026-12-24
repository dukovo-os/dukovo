// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd does for desktopd (`dukovo_shell_v1`, ADR 1202): who is
//! offered it, how the session is told, and which requests a serial of the
//! person's input lets.

use std::os::unix::net::UnixStream;
use std::sync::Arc;

use display::screen_link::Says;
use input::abi::{KEY_A, KEY_ENTER, KEY_ESC, KEY_LEFTMETA, KEY_UP, KEY_X};
use window_protocols::client::{
    Shell, ShellKeys, ShellList, ShellPressed, ShellSession, ShellTold as Told, ShellWindow,
    ShellWindows,
};
use window_protocols::shell::Key;
use window_test::Heard;

use super::desks::{active, chord};
use super::who::app;
use super::{PERSON, Program, World};
use crate::clients::{Kind, Serves, Who};
use crate::desktop_program::{HUNG_NS, STARTS_WITHIN_NS};
use crate::starts::MINUTE_NS;

/// The global desktopd binds.
const GLOBAL: &str = "dukovo_shell_manager_v1";

/// desktopd, as a test program speaks for it.
pub(super) struct Desktopd {
    pub(super) program: Program,
    pub(super) shell: Arc<Shell>,
    pub(super) windows: ShellWindows,
    pub(super) keys: ShellKeys,
}

/// Starts a desktopd that has asked for nothing yet.
pub(super) fn started(world: &mut World) -> Program {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process: 0, kind: Kind::Own };
    world.desktop.take_in_started(ours, who, Serves::Desktop).unwrap();
    Program::on(theirs)
}

impl Desktopd {
    pub(super) fn on(world: &mut World) -> Desktopd {
        let program = started(world);
        let shell = world.ask(&program, |client| client.is_the_desktop().unwrap());
        let (windows, keys) = (shell.windows().unwrap(), shell.keys().unwrap());
        let desktopd = Desktopd { program, shell, windows, keys };
        desktopd.catches_up(world);
        desktopd
    }

    /// Has the desktop do what it asked for, and hears what it said.
    pub(super) fn catches_up(&self, world: &mut World) {
        world.ask(&self.program, |client| client.caught_up().unwrap());
        world.settle();
        world.ask(&self.program, |client| client.caught_up().unwrap());
    }

    /// Whether the desktop ended its connection.
    pub(super) fn is_ended(&self, world: &mut World) -> bool {
        world.ask(&self.program, |client| client.caught_up().is_err())
    }

    /// What it was told since this was last asked, but for the pings, which
    /// it answers.
    pub(super) fn told(&self, world: &mut World) -> Vec<Told> {
        self.catches_up(world);
        let mut told = self.shell.told();
        told.retain(|told| match told {
            Told::Ping(serial) => {
                self.shell.pong(*serial).unwrap();
                false
            }
            _ => true,
        });
        self.catches_up(world);
        told
    }

    /// The windows as it was told them.
    pub(super) fn list(&self, world: &mut World) -> Arc<ShellList> {
        self.catches_up(world);
        self.windows.list()
    }

    /// The window at place `at` of those.
    pub(super) fn window(&self, world: &mut World, at: usize) -> ShellWindow {
        self.list(world).windows[at].clone()
    }

    /// The keys it was sent since this was last asked, with the pings
    /// answered.
    pub(super) fn pressed(&self, world: &mut World) -> Vec<ShellPressed> {
        self.told(world);
        self.keys.pressed()
    }

    /// The serial of a key of its own that the person presses. The keys it
    /// was sent before are passed over.
    pub(super) fn serial(&self, world: &mut World) -> u32 {
        self.pressed(world);
        chord(world, &[KEY_LEFTMETA], KEY_X);
        let pressed = self.pressed(world);
        assert_eq!(pressed.iter().map(|pressed| pressed.key).collect::<Vec<_>>(), [Key::OrbMenu]);
        pressed[0].serial
    }
}

/// A program of the person's own with a window of 320 by 200, whose title
/// is `title`.
pub(super) fn titled(world: &mut World, title: &'static str) -> Program {
    let program = world.program();
    shows(world, &program, title);
    program
}

/// Has `program` show such a window.
pub(super) fn shows(world: &mut World, program: &Program, title: &'static str) {
    world.show(program, (320, 200), 7);
    world.ask(program, move |client| client.title(title).unwrap());
    world.settle();
}

#[test]
fn the_desktopd_windowd_started_is_offered_the_global_and_no_other_program() {
    let mut world = World::one_screen();
    let programs = [
        (started(&mut world), true),
        (world.program(), false),
        (world.program_as(Kind::Elevated), false),
        (world.program_as(app("org.dukovo.desktopd")), false),
        (world.reader(), false),
    ];
    for (at, (program, offered)) in programs.iter().enumerate() {
        let heard = world.ask(program, |client| {
            client.caught_up().unwrap();
            client.offered()
        });
        assert_eq!(heard.iter().any(|name| name == GLOBAL), *offered, "{at}");
    }
}

#[test]
fn a_second_list_of_the_windows_or_of_the_keys_ends_the_connection() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let _windows = desktopd.shell.windows().unwrap();
    assert!(desktopd.is_ended(&mut world));
    let desktopd = Desktopd::on(&mut world);
    let _keys = desktopd.shell.keys().unwrap();
    assert!(desktopd.is_ended(&mut world));
}

#[test]
fn a_list_that_was_let_go_of_is_made_again_and_told_whole() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let Desktopd { program, shell, windows, keys } = Desktopd::on(&mut world);
    drop(windows);
    let windows = shell.windows().unwrap();
    let desktopd = Desktopd { program, shell, windows, keys };
    assert_eq!(desktopd.window(&mut world, 0).title, "Letter");
}

#[test]
fn a_desktopd_that_takes_the_place_of_one_that_is_there_still_is_the_one_that_is_told() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let before = Desktopd::on(&mut world);
    let serial = before.serial(&mut world);
    let batches = before.windows.batches();
    let desktopd = Desktopd::on(&mut world);
    let window = desktopd.window(&mut world, 0);
    assert_eq!(window.title, "Letter");
    // What the one of before asks for is not done, and it is told nothing.
    before.windows.close(window.id, serial).unwrap();
    before.windows.minimize(window.id).unwrap();
    before.catches_up(&mut world);
    assert_eq!(desktopd.window(&mut world, 0), window);
    assert_eq!(before.windows.batches(), batches);
    assert_eq!(before.pressed(&mut world), []);
    desktopd.serial(&mut world);
    assert_eq!(before.keys.pressed(), []);
}

#[test]
fn the_session_is_told_at_once_and_when_it_changes() {
    let mut world = World::one_screen();
    world.desktop.session_is_new(true);
    let desktopd = Desktopd::on(&mut world);
    let session =
        |locked, new| Told::Session(ShellSession { locked, front: true, new, signing_out: false });
    assert_eq!(desktopd.told(&mut world), [session(false, true)]);
    let now = world.now();
    world.desktop.lock(true, now);
    assert_eq!(desktopd.told(&mut world), [session(true, true)]);
    world.desktop.lock(false, now);
    assert_eq!(desktopd.told(&mut world), [session(false, true)]);
    // The one that takes its place opens nothing with the session.
    drop(desktopd);
    world.settle();
    let desktopd = Desktopd::on(&mut world);
    assert_eq!(desktopd.told(&mut world), [session(false, false)]);
}

/// Whether desktopd was last told that the session signs out, if it was
/// told of the session.
fn signs_out(desktopd: &Desktopd, world: &mut World) -> Option<bool> {
    let told = desktopd.told(world).into_iter().rev();
    let mut told = told.filter_map(|told| match told {
        Told::Session(session) => Some(session.signing_out),
        _ => None,
    });
    told.next()
}

#[test]
fn a_sign_out_is_told_whoever_asked_for_it_and_taken_back_when_it_is_canceled() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    assert_eq!(signs_out(&desktopd, &mut world), Some(false));
    // The person cancels it on the sheet.
    let now = world.now();
    world.desktop.sign_out(now, false);
    assert_eq!(signs_out(&desktopd, &mut world), Some(true));
    world.desktop.sign_out_step(now + MINUTE_NS);
    assert_eq!(signs_out(&desktopd, &mut world), None, "the sheet shows and it goes on");
    world.tap(KEY_ESC);
    assert_eq!(signs_out(&desktopd, &mut world), Some(false));
    // The lock ends it, and one that is forced ends with the session.
    let now = world.now();
    world.desktop.sign_out(now, false);
    world.desktop.lock(true, now);
    assert_eq!(signs_out(&desktopd, &mut world), Some(false));
    world.desktop.sign_out(now, true);
    assert_eq!(signs_out(&desktopd, &mut world), Some(true));
}

#[test]
fn a_sign_out_goes_on_once_the_person_signs_out_all_the_same() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let now = world.now();
    world.desktop.sign_out(now, false);
    world.desktop.sign_out_step(now + MINUTE_NS);
    world.tap(KEY_UP);
    world.tap(KEY_ENTER);
    assert_eq!(world.desktop.take_says(), [Says::SignOutHeld, Says::SignOutReady]);
    assert_eq!(signs_out(&desktopd, &mut world), Some(true));
    world.desktop.lock(true, now);
    assert_eq!(signs_out(&desktopd, &mut world), Some(true));
}

#[test]
fn desktopd_is_asked_whether_it_runs_at_each_press_that_goes_to_it_and_once_a_minute() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let pings = |world: &mut World| {
        desktopd.catches_up(world);
        let told = desktopd.shell.told();
        let pings = told.iter().filter_map(|told| match told {
            Told::Ping(serial) => Some(*serial),
            _ => None,
        });
        let pings: Vec<u32> = pings.collect();
        for ping in &pings {
            desktopd.shell.pong(*ping).unwrap();
        }
        desktopd.catches_up(world);
        pings.len()
    };
    world.show(&desktopd.program, (320, 200), 7);
    assert_eq!(pings(&mut world), 0);
    world.key(KEY_A, true);
    assert_eq!(pings(&mut world), 1);
    world.key(KEY_A, false);
    assert_eq!(pings(&mut world), 0, "a release is no press");
    world.click(512, 384);
    assert_eq!(pings(&mut world), 1);
    // The keys and the presses of another's window are not its.
    let _program = titled(&mut world, "Letter");
    world.tap(KEY_A);
    assert_eq!(pings(&mut world), 0);
    let now = world.now();
    world.desktop.look_at_desktopd(now);
    assert_eq!(pings(&mut world), 0, "it was asked less than a minute before");
    world.desktop.look_at_desktopd(now + MINUTE_NS);
    assert_eq!(world.desktop.desktopd_owes_since(), Some(now + MINUTE_NS));
    world.desktop.look_at_desktopd(now + 3 * MINUTE_NS);
    assert_eq!(pings(&mut world), 1, "one ping is under way at a time");
    assert_eq!(world.desktop.desktopd_owes_since(), None);
}

#[test]
fn a_desktopd_that_was_started_owes_its_first_word_until_it_binds_its_manager() {
    let mut world = World::one_screen();
    let now = world.now();
    world.desktop.desktopd_starts(now);
    let program = started(&mut world);
    // It may connect and do nothing more.
    world.ask(&program, |client| client.caught_up().unwrap());
    let since = now + STARTS_WITHIN_NS - HUNG_NS;
    assert_eq!(world.desktop.desktopd_owes_since(), Some(since));
    let shell = world.ask(&program, |client| client.is_the_desktop().unwrap());
    world.ask(&program, |client| client.caught_up().unwrap());
    assert_eq!(world.desktop.desktopd_owes_since(), None);
    // One that lets its manager go and stays is as good as one that hangs.
    drop(shell);
    world.ask(&program, |client| {
        client.is_the_desktop_no_more();
        client.caught_up().unwrap();
    });
    assert!(world.desktop.desktopd_owes_since().is_some());
}

#[test]
fn a_serial_raises_one_window_once_and_one_that_was_never_sent_raises_none() {
    let mut world = World::one_screen();
    let (first, second) = (titled(&mut world, "One"), titled(&mut world, "Two"));
    let desktopd = Desktopd::on(&mut world);
    let list = desktopd.list(&mut world);
    let [one, two] = [0, 1].map(|at| list.windows[at].id);
    let serial = desktopd.serial(&mut world);
    // Made up, and of another program's key.
    for wrong in [0, 1, serial.wrapping_add(1), u32::MAX] {
        desktopd.windows.activate(one, wrong).unwrap();
        desktopd.catches_up(&mut world);
        assert!(active(&mut world, &second), "{wrong}");
    }
    desktopd.windows.activate(one, serial).unwrap();
    desktopd.catches_up(&mut world);
    assert!(active(&mut world, &first));
    // It is spent, for another window and for another request.
    desktopd.windows.activate(two, serial).unwrap();
    desktopd.windows.close(one, serial).unwrap();
    desktopd.catches_up(&mut world);
    assert!(active(&mut world, &first));
    for program in [&first, &second] {
        assert!(!world.told(program).contains(&Heard::Close));
    }
}

#[test]
fn a_serial_is_good_for_a_second() {
    let mut world = World::one_screen();
    let (first, second) = (titled(&mut world, "One"), titled(&mut world, "Two"));
    let desktopd = Desktopd::on(&mut world);
    let one = desktopd.window(&mut world, 0).id;
    let serial = desktopd.serial(&mut world);
    std::thread::sleep(crate::clipboard::input::PASTE_WINDOW);
    desktopd.windows.activate(one, serial).unwrap();
    desktopd.catches_up(&mut world);
    assert!(active(&mut world, &second) && !active(&mut world, &first));
}
