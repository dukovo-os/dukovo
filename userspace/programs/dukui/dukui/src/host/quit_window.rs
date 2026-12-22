// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small window that names a write an app is still waiting for when
//! its windows are gone (sections 7.6 and 18.1 of the design), with Keep
//! Waiting and Stop. `quitting.rs` opens it and acts on its answer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::element::{Element, IntoElement};
use crate::{Attributes, Commands, Component, Cx, Text, button, col, row, text};

/// Room around the window's content, and between its parts.
const PADDING: f64 = 16.0;
const BETWEEN: f64 = 12.0;

/// What the person answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    KeepWaiting,
    Stop,
}

impl Commands for Choice {
    fn id(&self) -> &'static str {
        match self {
            Choice::KeepWaiting => "dukui-quit.keep-waiting",
            Choice::Stop => "dukui-quit.stop",
        }
    }

    fn attributes(&self) -> Attributes {
        // Escape is the way out that loses nothing.
        match self {
            Choice::KeepWaiting => Attributes::new().shortcuts(&["Escape"]),
            Choice::Stop => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::message(match self {
            Choice::KeepWaiting => "dukui-quit-keep-waiting",
            Choice::Stop => "dukui-quit-stop",
        }))
    }
}

/// What the window and the host share.
#[derive(Default)]
pub(super) struct Shared {
    /// What the person answered, until the host takes it.
    pub(super) answer: Cell<Option<Choice>>,
    /// What the window says the app waits for.
    pub(super) words: RefCell<Option<Text>>,
}

pub(super) struct QuitWindow(pub(super) Rc<Shared>);

impl Component for QuitWindow {
    type Command = Choice;

    fn view(&self) -> Element<Choice> {
        let words = self.0.words.borrow().clone().unwrap_or_else(|| Text::verbatim(""));
        col![
            text(words),
            row![button(Choice::KeepWaiting).primary(), button(Choice::Stop)].spacing(BETWEEN),
        ]
        .spacing(BETWEEN)
        .padding(PADDING)
        .into_element()
    }

    fn run(&mut self, command: Choice, _cx: &mut Cx<QuitWindow>) {
        self.0.answer.set(Some(command));
    }
}
