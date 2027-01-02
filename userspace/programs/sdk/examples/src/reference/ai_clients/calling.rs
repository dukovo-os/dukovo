// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one client may do and another may not, and how strictly the person
//! is asked, by a jukebox that people and clients wish songs of.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{Answer, TestApp, json};
use dukui::{ActsOn, Arguments, Stricter, calling_client};

struct Wish {
    song: String,
    /// The key of the client that wished for it. None for the person, and for
    /// a client without one, which can take nothing back.
    by: Option<String>,
}

#[derive(Default)]
struct Jukebox {
    wishes: Vec<Wish>,
    volume: u8,
}

#[derive(Commands)]
#[commands(component = Jukebox)]
enum JukeboxCommand {
    /// Wishes for a song.
    Wish {
        /// The song's name.
        song: String,
    },
    /// Takes the last wish back.
    TakeBack,
    /// Sets how loud it plays, from 0 to 100.
    #[command(range = 0..=100)]
    Volume(u8),
}

#[queries]
impl Jukebox {
    /// The songs that clients wished for, and with `everyones` the person's
    /// too.
    fn songs(&self, everyones: bool) -> Vec<String> {
        let is_told = |wish: &&Wish| everyones || wish.by.is_some();
        self.wishes.iter().filter(is_told).map(|wish| wish.song.clone()).collect()
    }
}

impl Component for Jukebox {
    type Command = JukeboxCommand;

    fn view(&self) -> Element<JukeboxCommand> {
        col![
            text(t!("jukebox-wishes", count = self.wishes.len())),
            button(JukeboxCommand::TakeBack),
            form![slider(self.volume, JukeboxCommand::Volume)],
        ]
        .padding(Space::Margin)
    }

    // ANCHOR: CallingClient
    /// The person takes back any wish, and a client only its own.
    fn command_state(&self, command: &JukeboxCommand) -> CommandState {
        let JukeboxCommand::TakeBack = command else { return CommandState::available() };
        let Some(last) = self.wishes.last() else {
            return CommandState::unavailable(t!("jukebox-empty"));
        };
        match calling_client() {
            Some(client) if last.by.is_none() || client.key() != last.by.as_deref() => {
                CommandState::unavailable(t!("jukebox-not-yours"))
            }
            _ => CommandState::available(),
        }
    }
    // ANCHOR_END: CallingClient

    // ANCHOR: Stricter
    fn acts_on(&self, command: &JukeboxCommand, on: &mut ActsOn) {
        match command {
            // What is too loud is asked about each time.
            JukeboxCommand::Volume(80..) => on.stricter(Stricter::AlwaysAsked),
            // The yes is for this song, and not for one that comes after it.
            JukeboxCommand::TakeBack => {
                if let Some(last) = self.wishes.last() {
                    on.text(t!("jukebox-song"), Text::data(&last.song));
                }
            }
            _ => {}
        }
    }
    // ANCHOR_END: Stricter

    // ANCHOR: Arguments
    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn) {
        // What the person wished for is their own.
        if query == "jukebox.songs" && arguments.get("everyones") == Some(&true.into()) {
            on.stricter(Stricter::Reads);
        }
    }
    // ANCHOR_END: Arguments

    fn run(&mut self, command: JukeboxCommand, cx: &mut Cx<Self>) {
        match command {
            JukeboxCommand::Wish { song } => {
                let by = cx.client_key().map(str::to_owned);
                self.wishes.push(Wish { song, by });
            }
            JukeboxCommand::TakeBack => {
                self.wishes.pop();
            }
            JukeboxCommand::Volume(volume) => self.volume = volume,
        }
    }

    fn declare(d: &mut Declare<Self>) {
        d.queries();
    }
}

fn wish(song: &str) -> JukeboxCommand {
    JukeboxCommand::Wish { song: song.into() }
}

#[test]
fn a_client_takes_back_its_own_wish_and_not_the_persons() {
    let mut app = TestApp::showing(Jukebox::default());
    app.run(wish("Blue Hour"));
    let refused = app.mcp_call("jukebox.take-back", json!({}));
    assert!(refused.result().text().contains("Somebody else wished for it."));
    app.mcp_call("jukebox.wish", json!({ "song": "Low Tide" }));
    app.answer_card(Answer::Allow);
    app.expect(Role::Label, "2 wishes");
    app.mcp_call("jukebox.take-back", json!({}));
    assert!(app.card().unwrap().text.contains("Song: Low Tide"));
    app.answer_card(Answer::Allow);
    app.expect(Role::Label, "1 wish");
    app.click(Role::Button, "Take back");
    app.expect(Role::Label, "No wishes");
}

#[test]
fn a_client_does_not_take_back_what_another_wished_for() {
    let wishes = vec![Wish { song: "Blue Hour".into(), by: Some("8a".into()) }];
    let mut app = TestApp::showing(Jukebox { wishes, volume: 0 });
    let refused = app.mcp_call("jukebox.take-back", json!({}));
    assert!(app.card().is_none());
    assert!(refused.result().text().contains("Somebody else wished for it."));
}

#[test]
fn what_is_loud_and_what_is_the_persons_own_is_asked_about() {
    let mut app = TestApp::showing(Jukebox::default());
    for (volume, may_relax) in [(20, true), (90, false)] {
        app.mcp_call("jukebox.volume", json!({ "value": volume }));
        assert_eq!(app.card().map(|card| card.relaxable), Some(may_relax));
        app.answer_card(Answer::Deny);
    }
    app.mcp_call("jukebox.songs", json!({ "everyones": false }));
    assert!(app.card().is_none());
    app.mcp_call("jukebox.songs", json!({ "everyones": true }));
    assert!(app.card().is_some());
}
