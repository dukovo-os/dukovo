// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the sheet that connects to another computer shows at each step.

use dukui::format;
use dukui::prelude::*;
use dukui::{Secret, icon};
use file_kit::network::words::understood;
use file_kit::places;
use file_work::network::Typed;

use super::{Connecting, OnConnecting, Step, Waits};
use crate::commands::AtlasCommand;
use crate::look::sized;

/// How wide the sheet is, in points, its signs, and the words before a field.
const WIDTH: f64 = 460.0;
const SIGN: f64 = 24.0;
const LABEL: f64 = 88.0;

fn says(said: OnConnecting) -> AtlasCommand {
    AtlasCommand::Connecting(said)
}

fn label(said: &OnConnecting) -> Text {
    said.words().unwrap_or_else(crate::words::none)
}

/// Text with a line under it on what can be done.
fn with_help(said: Text, how: Option<Text>) -> Element<AtlasCommand> {
    col![text(said), how.map(|how| text(how).caption())].spacing(Space::Tight).into_element()
}

impl Connecting {
    /// The sheet's window, once there is something to say.
    #[must_use]
    pub fn dialog(&self) -> Option<Dialog<AtlasCommand>> {
        let leave = says(OnConnecting::Leave);
        let dialog = match &self.step {
            Step::Nothing if self.waits != Waits::Long => return None,
            Step::Nothing => {
                let title = text(self.connects()).heading();
                dialog(self.with_bar(title.into_element())).on_cancel(leave)
            }
            Step::Address(trouble) => self.address(trouble.as_ref()),
            Step::Who { name, password, keep, is_wrong, guests } => {
                self.who(name, password, *keep, *is_wrong, *guests)
            }
            Step::Sealed { key, passphrase, keep, is_wrong } => {
                self.sealed(key, passphrase, *keep, *is_wrong)
            }
            Step::New { fingerprint, kind, has_another } => {
                self.new_computer(fingerprint, kind, *has_another)
            }
            Step::Failed(said, how) => {
                let title = text(t!("atlas-connect-failed", computer = self.name())).heading();
                let content = col![title, with_help(said.clone(), how.clone())];
                dialog(self.with_bar(content.spacing(Space::Related)))
                    .button(says(OnConnecting::TryAgain))
                    .on_cancel(leave)
            }
        };
        Some(dialog.width(WIDTH).step(self.heard))
    }

    /// The computer's name, as it is shown.
    fn name(&self) -> String {
        format::file_name(self.computer()).into_owned()
    }

    /// `content` over a bar for as long as it is connected.
    fn with_bar(&self, content: Element<AtlasCommand>) -> Element<AtlasCommand> {
        let bar = (self.waits == Waits::Long).then(progress::busy);
        col![content, bar].spacing(Space::Related).into_element()
    }

    fn connects(&self) -> Text {
        t!("atlas-connect-waits", computer = self.name())
    }

    /// Asks for an address, and says what it was understood as.
    fn address(&self, trouble: Option<&(Text, Option<Text>)>) -> Dialog<AtlasCommand> {
        let waits = self.waits == Waits::Long;
        let title = t!("atlas-connect-title");
        let typed = self.typed.as_deref().unwrap_or_default();
        let field = text_field(typed, |text| says(OnConnecting::Typed(text)))
            .on_submit(says(OnConnecting::Go))
            .into_element()
            .accessible_name(label(&OnConnecting::Typed(String::new())))
            .width(Length::Fill);
        let (line, _) = understood(&Typed::read(typed));
        let (sign, line) = match trouble {
            Some((said, how)) => ("dialog-warning", with_help(said.clone(), how.clone())),
            None if waits => (places::SERVER, text(self.connects()).into_element()),
            None => (places::SERVER, text(line).filled_in_strong().into_element()),
        };
        // It is as high with one line as with two, so that nothing moves
        // under the pointer while somebody types.
        let line = row![sized(icon::decorative(sign), SIGN), line.width(Length::Fill)]
            .spacing(Space::Related)
            .align(Align::Center)
            .into_element()
            .min_height(2.0 * SIGN);
        let keep = self.keep && self.can_keep();
        let keep = toggle(keep, |keep| says(OnConnecting::Keep(keep)));
        let content = col![text(title).heading(), field, line, keep].spacing(Space::Related);
        dialog(self.with_bar(content))
            .button(says(OnConnecting::Go))
            .on_cancel(says(OnConnecting::Leave))
    }

    /// Asks who the person is on that computer.
    fn who(
        &self,
        name: &str,
        password: &Secret,
        keep: bool,
        is_wrong: bool,
        guests: bool,
    ) -> Dialog<AtlasCommand> {
        let title = text(t!("atlas-connect-who", computer = self.name())).heading();
        let go = says(OnConnecting::SignIn);
        let is_named = !name.is_empty();
        let name = text_field(name, |name| says(OnConnecting::Name(name)))
            .on_submit(go.clone())
            .into_element();
        let field = secret(password, is_wrong.then(|| t!("atlas-connect-wrong")));
        let field = if is_named { field.initial_focus() } else { field };
        let rows = [
            line(label(&OnConnecting::Name(String::new())), name),
            line(label(&OnConnecting::Password(Secret::default())), field),
            vec![row![].into_element(), remember(keep)],
        ];
        // What a guest sends is open to everybody on the way.
        let guest = guests.then(|| text(t!("atlas-connect-guest-open")).caption());
        let content = col![title, fields(rows), guest].spacing(Space::Related);
        let dialog = keyed(self.with_bar(content)).button(go);
        let dialog = if guests { dialog.button(says(OnConnecting::Guest)) } else { dialog };
        dialog.on_cancel(says(OnConnecting::Leave))
    }

    /// Shows the key of a computer that the person has not met, or has met by
    /// another key.
    fn new_computer(
        &self,
        fingerprint: &str,
        kind: &str,
        has_another: bool,
    ) -> Dialog<AtlasCommand> {
        let title = if has_another {
            t!("atlas-connect-another", computer = self.name())
        } else {
            t!("atlas-connect-new", computer = self.name())
        };
        let title = text(title).heading();
        let why = has_another.then(|| text(t!("atlas-connect-another-why")));
        let kind = format::file_name(kind).into_owned();
        let compare = t!("atlas-connect-compare", kind = kind, computer = self.name());
        let key = text(Text::data(&format::file_name(fingerprint))).mono();
        dialog(self.with_bar(col![title, why, key, text(compare)].spacing(Space::Related)))
            .button(says(OnConnecting::Same))
            .on_cancel(says(OnConnecting::NotSame))
            .cancel_by_default()
            .cancel_words(label(&OnConnecting::NotSame))
    }

    /// Asks for the passphrase of the key in the file `key`.
    fn sealed(
        &self,
        key: &str,
        passphrase: &Secret,
        keep: bool,
        is_wrong: bool,
    ) -> Dialog<AtlasCommand> {
        let title = text(t!("atlas-connect-sealed")).heading();
        let which =
            text(t!("atlas-connect-sealed-which", key = format::file_name(key).into_owned()));
        let field = secret(passphrase, is_wrong.then(|| t!("atlas-connect-wrong-passphrase")));
        let rows = [
            line(t!("atlas-connect-passphrase"), field),
            vec![row![].into_element(), remember(keep)],
        ];
        let content = col![title, which.caption(), fields(rows)].spacing(Space::Related);
        keyed(self.with_bar(content))
            .button(says(OnConnecting::SignIn))
            .on_cancel(says(OnConnecting::Leave))
    }
}

/// `content` beside the sign of a key.
fn keyed(content: Element<AtlasCommand>) -> Dialog<AtlasCommand> {
    let sign = sized(icon::decorative("application-pgp-keys"), 2.0 * SIGN);
    dialog(row![sign, content.width(Length::Fill)].spacing(Space::Unrelated))
}

/// The field for a password, with what was wrong with the last one.
fn secret(password: &Secret, wrong: Option<Text>) -> Element<AtlasCommand> {
    // It counts until something is typed.
    let wrong = wrong.filter(|_| password.is_empty());
    password_field(password, |typed| says(OnConnecting::Password(typed)))
        .error(wrong)
        .on_submit(says(OnConnecting::SignIn))
        .into_element()
}

fn remember(keep: bool) -> Element<AtlasCommand> {
    toggle(keep, |keep| says(OnConnecting::Remember(keep))).into_element()
}

fn line(words: Text, field: Element<AtlasCommand>) -> Vec<Element<AtlasCommand>> {
    let label = text(words.clone()).into_element().min_width(LABEL);
    let cells = vec![label, field.accessible_name(words).width(Length::Fill)];
    // What was wrong stands under a field, whose label stays beside it.
    cells.into_iter().map(|cell| cell.cell_align(Align::Baseline)).collect()
}

fn fields<const N: usize>(rows: [Vec<Element<AtlasCommand>>; N]) -> Element<AtlasCommand> {
    grid([Length::Shrink, Length::Fill])
        .rows(rows)
        .into_element()
        .spacing(Space::Related)
        .align(Align::Center)
}
