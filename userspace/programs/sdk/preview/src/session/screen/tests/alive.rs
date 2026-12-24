// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen with a program that is one: this crate's own window, in the
//! preview of its first build.

use dukui_platform::{Key, KeyEvent, WindowId};

use super::*;
use crate::session::Event;
use crate::session::apps::Apps;
use crate::session::post::{Taken, row};

/// The screen, and what its programs say.
struct Alive {
    screen: Screen<Apps>,
    taken: Taken<Event>,
}

impl Alive {
    fn new() -> Alive {
        let (post, taken) = row();
        Alive { screen: Screen::new(Apps::new(post).unwrap()), taken }
    }

    /// The preview is built, once more or for the first time.
    fn build(&mut self) {
        let path = std::env::current_exe().unwrap();
        let program = Program { path, project: std::env::temp_dir(), resources: None };
        let test = Some("window::previews::first_build::dukui_preview".to_owned());
        self.screen.show(Which { program, test }, false, Instant::now());
    }

    /// Hears the programs until what shows `is` as it is to be.
    fn until(&mut self, is: impl Fn(&Screen<Apps>) -> bool) {
        while !is(&self.screen) {
            let Some(Event::Heard(number, heard)) = self.taken.wait() else {
                panic!("the programs say nothing more");
            };
            self.screen.hear(number, heard, Instant::now());
            self.screen.presented();
            assert_eq!(self.screen.trouble(), None);
        }
    }

    /// Hears them until the program `number` shows these words.
    fn until_words(&mut self, number: u64, words: &str) {
        self.until(|screen| {
            let lines = screen.scene().map_or_else(Vec::new, Scene::lines);
            screen.number() == Some(number) && lines.iter().any(|line| line.words.contains(words))
        });
    }
}

#[test]
fn a_program_is_used_and_the_next_build_of_it_goes_on_from_there() {
    let mut alive = Alive::new();
    alive.screen.input(Input::Room(Room { width: 1300, height: 800, scale: 1.0 }));
    alive.screen.input(Input::Read(true));
    alive.screen.input(Input::Focus(true));
    alive.build();
    alive.until_words(1, "Building the previews");
    alive.until(|screen| screen.scene().is_some_and(|scene| scene.picture.width == 1300));

    // Ctrl+3 is the reader's view.
    for pressed in [true, false] {
        alive.screen.input(Input::Key(KeyEvent {
            window: WindowId(1),
            key: Key::Character("3".into()),
            code: 4,
            text: None,
            latin: Some('3'),
            pressed,
            repeat: false,
            modifiers: Modifiers { control: true, ..Modifiers::default() },
            time: Duration::ZERO,
        }));
    }
    alive.until_words(1, "What the screen reader says");

    alive.build();
    alive.until_words(2, "What the screen reader says");
    assert_eq!(alive.screen.kept(), None, "all of what was done is there");

    let recording = alive.screen.starts.recording();
    let folder = recording.parent().unwrap();
    assert!(folder.exists());
    drop(alive);
    assert!(!folder.exists(), "it leaves nothing behind");
}
