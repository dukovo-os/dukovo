// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the menu says, and when (design 1.2 step 1c, 2): the screen's
//! words as the recordings say them, for a person who cannot see it.
//!
//! The program asks [`of_effect`] after each [`Effect`] the menu gives,
//! with what caused it: the screen that opened is said whole ([`screen`]:
//! its name, its notices, the chosen entry and its place, the keys, and
//! the countdown); a key that moves says the entry it chose; a list opened
//! or closed says the list's name and its entry; the countdown says
//! "5 seconds" at five; the edit line names each character typed, deleted
//! or moved onto. Turning speech on or off and the words before a start
//! ([`starting`]) are the program's, which knows when they are said.
//!
//! Everything said is the text of [`crate::words`] read by
//! [`transcribe`], so a sentence changes there once. When speech says
//! something other than what the screen shows, compare the screen's
//! frame (`text::frame`) for the same scene: they read the same state.

use alloc::vec::Vec;

use super::transcribe::{Said, spell, transcribe};
use crate::menu::{EditLine, Effect, Key, Menu, Part, Redraw, Screen};
use crate::text::Scene;
use crate::words::{self, Fixed, Hint, Spoken};

/// What a menu's effect came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The screen opened: at the start, or after a start that came back.
    Opened,
    /// A key, pressed while the screen `on` showed, with the edit line as
    /// it was before the key.
    Key {
        /// The key.
        key: Key,
        /// The screen it was pressed on.
        on: Screen,
        /// The edit line before the key, on the edit screen.
        line: Option<EditLine>,
    },
    /// Time passed.
    Tick,
}

/// What speech says for `effect`, which `cause` brought, with `scene` as
/// the screen now is: none when there is nothing new to say, and what is
/// being said goes on.
#[must_use]
pub fn of_effect(scene: &Scene<'_>, cause: &Cause, effect: &Effect<'_>) -> Option<Vec<Said>> {
    let menu = scene.menu;
    let said = match (effect, cause) {
        (Effect::Open(_), Cause::Opened) => screen(scene),
        // The menu shows after its hidden second, or the edit line opens.
        (Effect::Open(_), Cause::Key { on, .. })
            if *on == Screen::Hidden || menu.screen() == Screen::Edit =>
        {
            screen(scene)
        }
        (Effect::Open(_), Cause::Key { .. }) => list(menu),
        (Effect::Redraw(Redraw::Rows { .. } | Redraw::All), Cause::Key { .. }) => chosen(menu),
        (Effect::Redraw(Redraw::Footer), Cause::Key { .. }) => {
            let note = menu.note()?;
            sentences(&[note.text()])
        }
        (Effect::Redraw(Redraw::Footer), Cause::Tick) if menu.seconds_left() == Some(5) => {
            sentences(&[&words::seconds_left(5)])
        }
        (Effect::Redraw(Redraw::Line), Cause::Key { key, line: Some(was), .. }) => {
            edit_key(was, menu.edit_line()?, *key)
        }
        _ => return None,
    };
    if said.is_empty() { None } else { Some(said) }
}

/// The whole screen, as it is said when it appears or speech is turned on:
/// its name, what it says above its list, the chosen entry and its place,
/// the keys, and the countdown when one runs. Nothing while it is hidden.
#[must_use]
pub fn screen(scene: &Scene<'_>) -> Vec<Said> {
    let menu = scene.menu;
    let mut said = Vec::new();
    match menu.screen() {
        Screen::Hidden => return said,
        Screen::Menu => {
            add(&mut said, name(menu).unwrap_or_default());
            for notice in scene.notices {
                add(&mut said, notice);
            }
            said.extend(chosen(menu));
        }
        Screen::Troubleshooting => {
            add(&mut said, name(menu).unwrap_or_default());
            said.extend(chosen(menu));
        }
        Screen::StartTrouble => {
            add(&mut said, name(menu).unwrap_or_default());
            add(&mut said, &words::did_not_finish(scene.starts));
            add(&mut said, Fixed::NothingChanged.text());
            said.extend(chosen(menu));
        }
        Screen::CouldNotStart => {
            // What starts next and when is the screen's own line, so the
            // countdown is not said again after the entry.
            if let Some(stopped) = scene.stopped {
                let seconds = menu.seconds_left().unwrap_or(0);
                add(&mut said, &words::could_not_start(stopped.title));
                add(&mut said, stopped.reason);
                add(&mut said, &words::next_starts_in(stopped.next, stopped.previous, seconds));
            }
            said.extend(chosen(menu));
            return said;
        }
        Screen::Edit => {
            add(&mut said, name(menu).unwrap_or_default());
            if let Some(row) = menu.rows().get(menu.selected()) {
                add(&mut said, &words::edit_subtitle(&row.title));
            }
        }
    }
    match (menu.note(), menu.hint()) {
        (Some(note), _) => add(&mut said, note.text()),
        (None, Some(hint)) => add(&mut said, hint.spoken()),
        (None, None) => {}
    }
    if let Some(seconds) = menu.seconds_left() {
        let normally = menu.screen() == Screen::StartTrouble;
        add(&mut said, &words::spoken_countdown(seconds, normally));
    }
    said
}

/// The words said before a start: "Starting" and the entry's title.
#[must_use]
pub fn starting(title: &str) -> Vec<Said> {
    let mut said = transcribe(Spoken::Starting.text());
    said.extend(transcribe(title));
    said
}

/// What turning speech on says before the screen: "Speech on.", and on a
/// system that keeps it, "Speech stays on at each start."
#[must_use]
pub fn speech_on(kept: bool) -> Vec<Said> {
    if kept {
        sentences(&[Spoken::SpeechOn.text(), Spoken::SpeechStays.text()])
    } else {
        sentences(&[Spoken::SpeechOn.text()])
    }
}

/// "Speech off."
#[must_use]
pub fn speech_off() -> Vec<Said> {
    sentences(&[Spoken::SpeechOff.text()])
}

/// The list's name and its chosen entry, as a list opens or closes.
fn list(menu: &Menu<'_>) -> Vec<Said> {
    let mut said = sentences(&[name(menu).unwrap_or_default()]);
    said.extend(chosen(menu));
    said
}

/// The chosen entry and its place: "Troubleshooting. 5 of 7."
fn chosen(menu: &Menu<'_>) -> Vec<Said> {
    let rows = menu.rows();
    let Some(row) = rows.get(menu.selected()) else { return Vec::new() };
    sentences(&[&row.title, &words::place(menu.selected() + 1, rows.len())])
}

/// The screen's name. The could-not-start screen has none: what failed
/// is its first sentence.
fn name(menu: &Menu<'_>) -> Option<&'static str> {
    let name = match menu.screen() {
        Screen::Menu if menu.hint() == Some(Hint::Stick) => Fixed::InstallStick.text(),
        Screen::Hidden | Screen::Menu => Spoken::BootMenu.text(),
        Screen::Troubleshooting => Fixed::Troubleshooting.text(),
        Screen::StartTrouble => Spoken::StartupTrouble.text(),
        Screen::CouldNotStart => return None,
        Screen::Edit => Spoken::EditLine.text(),
    };
    Some(name)
}

/// The character a key on the edit line typed, deleted or moved onto, by
/// name; nothing for one that has no name, or for the end of the line.
fn edit_key(was: &EditLine, now: &EditLine, key: Key) -> Vec<Said> {
    let character = match key {
        Key::Char(c) => Some(c),
        Key::Backspace => character_at(was, 1),
        Key::Delete => character_at(was, 0),
        Key::Left | Key::Right | Key::Home | Key::End => character_at(now, 0),
        _ => None,
    };
    let mut buffer = [0; 4];
    character.map_or_else(Vec::new, |c| spell(c.encode_utf8(&mut buffer)))
}

/// The character `back` places before the cursor of `line`, in the part
/// the cursor is in: 0 is the one at the cursor, 1 the one before it.
fn character_at(line: &EditLine, back: usize) -> Option<char> {
    let (part, offset) = line.cursor();
    let text = match part {
        Part::Before => line.before(),
        Part::After => line.after(),
    };
    text.chars().nth(offset.checked_sub(back)?)
}

/// `texts` said one after the other, each ending in a stop.
fn sentences(texts: &[&str]) -> Vec<Said> {
    let mut said = Vec::new();
    for text in texts {
        add(&mut said, text);
    }
    said
}

/// Adds `text` to `said` as a sentence of its own: a stop after it, where
/// its own punctuation did not already end it.
fn add(said: &mut Vec<Said>, text: &str) {
    let words = transcribe(text);
    if words.is_empty() {
        return;
    }
    said.extend(words);
    if said.last() != Some(&Said::Stop) {
        said.push(Said::Stop);
    }
}

#[cfg(test)]
mod tests;
