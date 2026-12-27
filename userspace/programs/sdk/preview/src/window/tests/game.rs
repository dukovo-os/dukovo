// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar over a game and the line below it, as a person uses them.

use dukui::layout::Size;
use dukui::testing::{Direction, Role, TestApp, Variants};
use dukui_host::Input;
use dukui_host::game::{Game, Plays};
use dukui_host::wire::{Say, Tell};
use dukui_platform::{Rect, Scheme};

use super::super::FIRST_SIZE;
use super::super::command::PreviewCommand;
use super::super::stand::{MAIN, app_marked, comet_at};
use super::super::viewing::View;
use super::{Asked, Rig};
use crate::session::scene::Scene;

/// What the picture of Comet is called.
const PICTURE: &str = "Comet, the app itself";

/// The looks in which its words are the longest and its bar goes the other
/// way.
const LIGHT_LARGE: Variants = Variants::one(Scheme::Light, 200, Direction::LeftToRight);
const RIGHT_TO_LEFT: Variants = Variants::one(Scheme::Dark, 100, Direction::RightToLeft);

/// One that shows a game which is as `game`, in the program 1.
fn playing(game: Game) -> Rig {
    let mut rig = Rig::showing(View::One);
    rig.hears(|script| script.plays(1, game));
    rig.log.take();
    rig
}

/// Comet at its frame 1,204, which goes on.
fn on() -> Game {
    Game { plays: true, ..comet_at(1204) }
}

impl Rig {
    /// What the program 1 was told to have its game do since this was last
    /// called, and whether it was told that it lost the keyboard.
    fn plays(&mut self) -> (Vec<Plays>, bool) {
        let mut heard = (Vec::new(), false);
        for (number, asked) in self.asked() {
            match asked {
                Asked::Told(Tell::Game(plays)) if number == 1 => heard.0.push(plays),
                Asked::Told(Tell::Input(Input::Focus(false))) => heard.1 = true,
                _ => {}
            }
        }
        heard
    }

    /// The game is as `game` now.
    fn has(&mut self, game: Game) {
        self.hears(|script| script.says(1, Say::Game(Some(Box::new(game)))));
    }
}

#[test]
fn the_bar_has_the_game_do_what_the_person_wants() {
    let mut rig = playing(comet_at(1204));
    for (button, plays) in [
        ("Step", Plays::Next),
        ("Step back", Plays::Before),
        ("Start the game again", Plays::Again),
        ("Play", Plays::On(true)),
    ] {
        let role = if button == "Play" { Role::ToggleButton } else { Role::Button };
        rig.app.click(role, button);
        assert_eq!(rig.plays().0, [plays], "{button}");
    }
    rig.app.click(Role::PopupButton, "¼ speed");
    rig.app.click(Role::RadioMenuItem, "½ speed");
    assert_eq!(rig.plays().0, [Plays::Speed(50)]);
    rig.has(Game { speed: 50, ..comet_at(1204) });
    rig.app.expect(Role::PopupButton, "½ speed");
    rig.app.run(PreviewCommand::ShowFrame(980));
    assert_eq!(rig.plays().0, [Plays::At(980)]);
}

#[test]
fn the_line_says_which_frame_shows_and_what_it_took() {
    let mut rig = playing(comet_at(1204));
    rig.app.expect(Role::Label, "Frame 1,204");
    rig.app.expect(Role::Label, "1.1 ms · 3 parts, 5% of the window");
    rig.app.expect(Role::Label, "Seed 7");
    let line = rig.app.find(Role::Slider, "Frame of the game");
    assert_eq!(line.value(), "1,204");
    let one = vec![Rect { x: 1, y: 1, width: 2, height: 2 }];
    for (parts, share, words) in [
        (one, 0.0001, "0.0 ms · 1 part, 1% of the window"),
        (Vec::new(), 0.0, "0.0 ms · nothing drawn again"),
    ] {
        rig.has(Game { took: 12, parts, share, seed: None, ..comet_at(3) });
        rig.app.expect(Role::Label, words);
    }
    rig.app.expect_none(Role::Label, "Seed 7");
    // It has a bar only while there is a game.
    rig.hears(|script| script.says(1, Say::Game(None)));
    rig.app.expect_none(Role::Slider, "Frame of the game");
    rig.app.expect_none(Role::Button, "Step");
}

#[test]
fn a_person_who_plays_holds_the_game_with_a_key_and_the_game_does_not_hear_of_it() {
    let mut rig = playing(on());
    rig.app.click(Role::Group, PICTURE);
    rig.log.take();
    rig.app.press("F8");
    let asked = rig.asked();
    assert_eq!(asked, [(1, Asked::Told(Tell::Game(Plays::On(false))))], "the key is the window's");
    rig.has(comet_at(1204));
    rig.app.press("F7");
    rig.app.press("Shift+F7");
    assert_eq!(rig.plays(), (vec![Plays::Next, Plays::Before], false));
    rig.app.press("Left");
    let keys = rig.inputs(1).into_iter().filter(|input| matches!(input, Input::Key(_)));
    assert_eq!(keys.count(), 2, "every other key is the game's");
    // The first frame that is kept has none before it.
    rig.has(comet_at(412));
    rig.app.press("Shift+F7");
    assert_eq!(rig.plays().0, []);
}

#[test]
fn a_held_game_does_not_hear_that_the_keyboard_went() {
    let mut rig = playing(on());
    rig.app.click(Role::Group, PICTURE);
    rig.log.take();
    rig.app.click(Role::ToggleButton, "Play");
    assert_eq!(rig.plays(), (vec![Plays::On(false)], false), "it would pause");
    rig.has(comet_at(1204));
    rig.app.click(Role::SearchField, "Find a preview");
    assert_eq!(rig.plays(), (Vec::new(), false));
    // Its player goes on at once.
    rig.app.click(Role::ToggleButton, "Play");
    assert_eq!(rig.plays(), (vec![Plays::On(true)], false));
    assert!(rig.app.find(Role::Group, PICTURE).has_focus());
    rig.has(on());
    // One that goes on hears it, as in a window of its own, though the one
    // before it was held.
    rig.app.press("F8");
    rig.has(comet_at(1204));
    rig.has(on());
    rig.asked();
    rig.app.click(Role::SearchField, "Find a preview");
    assert_eq!(rig.plays(), (Vec::new(), true));
}

#[test]
fn a_frame_s_parts_are_marked_where_its_window_is_in_the_picture() {
    use dukui_host::{News, Placed};
    use dukui_platform::Area;

    let mut scene = Scene::default();
    let part = Rect { x: 10, y: 20, width: 3, height: 4 };
    let game = Game { window: MAIN, parts: vec![part], ..Game::default() };
    scene.hear(Say::Game(Some(Box::new(game))));
    assert_eq!(scene.game_parts(), [], "nobody said where it is");
    let area = Area { x: 100, y: -21, width: 50, height: 50 };
    let title = String::new();
    let placed = Placed { window: MAIN, parent: None, title, area, keyboard: false };
    scene.hear(Say::News(News::Windows(vec![placed.clone()])));
    assert_eq!(scene.game_parts(), [], "what is outside of the picture has no mark");
    let area = Area { y: 30, ..area };
    scene.hear(Say::News(News::Windows(vec![Placed { area, ..placed }])));
    assert_eq!(scene.game_parts(), [Rect { x: 110, y: 50, ..part }]);
}

#[test]
fn the_bar_has_room_beside_an_editor() {
    let mut rig = Rig::of_size(View::One, Size::new(418.0, 690.0));
    rig.hears(|script| {
        script.shows();
        script.plays(1, comet_at(1204));
    });
    rig.app.expect(Role::Button, "Step back");
    rig.app.expect(Role::ToggleButton, "Play");
    rig.app.expect(Role::Button, "Step");
    rig.app.click(Role::PopupButton, "More");
    rig.app.expect(Role::MenuItem, "¼ speed");
    rig.app.expect(Role::CheckMenuItem, "Show redrawn parts");
    rig.app.expect(Role::Label, "1.1 ms · 3 parts, 5% of the window");
}

#[test]
fn a_held_game_looks_as_its_pictures_do() {
    for (name, width, height, variants) in [
        ("game", 1230, 690, Variants::DEFAULT | LIGHT_LARGE | RIGHT_TO_LEFT),
        ("game-narrow", 418, 690, Variants::DEFAULT),
    ] {
        let mut app = TestApp::new(app_marked(FIRST_SIZE, |script| {
            script.shows();
            script.plays(1, comet_at(1204));
        }));
        app.resize(width, height);
        app.snapshot_in(name, variants);
    }
}

#[test]
fn an_app_with_no_game_says_so() {
    let mut rig = Rig::showing(View::One);
    rig.app.press("F8");
    rig.app.press("F7");
    assert_eq!(rig.plays().0, []);
}
