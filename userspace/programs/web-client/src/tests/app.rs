// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A client in an app's tasks, where DukUI says what may be sent.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use super::server::{Server, answer};
use crate::recorded::{Exchange, Recorded};
use crate::{Client, Problem};

const ADDRESS: &str = "https://a.example/soup";

struct Soup {
    client: Client,
    from: Url,
    shown: Result<String, Problem>,
}

#[derive(Commands)]
#[commands(prefix = "web-client-test")]
enum SoupCommand {
    #[command(internal, uses("network.outbound", "network.local"))]
    Get,
    #[command(internal)]
    Came(Result<String, Problem>),
}

impl Component for Soup {
    type Command = SoupCommand;

    fn view(&self) -> Element<SoupCommand> {
        match &self.shown {
            Ok(soup) => text(Text::data(soup)).into_element(),
            Err(problem) => text(problem.reason()).into_element(),
        }
    }

    fn run(&mut self, command: SoupCommand, cx: &mut Cx<Self>) {
        match command {
            SoupCommand::Get => {
                let request = self.client.get(&self.from);
                let soup = async { Ok(request.send().await?.text()?.to_owned()) };
                cx.spawn(soup, SoupCommand::Came);
            }
            SoupCommand::Came(soup) => self.shown = soup,
        }
    }
}

fn showing(client: Client, from: Url) -> TestApp {
    TestApp::showing(Soup { client, from, shown: Ok(String::new()) })
}

#[test]
fn an_app_shows_what_came_and_what_went_wrong_in_words() {
    let server = Recorded::new()
        .answer(Exchange::get(ADDRESS).body("Barley soup"))
        .answer(Exchange::get(ADDRESS).without_network());
    let mut app = showing(server.client(Client::builder("tests/1")), Url::parse(ADDRESS).unwrap());
    app.run(SoupCommand::Get);
    app.settle();
    app.expect(Role::Label, "Barley soup");
    app.run(SoupCommand::Get);
    app.settle();
    app.expect(Role::Label, "This computer has no network.");
}

#[test]
fn a_client_as_an_app_makes_it_sends_for_a_command_that_says_so() {
    let server = Server::giving(vec![answer("200 OK", &[], "Barley soup")]);
    let mut app = showing(Client::new("tests/1"), server.url("/soup"));
    app.run(SoupCommand::Get);
    app.settle();
    app.expect(Role::Label, "Barley soup");
    assert_eq!(server.lines(), ["GET /soup"]);
}

#[tokio::test]
async fn nothing_is_sent_where_nobody_can_say_for_whom() {
    let client = Client::new("tests/1");
    let problem = client.get(&Url::parse(ADDRESS).unwrap()).send().await.unwrap_err();
    assert!(matches!(problem, Problem::NotAllowed(_)), "{problem:?}");
}
