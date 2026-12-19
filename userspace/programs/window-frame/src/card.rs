// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card windowd shows when a program proposes a shortcut that works
//! while another program is in front (ADR 1087).
//!
//! A card is a box in the look of the other boxes windowd shows
//! ([`crate::panel`]): a strip with windowd's mark, which says that
//! the card is windowd's and no program's, the name of the program, what
//! it asks for, the command's label and the key, and the person's
//! choices as buttons. While the person picks another key the card says
//! so and offers to go back. [`place`] says how large the card is and
//! where each button lies, from the card's own top left corner; [`draw`]
//! draws it. What a choice does is windowd's to know.
//!
//! Every text a program gave (its name, the label, the key) is plain
//! data: it is written as it is, cut where it does not fit, and never
//! read for anything.

use crate::canvas::{Canvas, Rect, all_round};
use crate::draw::shield;
use crate::letters::{Face, Letters, middle, words};
use crate::panel::boxed;
use crate::theme::Theme;

/// What the card is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The person is asked to allow the key, change it or refuse.
    Ask,
    /// The person is asked to press the key they want.
    Press,
}

/// What a button of the card does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The program has the key.
    Allow,
    /// The next chord the person presses is the key.
    ChangeKey,
    /// The program has no shortcut for the command.
    Refuse,
    /// The card asks again with the key it had.
    Back,
}

/// What a card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card<'a> {
    /// What the person is asked.
    pub step: Step,
    /// The name of the program that proposes the shortcut.
    pub app: &'a str,
    /// The label of the command.
    pub label: &'a str,
    /// The key as the person reads it: `Ctrl+Alt+Space`.
    pub key: &'a str,
    /// What is wrong with the key the person pressed last, if
    /// anything.
    pub note: Option<&'a str>,
}

/// The mark in the card's strip.
const MARK: &str = "Dukovo";

/// What the card says of what the program asks for.
const ASKS: &str = "asks for a shortcut that works in every window:";

/// What it says while the person picks another key.
const PRESS: &str = "Press the keys you want for:";

/// The words on each button.
const fn button(choice: Choice) -> &'static str {
    match choice {
        Choice::Allow => "Allow",
        Choice::ChangeKey => "Change key",
        Choice::Refuse => "Don't allow",
        Choice::Back => "Back",
    }
}

/// The buttons a step has, in the order they stand.
fn choices(step: Step) -> &'static [Choice] {
    match step {
        Step::Ask => &[Choice::Allow, Choice::ChangeKey, Choice::Refuse],
        Step::Press => &[Choice::Back, Choice::Refuse],
    }
}

/// How large a card is, and where its buttons are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The card's width and height.
    pub size: (i32, i32),
    /// Each button's rectangle.
    pub buttons: Vec<(Choice, Rect)>,
}

impl Placed {
    /// The button the point (`x`, `y`) is in, if any.
    pub fn button_at(&self, x: i32, y: i32) -> Option<Choice> {
        self.buttons.iter().find(|(_, rect)| rect.contains(x, y)).map(|(choice, _)| *choice)
    }
}

/// The room a card's words have, and the rows of each part of it.
struct Sizes {
    edge: i32,
    /// The card's width.
    across: i32,
    /// The width of each button, which is the widest one's.
    button: i32,
    room: i32,
    /// The strip that holds the mark.
    strip: i32,
    /// The rows between the card's lines.
    gap: i32,
    /// How many rows a line of the card's words takes.
    line: i32,
}

impl Sizes {
    fn of(theme: &Theme, letters: &dyn Letters, step: Step) -> Sizes {
        let panel = &theme.panel;
        let edge = theme.hairline + panel.padding;
        let steps = choices(step);
        let face = theme.text.body_face();
        let wide = steps.iter().map(|choice| letters.width(face, button(*choice))).max();
        let button = wide.unwrap_or(0) + 2 * panel.indent;
        // The card is as wide as the buttons need where the desktop's
        // letters are wider than the card's usual width allows.
        let buttons = steps.len() as i32 * (button + panel.padding) - panel.padding;
        let across = panel.list_width.max(buttons + 2 * edge);
        Sizes {
            edge,
            across,
            button,
            room: across - 2 * edge,
            strip: panel.row,
            gap: panel.padding,
            line: letters.rows(theme.text.body_face()).max(letters.rows(theme.text.key_face())),
        }
    }
}

/// The lines of `words` in `face` that fit `room`, each cut where it
/// still does not.
fn wrapped(letters: &dyn Letters, face: Face, room: i32, text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(last) if letters.width(face, &format!("{last} {word}")) <= room => {
                last.push(' ');
                last.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// The card's lines, from the top, each with its face and whether it
/// is a key's.
fn lines(theme: &Theme, letters: &dyn Letters, sizes: &Sizes, card: &Card<'_>) -> Vec<Line> {
    let text = &theme.text;
    let said = if card.step == Step::Ask { ASKS } else { PRESS };
    let mut lines = vec![Line::new(card.app, text.notice_title_face(), Look::Words)];
    let sentence = wrapped(letters, text.body_face(), sizes.room, said);
    lines.extend(sentence.into_iter().map(|line| Line::new(&line, text.body_face(), Look::Words)));
    lines.push(Line::new(card.label, text.notice_title_face(), Look::Words));
    lines.push(Line::new(card.key, text.key_face(), Look::Key));
    if let Some(note) = card.note {
        let wrapped = wrapped(letters, text.body_face(), sizes.room, note);
        lines
            .extend(wrapped.into_iter().map(|line| Line::new(&line, text.body_face(), Look::Note)));
    }
    lines
}

/// One line of a card.
#[derive(Debug)]
struct Line {
    words: String,
    face: Face,
    look: Look,
}

impl Line {
    fn new(words: &str, face: Face, look: Look) -> Line {
        Line { words: words.to_owned(), face, look }
    }
}

/// How a line is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Words,
    Key,
    Note,
}

/// Places `card`, whose words are written in `letters`.
pub fn place(theme: &Theme, letters: &dyn Letters, card: &Card<'_>) -> Placed {
    let panel = &theme.panel;
    let sizes = Sizes::of(theme, letters, card.step);
    let body = lines(theme, letters, &sizes, card).len() as i32;
    let top = sizes.edge + sizes.strip + theme.hairline + sizes.gap + body * sizes.line;
    let mut left = sizes.edge;
    let buttons = choices(card.step)
        .iter()
        .map(|choice| {
            let rect = Rect::new(left, top + sizes.gap, sizes.button, panel.row);
            left += sizes.button + panel.padding;
            (*choice, rect)
        })
        .collect();
    Placed { size: (sizes.across, top + sizes.gap + panel.row + sizes.edge), buttons }
}

/// Draws `card`, with the button `hot` shown as the one the pointer is
/// on, where it lies in `canvas`, its words written in `letters`. What
/// the canvas held is gone.
pub fn draw(
    theme: &Theme,
    letters: &dyn Letters,
    card: &Card<'_>,
    hot: Option<Choice>,
    canvas: &mut Canvas<'_>,
) {
    let (panel, hairline) = (&theme.panel, theme.hairline);
    let sizes = Sizes::of(theme, letters, card.step);
    let placed = place(theme, letters, card);
    let around = Rect::new(0, 0, placed.size.0, placed.size.1);
    boxed(theme, around, canvas);
    let strip = Rect::new(sizes.edge, sizes.edge, sizes.room, sizes.strip);
    let side = theme.icon_side;
    shield(canvas, theme, (strip.x, strip.y + (strip.h - side) / 2), true);
    let mark = theme.text.notice_title_face();
    let at = (strip.x + side + panel.padding, middle(letters, mark, strip.y, strip.h));
    words(canvas, letters, at, sizes.room - side, mark, MARK, panel.words, None);
    let rule = Rect::new(strip.x, strip.y + strip.h, sizes.room, hairline);
    canvas.fill(rule, panel.rule);
    let mut row = rule.y + hairline + sizes.gap;
    for line in lines(theme, letters, &sizes, card) {
        let colour = match line.look {
            Look::Words => panel.words,
            Look::Key => panel.key,
            Look::Note => panel.words_off,
        };
        words(canvas, letters, (sizes.edge, row), sizes.room, line.face, &line.words, colour, None);
        row += sizes.line;
    }
    for (choice, rect) in &placed.buttons {
        let lit = hot == Some(*choice);
        let (line, fill, colour) = if lit {
            (panel.chosen_line, panel.chosen, panel.chosen_words)
        } else {
            (panel.target_line, panel.target, panel.words)
        };
        canvas.round(*rect, all_round(panel.row_radius), |_| line);
        canvas.round(rect.grown(-hairline), all_round(panel.row_radius - hairline), |_| fill);
        let face = theme.text.body_face();
        let wide = letters.width(face, button(*choice));
        let at = (rect.x + (rect.w - wide) / 2, middle(letters, face, rect.y, rect.h));
        words(canvas, letters, at, rect.w, face, button(*choice), colour, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::letters::Fixed;

    fn asking() -> Card<'static> {
        Card { step: Step::Ask, app: "Notes", label: "Quick note", key: "Ctrl+Alt+N", note: None }
    }

    fn placed(card: &Card<'_>) -> Placed {
        place(&Theme::basic(), &Fixed::new(), card)
    }

    #[test]
    fn the_card_asks_with_three_buttons_in_a_row_under_its_words() {
        let placed = placed(&asking());
        let choices: Vec<Choice> = placed.buttons.iter().map(|(choice, _)| *choice).collect();
        assert_eq!(choices, [Choice::Allow, Choice::ChangeKey, Choice::Refuse]);
        let rects: Vec<Rect> = placed.buttons.iter().map(|(_, rect)| *rect).collect();
        assert!(rects.windows(2).all(|pair| pair[0].right() < pair[1].x));
        assert!(rects.iter().all(|rect| rect.y == rects[0].y && rect.bottom() < placed.size.1));
        assert!(rects.iter().all(|rect| rect.right() <= placed.size.0));
    }

    #[test]
    fn a_button_is_found_by_a_point_in_it_and_nowhere_else() {
        let placed = placed(&asking());
        let (choice, rect) = placed.buttons[1];
        assert_eq!(choice, Choice::ChangeKey);
        assert_eq!(placed.button_at(rect.x + 1, rect.y + 1), Some(Choice::ChangeKey));
        // The room between two buttons is no button.
        assert_eq!(placed.button_at(rect.x - 1, rect.y + 1), None);
        assert_eq!(placed.button_at(0, 0), None);
    }

    #[test]
    fn while_the_person_picks_a_key_the_buttons_go_back_or_refuse() {
        let card = Card { step: Step::Press, ..asking() };
        let placed = placed(&card);
        let choices: Vec<Choice> = placed.buttons.iter().map(|(choice, _)| *choice).collect();
        assert_eq!(choices, [Choice::Back, Choice::Refuse]);
    }

    #[test]
    fn a_note_makes_the_card_taller_by_its_lines() {
        let plain = placed(&asking());
        let card = Card { note: Some("Super+D is kept by the desktop."), ..asking() };
        let noted = placed(&card);
        assert!(noted.size.1 > plain.size.1);
        assert_eq!(noted.size.0, plain.size.0);
    }

    #[test]
    fn words_are_wrapped_where_they_stop_fitting_and_a_long_word_stands_alone() {
        let letters = Fixed::new();
        let face = Theme::basic().text.body_face();
        let wide = letters.width(face, "aaaa bbbb");
        let lines = wrapped(&letters, face, wide, "aaaa bbbb cccc");
        assert_eq!(lines, ["aaaa bbbb", "cccc"]);
        let lines = wrapped(&letters, face, 1, "toolongaword");
        assert_eq!(lines, ["toolongaword"]);
    }

    fn drawn(card: &Card<'_>, hot: Option<Choice>) -> (Rect, Vec<u8>) {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let placed = place(&theme, &letters, card);
        let rect = Rect::new(0, 0, placed.size.0, placed.size.1);
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        draw(&theme, &letters, card, hot, &mut Canvas::over(rect, &mut pixels));
        (rect, pixels)
    }

    #[test]
    fn the_button_under_the_pointer_is_lit_and_the_rest_of_the_card_is_as_it_was() {
        let (rect, plain) = drawn(&asking(), None);
        let (_, lit) = drawn(&asking(), Some(Choice::ChangeKey));
        let button = placed(&asking()).buttons[1].1;
        let differ = |(one, other): (&[u8], &[u8])| one != other;
        let same = plain.as_chunks::<4>().0.iter().zip(lit.as_chunks::<4>().0);
        let moved: Vec<usize> = same
            .enumerate()
            .filter(|(_, (one, other))| differ((&one[..], &other[..])))
            .map(|(index, _)| index)
            .collect();
        assert!(!moved.is_empty());
        assert!(
            moved
                .into_iter()
                .all(|index| { button.contains(index as i32 % rect.w, index as i32 / rect.w) })
        );
    }

    #[test]
    fn the_card_is_drawn_whole_and_clears_what_the_canvas_held() {
        let (rect, pixels) = drawn(&asking(), None);
        assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 255));
        // The corner outside the rounded box is clear.
        assert_eq!(&pixels[..4], &[0; 4]);
        assert_eq!(pixels.len(), Canvas::bytes_of(&rect));
    }
}
