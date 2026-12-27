// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sliders, progress and meters, by a music player.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

struct Player {
    volume: u8,
    position: Duration,
}

impl Default for Player {
    fn default() -> Player {
        Player { volume: 60, position: Duration::from_secs(84) }
    }
}

#[derive(Commands)]
enum SoundCommand {
    /// Sets how loud the music plays.
    Volume(u8),
    /// Moves to a place in the song.
    Position(Duration),
}

impl Component for Player {
    type Command = SoundCommand;

    fn view(&self) -> Element<SoundCommand> {
        form![
            // ANCHOR: slider
            slider(self.volume, SoundCommand::Volume).range(0..=100).step(5),
            // ANCHOR_END: slider
            // ANCHOR: SliderValue
            // A slider holds an integer, a float or a `Duration`.
            slider(self.position, SoundCommand::Position)
                .range(Duration::ZERO..=Duration::from_secs(230)),
            // ANCHOR_END: SliderValue
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: SoundCommand, _cx: &mut Cx<Self>) {
        match command {
            SoundCommand::Volume(volume) => self.volume = volume,
            SoundCommand::Position(position) => self.position = position,
        }
    }
}

#[dukui::preview]
fn slider_picture() -> App {
    shown(Player::default, 280.0, 120.0)
}

#[dukui::preview]
fn slider_value_picture() -> App {
    slider_picture()
}

#[derive(Default)]
struct Library;

#[derive(Commands)]
enum LibraryCommand {}

impl Component for Library {
    type Command = LibraryCommand;

    fn view(&self) -> Element<LibraryCommand> {
        col![
            // ANCHOR: progress
            progress(0.4).accessible_name(t!("library-copying")),
            // ANCHOR_END: progress
            // ANCHOR: busy
            progress::busy().accessible_name(t!("library-scanning")),
            // ANCHOR_END: busy
            // ANCHOR: ring
            progress::ring().accessible_name(t!("library-syncing")),
            // ANCHOR_END: ring
            // ANCHOR: meter
            // A full disk is the poor end, so the best value is the low one.
            meter(52.0, 0.0..=64.0).high(48.0).optimum(0.0).accessible_name(t!("library-storage")),
            // ANCHOR_END: meter
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: LibraryCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn progress_picture() -> App {
    shown(Library::default, 280.0, 150.0)
}

#[dukui::preview]
fn busy_picture() -> App {
    progress_picture()
}

#[dukui::preview]
fn ring_picture() -> App {
    progress_picture()
}

#[dukui::preview]
fn meter_picture() -> App {
    progress_picture()
}

#[test]
fn an_arrow_key_turns_the_volume_up_by_a_step() {
    let mut app = TestApp::showing(Player::default());
    app.press("Right");
    assert_eq!(app.find(Role::Slider, "Volume").value(), "65");
}

#[test]
fn copying_and_storage_are_named() {
    let mut app = TestApp::showing(Library);
    app.expect(Role::ProgressBar, "Copying songs");
    app.expect(Role::Meter, "Storage used");
}

#[test]
fn the_volume_is_read_as_a_slider() {
    let mut app = TestApp::new(slider_picture());
    roles::hold(&mut app, &[("slider", Role::Slider, "Volume")]);
}

#[test]
fn what_goes_on_and_what_is_full_are_told_apart() {
    let mut app = TestApp::new(progress_picture());
    let elements =
        [("progress", Role::ProgressBar, "Copying songs"), ("meter", Role::Meter, "Storage used")];
    roles::hold(&mut app, &elements);
}
