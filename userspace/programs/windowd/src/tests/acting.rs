// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What shows while an AI client acts for the person (ADR 1049): the mark
//! in a corner of the screen and its list, and the mark on the title bar
//! of the window the client acts in.

use display::screen_link::Says;
use input::abi::{BTN_LEFT, KEY_A, KEY_DOWN, KEY_END, KEY_ENTER, KEY_ESC, KEY_HOME, KEY_LEFTMETA};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::Theme;

use super::consent::Actionsd;
use super::screens::{set, to_second};
use super::{Heard, World, middle};
use crate::consent::Consents;

const WINDOW: (u32, u32) = (320, 200);

/// The rows of the list of what the clients do, while it shows.
fn listed(world: &World) -> Vec<String> {
    world.desktop.clients_listed().into_iter().map(|(words, _)| words).collect()
}

/// The mark's words, and its area.
fn mark(world: &World) -> Option<(String, Rectangle<i32, Logical>)> {
    world.desktop.status().first().map(|status| (status.words(), status.area()))
}

/// Presses the middle of `area`, and lets go there.
fn press(world: &mut World, area: Rectangle<i32, Logical>) {
    let at = area.loc + area.size.downscale(2).to_point();
    world.point(at.x, at.y);
    world.button(BTN_LEFT, true);
    world.button(BTN_LEFT, false);
    world.settle();
}

#[test]
fn a_mark_in_the_corner_says_who_acts_for_as_long_as_somebody_does() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    assert_eq!(mark(&world), None);
    actionsd.consent.client(1, "Assistant", "reading Notes").unwrap();
    actionsd.catches_up(&mut world);
    let (words, area) = mark(&world).unwrap();
    assert_eq!(words, "Assistant");
    // At the bottom right, as far from the edges as a banner is.
    assert_eq!(area.loc + area.size.to_point(), (1024 - 14, 768 - 14).into());
    let middle = area.loc + area.size.downscale(2).to_point();
    let lit = world.colour(middle.x as u32, middle.y as u32);
    for client in 2..=3 {
        actionsd.consent.client(client, "Helper", "reading Mail").unwrap();
    }
    actionsd.catches_up(&mut world);
    assert_eq!(mark(&world).unwrap().0, "Assistant and 2 more");
    // The banners have their corner to themselves.
    set(&mut world, r#"{"notifications": {"position": "bottom-right"}}"#);
    assert_eq!(mark(&world).unwrap().1.loc.x, 14);
    // Nobody reads who acts on a locked screen.
    let now = world.now();
    world.desktop.lock(true, now);
    assert_eq!(mark(&world), None);
    world.desktop.lock(false, now);
    // It outlasts what a client did, for as long as a person needs to see
    // it, but not actionsd.
    (1..=3).for_each(|client| actionsd.consent.client_gone(client).unwrap());
    actionsd.catches_up(&mut world);
    assert!(mark(&world).is_some());
    drop(actionsd);
    world.settle();
    assert_eq!(mark(&world), None);
    assert_ne!(world.colour(middle.x as u32, middle.y as u32), lit);
}

#[test]
fn the_mark_opens_the_list_of_what_each_client_does_which_leads_to_the_log() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    actionsd.consent.client(1, "Assistant", "reading Notes").unwrap();
    actionsd.told(&mut world);
    let (_, area) = mark(&world).unwrap();
    press(&mut world, area);
    let log = "Open the actions log";
    let (heading, stop) = ("AI clients acting for you now", "Stop all AI clients");
    assert_eq!(listed(&world), [heading, "Assistant: reading Notes", stop, log]);
    // The list is over the mark, and follows what the clients do.
    let rows = world.desktop.clients_listed();
    assert!(rows.iter().all(|(_, at)| at.unwrap().loc.y + at.unwrap().size.h <= area.loc.y));
    actionsd.consent.client(1, "Assistant", "changing Notes").unwrap();
    actionsd.catches_up(&mut world);
    assert_eq!(listed(&world), [heading, "Assistant: changing Notes", stop, log]);
    // What is only to be read does nothing, and stays.
    press(&mut world, rows[1].1.unwrap());
    assert_eq!(listed(&world).len(), 4);
    let log_row = world.desktop.clients_listed()[3].1.unwrap();
    press(&mut world, log_row);
    assert_eq!(listed(&world), [""; 0]);
    assert!(world.desktop.take_says().contains(&Says::ActionsLog(None)));
    // A second press on the mark puts the list away.
    press(&mut world, area);
    assert_eq!(listed(&world).len(), 4);
    press(&mut world, area);
    assert_eq!(listed(&world), [""; 0]);
}

#[test]
fn super_and_a_opens_the_list_while_no_card_asks() {
    let mut world = World::one_screen();
    world.chord(KEY_LEFTMETA, KEY_A);
    assert_eq!(listed(&world), ["No AI client is acting for you now"]);
    world.chord(KEY_LEFTMETA, KEY_A);
    assert_eq!(listed(&world), [""; 0]);
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    world.chord(KEY_LEFTMETA, KEY_A);
    world.tap(KEY_ENTER);
    world.settle();
    assert!(world.desktop.take_says().contains(&Says::ActionsLog(None)));
    world.chord(KEY_LEFTMETA, KEY_A);
    world.tap(KEY_ESC);
    assert_eq!(listed(&world), [""; 0]);
    // A card that asks comes first.
    let _card = actionsd.asks(&mut world, 1, false, super::consent::change("Notes"));
    world.chord(KEY_LEFTMETA, KEY_A);
    assert_eq!(listed(&world), [""; 0]);
    assert!(world.desktop.cards().takes_keys());
}

#[test]
fn the_window_a_client_acts_in_names_it_on_its_title_bar() {
    let mut world = World::one_screen();
    let first = world.program();
    world.show(&first, WINDOW, 1);
    let second = world.program();
    world.show(&second, WINDOW, 2);
    let named = |world: &World| -> Vec<Option<String>> {
        let acting = world.desktop.windows_acting().into_iter();
        acting.map(|(_, acting)| acting.map(|(name, _)| name)).collect()
    };
    let actionsd = Actionsd::on(&mut world);
    let front = world.desktop.windows_acting()[0].0;
    // A client nobody named is not shown.
    actionsd.consent.acts(1, 0, front).unwrap();
    actionsd.catches_up(&mut world);
    assert_eq!(named(&world), [None, None]);
    actionsd.consent.client(1, "Assistant", "changing Notes").unwrap();
    actionsd.consent.acts(1, 0, front).unwrap();
    assert!(world.desktop.title_marks().is_empty());
    // Nor is a window there is not, or one of another process.
    actionsd.consent.acts(1, 9, front).unwrap();
    actionsd.consent.acts(1, 0, 4000).unwrap();
    actionsd.catches_up(&mut world);
    let marked = named(&world);
    assert_eq!(marked.iter().flatten().collect::<Vec<_>>(), ["Assistant"]);
    // The bar shows it: the mark's frame is of the accent, at its top.
    let [mark] = world.desktop.title_marks()[..] else { panic!("one mark") };
    let (x, y) = ((mark.loc.x + mark.size.w / 2) as u32, mark.loc.y as u32);
    let lit = world.colour(x, y);
    let accent = Theme::basic().consent.accent;
    assert_eq!(lit, [accent.red, accent.green, accent.blue]);
    // The mark stays when the call is over, and goes with actionsd.
    actionsd.consent.done(1, 0, front).unwrap();
    actionsd.catches_up(&mut world);
    assert_eq!(named(&world), marked);
    assert_eq!(world.colour(x, y), lit);
    drop(actionsd);
    world.settle();
    assert_eq!(named(&world), [None, None]);
    assert_ne!(world.colour(x, y), lit);
}

#[test]
fn a_mark_stays_ten_seconds_after_its_call_and_then_goes() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, WINDOW, 1);
    let surfaces = world.desktop.surfaces();
    let window = &surfaces[0];
    let mut acting = Consents::no_marks();
    acting.does(1, "Assistant", "reading Notes").unwrap();
    acting.acts(1, window);
    // While the call goes on nothing is due.
    assert_eq!(acting.due(), None);
    assert!(!acting.settle(u64::MAX - 1));
    acting.done(1, window, 5);
    assert_eq!(acting.due(), Some(5 + Consents::STAYS_NS));
    assert!(!acting.settle(5 + Consents::STAYS_NS - 1));
    assert_eq!(acting.in_window(&surfaces), Some(("Assistant", 0)));
    assert!(acting.settle(5 + Consents::STAYS_NS));
    assert_eq!(acting.in_window(&surfaces), None);
    assert_eq!((acting.due(), acting.clients().count()), (None, 1));
    // The client itself goes as long after it is gone.
    acting.gone(1, 100);
    assert!(!acting.settle(100 + Consents::STAYS_NS - 1));
    assert!(acting.settle(100 + Consents::STAYS_NS));
    assert_eq!(acting.clients().count(), 0);
}

#[test]
fn a_title_bar_names_who_acts_now_before_who_has_finished_and_how_many_more() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, WINDOW, 1);
    let surfaces = world.desktop.surfaces();
    let window = &surfaces[0];
    let mut acting = Consents::no_marks();
    acting.does(1, "Builder", "running a command").unwrap();
    acting.does(2, "Helper", "reading Mail").unwrap();
    acting.acts(1, window);
    acting.acts(2, window);
    assert_eq!(acting.in_window(&surfaces), Some(("Helper", 1)));
    // One that has finished does not hide the one that acts.
    acting.done(2, window, 0);
    assert_eq!(acting.in_window(&surfaces), Some(("Builder", 1)));
    // Of two that have finished, and of two that act, the one that acted
    // last.
    acting.done(1, window, 0);
    assert_eq!(acting.in_window(&surfaces), Some(("Helper", 1)));
    acting.acts(2, window);
    acting.acts(1, window);
    assert_eq!(acting.in_window(&surfaces), Some(("Builder", 1)));
    acting.acts(2, window);
    assert_eq!(acting.in_window(&surfaces), Some(("Helper", 1)));
}

#[test]
fn a_window_on_a_second_screen_is_marked_and_the_corner_mark_stays_on_the_first() {
    let mut world = World::new(&[Some((1024, 768)), Some((1024, 768))], false);
    to_second(&mut world);
    let program = world.program();
    world.show(&program, WINDOW, 1);
    let actionsd = Actionsd::on(&mut world);
    let front = world.desktop.windows_acting()[0].0;
    actionsd.consent.client(1, "Assistant", "changing Notes").unwrap();
    actionsd.consent.acts(1, 0, front).unwrap();
    actionsd.catches_up(&mut world);
    let [on_bar] = world.desktop.title_marks()[..] else { panic!("one mark") };
    assert!(on_bar.loc.x >= 1024, "{on_bar:?}");
    assert!(mark(&world).unwrap().1.loc.x < 1024);
}

#[test]
fn a_call_into_a_dialog_marks_the_bar_of_the_window_it_is_fastened_to() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, WINDOW, 1);
    world.ask(&program, |client| client.dialog((200, 100), 30, None, true)).unwrap();
    world.settle();
    let actionsd = Actionsd::on(&mut world);
    let surfaces = world.desktop.windows_acting();
    let dialog = surfaces.iter().map(|(surface, _)| *surface).max().unwrap();
    actionsd.consent.client(1, "Assistant", "changing Notes").unwrap();
    actionsd.consent.acts(1, 0, dialog).unwrap();
    actionsd.catches_up(&mut world);
    let acting = world.desktop.windows_acting();
    let (surface, _) = acting.iter().find(|(_, acting)| acting.is_some()).unwrap();
    assert_ne!(*surface, dialog);
    assert_eq!(world.desktop.title_marks().len(), 1);
}

#[test]
fn a_press_on_a_title_bar_s_mark_opens_the_list_and_reaches_no_program() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let actionsd = Actionsd::on(&mut world);
    let front = world.desktop.windows_acting()[0].0;
    actionsd.consent.client(1, "Assistant", "changing Notes").unwrap();
    actionsd.consent.acts(1, 0, front).unwrap();
    actionsd.catches_up(&mut world);
    let [on_bar] = world.desktop.title_marks()[..] else { panic!("one mark") };
    press(&mut world, on_bar);
    assert_eq!(listed(&world).len(), 4);
    press(&mut world, on_bar);
    assert_eq!(listed(&world), [""; 0]);
    // The next press is the program's, and the first it hears of.
    let (x, y) = middle(WINDOW);
    press(&mut world, Rectangle::new((x as i32, y as i32).into(), (2, 2).into()));
    let released = |heard: &Heard| matches!(heard, Heard::Button { pressed: false, .. });
    let heard = world.heard(&program, released);
    let presses = heard.iter().filter(|heard| matches!(heard, Heard::Button { .. }));
    assert_eq!(presses.count(), 2, "{heard:?}");
}

#[test]
fn a_long_name_takes_a_third_of_the_screen_at_the_most_and_how_many_more_stays() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let name = "A client with a very long name ".repeat(6);
    for client in 1..=4 {
        actionsd.consent.client(client, &name, "reading Notes").unwrap();
    }
    actionsd.catches_up(&mut world);
    let (words, area) = mark(&world).unwrap();
    assert!(words.ends_with(" and 3 more"));
    assert!(area.size.w <= 1024 / 3, "{area:?}");
}

#[test]
fn a_long_list_opens_at_its_first_row_and_scrolls_by_keys_wheel_and_drag() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    for client in 1..=20 {
        actionsd.consent.client(client, &format!("Client {client}"), "reading Notes").unwrap();
    }
    actionsd.told(&mut world);
    let shown = |world: &World| -> Vec<String> {
        let rows = world.desktop.clients_listed().into_iter();
        rows.filter(|(_, at)| at.is_some()).map(|(words, _)| words).collect()
    };
    world.chord(KEY_LEFTMETA, KEY_A);
    assert_eq!(shown(&world)[0], "AI clients acting for you now");
    assert_eq!(shown(&world)[1], "Client 1: reading Notes");
    world.tap(KEY_DOWN);
    world.tap(KEY_DOWN);
    assert_eq!(shown(&world)[0], "Client 1: reading Notes");
    world.tap(KEY_END);
    assert_eq!(shown(&world).last().unwrap(), "Open the actions log");
    world.tap(KEY_HOME);
    assert_eq!(shown(&world)[0], "AI clients acting for you now");
    let rows = world.desktop.clients_listed();
    let first = rows[2].1.unwrap();
    let at = first.loc + first.size.downscale(2).to_point();
    world.point(at.x, at.y);
    let now = world.now();
    world.desktop.wheel(now, -360, 0);
    let wheeled = shown(&world)[0].clone();
    assert_ne!(wheeled, "AI clients acting for you now");
    // A drag down brings the first rows back, and its release chooses
    // nothing.
    world.button(BTN_LEFT, true);
    world.point(at.x, at.y + 300);
    world.button(BTN_LEFT, false);
    world.settle();
    assert_eq!(shown(&world)[0], "AI clients acting for you now");
    assert_eq!(actionsd.told(&mut world), []);
}

#[test]
fn a_magnified_screen_is_brought_to_a_card_and_has_the_mark_in_its_corner() {
    let mut world = World::one_screen();
    set(&mut world, r#"{"magnifier": {"on": true, "percent": 200}}"#);
    world.point(1000, 750);
    world.settle();
    let actionsd = Actionsd::on(&mut world);
    actionsd.consent.client(1, "Assistant", "reading Notes").unwrap();
    actionsd.catches_up(&mut world);
    let seen = world.desktop.viewed().unwrap();
    let (_, corner) = mark(&world).unwrap();
    let margin = Theme::basic().banner.margin;
    assert_eq!(
        corner.loc + corner.size.to_point() + Point::from((margin, margin)),
        seen.loc + seen.size
    );
    // Its presses follow it.
    press(&mut world, corner);
    assert_eq!(listed(&world).len(), 4);
    press(&mut world, corner);
    let _card = actionsd.asks(&mut world, 1, false, super::consent::change("Notes"));
    let (_, card) = world.desktop.cards().on_screen().unwrap();
    let seen = world.desktop.viewed().unwrap();
    assert!(seen.contains_rect(card), "{card:?} is not in {seen:?}");
    // The view follows the pointer again, and the mark goes with it.
    world.point(20, 700);
    world.settle();
    let seen = world.desktop.viewed().unwrap();
    let (_, corner) = mark(&world).unwrap();
    assert!(seen.contains_rect(corner), "{corner:?} is not in {seen:?}");
}
