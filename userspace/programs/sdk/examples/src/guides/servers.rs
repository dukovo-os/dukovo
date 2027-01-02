// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The handbook's page on apps and servers, by recipes that a person keeps
//! on a server and signs in to.

use std::path::Path;
use std::time::Duration;

use dukui::access::Role;
use dukui::format::relative;
use dukui::prelude::*;
use dukui::serde::Deserialize;
use dukui::testing::TestApp;
use web_client::recorded::{Exchange, Recorded, Recorder};
use web_client::{
    Client, CodeSignIn, CodeToEnter, Freshness, Limits, Problem, SignInProblem, SignedIn, Store,
    Tokens,
};

// ANCHOR: client
/// The app's client. Make one: its copies share its connections. `cache` is
/// `app::cache_folder()`.
fn client(cache: &Path) -> Client {
    let kept = Store::new(cache.join("server"), 50_000_000);
    Client::builder("Club/1.0").store(kept).build()
}
// ANCHOR_END: client

// ANCHOR: limits
/// A client for a server of the person's own, which takes its time, and in
/// whose network there is no certificate.
fn patient(host: &str) -> Client {
    let limits = Limits { quiet: Duration::from_secs(60), ..Limits::default() };
    Client::builder("Club/1.0").limits(limits).in_the_clear_to(host).build()
}
// ANCHOR_END: limits

fn url(path: &str) -> Url {
    Url::parse(&format!("https://recipes.example.org/{path}")).unwrap()
}

// ANCHOR: fetch
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(crate = "dukui::serde")]
struct Recipe {
    name: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Recipes {
    list: Vec<Recipe>,
    /// When the server last said so, if it cannot be asked now.
    as_of: Option<DateTime>,
}

async fn recipes(client: Client, signed_in: SignedIn) -> Result<Recipes, Text> {
    let token = signed_in.token().await.map_err(|problem| problem.reason())?;
    let answer = client.get(&url("mine")).bearer(&token).account("ada").send().await;
    let answer = answer.map_err(|problem| problem.reason())?;
    let as_of = match answer.freshness() {
        Freshness::Kept { checked, .. } => Some((*checked).into()),
        _ => None,
    };
    let list = answer.json().map_err(|problem| problem.reason())?;
    Ok(Recipes { list, as_of })
}
// ANCHOR_END: fetch

// ANCHOR: pages
/// The names of the newest recipes, a thousand at most.
async fn names(client: Client) -> Result<Vec<String>, Problem> {
    let mut pages = client.get(&url("all")).pages(10);
    let mut names = Vec::new();
    while let Some(page) = pages.next().await? {
        names.extend(page.json::<Vec<Recipe>>()?.into_iter().map(|recipe| recipe.name));
    }
    Ok(names)
}
// ANCHOR_END: pages

// ANCHOR: sign_in
/// Where the server signs people in, and what this app may then do.
fn server() -> CodeSignIn {
    CodeSignIn::new("club-app", &url("device"), &url("token")).rights(&["recipes:read"])
}
// ANCHOR_END: sign_in

/// Writes the tokens to the person's keyring, as the guide to data has it.
fn keep(_tokens: &Tokens) {}

struct Window {
    client: Client,
    code: Option<Part<SignInCode>>,
    signed_in: Option<SignedIn>,
    fetched: Option<Recipes>,
    problem: Option<Text>,
}

#[derive(Commands)]
#[commands(prefix = "club")]
enum ClubCommand {
    /// Signs in to the server.
    #[command(uses("network.outbound"))]
    SignIn,
    #[command(internal, uses("network.outbound"))]
    CodeCame(Result<CodeToEnter, SignInProblem>),
    #[command(internal)]
    SignedIn(Result<Tokens, SignInProblem>),
    #[command(internal)]
    StopSignIn,
    /// Gets the person's recipes.
    #[command(uses("network.outbound"))]
    Fetch,
    #[command(internal)]
    Came(Result<Recipes, Text>),
}

impl Component for Window {
    type Command = ClubCommand;

    fn view(&self) -> Element<ClubCommand> {
        let fetched = self.fetched.as_ref();
        let as_of = fetched.and_then(|fetched| fetched.as_of).map(|at| relative(at, system::now()));
        let recipes = fetched.map_or_default(|fetched| fetched.list.as_slice());
        let content = col![
            as_of.map(|ago| text(t!("club-as-of", ago = ago)).caption()),
            self.problem.clone().map(text),
            col(recipes
                .iter()
                .map(|recipe| text(Text::data(&recipe.name)).key(recipe.name.clone()))),
            row![button(ClubCommand::SignIn), button(ClubCommand::Fetch)],
        ];
        // ANCHOR: sheet
        let code = part!(self.code);
        content.dialog(code.map(|code| code_sheet(code).on_cancel(ClubCommand::StopSignIn)))
        // ANCHOR_END: sheet
    }

    fn run(&mut self, command: ClubCommand, cx: &mut Cx<Self>) {
        let client = self.client.clone();
        match command {
            // ANCHOR: run
            ClubCommand::SignIn => {
                cx.spawn(async move { server().start(&client).await }, ClubCommand::CodeCame);
            }
            ClubCommand::CodeCame(Ok(code)) => {
                self.code = Some(Part::new(SignInCode::from(&code)));
                let waiting = async move { server().wait(&client, &code).await };
                cx.spawn(waiting, ClubCommand::SignedIn).replacing("sign-in");
            }
            ClubCommand::SignedIn(Ok(tokens)) => {
                keep(&tokens);
                self.code = None;
                self.signed_in = Some(SignedIn::new(server(), &client, tokens, keep));
            }
            ClubCommand::StopSignIn => {
                cx.cancel("sign-in");
                self.code = None;
            }
            ClubCommand::CodeCame(Err(problem)) | ClubCommand::SignedIn(Err(problem)) => {
                self.code = None;
                self.problem = Some(problem.reason());
            }
            // ANCHOR_END: run
            ClubCommand::Fetch => {
                let signed_in = self.signed_in.clone().expect("a button that is not pressed");
                cx.spawn(recipes(client, signed_in), ClubCommand::Came).latest("recipes");
            }
            ClubCommand::Came(Ok(recipes)) => self.fetched = Some(recipes),
            ClubCommand::Came(Err(reason)) => self.problem = Some(reason),
        }
    }

    fn command_state(&self, command: &ClubCommand) -> CommandState {
        match command {
            ClubCommand::Fetch if self.signed_in.is_none() => {
                CommandState::unavailable(t!("club-sign-in"))
            }
            _ => CommandState::available(),
        }
    }
}

fn showing(client: Client) -> TestApp {
    let (code, signed_in, fetched, problem) = (None, None, None, None);
    TestApp::showing(Window { client, code, signed_in, fetched, problem })
}

/// A server that gives a code and is asked twice whether it was entered.
fn signs_in() -> Recorded {
    let token = || Exchange::post("https://recipes.example.org/token");
    Recorded::new()
        .answer(Exchange::post("https://recipes.example.org/device").json(
            r#"{ "device_code": "d", "user_code": "WDJB-MJHT", "expires_in": 900,
                 "verification_uri": "https://recipes.example.org/enter" }"#,
        ))
        .answer(token().json(r#"{ "error": "authorization_pending" }"#))
        .answer(token().json(r#"{ "access_token": "t", "token_type": "bearer" }"#))
}

// ANCHOR: test
#[test]
fn recipes_are_there_without_a_network_once_they_were_fetched() {
    let mine = || Exchange::get("https://recipes.example.org/mine");
    let server = signs_in()
        .answer(mine().header("etag", "\"1\"").json(r#"[{ "name": "Barley soup" }]"#))
        .answer(mine().without_network());
    let folder = std::env::temp_dir().join(format!("club-{}", std::process::id()));
    let builder = Client::builder("Club/1.0").store(Store::new(&folder, 1_000_000));
    let mut app = showing(server.client(builder));
    app.click(Role::Button, "Sign In…");
    app.settle();
    app.click(Role::Button, "Get the Recipes");
    app.settle();
    app.expect(Role::Label, "Barley soup");
    app.click(Role::Button, "Get the Recipes");
    app.settle();
    app.find_containing(Role::Label, "The server was last reached");
    app.expect(Role::Label, "Barley soup");
    std::fs::remove_dir_all(folder).unwrap();
}
// ANCHOR_END: test

// ANCHOR: record
/// Records what the test above plays. Run it by hand, with a token in the
/// environment: `cargo test -- --ignored record_the_recipes`.
#[tokio::test]
#[ignore = "it asks the real server"]
async fn record_the_recipes() {
    let token = Secret::new(std::env::var("CLUB_TOKEN").unwrap());
    let recorder = Recorder::new().hide("ada");
    let client = recorder.client(Client::builder("Club/1.0"));
    client.get(&url("mine")).bearer(&token).send().await.unwrap();
    recorder.save("tests/recorded/club.toml").unwrap();
}
// ANCHOR_END: record

#[test]
fn pages_are_read_one_after_the_other() {
    let page = |number: u32, next: &str| {
        let all = Exchange::get(&format!("https://recipes.example.org/all{next}"));
        all.json(&format!(r#"[{{ "name": "Recipe {number}" }}]"#))
    };
    let server = Recorded::new()
        .answer(page(1, "").header("link", "<?page=2>; rel=next"))
        .answer(page(2, "?page=2"));
    let client = server.client(Client::builder("Club/1.0"));
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert_eq!(runtime.block_on(names(client)).unwrap(), ["Recipe 1", "Recipe 2"]);
}

#[test]
fn a_client_is_made_with_what_the_page_says() {
    drop((client(&std::env::temp_dir()), patient("nas.home")));
}
