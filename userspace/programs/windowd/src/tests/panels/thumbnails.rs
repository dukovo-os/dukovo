// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small pictures of windows and desktops in desktopd's panels, and in
//! the offers after a snap: where one lies and how large it is, what it
//! follows, which windows have none, and that a desktop at rest draws none.

use display_pattern::pattern;
use input::abi::{KEY_D, KEY_ENTER, KEY_LEFT, KEY_LEFTMETA, KEY_RIGHT, KEY_SYSRQ};
use window_protocols::shell::{EVERY_DESKTOP, PICTURES_MOST, WHOLE};
use window_protocols::title_bar::{Kind, bar};
use window_test::Client;
use window_test::panels::{Ink, Layer, Lies, Paper, PictureOf, Pictured};

use super::super::any::Any;
use super::super::desks::{SUPER_CTRL, chord};
use super::{Desk, TASKBAR, corner, set};
use crate::clients::Kind as Whose;
use crate::screens::BACKGROUND;
use crate::tests::screen_pictures::at;
use crate::tests::{Program, World, framed, middle};

/// The box a picture has in a panel here, and its panel in the corner at
/// the top and the left, clear of the middle of the screen.
const BOX: (i32, i32, u32, u32) = (20, 10, 200, 150);
const PANEL: Lies = corner((240, 170));

/// The panel's own color, and some for windows.
const INK: Ink = Ink::Shade(200, 255);
const PAPER: [u8; 3] = [200; 3];
const RED: [u8; 3] = [220, 20, 10];
const GREEN: [u8; 3] = [20, 210, 30];
const BLUE: [u8; 3] = [10, 40, 230];
const YELLOW: [u8; 3] = [230, 200, 0];

/// The whole of what `of` is of, in [`BOX`].
fn whole(of: PictureOf) -> Pictured {
    Pictured { of, place: BOX, strength: WHOLE }
}

/// Has `program` show a window of `size` whose quarters have `colors`: the
/// two above, and the two below.
fn quarters(world: &mut World, program: &Program, size: (u32, u32), colors: [[u8; 3]; 4]) {
    let (width, height) = size;
    let quarter = |x: u32, y: u32| {
        let place = usize::from(x >= width / 2) + 2 * usize::from(y >= height / 2);
        let [red, green, blue] = colors[place];
        [blue, green, red, 0]
    };
    let pixels: Vec<u8> =
        (0..height).flat_map(|y| (0..width).flat_map(move |x| quarter(x, y))).collect();
    world.ask(program, move |client| client.show_pixels(size, &pixels)).unwrap();
    rests(world);
}

/// Has the desktop go on until nothing is due any more: the picture of a
/// window or a desktop that has just changed twice waits for its time.
fn rests(world: &mut World) {
    world.all_pong();
    while world.desktop.due(world.now()).is_some() {
        world.turn();
    }
}

/// Has the program of the one window there is say that it is private, or
/// that it is not.
pub(super) fn keeps_to_itself(world: &mut World, program: &Program, private: bool) {
    let bits = if private { bar::PRIVATE } else { 0 };
    world
        .ask(program, move |client| client.hint(|object| object.hints(bits, Kind::Normal)))
        .unwrap();
    world.settle();
}

/// Fails unless the first screen has `color` at `at`, but for what is lost
/// where pixels are averaged.
fn has(world: &mut World, at: (i32, i32), color: [u8; 3]) {
    let shows = world.colour(at.0 as u32, at.1 as u32);
    let near = shows.iter().zip(color).all(|(shows, color)| shows.abs_diff(color) <= 3);
    assert!(near, "{at:?} shows {shows:?} and not {color:?}");
}

/// Where the picture of a window of `size` lies on the screen that has the
/// room of [`BOX`] in [`PANEL`], and how much smaller than the window it is.
fn lies(size: (u32, u32)) -> ((f64, f64), f64) {
    let frame = framed(size).0.frame;
    let (width, height) = (f64::from(frame.w), f64::from(frame.h));
    let by = (200.0 / width).min(150.0 / height).min(1.0);
    ((20.0 + (200.0 - width * by) / 2.0, 10.0 + (150.0 - height * by) / 2.0), by)
}

/// Where the pixel (`x`, `y`) of a window's own lies in that picture.
fn within(size: (u32, u32), (x, y): (u32, u32)) -> (i32, i32) {
    let ((left, top), by) = lies(size);
    let surface = framed(size).0.surface;
    let place = |from: f64, at: i32, own: u32| from + (f64::from(at) + f64::from(own) + 0.5) * by;
    (place(left, surface.x, x) as i32, place(top, surface.y, y) as i32)
}

/// Fails unless the picture of a window of `size` in [`BOX`] shows quarters
/// of `colors`.
fn shows_quarters(world: &mut World, size: (u32, u32), colors: [[u8; 3]; 4]) {
    let (width, height) = size;
    for (at, color) in colors.into_iter().enumerate() {
        let middle =
            (width / 4 + at as u32 % 2 * width / 2, height / 4 + at as u32 / 2 * height / 2);
        // The middle of the quarter, and near where it meets the others.
        let inner = [(width / 2, middle.0), (height / 2, middle.1)]
            .map(|(meets, middle)| if middle < meets { meets - 12 } else { meets + 12 });
        has(world, within(size, middle), color);
        has(world, within(size, (inner[0], inner[1])), color);
    }
}

impl Desk {
    /// Has the panel `panel` show `pictures` and no others.
    fn pictures(&self, world: &mut World, panel: usize, pictures: &[Pictured]) {
        let pictures = pictures.to_vec();
        self.does(world, move |client| {
            client.picture_panel(panel, &pictures)?;
            client.commit_panel(panel)
        });
    }

    /// The window that opened first of those there are.
    fn first(&self, world: &mut World) -> PictureOf {
        self.does(world, Client::windows_there);
        PictureOf::Window(self.does(world, Client::windows_there)[0])
    }

    /// Shows [`PANEL`] with the picture of the first window.
    fn thumbnail(&self, world: &mut World) -> usize {
        let panel = self.shows(world, Layer::Panel, PANEL, INK);
        let window = self.first(world);
        self.pictures(world, panel, &[whole(window)]);
        panel
    }
}

/// A desktop with a window of `size` with the quarters of `colors`, and
/// desktopd with the window's picture in a panel.
fn with_picture(size: (u32, u32), colors: [[u8; 3]; 4]) -> (World, Program, Desk, usize) {
    with_picture_of(Whose::Own, size, colors)
}

/// The same with a window of a program that is `whose`.
fn with_picture_of(
    whose: Whose,
    size: (u32, u32),
    colors: [[u8; 3]; 4],
) -> (World, Program, Desk, usize) {
    let mut world = World::one_screen();
    let program = world.program_as(whose);
    quarters(&mut world, &program, size, colors);
    let desk = Desk::on(&mut world);
    let panel = desk.thumbnail(&mut world);
    (world, program, desk, panel)
}

const COLORS: [[u8; 3]; 4] = [RED, GREEN, BLUE, YELLOW];

#[test]
fn a_picture_shows_the_whole_window_in_its_shape_in_the_middle_of_its_box() {
    // One that is as wide as it can be there, and one that is as high.
    for size in [(640, 300), (300, 560)] {
        let (mut world, ..) = with_picture(size, COLORS);
        shows_quarters(&mut world, size, COLORS);
        // Of its box nothing else is covered.
        let ((left, top), by) = lies(size);
        let frame = framed(size).0.frame;
        let (across, down) = ((left + f64::from(frame.w) * by / 2.0) as i32, top as i32 + 40);
        let (right, bottom) = (left + f64::from(frame.w) * by, top + f64::from(frame.h) * by);
        for at in [
            (left as i32 - 2, down),
            (right as i32 + 2, down),
            (across, top as i32 - 2),
            (across, bottom as i32 + 2),
        ] {
            has(&mut world, at, PAPER);
        }
        // The title bar is in it.
        let bar = world.colour(across as u32, top as u32 + 2);
        assert!(bar != PAPER && !COLORS.contains(&bar), "{bar:?}");
    }
}

#[test]
fn a_picture_of_a_small_window_is_the_window_pixel_for_pixel() {
    for (settings, times) in [("{}", 1), (r#"{"screens": {"virtio0/0": {"scale": 2}}}"#, 2)] {
        let mut world = World::one_screen();
        set(&mut world, settings);
        let program = world.program();
        world.show(&program, (90, 50), 5);
        let desk = Desk::on(&mut world);
        // Under the window, which it reaches where the screen is zoomed.
        let panel = desk.shows(&mut world, Layer::Background, PANEL, INK);
        let window = desk.first(&mut world);
        desk.pictures(&mut world, panel, &[whole(window)]);
        let frame = framed((90, 50)).0.frame;
        let (width, height) = (frame.w * times, frame.h * times);
        // The middle of the screen, to a whole point.
        let middle = |room: i32, length: i32| (room / times - length) / 2 * times;
        let at = (middle(1024, frame.w), middle(768, frame.h));
        let small =
            (20 * times + (200 * times - width) / 2, 10 * times + (150 * times - height) / 2);
        // The corners are round, and what is under them is another thing.
        let round = 12 * times;
        for y in round..height - round {
            for x in 0..width {
                let shows = world.colour((small.0 + x) as u32, (small.1 + y) as u32);
                let window = world.colour((at.0 + x) as u32, (at.1 + y) as u32);
                assert_eq!(shows, window, "({x}, {y}) at {times}");
            }
        }
    }
}

#[test]
fn a_picture_follows_its_window_and_stays_as_it_was_once_that_is_minimized() {
    let size = (640, 300);
    let (mut world, program, desk, panel) = with_picture(size, COLORS);
    let turned = [YELLOW, BLUE, GREEN, RED];
    quarters(&mut world, &program, size, turned);
    shows_quarters(&mut world, size, turned);
    // The window grows, and the picture has its new shape.
    let taller = (300, 560);
    quarters(&mut world, &program, taller, COLORS);
    shows_quarters(&mut world, taller, COLORS);
    world.ask(&program, |client| client.minimize().unwrap());
    world.settle();
    assert_eq!(world.colour(512, 384), BACKGROUND);
    shows_quarters(&mut world, taller, COLORS);
    // One that is asked for while the window is minimized shows it too.
    desk.pictures(&mut world, panel, &[]);
    let window = desk.first(&mut world);
    desk.pictures(&mut world, panel, &[whole(window)]);
    shows_quarters(&mut world, taller, COLORS);
    // And so does one of a window of another desktop.
    chord(&mut world, &SUPER_CTRL, KEY_D);
    shows_quarters(&mut world, taller, COLORS);
}

#[test]
fn a_picture_of_the_screen_has_the_small_ones_but_those_with_an_elevated_window() {
    let size = (640, 300);
    for (whose, in_picture) in [(Whose::Own, RED), (Whose::Elevated, PAPER)] {
        let (mut world, _program, desk, panel) = with_picture_of(whose, size, COLORS);
        for of in [desk.first(&mut world), PictureOf::Desktop(0)] {
            desk.pictures(&mut world, panel, &[whole(of)]);
            // The window's first quarter, in its own picture and in that of
            // the desktop, which has the screen's shape.
            let (left, top) = middle(size);
            let inside = match of {
                PictureOf::Window(_) => within(size, (160, 75)),
                PictureOf::Desktop(_) => {
                    (20 + (left as i32 + 160) * 200 / 1024, 10 + (top as i32 + 75) * 150 / 768)
                }
            };
            has(&mut world, inside, RED);
            world.chord(KEY_LEFTMETA, KEY_SYSRQ);
            let taken = world.picture();
            assert_eq!(at(&taken.pixels, (inside.0 as u32, inside.1 as u32)), (in_picture, 255));
            // The screen has it as before.
            has(&mut world, inside, RED);
        }
    }
}

#[test]
fn a_picture_is_under_the_popups_of_its_panel_and_over_the_panel() {
    let size = (640, 300);
    let (mut world, _program, desk, panel) = with_picture(size, COLORS);
    let popup = move |client: &mut Client| client.panel_popup(panel, (60, 60), (90, 50), 8, false);
    assert_eq!(desk.does(&mut world, popup), (90, 50, 60, 60));
    assert_eq!(world.colour(91, 52), pattern::colour(8, 1, 2));
    assert_eq!(world.colour(149, 109), pattern::colour(8, 59, 59));
    world.ask(&desk.program, Client::end_popup).unwrap();
    world.settle();
    shows_quarters(&mut world, size, COLORS);
}

#[test]
fn a_later_picture_lies_over_an_earlier_one_as_strongly_as_it_is_to() {
    let size = (640, 300);
    let (mut world, _program, desk, panel) = with_picture(size, [RED; 4]);
    let window = desk.first(&mut world);
    let half = Pictured { strength: WHOLE / 2, ..whole(window) };
    desk.pictures(&mut world, panel, &[half]);
    let middle = within(size, (320, 150));
    let over = |under: [u8; 3]| {
        std::array::from_fn(|part| ((u16::from(RED[part]) + u16::from(under[part])) / 2) as u8)
    };
    has(&mut world, middle, over(PAPER));
    let desktop = Pictured { strength: WHOLE, ..whole(PictureOf::Desktop(0)) };
    desk.pictures(&mut world, panel, &[desktop, half]);
    // Of the desktop the middle is the window's too.
    has(&mut world, middle, RED);
    has(&mut world, within(size, (20, 150)), over(BACKGROUND));
    desk.pictures(&mut world, panel, &[half, desktop]);
    has(&mut world, within(size, (20, 150)), BACKGROUND);
}

#[test]
fn a_picture_is_cut_to_its_panel_and_one_outside_is_passed_over() {
    let size = (640, 300);
    let (mut world, _program, desk, panel) = with_picture(size, [RED; 4]);
    let window = desk.first(&mut world);
    let at = |x: i32, y: i32| Pictured { place: (x, y, 200, 150), ..whole(window) };
    desk.pictures(&mut world, panel, &[at(140, 10), at(240, 10), at(0, -150), at(-9999, 9999)]);
    // Of the four one shows a part of itself, and that alone is kept.
    assert_eq!(world.desktop.copies(), (1, 1));
    has(&mut world, (239, 90), RED);
    assert_eq!(world.colour(240, 90), BACKGROUND);
    assert_eq!(world.colour(241, 170), BACKGROUND);
}

#[test]
fn what_no_picture_can_be_of_is_passed_over() {
    let (mut world, _program, desk, panel) = with_picture((640, 300), COLORS);
    let window = desk.first(&mut world);
    let place = |place| Pictured { place, ..whole(window) };
    let wrong = [
        place((20, 10, 0, 150)),
        place((20, 10, 200, 0)),
        place((20, 10, u32::MAX, 150)),
        place((i32::MIN, i32::MAX, 200, 150)),
        Pictured { strength: 0, ..whole(window) },
        whole(PictureOf::Desktop(1)),
        whole(PictureOf::Desktop(u32::MAX)),
    ];
    desk.pictures(&mut world, panel, &wrong);
    assert_eq!(world.desktop.copies(), (0, 0));
    has(&mut world, (120, 85), PAPER);
    // One more than a panel may have is not asked for, and none is of a
    // window that is gone.
    let many = vec![place((0, 0, 9, 9)); PICTURES_MOST + 1];
    desk.pictures(&mut world, panel, &many);
    assert_eq!(world.desktop.copies(), (1, 1));
    desk.pictures(&mut world, panel, &[whole(PictureOf::Window(u64::MAX))]);
    assert_eq!(world.desktop.copies(), (0, 0));
}

#[test]
fn a_private_window_has_no_picture_for_as_long_as_it_is_private() {
    let size = (640, 300);
    let (mut world, program, _desk, _panel) = with_picture(size, COLORS);
    keeps_to_itself(&mut world, &program, true);
    has(&mut world, within(size, (160, 75)), PAPER);
    assert_eq!(world.desktop.copies(), (0, 0));
    keeps_to_itself(&mut world, &program, false);
    shows_quarters(&mut world, size, COLORS);
}

#[test]
fn pictures_change_with_the_panel_s_commit_and_go_when_they_are_cleared() {
    let size = (640, 300);
    let (mut world, _program, desk, panel) = with_picture(size, COLORS);
    desk.does(&mut world, move |client| client.picture_panel(panel, &[]));
    shows_quarters(&mut world, size, COLORS);
    desk.does(&mut world, move |client| client.commit_panel(panel));
    has(&mut world, within(size, (160, 75)), PAPER);
    assert_eq!(world.desktop.copies(), (0, 0));
    // And with the panel, however it goes.
    let window = desk.first(&mut world);
    desk.pictures(&mut world, panel, &[whole(window)]);
    assert_eq!(world.desktop.copies(), (1, 1));
    desk.does(&mut world, move |client| client.unmap_panel(panel));
    assert_eq!(world.desktop.copies(), (0, 0));
    desk.does(&mut world, move |client| client.draw_panel(panel, INK));
    shows_quarters(&mut world, size, COLORS);
    desk.ends(&mut world);
    assert_eq!(world.desktop.copies(), (0, 0));
}

#[test]
fn the_picture_of_a_window_that_closes_goes_and_desktopd_goes_on() {
    let size = (640, 300);
    let (mut world, program, desk, panel) = with_picture(size, COLORS);
    let window = desk.first(&mut world);
    program.ends(&mut world);
    has(&mut world, within(size, (160, 75)), PAPER);
    assert_eq!(world.desktop.copies(), (0, 0));
    desk.pictures(&mut world, panel, &[whole(window), whole(PictureOf::Desktop(0))]);
    assert_eq!(world.desktop.copies(), (1, 1));
}

/// Where the pixel (`x`, `y`) of the first screen lies in a picture of its
/// desktop in [`BOX`], which is 200 by 150.
fn of_screen(x: u32, y: u32) -> (i32, i32) {
    let by = |at: u32| (f64::from(at) * 200.0 / 1024.0) as i32;
    (20 + by(x), 10 + by(y))
}

#[test]
fn a_picture_of_a_desktop_has_its_wallpaper_and_its_windows_and_no_panel() {
    let mut world = World::one_screen();
    let (under, over) = (world.program(), world.program());
    let size = (320, 200);
    quarters(&mut world, &under, size, [RED; 4]);
    quarters(&mut world, &over, size, [GREEN; 4]);
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Shade(255, 255));
    let panel = desk.shows(&mut world, Layer::Panel, PANEL, INK);
    desk.pictures(&mut world, panel, &[whole(PictureOf::Desktop(0))]);
    // The second window is a step from the first and over it.
    let (left, top) = middle(size);
    let shows = |world: &mut World| {
        has(world, of_screen(left + 12, top + 12), RED);
        has(world, of_screen(left + 44, top + 44), GREEN);
        has(world, of_screen(left + 340, top + 220), GREEN);
        has(world, of_screen(900, 300), BACKGROUND);
        has(world, of_screen(500, 750), BACKGROUND);
    };
    shows(&mut world);
    // From another desktop it is as it was left, and that one has none.
    chord(&mut world, &SUPER_CTRL, KEY_D);
    shows(&mut world);
    desk.pictures(&mut world, panel, &[whole(PictureOf::Desktop(1))]);
    has(&mut world, of_screen(left + 12, top + 12), BACKGROUND);
    // A picture behind the windows is behind them there.
    let papers = |seed| {
        move |client: &mut Client| client.paper(0, EVERY_DESKTOP, Paper::of((1024, 768), seed))
    };
    desk.does(&mut world, papers(1));
    rests(&mut world);
    assert_ne!(world.colour(120, 40), BACKGROUND);
    let before = world.colour(120, 40);
    desk.does(&mut world, papers(2));
    rests(&mut world);
    assert_ne!(world.colour(120, 40), before);
    desk.pictures(&mut world, panel, &[whole(PictureOf::Desktop(0))]);
    has(&mut world, of_screen(left + 12, top + 12), RED);
    // A window that is minimized is not in it.
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    world.ask(&over, |client| client.minimize().unwrap());
    rests(&mut world);
    has(&mut world, of_screen(left + 44, top + 44), RED);
}

#[test]
fn a_private_window_is_a_plain_plate_in_the_picture_of_its_desktop() {
    let size = (640, 300);
    let (mut world, program, desk, panel) = with_picture(size, COLORS);
    keeps_to_itself(&mut world, &program, true);
    desk.pictures(&mut world, panel, &[whole(PictureOf::Desktop(0))]);
    let (left, top) = middle(size);
    let plate = window_frame::Theme::basic().inactive.fill.top;
    let plate = [plate.red, plate.green, plate.blue];
    assert_ne!(plate, BACKGROUND);
    for at in [(160, 75), (480, 75), (160, 225), (480, 225), (320, 0)] {
        has(&mut world, of_screen(left + at.0, top + at.1), plate);
    }
    has(&mut world, of_screen(left / 2, top), BACKGROUND);
}

#[test]
fn the_windows_an_offer_has_show_in_its_tiles_and_a_private_one_keeps_its_plate() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    quarters(&mut world, &first, (640, 300), [RED; 4]);
    world.show(&second, (320, 200), 8);
    let snap = |world: &mut World| {
        chord(world, &[KEY_LEFTMETA], KEY_LEFT);
        let place = world.desktop.picture_places()[0].1;
        (place.loc.x + place.size.w / 2, place.loc.y + place.size.h * 3 / 4)
    };
    let tile = snap(&mut world);
    has(&mut world, tile, RED);
    quarters(&mut world, &first, (640, 300), [GREEN; 4]);
    has(&mut world, tile, GREEN);
    keeps_to_itself(&mut world, &first, true);
    let plate = world.colour(tile.0 as u32, tile.1 as u32);
    assert!(plate != GREEN && world.desktop.copies() == (0, 0), "{plate:?}");
    // It is over once a window is chosen.
    world.tap(KEY_ENTER);
    world.settle();
    assert!(world.desktop.picture_places().is_empty());
}

#[test]
fn a_desktop_with_pictures_at_rest_draws_nothing_and_wakes_for_nothing() {
    let (mut world, _program, desk, panel) = with_picture((640, 300), COLORS);
    let window = desk.first(&mut world);
    let pictures = [whole(window), whole(PictureOf::Desktop(0))];
    desk.pictures(&mut world, panel, &pictures);
    assert_eq!(world.desktop.copies(), (2, 2));
    assert_eq!(world.desktop.due(world.now()), None);
    // What is asked for again is there, and changes nothing.
    let before = world.showed();
    desk.pictures(&mut world, panel, &pictures);
    assert_eq!(world.showed(), before);
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn a_panel_nobody_sees_has_no_copies() {
    let (mut world, _program, _desk, _panel) = with_picture((640, 300), COLORS);
    assert_eq!(world.desktop.copies(), (1, 1));
    let full = world.program();
    world.show(&full, (320, 200), 8);
    world.ask(&full, |client| client.full(true, None).unwrap());
    let (size, _) = world.follow(&full, (320, 200), 9);
    world.settle();
    assert_eq!(size, (1024, 768));
    assert_eq!(world.desktop.copies(), (0, 0));
    full.ends(&mut world);
    shows_quarters(&mut world, (640, 300), COLORS);
}

#[test]
fn the_picture_of_a_window_that_changes_all_the_time_is_drawn_ten_times_a_second() {
    let size = (640, 300);
    let (mut world, program, _desk, _panel) = with_picture(size, [RED; 4]);
    let ((x, y), start) = (within(size, (160, 75)), world.now());
    let (mut seen, mut changes, mut frames) = (world.colour(x as u32, y as u32), 0, 0_u8);
    while world.now() < start + 2_000_000_000 {
        frames = frames.wrapping_add(1);
        world.ask(&program, move |client| {
            // Told apart in the picture, whose pixels are averages.
            client.repaint(frames.wrapping_mul(40)).unwrap();
            let shown = |heard: &window_test::Heard| {
                matches!(heard, window_test::Heard::Frame(_)).then_some(())
            };
            client.wait(crate::tests::PATIENCE, shown).unwrap();
        });
        let shows = world.colour(x as u32, y as u32);
        changes += u32::from(shows != seen);
        seen = shows;
    }
    assert!(frames > 60, "{frames} frames of the window in two seconds");
    assert!((10..=21).contains(&changes), "{changes} of the picture");
    // Once it rests the picture shows how it is, and nothing more is due.
    rests(&mut world);
    has(&mut world, (x, y), [frames.wrapping_mul(40); 3]);
    assert!(world.now() - start < 2_500_000_000);
}

#[test]
fn many_pictures_come_with_more_than_one_frame() {
    let mut world = World::one_screen();
    let program = world.program();
    quarters(&mut world, &program, (1000, 700), [RED; 4]);
    let desk = Desk::on(&mut world);
    let panel = desk.shows(&mut world, Layer::Panel, PANEL, INK);
    let window = desk.first(&mut world);
    // Of so many sizes, and so a copy for each.
    let of = |more: u32| Pictured { place: (0, 0, 140 + more, 140), ..whole(window) };
    let pictures: Vec<Pictured> = (0..PICTURES_MOST as u32).map(of).collect();
    let few = |world: &World| {
        let (kept, drawn) = world.desktop.copies();
        kept == PICTURES_MOST && drawn > 0 && drawn < kept
    };
    world
        .ask(&desk.program, move |client| {
            client.picture_panel(panel, &pictures)?;
            client.commit_panel(panel)
        })
        .unwrap();
    let mut some = few(&world);
    while world.desktop.copies() != (PICTURES_MOST, PICTURES_MOST) {
        world.turn();
        some |= few(&world);
    }
    assert!(some, "all of them came with one frame");
    has(&mut world, (100, 90), RED);
}

#[test]
fn a_window_s_own_frame_does_not_wait_for_its_picture() {
    let size = (640, 300);
    let (mut world, program, _desk, _panel) = with_picture(size, [RED; 4]);
    let ((left, top), (x, y)) = (middle(size), within(size, (160, 75)));
    world.ask(&program, |client| client.repaint(120).unwrap());
    while world.colour(left + 160, top + 75) != [120; 3] {
        world.turn();
    }
    has(&mut world, (x, y), RED);
    rests(&mut world);
    has(&mut world, (x, y), [120; 3]);
}

#[test]
fn there_are_so_many_copies_and_no_more_and_so_many_bytes_of_them() {
    let mut world = World::new(&[Some((1920, 1080))], false);
    let program = world.program();
    world.show(&program, (1800, 1000), 5);
    let desk = Desk::on(&mut world);
    let window = desk.first(&mut world);
    // Each is a copy of its own.
    let of = |panel: u32, at: u32| {
        let place = (0, 0, 10 + at, 10 + panel);
        Pictured { place, ..whole(window) }
    };
    for panel in 0..5 {
        let number = desk.shows(&mut world, Layer::Panel, PANEL, INK);
        let pictures: Vec<Pictured> = (0..PICTURES_MOST as u32).map(|at| of(panel, at)).collect();
        desk.pictures(&mut world, number, &pictures);
        rests(&mut world);
        let count = 256.min((panel as usize + 1) * PICTURES_MOST);
        assert_eq!(world.desktop.copies(), (count, count));
    }
    desk.ends(&mut world);
    let desk = Desk::on(&mut world);
    let window = desk.first(&mut world);
    // As large as the window itself, whose frame makes it larger still.
    let large = |at: u32| Pictured { place: (0, 0, 3000 + at, 3000), ..whole(window) };
    let pictures: Vec<Pictured> = (0..PICTURES_MOST as u32).map(large).collect();
    let number = desk.shows(&mut world, Layer::Panel, PANEL, INK);
    desk.pictures(&mut world, number, &pictures);
    rests(&mut world);
    let frame = framed((1800, 1000)).0.frame;
    let most = (128 << 20) / (frame.w * frame.h * 4) as usize;
    assert_eq!(world.desktop.copies(), (most, most));
}

#[test]
fn whatever_pictures_desktopd_asks_for_the_desktop_goes_on() {
    const LENGTHS: [u32; 7] = [0, 1, 9, 200, 1500, 16384, u32::MAX];
    const PLACES: [i32; 7] = [0, 5, -20, 230, 16384, i32::MIN, i32::MAX];
    for seed in 0..3 {
        let mut any = Any::new(seed);
        let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
        let program = world.program();
        world.show(&program, (320, 200), 5);
        let desk = Desk::on(&mut world);
        let panels = [0, 1].map(|screen| {
            desk.does(&mut world, move |client| client.show_panel(screen, Layer::Top, PANEL, INK))
        });
        let mut others: Vec<Program> = Vec::new();
        for _ in 0..50 {
            let ids = desk.does(&mut world, Client::windows_there);
            let pictures: Vec<Pictured> = (0..any.number() % 70)
                .map(|_| Pictured {
                    of: match any.number() % 3 {
                        0 => PictureOf::Desktop(any.of(&[0, 1, 2, u32::MAX])),
                        _ => PictureOf::Window(any.of(&ids)),
                    },
                    place: (any.of(&PLACES), any.of(&PLACES), any.of(&LENGTHS), any.of(&LENGTHS)),
                    strength: any.of(&[0, 1, 500, WHOLE, u32::MAX]),
                })
                .collect();
            let (panel, commits) = (any.of(&panels), any.of(&[true, true, false]));
            // A window may go between the list and the request.
            match any.number() % 6 {
                0 if others.len() < 3 => {
                    others.push(world.program());
                    world.show(&others[others.len() - 1], (400, 300), 6);
                }
                1 if !others.is_empty() => drop(others.pop()),
                2 => chord(&mut world, &SUPER_CTRL, any.of(&[KEY_D, KEY_LEFT, KEY_RIGHT])),
                3 => keeps_to_itself(&mut world, &program, any.of(&[true, false])),
                _ => {}
            }
            desk.does(&mut world, move |client| {
                client.picture_panel(panel, &pictures)?;
                if commits { client.commit_panel(panel) } else { Ok(()) }
            });
            let (kept, drawn) = world.desktop.copies();
            assert!(drawn <= kept && kept <= 2 * PICTURES_MOST, "seed {seed}: {kept}");
        }
        desk.ends(&mut world);
        assert_eq!(world.desktop.copies(), (0, 0), "seed {seed}");
    }
}
