// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A title bar shared with a window's program (ADR 0720), the person's
//! say in it, and a program that asks who decorates its window.

use std::time::Duration;

use input::abi::{BTN_LEFT, KEY_ENTER, KEY_LEFTALT, KEY_SPACE, KEY_UP};
use window_frame::panel::Entry;
use window_frame::theme::Size;
use window_frame::{Bar, Layout, Rect, Shape, Theme};
use window_test::{BarSaid, Client, Decoration, Heard, Mode, Open, Scheme, ToneSaid};

use super::window_menu::menu_of;
use super::{PATIENCE, Program, World, framed, look};
use crate::look::Places;
use crate::screens::BACKGROUND;
use crate::settings::Looks;

/// The size of a window's surface under a title bar that is windowd's
/// whole, and under one that is shared: the bar's rows higher.
const FULL: (u32, u32) = (600, 400);
const SHARED: (u32, u32) = (600, 436);

/// What a program is told of a shared bar in the Basic look.
pub(super) const SHARED_BAR: BarSaid =
    BarSaid { mode: Mode::Shared, height: 36, left: 30, right: 226 };
pub(super) const FULL_BAR: BarSaid = BarSaid { mode: Mode::Full, ..SHARED_BAR };

/// The part of the bar the test program asks for, from its window's
/// corner.
const REGION: (i32, i32, i32, i32) = (40, 4, 200, 28);

/// The application the test program says its windows are of.
const APP: &str = "org.dukovo.window-test";

/// The frame of a window whose surface is `size`, with a title bar
/// that is `bar`'s and the program's `region` of it.
fn layout_of(size: (u32, u32), shape: Shape, bar: Bar, region: Option<Rect>) -> Layout {
    Layout::of(&Theme::basic(), (size.0 as i32, size.1 as i32), shape, bar, region)
}

/// The frame of a window that shares its bar and draws [`REGION`] of
/// it.
fn shared(size: (u32, u32), shape: Shape) -> Layout {
    let (x, y, width, height) = REGION;
    layout_of(size, shape, Bar::Shared, Some(Rect::new(x, y, width, height)))
}

/// The window menu's lines for a window that shares its bar or may,
/// with the line for the full bar ticked or not.
fn menu(full: bool) -> Vec<Entry<'static>> {
    let on: &[&str] = if full { &["Full title bar for this app"] } else { &[] };
    menu_of(&["Restore"], on, true)
}

impl World {
    /// A program whose window asks for the bar from the first and
    /// shows with [`REGION`] of it, the pattern of the seed 7 all over
    /// its surface.
    pub(super) fn sharing(&mut self) -> Program {
        let program = self.program();
        let said = self.ask(&program, |client| {
            client.open(Open { shares_bar: true, ..Open::default() }).unwrap();
            client.region(REGION).unwrap();
            client.bar().unwrap()
        });
        assert_eq!(said, Some(SHARED_BAR));
        self.show(&program, SHARED, 7);
        program
    }

    /// Chooses the line for the full bar in the menu of the window in
    /// front, by the keys.
    pub(super) fn choose_full_bar(&mut self) {
        self.chord(KEY_LEFTALT, KEY_SPACE);
        // Up from no line is the last, Close; above it are the picture's
        // and the bar's.
        for _ in 0..3 {
            self.tap(KEY_UP);
        }
        self.tap(KEY_ENTER);
        self.settle();
    }
}

#[test]
fn a_program_draws_its_region_of_a_shared_bar_and_windowd_the_rest() {
    let mut world = World::one_screen();
    world.sharing();
    // The frame's box is what it is around a window of the same
    // content under windowd's whole bar.
    let (full, corner) = framed(FULL);
    let layout = shared(SHARED, Shape::Normal);
    assert_eq!(layout.frame, full.frame);
    assert_eq!(layout.region, Some(Rect::new(45, 4, 200, 28)));
    // The bar is windowd's but for the region, with no title in it;
    // the region and the content are the program's own pixels, each
    // where the program drew it.
    world.shows_frame(&layout, corner, &look(true));
    world.shows_own(&layout, corner, 7);
    // Outside the frame's round corners the desktop shows, not the
    // window's own top rows.
    assert_eq!(world.colour(corner.0 as u32, corner.1 as u32), BACKGROUND);
    assert_eq!(world.colour((corner.0 + 609) as u32, corner.1 as u32), BACKGROUND);
}

#[test]
fn what_a_program_leaves_see_through_in_its_region_shows_the_bar() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let (_, corner) = framed(FULL);
    let layout = shared(SHARED, Shape::Normal);
    // Pixels that cover all are the program's own, in the region as in
    // the content.
    world.shows_own(&layout, corner, 7);
    // A surface that covers nothing: the region shows the bar's own
    // fill, as the bar is beside it, and not the desktop behind the
    // window.
    world.ask(&program, |client| {
        client.cover(false);
        client.show_plain(SHARED, 0).unwrap();
        let frame = |heard: &Heard| matches!(heard, Heard::Frame(_)).then_some(());
        client.wait(PATIENCE, frame).unwrap();
    });
    world.shows_frame(&layout, corner, &look(true));
    world.shows_bar_in_region(&layout, corner, &look(true));
    let region = layout.region.unwrap();
    let middle = ((corner.0 + region.x + 100) as u32, (corner.1 + region.y + 14) as u32);
    assert_ne!(world.colour(middle.0, middle.1), BACKGROUND);
    // A second window in front, clear of the first's bar: the first
    // is not the one worked in, and neither is its bar under the
    // region.
    let second = world.program();
    world.show(&second, (100, 60), 8);
    world.shows_bar_in_region(&layout, corner, &look(false));
    // Back in front, by a press on its frame.
    world.click(corner.0 + 300, corner.1 + 2);
    world.heard(&program, |heard| *heard == Heard::Keyboard(true));
    world.settle();
    world.shows_bar_in_region(&layout, corner, &look(true));
    // Maximized, the region shows the bar of a maximized window.
    world.ask(&program, |client| client.maximize(true).unwrap());
    world.ask(&program, |client| {
        let asked = |heard: &Heard| match heard {
            Heard::Size { width: 1024, height: 768, maximized: true } => Some(()),
            _ => None,
        };
        client.wait(PATIENCE, asked).unwrap();
        client.show_plain((1024, 768), 0).unwrap();
        let frame = |heard: &Heard| matches!(heard, Heard::Frame(_)).then_some(());
        client.wait(PATIENCE, frame).unwrap();
    });
    world.settle();
    world.shows_bar_in_region(&shared((1024, 768), Shape::Maximized), (0, 0), &look(true));
}

#[test]
fn a_header_the_frame_goes_on_under_shows_it_from_the_next_commit() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let (_, corner) = framed(FULL);
    let plain = shared(SHARED, Shape::Normal);
    world.ask(&program, |client| client.glass(34).unwrap());
    world.settle();
    world.shows_frame(&plain, corner, &look(true));
    let show = |client: &mut Client, size| {
        client.cover(false);
        client.show_plain(size, 0).unwrap();
        let frame = |heard: &Heard| matches!(heard, Heard::Frame(_)).then_some(());
        client.wait(PATIENCE, frame).unwrap();
    };
    world.ask(&program, move |client| show(client, SHARED));
    let header = plain.extended(34);
    world.shows_frame(&header, corner, &look(true));
    world.shows_bar_in_region(&header, corner, &look(true));
    // It holds under a bar that is windowd's whole too.
    world.choose_full_bar();
    assert_eq!(world.ask(&program, |client| client.bar().unwrap()), Some(FULL_BAR));
    world.ask(&program, move |client| show(client, FULL));
    world.settle();
    let (full, _) = framed(FULL);
    world.shows_frame(&full.extended(34), corner, &look(true));
    // None is none again.
    world.ask(&program, |client| client.glass(0).unwrap());
    world.ask(&program, move |client| show(client, FULL));
    world.settle();
    world.shows_frame(&full, corner, &look(true));
}

#[test]
fn a_program_gives_the_bar_back_and_asks_for_it_again() {
    let mut world = World::one_screen();
    let program = world.sharing();
    for (share, said) in [(false, FULL_BAR), (true, SHARED_BAR)] {
        world.ask(&program, move |client| client.share(share).unwrap());
        world.settle();
        assert_eq!(world.ask(&program, |client| client.bar().unwrap()), Some(said));
    }
    // The person's word stands above the program's.
    world.choose_full_bar();
    world.ask(&program, |client| client.share(true).unwrap());
    world.settle();
    assert_eq!(world.ask(&program, |client| client.bar().unwrap()), Some(FULL_BAR));
}

#[test]
fn a_region_is_cut_to_what_windowd_keeps_and_changes_with_a_commit() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let (_, corner) = framed(FULL);
    // All of the bar asked for: the icon, the buttons and the strip to
    // move the window by stay windowd's. It is the window's when the
    // program next draws.
    world.ask(&program, |client| client.region((0, 0, 600, 36)).unwrap());
    world.settle();
    world.shows_frame(&shared(SHARED, Shape::Normal), corner, &look(true));
    world.show(&program, SHARED, 8);
    let all = layout_of(SHARED, Shape::Normal, Bar::Shared, Some(Rect::new(0, 0, 600, 36)));
    assert_eq!(all.region, Some(Rect::new(35, 1, 600 - 30 - 226, 35)));
    world.shows_frame(&all, corner, &look(true));
    world.shows_own(&all, corner, 8);
    // A region of no size, or out of all range, is none.
    for none in [(40, 4, 0, 28), (40, 4, -5, 28), (i32::MAX, i32::MIN, i32::MAX, i32::MAX)] {
        world.ask(&program, move |client| client.region(none).unwrap());
        world.show(&program, SHARED, 9);
        let bare = layout_of(SHARED, Shape::Normal, Bar::Shared, None);
        world.shows_frame(&bare, corner, &look(true));
        world.shows_own(&bare, corner, 9);
    }
}

#[test]
fn the_pointer_is_the_program_s_in_its_region_and_windowd_s_in_the_rest_of_the_bar() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let (_, (left, top)) = framed(FULL);
    let layout = shared(SHARED, Shape::Normal);
    let region = layout.region.unwrap();
    world.told(&program);
    // In the region, the program hears the pointer and its button, at
    // the place of its own surface.
    world.click(left + region.x + 10, top + region.y + 5);
    world.settle();
    let own = (f64::from(REGION.0) + 10.5, f64::from(REGION.1) + 5.5);
    let button = |pressed| Heard::Button { code: u32::from(BTN_LEFT), pressed };
    assert_eq!(world.told(&program), [Heard::Motion(own.0, own.1), button(true), button(false)]);
    // Beside it the bar is windowd's: the pointer leaves the program,
    // and a drag there moves the window.
    world.point(left + region.right() + 10, top + 20);
    world.settle();
    assert_eq!(world.told(&program), [Heard::Leave]);
    world.button(BTN_LEFT, true);
    world.point(left + region.right() + 110, top + 70);
    world.button(BTN_LEFT, false);
    world.settle();
    assert_eq!(world.told(&program), []);
    world.shows_frame(&layout, (left + 100, top + 50), &look(true));
    world.shows_own(&layout, (left + 100, top + 50), 7);
}

#[test]
fn a_bar_changes_hands_when_the_program_has_drawn_for_it_and_the_frame_stays() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, FULL, 7);
    let (full, corner) = framed(FULL);
    // The program asks for the bar once its window shows: it is told
    // the bar is shared, and the frame is as it was until the program
    // has drawn the window the bar's rows higher.
    let said = world.ask(&program, |client| {
        client.share_bar().unwrap();
        client.region(REGION).unwrap();
        client.bar().unwrap()
    });
    assert_eq!(said, Some(SHARED_BAR));
    world.settle();
    world.shows_frame(&full, corner, &look(true));
    world.shows_own(&full, corner, 7);
    world.show(&program, SHARED, 8);
    let layout = shared(SHARED, Shape::Normal);
    world.shows_frame(&layout, corner, &look(true));
    world.shows_own(&layout, corner, 8);
    // It gives the bar back: again the frame waits for the program.
    world.ask(&program, |client| client.give_bar_back().unwrap());
    world.settle();
    world.shows_frame(&layout, corner, &look(true));
    world.show(&program, FULL, 9);
    world.shows_frame(&full, corner, &look(true));
    world.shows_own(&full, corner, 9);
}

#[test]
fn a_window_that_keeps_its_full_bar_after_sharing_it_is_told_the_bar_is_full() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let said = world.ask(&program, |client| {
        client.hint(window_protocols::client::TitleBar::keep_full).unwrap();
        client.bar().unwrap()
    });
    assert_eq!(said.map(|said| said.mode), Some(window_test::Mode::Full));
}

#[test]
fn a_window_that_keeps_its_full_bar_from_the_first_has_the_size_its_program_chose() {
    let mut world = World::one_screen();
    let program = world.program();
    world.ask(&program, |client| {
        client.open(Open { keeps_bar: true, ..Open::default() }).unwrap();
        assert_eq!(client.bar().unwrap(), Some(FULL_BAR));
        while let Ok(heard) = client.heard(Duration::ZERO) {
            assert!(!matches!(heard, Heard::Size { .. }), "{heard:?}");
        }
    });
    world.show(&program, FULL, 7);
    let (layout, corner) = framed(FULL);
    world.shows_frame(&layout, corner, &look(true));
    world.shows_own(&layout, corner, 7);
}

#[test]
fn a_window_of_a_size_windowd_gave_is_asked_for_the_bar_s_rows_more_or_fewer() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, FULL, 7);
    world.ask(&program, |client| client.maximize(true).unwrap());
    assert_eq!(world.follow(&program, FULL, 7), ((1024, 732), true));
    // Maximized under a shared bar, the window's surface is the whole
    // screen.
    world.ask(&program, |client| {
        client.share_bar().unwrap();
        client.region(REGION).unwrap();
    });
    assert_eq!(world.follow(&program, FULL, 8), ((1024, 768), true));
    let layout = shared((1024, 768), Shape::Maximized);
    assert_eq!(layout.region, Some(Rect::new(40, 4, 200, 28)));
    world.shows_frame(&layout, (0, 0), &look(true));
    world.shows_own(&layout, (0, 0), 8);
    // Restored, it has the frame it had, around a surface the bar's
    // rows higher than before.
    world.ask(&program, |client| client.maximize(false).unwrap());
    assert_eq!(world.follow(&program, FULL, 9), (SHARED, false));
    let (_, corner) = framed(FULL);
    world.shows_frame(&shared(SHARED, Shape::Normal), corner, &look(true));
    world.ask(&program, |client| client.give_bar_back().unwrap());
    assert_eq!(world.follow(&program, FULL, 10), (FULL, false));
    world.shows_frame(&framed(FULL).0, corner, &look(true));
    world.shows_own(&framed(FULL).0, corner, 10);
}

#[test]
fn a_window_that_asks_to_be_maximized_and_for_the_bar_first_shows_over_the_whole_screen() {
    let mut world = World::one_screen();
    let program = world.program();
    world.ask(&program, |client| {
        client.open(Open { maximized: true, shares_bar: true, ..Open::default() }).unwrap();
        client.region(REGION).unwrap();
    });
    assert_eq!(world.follow(&program, FULL, 7), ((1024, 768), true));
    let layout = shared((1024, 768), Shape::Maximized);
    world.shows_frame(&layout, (0, 0), &look(true));
    world.shows_own(&layout, (0, 0), 7);
}

#[test]
fn a_window_under_a_shared_bar_is_resized_by_its_surface_and_keeps_a_row_below_the_bar() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let (full, (left, top)) = framed(FULL);
    // The right edge: the surface is as much wider, and as high as it
    // was, the bar's rows with it.
    let edge = left + full.frame.w - 2;
    world.point(edge, top + 200);
    world.button(BTN_LEFT, true);
    world.point(edge + 40, top + 200);
    assert_eq!(world.follow(&program, SHARED, 8), ((640, 436), false));
    world.button(BTN_LEFT, false);
    world.settle();
    let wider = shared((640, 436), Shape::Normal);
    world.shows_frame(&wider, (left, top), &look(true));
    world.shows_own(&wider, (left, top), 8);
    // The bottom edge, taken above the top: the bar stays whole, with
    // a row of content below it.
    let bottom = top + full.frame.h - 2;
    world.point(left + 300, bottom);
    world.button(BTN_LEFT, true);
    world.point(left + 300, 0);
    assert_eq!(world.follow(&program, SHARED, 9), ((640, 37), false));
    world.button(BTN_LEFT, false);
    world.settle();
    let least = shared((640, 37), Shape::Normal);
    world.shows_frame(&least, (left, top), &look(true));
    world.shows_own(&least, (left, top), 9);
}

#[test]
fn the_person_gives_an_application_the_full_bar_from_the_window_menu_and_takes_it_back() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let (full, corner) = framed(FULL);
    // The menu of a window that shares its bar has a line for it.
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.settle();
    let under_bar = (corner.0, corner.1 + 36);
    world.shows_menu(&menu(false), None, under_bar);
    for _ in 0..3 {
        world.tap(KEY_UP);
    }
    world.settle();
    world.shows_menu(&menu(false), Some(12), under_bar);
    world.tap(KEY_ENTER);
    world.settle();
    // Chosen, the program is told the bar is windowd's whole, and
    // asked to draw its window so. The choice is there to be kept in
    // the person's settings, once.
    assert_eq!(world.ask(&program, |client| client.bar().unwrap()), Some(FULL_BAR));
    // Its frame stays as high as it was: the program chose the size, and
    // draws fewer rows for the bar's.
    let heard = world.told(&program);
    let last = heard.iter().rev().find_map(|heard| match heard {
        Heard::Size { width, height, .. } => Some((*width as u32, *height as u32)),
        _ => None,
    });
    assert_eq!(last, Some(FULL), "{heard:?}");
    assert_eq!(world.desktop.chosen(), [(APP.to_owned(), false)]);
    assert!(world.desktop.chosen().is_empty());
    world.show(&program, FULL, 8);
    world.shows_frame(&full, corner, &look(true));
    world.shows_own(&full, corner, 8);
    // The line is ticked now, and choosing it again lets the
    // application share.
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.settle();
    world.shows_menu(&menu(true), None, under_bar);
    for _ in 0..3 {
        world.tap(KEY_UP);
    }
    world.tap(KEY_ENTER);
    world.settle();
    assert_eq!(world.ask(&program, |client| client.bar().unwrap()), Some(SHARED_BAR));
    assert_eq!(world.desktop.chosen(), [(APP.to_owned(), true)]);
    world.show(&program, SHARED, 9);
    world.shows_frame(&shared(SHARED, Shape::Normal), corner, &look(true));
}

#[test]
fn the_person_s_choice_holds_for_every_window_of_the_application_and_those_to_come() {
    let mut world = World::one_screen();
    let first = world.sharing();
    world.choose_full_bar();
    assert_eq!(world.ask(&first, |client| client.bar().unwrap()), Some(FULL_BAR));
    // A window of the same application that asks afterwards is told
    // the bar is windowd's from the first.
    let second = world.program();
    let said = world.ask(&second, |client| {
        client.open(Open { shares_bar: true, ..Open::default() }).unwrap();
        client.bar().unwrap()
    });
    assert_eq!(said, Some(FULL_BAR));
    world.show(&second, FULL, 8);
    // Both are told when the person lets the application share again:
    // the second is in front and has the menu.
    world.choose_full_bar();
    assert_eq!(world.ask(&first, |client| client.bar().unwrap()), Some(SHARED_BAR));
    assert_eq!(world.ask(&second, |client| client.bar().unwrap()), Some(SHARED_BAR));
}

#[test]
fn a_program_that_shares_the_bar_is_told_its_tone_and_again_when_the_look_changes() {
    let mut world = World::one_screen();
    let program = world.sharing();
    // The dark scheme, with the colour in the middle of the bar's rows
    // and the title's white.
    let number = |colour: window_frame::Colour| {
        u32::from(colour.red) << 16 | u32::from(colour.green) << 8 | u32::from(colour.blue)
    };
    let basic = Theme::basic();
    let dark = ToneSaid {
        scheme: Scheme::Dark,
        ground: number(basic.active.fill.at(basic.bar / 2, 480)),
        words: 0xff_ffff,
    };
    assert_eq!(world.ask(&program, |client| client.tone().unwrap()), Some(dark));
    // The person chooses the light scheme: the program hears its tone,
    // dark words on a pale ground, and the bar is whose it was.
    let looks = Looks { scheme: window_frame::theme::Scheme::Light, ..Looks::default() };
    let places =
        Places { themes: Vec::new(), pointers: Vec::new(), fonts: "/no/fonts/here".into() };
    let (dress, _) = world.desktop.dress().as_set(&looks, &places);
    let light = dress.theme;
    world.desktop.dress_in(dress);
    world.settle();
    let said = world.ask(&program, |client| (client.tone().unwrap(), client.bar().unwrap()));
    let tone = ToneSaid {
        scheme: Scheme::Light,
        ground: number(light.active.fill.at(light.bar / 2, 480)),
        words: number(light.active.title),
    };
    assert_eq!(said, (Some(tone), Some(SHARED_BAR)));
    assert_ne!(tone.ground, dark.ground);
    // A program that asks for no part of the bar hears nothing of it.
    let other = world.program();
    world.show(&other, FULL, 8);
    assert_eq!(world.ask(&other, |client| client.tone().unwrap()), None);
}

#[test]
fn a_program_that_shares_the_bar_is_told_its_sizes_again_when_they_alone_change() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let places =
        Places { themes: Vec::new(), pointers: Vec::new(), fonts: "/no/fonts/here".into() };
    for size in [Size::Largest, Size::Normal] {
        let (dress, _) = world.desktop.dress().as_set(&Looks { size, ..Looks::default() }, &places);
        let (left, right) = Layout::insets(&dress.theme);
        let told = BarSaid {
            mode: Mode::Shared,
            height: dress.theme.bar as u32,
            left: left as u32,
            right: right as u32,
        };
        world.desktop.dress_in(dress);
        world.settle();
        assert_eq!(world.ask(&program, |client| client.bar().unwrap()), Some(told), "{size:?}");
        assert_eq!(told == SHARED_BAR, size == Size::Normal);
    }
}

#[test]
fn a_program_of_the_protocols_first_version_hears_of_the_bar_and_never_of_its_tone() {
    let mut world = World::one_screen();
    let old = world.program();
    let said = world.ask(&old, |client| {
        client.speak_title_bars_of(1);
        client.open(Open { shares_bar: true, ..Open::default() }).unwrap();
        client.region(REGION).unwrap();
        (client.bar().unwrap(), client.tone().unwrap())
    });
    assert_eq!(said, (Some(SHARED_BAR), None));
    world.show(&old, SHARED, 7);
    // Another look changes the bar it shares, and it is told no tone.
    let looks = Looks { scheme: window_frame::theme::Scheme::Light, ..Looks::default() };
    let places =
        Places { themes: Vec::new(), pointers: Vec::new(), fonts: "/no/fonts/here".into() };
    let (dress, _) = world.desktop.dress().as_set(&looks, &places);
    world.desktop.dress_in(dress);
    world.settle();
    world.told(&old);
    let said = world.ask(&old, |client| (client.bar().unwrap(), client.tone().unwrap()));
    assert_eq!(said, (Some(SHARED_BAR), None));
}

#[test]
fn a_program_that_names_no_part_of_the_bar_yet_is_told_the_tone_all_the_same() {
    // As the boot test of the looks asks what the desktop's look is
    // (window-test looks): a second window that asks for a part of its
    // bar and names none, which goes once it has heard the tone.
    let mut world = World::one_screen();
    let first = world.program();
    world.show(&first, FULL, 7);
    world.told(&first);
    let asks = world.program();
    world.ask(&asks, |client| {
        client.open(Open { shares_bar: true, ..Open::default() }).unwrap();
    });
    world.show(&asks, (200, 120), 11);
    let tone = world.ask(&asks, |client| client.tone().unwrap());
    assert_eq!(tone.map(|tone| tone.scheme), Some(Scheme::Dark));
    let heard = world.told(&first);
    assert!(heard.contains(&Heard::Keyboard(false)), "{heard:?}");
    // It goes: the first window is the one worked in again, with the
    // keys.
    drop(asks);
    world.settle();
    let heard = world.told(&first);
    assert!(
        heard.contains(&Heard::Keyboard(true)) && heard.contains(&Heard::Active(true)),
        "{heard:?}"
    );
}

#[test]
fn a_second_title_bar_object_for_a_window_ends_the_program() {
    let mut world = World::one_screen();
    let program = world.sharing();
    let again = world.ask(&program, Client::share_bar);
    let said = again.unwrap_err();
    assert!(said.contains("already"), "{said}");
    world.settle();
    let (_, corner) = framed(FULL);
    assert_eq!(world.colour((corner.0 + 300) as u32, (corner.1 + 200) as u32), BACKGROUND);
}

#[test]
fn a_program_that_asks_who_decorates_its_window_is_told_windowd_does() {
    let mut world = World::one_screen();
    let decorated = |heard: &Heard| matches!(heard, Heard::Decorated { .. });
    // A toolkit says how it would have the window decorated before the
    // window is first configured, and is answered with that configure.
    let early = world.program();
    world.ask(&early, |client| {
        client.open(Open { decoration: Some(Decoration::Own), ..Open::default() }).unwrap();
    });
    let heard = world.heard(&early, decorated);
    assert_eq!(heard.last(), Some(&Heard::Decorated { by_server: true }));
    world.show(&early, FULL, 7);
    let (full, corner) = framed(FULL);
    world.shows_frame(&full, corner, &look(true));
    world.shows_own(&full, corner, 7);
    // Whatever it asks afterwards, nothing changes for it to hear.
    for how in [Decoration::Either, Decoration::Own, Decoration::Servers] {
        world.ask(&early, move |client| client.decorate(how).unwrap());
        let heard = world.told(&early);
        assert!(!heard.iter().any(decorated), "{how:?}: {heard:?}");
    }
    world.shows_frame(&full, corner, &look(true));
    // One that asks once its window shows is answered then.
    let late = world.program();
    world.show(&late, FULL, 8);
    world.ask(&late, |client| client.decorate(Decoration::Own).unwrap());
    let heard = world.heard(&late, decorated);
    assert_eq!(heard.last(), Some(&Heard::Decorated { by_server: true }));
}
