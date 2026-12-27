// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guide to the network, by recipes from a server, fetched with
//! `reqwest`.

use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

use dukui::access::Role;
use dukui::format::DurationStyle;
use dukui::outbound::outbound;
use dukui::prelude::*;
use dukui::serde::{Deserialize, Serialize};
use dukui::testing::{TestApp, TestNetwork};
use reqwest::{Client, ClientBuilder, Proxy, Response, StatusCode};
use rustls::crypto::ring;

use crate::shown;

// ANCHOR: client
/// The app's client. Make one: its copies share the connections it keeps.
fn client() -> ClientBuilder {
    Client::builder().connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(20))
}
// ANCHOR_END: client

// ANCHOR: fetch
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(crate = "dukui::serde")]
struct Recipe {
    name: String,
    minutes: u32,
}

async fn recipes(client: Client, from: Url) -> Result<Vec<Recipe>, Text> {
    ask(&client, &from).await?.json().await.map_err(reason)
}

/// Asks the server, once it is sure that this may be sent.
async fn ask(client: &Client, url: &Url) -> Result<Response, Text> {
    outbound(url).await.map_err(|refused| refused.reason())?;
    let answer = client.get(url.as_str()).send().await;
    answer.and_then(Response::error_for_status).map_err(reason)
}
// ANCHOR_END: fetch

// ANCHOR: reason
/// What went wrong, in words for the person.
fn reason(error: reqwest::Error) -> Text {
    match error.status() {
        Some(StatusCode::NOT_FOUND | StatusCode::GONE) => t!("fetch-gone"),
        Some(_) => t!("fetch-refused"),
        None if error.is_timeout() => t!("fetch-slow"),
        None if error.is_decode() => t!("fetch-unreadable"),
        None => t!("fetch-no-answer"),
    }
}
// ANCHOR_END: reason

// ANCHOR: download
/// Fetches a file to `to`, which has the whole of it or is as it was.
async fn download(client: Client, from: Url, to: PathBuf, progress: Progress) -> Result<(), Text> {
    let mut answer = ask(&client, &from).await?;
    let size = answer.content_length();
    let mut bytes = Vec::new();
    while let Some(piece) = answer.chunk().await.map_err(reason)? {
        bytes.extend_from_slice(&piece);
        match size {
            Some(size) => {
                progress.report(bytes.len() as f64 / size as f64, t!("recipes-loading"));
            }
            None => progress.report_text(t!("recipes-loading")),
        }
    }
    FileRef::at(to).write(bytes).await.map_err(|error| error.reason())
}
// ANCHOR_END: download

struct Recipes {
    client: Client,
    /// The address of the recipes, and that of the book.
    urls: [Url; 2],
    list: Vec<Recipe>,
    problem: Option<Text>,
    fetching: Option<f64>,
    has_book: bool,
}

#[derive(Commands)]
#[commands(prefix = "recipes")]
enum RecipesCommand {
    /// Gets the newest recipes.
    #[command(shortcut = "Ctrl+R", uses("network.outbound"))]
    Fetch,
    #[command(internal)]
    Came(Result<Vec<Recipe>, Text>),
    /// Gets the book of all recipes, to read without a network.
    #[command(uses("network.outbound"))]
    Book,
    /// Stops getting the book.
    Stop,
    #[command(internal)]
    Reported(Report),
    #[command(internal)]
    BookCame(Result<(), Text>),
}

impl Component for Recipes {
    type Command = RecipesCommand;

    fn view(&self) -> Element<RecipesCommand> {
        // ANCHOR: offline
        let network = system::network();
        let note = if !network.online() {
            Some(t!("recipes-offline"))
        } else if network.metered() {
            Some(t!("recipes-metered"))
        } else {
            None
        };
        // ANCHOR_END: offline
        col![
            note.map(|note| text(note).caption()),
            self.problem.clone().map(text),
            col(self.list.iter().map(|recipe| {
                let time = Duration::from_mins(recipe.minutes.into());
                row![
                    text(Text::data(&recipe.name)),
                    spacer(),
                    text(format::duration(time, DurationStyle::Spoken)),
                ]
                .key(recipe.name.clone())
            })),
            self.fetching.map(|done| progress(done).accessible_name(t!("recipes-loading"))),
            self.has_book.then(|| text(t!("recipes-have-book"))),
            row![
                button(RecipesCommand::Fetch).primary(),
                button(RecipesCommand::Book),
                self.fetching.map(|_| button(RecipesCommand::Stop)),
            ],
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: RecipesCommand, cx: &mut Cx<Self>) {
        match command {
            // ANCHOR: run
            RecipesCommand::Fetch => {
                let [list, _] = self.urls.clone();
                let work = recipes(self.client.clone(), list);
                cx.spawn(work, RecipesCommand::Came).latest("recipes");
            }
            RecipesCommand::Came(Ok(recipes)) => {
                self.list = recipes;
                self.problem = None;
            }
            // What came before stays on the screen.
            RecipesCommand::Came(Err(reason)) => self.problem = Some(reason),
            // ANCHOR_END: run
            // ANCHOR: run_download
            RecipesCommand::Book => {
                let client = self.client.clone();
                let [_, book] = self.urls.clone();
                let to = app::data_folder().join("book.pdf");
                self.fetching = Some(0.0);
                cx.spawn_with_progress(
                    |progress| download(client, book, to, progress),
                    RecipesCommand::BookCame,
                )
                .on_progress(RecipesCommand::Reported)
                .replacing("book");
            }
            RecipesCommand::Stop => {
                cx.cancel("book");
                self.fetching = None;
            }
            // ANCHOR_END: run_download
            RecipesCommand::Reported(report) => {
                self.fetching = Some(report.fraction().unwrap_or_default());
            }
            RecipesCommand::BookCame(came) => {
                self.fetching = None;
                self.has_book = came.is_ok();
                self.problem = came.err();
            }
        }
    }
}

fn with(client: ClientBuilder) -> Recipes {
    // The cryptography that this tree builds. An app's `reqwest` brings its
    // own.
    let _ = ring::default_provider().install_default();
    let url = |at: &str| Url::parse(&format!("http://recipes.example.org/{at}")).unwrap();
    let (client, urls) = (client.build().unwrap(), [url("all.json"), url("book.pdf")]);
    Recipes { client, urls, list: Vec::new(), problem: None, fetching: None, has_book: false }
}

fn pictured() -> Recipes {
    let recipes = [("Barley soup", 40), ("Flatbread", 25), ("Plum cake", 70)];
    let list = recipes.map(|(name, minutes)| Recipe { name: name.into(), minutes }).to_vec();
    Recipes { list, ..with(client()) }
}

#[dukui::preview]
fn run_picture() -> App {
    shown(pictured, 360.0, 200.0)
}

// ANCHOR: server
/// An app that asks a small server of the test's in place of the real one.
/// It gives each request the next of `answers`.
fn answered(answers: Vec<(u32, &'static str)>) -> Recipes {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for (status, body) in answers {
            let (mut asked, _) = listener.accept()?;
            let _ = asked.read(&mut [0; 4096])?;
            let head = format!("HTTP/1.1 {status} -\r\nConnection: close\r\n");
            write!(asked, "{head}Content-Length: {}\r\n\r\n{body}", body.len())?;
        }
        io::Result::Ok(())
    });
    with(client().proxy(Proxy::all(address).unwrap()))
}
// ANCHOR_END: server

// ANCHOR: test
#[test]
fn recipes_that_came_stay_when_the_server_fails() {
    let soup = r#"[{ "name": "Barley soup", "minutes": 40 }]"#;
    let mut app = TestApp::showing(answered(vec![(200, soup), (503, "")]));
    app.click(Role::Button, "Get recipes");
    app.settle();
    app.expect(Role::Label, "Barley soup");
    app.click(Role::Button, "Get recipes");
    app.settle();
    app.expect(Role::Label, "The server could not answer. Try again later.");
    app.expect(Role::Label, "Barley soup");
}
// ANCHOR_END: test

#[test]
fn a_file_is_there_once_it_is_whole() {
    let mut app = TestApp::showing(answered(vec![(200, "All the recipes"), (404, "")]));
    app.click(Role::Button, "Get the whole book");
    app.settle();
    app.expect(Role::Label, "The book is on this computer.");
    let book = app.data_folder().join("book.pdf");
    assert_eq!(std::fs::read_to_string(&book).unwrap(), "All the recipes");
    app.click(Role::Button, "Get the whole book");
    app.settle();
    app.expect(Role::Label, "The recipes are no longer at this address.");
    assert_eq!(std::fs::read_to_string(&book).unwrap(), "All the recipes");
}

#[test]
fn a_network_that_costs_money_or_is_not_there_is_said() {
    let mut app = TestApp::showing(answered(Vec::new()));
    app.set_network(TestNetwork::offline());
    app.expect(Role::Label, "You are offline. These are the recipes from last time.");
    app.set_network(TestNetwork::metered());
    app.expect(Role::Label, "This network may cost money, so the book waits for you to ask.");
    app.click(Role::Button, "Get recipes");
    app.settle();
    app.expect(Role::Label, "The server cannot be reached.");
}
