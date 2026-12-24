// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The saved links of the guide to components and models.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{ActsOn, Model, ModelCx, Part, part};

// ANCHOR: model
/// The saved links, which every window shares.
#[derive(Default)]
struct Bookmarks {
    links: Vec<String>,
}

#[derive(Commands)]
#[commands(model = Bookmarks, prefix = "bookmark")]
enum BookmarkCommand {
    /// Saves a link.
    Save(String),
    /// Removes the newest link.
    RemoveNewest,
}

impl Model for Bookmarks {
    type Command = BookmarkCommand;

    fn run(&mut self, command: BookmarkCommand, cx: &mut ModelCx<Bookmarks>) {
        match command {
            BookmarkCommand::Save(link) => {
                self.links.push(link);
                cx.undo(BookmarkCommand::RemoveNewest);
            }
            BookmarkCommand::RemoveNewest => {
                if let Some(link) = self.links.pop() {
                    cx.undo(BookmarkCommand::Save(link));
                }
            }
        }
    }

    // ANCHOR: acts_on
    fn acts_on(&self, command: &BookmarkCommand, on: &mut ActsOn) {
        if let (BookmarkCommand::RemoveNewest, Some(link)) = (command, self.links.last()) {
            on.text(t!("bookmark-link"), Text::data(link));
        }
    }
    // ANCHOR_END: acts_on
}
// ANCHOR_END: model

// ANCHOR: window
struct Reader {
    bookmarks: Shared<Bookmarks>,
    address: String,
    total: Part<Total>,
}

#[derive(Commands)]
#[commands(prefix = "reader", uses(BookmarkCommand))]
enum ReaderCommand {
    /// Types a web address.
    #[command(view)]
    SetAddress(String),
    /// Saves the address typed.
    Keep,
}

impl Component for Reader {
    type Command = ReaderCommand;

    fn view(&self) -> Element<ReaderCommand> {
        let field = text_field(&self.address, ReaderCommand::SetAddress)
            .on_submit(ReaderCommand::Keep)
            .id("address");
        col![
            row![field.width(Length::Fill), button(ReaderCommand::Keep)].spacing(Space::Related),
            col(self.bookmarks.get().links.iter().map(|link| text(Text::data(link)))),
            part!(self.total),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: ReaderCommand, cx: &mut Cx<Self>) {
        match command {
            ReaderCommand::SetAddress(address) => self.address = address,
            ReaderCommand::Keep => {
                let link = std::mem::take(&mut self.address);
                cx.send(&self.bookmarks, BookmarkCommand::Save(link));
                cx.focus("address");
                cx.announce(t!("reader-kept"));
            }
        }
    }
}
// ANCHOR_END: window

// ANCHOR: part
/// A line that counts the links, with its own state and commands.
struct Total {
    bookmarks: Shared<Bookmarks>,
}

#[derive(Commands)]
#[commands(prefix = "total", uses(BookmarkCommand))]
enum TotalCommand {}

impl Component for Total {
    type Command = TotalCommand;

    fn view(&self) -> Element<TotalCommand> {
        let count = self.bookmarks.get().links.len();
        row![
            text(t!("reader-total", count = count)).caption(),
            button(BookmarkCommand::RemoveNewest),
        ]
        .spacing(Space::Related)
    }

    fn run(&mut self, command: TotalCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}
// ANCHOR_END: part

// ANCHOR: app
fn reader() -> Reader {
    let bookmarks: Shared<Bookmarks> = Shared::of_app();
    let total = Part::new(Total { bookmarks: bookmarks.clone() });
    Reader { bookmarks, address: String::new(), total }
}

fn reader_app() -> App {
    App::new("org.example.reader").model(Bookmarks::default()).window(reader)
}
// ANCHOR_END: app

#[dukui::preview]
fn window_picture() -> App {
    let links = vec!["example.org/tides".into(), "example.org/maps".into()];
    App::new("org.example.reader")
        .model(Bookmarks { links })
        .window(|| Window::new(reader()).size(420.0, 200.0))
}

// ANCHOR: test
#[test]
fn a_kept_address_is_listed_and_counted() {
    let mut app = TestApp::new(reader_app());
    app.click(Role::TextField, "Web address");
    app.type_text("example.org");
    app.press("Enter");
    app.expect(Role::Label, "example.org");
    app.expect(Role::Label, "1 link");
}
// ANCHOR_END: test
