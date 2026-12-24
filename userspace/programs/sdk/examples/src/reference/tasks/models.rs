// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a component hears of a model, by the songs of a playlist.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Playlist {
    songs: Vec<String>,
}

#[derive(Commands)]
#[commands(model = Playlist)]
enum LineupCommand {
    #[command(internal)]
    Add(String),
}

impl Model for Playlist {
    type Command = LineupCommand;

    fn run(&mut self, command: LineupCommand, cx: &mut ModelCx<Self>) {
        let LineupCommand::Add(title) = command;
        cx.touched(self.songs.len());
        self.songs.push(title);
    }
}

struct Player {
    playlist: Shared<Playlist>,
    count: usize,
    newest: Option<usize>,
}

#[derive(Commands)]
enum RadioCommand {
    /// Adds a song to the playlist.
    Add,
    #[command(internal)]
    Changed,
    #[command(internal)]
    Touched(Changed<usize>),
}

impl Component for Player {
    type Command = RadioCommand;

    fn view(&self) -> Element<RadioCommand> {
        col![
            text(t!("radio-songs", count = self.count)),
            self.newest.map(|number| text(t!("radio-newest", number = number + 1))),
            button(RadioCommand::Add),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn subscriptions(&self) -> Subscriptions<RadioCommand> {
        subscriptions![
            // ANCHOR: changes
            changes(&self.playlist, RadioCommand::Changed),
            // ANCHOR_END: changes
            // ANCHOR: changed_keys
            changed_keys(&self.playlist, RadioCommand::Touched),
            // ANCHOR_END: changed_keys
        ]
    }

    fn run(&mut self, command: RadioCommand, cx: &mut Cx<Self>) {
        match command {
            RadioCommand::Add => {
                cx.send(&self.playlist, LineupCommand::Add("Harbor".to_owned()));
            }
            RadioCommand::Changed => self.count = self.playlist.get().songs.len(),
            RadioCommand::Touched(change) => {
                self.newest = change.keys().iter().last().copied();
            }
        }
    }
}

fn player() -> Player {
    Player { playlist: Shared::new(Playlist::default()), count: 0, newest: None }
}

#[dukui::preview]
fn changes_picture() -> App {
    shown(player, 240.0, 140.0)
}

#[test]
fn a_song_added_to_the_playlist_is_counted() {
    let mut app = TestApp::new(shown(player, 240.0, 140.0));
    app.click(Role::Button, "Add");
    app.expect(Role::Label, "1 song");
    app.expect(Role::Label, "Newest: number 1");
}
