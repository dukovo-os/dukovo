// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program of the system's in a place of an app's window: it shows
//! there, cut to the place, and has the pointer and the keys there; the
//! app can neither see it nor lay anything over it while the person works
//! in it, and what the app does ends nothing of it.

mod frame;
mod keys;

use std::collections::BTreeSet;

use display_pattern::pattern;
use input::abi::{BTN_LEFT, KEY_A, KEY_B};
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use window_frame::{Bar, Button, Layout, Rect, Shape, Theme};
use window_test::{Client, Heard, Surface};

use super::reader::Told;
use super::who::app;
use super::{Program, World, framed, middle};
use crate::cards::HOLD_NS;
use crate::clients::Kind;

/// The size of the app's own pixels, and the pattern it draws.
const APP: (u32, u32) = (600, 500);
const APP_SEED: u32 = 7;

/// The place the app names in its window.
const PLACE: Rect = Rect { x: 80, y: 200, w: 440, h: 260 };

/// The pattern of the program that shows there.
const SHELL_SEED: u32 = 30;

fn place(rect: Rect) -> Rectangle<i32, Logical> {
    Rectangle::new((rect.x, rect.y).into(), (rect.w, rect.h).into())
}

/// The layout of the frame of a window in a place of `size`.
fn in_place((width, height): (i32, i32)) -> Layout {
    let theme = Theme::basic();
    let margins = window_frame::Margins::of(&theme, Shape::Pane, Bar::Full);
    Layout::of(&theme, margins.within((width, height)), Shape::Pane, Bar::Full, None)
}

/// An app's window with another program's in a place of it.
struct Stage {
    world: World,
    app: Program,
    app_window: Window,
    shell: Program,
    shell_window: Window,
}

impl Stage {
    fn new() -> Stage {
        let mut stage = Stage::apart();
        stage.lay(PLACE);
        stage.follow();
        stage
    }

    /// The two windows, with neither in the other.
    fn apart() -> Stage {
        let mut world = World::one_screen();
        let app = world.program_as(app("org.example.draw"));
        world.show(&app, APP, APP_SEED);
        let app_window = world.desktop.shell().active().cloned().unwrap();
        let shell = world.program_as(Kind::Own);
        world.show(&shell, (200, 100), SHELL_SEED);
        let shell_window = world.desktop.shell().active().cloned().unwrap();
        Stage { world, app, app_window, shell, shell_window }
    }

    fn lay(&mut self, rect: Rect) {
        let windows = &mut self.world.desktop.shell_mut().windows;
        windows.lay_in_pane(&self.shell_window, &self.app_window, place(rect));
        self.world.desktop.shell_mut().changed.windows = true;
    }

    /// The program in the place draws the size it was asked for.
    fn follow(&mut self) {
        self.world.follow(&self.shell, (200, 100), SHELL_SEED);
        self.world.settle();
    }

    /// Where the corner of the place `rect` is on the screen.
    fn corner(rect: Rect) -> (i32, i32) {
        let (left, top) = middle(APP);
        (left as i32 + rect.x, top as i32 + rect.y)
    }

    /// Which of a program's surfaces has the keyboard.
    fn keys(&mut self, of_app: bool) -> Option<Surface> {
        let program = if of_app { &self.app } else { &self.shell };
        self.world.ask(program, Client::keyboard_on).unwrap()
    }

    /// The person sees what shows for as long as it takes.
    fn rest(&mut self) {
        self.world.settle();
        self.world.kernel.borrow_mut().pass(HOLD_NS);
    }

    /// The person clicks at (`x`, `y`) of the place.
    fn click(&mut self, x: i32, y: i32) {
        self.rest();
        let corner = Stage::corner(PLACE);
        self.world.click(corner.0 + x, corner.1 + y);
        self.world.settle();
    }

    /// The person clicks in the app's own content, beside the place.
    fn click_app(&mut self) {
        self.rest();
        let (left, top) = middle(APP);
        self.world.click(left as i32 + 20, top as i32 + 20);
        self.world.settle();
    }

    /// Whether the place shows the other program's pixels in all of its
    /// content, and windowd's own title bar over it.
    fn shows_whole(&mut self) -> bool {
        let (corner, layout) = (Stage::corner(PLACE), in_place((PLACE.w, PLACE.h)));
        let content = layout.content;
        let (width, shows) = self.world.shows(0);
        let at = |x: i32, y: i32| {
            let at = (((corner.1 + y) as u32 * width + (corner.0 + x) as u32) * 4) as usize;
            [shows[at + 2], shows[at + 1], shows[at]]
        };
        let own = (content.y..content.bottom())
            .flat_map(|y| (content.x..content.right()).map(move |x| (x, y)))
            .all(|(x, y)| {
                let (column, row) = ((x - content.x) as u32, (y - content.y) as u32);
                at(x, y) == pattern::colour(SHELL_SEED, column, row)
            });
        let bar = (0..PLACE.w).all(|x| {
            let under = (PLACE.x + x) as u32;
            at(x, 2) != pattern::colour(APP_SEED, under, (PLACE.y + 2) as u32)
        });
        own && bar
    }
}

fn pointed(heard: &Heard) -> bool {
    matches!(heard, Heard::Button { .. } | Heard::Enter(..) | Heard::Motion(..))
}

fn typed(heard: &Heard) -> bool {
    matches!(heard, Heard::Key { .. })
}

#[test]
fn a_program_shows_in_the_place_an_app_names_and_the_app_s_own_pixels_around_it() {
    let mut stage = Stage::new();
    assert!(stage.shows_whole());
    let (left, top) = middle(APP);
    for (x, y) in [(79, 199), (520, 300), (300, 199), (300, 460), (5, 5), (599, 499)] {
        assert_eq!(stage.world.colour(left + x, top + y), pattern::colour(APP_SEED, x, y));
    }
}

#[test]
fn the_app_s_pixels_do_not_show_through_the_program_in_its_place() {
    let mut stage = Stage::new();
    let content = in_place((PLACE.w, PLACE.h)).content;
    let (width, height) = (content.w as u32, content.h as u32);
    let corner = Stage::corner(PLACE);
    let at =
        |x: i32, y: i32| ((corner.0 + content.x + x) as u32, (corner.1 + content.y + y) as u32);
    // See-through all over, and then too small for its place.
    for (size, points) in [
        ((width, height), [(0, 0), (100, 100), (content.w - 1, content.h - 1)]),
        ((20, 20), [(0, 0), (19, 19), (300, 150)]),
    ] {
        stage.world.ask(&stage.shell, move |client| client.show_color(size, [0, 0, 0, 0])).unwrap();
        stage.world.settle();
        let shows = points.map(|(x, y)| at(x, y)).map(|(x, y)| stage.world.colour(x, y));
        assert_eq!(shows, [shows[0]; 3], "{size:?}");
    }
}

#[test]
fn what_a_program_draws_past_its_place_does_not_show() {
    let mut stage = Stage::new();
    stage.world.show(&stage.shell, (900, 700), SHELL_SEED);
    stage.world.settle();
    assert!(stage.shows_whole());
    let (left, top) = middle(APP);
    for (x, y) in [(520, 300), (300, 460), (599, 499)] {
        assert_eq!(stage.world.colour(left + x, top + y), pattern::colour(APP_SEED, x, y));
    }
    // What it draws there hears no pointer either.
    stage.world.told(&stage.shell);
    stage.world.click(left as i32 + 560, top as i32 + 480);
    let heard = stage.world.told(&stage.shell);
    assert!(!heard.iter().any(pointed), "{heard:?}");
}

#[test]
fn a_picture_of_the_app_s_window_is_as_if_nothing_lay_in_it() {
    let mut stage = Stage::apart();
    let app = stage.app_window.wl_surface().unwrap().into_owned();
    stage.click_app();
    let before = stage.world.desktop.window_alone(&app).unwrap().bytes;
    stage.lay(PLACE);
    stage.follow();
    assert!(stage.shows_whole());
    assert!(stage.world.desktop.window_alone(&app).unwrap().bytes == before);
}

#[test]
fn the_title_bar_says_what_the_program_is_and_not_what_it_calls_itself() {
    let mut stage = Stage::new();
    stage.world.ask(&stage.shell, |client| client.title("Draw: sign in")).unwrap();
    stage.world.settle();
    let windows = &stage.world.desktop.shell().windows;
    assert_eq!(windows.framed(&stage.shell_window).unwrap().title_shown(), "Terminal");
    stage.world.desktop.shell_mut().windows.take_from_pane(&stage.shell_window);
    let windows = &stage.world.desktop.shell().windows;
    assert_eq!(windows.framed(&stage.shell_window).unwrap().title_shown(), "Draw: sign in");
}

#[test]
fn the_pointer_and_the_keys_in_the_place_are_the_programs_there_and_the_app_hears_neither() {
    let mut stage = Stage::new();
    stage.click_app();
    stage.world.told(&stage.app);
    stage.world.told(&stage.shell);
    let content = in_place((PLACE.w, PLACE.h)).content;
    stage.click(content.x + 30, content.y + 40);
    stage.world.tap(KEY_A);
    let heard = stage.world.told(&stage.shell);
    let at = Heard::Enter(30.5, 40.5);
    assert!(heard.contains(&at), "{heard:?}");
    assert!(heard.contains(&Heard::Button { code: BTN_LEFT.into(), pressed: true }), "{heard:?}");
    assert!(heard.contains(&Heard::Key { code: KEY_A.into(), pressed: true }), "{heard:?}");
    let heard = stage.world.told(&stage.app);
    assert!(!heard.iter().any(|heard| pointed(heard) || typed(heard)), "{heard:?}");
    // And back: a click beside the place gives the app the keys.
    stage.click_app();
    stage.world.tap(KEY_B);
    let heard = stage.world.told(&stage.shell);
    assert!(!heard.iter().any(typed), "{heard:?}");
    let heard = stage.world.told(&stage.app);
    assert!(heard.contains(&Heard::Key { code: KEY_B.into(), pressed: true }), "{heard:?}");
}

#[test]
fn nothing_an_app_opens_lies_over_the_place_while_the_person_works_there() {
    let mut stage = Stage::new();
    stage.click_app();
    stage.click(200, 120);
    let all = (PLACE.w as u32, PLACE.h as u32);
    stage
        .world
        .ask(&stage.app, move |client| client.popup(all, (PLACE.x, PLACE.y), 21, false))
        .unwrap();
    stage.world.settle();
    assert!(stage.shows_whole(), "a popup lies over the place");
    stage.world.ask(&stage.app, move |client| client.dialog((580, 480), 22, None, true)).unwrap();
    stage.world.settle();
    assert!(stage.shows_whole(), "a modal dialog lies over the place");
    assert_eq!(stage.keys(false), Some(Surface::Window));
    assert_eq!(stage.keys(true), None);
    // Once the person goes to the app, its dialog is in front and has the
    // keys.
    stage.click_app();
    assert!(!stage.shows_whole());
    assert_eq!(stage.keys(false), None);
}

#[test]
fn a_program_in_a_place_moves_and_minimizes_with_the_app_and_is_in_no_list() {
    let mut stage = Stage::new();
    let windows = &stage.world.desktop.shell().windows;
    let (before, frame) = (
        windows.framed(&stage.shell_window).unwrap().frame(),
        windows.framed(&stage.app_window).unwrap().frame(),
    );
    let by = Point::from((40, 30));
    let to = frame.loc + by;
    let windows = &mut stage.world.desktop.shell_mut().windows;
    windows.move_to(&stage.app_window, to);
    assert_eq!(windows.framed(&stage.shell_window).unwrap().frame().loc, before.loc + by);
    windows.minimize(&stage.app_window);
    assert!(!windows.showing(&stage.shell_window));
    windows.unminimize(&stage.app_window);
    assert!(windows.showing(&stage.shell_window));
}

#[test]
fn a_program_in_a_place_goes_on_in_a_window_of_its_own_when_the_app_ends() {
    let mut stage = Stage::new();
    stage.click(200, 120);
    let Stage { mut world, app, shell, shell_window, .. } = stage;
    app.ends(&mut world);
    let windows = &world.desktop.shell().windows;
    let framed = windows.framed(&shell_window).unwrap();
    assert!(!framed.in_pane() && windows.showing(&shell_window));
    assert_eq!(framed.layout().shape, Shape::Normal);
    assert_eq!(world.ask(&shell, Client::keyboard_on).unwrap(), Some(Surface::Window));
}

#[test]
fn the_button_of_its_title_bar_gives_the_program_a_window_of_its_own() {
    let mut stage = Stage::new();
    let layout = in_place((PLACE.w, PLACE.h));
    assert!(layout.button(Button::Minimize).is_empty());
    let button = layout.button(Button::Maximize);
    stage.click(button.x + button.w / 2, button.y + button.h / 2);
    let windows = &stage.world.desktop.shell().windows;
    let framed = windows.framed(&stage.shell_window).unwrap();
    assert!(!framed.in_pane() && windows.showing(&stage.shell_window));
    assert_eq!(framed.layout().shape, Shape::Normal);
    assert_eq!(stage.keys(false), Some(Surface::Window));
    // The app's window is whole again.
    let (layout, corner) = self::framed(APP);
    stage.world.desktop.shell_mut().windows.minimize(&stage.shell_window);
    stage.world.desktop.shell_mut().changed.windows = true;
    stage.world.settle();
    stage.world.shows_own(&layout, corner, APP_SEED);
}

#[test]
fn a_press_where_the_program_has_just_come_or_gone_is_nobodys() {
    let mut stage = Stage::new();
    let (by, away) = (Rect::new(80, 20, 440, 160), Rect::new(0, 0, 0, 0));
    for (to, at) in [(by, (200, 100)), (PLACE, (200, 400)), (away, (200, 400))] {
        // The person is about to press, and the app names another place.
        stage.click_app();
        stage.lay(to);
        stage.world.settle();
        stage.world.told(&stage.app);
        let (left, top) = middle(APP);
        let (x, y) = (left as i32 + at.0, top as i32 + at.1);
        stage.world.kernel.borrow_mut().pass(HOLD_NS / 2);
        stage.world.click(x, y);
        let heard = stage.world.told(&stage.app);
        assert!(!heard.iter().any(|heard| matches!(heard, Heard::Button { .. })), "{heard:?}");
        assert_eq!((stage.keys(false), stage.keys(true)), (None, Some(Surface::Window)), "{to:?}");
        stage.world.kernel.borrow_mut().pass(HOLD_NS);
        stage.world.click(x, y);
        let its = (to != away).then_some(Surface::Window);
        assert_eq!(stage.keys(false), its, "{to:?}");
    }
}

#[test]
fn a_place_stays_as_it_is_while_a_button_is_down_in_it() {
    let mut stage = Stage::new();
    let corner = Stage::corner(PLACE);
    let at = |stage: &mut Stage| {
        let windows = &stage.world.desktop.shell().windows;
        (windows.showing(&stage.shell_window), windows.framed(&stage.shell_window).unwrap().frame())
    };
    let before = at(&mut stage);
    stage.rest();
    stage.world.point(corner.0 + 200, corner.1 + 120);
    stage.world.button(BTN_LEFT, true);
    for to in [Rect::new(20, 20, 440, 260), Rect::new(0, 0, 0, 0)] {
        stage.lay(to);
        stage.world.settle();
        assert_eq!(at(&mut stage), before, "{to:?}");
    }
    stage.world.button(BTN_LEFT, false);
    stage.world.settle();
    assert!(!at(&mut stage).0);
    // What was typed there is not the app's.
    assert_eq!((stage.keys(false), stage.keys(true)), (None, None));
}

#[test]
fn the_close_button_of_a_place_ends_nothing_and_gives_the_app_the_keys() {
    let mut stage = Stage::new();
    let button = in_place((PLACE.w, PLACE.h)).button(Button::Close);
    stage.world.told(&stage.shell);
    stage.click(button.x + button.w / 2, button.y + button.h / 2);
    assert!(!stage.world.desktop.shell().windows.showing(&stage.shell_window));
    assert_eq!((stage.keys(false), stage.keys(true)), (None, Some(Surface::Window)));
    // A place the app named before it heard of this brings it back no more
    // than one it names again; one of no size says that it heard.
    for (to, shows) in [(PLACE, false), (Rect::new(0, 0, 0, 0), false), (PLACE, true)] {
        stage.lay(to);
        stage.world.settle();
        assert_eq!(stage.world.desktop.shell().windows.showing(&stage.shell_window), shows);
    }
    assert_eq!((stage.keys(false), stage.keys(true)), (None, Some(Surface::Window)));
    assert!(!stage.world.told(&stage.shell).contains(&Heard::Close));
}

#[test]
fn a_menu_of_the_app_s_opens_beside_the_place() {
    let mut stage = Stage::new();
    stage.click_app();
    let opens = |client: &mut Client| {
        client.slide_popups();
        client.popup((200, 180), (90, 100), 21, false)
    };
    stage.world.ask(&stage.app, opens).unwrap();
    stage.world.settle();
    assert!(stage.shows_whole());
    let (left, top) = middle(APP);
    let menu = (0..200)
        .filter(|y| stage.world.colour(left + 90, top + y) != pattern::colour(APP_SEED, 90, *y));
    assert_eq!(menu.count(), 180);
}

#[test]
fn a_screen_reader_hears_in_which_window_a_program_lies() {
    let mut stage = Stage::apart();
    let reader = stage.world.reads();
    let named = |stage: &mut Stage| {
        let told = stage.world.reader_told(&reader).into_iter();
        let name = |told| match told {
            Told::Window(_, title, ..) => Some(title),
            _ => None,
        };
        told.filter_map(name).collect::<BTreeSet<String>>()
    };
    assert_eq!(named(&mut stage), ["window-test"].map(str::to_owned).into());
    stage.lay(PLACE);
    stage.follow();
    assert_eq!(named(&mut stage), ["Terminal, in window-test"].map(str::to_owned).into());
    stage.world.ask(&stage.app, |client| client.title("Drawing").unwrap());
    assert_eq!(named(&mut stage), ["Drawing", "Terminal, in Drawing"].map(str::to_owned).into());
    stage.world.ask(&stage.app, |client| client.dialog((120, 60), 40, None, false)).unwrap();
    assert!(named(&mut stage).contains("window-test dialog"));
}

#[test]
fn an_app_hears_what_the_keyboard_on_the_screen_covers_while_the_person_works_in_the_place() {
    let mut stage = Stage::new();
    stage.world.ask(&stage.app, |client| {
        client.speak_title_bars_of(6);
        client.hint(|_| Ok(())).unwrap();
    });
    stage.click(200, 150);
    assert_eq!((stage.keys(true), stage.keys(false)), (None, Some(Surface::Window)));
    let (left, top) = middle(APP);
    let from = (left as i32, top as i32 + 400);
    stage.world.desktop.set_keyboard_cover(Some(Rectangle::new(from.into(), (600, 300).into())));
    stage.world.settle();
    let covered = stage.world.ask(&stage.app, |client| client.covered().unwrap());
    assert_eq!(covered, Some((0, 400, 600, 100)));
}

#[test]
fn a_program_is_asked_for_the_last_of_many_places_once_it_drew_the_size_before() {
    let mut stage = Stage::new();
    let sizes = |stage: &mut Stage| {
        let size = |heard: &Heard| match heard {
            Heard::Size { width, height, .. } => Some((*width, *height)),
            _ => None,
        };
        stage.world.told(&stage.shell).iter().filter_map(size).collect::<Vec<_>>()
    };
    let content = |less: i32| {
        let content = in_place((PLACE.w, PLACE.h - less)).content;
        (content.w, content.h)
    };
    assert_eq!(sizes(&mut stage), []);
    for less in 1..=50 {
        stage.lay(Rect { h: PLACE.h - less, ..PLACE });
        stage.world.settle();
    }
    // It is told one, which is what it answers as it draws next.
    let first = content(1);
    assert_eq!(sizes(&mut stage), [first]);
    let draws = |stage: &mut Stage, (width, height): (i32, i32)| {
        let size = (width as u32, height as u32);
        stage.world.ask(&stage.shell, move |client| client.show(size, SHELL_SEED).unwrap());
        stage.world.settle();
    };
    draws(&mut stage, first);
    assert_eq!(sizes(&mut stage), [content(50)]);
    draws(&mut stage, content(50));
    assert_eq!(sizes(&mut stage), []);
}
