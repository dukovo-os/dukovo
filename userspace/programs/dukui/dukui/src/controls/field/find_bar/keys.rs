// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person does with the find bar: the commands that open it, the
//! keys and the pointer on its parts, and what each part does. When a key
//! goes to the text and not to the bar, or the other way, start at [`event`].

use dukui_platform::{CursorShape, Key, Named};

use super::super::input::{Outcome, PASTE_MOST, Rules};
use super::bar::{Part, unavailable};
use super::{Field, FindBar, Searchable, Shows};
use crate::access::Action;
use crate::standard::Standard;
use crate::widget::{
    Content, Event, EventCx, Handled, KeyEvent, KeyPhase, PointerButton, PointerEvent,
    PointerPhase, TextInputState,
};
use crate::{CommandState, Text};

/// The longest selection that is what is looked for when the bar opens, in
/// bytes: more is a part of the text to look in.
const WORDS: usize = 200;

/// The rules of the bar's fields.
fn rules() -> Rules {
    Rules { paste_most: Some(PASTE_MOST), ..Rules::default() }
}

impl FindBar {
    /// The field `part` is.
    pub(super) fn field(&self, part: Part) -> Option<&Field> {
        match part {
            Part::Words => Some(&self.words),
            Part::With => Some(&self.with),
            Part::Line => Some(&self.line),
            _ => None,
        }
    }

    fn field_mut(&mut self, part: Part) -> Option<&mut Field> {
        match part {
            Part::Words => Some(&mut self.words),
            Part::With => Some(&mut self.with),
            Part::Line => Some(&mut self.line),
            _ => None,
        }
    }

    /// The field that has the keyboard.
    fn field_in_use(&self) -> Option<&Field> {
        self.field(self.at?)
    }

    /// What the field in use tells the input method.
    pub(in crate::controls) fn text_input(&self) -> Option<TextInputState> {
        let field = self.field_in_use()?;
        Some(field.input.text_input(&field.text, Content::Text, rules()))
    }
}

/// The commands of the bar that every text has, and those of the field in use.
pub(in crate::controls) fn standards(bar: &FindBar) -> Vec<(Standard, CommandState)> {
    let mut standards = bar
        .field_in_use()
        .map_or_else(Vec::new, |field| field.input.standards(&field.text, rules()));
    standards.extend(
        [Standard::Find, Standard::FindNext, Standard::FindPrevious]
            .map(|standard| (standard, CommandState::available())),
    );
    standards
}

/// Does what `event` does to the bar or by its commands. None when it is the
/// text's.
pub(in crate::controls) fn event(
    over: &mut impl Searchable,
    cx: &mut EventCx<'_>,
    event: &Event,
) -> Option<Handled> {
    over.find_bar_mut().now = cx.now();
    if let Event::Standard(standard) = event {
        match standard {
            Standard::Find => open(over, cx, Shows::Find),
            Standard::FindNext => find_next(over, cx, true),
            Standard::FindPrevious => find_next(over, cx, false),
            _ => return hand_to_field(over, cx, event),
        }
        return Some(Handled::Yes);
    }
    over.find_bar().shows?;
    match event {
        Event::Action(action) => {
            let part = cx.part().and_then(Part::of_key)?;
            match action {
                Action::Default => press(over, cx, part),
                _ => {
                    give_keyboard(over, cx, Some(part));
                    hand_to_field(over, cx, event);
                }
            }
            Some(Handled::Yes)
        }
        Event::Pointer(pointer) => point_at_bar(over, cx, event, pointer).then_some(Handled::Yes),
        Event::Scroll(_) => None,
        Event::Key(key) if matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) => {
            key_in_bar(over, cx, event, key)
        }
        Event::Key(_) => over.find_bar().at.map(|_| Handled::Yes),
        _ => hand_to_field(over, cx, event),
    }
}

/// Hands `event` to the field in use. None when the bar has not the
/// keyboard.
fn hand_to_field(
    over: &mut impl Searchable,
    cx: &mut EventCx<'_>,
    event: &Event,
) -> Option<Handled> {
    let bar = over.find_bar_mut();
    let part = bar.at?;
    let Some(field) = bar.field_mut(part) else { return Some(Handled::No) };
    match field.input.event(cx, event, &field.text, rules()) {
        Outcome::Changed(changes) => {
            changes.apply(&mut field.text);
            field.input.made(&field.text, &changes);
            if part == Part::Words {
                words_changed(over);
            }
            cx.relayout();
        }
        Outcome::Ignored | Outcome::Submit | Outcome::Cancel => return Some(Handled::No),
        Outcome::Handled => cx.relayout(),
    }
    Some(Handled::Yes)
}

/// Looks for what the field and the switches say now.
fn words_changed(over: &mut impl Searchable) {
    let bar = over.find_bar_mut();
    bar.query.words.clone_from(&bar.words.text);
    bar.pattern = None;
    bar.says_count = true;
    over.look_anew();
    let bar = over.find_bar_mut();
    if let Some(wrong) = bar.wrong() {
        bar.say(wrong.text());
    }
}

/// Opens the bar, with the word that is selected in it.
pub(in crate::controls) fn open(over: &mut impl Searchable, cx: &mut EventCx<'_>, shows: Shows) {
    let selected = over.selected_text(WORDS).filter(|words| !words.contains(['\n', '\r']));
    let at_find = over.tally().place.is_some();
    let bar = over.find_bar_mut();
    if let Some(words) = selected
        && !words.is_empty()
        && (!at_find || bar.query.words.is_empty())
    {
        bar.words.set(if bar.query.pattern { regex_syntax::escape(&words) } else { words });
    }
    let field = &mut bar.words;
    field.input.choose(&(0..field.text.len()), &field.text);
    bar.shows = Some(shows);
    give_keyboard(over, cx, Some(Part::Words));
    words_changed(over);
}

/// Closes the bar and gives the keyboard back to the text, whose selection
/// stays.
pub(in crate::controls::field) fn close(over: &mut impl Searchable, cx: &mut EventCx<'_>) {
    let bar = over.find_bar_mut();
    bar.shows = None;
    bar.hovered = None;
    bar.pressed = None;
    over.stay();
    give_keyboard(over, cx, None);
}

/// Gives the keyboard to `part`, or to the text.
pub(in crate::controls::field) fn give_keyboard(
    over: &mut impl Searchable,
    cx: &mut EventCx<'_>,
    part: Option<Part>,
) {
    let bar = over.find_bar_mut();
    bar.at = part;
    bar.tip = None;
    over.leave_text();
    cx.relayout();
}

/// Goes to the next match after the cursor, or to the one before it.
fn find_next(over: &mut impl Searchable, cx: &mut EventCx<'_>, down: bool) {
    let bar = over.find_bar_mut();
    if bar.query.words.is_empty() {
        open(over, cx, Shows::Find);
        return;
    }
    bar.says_count = true;
    over.go_to_find(down);
    cx.relayout();
}

/// What Enter in the field `part` does.
fn press_enter(over: &mut impl Searchable, cx: &mut EventCx<'_>, part: Part, back: bool) {
    match part {
        Part::Words => find_next(over, cx, !back),
        Part::With => press(over, cx, Part::Replace),
        _ => press(over, cx, Part::Go),
    }
}

/// What a key does while the bar is open. None when it is the text's.
fn key_in_bar(
    over: &mut impl Searchable,
    cx: &mut EventCx<'_>,
    event: &Event,
    key: &KeyEvent,
) -> Option<Handled> {
    let modifiers = key.modifiers();
    let plain = !modifiers.control && !modifiers.alt && !modifiers.logo;
    let named = match key.key() {
        Key::Named(named) if plain => Some(*named),
        _ => None,
    };
    if named == Some(Named::Escape) {
        close(over, cx);
        return Some(Handled::Yes);
    }
    let part = over.find_bar().at?;
    let is_field = over.find_bar().field(part).is_some();
    match named {
        Some(Named::Tab) => {
            let order = over.find_bar().placed.order();
            let order: Vec<Part> = order
                .into_iter()
                .filter(|one| *one == part || unavailable(over, &over.tally(), *one).is_none())
                .collect();
            let at = order.iter().position(|one| *one == part).unwrap_or(0);
            let next = if modifiers.shift { at.checked_sub(1) } else { Some(at + 1) };
            let next = next.and_then(|next| order.get(next)).copied();
            give_keyboard(over, cx, next);
        }
        Some(Named::Enter) if is_field => press_enter(over, cx, part, modifiers.shift),
        Some(Named::Enter | Named::Space) if !is_field => press(over, cx, part),
        // A key that is nothing to the bar may be a shortcut.
        _ => return hand_to_field(over, cx, event),
    }
    Some(Handled::Yes)
}

/// What the pointer does on the bar. Returns whether it is the bar's.
fn point_at_bar(
    over: &mut impl Searchable,
    cx: &mut EventCx<'_>,
    event: &Event,
    pointer: &PointerEvent,
) -> bool {
    let at = pointer.position();
    let drags_text = over.drags_text();
    let bar = over.find_bar_mut();
    // A drag that began in a field stays that field's.
    if bar.field_in_use().is_some_and(|field| field.input.dragging()) {
        return hand_to_field(over, cx, event).is_some();
    }
    if matches!(pointer.phase(), PointerPhase::Leave | PointerPhase::Cancel) {
        bar.pressed = None;
        if bar.hovered.take().is_some() {
            cx.repaint();
        }
        if let Some(tip) = &mut bar.tip {
            tip.left = true;
        }
        return false;
    }
    let in_bar = at.y < bar.height();
    let part = if in_bar { bar.placed.at(at) } else { None };
    if std::mem::replace(&mut bar.hovered, part) != part {
        cx.repaint();
        rest_on_part(over, part);
    } else if part.is_none() {
        bar.tip = None;
    }
    let bar = over.find_bar_mut();
    let primary = pointer.button() == Some(PointerButton::Primary);
    match pointer.phase() {
        PointerPhase::Down if !in_bar => {
            if primary && bar.at.is_some() {
                give_keyboard(over, cx, None);
            }
            false
        }
        PointerPhase::Down => {
            if let Some(part) = part {
                if bar.field(part).is_some() {
                    give_keyboard(over, cx, Some(part));
                    hand_to_field(over, cx, event);
                } else if primary {
                    bar.pressed = Some(part);
                    cx.repaint();
                }
            }
            true
        }
        PointerPhase::Up => {
            // A selection in the text ends where the person lets go, over the
            // bar too.
            let Some(pressed) = bar.pressed.take() else { return in_bar && !drags_text };
            cx.repaint();
            if part == Some(pressed) {
                press(over, cx, pressed);
            }
            true
        }
        _ => {
            if part.is_some_and(|part| bar.field(part).is_some()) {
                cx.set_cursor(CursorShape::Text);
            }
            in_bar && !drags_text
        }
    }
}

/// Rests the pointer on `part`, whose tip names it where it has no words, and
/// says why where it cannot be used.
fn rest_on_part(over: &mut impl Searchable, part: Option<Part>) {
    over.leave_text();
    let tip = part.and_then(|part| {
        let no_words = matches!(part, Part::Previous | Part::Next | Part::Close);
        let says = unavailable(over, &over.tally(), part).or(no_words.then(|| part.name()))?;
        Some((over.find_bar().placed.place(part)?, says))
    });
    let bar = over.find_bar_mut();
    bar.tip = None;
    if let Some((place, says)) = tip {
        bar.rest_on(place, Text::message(says));
    }
}

/// Does what `part` does.
fn press(over: &mut impl Searchable, cx: &mut EventCx<'_>, part: Part) {
    cx.relayout();
    if let Some(reason) = unavailable(over, &over.tally(), part) {
        cx.announce(Text::message(reason));
        return;
    }
    let bar = over.find_bar_mut();
    match part {
        Part::Case => bar.query.case ^= true,
        Part::Whole => bar.query.whole ^= true,
        Part::Pattern => bar.query.pattern ^= true,
        Part::Previous => find_next(over, cx, false),
        Part::Next => find_next(over, cx, true),
        Part::Close => close(over, cx),
        Part::Words | Part::With | Part::Line => give_keyboard(over, cx, Some(part)),
        Part::Within | Part::Changes | Part::Replace | Part::ReplaceAll | Part::Go => {
            over.press_own(cx, part);
        }
    }
    if part.is_switch() {
        words_changed(over);
    }
}
