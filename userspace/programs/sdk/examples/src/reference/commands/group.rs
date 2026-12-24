// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A group of commands and what its attributes say, by a music player.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{ActsOn, Attributes, Choices, Commands, NewId, SetsValue, StandardGroup, Uses};

use crate::shown;

// ANCHOR: Choices
#[derive(CommandArg, Clone, Debug, PartialEq)]
enum PlayOrder {
    InOrder,
    Shuffled,
}

fn order_names() -> Vec<Text> {
    PlayOrder::all().iter().map(PlayOrder::label).collect()
}
// ANCHOR_END: Choices

#[derive(CommandArg, Clone, Debug, PartialEq)]
struct TrackId(u64);

// ANCHOR: Commands
#[derive(Commands)]
enum PlayerCommand {
    /// Starts or pauses the music.
    #[command(view, shortcut = "Ctrl+P")]
    Play,
    /// Sets how loud the music is, from 0 to 100.
    #[command(view, range = 0..=100)]
    Volume(u32),
    /// Adds a track and answers with its ID.
    #[command(returns = TrackId)]
    Add,
    /// Removes the last track.
    #[command(standard = Delete, destructive)]
    Remove,
}
// ANCHOR_END: Commands

#[derive(Default)]
struct Player {
    tracks: Vec<TrackId>,
    playing: bool,
    volume: u32,
}

impl Component for Player {
    type Command = PlayerCommand;

    fn view(&self) -> Element<PlayerCommand> {
        col![
            text(t!("player-tracks", count = self.tracks.len())),
            row![button(PlayerCommand::Play).primary(), button(PlayerCommand::Add)],
            volume_stepper(self.volume, PlayerCommand::Volume),
            button(PlayerCommand::Remove),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: PlayerCommand, cx: &mut Cx<Self>) {
        match command {
            PlayerCommand::Play => self.playing = !self.playing,
            PlayerCommand::Volume(volume) => self.volume = volume,
            PlayerCommand::Add => {
                let id: TrackId = fresh(cx);
                cx.reply(TrackId(id.0));
                self.tracks.push(id);
            }
            PlayerCommand::Remove => drop(self.tracks.pop()),
        }
    }

    // ANCHOR: CommandState
    fn command_state(&self, command: &PlayerCommand) -> CommandState {
        match command {
            PlayerCommand::Play | PlayerCommand::Remove if self.tracks.is_empty() => {
                CommandState::unavailable(t!("player-nothing"))
            }
            _ => CommandState::available(),
        }
    }
    // ANCHOR_END: CommandState

    // ANCHOR: ActsOn
    fn acts_on(&self, command: &PlayerCommand, on: &mut ActsOn) {
        if let PlayerCommand::Remove = command {
            on.text(t!("player-queue"), t!("player-tracks", count = self.tracks.len()));
        }
    }
    // ANCHOR_END: ActsOn
}

// ANCHOR: SetsValue
/// A stepper for any command that carries a number.
fn volume_stepper<C, G>(value: u32, make: impl Fn(u32) -> G) -> Element<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<u32>,
{
    stepper(value, make).into_element()
}
// ANCHOR_END: SetsValue

// ANCHOR: NewId
fn fresh<I: NewId + 'static>(cx: &mut Cx<Player>) -> I {
    cx.new_id()
}
// ANCHOR_END: NewId

// ANCHOR: Uses
/// A button that any view may hold whose commands `uses` the group `G`.
fn action<C: Uses<G>, G: Commands>(command: G) -> Element<C> {
    button(command).into_element()
}
// ANCHOR_END: Uses

// ANCHOR: Attributes
// ANCHOR: Returns
fn describe_command(command: &impl Commands) -> String {
    let attributes: Attributes = command.attributes();
    let answer = attributes.returns.map_or("nothing", |returns| returns.name());
    format!("{} destructive: {}, answers: {answer}", command.id(), attributes.destructive)
}
// ANCHOR_END: Returns
// ANCHOR_END: Attributes

// ANCHOR: Standard
// ANCHOR: StandardGroup
/// Whether a standard command, such as `edit.copy`, edits the content.
fn edits(id: &str) -> bool {
    Standard::from_id(id).is_some_and(|standard| standard.group() == StandardGroup::Edit)
}
// ANCHOR_END: StandardGroup
// ANCHOR_END: Standard

#[dukui::preview]
fn commands_picture() -> App {
    shown(Player::default, 320.0, 180.0)
}

#[test]
fn a_track_can_be_added_and_removed() {
    let mut app = TestApp::showing(Player::default());
    assert!(!app.find(Role::Button, "Play").is_enabled());
    app.click(Role::Button, "Add track");
    app.expect(Role::Label, "1 track");
    app.click(Role::Button, "Delete");
    app.expect(Role::Label, "No tracks");
}

#[test]
fn the_attributes_say_what_a_command_does() {
    assert_eq!(order_names().len(), 2);
    let text = describe_command(&PlayerCommand::Remove);
    assert_eq!(text, "player.remove destructive: true, answers: nothing");
    assert!(edits("edit.delete"));
    assert!(!edits("app.quit"));
    let _: fn(PlayerCommand) -> Element<PlayerCommand> = action;
}
