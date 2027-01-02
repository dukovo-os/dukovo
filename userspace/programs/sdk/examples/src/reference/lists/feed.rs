// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows that a thread tells of, by the birds a listening post hears.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Changes, Feed};

use crate::shown;

struct Bird {
    name: &'static str,
    calls: u32,
}

struct Post {
    // ANCHOR: Feed
    /// The birds by their numbers, the one heard most first.
    birds: Feed<u32, Bird, (std::cmp::Reverse<u32>, u32)>,
    // ANCHOR_END: Feed
}

impl Default for Post {
    fn default() -> Post {
        Post {
            birds: Feed::new(|number, bird: &Bird| Some((std::cmp::Reverse(bird.calls), *number))),
        }
    }
}

#[derive(Commands)]
enum BirdCommand {
    /// Listens for a while.
    Listen,
    /// Takes what was heard.
    #[command(internal)]
    Heard(Changes<u32, Bird>),
}

impl Post {
    fn row(&self, number: &u32) -> Element<BirdCommand> {
        let bird = self.birds.get(number).map_or("", |bird| bird.name);
        text(Text::data(bird)).into_element()
    }
}

impl Component for Post {
    type Command = BirdCommand;

    fn view(&self) -> Element<BirdCommand> {
        col![
            button(BirdCommand::Listen),
            list(|post: &Self| post.birds.keys(), Self::row).accessible_name(t!("bird-birds")),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: BirdCommand, cx: &mut Cx<Self>) {
        match command {
            // ANCHOR: Changes
            BirdCommand::Listen => {
                let sender = cx.sender();
                std::thread::spawn(move || {
                    let mut heard = Changes::new();
                    heard.put(1, Bird { name: "Wren", calls: 4 });
                    heard.put(2, Bird { name: "Robin", calls: 9 });
                    sender.send(BirdCommand::Heard(heard));
                });
            }
            BirdCommand::Heard(heard) => self.birds.take(&heard, cx),
            // ANCHOR_END: Changes
        }
    }
}

#[dukui::preview]
fn feed_picture() -> App {
    shown(Post::default, 260.0, 120.0)
}

#[test]
fn the_bird_that_was_heard_most_is_first() {
    let mut app = TestApp::showing(Post::default());
    let heard = [(1, Bird { name: "Wren", calls: 4 }), (2, Bird { name: "Robin", calls: 9 })];
    app.run(BirdCommand::Heard(heard.into_iter().collect()));
    let mut top = |name: &str| app.find(Role::ListItem, name).place().map(|place| place[1]);
    assert!(top("Robin") < top("Wren"));
}
