// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the text to read, and of its look.

mod changing;
mod choosing;
mod golden;
mod in_view;
mod links;
mod paper;
mod remote;
mod room;
mod scrolling;
mod ticking;
mod together;
mod ways;
mod wide;

use std::cell::RefCell;

use super::super::tests::{Cmd, E};
use super::rich_text;
use crate::access::Role;
use crate::rich::{Find, Link, RichText};
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Text};

/// The view of what `markdown` says.
fn page(markdown: &str) -> E {
    rich_text::<Cmd>(&RichText::from_markdown(markdown)).into_element()
}

#[derive(Clone, Debug, PartialEq)]
enum Help {
    /// The page at this address opens in the window.
    Open(String),
    /// The person reads under the heading of this name.
    Read(String),
    /// The person picks the heading of this name.
    Pick(String),
    /// The person looks for these words.
    Look(String),
    Next,
    /// The text says this from now on.
    Say(String),
    /// The person picks the heading of this name in a list of them.
    Go(String),
}

impl Commands for Help {
    fn id(&self) -> &'static str {
        match self {
            Help::Open(_) => "help.open",
            Help::Read(_) => "help.read",
            Help::Pick(_) => "help.pick",
            Help::Look(_) => "help.look",
            Help::Next => "help.next",
            Help::Say(_) => "help.say",
            Help::Go(_) => "help.go",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

thread_local! {
    /// The commands of links and of where the person reads, in order.
    static RAN: RefCell<Vec<Help>> = const { RefCell::new(Vec::new()) };
}

/// The commands that the text sent since this was last called.
fn ran() -> Vec<Help> {
    RAN.take()
}

/// A page of Help, which opens its own addresses itself.
struct Page {
    text: RichText,
    picked: Option<String>,
    find: Find,
    /// What the person looks for.
    words: String,
}

impl Component for Page {
    type Command = Help;

    fn view(&self) -> Element<Help> {
        let own = |link: &Link| {
            let page = link.as_str().strip_prefix("help:")?;
            Some(Help::Open(page.to_owned()))
        };
        rich_text(&self.text)
            .on_link(own)
            .on_place(|heading| Help::Read(heading.anchor().to_owned()))
            .find(&self.find)
            .scroll_to(self.picked.as_deref())
            .accessible_name(Text::verbatim("Help"))
            .id("text")
            .into_element()
    }

    fn run(&mut self, command: Help, cx: &mut Cx<Page>) {
        match command {
            Help::Open(_) | Help::Read(_) => RAN.with_borrow_mut(|ran| ran.push(command)),
            Help::Pick(anchor) => self.picked = Some(anchor),
            Help::Look(words) => {
                self.find = Find::new(&self.text, &words);
                self.words = words;
            }
            Help::Next => self.find.go_on(),
            Help::Say(markdown) => {
                self.text = RichText::from_markdown(&markdown);
                let mut find = Find::new(&self.text, &self.words);
                find.stay_at(&self.find);
                self.find = find;
            }
            Help::Go(anchor) => {
                let headings = self.text.outline();
                let picked = headings.iter().find(|heading| heading.anchor() == anchor);
                cx.reveal("text", picked.expect("a heading of the text").block());
            }
        }
    }
}

/// An app that shows what `markdown` says.
fn app(markdown: &str) -> TestApp {
    TestApp::showing(Page {
        text: RichText::from_markdown(markdown),
        picked: None,
        find: Find::default(),
        words: String::new(),
    })
}

/// The reader's node of the control of `role` named `name`.
fn node(app: &mut TestApp, role: Role, name: &str) -> reading::tree::Node {
    let id = app.find(role, name).id();
    app.tree().node(id).expect("it is in the reader's tree").clone()
}

/// The lines that the reader finds in the text, with those of the blocks in
/// other blocks, in order.
fn lines(app: &mut TestApp) -> Vec<String> {
    let id = app.find(Role::Document, "Help").id();
    let tree = app.tree();
    let mut lines = Vec::new();
    let mut left = vec![id];
    while let Some(id) = left.pop() {
        let node = tree.node(id).expect("a node of the tree");
        lines.extend(node.lines.iter().cloned());
        left.extend(node.children.iter().rev());
    }
    lines
}
