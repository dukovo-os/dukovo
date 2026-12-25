// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sharing password: what other computers sign in to this one's shares
//! with. `share password` sets it, for the person whose sign-in password it
//! is given first.

use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use dukui::prelude::*;

use super::SharedCommand;

/// How wide the question is, and the words before a field.
const WIDTH: f64 = 460.0;
const LABEL: f64 = 190.0;

/// The most of what share(1) says that is read, and shown.
const HEARD_MOST: u64 = 4 * 1024;

/// One of the fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    /// The password that the person signs in with.
    Now,
    /// The new sharing password.
    New,
    /// The same again.
    Again,
}

impl Field {
    fn words(self) -> Text {
        match self {
            Field::Now => t!("shared-password-now"),
            Field::New => t!("shared-password-new"),
            Field::Again => t!("shared-password-again"),
        }
    }
}

/// The question while it is open.
#[derive(Default)]
pub(super) struct Asking {
    now: Secret,
    new: Secret,
    again: Secret,
    /// Whether the two were not the same, until one is typed anew.
    differs: bool,
    /// Whether share(1) sets it now.
    waits: bool,
    /// Why it did not.
    trouble: Option<Text>,
}

impl Asking {
    /// This was typed into `field`. While it is being set, all stays.
    pub(super) fn typed(&mut self, field: Field, typed: Secret) {
        if self.waits {
            return;
        }
        match field {
            Field::Now => self.now = typed,
            Field::New => self.new = typed,
            Field::Again => self.again = typed,
        }
        self.differs = false;
    }

    /// Whether it can be set now, and why not.
    pub(super) fn state(&self) -> CommandState {
        if self.waits {
            return CommandState::unavailable(t!("shared-password-setting"));
        }
        if [&self.now, &self.new, &self.again].into_iter().any(Secret::is_empty) {
            return CommandState::unavailable(t!("shared-password-empty"));
        }
        CommandState::available()
    }

    /// The sign-in password and the new one, for [`set`]; none if it is
    /// being set or the two are not the same, which shows then.
    pub(super) fn begins(&mut self) -> Option<(Secret, Secret)> {
        self.trouble = None;
        self.differs = self.new != self.again;
        if self.differs || self.waits {
            return None;
        }
        self.waits = true;
        Some((self.now.clone(), self.new.clone()))
    }

    /// It was not set, for the reason `why`.
    pub(super) fn failed(&mut self, why: Text) {
        self.waits = false;
        self.trouble = Some(why);
    }

    /// The question, to the person who is called `name` on other computers.
    pub(super) fn dialog(&self, name: &str) -> Dialog<SharedCommand> {
        let field = |field: Field, typed: &Secret, wrong: Option<Text>| {
            let label = text(field.words()).into_element().min_width(LABEL);
            let typed = password_field(typed, move |typed| SharedCommand::Typed(field, typed))
                .error(wrong)
                .on_submit(SharedCommand::SetPassword);
            let typed = typed.into_element().accessible_name(field.words());
            vec![label, typed.width(Length::Fill)]
        };
        let differs = self.differs.then(|| t!("shared-password-not-same"));
        let fields = grid([Length::Shrink, Length::Fill]).rows([
            field(Field::Now, &self.now, None),
            field(Field::New, &self.new, None),
            field(Field::Again, &self.again, differs),
        ]);
        let trouble = self.trouble.clone().map(|why| info_bar(InfoKind::Error, why));
        let content = col![
            text(t!("shared-password-title")).heading(),
            text(t!("shared-password-ask", name = name.to_owned())),
            trouble,
            fields.into_element().spacing(Space::Related).align(Align::Center),
        ];
        dialog(content.spacing(Space::Related).width(Length::Fixed(WIDTH)))
            .button(SharedCommand::SetPassword)
            .on_cancel(SharedCommand::Leave)
    }
}

/// Has share(1), the program `share`, set the sharing password `new` of the
/// person, who signs in with `now`. Gives what there is to say of it, which
/// is a warning about one that is easy to guess.
///
/// # Errors
///
/// Why it was not set, in the program's own last words.
pub(super) fn set(share: &Path, now: &Secret, new: &Secret) -> Result<Option<Text>, Text> {
    let silent = |why: io::Error| t!("computer-silent", why = why.to_string());
    let (is_set, said) = ask(share, now, new).map_err(silent)?;
    let mut lines: Vec<&str> =
        said.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let last = lines.pop();
    if is_set {
        // Before its last line, that it is set, comes a warning.
        let warning = lines.pop().map(|line| Text::data(line));
        return Ok(warning.map(|warning| t!("shared-password-weak", warning = warning)));
    }
    let why = last.map(|line| line.strip_prefix("share: ").unwrap_or(line));
    Err(why.map_or_else(|| t!("shared-password-not-set"), Text::data))
}

/// Gives the two to `share`, and what it said on its standard error, with
/// whether it did it.
fn ask(share: &Path, now: &Secret, new: &Secret) -> io::Result<(bool, String)> {
    let mut child = Command::new(share)
        .arg("password")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    // It may refuse before it has read them, and then says why.
    let _ = give(&mut child, [now, new]);
    let mut said = Vec::new();
    if let Some(says) = child.stderr.take() {
        says.take(HEARD_MOST).read_to_end(&mut said)?;
    }
    let is_set = child.wait()?.success();
    Ok((is_set, String::from_utf8_lossy(&said).into_owned()))
}

/// Writes `passwords`, each on a line, and closes the standard input. They
/// go straight into the pipe, so that no copy of them stays behind.
fn give(child: &mut Child, passwords: [&Secret; 2]) -> io::Result<()> {
    let Some(mut to) = child.stdin.take() else { return Ok(()) };
    for password in passwords {
        to.write_all(password.expose_secret().as_bytes())?;
        to.write_all(b"\n")?;
    }
    Ok(())
}
