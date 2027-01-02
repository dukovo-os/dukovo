// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `code_sheet(part)`: the dialog of a sign-in with a code. It shows the code
//! that a server gave in large letters, and the person enters it on the
//! server's page in their own browser.
//!
//! What it shows is a part, [`SignInCode`], which keeps the time and copies
//! the code; the app asks the server meanwhile whether the code was entered,
//! and takes the sheet down. Two things are on purpose:
//!
//! - The page opens when the person presses the button and never by itself. A
//!   browser that opens alone teaches people to sign in on pages that open
//!   alone.
//! - The whole address of the page is shown, written so that no sign in it
//!   passes for another ([`told`]): the person may open it on another device,
//!   and sees where the code goes.
//!
//! The screen reader says the code letter by letter, as nobody could type it
//! from a word.

use std::time::Duration;

use dukui_text::TextStyle;

use super::card::card;
use super::progress::busy;
use super::rich::told;
use crate::clipboard::ClipboardData;
use crate::command::{Attributes, CommandState, Commands};
use crate::dialog::{Dialog, dialog};
use crate::element::{Element, IntoElement};
use crate::format::{self, DurationStyle};
use crate::layout::{Align, Length, Space};
use crate::part::PartElement;
use crate::recording::kept::own_commands;
use crate::subscription::{Subscriptions, every};
use crate::system::now;
use crate::{Component, Cx, DateTime, Text, TextAlign, Url, button, col, row, text, wrap};

/// How large the code's letters are, in logical pixels, and those of a code
/// that is too long for one line of these.
const LARGE: f32 = 34.0;
const SMALL: f32 = 20.0;

/// The most signs that fit one line of the large letters.
const SHORT: usize = 14;

/// How long the button says that the code was copied.
const SAID: Duration = Duration::from_secs(2);

/// The code of a sign-in, as [`code_sheet`] shows it. An app keeps it as an
/// `Option<Part<SignInCode>>` while it waits for the server.
pub struct SignInCode {
    code: String,
    page: Url,
    ends: DateTime,
    /// The time it shows.
    now: DateTime,
    copied: Option<DateTime>,
}

impl SignInCode {
    /// `code`, which the person enters on `page` before `ends`.
    #[must_use]
    pub fn new(code: &str, page: &Url, ends: impl Into<DateTime>) -> SignInCode {
        let (code, page) = (code.to_owned(), page.clone());
        SignInCode { code, page, ends: ends.into(), now: now(), copied: None }
    }

    /// How long the code is good for, which is nothing once it ran out.
    fn left(&self) -> Duration {
        self.ends.since(self.now)
    }

    fn has_run_out(&self) -> bool {
        self.left().is_zero()
    }

    /// The code as the screen reader says it: each sign by itself, and the
    /// hyphen, which it would pass over, by its name.
    fn spelled(&self) -> Text {
        let mut groups = self.code.split('-').map(|group| {
            let signs: Vec<String> = group.chars().map(String::from).collect();
            Text::data(&signs.join(" "))
        });
        let first = groups.next().unwrap_or_else(|| Text::data(""));
        let code = groups.fold(first, |before, group| {
            message("signs").arg("before", before).arg("after", group)
        });
        message("spelled").arg("code", code)
    }
}

/// The dialog that shows `code`, a part of the app's, until the app takes it
/// down. `.on_cancel(command)` is how the person calls the sign-in off:
///
/// ```
/// # use dukui::prelude::*;
/// # #[derive(Commands)]
/// # enum NotesCommand { #[command(internal)] StopSignIn }
/// # struct App { code: Option<Part<SignInCode>> }
/// # impl App {
/// # fn notes(&self) -> Element<NotesCommand> { Element::empty() }
/// # }
/// # impl Component for App {
/// # type Command = NotesCommand;
/// fn view(&self) -> Element<NotesCommand> {
///     let code = part!(self.code);
///     self.notes().dialog(code.map(|code| code_sheet(code).on_cancel(NotesCommand::StopSignIn)))
/// }
/// # fn run(&mut self, _command: NotesCommand, _cx: &mut Cx<Self>) { self.code = None }
/// # }
/// ```
///
/// The app's manifest asks for `link.open`, which the button that opens the
/// page uses.
#[must_use]
pub fn code_sheet<H: Component>(code: PartElement<H, SignInCode>) -> Dialog<H::Command> {
    dialog(code).led_by_its_content()
}

/// What the controls of a [`SignInCode`] send. An app hears them by
/// [`PartElement::on_command`](crate::PartElement::on_command), such as to ask
/// the server more often once the person is at the page.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignInCodeCommand {
    /// Opens the page in the person's browser.
    OpenPage,
    /// Puts the code on the clipboard.
    Copy,
    /// A second went by.
    Tick,
}

impl Commands for SignInCodeCommand {
    own_commands! {
        "dukui-code.open-page" => OpenPage,
        "dukui-code.copy" => Copy,
        "dukui-code.tick" => Tick,
    }

    // Internal, so that no palette, menu or client offers them.
    fn attributes(&self) -> Attributes {
        match self {
            SignInCodeCommand::OpenPage => Attributes::new().internal().uses(&["link.open"]),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            SignInCodeCommand::OpenPage => Some(message("open-page")),
            SignInCodeCommand::Copy => Some(message("copy")),
            SignInCodeCommand::Tick => None,
        }
    }
}

/// The message `dukui-code-{name}`.
fn message(name: &str) -> Text {
    Text::message(format!("dukui-code-{name}"))
}

impl Component for SignInCode {
    type Command = SignInCodeCommand;

    fn view(&self) -> Element<SignInCodeCommand> {
        let size = if self.code.chars().count() > SHORT { SMALL } else { LARGE };
        let code = text(Text::data(&self.code))
            .style(TextStyle::mono().size(size))
            .text_align(TextAlign::Center)
            .accessible_name(self.spelled())
            .width(Length::Fill);
        let asks = message("asks").arg("page", told(&self.page));
        let mut shown = vec![
            text(message("title")).heading().into_element(),
            text(asks).filled_in_strong().into_element(),
            card(code).into_element().width(Length::Fill),
            wrap![
                button(SignInCodeCommand::OpenPage).primary(),
                button(SignInCodeCommand::Copy),
                self.copied.map(|_| text(message("copied")).caption()),
            ]
            .spacing(Space::Related)
            .align(Align::Center),
        ];
        if self.has_run_out() {
            shown.push(text(message("ran-out")).into_element());
        } else {
            let left = |style| format::duration(self.left(), style);
            shown.push(busy().accessible_name(message("waits")).width(Length::Fill));
            shown.push(
                row![
                    text(message("waits")).caption().into_element().width(Length::Fill),
                    text(message("left").arg("time", left(DurationStyle::Clock)))
                        .caption()
                        .accessible_name(message("left").arg("time", left(DurationStyle::Spoken))),
                ]
                .spacing(Space::Related),
            );
        }
        col(shown).spacing(Space::Unrelated)
    }

    fn command_state(&self, command: &SignInCodeCommand) -> CommandState {
        match command {
            SignInCodeCommand::Tick => CommandState::available(),
            _ if self.has_run_out() => CommandState::unavailable(message("ran-out")),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: SignInCodeCommand, cx: &mut Cx<SignInCode>) {
        match command {
            SignInCodeCommand::OpenPage => cx.open_url(&self.page),
            SignInCodeCommand::Copy => {
                // Whoever has the code can answer for the person while it is
                // good, so it is kept as a password is, and for as long.
                cx.copy(ClipboardData::text(&*self.code).sensitive().expires(self.left()));
                cx.announce(message("copied"));
                self.copied = Some(self.now);
            }
            SignInCodeCommand::Tick => {
                let had_run_out = self.has_run_out();
                self.now = cx.now();
                self.copied = self.copied.filter(|at| self.now.since(*at) < SAID);
                if self.has_run_out() && !had_run_out {
                    cx.announce(message("ran-out"));
                }
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<SignInCodeCommand> {
        let ticks = !self.has_run_out();
        let second = || every(Duration::from_secs(1), |_| SignInCodeCommand::Tick);
        Subscriptions::none().add(ticks.then(second))
    }
}
