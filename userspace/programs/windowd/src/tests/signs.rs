// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sign that shows while an app captures (ADR 1274), on the whole
//! desktop: that nothing hides it, what it says, and that it stops the app.

use input::abi::{KEY_A, KEY_DOWN, KEY_ENTER, KEY_LEFTMETA};
use reading::tree::{Node, Role, Tree};
use smithay::utils::{Logical, Rectangle};
use window_protocols::capture::{How, Kind, Reason};
use window_protocols::client::{
    CaptureTold as Told, ShellArea, ShellAreaTold, ShellCapturing, ShellSees,
};

use super::World;
use super::capture::{Sharing, any, asks, frames, reason, token};
use super::desktopd::Desktopd;
use super::permissions::MEETING;
use super::reader::says_of_own;
use super::screens::set;

fn says(sharing: &Sharing) -> Vec<String> {
    let signs = sharing.meeting.world.desktop.signs();
    signs.first().map_or_default(|sign| sign.says().into_iter().map(str::to_owned).collect())
}

/// Presses the button Stop of the first app.
fn stops(sharing: &mut Sharing) {
    let at = sharing.meeting.world.desktop.signs()[0].stop();
    sharing.meeting.world.click(at.x as i32, at.y as i32);
    sharing.settle();
}

/// Whether the first screen shows the sign: its pixels on the desktop are
/// those that it was drawn with.
fn is_seen(world: &mut World) -> bool {
    world.settle();
    let sign = &world.desktop.signs()[0];
    let (area, picture) = (sign.area(), sign.over().picture);
    let (rect, own) = (picture.rect(), picture.pixels());
    let (width, shown) = world.shows(0);
    // The middle row, away from the round corners.
    let row = area.size.h / 2;
    (4..area.size.w - 4).all(|x| {
        let from = (((row - rect.y) * rect.w + x - rect.x) * 4) as usize;
        let onto = (((area.loc.y + row) * width as i32 + area.loc.x + x) * 4) as usize;
        own[from..from + 3] == shown[onto..onto + 3]
    })
}

#[test]
fn a_sign_shows_for_as_long_as_an_app_streams_and_says_what() {
    let mut sharing = Sharing::new();
    let first = sharing.picks(&any());
    assert!(says(&sharing).is_empty(), "nothing is seen while the person picks");
    let window = sharing.window();
    sharing.meeting.world.desktop.picks(window);
    sharing.settle();
    let title = sharing.meeting.world.desktop.shell().windows.by_use()[0].title().to_owned();
    assert_eq!(says(&sharing), [format!("Meeting sees \u{201c}{title}\u{201d}")]);
    assert!(is_seen(&mut sharing.meeting.world));
    let screen = sharing.screen();
    let (second, _) = sharing.streams_of(&any(), screen);
    assert_eq!(says(&sharing), ["Meeting sees 2 things"]);
    first.stop().unwrap();
    sharing.settle();
    assert_eq!(says(&sharing), ["Meeting sees the whole screen"]);
    second.stop().unwrap();
    sharing.settle();
    assert!(says(&sharing).is_empty());
    // One picture is there and gone.
    let picture = sharing.window();
    sharing.streams_of(&asks(&[Kind::Window], How::Picture), picture);
    assert!(says(&sharing).is_empty());
}

#[test]
fn stop_ends_all_that_the_app_captures_and_its_next_press_does_not_go_on() {
    let mut sharing = Sharing::new();
    let (first, _) = sharing.streams(&any());
    let kept = token(&sharing.told(&first));
    let screen = sharing.screen();
    let (second, _) = sharing.streams_of(&any(), screen);
    let picks = sharing.picks(&any());
    stops(&mut sharing);
    for capture in [&first, &second] {
        assert_eq!(reason(&sharing.told(capture)), Some(Reason::Stopped));
    }
    assert!(says(&sharing).is_empty());
    assert_eq!(reason(&sharing.told(&picks)), None, "what they pick now is another matter");
    picks.stop().unwrap();
    sharing.settle();
    let again = sharing.restores(&kept);
    assert_eq!(reason(&sharing.told(&again)), Some(Reason::Gone));
}

#[test]
fn a_person_with_the_keyboard_alone_stops_an_app_from_the_list_that_super_and_a_opens() {
    let mut sharing = Sharing::new();
    let (capture, _) = sharing.streams(&any());
    let world = &mut sharing.meeting.world;
    world.chord(KEY_LEFTMETA, KEY_A);
    let rows = world.desktop.clients_listed();
    assert_eq!(rows.last().unwrap().0, "Stop what Meeting sees");
    world.tap(KEY_DOWN);
    world.tap(KEY_ENTER);
    sharing.settle();
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Stopped));
    assert!(says(&sharing).is_empty());
    // There is no such row once nothing is seen.
    sharing.meeting.world.chord(KEY_LEFTMETA, KEY_A);
    assert_eq!(sharing.meeting.world.desktop.clients_listed().len(), 1);
}

#[test]
fn no_app_is_given_the_list_that_says_who_else_captures() {
    let mut sharing = Sharing::new();
    let screen = sharing.screen();
    let (_capture, _) = sharing.streams_of(&any(), screen);
    let before = sharing.shows_screen();
    let (_, seen) = sharing.meeting.world.shows(0);
    sharing.meeting.world.chord(KEY_LEFTMETA, KEY_A);
    sharing.meeting.world.settle();
    let rows = sharing.meeting.world.desktop.clients_listed();
    assert_eq!(rows.last().unwrap().0, "Stop what Meeting sees");
    assert!(sharing.meeting.world.shows(0).1 != seen, "the person sees it");
    assert!(sharing.shows_screen() == before);
}

/// The apps that `area` was told of since this was last asked, at each
/// change.
fn told_of(area: &ShellArea) -> Vec<Vec<ShellCapturing>> {
    let captures = |told| match told {
        ShellAreaTold::Captures(apps) => Some(apps),
        _ => None,
    };
    area.told().into_iter().filter_map(captures).collect()
}

#[test]
fn desktopd_is_told_who_captures_what_and_so_is_the_one_after_it() {
    let mut sharing = Sharing::new();
    let first = Desktopd::on(&mut sharing.meeting.world);
    let area = first.shell.area().unwrap();
    first.catches_up(&mut sharing.meeting.world);
    assert_eq!(told_of(&area), [[]; 0], "nothing is captured");
    let screen = sharing.screen();
    let (capture, _) = sharing.streams_of(&any(), screen);
    first.catches_up(&mut sharing.meeting.world);
    let meeting = |sees| ShellCapturing { app: MEETING.into(), name: "Meeting".into(), sees };
    let sees = [meeting(ShellSees::WholeScreen)];
    assert_eq!(told_of(&area), std::slice::from_ref(&sees));
    // One that takes its place hears of it too.
    let second = Desktopd::on(&mut sharing.meeting.world);
    let area = second.shell.area().unwrap();
    second.catches_up(&mut sharing.meeting.world);
    assert_eq!(told_of(&area), [sees]);
    // The words for a window are its title, and the desktop's own around it.
    let title = sharing.meeting.world.desktop.shell().windows.by_use()[0].title().to_owned();
    let sees = [meeting(ShellSees::Window(title))];
    capture.stop().unwrap();
    sharing.settle();
    let window = sharing.window();
    let (capture, _) = sharing.streams_of(&any(), window);
    second.catches_up(&mut sharing.meeting.world);
    let told = told_of(&area);
    assert_eq!(told.last().map(Vec::as_slice), Some(&sees[..]), "{told:?}");
    capture.stop().unwrap();
    sharing.settle();
    second.catches_up(&mut sharing.meeting.world);
    assert_eq!(told_of(&area), [[]]);
}

#[test]
fn desktopd_stops_an_app_for_a_press_of_the_person_s_alone_and_once_for_each() {
    let mut sharing = Sharing::new();
    let desktopd = Desktopd::on(&mut sharing.meeting.world);
    let area = desktopd.shell.area().unwrap();
    let screen = sharing.screen();
    let (capture, _) = sharing.streams_of(&any(), screen.clone());
    let kept = token(&sharing.told(&capture));
    let stops = |sharing: &mut Sharing, app: &str, serial| {
        area.stop_capture(app, serial).unwrap();
        desktopd.catches_up(&mut sharing.meeting.world);
        sharing.settle();
        sharing.meeting.world.desktop.signs().is_empty()
    };
    assert!(!stops(&mut sharing, MEETING, 1234), "nobody pressed anything");
    for other in ["org.lantern.other", "", "org.lantern\nmeeting"] {
        let serial = desktopd.serial(&mut sharing.meeting.world);
        assert!(!stops(&mut sharing, other, serial), "{other:?}");
        assert!(!stops(&mut sharing, MEETING, serial), "the press is spent");
    }
    let serial = desktopd.serial(&mut sharing.meeting.world);
    assert!(stops(&mut sharing, MEETING, serial));
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Stopped));
    // What the person picked is forgotten too, as with the sign's own Stop.
    let again = sharing.restores(&kept);
    assert_eq!(reason(&sharing.told(&again)), Some(Reason::Gone));
}

#[test]
fn the_reader_finds_who_sees_what_and_stop_for_as_long_as_the_sign_shows() {
    let mut sharing = Sharing::new();
    let reader = sharing.meeting.world.reads();
    let mut own = Tree::default();
    let mut found = |sharing: &mut Sharing| {
        sharing.settle();
        says_of_own(&mut own, sharing.meeting.world.reader_told(&reader));
        let nodes = own.order().into_iter().filter_map(|id| own.node(id));
        let nodes = nodes.filter(|node| matches!(node.role, Role::Status | Role::Button));
        let read = |node: &Node| (node.role, node.name.clone(), node.hint.clone(), node.at);
        nodes.map(read).collect::<Vec<_>>()
    };
    assert_eq!(found(&mut sharing), []);
    let screen = sharing.screen();
    let (_capture, _) = sharing.streams_of(&any(), screen);
    let sign = &sharing.meeting.world.desktop.signs()[0];
    let (area, stop) = (sign.area(), sign.stop());
    let nodes = found(&mut sharing);
    let [(Role::Status, says, _, at), (Role::Button, name, keys, button)] = &nodes[..] else {
        panic!("{nodes:?}")
    };
    assert_eq!(says, "Meeting sees the whole screen");
    assert_eq!(*at, Some([area.loc.x, area.loc.y, area.size.w, area.size.h]));
    // The keys open the list that has the same button.
    assert_eq!((name.as_str(), keys.as_str()), ("Stop what Meeting sees", "Super+A"));
    let [x, y, w, h] = button.unwrap();
    let button = Rectangle::<i32, Logical>::new((x, y).into(), (w, h).into());
    assert!(button.to_f64().contains(stop), "a press there is the sign's Stop");
    stops(&mut sharing);
    assert_eq!(found(&mut sharing), []);
}

#[test]
fn no_window_hides_the_sign_nor_hears_of_a_press_on_it() {
    let mut sharing = Sharing::new();
    let (capture, _) = sharing.streams(&any());
    let program = &sharing.meeting.program;
    sharing.meeting.world.ask(program, |client| client.full(true, None).unwrap());
    sharing.meeting.world.follow(program, (320, 200), 7);
    assert!(is_seen(&mut sharing.meeting.world), "a window fills the screen");
    sharing.meeting.world.told(&sharing.meeting.program);
    let area = sharing.meeting.world.desktop.signs()[0].area();
    sharing.meeting.world.click(area.loc.x + 6, area.loc.y + 6);
    let told = sharing.meeting.world.told(&sharing.meeting.program);
    let pressed = told.iter().any(|heard| matches!(heard, super::Heard::Button { .. }));
    assert!(!pressed, "{told:?}");
    assert_eq!(reason(&sharing.told(&capture)), None, "only the button stops it");
    stops(&mut sharing);
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Stopped));
}

#[test]
fn no_app_is_given_the_sign_nor_the_line_around_a_window() {
    let mut sharing = Sharing::new();
    let screen = sharing.screen();
    let (capture, _) = sharing.streams_of(&any(), screen);
    let alone = sharing.shows_screen();
    let own = sharing.window();
    let before = sharing.takes(&capture);
    assert!(before.bytes == alone);
    let (of_window, _) = sharing.streams_of(&any(), own);
    let area = sharing.meeting.world.desktop.signs()[0].area();
    let at = |bytes: &[u8]| {
        let from = ((area.loc.y + 3) * 1024 + area.loc.x + area.size.w / 2) as usize * 4;
        bytes[from..from + 3].to_vec()
    };
    let (_, shown) = sharing.meeting.world.shows(0);
    assert_ne!(at(&shown), at(&alone), "the person sees it");
    assert!(sharing.shows_screen() == alone);
    let mut memory = None;
    let window = sharing.takes_from(&of_window, &mut memory);
    assert!(window.bytes == sharing.shows_window());
    // The person sees the line where the window's edge is.
    let frame = sharing.meeting.world.desktop.shell().windows.by_use()[0].frame();
    let edge = (frame.loc.y + frame.size.h / 2) as u32;
    let warn = sharing.meeting.world.desktop.dress().theme.consent.warn;
    let color = sharing.meeting.world.colour(frame.loc.x as u32, edge);
    assert_eq!(color, [warn.red, warn.green, warn.blue]);
    of_window.stop().unwrap();
    sharing.settle();
    assert_ne!(sharing.meeting.world.colour(frame.loc.x as u32, edge), color);
}

#[test]
fn the_sign_goes_with_the_lock_and_follows_the_screen_s_zoom() {
    let mut sharing = Sharing::new();
    let (capture, _) = sharing.streams(&any());
    set(&mut sharing.meeting.world, r#"{"screens": {"virtio0/0": {"scale": 1.5}}}"#);
    let area = sharing.meeting.world.desktop.signs()[0].area();
    assert!(area.loc.x > 0 && area.loc.x + area.size.w < 683 && area.loc.y + area.size.h < 512);
    assert!(!frames(&sharing.told(&capture)).is_empty());
    let now = sharing.meeting.world.now();
    sharing.meeting.world.desktop.lock(true, now);
    sharing.settle();
    assert!(says(&sharing).is_empty());
    let told: Vec<Told> = sharing.told(&capture);
    assert_eq!(reason(&told), Some(Reason::Away));
}
