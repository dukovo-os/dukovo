// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the question's screen shows and does with a key, with no screen:
//! the sign-in's prompt ([`session_screens::view::Prompt`]) as plain data.

use session_screens::view::{
    Button, Control, Corners, Field, FieldText, FieldView, Line, Mark, Page, Prompt, View,
};
use zeroize::{Zeroize as _, Zeroizing};

use super::keys::Press;
use crate::people::{KEY_IS_THERE, Question, Reply, TOUCH, Tell, What};
use crate::voice::Saying;

const HEADING: &str = "Unlock this computer";

/// The most bytes of an answer.
const LONGEST: usize = 1024;

/// The most characters of a shown answer that fit the field: the last ones.
const SHOWN: usize = 28;

/// What a key asks of the place besides changing what shows.
#[derive(Debug)]
pub enum Done {
    /// Nothing more than the screen.
    Nothing,
    /// Send this.
    Send(Reply),
    /// Say this aloud.
    Say(Saying),
    /// Take the other layout.
    SwitchLayout,
}

/// The question as it stands.
pub struct Asking {
    question: Option<Question>,
    /// What waits for the person to be done with `question`, which
    /// [`Question::outlasts`] it, or to press the button for it.
    next: Option<Question>,
    /// Never grown, so that no copy of it is left behind.
    typed: Zeroizing<String>,
    shown: bool,
    focus: Control,
    trying: bool,
    caps: bool,
    keyboard_missing: bool,
}

fn room() -> Zeroizing<String> {
    Zeroizing::new(String::with_capacity(LONGEST))
}

/// The field that `what` is typed in, if it is typed.
fn field_of(what: What) -> Option<Field> {
    match what {
        What::Passphrase => Some(Field::Passphrase),
        What::Pin => Some(Field::Pin),
        What::KeyPin => Some(Field::KeyPin),
        What::Touch => None,
    }
}

/// The button for what may be used in place of `what`.
fn instead_of(what: What) -> Button {
    match what {
        What::Passphrase => Button::UseSecurityKey,
        What::Pin | What::KeyPin | What::Touch => Button::UsePassphrase,
    }
}

/// What has the focus when `what` is asked for.
fn first_control(what: What) -> Control {
    field_of(what).map_or(Control::Button(instead_of(what)), Control::Field)
}

impl Asking {
    pub fn new() -> Asking {
        let focus = Control::Field(Field::Passphrase);
        Asking {
            question: None,
            next: None,
            typed: room(),
            shown: false,
            focus,
            trying: false,
            caps: false,
            keyboard_missing: false,
        }
    }

    /// Takes whether the computer has no keyboard; whether that is new.
    pub fn keyboard_missing(&mut self, missing: bool) -> bool {
        std::mem::replace(&mut self.keyboard_missing, missing) != missing
    }

    /// Takes what the place is told, and says what is to be said aloud.
    pub fn told(&mut self, tell: Tell) -> Option<Saying> {
        match tell {
            Tell::Ask(question) => self.ask(question),
            Tell::Trying => {
                self.trying = true;
                self.typed.zeroize();
                None
            }
            Tell::Open(_) => Some(Saying::Open),
        }
    }

    fn ask(&mut self, question: Question) -> Option<Saying> {
        if !self.trying && self.question.as_ref() == Some(&question) {
            self.next = None;
            return None;
        }
        let old = self.question.as_ref().filter(|_| !self.trying);
        if !self.typed.is_empty() && old.is_some_and(|old| old.outlasts(&question)) {
            self.next = Some(question);
            return None;
        }
        let keeps = old.is_some_and(|old| old.what == question.what);
        self.next = None;
        if keeps && question.wrong.is_none() {
            self.question = Some(question);
            return None;
        }
        Some(self.turn_to(question, keeps))
    }

    /// Asks `question`, with what was typed kept if it `keeps` that, and
    /// gives what is to be said aloud.
    fn turn_to(&mut self, question: Question, keeps: bool) -> Saying {
        if !keeps {
            self.typed.zeroize();
            self.shown = false;
            self.focus = first_control(question.what);
        }
        self.trying = false;
        let saying = match question.wrong {
            Some(_) => Saying::Wrong(question.what),
            None => Saying::Asked(question.what),
        };
        self.question = Some(question);
        saying
    }

    /// What `press` does.
    pub fn press(&mut self, press: Press) -> Done {
        match press {
            Press::PowerOff => return Done::Send(Reply::PowerOff),
            Press::CapsLock(on) => self.caps = on,
            _ => {}
        }
        let Some(what) = self.question.as_ref().map(|question| question.what) else {
            return Done::Nothing;
        };
        if self.trying {
            return Done::Nothing;
        }
        let field = first_control(what);
        let typing = field_of(what).is_some();
        match press {
            Press::Char(' ') if self.focus != field || !typing => return self.activate(),
            Press::Char(typed) if typing => {
                self.focus = field;
                if self.typed.len() + typed.len_utf8() <= LONGEST {
                    self.typed.push(typed);
                }
            }
            Press::Backspace => {
                // `pop` leaves the bytes behind, which go with the next wipe.
                self.typed.pop();
            }
            Press::Clear => {
                self.typed.zeroize();
                self.focus = field;
            }
            Press::Tab | Press::BackTab => {
                let next = self.view("").next_control(Some(self.focus), press == Press::BackTab);
                self.focus = next.unwrap_or(field);
            }
            Press::Enter => return self.activate(),
            Press::Char(_) | Press::Switch | Press::CapsLock(_) | Press::PowerOff => {}
        }
        Done::Nothing
    }

    /// Does what the control with the focus does.
    fn activate(&mut self) -> Done {
        match self.focus {
            Control::Button(button @ (Button::Show | Button::Hide)) => {
                self.shown = button == Button::Show;
                let toggled = if self.shown { Button::Hide } else { Button::Show };
                self.focus = Control::Button(toggled);
                Done::Nothing
            }
            Control::Button(Button::UsePassphrase | Button::UseSecurityKey) => {
                if let Some(next) = self.next.take() {
                    return Done::Say(self.turn_to(next, false));
                }
                self.typed.zeroize();
                let what = self.question.as_ref().map(|question| question.what);
                what.map_or(Done::Nothing, |what| Done::Send(Reply::Other(what)))
            }
            Control::Layout => Done::SwitchLayout,
            _ => {
                let Some(question) = self.question.as_ref().filter(|_| !self.typed.is_empty())
                else {
                    return Done::Nothing;
                };
                let typed = std::mem::replace(&mut self.typed, room());
                self.trying = true;
                Done::Send(Reply::Secret(question.what, typed))
            }
        }
    }

    /// What the field holds, as the screen may show it.
    fn field_text(&self) -> FieldText {
        let chars = self.typed.chars().count();
        if !self.shown {
            return FieldText::Hidden(chars);
        }
        let cut = chars.saturating_sub(SHOWN);
        let end: String = self.typed.chars().skip(cut).collect();
        FieldText::Shown(if cut > 0 { format!("\u{2026}{end}") } else { end })
    }

    /// What the screen shows, with the keys in the layout `layout`.
    pub fn view(&self, layout: &str) -> View {
        View {
            time: String::new(),
            date: String::new(),
            page: Page::Prompt(self.prompt(layout)),
            corners: Corners {
                layout: String::new(),
                aids: None,
                power_menu: false,
                battery: None,
            },
            focus: self.question.as_ref().map(|_| self.focus),
            notice: None,
            level: None,
        }
    }

    fn prompt(&self, layout: &str) -> Prompt {
        let what = self.question.as_ref().map_or(What::Passphrase, |question| question.what);
        let words = self.question.as_ref().and_then(|question| question.why.clone());
        let words = words.unwrap_or_else(|| {
            match what {
                What::Passphrase => "Type the passphrase of its disk, or the recovery key.",
                What::Pin => "Type the PIN of its disk.",
                What::KeyPin => "Type the PIN of your security key.",
                What::Touch => TOUCH,
            }
            .to_owned()
        });
        let line = |mark, words: &str| Line { mark, words: words.to_owned() };
        let wrong = self.question.as_ref().and_then(|question| question.wrong.as_deref());
        let mut lines: Vec<Line> =
            wrong.map(|words| line(Mark::Wrong, words)).into_iter().collect();
        if self.next.is_some() {
            lines.push(line(Mark::Plain, KEY_IS_THERE));
        }
        if self.keyboard_missing {
            lines.push(line(Mark::Warning, "Connect a keyboard to this computer"));
        }
        let field = field_of(what);
        if self.caps && field.is_some() {
            lines.push(line(Mark::Warning, "Caps Lock is on"));
        }
        let show = if self.shown { Button::Hide } else { Button::Show };
        let mut choices: Vec<Button> = field.map(|_| show).into_iter().collect();
        if self.next.is_some() || self.question.as_ref().is_some_and(|question| question.other) {
            choices.push(instead_of(what));
        }
        Prompt {
            heading: HEADING.to_owned(),
            command: None,
            files: None,
            asked_by: None,
            words,
            warning: false,
            password: field.map(|field| FieldView { field, text: self.field_text() }),
            key: None,
            other_way: None,
            lines,
            choices,
            checking: self.trying,
            // Also where nothing is typed: without it the page would name the
            // secure key, which nobody answers at the start.
            keyboard: Some(layout.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests;
