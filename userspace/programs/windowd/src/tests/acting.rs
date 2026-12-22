// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What shows while an AI client acts for the person (ADR 1049): the mark
//! in a corner of the screen and its list, and the mark on the title bar
//! of the window the client acts in.

use input::abi::{BTN_LEFT, KEY_A, KEY_ENTER, KEY_ESC, KEY_LEFTMETA};
use smithay::utils::{Logical, Rectangle};
use window_protocols::client::ConsentTold as Told;

use super::World;
use super::consent::Actionsd;
use super::screens::set;

const WINDOW: (u32, u32) = (320, 200);

/// The rows of the list of what the clients do, while it shows.
fn listed(world: &World) -> Vec<String> {
    world.desktop.clients_listed().into_iter().map(|(words, _)| words).collect()
}

/// The mark's words, and its area.
fn mark(world: &World) -> Option<(String, Rectangle<i32, Logical>)> {
    world.desktop.status().map(|status| (status.words().to_owned(), status.area()))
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
    let heading = "AI clients acting for you now";
    assert_eq!(listed(&world), [heading, "Assistant: reading Notes", log]);
    // The list is over the mark, and follows what the clients do.
    let rows = world.desktop.clients_listed();
    assert!(rows.iter().all(|(_, at)| at.unwrap().loc.y + at.unwrap().size.h <= area.loc.y));
    actionsd.consent.client(1, "Assistant", "changing Notes").unwrap();
    actionsd.catches_up(&mut world);
    assert_eq!(listed(&world), [heading, "Assistant: changing Notes", log]);
    // What is only to be read does nothing, and stays.
    press(&mut world, rows[1].1.unwrap());
    assert_eq!(listed(&world).len(), 3);
    let log_row = world.desktop.clients_listed()[2].1.unwrap();
    press(&mut world, log_row);
    assert_eq!(listed(&world), [""; 0]);
    assert_eq!(actionsd.told(&mut world), [Told::OpenLog]);
    // A second press on the mark puts the list away.
    press(&mut world, area);
    assert_eq!(listed(&world).len(), 3);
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
    assert_eq!(actionsd.told(&mut world), [Told::OpenLog]);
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
        world.desktop.windows_acting().into_iter().map(|(_, acting)| acting).collect()
    };
    let actionsd = Actionsd::on(&mut world);
    let front = world.desktop.windows_acting()[0].0;
    // A client nobody named is not shown.
    actionsd.consent.acts(1, 0, front).unwrap();
    actionsd.catches_up(&mut world);
    assert_eq!(named(&world), [None, None]);
    actionsd.consent.client(1, "Assistant", "changing Notes").unwrap();
    actionsd.consent.acts(1, 0, front).unwrap();
    // Nor is a window there is not, or one of another process.
    actionsd.consent.acts(1, 9, front).unwrap();
    actionsd.consent.acts(1, 0, 4000).unwrap();
    actionsd.catches_up(&mut world);
    let marked = named(&world);
    assert_eq!(marked.iter().flatten().collect::<Vec<_>>(), ["Assistant"]);
    // The mark stays when the call is over, and goes with actionsd.
    actionsd.consent.done(1, 0, front).unwrap();
    actionsd.catches_up(&mut world);
    assert_eq!(named(&world), marked);
    drop(actionsd);
    world.settle();
    assert_eq!(named(&world), [None, None]);
}
