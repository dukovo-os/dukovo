// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures that are on the web: none is asked for before the person says so.

use super::RichText;
use crate::access::{Action, Role};
use crate::controls::rich::RemotePictures;
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement};

/// A mail that somebody else wrote.
struct Mail {
    text: RichText,
    remote: RemotePictures,
}

#[derive(Clone, Debug, PartialEq)]
enum Show {
    Next,
}

impl Commands for Show {
    fn id(&self) -> &'static str {
        "show.next"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl Component for Mail {
    type Command = Show;

    fn view(&self) -> Element<Show> {
        super::rich_text(&self.text).remote_pictures(self.remote).into_element()
    }

    fn run(&mut self, _: Show, _cx: &mut Cx<Mail>) {
        self.text = RichText::from_markdown("Another\n\n![Stamp](https://b.example/stamp.png)");
    }
}

const LETTER: &str = "Dear all,\n\n\
    [![Our house](https://a.example/house.png)](https://a.example/)\n\n\
    ![Map](map.png)\n\n\
    ![Our dog](HTTPS://a.example/dog.png)\n\n\
    ![Our cat](http://a.example/cat.png)";

/// A GIF of a few red pixels.
fn red() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = gif::Encoder::new(&mut bytes, 40, 20, &[255, 0, 0, 0, 0, 0]).unwrap();
    let frame = gif::Frame { width: 40, height: 20, buffer: vec![0; 800].into(), ..<_>::default() };
    encoder.write_frame(&frame).unwrap();
    drop(encoder);
    bytes
}

fn mail(remote: RemotePictures) -> TestApp {
    TestApp::showing(Mail { text: RichText::from_markdown(LETTER), remote })
}

const BUTTON: &str = "Load Pictures from the Web";

#[test]
fn a_picture_on_the_web_is_told_of_and_never_offered_unless_the_app_says_so() {
    let mut app = mail(RemotePictures::default());
    let _ = app.find(Role::Image, "Our house");
    assert!(!app.has(Role::Button, BUTTON));
}

#[test]
fn a_text_can_say_that_its_pictures_on_the_web_are_not_loaded() {
    let mut app = mail(RemotePictures::Explain);
    let why = "This picture is on the web, so it isn't loaded here.";
    for (name, is_on_web) in [("Our house", true), ("Map", false), ("Our cat", true)] {
        let said = app.find(Role::Image, name).description();
        assert_eq!(said, if is_on_web { why } else { "" }, "{name}");
    }
    app.check_accessibility();
    assert!(!app.has(Role::Button, BUTTON));
    assert_eq!(app.take_asked_web_pictures(), Vec::<String>::new());
    app.run(Show::Next);
    assert_eq!(app.find(Role::Image, "Stamp").description(), why);
}

#[test]
fn the_button_of_pictures_on_the_web_answers_for_the_text_it_is_in() {
    let mut app = mail(RemotePictures::Ask);
    // The house and the dog have one: the map is not on the web, and the cat
    // never loads.
    let _ = app.find_nth(Role::Button, BUTTON, 1);
    app.check_accessibility();
    assert_eq!(app.take_asked_web_pictures(), Vec::<String>::new());
    // The link of the first picture, and then the button that is on it.
    app.press("Tab");
    app.press("Tab");
    app.press("Enter");
    assert_eq!(app.opened_links().len(), 0);
    let said = app.announcements().pop().expect("an answer").text;
    assert_eq!(said, "Loading pictures");
    let mut asked = app.take_asked_web_pictures();
    asked.sort();
    assert_eq!(asked, ["HTTPS://a.example/dog.png", "https://a.example/house.png"]);
    assert!(!app.has(Role::Button, BUTTON));

    app.run(Show::Next);
    assert!(app.has(Role::Button, BUTTON), "it asks again for another text");
    app.click(Role::Button, BUTTON);
    assert_eq!(app.opened_links().len(), 0);
    assert!(!app.has(Role::Button, BUTTON));
}

const AGAIN: &str = "It didn't load. Try Again";

#[test]
fn pictures_on_the_web_show_once_the_person_asked_and_those_that_failed_are_tried_again() {
    let mut app = mail(RemotePictures::Ask);
    app.set_web_picture("https://a.example/house.png", red());
    app.settle();
    // Each picture has a button, and either loads them all.
    app.find_nth(Role::Button, BUTTON, 1).perform(Action::Default);
    app.settle();
    // The house shows. The dog did not come, and the cat's address is not
    // secure.
    let _ = app.find(Role::Image, "Our house");
    assert!(!app.has(Role::Button, BUTTON));
    let _ = app.find(Role::Button, AGAIN);
    app.set_web_picture("http://a.example/cat.png", red());
    app.click(Role::Button, AGAIN);
    app.settle();
    let _ = app.find(Role::Button, AGAIN);
    app.set_web_picture("HTTPS://a.example/dog.png", red());
    app.settle();
    assert!(!app.has(Role::Button, AGAIN));
    let asked = app.take_asked_web_pictures();
    assert!(!asked.iter().any(|address| address.contains("cat")), "{asked:?}");
    app.check_accessibility();
}

#[test]
fn a_text_of_thousands_of_pictures_loads_a_hundred() {
    let one = |n| format!("![{n}](https://a.example/{n}.png)\n\n");
    let text = RichText::from_markdown(&(0..3000).map(one).collect::<String>());
    assert_eq!(super::super::remote::loadable(&text).count(), 100);
    let plain = "![a](http://a.example/a.png)\n\n![b](//a.example/b.png)\n\n![c](c.png)";
    assert_eq!(super::super::remote::loadable(&RichText::from_markdown(plain)).count(), 0);
}
