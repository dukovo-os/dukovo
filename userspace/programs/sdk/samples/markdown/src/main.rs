//! Markdown: an editor for Markdown files. `page.rs` says what a file holds,
//! and this shows one. DukUI does what every app with documents shares: a
//! window for each, the File menu, saving by itself, earlier versions and
//! printing.

#![forbid(unsafe_code)]

mod look;
mod page;
#[cfg(test)]
mod previews;
#[cfg(test)]
mod tests;

use dukui::document::Encoding;
use dukui::menu::{self, MenuBar};
use dukui::prelude::*;
use dukui::{Doc, DocChange, Edit, doc_changes, menu_bar};

use page::Page;

/// The most headings, items and paragraphs that the window shows of the page
/// as it reads. A longer one is whole in the text, and on paper.
const MOST_BLOCKS: usize = 1_000;

/// What a person can do in the window.
#[derive(Commands)]
#[commands(prefix = "markdown")]
enum MarkdownCommand {
    /// Changes the text, as typing and pasting do.
    #[command(internal)]
    Write(Edit),
    /// Has the file hold every character there is.
    UseUtf8,
    /// Shows the page as it reads beside its text.
    ShowPage(bool),
    /// Something else than this window changed the page.
    #[command(internal)]
    Replaced(DocChange),
    /// The page's words were counted.
    #[command(internal)]
    Counted(u64),
}

/// The window of one page.
struct Editor {
    page: Doc<Page>,
    /// How many words it has, once they were counted.
    words: Option<u64>,
    /// Whether the page as it reads shows beside its text.
    shows_page: bool,
}

impl Editor {
    fn new(page: Doc<Page>) -> Editor {
        Editor {
            page,
            words: None,
            shows_page: true,
        }
    }

    fn menus(&self) -> MenuBar<MarkdownCommand> {
        menu_bar![
            menu::file![],
            menu::edit![],
            menu::view![check_item(self.shows_page, MarkdownCommand::ShowPage)],
            menu::help![],
        ]
    }

    /// The page as it reads.
    fn read(&self) -> Element<MarkdownCommand> {
        let page = self.page.get();
        let mut blocks = look::blocks(page.text.lines());
        let shown: Vec<_> = blocks
            .by_ref()
            .take(MOST_BLOCKS)
            .map(|block| block.shown(Token::Instruction))
            .collect();
        let more = blocks.next().map(|_| text(t!("markdown-more")).caption());
        scroll(col![col(shown), more].padding(Space::Margin))
            .accessible_name(t!("markdown-page"))
            .height(Length::Fill)
    }

    /// Counts the words beside the window, which a long page does not hold
    /// up so. A copy of the page shares its text, and costs nothing.
    fn count(&self, cx: &mut Cx<Editor>) {
        let page = self.page.get().clone();
        cx.spawn_blocking(move || page.words(), MarkdownCommand::Counted)
            .latest("words");
    }
}

impl Component for Editor {
    type Command = MarkdownCommand;

    fn view(&self) -> Element<MarkdownCommand> {
        let page = self.page.get();
        col![
            self.menus(),
            split![
                text_editor(&page.text, MarkdownCommand::Write)
                    .mono()
                    .accessible_name(t!("markdown-text"))
                    .width(Length::Fill)
                    .height(Length::Fill),
                self.shows_page.then(|| self.read()),
            ]
            .height(Length::Fill),
            status_bar![
                text(t!("markdown-lines", count = page.text.lines().len())),
                self.words
                    .map(|words| text(t!("markdown-words", count = words))),
            ],
        ]
    }

    fn run(&mut self, command: MarkdownCommand, cx: &mut Cx<Editor>) {
        match command {
            MarkdownCommand::Write(edit) => {
                // An edit gives the one that takes it back, which is all that
                // undo keeps of it.
                let undo = self.page.edit().text.apply(edit);
                if let Ok(undo) = undo {
                    cx.undo(MarkdownCommand::Write(undo));
                    self.count(cx);
                }
            }
            MarkdownCommand::UseUtf8 => self.page.edit().encoding = Encoding::Utf8,
            MarkdownCommand::ShowPage(shows) => self.shows_page = shows,
            MarkdownCommand::Replaced(_) => self.count(cx),
            MarkdownCommand::Counted(words) => self.words = Some(words),
        }
    }

    fn start(&self, cx: &mut Cx<Editor>) {
        self.count(cx);
    }

    fn subscriptions(&self) -> Subscriptions<MarkdownCommand> {
        subscriptions![doc_changes(&self.page, MarkdownCommand::Replaced)]
    }
}

fn markdown() -> App {
    App::new("org.example.markdown").documents(Editor::new)
}

fn main() -> dukui::Result {
    markdown().launch()
}

/// A page beside its text, for `dukovo preview`.
#[dukui::preview(page)]
fn trip() -> Editor {
    let text = "# Lake trip\n\nLeave Friday after four. Bring the **blue** tent.\n\n\
                ## To pack\n\n- Duke's bed\n- The small stove\n- A map, the paper one\n\n\
                ## Who drives\n\nDana there, me back.\n";
    let page = Page {
        text: text.into(),
        ..Page::default()
    };
    Editor {
        words: Some(page.words()),
        ..Editor::new(Doc::new(page))
    }
}
