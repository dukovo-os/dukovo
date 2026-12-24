// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app is opened with and who asked, by a reader of feeds.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Feeds {
    address: Option<Url>,
    asked_by: Option<Text>,
}

#[derive(Commands)]
enum FeedCommand {
    /// Shows the feed a link names.
    #[command(internal)]
    Opened(Opened),
    /// Follows the feed that is shown.
    Follow,
}

impl Component for Feeds {
    type Command = FeedCommand;

    fn view(&self) -> Element<FeedCommand> {
        let address = match &self.address {
            Some(address) => text(Text::data(&address.to_string())),
            None => text(t!("feed-none")),
        };
        col![address, self.asked_by.clone().map(text), button(FeedCommand::Follow)]
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: FeedCommand, cx: &mut Cx<Self>) {
        match command {
            // ANCHOR: Opened
            FeedCommand::Opened(opened) => {
                // A link asks and does not act: show it, and let the person follow it.
                self.address = opened.links().first().cloned();
            }
            // ANCHOR_END: Opened
            FeedCommand::Follow => {
                // ANCHOR: Origin
                self.asked_by = match cx.origin() {
                    Origin::Person => Some(t!("feed-followed")),
                    Origin::Client(client) => Some(client_line(client)),
                    _ => None,
                };
                // ANCHOR_END: Origin
            }
        }
    }
}

// ANCHOR: ClientName
fn client_line(client: &dukui::ClientName) -> Text {
    t!("feed-followed-by", client = client.name())
}
// ANCHOR_END: ClientName

#[dukui::preview]
fn opened_picture() -> App {
    shown(Feeds::default, 320.0, 140.0)
}

#[test]
fn a_link_is_shown_and_then_followed() {
    let app = App::new("org.example.feeds")
        .window(|| Window::new(Feeds::default()))
        .on_open(FeedCommand::Opened);
    let mut app = TestApp::new(app);
    app.open_link("https://example.org/news.xml", Origin::Person);
    app.expect(Role::Label, "https://example.org/news.xml");
    app.click(Role::Button, "Follow feed");
    app.expect(Role::Label, "You follow this feed");
}
