// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guide to the network, by recipes from a server.

use std::path::PathBuf;

use dukui::access::Role;
use dukui::format::DurationStyle;
use dukui::prelude::*;
use dukui::serde::Deserialize;
use dukui::testing::{TestApp, TestNetwork};
use web_client::recorded::{Exchange, Recorded};
use web_client::{Client, Problem};

use crate::shown;

// ANCHOR: client
/// The app's client. Make one: its copies share the connections it keeps.
fn client() -> Client {
    Client::new("Recipes/1.0")
}
// ANCHOR_END: client

// ANCHOR: fetch
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(crate = "dukui::serde")]
struct Recipe {
    name: String,
    minutes: u32,
}

async fn recipes(client: Client, from: Url) -> Result<Vec<Recipe>, Text> {
    let answer = client.get(&from).send().await;
    answer.and_then(|answer| answer.json()).map_err(|problem| reason(&problem))
}
// ANCHOR_END: fetch

// ANCHOR: reason
/// What went wrong, in words for the person.
fn reason(problem: &Problem) -> Text {
    match problem.status() {
        Some(404 | 410) => t!("fetch-gone"),
        _ => problem.reason(),
    }
}
// ANCHOR_END: reason

// ANCHOR: download
/// Fetches a file to `to`, which has the whole of it or is as it was.
async fn download(client: Client, from: Url, to: PathBuf, progress: Progress) -> Result<(), Text> {
    let heard = |there: u64, whole: Option<u64>| match whole {
        Some(whole) => progress.report(there as f64 / whole as f64, t!("recipes-loading")),
        None => progress.report_text(t!("recipes-loading")),
    };
    let book = client.get(&from).at_most(500_000_000);
    book.download(&to, heard).await.map_err(|problem| reason(&problem))
}
// ANCHOR_END: download

const LIST: &str = "https://recipes.example.org/all.json";
const BOOK: &str = "https://recipes.example.org/book.pdf";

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

fn with(client: Client) -> Recipes {
    let urls = [LIST, BOOK].map(|url| Url::parse(url).unwrap());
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

/// An app that is given `answers` in place of the server.
fn answered(answers: impl IntoIterator<Item = Exchange>) -> TestApp {
    let server = answers.into_iter().fold(Recorded::new(), Recorded::answer);
    TestApp::showing(with(server.client(Client::builder("Recipes/1.0"))))
}

// ANCHOR: test
#[test]
fn recipes_that_came_stay_when_the_server_fails() {
    let list = || Exchange::get("https://recipes.example.org/all.json");
    let server = Recorded::new()
        .answer(list().json(r#"[{ "name": "Barley soup", "minutes": 40 }]"#))
        .answer(list().status(500));
    let client = server.client(Client::builder("Recipes/1.0"));
    let mut app = TestApp::showing(with(client));
    app.click(Role::Button, "Get recipes");
    app.settle();
    app.expect(Role::Label, "Barley soup");
    app.click(Role::Button, "Get recipes");
    app.settle();
    app.find_containing(Role::Label, "Try again later.");
    app.expect(Role::Label, "Barley soup");
}
// ANCHOR_END: test

#[test]
fn a_file_is_there_once_it_is_whole() {
    let book = || Exchange::get(BOOK);
    let mut app = answered([book().body("All the recipes"), book().status(404)]);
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
    let mut app = answered([Exchange::get(LIST).without_network()]);
    app.set_network(TestNetwork::offline());
    app.expect(Role::Label, "You are offline. These are the recipes from last time.");
    app.set_network(TestNetwork::metered());
    app.expect(Role::Label, "This network may cost money, so the book waits for you to ask.");
    app.click(Role::Button, "Get recipes");
    app.settle();
    app.expect(Role::Label, "This computer has no network.");
}
