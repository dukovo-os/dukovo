// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `cx.show_in_folder` and of the links that the window server takes
//! not, with a stand-in for docd. What docd shows
//! for an app in a sandbox, and what it does not, its own tests hold
//! (`docd/src/service/tests/apps.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use file_work::apps::Ask;

use super::TestApp;
use crate::access::Role;
use crate::file::service::Service;
use crate::file::service::stand_in::StandIn;
use crate::{
    App, Attributes, Commands, Component, Cx, Element, FileRef, IntoElement, Origin, Text, Url,
    button,
};

struct Album {
    picture: FileRef,
}

#[derive(Clone, Debug, PartialEq)]
struct Show;

impl Commands for Show {
    fn id(&self) -> &'static str {
        "album.show"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().uses(&["link.open"])
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data("Show in folder"))
    }
}

impl Component for Album {
    type Command = Show;

    fn view(&self) -> Element<Show> {
        button(Show).into_element()
    }

    fn run(&mut self, _: Show, cx: &mut Cx<Album>) {
        cx.show_in_folder(&self.picture);
    }
}

fn album(picture: PathBuf, by: Option<Arc<Service>>) -> TestApp {
    let make = move || Album { picture: FileRef::at(&picture) };
    let mut app = TestApp::new(App::new("org.example.album").window(make));
    app.start();
    app.engine_mut().host.runtime_mut().hand_over_by(by);
    app
}

#[test]
fn docd_is_asked_to_show_the_file_by_the_path_the_app_has() {
    let docd = StandIn::new(true);
    let theirs = docd.file("lake.jpg", b"a lake");
    let picture = docd.serves(&theirs);
    let mut app = album(picture.clone(), Some(docd.service.clone()));
    app.click(Role::Button, "Show in folder");
    app.settle();
    let file = picture.to_str().unwrap().to_owned();
    assert_eq!(docd.asked(), [Ask::Show { file, press: Some("press-1".into()) }]);
    assert_eq!(app.shown_in_folders(), [FileRef::at(&picture)]);
    app.expect_none(Role::Button, "Dismiss");
}

#[test]
fn a_file_that_is_not_shown_says_why() {
    let docd = StandIn::new(true);
    let of_the_app = docd.file("cache.png", b"its own");
    let mut app = album(of_the_app, Some(docd.service.clone()));
    app.click(Role::Button, "Show in folder");
    app.settle();
    app.find_containing(Role::Status, "“cache.png” cannot be shown in its folder. You are not");
    drop(app);
    let gone = Service::at("/none".into(), "/none".into(), false);
    let mut app = album("/home/robin/lake.jpg".into(), Some(gone));
    app.click(Role::Button, "Show in folder");
    app.settle();
    app.find_containing(Role::Status, "“lake.jpg” cannot be shown in its folder.");
}

#[test]
fn only_the_person_has_a_file_shown() {
    let docd = StandIn::new(true);
    let picture = docd.serves(&docd.file("lake.jpg", b"a lake"));
    let mut app = album(picture.clone(), Some(docd.service.clone()));
    for by in [Origin::client("Terminal"), Origin::App] {
        app.send_as(Show, by);
        app.settle();
        assert_eq!((app.shown_in_folders(), docd.asked()), (vec![], vec![]));
    }
    app.send_as(Show, Origin::Person);
    assert_eq!(app.shown_in_folders(), [FileRef::at(&picture)]);
}

#[test]
fn a_note_of_a_file_names_no_other_kind_than_it_has() {
    let docd = StandIn::new(true);
    let of_the_app = docd.file("photo\u{202e}gpj.exe", b"no picture");
    let mut app = album(of_the_app, Some(docd.service.clone()));
    app.click(Role::Button, "Show in folder");
    app.settle();
    app.find_containing(Role::Status, "“photo\u{25a1}gpj.exe” cannot be shown");
}

/// An app whose button opens an address.
struct Writes(&'static str);

impl Component for Writes {
    type Command = Show;

    fn view(&self) -> Element<Show> {
        button(Show).into_element()
    }

    fn run(&mut self, _: Show, cx: &mut Cx<Writes>) {
        cx.open_url(&self.0.parse::<Url>().expect("an address"));
    }
}

#[test]
fn a_link_that_the_window_server_takes_not_is_docds_to_open() {
    for (link, told) in [("mailto:ana@example.org", false), ("https://example.org/", true)] {
        let docd = StandIn::new(true);
        let make = move || Writes(link);
        let mut app = TestApp::new(App::new("org.example.writes").window(make));
        app.start();
        app.engine_mut().host.runtime_mut().hand_over_by(Some(docd.service.clone()));
        app.engine_mut().host.platform_mut().open_no_links();
        app.click(Role::Button, "Show in folder");
        app.settle();
        let press = Some("press-1".to_owned());
        assert_eq!(docd.asked(), [Ask::Link { link: link.to_owned(), press, client: None }]);
        if told {
            app.find_containing(Role::Status, "No app on this computer opens links to");
        } else {
            app.expect_none(Role::Button, "Dismiss");
        }
    }
}

#[test]
fn a_press_goes_along_with_what_the_person_opens_and_with_nothing_else() {
    let docd = StandIn::new(true);
    let make = || Writes("mailto:ana@example.org");
    let mut app = TestApp::new(App::new("org.example.writes").window(make));
    app.start();
    app.engine_mut().host.runtime_mut().hand_over_by(Some(docd.service.clone()));
    app.engine_mut().host.platform_mut().open_no_links();
    for (by, pressed) in [(Origin::App, None), (Origin::Person, Some("press-1".to_owned()))] {
        app.send_as(Show, by.clone());
        app.settle();
        let link = "mailto:ana@example.org".to_owned();
        let asked = docd.asked().last().cloned();
        assert_eq!(asked, Some(Ask::Link { link, press: pressed, client: None }), "{by:?}");
    }
}
