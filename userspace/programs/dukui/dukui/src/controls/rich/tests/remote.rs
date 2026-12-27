// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures that are on the web: none is asked for before the person says so.

use super::RichText;
use crate::access::Role;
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
    ![Our dog](HTTP://a.example/dog.png)";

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
fn the_button_of_pictures_on_the_web_answers_for_the_text_it_is_in() {
    let mut app = mail(RemotePictures::Ask);
    // The house and the dog have one: the map is not on the web.
    let _ = app.find_nth(Role::Button, BUTTON, 1);
    app.check_accessibility();
    // The link of the first picture, and then the button that is on it.
    app.press("Tab");
    app.press("Tab");
    app.press("Enter");
    assert_eq!(app.opened_links().len(), 0);
    assert!(!app.has(Role::Button, BUTTON));
    let said = app.announcements().pop().expect("an answer").text;
    assert_eq!(said, "Pictures from the web can't be shown yet.");

    app.run(Show::Next);
    assert!(app.has(Role::Button, BUTTON), "it asks again for another text");
    app.click(Role::Button, BUTTON);
    assert_eq!(app.opened_links().len(), 0);
    assert!(!app.has(Role::Button, BUTTON));
}
