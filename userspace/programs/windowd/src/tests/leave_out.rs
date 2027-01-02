// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is never in a picture (ADR 1274), one kind of thing after another:
//! in what an app has of the screen, which it may show to anybody, and in
//! what the person keeps for themselves.

use display_pattern::pattern;
use input::abi::{KEY_LEFTMETA, KEY_SYSRQ};
use settings_file::desktop::Whose;
use window_protocols::shell::edge::{LEFT, TOP};
use window_protocols::shell::{LEFT_OUT_MOST, LENGTH_MOST, When};
use window_test::panels::{Ink, Layer, Lies};
use window_test::{Client, ContentHint, ContentPurpose};

use super::consent::{Actionsd, change};
use super::desktopd::Desktopd;
use super::glass::dress;
use super::notices::{notice, notify};
use super::screen_pictures::{at, hide};
use super::{Program, World, middle};
use crate::clients::Kind;
use crate::screen_picture::taking::Pixels;
use crate::settings::{Looks, Settings};

const SIZE: (u32, u32) = (320, 200);

/// A box as large as the panel that [`with_panel`] shows.
const WHOLE: (i32, i32, u32, u32) = (0, 0, 200, 60);

impl World {
    /// What an app has of the first screen.
    fn shared(&mut self) -> Pixels {
        self.settle();
        self.desktop.as_shared().unwrap().remove(0)
    }

    /// What the person has of it with Super+Print.
    fn own(&mut self) -> Pixels {
        self.chord(KEY_LEFTMETA, KEY_SYSRQ);
        self.picture().pixels
    }

    /// A desktop of one screen with a window of the pattern `seed` in its
    /// middle.
    fn showing(kind: Kind, seed: u32) -> (World, Program) {
        let mut world = World::one_screen();
        let program = world.program_as(kind);
        world.show(&program, SIZE, seed);
        world.settle();
        (world, program)
    }

    /// Has the settings say `text`.
    fn is_set(&mut self, text: &str) {
        let mut settings = Settings::default();
        assert_eq!(settings.lay("windowd.json", text, Whose::Person), Vec::<String>::new());
        self.desktop.set(&settings).unwrap();
        self.settle();
    }
}

/// Whether `pixels` have the pattern of `seed` from the place `from` on, in
/// a few places there.
fn tells(pixels: &Pixels, from: (u32, u32), seed: u32) -> bool {
    [(9, 9), (300, 20), (20, 180)]
        .iter()
        .any(|&(x, y)| at(pixels, (from.0 + x, from.1 + y)).0 == pattern::colour(seed, x, y))
}

/// Fails if the pictures `one` and `other` are not the same, without a word
/// on each pixel.
#[track_caller]
fn same(one: &Pixels, other: &Pixels) {
    assert!(one == other, "the pictures tell what is left out");
}

/// Shows a panel of [`WHOLE`]'s size with the pattern `seed` at the top left,
/// which leaves `boxes` out.
fn with_panel(world: &mut World, seed: u32, boxes: Vec<((i32, i32, u32, u32), When)>) -> Desktopd {
    let desktopd = Desktopd::on(world);
    let lies = Lies { size: (WHOLE.2, WHOLE.3), edges: TOP | LEFT, margin: [0; 4], reserve: 0 };
    let show = move |client: &mut Client| {
        client.show_panel(0, Layer::Top, lies, Ink::Pattern(seed))?;
        client.leave_out_of_panel(0, &boxes)
    };
    world.ask(&desktopd.program, show).unwrap();
    world.settle();
    desktopd
}

#[test]
fn nothing_is_captured_while_the_session_is_locked_or_the_desktop_is_not_in_front() {
    let (mut world, _program) = World::showing(Kind::Own, 7);
    assert_eq!(world.desktop.as_shared().unwrap().len(), 1);
    // The trusted prompt and the shield over a paused session are in front.
    world.kernel.borrow_mut().lend(false);
    world.settle();
    assert!(!world.desktop.front());
    assert!(world.desktop.as_shared().unwrap().is_empty());
    world.kernel.borrow_mut().lend(true);
    world.settle();
    assert_eq!(world.desktop.as_shared().unwrap().len(), 1);
    let now = world.now();
    world.desktop.lock(true, now);
    assert!(world.desktop.as_shared().unwrap().is_empty());
}

#[test]
fn a_card_is_a_plate_and_says_nothing_of_what_it_asks() {
    // Names as wide as each other, so that the cards are.
    let shown = ["Pony", "Ynop"].map(|app| {
        let (mut world, _program) = World::showing(Kind::Own, 7);
        let actionsd = Actionsd::on(&mut world);
        let _card = actionsd.asks(&mut world, 1, false, change(app));
        assert!(world.desktop.cards().over().is_some());
        world.shared()
    });
    same(&shown[0], &shown[1]);
    let (mut world, _program) = World::showing(Kind::Own, 7);
    assert!(world.shared() != shown[0], "it says that something is there");
}

#[test]
fn a_window_that_is_private_elevated_or_kept_out_is_a_plate() {
    let kept = r#"{"capture": {"kept_out": {"org.dukovo.window-test": true}}}"#;
    let from = middle(SIZE);
    for (kind, private, kept) in
        [(Kind::Elevated, false, ""), (Kind::Own, true, ""), (Kind::Own, false, kept)]
    {
        let (mut world, program) = World::showing(kind, 7);
        if private {
            hide(&mut world, &program);
        }
        if !kept.is_empty() {
            assert!(tells(&world.shared(), from, 7));
            world.is_set(kept);
        }
        assert!(!tells(&world.shared(), from, 7));
        // What the person keeps from others is in their own pictures.
        assert_eq!(tells(&world.own(), from, 7), !kept.is_empty());
        // The screen shows it.
        assert_eq!(world.colour(from.0 + 9, from.1 + 9), pattern::colour(7, 9, 9));
    }
}

#[test]
fn the_glass_over_a_window_that_is_kept_out_shows_nothing_of_it() {
    let shown = [7, 9].map(|seed| {
        let mut world = World::one_screen();
        dress(&mut world, Looks { glass: true, ..Looks::default() });
        let behind = world.program_as(Kind::Elevated);
        world.show(&behind, SIZE, seed);
        let front = world.program();
        world.show(&front, SIZE, 5);
        world.shared()
    });
    same(&shown[0], &shown[1]);
}

#[test]
fn what_desktopd_leaves_out_of_a_panel_is_a_plate_in_every_picture() {
    let (mut world, _program) = World::showing(Kind::Own, 7);
    let _desktopd = with_panel(&mut world, 3, vec![((0, 0, 100, 60), When::Always)]);
    for pixels in [world.shared(), world.own()] {
        assert_ne!(at(&pixels, (9, 9)).0, pattern::colour(3, 9, 9));
        assert_eq!(at(&pixels, (150, 9)).0, pattern::colour(3, 150, 9), "beside the box");
    }
    assert_eq!(world.colour(9, 9), pattern::colour(3, 9, 9));
}

#[test]
fn what_desktopd_keeps_from_apps_is_a_plate_for_them_and_shows_in_the_persons_pictures() {
    let all = (0, 0, LENGTH_MOST, LENGTH_MOST);
    let shown = [3, 4].map(|seed| {
        let (mut world, _program) = World::showing(Kind::Own, 7);
        let _desktopd = with_panel(&mut world, seed, vec![(all, When::Shared)]);
        assert_eq!(at(&world.own(), (9, 9)).0, pattern::colour(seed, 9, 9));
        assert_eq!(world.colour(9, 9), pattern::colour(seed, 9, 9));
        world.shared()
    });
    same(&shown[0], &shown[1]);
}

#[test]
fn a_menu_of_a_panel_that_is_left_out_whole_is_left_out_with_it() {
    for (wide, kept) in [(LENGTH_MOST, true), (WHOLE.2 - 1, false)] {
        let shown = [21, 22].map(|seed| {
            let (mut world, _program) = World::showing(Kind::Own, 7);
            let all = (0, 0, wide, LENGTH_MOST);
            let desktopd = with_panel(&mut world, 3, vec![(all, When::Shared)]);
            let place = world.ask(&desktopd.program, move |client| {
                client.panel_popup(0, (120, 80), (10, 70), seed, false).unwrap()
            });
            world.settle();
            let from = (place.0 as u32, place.1 as u32);
            let on = (from.0 + 30, from.1 + 30);
            assert_eq!(at(&world.own(), on).0, pattern::colour(seed, 30, 30));
            world.shared()
        });
        assert_eq!(shown[0] == shown[1], kept, "{wide}");
    }
}

#[test]
fn a_panel_with_more_boxes_than_there_may_be_is_left_out_whole() {
    let (mut world, _program) = World::showing(Kind::Own, 7);
    let boxes = |count: usize| vec![((0, 0, 4, 4), When::Always); count];
    let desktopd = with_panel(&mut world, 3, boxes(LEFT_OUT_MOST));
    assert_eq!(at(&world.shared(), (150, 9)).0, pattern::colour(3, 150, 9));
    let more = boxes(LEFT_OUT_MOST + 1);
    let leave = move |client: &mut Client| client.leave_out_of_panel(0, &more);
    world.ask(&desktopd.program, leave).unwrap();
    assert_ne!(at(&world.shared(), (150, 9)).0, pattern::colour(3, 150, 9));
}

#[test]
fn the_keys_of_a_keyboard_are_left_out_while_a_secret_is_typed_or_may_be() {
    let (mut world, program) = World::showing(Kind::Own, 7);
    let _desktopd = with_panel(&mut world, 3, vec![(WHOLE, When::Secret)]);
    let shows = |world: &mut World| {
        let shown = at(&world.shared(), (9, 9)).0 == pattern::colour(3, 9, 9);
        assert_eq!(at(&world.own(), (9, 9)).0 == pattern::colour(3, 9, 9), shown);
        shown
    };
    assert!(!shows(&mut world), "the program says nothing of its field");
    world.ask(&program, Client::use_text_input).unwrap();
    world.settle();
    for (purpose, hints, shown) in [
        (ContentPurpose::Normal, ContentHint::None, true),
        (ContentPurpose::Password, ContentHint::None, false),
        (ContentPurpose::Normal, ContentHint::None, true),
        (ContentPurpose::Pin, ContentHint::None, false),
        (ContentPurpose::Normal, ContentHint::HiddenText, false),
        (ContentPurpose::Digits, ContentHint::SensitiveData, false),
    ] {
        let enable = move |client: &mut Client| client.enable_text_input(purpose, hints, "", 0);
        world.ask(&program, enable).unwrap();
        assert_eq!(shows(&mut world), shown, "{purpose:?} {hints:?}");
    }
}

#[test]
fn a_notification_is_a_plate_for_others_and_itself_for_the_person() {
    let shown = ["Pony", "Ynop"].map(|title| {
        let mut world = World::one_screen();
        notify(&mut world, notice(title));
        (world.shared(), world.own())
    });
    same(&shown[0].0, &shown[1].0);
    let apart = shown[0].1 != shown[1].1;
    assert!(apart, "the person's own has its words");
}
