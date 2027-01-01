// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The memo app of the guide to windows and dialogs.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{Ending, TestApp};

struct Memos {
    titles: Vec<String>,
    asking: bool,
}

#[derive(Commands)]
#[commands(prefix = "memo")]
enum MemoCommand {
    /// Opens the newest memo in a window of its own.
    Open,
    /// Asks before it deletes every memo.
    Ask,
    /// Deletes every memo.
    #[command(destructive)]
    DeleteAll,
    /// Keeps the memos.
    #[command(internal)]
    Keep,
}

impl Component for Memos {
    type Command = MemoCommand;

    // ANCHOR: dialog
    fn view(&self) -> Element<MemoCommand> {
        let question = self.asking.then(|| {
            task_dialog(t!("memo-question", count = self.titles.len()))
                .content(t!("memo-question-detail"))
                .button(MemoCommand::DeleteAll)
                .on_cancel(MemoCommand::Keep)
        });
        row![button(MemoCommand::Open).primary(), button(MemoCommand::Ask)]
            .padding(Space::Margin)
            .dialog(question)
    }
    // ANCHOR_END: dialog

    // ANCHOR: open
    fn run(&mut self, command: MemoCommand, cx: &mut Cx<Self>) {
        match command {
            MemoCommand::Open => {
                if let Some(title) = self.titles.last() {
                    cx.open_window(memo_window(title.clone()));
                }
            }
            MemoCommand::Ask => self.asking = true,
            MemoCommand::DeleteAll => {
                self.titles.clear();
                self.asking = false;
            }
            MemoCommand::Keep => self.asking = false,
        }
    }
    // ANCHOR_END: open

    fn command_state(&self, command: &MemoCommand) -> CommandState {
        match command {
            MemoCommand::Open | MemoCommand::Ask if self.titles.is_empty() => {
                CommandState::unavailable(t!("memo-none"))
            }
            _ => CommandState::available(),
        }
    }
}

struct Memo {
    title: String,
    text: String,
}

#[derive(Commands)]
#[commands(prefix = "page-of-memo")]
enum PageCommand {
    /// Changes the memo's text.
    SetText(String),
    /// Closes the window.
    Done,
}

impl Component for Memo {
    type Command = PageCommand;

    fn view(&self) -> Element<PageCommand> {
        col![
            text(Text::data(&self.title)).heading(),
            text_area(&self.text, PageCommand::SetText).height(Length::Fill),
            button(PageCommand::Done),
        ]
        .padding(Space::Margin)
        .window_title(Text::data(&self.title))
    }

    fn run(&mut self, command: PageCommand, cx: &mut Cx<Self>) {
        match command {
            PageCommand::SetText(text) => self.text = text,
            PageCommand::Done => cx.close_window(),
        }
    }
}

// ANCHOR: window
fn memo_window(title: String) -> Window<Memo> {
    let key = title.clone();
    Window::new(Memo { title, text: String::new() })
        .size(420.0, 320.0)
        .min_size(280.0, 200.0)
        .unique(key)
}
// ANCHOR_END: window

// ANCHOR: restore
#[derive(Stored, Clone, Default)]
#[stored(name = "memo-window")]
struct SavedMemo {
    title: String,
    text: String,
}

impl Restore for Memo {
    type Saved = SavedMemo;

    fn name(&self) -> String {
        format!("memo:{}", self.title)
    }

    fn save(&self) -> SavedMemo {
        SavedMemo { title: self.title.clone(), text: self.text.clone() }
    }

    fn restore(saved: SavedMemo) -> Memo {
        Memo { title: saved.title, text: saved.text }
    }
}

fn memo_app() -> App {
    App::new("org.example.memos").window(memos_window).restores::<Memo>()
}
// ANCHOR_END: restore

// ANCHOR: help
fn memos_window() -> Window<Memos> {
    Window::new(memos()).help("memos(1)")
}
// ANCHOR_END: help

fn memos() -> Memos {
    Memos { titles: vec!["Packing".into()], asking: false }
}

#[dukui::preview]
fn dialog_picture() -> App {
    App::new("org.example.memos")
        .window(|| Window::new(Memos { asking: true, ..memos() }).size(480.0, 320.0))
}

#[test]
fn f1_opens_the_page_of_the_window() {
    let mut app = TestApp::new(memo_app());
    app.press("F1");
    assert_eq!(app.opened_links()[0].url().as_str(), "manual://1/memos");
}

// ANCHOR: test
#[test]
fn a_memo_opens_once_and_comes_back_after_a_sign_out() {
    let mut app = TestApp::new(memo_app());
    app.click(Role::Button, "Open memo");
    app.window(0).show();
    app.click(Role::Button, "Open memo");
    assert_eq!(app.windows(), 2);
    app.window(0).show();
    app.click(Role::Button, "Delete all…");
    app.click(Role::Button, "Cancel");
    app.expect_none(Role::Button, "Cancel");
    let mut app = app.restarted(Ending::SignOut, memo_app());
    app.expect(Role::Heading, "Packing");
}
// ANCHOR_END: test
