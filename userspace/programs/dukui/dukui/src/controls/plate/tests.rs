// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of plates and covers: where they and the focus are, by pointer,
//! keys and screen reader, and their pictures.

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size};

use super::{cover, plate};
use crate::access::Role;
use crate::controls::{button, canvas, facts, progress, text};
use crate::element::{Element, IntoElement};
use crate::layout::{Align, Anchor, Length};
use crate::testing::{TestApp, Variants};
use crate::{CommandState, Commands, Component, Cx, Text, col, row};

#[derive(Commands)]
enum SceneCommand {
    /// Moves a piece.
    Move,
    /// Pauses the game.
    Pause,
    /// Goes on with it.
    GoOn,
    /// Begins a new one.
    Again,
    /// Leaves it.
    Leave,
}

/// What is said over the scene.
#[derive(Clone, Copy, PartialEq)]
enum Says {
    Nothing,
    Lost,
    Paused,
    LostAndPaused,
    Menu,
    Won,
    Hidden,
}

struct Scene {
    says: Says,
    moves: u32,
}

fn said(words: &'static str) -> Text {
    Text::verbatim(words)
}

/// A picture of stripes, on which a shade and a shadow show.
fn stripes() -> Element<SceneCommand> {
    let drawn = canvas(|painter, cx| {
        let size = cx.size();
        painter.fill(&Rect::new(Point::default(), size), Color::hex("#2f6b4a"));
        for at in 0..(size.width / 40.0).ceil() as usize {
            let place = Point::new(at as f64 * 40.0, 0.0);
            painter.fill(&Rect::new(place, Size::new(20.0, size.height)), Color::hex("#3f8a5f"));
        }
    });
    drawn.redraw_when(&()).width(Length::Fill).height(Length::Fill)
}

impl Component for Scene {
    type Command = SceneCommand;

    fn view(&self) -> Element<SceneCommand> {
        let moves = Text::data(&format!("{} moves", self.moves));
        let scene = crate::stack![stripes(), button(SceneCommand::Move).align_self(Align::Start)];
        let paused = || {
            plate(said("Paused"))
                .button(button(SceneCommand::GoOn).prominent())
                .button(button(SceneCommand::Leave))
        };
        let lost = matches!(self.says, Says::Lost | Says::LostAndPaused).then(|| {
            plate(said("No more moves"))
                .description(said("The game could still be won 4 moves ago."))
                .button(button(SceneCommand::Leave))
                .button(button(SceneCommand::Again).primary())
                .on_escape(SceneCommand::Move)
                .on_press_outside(SceneCommand::Move)
        });
        let covered = match self.says {
            Says::Nothing | Says::Lost => None,
            Says::Paused | Says::LostAndPaused => {
                Some(cover(paused()).on_press_outside(SceneCommand::GoOn))
            }
            Says::Menu => Some(cover(
                paused()
                    .button(button(SceneCommand::Again))
                    .button(button(SceneCommand::Pause))
                    .max_width(280.0)
                    .under(text(said("Space goes on."))),
            )),
            Says::Hidden => Some(cover(paused()).hiding(stripes())),
            Says::Won => {
                let brought =
                    [(said("Time"), text(said("2:05"))), (said("Moves"), text(said("88")))];
                let won = plate(said("Won!")).description(said("The quickest game so far."));
                let won = won.content(facts(brought).at_ends());
                Some(cover(won.button(button(SceneCommand::Again).prominent())))
            }
        };
        let scene = scene.overlay(lost, Anchor::Bottom).overlay(covered, Anchor::Center);
        col![row![button(SceneCommand::Pause), text(moves)], scene.height(Length::Fill),]
            .spacing(0.0)
    }

    fn run(&mut self, command: SceneCommand, _cx: &mut Cx<Scene>) {
        match command {
            SceneCommand::Move => self.moves += 1,
            SceneCommand::Pause => self.says = Says::Paused,
            SceneCommand::GoOn => self.says = Says::Nothing,
            SceneCommand::Again => self.says = Says::Won,
            SceneCommand::Leave => self.says = Says::Lost,
        }
    }

    fn command_state(&self, _command: &SceneCommand) -> CommandState {
        CommandState::available()
    }
}

fn showing(says: Says) -> TestApp {
    let mut app = TestApp::showing(Scene { says, moves: 0 });
    app.resize(600, 400);
    app
}

fn focused(app: &mut TestApp) -> String {
    app.focused().map_or_else(String::new, |found| found.text())
}

fn at(app: &mut TestApp, role: Role, name: &str) -> [i32; 4] {
    app.find(role, name).place().expect("a place")
}

#[test]
fn a_cover_takes_the_focus_to_its_prominent_button_and_gives_it_back() {
    let mut app = showing(Says::Nothing);
    app.click(Role::Button, "Move");
    assert_eq!(focused(&mut app), "Move");
    app.run(SceneCommand::Pause);
    app.expect(Role::Group, "Paused");
    assert_eq!(focused(&mut app), "Go on");
    app.press("Enter");
    app.expect_none(Role::Group, "Paused");
    assert_eq!(focused(&mut app), "Move");
}

#[test]
fn a_cover_takes_the_focus_from_a_bar_beside_the_scene_too() {
    let mut app = showing(Says::Nothing);
    assert_eq!(focused(&mut app), "Pause");
    app.press("Enter");
    assert_eq!(focused(&mut app), "Go on");
}

#[test]
fn tab_goes_round_the_plate_and_the_bar_and_not_to_the_scene_under_the_cover() {
    let mut app = showing(Says::Paused);
    let mut round = Vec::new();
    for _ in 0..4 {
        round.push(focused(&mut app));
        app.press("Tab");
    }
    assert_eq!(round, ["Go on", "Leave", "Pause", "Go on"]);
    // A plate at an edge leaves the scene in reach.
    app.run(SceneCommand::Leave);
    let mut round = Vec::new();
    for _ in 0..4 {
        round.push(focused(&mut app));
        app.press("Tab");
    }
    round.sort_unstable();
    assert_eq!(round, ["Again", "Leave", "Move", "Pause"]);
}

#[test]
fn a_press_beside_the_plate_goes_on_and_one_on_it_does_not() {
    let mut app = showing(Says::Paused);
    let [left, top, ..] = at(&mut app, Role::Group, "Paused");
    let mut press = |x: f64, y: f64| {
        let at = (f64::from(left) + x, f64::from(top) + y);
        app.press_at(at);
        app.release_at(at);
        app.has(Role::Group, "Paused")
    };
    assert!(press(4.0, 4.0));
    assert!(!press(-20.0, 0.0));
    app.expect(Role::Label, "0 moves");
}

#[test]
fn a_plate_is_in_the_middle_and_scrolls_where_the_scene_is_lower() {
    let mut app = showing(Says::Won);
    let bar = at(&mut app, Role::Button, "Pause")[3];
    let [left, top, width, high] = at(&mut app, Role::Group, "Won!");
    assert_eq!((left, width), ((600 - 352) / 2, 352));
    assert!((2 * (top - bar) + high - (400 - bar)).abs() <= 1, "{top} {high} {bar}");
    // What gets the focus comes into sight: the foot of the plate.
    drop(app);
    let mut app = showing(Says::Nothing);
    app.resize(300, 120);
    app.run(SceneCommand::Again);
    let [left, top, width, _] = at(&mut app, Role::Group, "Won!");
    assert_eq!((left, width), (12, 300 - 2 * 12));
    assert!(top < bar, "{top}");
    let [_, top, _, high] = at(&mut app, Role::Button, "Again");
    assert!(top >= bar && top + high <= 120, "{top} {high}");
}

#[test]
fn more_than_three_buttons_of_a_cover_are_a_menu() {
    let mut app = showing(Says::Menu);
    let first = at(&mut app, Role::Button, "Go on");
    let second = at(&mut app, Role::Button, "Leave");
    assert_eq!((first[0], first[2]), (second[0], second[2]));
    let plate = at(&mut app, Role::Group, "Paused");
    assert_eq!(first[2], plate[2] - 2 * (12 + 6), "each is as wide as the plate");
    assert!(second[1] >= first[1] + first[3]);
}

#[test]
fn a_large_plate_has_its_buttons_beside_its_words_where_there_is_room() {
    let place = |width| {
        let wide = plate::<SceneCommand>(said("Ada is done")).description(said("In 27 moves"));
        let wide = wide.button(button(SceneCommand::Again).prominent()).max_width(640.0).large();
        let mut app = TestApp::showing(Over(std::cell::RefCell::new(Some(wide.into_element()))));
        app.resize(width, 300);
        let words = at(&mut app, Role::Label, "In 27 moves");
        let button = at(&mut app, Role::Button, "Again");
        (button[1] < words[1] + words[3], button[0] > words[0])
    };
    assert_eq!(place(700), (true, true));
    assert_eq!(place(400), (false, false));
}

/// Shows one element over nothing, at the foot.
struct Over(std::cell::RefCell<Option<Element<SceneCommand>>>);

impl Component for Over {
    type Command = SceneCommand;

    fn view(&self) -> Element<SceneCommand> {
        let over = self.0.borrow().clone();
        stripes().overlay(over, Anchor::Bottom)
    }

    fn run(&mut self, _command: SceneCommand, _cx: &mut Cx<Over>) {}
}

#[test]
fn a_plate_and_covers_in_their_variants() {
    for (says, name) in
        [(Says::Lost, "plate-at-edge"), (Says::Won, "cover"), (Says::Menu, "cover-menu")]
    {
        let mut app = showing(says);
        app.resize(520, 380);
        let variants = if says == Says::Menu { Variants::DEFAULT } else { Variants::ALL };
        app.snapshot_in(name, variants);
    }
    let mut app = showing(Says::Hidden);
    app.resize(520, 380);
    app.snapshot_in("cover-hides", Variants::DEFAULT);
}

#[test]
fn a_plate_at_the_edge_is_as_wide_as_its_words_and_holds_all_of_them() {
    let mut app = showing(Says::Lost);
    let [left, top, width, high] = at(&mut app, Role::Group, "No more moves");
    assert!(width < 352 && (2 * left + width - 600).abs() <= 1, "{left} {width}");
    assert_eq!(top + high, 400 - 16);
    let [x, y, wide, tall] = at(&mut app, Role::Button, "Again");
    assert!(x + wide <= left + width - 12 && y + tall <= top + high - 12, "{x} {y}");
}

#[test]
fn a_plate_for_a_wait_shows_a_ring() {
    let asked = plate::<SceneCommand>(said("The terminal has the game"))
        .description(said("It is asked to let go."))
        .button(progress::ring());
    let mut app = TestApp::showing(Over(std::cell::RefCell::new(Some(asked.into_element()))));
    app.expect(Role::Group, "The terminal has the game");
}

#[test]
fn what_a_cover_lies_over_hears_nothing_and_is_not_read() {
    let mut app = showing(Says::Lost);
    app.press("Escape");
    app.expect(Role::Label, "1 moves");
    app.press("Alt+M");
    app.expect(Role::Label, "2 moves");
    drop(app);
    let mut app = showing(Says::LostAndPaused);
    app.expect_none(Role::Button, "Move");
    app.expect_none(Role::Group, "No more moves");
    app.press("Escape");
    app.press("Alt+M");
    app.press_at((4.0, 300.0));
    app.release_at((4.0, 300.0));
    app.expect_none(Role::Group, "Paused");
    app.expect(Role::Label, "0 moves");
}

#[test]
fn buttons_that_leave_the_words_no_room_beside_them_are_under_them() {
    let wide = plate::<SceneCommand>(said("Ada is done")).description(said("In 27 moves"));
    let wide = wide
        .button(button(SceneCommand::Again).width(Length::Fixed(220.0)))
        .button(button(SceneCommand::Leave).width(Length::Fixed(220.0)))
        .max_width(640.0)
        .large();
    let mut app = TestApp::showing(Over(std::cell::RefCell::new(Some(wide.into_element()))));
    app.resize(700, 300);
    let words = at(&mut app, Role::Label, "In 27 moves");
    let button = at(&mut app, Role::Button, "Again");
    assert!(button[1] >= words[1] + words[3], "words {words:?} button {button:?}");
}
