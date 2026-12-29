// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A part of a window in a scheme of its own, `.scheme(Scheme::Dark)`
//! (section 15.3): what stands over a night picture looks in a light window as
//! it does in a dark one, with its focus ring, its glass, and the menu that
//! opens from it, and high contrast stays high contrast.

use dukui_render::golden::{self, Picture};
use dukui_render::tiles::CallingThread;

use crate::access::Role;
use crate::command::SetsValue;
use crate::element::Element;
use crate::layout::{Length, Point, Rect, Size};
use crate::shell::{PanelPlace, edge};
use crate::style::{Scheme, Token};
use crate::testing::{TestApp, Variants};
use crate::widget::Direction;
use crate::{
    Attributes, CanvasCx, Commands, Component, Cx, IntoElement, Text, button, canvas, card, choice,
    col, meter, popover_button, row, stack, text, toggle,
};

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Menu(bool),
    Play,
    Repeat(bool),
    Speed(u8),
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        match self {
            Do::Menu(_) => "region.menu",
            Do::Play => "region.play",
            Do::Repeat(_) => "region.repeat",
            Do::Speed(_) => "region.speed",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Do::Menu(_) => "More",
            Do::Play => "Play",
            Do::Repeat(_) => "Repeat",
            Do::Speed(_) => "Speed",
        }))
    }
}

impl SetsValue<u8> for Do {
    fn with_value(self, speed: u8) -> Do {
        Do::Speed(speed)
    }
}

impl SetsValue<bool> for Do {
    fn with_value(self, value: bool) -> Do {
        match self {
            Do::Menu(_) => Do::Menu(value),
            _ => Do::Repeat(value),
        }
    }
}

/// The window, and how high the picture is in it.
const WINDOW: (u32, u32) = (340, 240);
const NIGHT: f64 = 210.0;

/// A window whose upper part is a night picture in the dark scheme, or in the
/// window's own.
struct Player {
    menu: bool,
    own_scheme: bool,
    /// Whether it is a panel of the desktop, as the taskbar is.
    panel: bool,
}

impl Player {
    /// The window at rest, with nothing of the menu.
    fn app(own_scheme: bool) -> TestApp {
        let mut app = TestApp::showing(Player { menu: false, own_scheme, panel: false });
        app.resize(WINDOW.0, WINDOW.1);
        app
    }

    fn controls() -> Element<Do> {
        col![
            text(Text::verbatim("The night over the bay")),
            row![button(Do::Play), button(Do::Play).primary(), button(Do::Play).prominent()],
            card(col![
                choice(2, Do::Speed)
                    .of([1, 2, 3])
                    .label(|speed| Text::data(&speed.to_string()))
                    .segmented()
                    .width(Length::Fixed(230.0)),
                toggle(true, Do::Repeat),
                meter(60.0, 0.0..=100.0).width(Length::Fixed(120.0)),
            ])
            .over_scene(),
        ]
        .into_element()
    }
}

impl Component for Player {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        let more = popover_button(self.menu, Do::Menu, || button(Do::Play).into_element());
        let bar = row![text(Text::verbatim("Glass")), more].width(Length::Fill).extend_glass();
        let night = canvas(|painter, cx: &CanvasCx<'_, '_>| {
            let all = Rect::new(Point::new(0.0, 0.0), cx.size());
            painter.fill(&all, cx.color(Token::Background));
        });
        let night = stack![night, col![bar, Player::controls().padding(10.0)].spacing(0.0)]
            .height(Length::Fill);
        let night = if self.own_scheme { night.scheme(Scheme::Dark) } else { night };
        let all = col![night, button(Do::Play)].spacing(4.0).into_element();
        let bar = PanelPlace {
            size: (0, WINDOW.1),
            edges: edge::BOTTOM | edge::LEFT | edge::RIGHT,
            margin: [0; 4],
            reserve: 0,
        };
        if self.panel { all.panel_place(bar) } else { all }
    }

    fn run(&mut self, command: Do, _cx: &mut Cx<Player>) {
        if let Do::Menu(open) = command {
            self.menu = open;
        }
    }
}

/// The picture part of `app` in `scheme` and what its menu shows, with the
/// ring round the button of the menu.
fn drawn(app: &mut TestApp, scheme: Scheme) -> Vec<Picture> {
    app.set_scheme(scheme);
    let draw = |scene: &_, size: Size| {
        let renderer = golden::scalar_renderer();
        golden::draw(scene, size.width, size.height, &renderer, &CallingThread)
    };
    app.press("Tab");
    let (window, _) = app.scene();
    let mut drawn = vec![draw(&window, Size::new(WINDOW.0.into(), NIGHT))];
    app.click(Role::PopupButton, "More");
    app.settle();
    let menus = app.engine().host.shown().surface_scenes();
    assert_eq!(menus.len(), 1, "the menu is open");
    drawn.extend(menus.iter().map(|(scene, place)| draw(scene, place.size)));
    app.press("Escape");
    app.settle();
    drawn
}

/// Whether all pixels are the same; an `assert_eq!` would print every one.
fn look_alike(pictures: &[Picture], others: &[Picture]) -> bool {
    pictures == others
}

#[test]
fn a_dark_part_of_a_light_window_looks_as_in_a_dark_one() {
    let dark = drawn(&mut Player::app(false), Scheme::Dark);
    assert!(look_alike(&drawn(&mut Player::app(true), Scheme::Light), &dark));
    let light = drawn(&mut Player::app(false), Scheme::Light);
    assert!(!look_alike(&light, &dark), "without it the part is light");
}

#[test]
fn a_dark_part_stays_high_contrast() {
    let high = drawn(&mut Player::app(false), Scheme::HighContrast);
    assert!(look_alike(&drawn(&mut Player::app(true), Scheme::HighContrast), &high));
}

#[test]
fn an_open_menu_turns_with_the_window() {
    let mut app = Player::app(false);
    app.set_scheme(Scheme::Light);
    app.click(Role::PopupButton, "More");
    app.settle();
    let menu = |app: &mut TestApp| app.engine().host.shown().surface_scenes();
    let light = menu(&mut app);
    app.set_scheme(Scheme::Dark);
    app.settle();
    let draw = |scenes: &[(dukui_render::scene::Scene, Rect)]| {
        let (scene, place) = &scenes[0];
        let (renderer, size) = (golden::scalar_renderer(), place.size);
        [golden::draw(scene, size.width, size.height, &renderer, &CallingThread)]
    };
    assert!(!look_alike(&draw(&light), &draw(&menu(&mut app))));
}

/// The menu of a panel is over other windows and not over its dark ground.
#[test]
fn what_a_panel_of_the_desktop_opens_is_in_the_person_s_scheme() {
    let menus = |player| drawn(&mut TestApp::showing(player), Scheme::Light).split_off(1);
    let window = Player { menu: false, own_scheme: false, panel: false };
    let panel = Player { menu: false, own_scheme: true, panel: true };
    assert!(look_alike(&menus(panel), &menus(window)));
}

#[test]
fn golden_images_of_a_dark_part_of_a_window() {
    let mut app = Player::app(true);
    app.press("Tab");
    let mirrored = Variants::one(Scheme::Light, 100, Direction::RightToLeft);
    app.snapshot_in("dark-part", Variants::SCHEMES | mirrored);
    app.resize(2 * WINDOW.0, 2 * WINDOW.1);
    app.snapshot_in("dark-part", Variants::one(Scheme::Light, 200, Direction::LeftToRight));
}
