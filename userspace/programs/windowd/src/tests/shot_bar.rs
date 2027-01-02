// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! desktopd's bar of a picture of the screen (ADR 1317): who hears the
//! person while they mark, what a press on the bar does, that nobody but the
//! person presses it, that it is in no picture, and windowd's own bar where
//! desktopd shows none.

use display_pattern::pattern;
use input::abi::{
    BTN_LEFT, KEY_ENTER, KEY_ESC, KEY_LEFTALT, KEY_LEFTMETA, KEY_RIGHT, KEY_SPACE, KEY_SYSRQ,
    KEY_TAB,
};
use window_protocols::client::{ShellShots, ShotChoice, ShotChoices, ShotsTold};
use window_protocols::shell::edge::BOTTOM;
use window_protocols::shell::{SHOT_BAR, Shot};
use window_test::panels::{Backdrop, Ink, Keyboard, Layer, Lies};
use window_test::{Client, Heard};

use super::consent::{Actionsd, change};
use super::desktopd::Desktopd;
use super::moving::pass;
use super::screens::{set, to_second};
use super::{Program, World, middle};
use crate::screen_picture::marking::Way;
use crate::settings::Settings;
use crate::shell_protocol::HANGS_NS;

/// The bar of these tests: 400 by 48 points, 24 over the bottom.
const LIES: Lies = Lies { size: (400, 48), edges: BOTTOM, margin: [0, 0, 24, 0], reserve: 0 };

/// A place on it, and what is drawn there.
pub(super) const ON_BAR: (i32, i32) = (512, 720);

/// The pattern the bar is drawn with.
const SEED: u32 = 3;

fn bar_shows(world: &mut World) -> bool {
    let at = (ON_BAR.0 as u32, ON_BAR.1 as u32);
    world.colour(at.0, at.1) == pattern::colour(SEED, at.0 - 312, at.1 - 696)
}

/// A desktop with a window, and a desktopd that draws the bar.
pub(super) struct Bar {
    pub(super) world: World,
    program: Program,
    pub(super) desktopd: Desktopd,
    pub(super) shots: ShellShots,
}

impl Bar {
    fn with(mut world: World, program: Program) -> Bar {
        let desktopd = Desktopd::on(&mut world);
        let shots = desktopd.shell.shots().unwrap();
        desktopd.told(&mut world);
        Bar { world, program, desktopd, shots }
    }

    pub(super) fn new() -> Bar {
        let mut world = World::one_screen();
        let program = world.program();
        world.show(&program, (320, 200), 7);
        Bar::with(world, program)
    }

    /// What desktopd was told since this was last asked.
    fn told(&mut self) -> Vec<Option<ShotChoices>> {
        self.desktopd.told(&mut self.world);
        let told = self.shots.told().into_iter();
        told.map(|told| match told {
            ShotsTold::Bar(_, choices) => Some(choices),
            ShotsTold::NoBar => None,
            other => panic!("{other:?}"),
        })
        .collect()
    }

    /// The person presses Print, and desktopd shows its bar.
    fn opens(&mut self) {
        self.world.tap(KEY_SYSRQ);
        assert_eq!(self.told(), [Some(ShotChoices::default())]);
        self.shows();
    }

    fn shows(&mut self) {
        self.shows_named(SHOT_BAR);
    }

    /// desktopd shows a panel of this name where the bar is.
    pub(super) fn shows_named(&mut self, name: &'static str) {
        self.asks(move |client| {
            let panel = client.make_panel_named(0, Layer::Top, LIES, name)?;
            client.behave_panel(panel, Keyboard::OnDemand, Backdrop::None, false)?;
            client.commit_panel(panel)?;
            client.draw_panel(panel, Ink::Pattern(SEED))
        });
        self.world.settle();
    }

    pub(super) fn asks<T: Send + 'static>(
        &mut self,
        job: impl FnOnce(&mut Client) -> Result<T, String> + Send + 'static,
    ) -> T {
        self.world.ask(&self.desktopd.program, job).unwrap()
    }

    /// The person presses the bar with the pointer: the serial of that.
    pub(super) fn pressed(&mut self) -> u32 {
        self.world.point(ON_BAR.0, ON_BAR.1);
        self.world.button(BTN_LEFT, true);
        self.world.button(BTN_LEFT, false);
        self.desktopd.told(&mut self.world);
        self.asks(|client| Ok(client.input_serial())).unwrap()
    }

    fn chooses(&mut self, choice: ShotChoice) {
        let serial = self.pressed();
        self.shots.choose(choice, serial).unwrap();
        self.told();
    }

    fn marks(&self) -> bool {
        self.world.desktop.picturing().0.is_some()
    }

    fn way(&self) -> Way {
        self.world.desktop.picturing().0.unwrap().way()
    }

    fn size_taken(&mut self) -> (u32, u32) {
        self.world.picture().pixels.size
    }
}

#[test]
fn print_has_desktopd_show_the_bar_and_windowd_draws_none() {
    let mut bar = Bar::new();
    bar.opens();
    assert!(bar_shows(&mut bar.world), "it is over the still screen, and not dimmed");
    assert!(!bar.world.desktop.picturing().0.unwrap().has_own_bar());
    bar.world.tap(KEY_ESC);
    assert_eq!(bar.told(), [None]);
    assert!(!bar.marks());
}

#[test]
fn a_press_on_the_bar_marks_nothing_and_does_what_desktopd_says_it_is_for() {
    let mut bar = Bar::new();
    bar.opens();
    bar.chooses(ShotChoice::Of(Shot::Screen));
    assert_eq!(bar.way(), Way::Screen);
    let serial = bar.pressed();
    bar.shots.take(serial).unwrap();
    assert_eq!(bar.told(), [None]);
    assert_eq!(bar.size_taken(), (1024, 768));

    bar.world.tap(KEY_SYSRQ);
    // Area is chosen each time the bar opens.
    assert_eq!(bar.told(), [Some(ShotChoices::default())]);
    let serial = bar.pressed();
    bar.shots.leave(serial).unwrap();
    assert_eq!(bar.told(), [None]);
    bar.world.takes_nothing();
}

#[test]
fn the_bar_opens_with_what_the_last_picture_was_of_where_the_person_set_that() {
    let mut bar = Bar::new();
    let settings = Settings { picture_as_last: true, picture_shadow: true, ..Settings::default() };
    bar.world.desktop.set(&settings).unwrap();
    let first = ShotChoices { shadow: true, ..ShotChoices::default() };
    bar.world.tap(KEY_SYSRQ);
    assert_eq!(bar.told(), [Some(first)]);
    bar.shows();
    // What was chosen and not taken is none.
    bar.chooses(ShotChoice::Of(Shot::Screen));
    bar.world.tap(KEY_ESC);
    bar.told();
    bar.world.tap(KEY_SYSRQ);
    assert_eq!(bar.told(), [Some(first)]);
    bar.shows();
    bar.chooses(ShotChoice::Of(Shot::Screen));
    bar.world.tap(KEY_ENTER);
    assert_eq!(bar.size_taken(), (1024, 768));
    bar.told();
    bar.world.tap(KEY_SYSRQ);
    assert_eq!(bar.told(), [Some(ShotChoices { of: Shot::Screen, ..first })]);
    assert_eq!(bar.way(), Way::Screen);
}

#[test]
fn what_was_chosen_on_the_bar_holds_until_its_own_setting_is_another() {
    let mut bar = Bar::new();
    bar.opens();
    bar.chooses(ShotChoice::Pointer(true));
    bar.world.tap(KEY_ESC);
    bar.told();
    let opens_with = |bar: &mut Bar, settings: &Settings| {
        bar.world.desktop.set(settings).unwrap();
        bar.world.tap(KEY_SYSRQ);
        let [Some(choices)] = bar.told()[..] else { panic!("it does not open") };
        bar.world.tap(KEY_ESC);
        bar.told();
        (choices.pointer, choices.shadow)
    };
    let other = Settings { locate_pointer: true, ..Settings::default() };
    assert_eq!(opens_with(&mut bar, &other), (true, false), "that one is none of its settings");
    let shadow = Settings { picture_shadow: true, ..other };
    assert_eq!(opens_with(&mut bar, &shadow), (true, true));
    let pointer = Settings { picture_pointer: true, ..shadow };
    assert_eq!(opens_with(&mut bar, &pointer), (true, true));
    let neither = Settings { picture_pointer: false, ..pointer };
    assert_eq!(opens_with(&mut bar, &neither), (false, true));
}

#[test]
fn a_window_is_chosen_and_taken_by_the_keys_alone_and_the_reader_says_each_step() {
    let mut bar = Bar::new();
    let reader = bar.world.reads();
    bar.world.own_words(&reader);
    bar.opens();
    let mark = "A part. The arrows mark it, with Shift its size, and Enter takes it.";
    assert_eq!(bar.world.own_words(&reader), ["Take a picture", mark]);
    bar.world.tap(KEY_SPACE);
    bar.desktopd.told(&mut bar.world);
    let serial = bar.asks(|client| Ok(client.input_serial())).unwrap();
    bar.shots.choose(ShotChoice::Of(Shot::Window), serial).unwrap();
    bar.told();
    // The pointer is on a window already.
    let goes = "A window. The arrows go through the windows, and Enter takes one. \
                The window window-test";
    assert_eq!(bar.world.own_words(&reader), [goes]);
    bar.world.tap(KEY_RIGHT);
    assert_eq!(bar.world.own_words(&reader), ["The window window-test"]);
    bar.world.tap(KEY_ENTER);
    let says = bar.world.own_words(&reader);
    let (width, height) = bar.size_taken();
    let taken = format!("Picture of the window window-test taken, {width} by {height} pixels");
    assert_eq!(says, [taken]);
}

#[test]
fn on_a_screen_of_another_zoom_a_frame_is_measured_in_that_screen_s_pixels() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    set(&mut world, r#"{"screens": {"virtio0/1": {"scale": 2}}}"#);
    let program = world.program();
    world.show(&program, (320, 200), 7);
    let mut bar = Bar::with(world, program);
    let reader = bar.world.reads();
    to_second(&mut bar.world);
    bar.world.tap(KEY_SYSRQ);
    bar.told();
    // The first arrow marks the middle, half as wide and as high.
    bar.world.tap(KEY_RIGHT);
    bar.world.own_words(&reader);
    bar.world.tap(KEY_ENTER);
    let says = bar.world.own_words(&reader);
    assert_eq!(bar.size_taken(), (400, 300));
    assert_eq!(says, ["Picture of a part taken, 400 by 300 pixels"]);
    bar.world.chord(KEY_LEFTMETA, KEY_SYSRQ);
    let says = bar.world.own_words(&reader);
    assert_eq!(bar.size_taken(), (800, 600));
    assert_eq!(says, ["Picture of screen 2 of 2 taken, 800 by 600 pixels"]);
}

#[test]
fn beside_the_bar_a_drag_marks_and_no_program_hears_of_it() {
    let mut bar = Bar::new();
    bar.opens();
    bar.pressed();
    bar.world.point(100, 100);
    bar.world.button(BTN_LEFT, true);
    // Over the bar the drag goes on.
    bar.world.point(ON_BAR.0, ON_BAR.1);
    let says = bar.world.desktop.picturing().0.unwrap().says();
    assert!(says.starts_with("A part, 412 by 62"), "{says}");
    bar.world.point(180, 160);
    bar.world.button(BTN_LEFT, false);
    let taken = bar.size_taken();
    assert!(taken.0.abs_diff(80) <= 1 && taken.1.abs_diff(60) <= 1, "{taken:?}");
}

#[test]
fn a_request_without_a_press_of_the_persons_is_passed_over() {
    let mut bar = Bar::new();
    bar.opens();
    let serial = bar.pressed();
    for wrong in [0, serial.wrapping_add(1000)] {
        bar.shots.choose(ShotChoice::Of(Shot::Window), wrong).unwrap();
        bar.shots.leave(wrong).unwrap();
        bar.shots.take(wrong).unwrap();
    }
    assert_eq!((bar.told().len(), bar.way()), (0, Way::Part));
    // A press is good for one thing.
    bar.shots.choose(ShotChoice::Pointer(true), serial).unwrap();
    bar.shots.take(serial).unwrap();
    assert_eq!(bar.told(), [Some(ShotChoices { pointer: true, ..ShotChoices::default() })]);
    assert!(bar.marks());
}

#[test]
fn the_bar_has_the_keys_that_mark_nothing_and_the_window_has_them_back() {
    let mut bar = Bar::new();
    bar.world.heard(&bar.program, |heard| *heard == Heard::Keyboard(true));
    bar.opens();
    let on_bar = bar.asks(Client::keyboard_on_panel);
    assert_eq!(on_bar, Some(0));
    let before = bar.asks(|client| Ok(client.input_serial()));
    for key in [KEY_RIGHT, KEY_RIGHT] {
        bar.world.tap(key);
    }
    bar.desktopd.told(&mut bar.world);
    assert_eq!(bar.asks(|client| Ok(client.input_serial())), before, "the arrows mark");
    assert!(bar.world.desktop.picturing().0.unwrap().says().starts_with("A part, 512 by 384"));
    for key in [KEY_TAB, KEY_SPACE] {
        bar.world.tap(key);
        bar.desktopd.told(&mut bar.world);
        assert_ne!(bar.asks(|client| Ok(client.input_serial())), before, "{key}");
    }
    let serial = bar.asks(|client| Ok(client.input_serial())).unwrap();
    bar.shots.choose(ShotChoice::Of(Shot::Window), serial).unwrap();
    bar.told();
    assert_eq!(bar.way(), Way::Window);
    bar.world.tap(KEY_ESC);
    bar.told();
    bar.world.heard(&bar.program, |heard| *heard == Heard::Keyboard(true));
}

#[test]
fn the_bar_is_in_no_picture_of_the_person_or_of_an_app() {
    let mut bar = Bar::new();
    bar.opens();
    // desktopd leaves it on the screen, as one that is slow does.
    let shared = bar.world.desktop.as_shared().unwrap().remove(0);
    let (x, y) = (ON_BAR.0 as u32, ON_BAR.1 as u32);
    let seen = super::screen_pictures::at(&shared, (x, y)).0;
    assert_eq!(seen, crate::screens::BACKGROUND);
    bar.world.tap(KEY_ENTER);
    let taken = bar.world.picture().pixels;
    assert_eq!(super::screen_pictures::at(&taken, (x, y)).0, crate::screens::BACKGROUND);
}

#[test]
fn a_desktopd_that_shows_no_bar_in_time_has_windowd_draw_its_own() {
    let mut bar = Bar::new();
    bar.world.tap(KEY_SYSRQ);
    bar.told();
    let has_own = |world: &World| world.desktop.picturing().0.unwrap().has_own_bar();
    pass(&mut bar.world, HANGS_NS / 2_000_000);
    assert!(!has_own(&bar.world));
    pass(&mut bar.world, HANGS_NS / 1_000_000);
    assert!(has_own(&bar.world));
    assert_eq!(bar.told(), [None]);
    bar.world.tap(KEY_ENTER);
    assert_eq!(bar.size_taken(), (1024, 768));
}

#[test]
fn when_desktopd_ends_the_marking_goes_on_with_windowd_s_bar() {
    let mut bar = Bar::new();
    bar.opens();
    let Bar { mut world, desktopd, shots, .. } = bar;
    drop((shots, desktopd.shell, desktopd.windows, desktopd.keys));
    desktopd.program.ends(&mut world);
    pass(&mut world, 1);
    assert!(world.desktop.picturing().0.unwrap().has_own_bar());
    world.tap(KEY_ENTER);
    assert_eq!(world.picture().pixels.size, (1024, 768));
}

#[test]
fn with_a_delay_the_part_is_taken_as_it_is_then_and_escape_ends_the_count() {
    let mut bar = Bar::new();
    let (left, top) = middle((320, 200));
    for (ends, aside) in [(true, 0), (false, 100)] {
        let (left, top) = (left as i32 + aside, top as i32 + aside);
        bar.world.tap(KEY_SYSRQ);
        bar.told();
        if ends {
            bar.shows();
        }
        bar.chooses(ShotChoice::Delay(3));
        bar.world.point(left, top);
        bar.world.button(BTN_LEFT, true);
        bar.world.point(left + 40, top + 30);
        bar.world.button(BTN_LEFT, false);
        bar.world.takes_nothing();
        assert_eq!(bar.world.desktop.picturing().1, Some(3));
        if ends {
            bar.world.tap(KEY_ESC);
            pass(&mut bar.world, 3_100);
            bar.world.takes_nothing();
            continue;
        }
        bar.world.show(&bar.program, (320, 200), 9);
        pass(&mut bar.world, 3_100);
        let taken = bar.world.picture().pixels;
        assert_eq!(taken.size, (40, 30));
    }
}

#[test]
fn a_window_is_taken_with_its_shadow_where_the_person_wants_it() {
    let mut bar = Bar::new();
    let (left, top) = middle((320, 200));
    let mut taken = |shadow: bool| {
        bar.world.tap(KEY_SYSRQ);
        bar.told();
        if bar.world.desktop.shell().desktopd.surfaces.shot_bar().is_none() {
            bar.shows();
        }
        bar.chooses(ShotChoice::Shadow(shadow));
        bar.chooses(ShotChoice::Of(Shot::Window));
        bar.world.point(left as i32 + 9, top as i32 + 9);
        bar.world.button(BTN_LEFT, true);
        bar.world.button(BTN_LEFT, false);
        bar.world.picture().pixels
    };
    let (plain, with) = (taken(false), taken(true));
    assert!(with.size.0 > plain.size.0 && with.size.1 > plain.size.1);
    let middle = |of: (u32, u32)| (of.0 / 2, of.1 / 2);
    let covers = |pixels, at| super::screen_pictures::at(pixels, at).1;
    assert_eq!(covers(&with, middle(with.size)), 255);
    // Beside the frame there is shadow, and nothing of the desktop.
    let beside = covers(&with, (with.size.0 / 2, with.size.1 - 2));
    assert!(beside < 255, "{beside}");
}

#[test]
fn with_alt_the_part_stays_until_enter_and_is_there_the_next_time() {
    let mut bar = Bar::new();
    bar.opens();
    let drag = |world: &mut World, from: (i32, i32), to: (i32, i32)| {
        world.point(from.0, from.1);
        world.button(BTN_LEFT, true);
        world.point(to.0, to.1);
        world.button(BTN_LEFT, false);
    };
    bar.world.key(KEY_LEFTALT, true);
    drag(&mut bar.world, (100, 100), (300, 200));
    bar.world.key(KEY_LEFTALT, false);
    bar.world.takes_none_yet();
    drag(&mut bar.world, (300, 200), (340, 220));
    bar.world.tap(KEY_ENTER);
    let taken = bar.size_taken();
    // The pointer of these tests rests in the middle of a pixel.
    assert!(taken.0.abs_diff(240) <= 1 && taken.1.abs_diff(120) <= 1, "{taken:?}");
    bar.world.tap(KEY_SYSRQ);
    bar.told();
    bar.world.tap(KEY_ENTER);
    assert_eq!(bar.size_taken(), taken);
}

#[cfg(feature = "test-input")]
#[test]
fn no_program_that_drives_the_desktop_presses_the_bar_or_gives_it_a_key() {
    use super::screen_pictures::drives_keys;
    use super::test_input::{send, with_window};

    let (world, program, tester) = with_window();
    let mut bar = Bar::with(world, program);
    bar.opens();
    bar.world.point(5, 5);
    bar.told();
    let before = bar.asks(|client| Ok(client.input_serial()));
    let done = send(&mut bar.world, &tester, |driver| {
        driver.input().pointer_to(ON_BAR.0.into(), ON_BAR.1.into()).unwrap();
        for down in [true, false] {
            driver.input().button(BTN_LEFT.into(), down).unwrap();
        }
    });
    done.unwrap();
    drives_keys(&mut bar.world, &tester, &[KEY_TAB, KEY_SPACE, KEY_ENTER, KEY_ESC]);
    assert_eq!(bar.told(), []);
    assert_eq!(bar.asks(|client| Ok(client.input_serial())), before, "it hears none of it");
    assert!(bar.marks());
    // Nor does it end the count.
    bar.chooses(ShotChoice::Delay(3));
    bar.world.tap(KEY_ENTER);
    drives_keys(&mut bar.world, &tester, &[KEY_ESC]);
    assert_eq!(bar.world.desktop.picturing().1, Some(3));
}

#[cfg(feature = "test-input")]
#[test]
fn no_program_that_drives_the_desktop_moves_or_ends_the_drag_of_the_person() {
    use super::test_input::{send, with_window};

    let (world, program, tester) = with_window();
    let mut bar = Bar::with(world, program);
    bar.opens();
    bar.world.point(100, 100);
    bar.world.button(BTN_LEFT, true);
    bar.world.point(200, 160);
    let done = send(&mut bar.world, &tester, |driver| {
        driver.input().pointer_to(400.0, 400.0).unwrap();
        for down in [false, true, false] {
            driver.input().button(BTN_LEFT.into(), down).unwrap();
        }
    });
    done.unwrap();
    bar.world.takes_none_yet();
    bar.world.button(BTN_LEFT, false);
    let taken = bar.size_taken();
    assert!(taken.0.abs_diff(100) <= 1 && taken.1.abs_diff(60) <= 1, "{taken:?}");
}

#[cfg(feature = "test-input")]
#[test]
fn what_the_person_pressed_is_done_while_a_program_drives_the_desktop() {
    use super::test_input::{sends_meanwhile, with_window};

    let (world, program, tester) = with_window();
    let mut bar = Bar::with(world, program);
    bar.opens();
    let serial = bar.pressed();
    bar.shots.take(serial).unwrap();
    sends_meanwhile(&tester, |driver| {
        driver.input().pointer_to(5.0, 5.0).unwrap();
        for down in [true, false] {
            driver.input().key(KEY_TAB.into(), down).unwrap();
        }
    });
    assert_eq!(bar.told(), [None]);
    assert_eq!(bar.size_taken(), (1024, 768));
}

#[test]
fn a_button_held_on_the_bar_as_the_picture_is_taken_keeps_no_drag_from_the_next() {
    let mut bar = Bar::new();
    bar.opens();
    bar.world.point(ON_BAR.0, ON_BAR.1);
    bar.world.button(BTN_LEFT, true);
    bar.world.tap(KEY_ENTER);
    assert_eq!(bar.size_taken(), (1024, 768));
    bar.world.button(BTN_LEFT, false);
    bar.world.tap(KEY_SYSRQ);
    bar.told();
    bar.world.point(100, 100);
    bar.world.button(BTN_LEFT, true);
    bar.world.point(200, 160);
    bar.world.button(BTN_LEFT, false);
    let taken = bar.size_taken();
    assert!(taken.0.abs_diff(100) <= 1 && taken.1.abs_diff(60) <= 1, "{taken:?}");
}

#[test]
fn the_person_is_told_when_a_question_kept_the_picture_from_being_taken() {
    let mut bar = Bar::new();
    let actionsd = Actionsd::on(&mut bar.world);
    bar.opens();
    bar.chooses(ShotChoice::Delay(3));
    bar.world.tap(KEY_ENTER);
    let _card = actionsd.asks(&mut bar.world, 1, false, change("Notes"));
    // The corner that windowd's own notices show in.
    let corner = |world: &mut World| world.colour(850, 40);
    let before = corner(&mut bar.world);
    pass(&mut bar.world, 3_100);
    bar.world.takes_nothing();
    assert_ne!(corner(&mut bar.world), before, "nothing says that no picture was taken");
}
