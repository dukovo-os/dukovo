// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shadow around what floats (`window_tree/floating.rs`), by an open
//! menu: its room, that no edge cuts it off, and that the menu itself is
//! where it is with no shadow around it.

use std::cell::Cell;

use dukui_platform::{Around, Role as Shell, WindowId};
use dukui_render::golden::{self, Picture};
use dukui_render::tiles::CallingThread;

use crate::access::Role;
use crate::element::Element;
use crate::layout::Rect;
use crate::style::Scheme;
use crate::testing::TestApp;
use crate::window_tree::env::Direction;
use crate::{Attributes, Commands, Component, Cx, IntoElement, Text, col, menu, menu_bar};

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Archive,
    ByTitle,
    ByDate,
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        match self {
            Do::Archive => "letter.archive",
            Do::ByTitle => "letter.by-title",
            Do::ByDate => "letter.by-date",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Do::Archive => "Archive",
            Do::ByTitle => "By Title",
            Do::ByDate => "By Date",
        }))
    }
}

thread_local! {
    /// How many commands ran.
    static RAN: Cell<usize> = const { Cell::new(0) };
}

/// A window with a menu that has a menu of its own.
struct Letters;

impl Component for Letters {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        let bar = menu_bar![crate::menu![
            Text::verbatim("Note"),
            menu::item(Do::Archive),
            crate::submenu![
                Text::verbatim("Sort By"),
                menu::item(Do::ByTitle),
                menu::item(Do::ByDate)
            ],
        ]];
        col![bar].into_element()
    }

    fn run(&mut self, _command: Do, _cx: &mut Cx<Letters>) {
        RAN.set(RAN.get() + 1);
    }
}

fn letters() -> TestApp {
    RAN.set(0);
    TestApp::showing(Letters)
}

/// The room around the popup `window` that the window server was told of.
fn around(app: &mut TestApp, window: WindowId) -> Around {
    match app.engine().host.platform().role(window) {
        Some(Shell::Popup { placement, .. }) => placement.around,
        other => panic!("no popup: {other:?}"),
    }
}

/// What each open surface draws, its shadow's room included.
fn drawn(app: &mut TestApp) -> Vec<Picture> {
    let scenes = app.engine().host.shown().surface_scenes();
    let renderer = golden::scalar_renderer();
    let draw = |(scene, place): &(_, Rect)| {
        golden::draw(scene, place.width(), place.height(), &renderer, &CallingThread)
    };
    scenes.iter().map(draw).collect()
}

/// How opaque the pixel at `x`, `y` of `picture` is.
fn alpha(picture: &Picture, x: u16, y: u16) -> u8 {
    picture.data[(usize::from(y) * usize::from(picture.width) + usize::from(x)) * 4 + 3]
}

/// The most opaque pixel of the picture's outermost ones.
fn at_the_edges(picture: &Picture) -> u8 {
    let (right, bottom) = (picture.width - 1, picture.height - 1);
    let across = (0..=right).flat_map(|x| [(x, 0), (x, bottom)]);
    let down = (0..=bottom).flat_map(|y| [(0, y), (right, y)]);
    across.chain(down).map(|(x, y)| alpha(picture, x, y)).max().unwrap()
}

#[test]
fn the_shadow_of_a_menu_ends_before_its_surface_does_at_every_scale() {
    for scheme in [Scheme::Light, Scheme::Dark] {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut app = letters();
            app.set_scheme(scheme);
            app.set_scale(scale);
            app.click(Role::MenuItem, "Note");
            app.settle();
            let (menu, place) = app.surfaces()[0];
            let (room, place) = (around(&mut app, menu), place.unwrap());
            let sides = [room.left, room.top, room.right, room.bottom];
            assert!(sides.iter().all(|side| *side > 0 && side % 4 == 0), "{sides:?}");
            assert!(room.bottom > room.top, "the light comes from above");
            let picture = &drawn(&mut app)[0];
            let pixels = |points: u32| (f64::from(points) * scale).ceil() as u16;
            assert_eq!(picture.width, pixels(room.left + place.width + room.right));
            assert_eq!(picture.height, pixels(room.top + place.height + room.bottom));
            assert!(at_the_edges(picture) <= 1, "at {scale} it ends in a line");
            // Just under the menu's middle it is there to be seen.
            let (x, y) = (picture.width / 2, pixels(room.top + place.height) + 1);
            assert!(alpha(picture, x, y) > 10, "at {scale}");
        }
    }
}

#[test]
fn high_contrast_has_no_shadow_and_no_room_for_one() {
    let mut app = letters();
    app.click(Role::MenuItem, "Note");
    app.settle();
    let (menu, place) = app.surfaces()[0];
    assert_ne!(around(&mut app, menu), Around::default());
    // The menu that is open follows the person's look.
    app.set_scheme(Scheme::HighContrast);
    app.settle();
    assert_eq!(around(&mut app, menu), Around::default());
    assert_eq!(app.surfaces()[0].1, place, "and stays where it was");
    let place = place.unwrap();
    let picture = &drawn(&mut app)[0];
    let drawn = (u32::from(picture.width), u32::from(picture.height));
    assert_eq!(drawn, (place.width, place.height));
}

#[test]
fn a_menu_and_its_submenu_are_placed_by_themselves_and_not_by_their_shadows() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let places = |scheme: Scheme| {
            let mut app = letters();
            app.set_scheme(scheme);
            app.set_direction(direction);
            app.click(Role::MenuItem, "Note");
            app.click(Role::MenuItem, "Sort By");
            app.settle();
            let places: Vec<_> = app.surfaces().into_iter().map(|(_, place)| place).collect();
            assert_eq!(places.len(), 2);
            places
        };
        assert_eq!(places(Scheme::Light), places(Scheme::HighContrast), "{direction:?}");
    }
}

#[test]
fn a_menu_goes_to_the_screens_edge_and_its_shadow_past_it() {
    let mut app = letters();
    app.click(Role::MenuItem, "Note");
    let place = app.surfaces()[0].1.unwrap();
    app.press("Escape");
    // The menu fits on this screen to the point, and its shadow does not.
    let bottom = u32::try_from(place.y).unwrap() + place.height;
    app.set_screen(place.x, 0, place.width, bottom);
    app.click(Role::MenuItem, "Note");
    assert_eq!(app.surfaces()[0].1, Some(place));
}

#[test]
fn a_press_on_the_shadow_goes_to_what_is_behind_it() {
    let mut app = letters();
    app.click(Role::MenuItem, "Note");
    app.settle();
    let place = app.surfaces()[0].1.unwrap();
    let beside = (f64::from(place.x) + f64::from(place.width) + 2.0, f64::from(place.y) + 20.0);
    app.press_at(beside);
    app.release_at(beside);
    assert!(app.surfaces().is_empty(), "the window behind it was pressed");
    assert_eq!(RAN.get(), 0);
}
