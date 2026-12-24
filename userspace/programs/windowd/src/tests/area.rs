// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What desktopd shows for the system (`dukovo_shell_area_v1`): what the
//! object refuses, how its connection to notifyd comes, and that the
//! notifications and the mark of the AI clients are always either its or
//! windowd's own to show, whatever becomes of it.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;

use display::screen_link::{Said, Says};
use input::abi::{KEY_A, KEY_EQUAL, KEY_ESC, KEY_LEFTMETA};
use window_protocols::client::{ShellArea, ShellAreaTold as Told};
use window_protocols::shell::ACTING_MOST;
use window_protocols::shell::edge::{BOTTOM, LEFT, RIGHT};
use window_test::Client;
use window_test::panels::{Ink, Layer, Lies};

use super::consent::Actionsd;
use super::desktopd::{Desktopd, started};
use super::direct::fills;
use super::full::asks;
use super::notices::{notice, notify};
use super::{Program, World};
use crate::notices::Notice;
use crate::screen_link::ScreenLink;
use crate::shell_protocol::HANGS_NS;

/// The name the test program gives its panels.
const PANEL: &str = "panel";

/// A taskbar of 48 rows at the bottom of a screen.
const TASKBAR: Lies =
    Lies { size: (0, 48), edges: BOTTOM | LEFT | RIGHT, margin: [0; 4], reserve: 48 };

/// desktopd with the notification area, as a test program speaks for it.
pub(super) struct Area {
    program: Program,
    area: ShellArea,
}

impl Area {
    fn on(world: &mut World) -> Area {
        let program = started(world);
        let area = world.ask(&program, Client::take_area).unwrap();
        let area = Area { program, area };
        area.runs(world);
        area
    }

    /// One that was given its connection to notifyd.
    fn given(world: &mut World) -> Area {
        let area = Area::on(world);
        area.is_given(world);
        area
    }

    /// Has it do `job`, which breaks nothing, and waits for what the
    /// desktop shows then.
    fn does<T: Send + 'static>(
        &self,
        world: &mut World,
        job: impl FnOnce(&mut Client) -> Result<T, String> + Send + 'static,
    ) -> T {
        let done = world.ask(&self.program, job).unwrap();
        world.settle();
        done
    }

    /// Has it end.
    fn ends(self, world: &mut World) {
        // What it holds of the connection keeps that open.
        drop(self.area);
        self.program.ends(world);
    }

    /// Has it answer the pings that came, as one that runs does.
    fn runs(&self, world: &mut World) {
        world.settle();
        self.does(world, Client::answer_pings);
    }

    /// Has it ask for its connection to notifyd, which it gets.
    fn is_given(&self, world: &mut World) {
        self.area.get_notifications().unwrap();
        self.runs(world);
        let mut sessiond = Sessiond::new();
        assert_eq!(sessiond.heard(world), [Says::Notifications]);
        sessiond.answers(world, true);
        self.runs(world);
    }

    /// Has the mark be on the panels of the name `name`.
    fn marks(&self, world: &mut World, name: &str) {
        self.area.set_mark(name).unwrap();
        self.runs(world);
    }

    /// Shows a taskbar in `layer` of the screen at place `screen`.
    fn shows(&self, world: &mut World, screen: usize, layer: Layer) -> usize {
        self.does(world, move |client| client.show_panel(screen, layer, TASKBAR, Ink::Pattern(3)))
    }

    /// What it was told of the area since this was last asked.
    fn told(&self, world: &mut World) -> Vec<Told> {
        self.runs(world);
        self.area.told()
    }

    /// Who it was told acts, each time it was.
    fn told_acting(&self, world: &mut World) -> Vec<(Vec<String>, u32)> {
        let told = self.told(world).into_iter().map(|told| match told {
            Told::Acting { names, more } => (names, more),
            told => panic!("{told:?}"),
        });
        told.collect()
    }
}

/// desktopd with a taskbar on the first screen that has the mark.
pub(super) fn marked_taskbar(world: &mut World) -> Area {
    let area = Area::on(world);
    area.marks(world, PANEL);
    area.shows(world, 0, Layer::Panel);
    area
}

/// sessiond, as the test speaks for it.
struct Sessiond {
    link: ScreenLink,
    end: UnixStream,
}

impl Sessiond {
    fn new() -> Sessiond {
        let (ours, end) = UnixStream::pair().unwrap();
        end.set_nonblocking(true).unwrap();
        Sessiond { link: ScreenLink::new(OwnedFd::from(ours)).unwrap(), end }
    }

    /// What the window server says to it, which looks whether desktopd
    /// asked for its connection.
    fn heard(&mut self, world: &mut World) -> Vec<Says> {
        world.settle();
        world.desktop.ask_for_notifications(Some(&mut self.link));
        self.link.write();
        let mut said = [0; 256];
        let read = self.end.read(&mut said).unwrap_or(0);
        let said = str::from_utf8(&said[..read]).unwrap();
        said.lines().map(|line| Says::parse(line).unwrap()).collect()
    }

    /// Has it answer with a connection if `comes`, whose other end is
    /// returned, and the window server hear it.
    fn answers(&mut self, world: &mut World, comes: bool) -> UnixStream {
        let (desktops, notifyds) = UnixStream::pair().unwrap();
        let line = Said::Notifications { comes }.line();
        if comes {
            sysapi::net::send_with_fds(&self.end, line.as_bytes(), &[desktops.as_fd()]).unwrap();
        } else {
            self.end.write_all(line.as_bytes()).unwrap();
        }
        for said in self.link.hear() {
            assert_eq!(said, Said::Notifications { comes });
            world.desktop.notifications_said(&mut self.link, comes);
        }
        world.settle();
        notifyds
    }
}

/// notifyd's notification of the number `id`, titled as that.
fn numbered(id: u64) -> Notice {
    Notice { id: Some(id), ..notice(&id.to_string()) }
}

/// Lets `ns` pass, and waits for what the desktop shows then.
fn pass(world: &mut World, ns: u64) {
    world.kernel.borrow_mut().pass(ns);
    world.settle();
}

/// The screens' places that windowd's own mark shows on, on screens 1024
/// wide.
fn marked(world: &World) -> Vec<i32> {
    world.desktop.status().iter().map(|status| status.area().loc.x / 1024).collect()
}

/// Has the AI client of the number `client` act.
fn acts(world: &mut World, actionsd: &Actionsd, client: u32, name: &str) {
    actionsd.consent.client(client, name, "reading Notes").unwrap();
    actionsd.catches_up(world);
    world.settle();
}

#[test]
fn a_second_area_ends_the_connection_and_one_that_was_let_go_of_is_made_again() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    drop(desktopd.shell.area().unwrap());
    let area = desktopd.shell.area().unwrap();
    desktopd.catches_up(&mut world);
    assert!(matches!(area.told()[..], [Told::Acting { .. }]));
    let _second = desktopd.shell.area().unwrap();
    assert!(desktopd.is_ended(&mut world));
}

#[test]
fn a_name_of_the_mark_with_a_control_character_ends_the_connection() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let area = desktopd.shell.area().unwrap();
    area.set_mark(&"m".repeat(64)).unwrap();
    desktopd.catches_up(&mut world);
    area.set_mark("task\nbar").unwrap();
    assert!(desktopd.is_ended(&mut world));
}

#[test]
fn the_list_of_the_ai_clients_opens_for_a_press_of_the_person_s_and_once_for_each() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let area = desktopd.shell.area().unwrap();
    let lists = |world: &mut World, serial: u32| {
        area.show_clients(serial).unwrap();
        desktopd.catches_up(world);
        !world.desktop.clients_listed().is_empty()
    };
    assert!(!lists(&mut world, 1234));
    let serial = desktopd.serial(&mut world);
    assert!(lists(&mut world, serial));
    // It is the list that Super+A opens, and puts away.
    world.chord(KEY_LEFTMETA, KEY_A);
    assert!(world.desktop.clients_listed().is_empty());
    assert!(!lists(&mut world, serial), "the press is spent");
    let serial = desktopd.serial(&mut world);
    assert!(lists(&mut world, serial));
    world.tap(KEY_ESC);
    // Nobody presses anything of the desktop's on a locked screen.
    let serial = desktopd.serial(&mut world);
    let now = world.now();
    world.desktop.lock(true, now);
    assert!(!lists(&mut world, serial));
}

#[test]
fn desktopd_is_handed_the_connection_that_sessiond_brought() {
    let mut world = World::one_screen();
    let area = Area::on(&mut world);
    area.area.told();
    let mut sessiond = Sessiond::new();
    assert_eq!(sessiond.heard(&mut world), []);
    // Asked twice before the answer, it is asked for once.
    for _ in 0..2 {
        area.area.get_notifications().unwrap();
        area.runs(&mut world);
    }
    assert_eq!(sessiond.heard(&mut world), [Says::Notifications]);
    assert_eq!(sessiond.heard(&mut world), []);
    let mut notifyd = sessiond.answers(&mut world, true);
    notifyd.write_all(b"\"ready\"\n").unwrap();
    drop(notifyd);
    let told = area.told(&mut world);
    let [Told::Notifications(connection)] = <[Told; 1]>::try_from(told).unwrap() else {
        panic!("it was not given its connection");
    };
    let mut said = String::new();
    File::from(connection).read_to_string(&mut said).unwrap();
    assert_eq!(said, "\"ready\"\n", "nobody read of it before");
    // It asks again when that one ended, and there may be none.
    area.area.get_notifications().unwrap();
    area.runs(&mut world);
    assert_eq!(sessiond.heard(&mut world), [Says::Notifications]);
    sessiond.answers(&mut world, false);
    assert!(matches!(area.told(&mut world)[..], [Told::NoNotifications]));
}

#[test]
fn there_is_no_connection_while_sessiond_is_gone_and_no_answer_is_waited_for_from_it() {
    let mut world = World::one_screen();
    let area = Area::on(&mut world);
    area.area.told();
    let mut sessiond = Sessiond::new();
    area.area.get_notifications().unwrap();
    area.runs(&mut world);
    assert_eq!(sessiond.heard(&mut world), [Says::Notifications]);
    let Sessiond { mut link, end } = sessiond;
    drop(end);
    link.hear();
    assert!(link.is_gone());
    world.desktop.ask_for_notifications(Some(&mut link));
    assert!(matches!(area.told(&mut world)[..], [Told::NoNotifications]));
    // Nor with no sessiond at all, where notifyd is not reached.
    area.area.get_notifications().unwrap();
    area.runs(&mut world);
    world.desktop.ask_for_notifications(None);
    assert!(matches!(area.told(&mut world)[..], [Told::NoNotifications]));
}

#[test]
fn a_connection_that_comes_once_another_desktopd_is_there_is_that_one_s_if_it_asks() {
    let mut world = World::one_screen();
    let mut sessiond = Sessiond::new();
    let first = Area::on(&mut world);
    first.area.get_notifications().unwrap();
    first.runs(&mut world);
    assert_eq!(sessiond.heard(&mut world), [Says::Notifications]);
    let second = Area::on(&mut world);
    second.area.told();
    second.area.get_notifications().unwrap();
    second.runs(&mut world);
    assert_eq!(sessiond.heard(&mut world), []);
    sessiond.answers(&mut world, true);
    assert!(matches!(second.told(&mut world)[..], [Told::Notifications(_)]));
    // One that did not ask is given nothing.
    sessiond.answers(&mut world, true);
    assert!(second.told(&mut world).is_empty());
}

#[test]
fn notifyd_s_banners_go_when_desktopd_has_its_connection_and_windowd_s_own_stay() {
    let mut world = World::one_screen();
    let area = Area::on(&mut world);
    notify(&mut world, numbered(1));
    notify(&mut world, notice("The battery is low"));
    assert_eq!(world.desktop.notices_shown(), ["The battery is low", "1"]);
    area.is_given(&mut world);
    assert_eq!(world.desktop.notices_shown(), ["The battery is low"]);
    // Those that come are desktopd's, but for windowd's own.
    notify(&mut world, numbered(2));
    area.runs(&mut world);
    notify(&mut world, notice("The desktop stopped"));
    pass(&mut world, 2 * HANGS_NS);
    assert_eq!(world.desktop.notices_shown(), ["The desktop stopped", "The battery is low"]);
    let now = world.now();
    assert!(world.desktop.due(now).unwrap() > now, "only their time is waited for");
}

#[test]
fn the_banners_are_windowd_s_again_when_desktopd_lets_go_loses_its_connection_or_ends() {
    let mut world = World::one_screen();
    let area = Area::given(&mut world);
    // One that asks for another connection has none.
    area.area.get_notifications().unwrap();
    area.runs(&mut world);
    notify(&mut world, numbered(1));
    assert_eq!(world.desktop.notices_shown(), ["1"]);
    let mut sessiond = Sessiond::new();
    assert_eq!(sessiond.heard(&mut world), [Says::Notifications]);
    sessiond.answers(&mut world, false);
    notify(&mut world, numbered(2));
    assert_eq!(world.desktop.notices_shown(), ["2", "1"]);
    area.is_given(&mut world);
    assert!(world.desktop.notices_shown().is_empty());
    let Area { program, area } = area;
    drop(area);
    world.ask(&program, Client::caught_up).unwrap();
    notify(&mut world, numbered(3));
    assert_eq!(world.desktop.notices_shown(), ["3"]);
    program.ends(&mut world);
    let area = Area::given(&mut world);
    assert!(world.desktop.notices_shown().is_empty());
    area.ends(&mut world);
    notify(&mut world, numbered(4));
    assert_eq!(world.desktop.notices_shown(), ["4"]);
}

#[test]
fn what_comes_while_desktopd_hangs_shows_within_a_second_and_goes_when_it_answers() {
    let mut world = World::one_screen();
    let area = Area::given(&mut world);
    notify(&mut world, numbered(1));
    area.runs(&mut world);
    // This one it does not answer for.
    notify(&mut world, numbered(2));
    notify(&mut world, numbered(3));
    assert!(world.desktop.notices_shown().is_empty());
    pass(&mut world, HANGS_NS);
    assert_eq!(world.desktop.notices_shown(), ["3", "2"]);
    notify(&mut world, numbered(4));
    assert_eq!(world.desktop.notices_shown(), ["4", "3", "2"]);
    area.runs(&mut world);
    assert!(world.desktop.notices_shown().is_empty());
    // What it had read shows no more, though it ends.
    area.ends(&mut world);
    assert!(world.desktop.notices_shown().is_empty());
}

#[test]
fn a_notification_that_is_gone_leaves_and_one_with_its_number_takes_its_place() {
    let mut world = World::one_screen();
    for id in 1..=5 {
        notify(&mut world, numbered(id));
    }
    assert_eq!(world.desktop.notices_shown(), ["4", "3", "2", "1"]);
    let now = world.now();
    world.desktop.notices_gone(now, &[2, 9]);
    assert_eq!(world.desktop.notices_shown(), ["5", "4", "3", "1"]);
    notify(&mut world, Notice { title: "Again".into(), ..numbered(3) });
    assert_eq!(world.desktop.notices_shown(), ["Again", "5", "4", "1"]);
}

#[test]
fn the_mark_is_windowd_s_own_while_no_panel_of_its_name_shows() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let area = Area::on(&mut world);
    acts(&mut world, &actionsd, 1, "Assistant");
    area.runs(&mut world);
    let taskbar = area.shows(&mut world, 0, Layer::Panel);
    assert_eq!(marked(&world), [0], "no panel was named");
    area.marks(&mut world, "another");
    assert_eq!(marked(&world), [0]);
    area.marks(&mut world, PANEL);
    assert_eq!(marked(&world), [0; 0]);
    area.does(&mut world, move |client| client.unmap_panel(taskbar));
    assert_eq!(marked(&world), [0]);
    // One that lies under the windows may not be seen.
    let under = area.shows(&mut world, 0, Layer::Background);
    assert_eq!(marked(&world), [0]);
    area.does(&mut world, move |client| client.end_panel(under));
    area.shows(&mut world, 0, Layer::Panel);
    assert_eq!(marked(&world), [0; 0]);
    // Nor one that is not all in the part of the screen the magnifier shows.
    world.chord(KEY_LEFTMETA, KEY_EQUAL);
    world.settle();
    assert_eq!(marked(&world), [0]);
    world.chord(KEY_LEFTMETA, KEY_ESC);
    world.settle();
    assert_eq!(marked(&world), [0; 0]);
    area.marks(&mut world, "");
    assert_eq!(marked(&world), [0]);
}

#[test]
fn a_window_that_fills_a_screen_brings_windowd_s_mark_to_that_screen_and_no_other() {
    let mut world = World::new(&[Some((1024, 768)), Some((1024, 768))], false);
    let actionsd = Actionsd::on(&mut world);
    let area = Area::on(&mut world);
    area.marks(&mut world, PANEL);
    acts(&mut world, &actionsd, 1, "Assistant");
    area.shows(&mut world, 1, Layer::Panel);
    assert_eq!(marked(&world), [0; 0], "one mark is to be seen");
    area.shows(&mut world, 0, Layer::Panel);
    let window = world.program();
    fills(&mut world, &window, 6);
    assert_eq!(marked(&world), [0]);
    assert_eq!(asks(&mut world, &window, false, None), (320, 200));
    world.show(&window, (320, 200), 7);
    world.settle();
    assert_eq!(marked(&world), [0; 0]);
    // A panel that lies over such a window is seen.
    fills(&mut world, &window, 6);
    area.shows(&mut world, 0, Layer::Top);
    assert_eq!(marked(&world), [0; 0]);
}

#[test]
fn the_mark_is_windowd_s_own_while_desktopd_hangs_and_when_it_ends() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let area = Area::on(&mut world);
    area.marks(&mut world, PANEL);
    area.shows(&mut world, 0, Layer::Panel);
    // It is asked at each change of who acts, and does not answer.
    acts(&mut world, &actionsd, 1, "Assistant");
    assert_eq!(marked(&world), [0; 0]);
    pass(&mut world, HANGS_NS);
    assert_eq!(marked(&world), [0]);
    area.runs(&mut world);
    assert_eq!(marked(&world), [0; 0]);
    pass(&mut world, 2 * HANGS_NS);
    assert_eq!(marked(&world), [0; 0]);
    area.ends(&mut world);
    assert_eq!(marked(&world), [0]);
}

#[test]
fn desktopd_is_told_who_acts_at_the_start_and_at_each_change_the_last_that_began_first() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let area = Area::on(&mut world);
    assert_eq!(area.told_acting(&mut world), [(vec![], 0)]);
    acts(&mut world, &actionsd, 1, "Assistant");
    acts(&mut world, &actionsd, 2, "Helper");
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    let both = (names(&["Helper", "Assistant"]), 0);
    assert_eq!(area.told_acting(&mut world), [(names(&["Assistant"]), 0), both.clone()]);
    // What one does is no change of who acts.
    actionsd.consent.client(1, "Assistant", "changing Notes").unwrap();
    actionsd.catches_up(&mut world);
    assert_eq!(area.told_acting(&mut world), []);
    area.ends(&mut world);
    let area = Area::on(&mut world);
    assert_eq!(area.told_acting(&mut world), [both]);
    drop(actionsd);
    world.settle();
    assert_eq!(area.told_acting(&mut world), [(vec![], 0)]);
}

#[test]
fn the_names_that_have_no_room_are_counted() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    // Three bytes to a letter.
    let name = |client: u32| format!("{client:02}{}", "字".repeat(60));
    for client in 1..=8 {
        actionsd.consent.client(client, &name(client), "reading Notes").unwrap();
    }
    actionsd.catches_up(&mut world);
    let area = Area::on(&mut world);
    let told = area.told_acting(&mut world);
    let [(names, more)] = &told[..] else { panic!("{told:?}") };
    assert_eq!(names[0], name(8));
    assert!(names.join("\n").len() <= ACTING_MOST);
    assert_eq!((names.len(), *more), (5, 3));
}
