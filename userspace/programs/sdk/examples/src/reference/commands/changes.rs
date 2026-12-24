// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window that hears which rows of a model changed.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::subscription::changed_keys;
use dukui::testing::TestApp;

#[derive(Default)]
struct Playlist {
    tracks: u64,
}

#[derive(Commands)]
#[commands(model = Playlist)]
enum PlaylistCommand {
    /// Adds a track to the playlist.
    Append,
}

impl Model for Playlist {
    type Command = PlaylistCommand;

    fn run(&mut self, command: PlaylistCommand, cx: &mut ModelCx<Self>) {
        match command {
            PlaylistCommand::Append => {
                self.tracks += 1;
                cx.touched(self.tracks);
            }
        }
    }

    fn declare(d: &mut Declare<Self>) {
        d.reports_touched();
    }
}

#[derive(Default)]
struct Queue {
    newest: Option<u64>,
}

#[derive(Commands)]
#[commands(uses(PlaylistCommand))]
enum QueueCommand {
    /// Notes what changed in the playlist.
    #[command(internal)]
    Heard(Changed<u64>),
}

impl Component for Queue {
    type Command = QueueCommand;

    fn view(&self) -> Element<QueueCommand> {
        let newest = self.newest.map(|track| text(t!("queue-newest", track = track)));
        col![newest, button(PlaylistCommand::Append)].spacing(Space::Related).padding(Space::Margin)
    }

    // ANCHOR: Changed
    fn subscriptions(&self) -> Subscriptions<QueueCommand> {
        Subscriptions::none().add(changed_keys(&Shared::<Playlist>::of_app(), QueueCommand::Heard))
    }

    fn run(&mut self, command: QueueCommand, _cx: &mut Cx<Self>) {
        match command {
            QueueCommand::Heard(changed) => {
                self.newest = changed.keys().to_vec().last().copied();
            }
        }
    }
    // ANCHOR_END: Changed
}

fn queue() -> App {
    App::new("org.example.queue")
        .model(Playlist::default())
        .window(|| Window::new(Queue::default()).size(320.0, 120.0))
}

#[dukui::preview]
fn changed_picture() -> App {
    queue()
}

#[test]
fn the_window_hears_the_new_track() {
    let mut app = TestApp::new(queue());
    app.click(Role::Button, "Add to playlist");
    app.expect(Role::Label, "Newest: track 1");
}
