// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is inside a file as it is drawn in the window of a preview and in
//! the pane of a window of files: its text with colors, what an archive
//! holds, and what a folder sums up to.

use std::ops::Range;

use dukui::prelude::*;
use dukui::style::NamedColor;
use dukui::time::Date;
use dukui::{Edit, TextAlign, TextStyle, Weight, icon, text_editor};
use file_kit::kinds::Class;
use file_kit::list;
use file_kit::names::{self, Units};
use file_work::inside::{Colored, Holds, Nothing, What};
use file_work::plan::Moment;

use super::peek::{OnPeek, Peek, Peeks, Seen};
use super::shelves::Shelf;
use crate::look::sized;
use crate::words;

/// How far each folder of an archive moves what is in it in, in points.
const STEP: f64 = 18.0;
/// How large the icon of a row is, in points.
const ICON: f64 = 16.0;
/// How wide the day of a row is, in points.
const DAY: f64 = 128.0;
/// And its size.
const SIZE: f64 = 64.0;

/// The text of what `peek` looks at, if it is one, with its colors; `front`
/// is selected. A reader hears it as the text of `name`.
pub fn text_of<T: Peeks>(
    peek: &Peek,
    name: Text,
    front: Option<Range<usize>>,
) -> Option<Element<T::Command>>
where
    T::Command: SetsValue<Edit>,
{
    let said = peek.inside()?.text.as_ref()?;
    let editor = text_editor(peek.text(), |edit| T::peeked(OnPeek::Read(edit)));
    let editor = editor.read_only(true).flat().colored(colors(said)).chosen(front);
    let editor = if said.code { editor.mono() } else { editor };
    let editor = editor.accessible_name(name);
    let end = said.more.then(|| {
        quiet(t!("atlas-preview-text-more")).padding(Inset::vertical(4.0).horizontal(12.0))
    });
    let editor = editor.width(Length::Fill).height(Length::Fill);
    // The bar at its end stays at the edge.
    let inset = Inset::default().top(5.0).start(8.0);
    Some(whole(editor.padding(inset), end))
}

/// What is inside, over the line that says at its `end` that there is more:
/// it takes all the room that it is given, also without such a line.
fn whole<C: Commands>(inside: Element<C>, end: Option<Element<C>>) -> Element<C> {
    let inside = inside.width(Length::Fill).height(Length::Fill);
    col![inside, end].spacing(0.0).width(Length::Fill).height(Length::Fill)
}

/// The colors of the parts of `text`.
fn colors(text: &Colored) -> impl Iterator<Item = (Range<usize>, Token)> {
    text.parts.iter().filter_map(|part| {
        let range = part.start as usize..part.end as usize;
        color(part.what).map(|color| (range, color))
    })
}

/// The color of a part that is `what`; none for the color of text.
fn color(what: What) -> Option<Token> {
    Some(match what {
        What::Keyword => Token::Label(NamedColor::Orange),
        What::Type => Token::Label(NamedColor::Teal),
        What::Function => Token::Label(NamedColor::Blue),
        What::Name | What::Code => Token::Label(NamedColor::Mint),
        What::Text => Token::Label(NamedColor::Green),
        What::Number => Token::Label(NamedColor::Purple),
        What::Directive => Token::Label(NamedColor::Pink),
        What::Comment => Token::Muted,
        What::Heading => Token::Instruction,
        What::Link => Token::Link,
        What::Added => Token::Ok,
        What::Removed => Token::Bad,
        What::Strong | What::Emphasis => return None,
    })
}

/// What the archive holds that `peek` looks at, if it is one: a row for
/// each file and folder, in sizes of `units`.
pub fn holds<T: Peeks>(
    peek: &Peek,
    name: Text,
    now: DateTime,
    units: Units,
) -> Option<Element<T::Command>> {
    let of = peek.inside()?.holds?;
    let rows = dukui::list(
        |looks: &T| looks.peek().shelves().map(|(at, _)| at).collect::<Vec<_>>(),
        move |looks: &T, at: &usize| match looks.peek().shelf(*at) {
            Some(shelf) => row_of(shelf, now, units),
            None => Element::empty(),
        },
    );
    let rows = rows.row_name(|looks: &T, at: &usize| {
        looks.peek().shelf(*at).map_or_else(words::none, |shelf| Text::data(&shelf.name))
    });
    let listed = peek.inside()?.names.len() as u64;
    let left = of.things.saturating_sub(listed);
    let end = (left > 0).then(|| {
        quiet(t!("atlas-preview-holds-more", count = left))
            .padding(Inset::vertical(4.0).horizontal(12.0))
    });
    Some(whole(rows.accessible_name(name), end))
}

fn row_of<C: Commands>(shelf: &Shelf, now: DateTime, units: Units) -> Element<C> {
    let name = text(Text::data(&names::shown(&shelf.name))).single_line().width(Length::Fill);
    let day = shelf.changed.map(|at| names::day(names::instant(Moment(at, 0)).date(), now.date()));
    let size = shelf.size.map(|bytes| names::size(bytes, units));
    let said = |words: Option<Text>, wide: f64| {
        let words = text(words.unwrap_or_else(words::none)).caption().single_line();
        words.text_align(TextAlign::End).width(Length::Fixed(wide))
    };
    let line = row![
        sized(icon::decorative(shelf.kind.icon()), ICON),
        name.shrink_priority(1),
        said(day, DAY),
        said(size, SIZE),
    ];
    let start = 10.0 + STEP * shelf.depth as f64;
    let inset = Inset::vertical(3.0).horizontal(start).end(10.0);
    line.spacing(Space::Related).align(Align::Center).padding(inset)
}

/// A line that says less than what it is beside.
pub fn quiet<C: Commands>(words: Text) -> Element<C> {
    text(words).color(Token::Muted).into_element()
}

/// A name, as it stands over what is said of it.
pub fn strong<C: Commands>(name: Text) -> Element<C> {
    text(name).style(TextStyle::body().weight(Weight::Semibold)).max_lines(3).into_element()
}

/// Facts, each with what it is of, one under the other.
pub fn facts<C: Commands>(facts: Vec<(Text, Text)>) -> Element<C> {
    dukui::facts(facts.into_iter().map(|(label, value)| (label, text(value).max_lines(2))))
        .into_element()
}

/// How much is in the folder that `peek` looks at, and its newest file, as
/// far as that is known.
#[must_use]
pub fn of_folder(peek: &Peek, now: DateTime, units: Units) -> Vec<Text> {
    let Seen::Folder { sum: holds, newest: file } = peek.seen() else { return Vec::new() };
    let newest =
        file.as_ref().map(|(name, at)| newest(name, names::instant(*at).date(), now.date()));
    holds.map(|holds| sum(holds, units)).into_iter().chain(newest).collect()
}

/// How much is in a folder: "1.8 GB, 412 items", as far as it is counted.
fn sum(sum: list::Inside, units: Units) -> Text {
    let (size, count) = (names::size(sum.bytes, units), sum.files + sum.folders);
    if sum.whole {
        t!("atlas-preview-sum", size = size, count = count)
    } else {
        t!("atlas-preview-sum-so-far", size = size, count = count)
    }
}

/// The newest file of a folder and its day, as the end of a sentence.
fn newest(name: &str, day: Date, today: Date) -> Text {
    let name = names::shown(name).into_owned();
    // A day to come, by a clock that was wrong, is said as it is.
    match day.days_until(today) {
        0 => t!("atlas-preview-newest-today", name = name),
        1 => t!("atlas-preview-newest-yesterday", name = name),
        _ => t!("atlas-preview-newest", name = name, day = words::plain_day(day, today)),
    }
}

/// How much is in an archive of `bytes` that `holds` this: "8 things, 12 MB,
/// 14 MB unpacked".
#[must_use]
pub fn packed(holds: Holds, bytes: u64, units: Units) -> Text {
    let (size, all) = (names::size(bytes, units), names::size(holds.bytes, units));
    if holds.more {
        t!("atlas-preview-packed-more", count = holds.things, size = size)
    } else {
        t!("atlas-preview-packed", count = holds.things, size = size, all = all)
    }
}

/// Whether a person is told each time that a file is chosen why nothing of
/// it is shown: there is something about this one.
#[must_use]
pub fn is_worth_saying(nothing: Nothing) -> bool {
    !matches!(nothing, Nothing::Unknown | Nothing::Busy)
}

/// Why nothing is shown of a file of the class `class`.
#[must_use]
pub fn why(nothing: Nothing, class: Class) -> Text {
    match nothing {
        // A picture or a document of a kind that is shown, but this one not.
        Nothing::Damaged => t!("atlas-preview-damaged"),
        Nothing::Locked => t!("atlas-preview-locked"),
        Nothing::TooLarge => t!("atlas-preview-too-large"),
        Nothing::Unread => t!("atlas-preview-unread"),
        Nothing::NotHere => t!("atlas-preview-not-here"),
        Nothing::Busy => t!("atlas-preview-busy"),
        Nothing::Unknown if class == Class::Program => t!("atlas-preview-program"),
        Nothing::Unknown => t!("atlas-preview-unknown"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::said;

    #[test]
    fn the_newest_file_of_a_folder_is_said_with_its_day() {
        let today = dukui::system::now().date();
        let newest = |days| said(&newest("plan.md", today.plus_days(days), today));
        assert_eq!(newest(0), "Newest: plan.md, today");
        assert_eq!(newest(-1), "Newest: plan.md, yesterday");
        let day = said(&words::plain_day(today.plus_days(-900), today));
        assert_eq!(newest(-900), format!("Newest: plan.md, {day}"));
    }

    #[test]
    fn what_a_folder_and_an_archive_hold_is_said_as_far_as_it_is_known() {
        let units = Units::default();
        let holds = |whole| list::Inside {
            bytes: 1_800_000_000,
            files: 400,
            folders: 12,
            closed: 0,
            whole,
        };
        assert_eq!(said(&sum(holds(true), units)), "1.8 GB, 412 items");
        assert_eq!(said(&sum(holds(false), units)), "1.8 GB, 412 items so far");
        let archive = |more| Holds { things: 8, bytes: 14_000_000, locked: false, more };
        assert_eq!(
            said(&packed(archive(false), 12_000_000, units)),
            "8 things, 12 MB, 14 MB unpacked"
        );
        assert_eq!(said(&packed(archive(true), 12_000_000, units)), "More than 8 things, 12 MB");
    }
}
