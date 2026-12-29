// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game that is played in an app and written down, played again in a test.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::access::Role;
use crate::game::replay::{LAST, TEST_FOLDER};
use crate::gpu::*;
use crate::prelude::*;
use crate::testing::{Direction, TestApp, TestFrame};
use crate::{Attributes, Random};

#[derive(Clone, Debug, PartialEq)]
enum Play {
    Faster,
    Hit(f64),
}

impl Commands for Play {
    fn id(&self) -> &'static str {
        match self {
            Play::Faster => "play.faster",
            Play::Hit(_) => "play.hit",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Play::Faster => Attributes::new(),
            Play::Hit(_) => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(self.id().trim_start_matches("play.")))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Round {
    seed: u64,
    speed: f64,
}

/// Everything a loop reads goes into its world, whose sum differs if any of
/// it does.
struct Ball {
    round: Round,
    random: Random,
    steps: FixedStep,
    at: f64,
    /// Each thing that came, as it was.
    heard: Vec<String>,
}

impl CanvasContent for Ball {
    type Input = Round;
    type Command = Play;

    fn new(round: &Round) -> Ball {
        Ball {
            round: round.clone(),
            random: Random::from_seed(round.seed),
            steps: FixedStep::per_second(240),
            at: 1.0 / 3.0,
            heard: Vec::new(),
        }
    }

    fn update(&mut self, round: &Round) -> Redraw {
        self.round = round.clone();
        Redraw::No
    }

    fn render(&mut self, frame: &mut RenderFrame<Play>, _: &mut Painter) -> Next {
        let (size, scheme) = (frame.size(), frame.theme().scheme());
        let (calm, mirrored) = (frame.theme().reduce_motion(), frame.theme().right_to_left());
        self.hears(format!("{size:?} {} {scheme:?} {calm} {mirrored}", frame.scale()));
        for step in self.steps.advance(frame) {
            self.at += self.round.speed * (1.0 + self.random.below(8) as f64) / 7.0;
            for event in step.events() {
                self.hears(format!("{:?} {event:?}", frame.input().pointer_lock()));
                if matches!(event, InputEvent::Pointer(_)) {
                    frame.send(Play::Hit(self.at));
                }
            }
            if step.keys_down().contains(KeyCode::KeyD) {
                self.at *= 1.1;
            }
        }
        Next::Frame
    }
}

impl Ball {
    fn hears(&mut self, what: String) {
        self.at += what.bytes().map(f64::from).sum::<f64>() / 1e6;
        self.heard.push(what);
    }
}

struct Yard(f64);

impl Component for Yard {
    type Command = Play;

    fn view(&self) -> Element<Play> {
        col![
            button(Play::Faster),
            game_canvas::<Ball>(Round { seed: 7, speed: self.0 })
                .recorded()
                .pointer_lock(true, |_| Play::Faster)
                .describe(Text::verbatim("The yard"))
                .initial_focus(),
        ]
    }

    fn run(&mut self, command: Play, _: &mut Cx<Yard>) {
        if command == Play::Faster {
            self.0 *= 1.7;
        }
    }
}

/// A folder of a test's own, in which its loops are written down.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("dukui-play-{name}-{}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        TEST_FOLDER.set(Some(folder.0.clone()));
        folder
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        TEST_FOLDER.set(None);
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Plays a round in the app and returns what its loop sent.
fn played() -> Vec<Play> {
    let window = || Window::new(Yard(0.3));
    let mut app = TestApp::new(App::new("org.example.yard").window(window));
    app.set_direction(Direction::RightToLeft);
    app.set_reduce_motion(true);
    app.advance_frames(2);
    app.move_pointer_by(3.0, 4.0);
    app.hold_code(KeyCode::KeyD);
    app.move_pointer_by(1.0 / 3.0, -0.1);
    app.advance_frames(5);
    app.release_code(KeyCode::KeyD);
    app.run(Play::Faster);
    app.advance_frames(1);
    app.scroll(Role::Image, "The yard", Vector::new(0.0, 12.5));
    app.window(0).set_focused(false);
    app.advance_frames(3);
    app.frame_sends()
}

#[test]
fn a_game_played_again_goes_as_it_went() {
    let folder = Folder::new("again");
    let sent = played();
    assert!(sent.len() >= 2, "{sent:?}");
    let mut game = TestFrame::<Ball>::replay(folder.0.join(LAST));
    let mut again = Vec::new();
    while let Some(frame) = game.replay_frame() {
        again.extend(frame.sends().iter().cloned());
    }
    // To the last bit of each number.
    assert_eq!(again, sent);
    let heard = &game.content().heard;
    for part in ["Held", "Key(", "Scroll(", "FocusLost", "Refused"] {
        let found = heard.iter().any(|heard| heard.contains(part));
        assert_eq!(found, part != "Refused", "{part}: {heard:#?}");
    }
    // The input that the view gave in between, the last as the focus went.
    assert_eq!(game.content().round.speed.to_bits(), (0.3 * 1.7 * 1.7_f64).to_bits());
    // The test goes on by itself from there.
    let at = game.content().at;
    game.frame([], std::time::Duration::from_millis(16));
    assert!(game.content().at > at);
}

#[test]
fn a_file_cut_short_is_played_as_far_as_it_goes_and_the_game_before_is_kept() {
    let folder = Folder::new("cut");
    played();
    let text = fs::read_to_string(folder.0.join(LAST)).unwrap();
    played();
    let before = fs::read_to_string(folder.0.join("play-before.jsonl")).unwrap();
    assert_eq!(before, text);
    let cut = folder.0.join("cut.jsonl");
    fs::write(&cut, &text[..text.len() / 2]).unwrap();
    let mut game = TestFrame::<Ball>::replay(&cut);
    let frames = std::iter::from_fn(|| game.replay_frame()).count();
    let whole = text.lines().filter(|line| line.starts_with("{\"frame\"")).count();
    assert!(frames > 0 && frames < whole, "{frames} of {whole}");
}

#[test]
#[should_panic(expected = "can't be played: it is of")]
fn a_file_of_another_loop_is_not_played() {
    let folder = Folder::new("other");
    let other = "{\"begins\":[1,\"other::Loop\",null]}\n";
    fs::create_dir_all(&folder.0).unwrap();
    fs::write(folder.0.join(LAST), other).unwrap();
    let _ = TestFrame::<Ball>::replay(folder.0.join(LAST));
}

#[test]
fn a_game_that_asks_for_no_file_or_has_no_folder_writes_none() {
    let folder = Folder::new("none");
    TEST_FOLDER.set(None);
    played();
    assert!(!folder.0.exists());
}
