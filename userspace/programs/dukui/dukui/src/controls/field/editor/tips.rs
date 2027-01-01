// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an editor says of the place the person rests on: the diagnostics
//! there, with their fixes, and what the app says of the word. The window
//! shows it on a hover card (`host::tips`), which it asks the editor for as
//! [`AnyWidget::part_card`](crate::widget::AnyWidget::part_card): after a
//! rest of the pointer or of the cursor, or at once for Show Details. When
//! no card comes, look at `EditorWidget::rest_on`; when an old one stays, at
//! what calls `leave`.

use std::ops::Range;
use std::rc::Rc;

use dukui_render::geometry::{Point, Rect};

use super::about::AboutAsk;
use super::widget::EditorWidget;
use crate::controls::divider;
use crate::element::{Element, IntoElement, Node};
use crate::standard::Standard;
use crate::widget::EventCx;
use crate::{Text, col, text};

/// The place the person rests on.
pub(super) struct Rest {
    /// The byte the app is asked about.
    at: usize,
    /// The word there, or the diagnostic.
    range: Range<usize>,
    /// Where it is in the control.
    place: Rect,
    /// The diagnostics there.
    problems: Vec<usize>,
    /// The app's signs of the line, where the person asked what is said
    /// there or rests on them.
    signs: Vec<usize>,
    /// Whether the app still has to say what it knows of it.
    asking: bool,
    /// Whether the person asked for the card, and hears when there is none.
    asked_for: bool,
    /// Whether the pointer rests on it, not the cursor.
    by_pointer: bool,
    /// Whether the pointer has left the control since, perhaps
    /// for the card.
    left: bool,
    /// The name of the character there, when it does not show.
    hidden: Option<Text>,
    /// The card, when there is something to say.
    card: Option<Rc<Node>>,
}

/// What rests on a place.
#[derive(Clone, Copy, PartialEq)]
enum Why {
    Pointer,
    Cursor,
    /// The cursor, as the person asked what is said there.
    Asked,
}

impl EditorWidget {
    /// Rests the pointer on what is at `point` of the control.
    pub(super) fn point_at(&mut self, point: Point) {
        let on = self.input.over(point);
        match on {
            Some((at, place)) => self.rest_on(at, place, Why::Pointer),
            None => self.leave(),
        }
    }

    /// Rests the cursor on the place it is at.
    pub(super) fn rest_at_cursor(&mut self, asked_for: bool) {
        let at = self.input.editing.selections()[0].head;
        let why = if asked_for { Why::Asked } else { Why::Cursor };
        self.rest_on(at, self.input.caret_place(), why);
    }

    /// Rests on the byte `at`, whose letter is at `place` of the control.
    fn rest_on(&mut self, at: usize, place: Rect, why: Why) {
        let (asked_for, by_pointer) = (why == Why::Asked, why == Why::Pointer);
        let Some(code) = &self.kind.code else { return };
        let word = self.input.word_at(&self.work, at);
        let hidden = self.hidden_at(at);
        if let Some(rest) = &mut self.rest
            && rest.range == word
            && rest.hidden == hidden
            && !asked_for
        {
            rest.left = false;
            return;
        }
        let problems = self.problems_at(at);
        let asking = code.about.is_some();
        let place = self.input.place_of(&word, place);
        let signs = if asked_for {
            self.signs(&self.work.paragraph(at.min(self.work.len()))).0
        } else {
            Vec::new()
        };
        let mut rest = Rest {
            signs,
            at,
            range: word,
            place,
            problems,
            hidden,
            asking,
            asked_for,
            by_pointer,
            left: false,
            card: None,
        };
        rest.card = self.card_of(&rest, None);
        self.rest = Some(rest);
    }

    /// Rests the pointer on the signs beside `line`, which show at `place`.
    pub(super) fn rest_on_signs(&mut self, line: &Range<usize>, place: Rect) {
        if let Some(rest) = &mut self.rest
            && rest.range == *line
            && rest.place == place
        {
            rest.left = false;
            return;
        }
        let (signs, problems) = self.signs(line);
        let mut rest = Rest {
            at: line.start,
            range: line.clone(),
            place,
            problems,
            signs,
            hidden: None,
            asking: false,
            asked_for: false,
            by_pointer: true,
            left: false,
            card: None,
        };
        rest.card = self.card_of(&rest, None);
        self.rest = Some(rest);
    }

    /// Rests the pointer on a part of the control at `place`, of which
    /// `says` is all there is to say.
    pub(super) fn rest_on_words(&mut self, place: Rect, says: Text) {
        self.rest = Some(Rest {
            at: 0,
            range: 0..0,
            place,
            problems: Vec::new(),
            signs: Vec::new(),
            hidden: None,
            asking: false,
            asked_for: false,
            by_pointer: true,
            left: false,
            card: Some(IntoElement::<()>::into_element(text(says)).node),
        });
    }

    /// The pointer left the control: what it rested on is only its card's
    /// now. The cursor's rest is not the pointer's to end.
    pub(super) fn pointer_left(&mut self) {
        if let Some(rest) = &mut self.rest {
            rest.left = rest.by_pointer;
        }
    }

    /// Rests on nothing.
    pub(super) fn leave(&mut self) {
        self.rest = None;
    }

    /// The diagnostics the byte `at` is in or at an edge of.
    fn problems_at(&self, at: usize) -> Vec<usize> {
        self.marks.problems.touching(&(at..at)).iter().map(|mark| mark.what.number).collect()
    }

    /// What there is to say of `rest`, with what the app says of it.
    fn card_of(&self, rest: &Rest, about: Option<Rc<Node>>) -> Option<Rc<Node>> {
        let problems = self.kind.code.as_ref().and_then(|code| code.problems.as_ref());
        let mut parts = problems.map_or_else(Vec::new, |problems| problems.card(&rest.problems));
        let named = rest.hidden.clone();
        parts.extend(named.map(|says| IntoElement::<()>::into_element(text(says)).node));
        parts.extend(about);
        if let Some(signs) = self.kind.code.as_ref().and_then(|code| code.signs.as_ref()) {
            parts.extend(rest.signs.iter().map(|sign| signs.card(*sign)));
        }
        if parts.is_empty() {
            return None;
        }
        let mut lines: Vec<Element<()>> = Vec::new();
        for part in parts {
            if !lines.is_empty() {
                lines.push(divider().into_element());
            }
            lines.push(Element::from_rc(part));
        }
        Some(col(lines).into_element().node)
    }

    pub(super) fn about_asked(&self) -> Option<AboutAsk> {
        let source = self.kind.code.as_ref()?.about.as_ref()?;
        let rest = self.rest.as_ref().filter(|rest| rest.asking)?;
        Some(AboutAsk { source: Rc::clone(source), at: rest.at })
    }

    /// Takes what the app says of the place rested on, and gives what to
    /// tell the reader.
    pub(super) fn about_given(&mut self, about: Option<Rc<Node>>) -> Vec<Text> {
        let Some(mut rest) = self.rest.take() else { return Vec::new() };
        rest.asking = false;
        if about.is_some() {
            rest.card = self.card_of(&rest, about);
        }
        let silent = rest.asked_for && rest.card.is_none();
        self.rest = Some(rest);
        if silent { vec![Text::message("dukui-editor-nothing-here")] } else { Vec::new() }
    }

    /// The card of the place rested on, and the place; one the pointer has
    /// left is given only while the pointer may be `on_card`.
    pub(super) fn resting_card(&self, on_card: bool) -> Option<(Rc<Node>, Rect)> {
        let shows = |rest: &&Rest| !rest.asking && (on_card || !rest.left);
        let rest = self.rest.as_ref().filter(shows)?;
        Some((Rc::clone(rest.card.as_ref()?), rest.place))
    }

    /// Goes to the next diagnostic after the cursor, or the one before it,
    /// and round again past the last.
    pub(super) fn go_to_problem(&mut self, cx: &mut EventCx<'_>, standard: Standard) {
        let all = self.marks.problems.all();
        if all.is_empty() {
            cx.announce(Text::message("dukui-editor-no-problems"));
            return;
        }
        let head = self.input.editing.selections()[0].head;
        let at = if standard == Standard::NextProblem {
            all.partition_point(|mark| mark.range.start <= head) % all.len()
        } else {
            let before = all.partition_point(|mark| mark.range.start < head);
            before.checked_sub(1).unwrap_or(all.len() - 1)
        };
        let start = all[at].range.start;
        self.inside.clear();
        self.input.choose(&(start..start), &self.work);
        cx.relayout();
        self.moved_into(cx);
        self.rest_at_cursor(false);
    }

    /// Says the diagnostics the cursor came into.
    pub(super) fn moved_into(&mut self, cx: &mut EventCx<'_>) {
        let Some(problems) = self.kind.code.as_ref().and_then(|code| code.problems.as_ref()) else {
            return;
        };
        let now = self.problems_at(self.input.editing.selections()[0].head);
        for number in now.iter().filter(|number| !self.inside.contains(number)) {
            cx.announce(problems.said(*number));
        }
        self.inside = now;
    }
}
