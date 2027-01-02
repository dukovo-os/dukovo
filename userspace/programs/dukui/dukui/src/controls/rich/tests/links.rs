// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the room a link has, of what it says of where it leads, and of
//! what a text shows that does not scroll itself.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::choosing::{opened, place, press_at};
use super::in_view::long;
use super::{app, node};
use crate::access::Role;
use crate::rich::{Find, RichText};
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Pictures, Text, col, text};

#[test]
fn a_link_that_stands_alone_has_room_for_a_finger_and_one_in_a_sentence_its_line() {
    let mut app = app("- [hut](help:hut)\n\nSee [ink](help:ink) first.");
    app.check_accessibility();
    let [left, top, wide, tall] = place(&mut app, Role::Link, "hut");
    assert!(wide >= 24.0 && tall >= 24.0, "{wide} by {tall}");
    press_at(&mut app, (left + 12.0, top + 1.0));
    assert_eq!(opened(), ["hut"]);
    let [left, top, wide, _] = place(&mut app, Role::Link, "ink");
    press_at(&mut app, (left + wide / 2.0, top - 1.0));
    assert_eq!(opened().len(), 0, "a mouse means the words alone");
    // Much later, so that it is no second press of the mouse's.
    app.advance(Duration::from_secs(2));
    app.tap_at((left + wide / 2.0, top - 1.0));
    assert_eq!(opened(), ["ink"]);
}

#[test]
fn a_link_over_two_lines_is_pressed_on_each_and_not_beside_them() {
    let words = "a road that goes on and on over the hills and far away to the sea";
    let mut app = app(&format!("It says that there is [{words}](help:road), and more."));
    app.resize(300, 400);
    let [left, top, wide, tall] = place(&mut app, Role::Link, words);
    assert!(tall > 40.0, "it takes {tall}");
    press_at(&mut app, (left + 10.0, top + 1.5 * 21.0));
    assert_eq!(opened(), ["road"]);
    app.advance(Duration::from_secs(2));
    // The first line begins with other words, at the left of the link's.
    press_at(&mut app, (left + 10.0, top + 5.0));
    assert_eq!(opened().len(), 0);
    app.advance(Duration::from_secs(2));
    press_at(&mut app, (left + wide - 30.0, top + 5.0));
    assert_eq!(opened(), ["road"]);
}

#[test]
fn a_link_that_leaves_the_app_says_its_address_and_the_app_s_own_says_none() {
    let mut app = app("[the bank](https://evil.example/login) or [ours](help:bank) here");
    let address = "https://evil.example/login";
    app.hover(Role::Link, "the bank");
    app.expect_none(Role::Label, address);
    app.advance(Duration::from_secs(1));
    app.expect(Role::Label, address);
    app.hover(Role::Link, "ours");
    app.advance(Duration::from_secs(1));
    app.expect_none(Role::Label, address);
    app.press("Tab");
    app.advance(Duration::from_secs(1));
    app.expect(Role::Label, address);
}

#[test]
fn a_link_that_leads_nowhere_is_words() {
    let addresses =
        ["file:///etc/passwd", "javascript:alert(1)", "ssh://a.example/", "settings://x", "b.md"];
    for address in addresses {
        let mut app = app(&format!("See [this]({address}) and [that](https://a.example/)."));
        app.expect_none(Role::Link, "this");
        app.press("Tab");
        app.press("Enter");
        assert_eq!(app.opened_links().len(), 1, "{address}");
        assert_eq!(app.opened_links()[0].url().as_str(), "https://a.example/");
    }
}

#[test]
fn a_link_to_mail_and_one_to_a_heading_written_as_numbers_are_followed() {
    let mut app = app("[Ada](mailto:ada@a.example) or [cíl](#c%C3%ADl)\n\n# Cíl");
    app.click(Role::Link, "Ada");
    assert_eq!(app.opened_links()[0].url().as_str(), "mailto:ada@a.example");
    app.click(Role::Link, "cíl");
    assert_eq!(app.opened_links().len(), 1);
}

#[test]
fn the_tip_and_the_reader_tell_the_same_true_address() {
    let address = "https://bank.example@evil.example/a\u{202E}b";
    let mut app = app(&format!("[the bank](<{address}> \"https://bank.example\") here"));
    let told = "https://evil.example/a%E2%80%AEb";
    assert_eq!(node(&mut app, Role::Link, "the bank").description, told);
    app.hover(Role::Link, "the bank");
    app.advance(Duration::from_secs(1));
    app.expect(Role::Label, told);
}

/// A text in a page that scrolls, with more above it.
struct Around(RichText, Find);

impl Component for Around {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        let guide = super::rich_text::<Look>(&self.0).find(&self.1).id("guide");
        crate::prelude::scroll(col![text(Text::verbatim("Above")).title(), guide]).into_element()
    }

    fn run(&mut self, command: Look, cx: &mut Cx<Around>) {
        match command {
            Look::For(words) => self.1 = Find::new(&self.0, &words),
            Look::At(place) => cx.reveal("guide", self.0.outline()[place].block()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Look {
    For(String),
    At(usize),
}

impl Commands for Look {
    fn id(&self) -> &'static str {
        match self {
            Look::For(_) => "look.for",
            Look::At(_) => "look.at",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

#[test]
fn a_text_in_a_page_that_scrolls_has_the_page_show_what_is_asked_for() {
    let text = format!("{}\n\nThe end is [here](https://a.example/).", long(100));
    let mut app = TestApp::showing(Around(RichText::from_markdown(&text), Find::default()));
    let tall = f64::from(app.window(0).size().1);
    let in_view = |app: &mut TestApp, role, name: &str| {
        let [_, top, _, _] = place(app, role, name);
        assert!((0.0..tall).contains(&top), "{name} is at {top}");
        top
    };
    app.run(Look::At(5));
    assert!(in_view(&mut app, Role::Heading, "Part 5") < 40.0, "it is at the top");
    app.run(Look::At(2));
    assert!(in_view(&mut app, Role::Heading, "Part 2") < 40.0);
    app.run(Look::For("paragraph 77".into()));
    app.find_containing(Role::Label, "Paragraph 77");
    app.press("Tab");
    in_view(&mut app, Role::Link, "here");
}

/// A text and the folder of its pictures.
struct Album(RichText, PathBuf);

impl Component for Album {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        super::rich_text(&self.0).pictures(Pictures::in_folder(&self.1)).into_element()
    }

    fn run(&mut self, _: Look, _cx: &mut Cx<Album>) {}
}

#[test]
fn a_picture_that_is_there_shows_in_its_place_and_follows_its_link() {
    let folder = std::env::temp_dir().join(format!("dukui-rich-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder for the picture");
    let square = "<svg xmlns='http://www.w3.org/2000/svg' width='80' height='50'>\
                  <rect width='80' height='50' fill='red'/></svg>";
    std::fs::write(folder.join("red.svg"), square).expect("the picture");
    let text = RichText::from_markdown(
        "Before\n\n[![A red field](red.svg)](https://a.example/)\n\n![Lost](lost.svg)\n\nAfter",
    );
    let mut app = TestApp::showing(Album(text, folder.clone()));
    // It is read on a thread, which the app does not wait for.
    let start = Instant::now();
    loop {
        let [_, top, _, _] = place(&mut app, Role::Image, "A red field");
        let after = place(&mut app, Role::Label, "After")[1];
        if after > top + 50.0 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "from {top} to {after}");
        std::thread::sleep(Duration::from_millis(1));
        app.settle();
    }
    app.check_accessibility();
    app.click(Role::Image, "A red field");
    app.click(Role::Link, "A red field");
    assert_eq!(app.opened_links().len(), 2);
    std::fs::remove_dir_all(&folder).expect("it is the test's own");
}
