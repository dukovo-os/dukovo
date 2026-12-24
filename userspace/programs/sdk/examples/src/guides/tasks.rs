// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guide to tasks and subscriptions, by a search through recipes.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread;

use dukui::Connection;
use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, file_ref};

use crate::shown;

const RECIPES: [&str; 5] = ["Barley soup", "Bean stew", "Flatbread", "Leek soup", "Plum cake"];

#[derive(Default)]
struct Cookbook {
    query: String,
    found: Vec<String>,
    notes: String,
    shared: Option<FileRef>,
    /// The computer in the kitchen that sends the dish of the day.
    server: Option<SocketAddr>,
    arrived: Vec<String>,
    offline: bool,
    unanswered: bool,
    refreshed: u32,
    previews: Vec<Vec<u8>>,
    problem: Option<FileError>,
}

#[derive(Commands)]
#[commands(prefix = "lookup")]
enum LookupCommand {
    /// Searches for a recipe as the person types.
    #[command(view)]
    SetQuery(String),
    #[command(internal)]
    Found(Vec<String>),
    /// Saves the cooking notes.
    Save,
    #[command(internal)]
    Saved(Result<(), FileError>),
    /// Shows the dish of the day.
    Dish,
    #[command(internal)]
    DishCame(Option<String>),
    #[command(internal)]
    Arrived(Result<FileRef, FileError>),
    #[command(internal)]
    Connection(Connection),
    #[command(internal)]
    Refresh(DateTime),
}

async fn search(query: String) -> Vec<String> {
    let query = query.to_lowercase();
    let found = RECIPES.iter().filter(|name| name.to_lowercase().contains(&query));
    found.map(|name| (*name).to_owned()).collect()
}

async fn save(folder: FileRef, notes: String) -> Result<(), FileError> {
    folder.create("notes.txt").await?.write(notes).await
}

async fn recipes_in(folder: FileRef) -> Result<Files, FileError> {
    folder.metadata().await?;
    Ok(folder.children())
}

impl Component for Cookbook {
    type Command = LookupCommand;

    fn view(&self) -> Element<LookupCommand> {
        let field =
            text_field(&self.query, LookupCommand::SetQuery).accessible_name(t!("lookup-field"));
        // ANCHOR: network
        let offline = !system::network().online() || self.offline;
        let banner = offline.then(|| text(t!("lookup-offline")));
        // ANCHOR_END: network
        col![
            field,
            col(self.found.iter().map(|name| text(Text::data(name)).key(name.clone()))),
            col(self.arrived.iter().map(|name| text(Text::data(name)).key(name.clone()))),
            banner,
            self.problem.clone().map(|error| info_bar(InfoKind::Error, error.reason())),
            self.unanswered.then(|| info_bar(InfoKind::Error, t!("lookup-unanswered"))),
            row![button(LookupCommand::Save), button(LookupCommand::Dish)],
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: LookupCommand, cx: &mut Cx<Self>) {
        match command {
            LookupCommand::SetQuery(query) => self.search_for(query, cx),
            LookupCommand::Found(found) => self.found = found,
            LookupCommand::Save => self.save_notes(cx),
            LookupCommand::Saved(result) => self.problem = result.err(),
            LookupCommand::Dish => self.ask_the_server(cx),
            LookupCommand::DishCame(dish) => {
                self.unanswered = dish.is_none();
                self.found = dish.into_iter().collect();
            }
            LookupCommand::Arrived(Ok(file)) => self.arrived.push(file.name()),
            LookupCommand::Arrived(Err(error)) => self.problem = Some(error),
            LookupCommand::Connection(connection) => {
                self.offline = connection == Connection::Offline;
            }
            LookupCommand::Refresh(_) => self.refreshed += 1,
        }
    }

    fn subscriptions(&self) -> Subscriptions<LookupCommand> {
        // ANCHOR: stream
        let shared = self.shared.clone().map(|folder| {
            subscription::stream("shared", move || recipes_in(folder.clone()))
                .reconnect(Backoff::standard(), LookupCommand::Connection)
                .map(LookupCommand::Arrived)
        });
        // ANCHOR_END: stream
        // ANCHOR: background
        let hourly = every(Duration::from_hours(1), LookupCommand::Refresh)
            .tolerance(Duration::from_mins(5))
            .in_background();
        // ANCHOR_END: background
        subscriptions![shared, hourly]
    }

    // ANCHOR: trim
    fn trim(&mut self, level: TrimLevel) {
        if level >= TrimLevel::Low {
            self.previews.clear();
        }
    }
    // ANCHOR_END: trim
}

impl Cookbook {
    // ANCHOR: search
    fn search_for(&mut self, query: String, cx: &mut Cx<Self>) {
        self.query = query.clone();
        cx.spawn(search(query), LookupCommand::Found).replacing("search");
    }
    // ANCHOR_END: search

    // ANCHOR: save
    fn save_notes(&self, cx: &mut Cx<Self>) {
        let Some(folder) = self.shared.clone() else { return };
        let notes = self.notes.clone();
        cx.spawn(save(folder, notes), LookupCommand::Saved).latest("notes");
    }
    // ANCHOR_END: save

    // ANCHOR: server
    fn ask_the_server(&self, cx: &mut Cx<Self>) {
        let Some(server) = self.server else { return };
        cx.spawn_blocking(move || dish_of_the_day(server).ok(), LookupCommand::DishCame);
    }
}

fn dish_of_the_day(server: SocketAddr) -> io::Result<String> {
    let mut server = TcpStream::connect_timeout(&server, Duration::from_secs(10))?;
    server.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut dish = String::new();
    server.read_to_string(&mut dish)?;
    Ok(dish)
}
// ANCHOR_END: server

fn soups() -> Cookbook {
    let found = ["Barley soup", "Leek soup"].map(String::from).to_vec();
    Cookbook { query: "soup".to_owned(), found, ..Cookbook::default() }
}

#[dukui::preview]
fn search_picture() -> App {
    shown(soups, 320.0, 200.0)
}

#[test]
fn only_the_last_search_counts() {
    let mut app = TestApp::showing(Cookbook::default());
    app.click(Role::TextField, "Search recipes");
    app.type_text("soup");
    app.settle();
    app.expect(Role::Label, "Leek soup");
    app.expect_none(Role::Label, "Plum cake");
}

#[test]
fn the_screen_says_when_there_is_no_network() {
    let mut app = TestApp::showing(Cookbook::default());
    app.set_network(dukui::testing::TestNetwork::offline());
    app.expect(Role::Label, "You are offline");
}

#[test]
fn a_recipe_that_arrives_is_listed_and_notes_are_saved() {
    let folder = TestApp::showing(Cookbook::default()).test_folder();
    let recipe = file_ref(folder.file("dumplings.txt", "Flour, water.").path());
    let shared = file_ref(folder.path());
    let cookbook = Cookbook { shared: Some(shared), notes: "Salt".into(), ..Cookbook::default() };
    let mut app = TestApp::showing(cookbook);
    app.stream("shared").send(Ok::<FileRef, FileError>(recipe));
    app.expect(Role::Label, "dumplings.txt");
    app.click(Role::Button, "Save notes");
    app.settle();
    assert_eq!(std::fs::read(folder.path().join("notes.txt")).unwrap(), b"Salt");
}

#[test]
fn the_server_of_the_kitchen_says_the_dish_of_the_day() {
    let kitchen = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = kitchen.local_addr().unwrap();
    let cook = thread::spawn(move || {
        let (mut caller, _) = kitchen.accept().unwrap();
        caller.write_all(b"Plum cake").unwrap();
    });
    let mut app = TestApp::showing(Cookbook { server: Some(server), ..Cookbook::default() });
    app.click(Role::Button, "Dish of the day");
    app.settle();
    cook.join().unwrap();
    app.expect(Role::Label, "Plum cake");
    app.click(Role::Button, "Dish of the day");
    app.settle();
    app.expect(Role::Alert, "The kitchen does not answer.");
}
