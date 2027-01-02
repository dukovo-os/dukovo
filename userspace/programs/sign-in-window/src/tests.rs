// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window, played against a docd that has one app waiting, with sites
//! that are not on any network.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, TestWeb};
use file_kit::work::Docd;
use file_work::apps::{Answer, Manage, Refused};
use file_work::ask::{self, Ask};
use file_work::sign_in::{SignIn, Signing};
use file_work::testing::Played;

use crate::window::of_number;
use crate::{Common, number};

const NUMBER: u64 = 4;
const HOME: &str = "https://accounts.example.org/authorize?client=7";

/// A home folder that goes with the test, with one app in it.
struct Home(PathBuf);

impl Home {
    fn new() -> Home {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("sign-in-window-{}-{number}", std::process::id());
        let home = Home(std::env::temp_dir().join(name));
        let app = home.0.join("applications/recipes");
        fs::create_dir_all(&app).unwrap();
        let manifest =
            manifest::bundle::template("org.example.recipes", "Recipes", "Example", "MIT");
        fs::write(app.join("manifest.json"), manifest).unwrap();
        home
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sites() -> TestWeb {
    TestWeb::with([
        (
            HOME,
            "<title>Accounts</title><h1>Sign in</h1>
             <a href='https://id.example.net/'>Use my school</a>
             <a href='http://plain.example.net/'>An old page</a>
             <a href='org.example.recipes:/back?code=7'>Go on</a>",
        ),
        ("https://id.example.net/", "<title>School</title><h1>Your school</h1>"),
    ])
}

fn asked() -> Signing {
    let sign_in = SignIn {
        address: HOME.into(),
        callback: "org.example.recipes:/back".into(),
        private: false,
        window: "w".into(),
    };
    Signing { sign_in, app: Some("org.example.recipes".into()) }
}

/// The window, and the docd behind it, which answers that the person came
/// back as `takes` says.
fn sign_in(home: &Home, takes: Answer) -> (TestApp, Played) {
    let docd = Played::new(&home.0, move |ask| match ask {
        Ask::Manage(Manage::Signing { sign_in: NUMBER }) => {
            vec![ask::Answer::App(Answer::Signing(Box::new(asked())))]
        }
        Ask::Manage(Manage::SignedIn { .. }) => vec![ask::Answer::App(takes.clone())],
        _ => Vec::new(),
    });
    let common = Common::new(Docd::new(&docd.socket), home.0.to_str().unwrap().into());
    let app = App::new("org.dukovo.sign-in.test")
        .model_with(move || common)
        .window(|| of_number(NUMBER).expect("docd has no such sign-in"));
    let mut app = TestApp::new(app);
    app.set_web(sites());
    app.settle();
    // What was pressed in the app's window as this one came does nothing.
    app.advance(Duration::from_millis(500));
    (app, docd)
}

fn until(app: &mut TestApp, mut done: impl FnMut(&mut TestApp) -> bool) {
    let begun = Instant::now();
    while !done(app) {
        assert!(begun.elapsed() < Duration::from_secs(10), "it does not come to pass");
        std::thread::sleep(Duration::from_millis(5));
        app.settle();
    }
}

#[test]
fn it_says_who_asks_and_whose_page_it_is_wherever_that_leads() {
    let home = Home::new();
    let (mut app, _docd) = sign_in(&home, Answer::Ok);
    app.find_containing(Role::Label, "Recipes wants you to sign in at");
    app.find_containing(Role::Heading, "accounts.example.org");
    app.check_accessibility();
    app.click(Role::Link, "Use my school");
    app.settle();
    app.expect(Role::Heading, "Your school");
    app.find_containing(Role::Heading, "id.example.net");
    app.click(Role::Button, "Copy the address");
    app.click(Role::Button, "Back");
    app.settle();
    app.expect(Role::Heading, "Sign in");
}

#[test]
fn the_app_is_told_the_address_that_leads_back_to_it() {
    let home = Home::new();
    let (mut app, docd) = sign_in(&home, Answer::Ok);
    app.click(Role::Link, "Go on");
    until(&mut app, |app| app.windows() == 0);
    let back = std::iter::from_fn(|| Some(docd.asked()));
    let mut told = back.filter_map(|ask| match ask {
        Ask::Manage(Manage::SignedIn { sign_in, address }) => Some((sign_in, address)),
        _ => None,
    });
    assert_eq!(told.next(), Some((NUMBER, "org.example.recipes:/back?code=7".to_owned())));
}

#[test]
fn cancel_closes_it_and_tells_no_address() {
    let home = Home::new();
    let (mut app, docd) = sign_in(&home, Answer::Ok);
    app.click(Role::Button, "Cancel");
    until(&mut app, |app| app.windows() == 0);
    let mut asked = std::iter::from_fn(|| docd.asked_yet());
    assert!(!asked.any(|ask| matches!(ask, Ask::Manage(Manage::SignedIn { .. }))));
}

#[test]
fn an_app_that_is_not_told_and_a_page_that_is_not_opened_are_said() {
    let home = Home::new();
    let (mut app, _docd) = sign_in(&home, Answer::Refused(Refused::NotYours));
    app.click(Role::Link, "An old page");
    app.settle();
    app.find_containing(Role::Status, "http://plain.example.net/");
    app.click(Role::Link, "Go on");
    let lost = "You signed in, but Recipes could not be told. Close this window and try again.";
    until(&mut app, |app| app.has(Role::Status, lost));
}

#[test]
fn a_link_of_the_systems_names_the_sign_in() {
    let named = |link: &str| number(&link.parse().unwrap());
    assert_eq!(named("dukovo://sign-in/12"), Some(12));
    for other in
        ["dukovo://sign-in/", "dukovo://sign-in/x", "dukovo://chooser/12", "https://sign-in/12"]
    {
        assert_eq!(named(other), None, "{other}");
    }
}
