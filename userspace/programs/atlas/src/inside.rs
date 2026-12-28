// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a file says of itself, in words: how large a photo is and with what
//! it was taken, who sings and for how long, how a text begins. It comes
//! from a worker that read the file, and is only ever shown.

use std::time::Duration;

use dukui::format::{self, DurationStyle};
use dukui::prelude::*;
use dukui::time::{Date, Time};
use file_kit::names;
use file_kit::pictures::About;
use file_work::inside::{Fact, Taken};

use crate::words;

/// How much of a text stands in one line, in characters: more than the
/// widest window has room for.
const LINE: usize = 400;

/// The line about `about` under the name of the file: "4032 × 3024 · Pixel
/// 9", "Harbor Lights · 3:42", or how its text begins. None where nothing is
/// known that is worth it.
#[must_use]
pub fn line(about: &About) -> Option<Text> {
    let fact = |is: fn(&Fact) -> bool| about.facts.iter().find(|fact| is(fact)).and_then(value);
    let first = fact(|fact| matches!(fact, Fact::Size { .. } | Fact::Font(_)))
        .or_else(|| fact(|fact| matches!(fact, Fact::Artist(_))))
        .or_else(|| fact(|fact| matches!(fact, Fact::Title(_))));
    let then = fact(|fact| matches!(fact, Fact::Camera(_)))
        .or_else(|| fact(|fact| matches!(fact, Fact::Plays(_))))
        .or_else(|| fact(|fact| matches!(fact, Fact::Pages(_))));
    let facts = [first, then].into_iter().flatten();
    facts.reduce(|first, then| t!("atlas-inside-two", first = first, then = then)).or_else(|| {
        let begins = begins(about.text.as_deref()?);
        (!begins.is_empty()).then(|| Text::data(&begins))
    })
}

/// The start of `text` as one line, in which a box stands for what would
/// turn the words around it or not be seen.
fn begins(text: &str) -> String {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if line.chars().count() > LINE {
            break;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.extend(word.chars().filter(|letter| !letter.is_control()).take(LINE));
    }
    names::shown(&line).into_owned()
}

/// Each of `facts` with what it is of, said on the day `today`.
pub fn pairs(facts: &[Fact], today: Date) -> impl Iterator<Item = (Text, Text)> {
    facts.iter().filter_map(move |fact| {
        let value = match fact {
            Fact::Taken(taken) => when(*taken, today),
            fact => value(fact),
        };
        Some((label(fact), value?))
    })
}

fn label(fact: &Fact) -> Text {
    match fact {
        Fact::Size { .. } => t!("atlas-inside-size"),
        Fact::Taken(_) => t!("atlas-inside-taken"),
        Fact::Place { .. } => t!("atlas-inside-place"),
        Fact::Camera(_) => t!("atlas-inside-camera"),
        Fact::Lens(_) => t!("atlas-inside-lens"),
        Fact::Title(_) => t!("atlas-inside-title"),
        Fact::Author(_) => t!("atlas-inside-author"),
        Fact::Artist(_) => t!("atlas-inside-artist"),
        Fact::Album(_) => t!("atlas-inside-album"),
        Fact::Plays(_) => t!("atlas-inside-plays"),
        Fact::Pages(_) => t!("atlas-inside-pages"),
        Fact::Font(_) => t!("atlas-inside-font"),
    }
}

/// What `fact` says. None for the day of a photo, which is said beside
/// today.
fn value(fact: &Fact) -> Option<Text> {
    Some(match fact {
        Fact::Size { width, height } => {
            t!("atlas-inside-wide-high", width = width.to_string(), height = height.to_string())
        }
        Fact::Taken(_) => return None,
        Fact::Place { latitude, longitude } => place(*latitude, *longitude),
        Fact::Plays(millis) => {
            format::duration(Duration::from_millis(*millis), DurationStyle::Clock)
        }
        Fact::Pages(pages) => t!("atlas-inside-page-count", count = *pages),
        // What others wrote stays in one line, whatever is in it.
        Fact::Camera(_)
        | Fact::Lens(_)
        | Fact::Title(_)
        | Fact::Author(_)
        | Fact::Artist(_)
        | Fact::Album(_)
        | Fact::Font(_) => Text::data(&begins(fact.words()?)),
    })
}

/// "August 3, 7:41 PM", by the camera's clock. None for a day that there
/// never was.
fn when(taken: Taken, today: Date) -> Option<Text> {
    let day = Date::new(taken.year.into(), taken.month, taken.day)?;
    let is_time = taken.hour < 24 && taken.minute < 60;
    let time = is_time.then(|| format::time(Time::new(taken.hour, taken.minute)))?;
    Some(t!("atlas-inside-when", day = words::plain_day(day, today), time = time))
}

/// "48.8584° N, 2.2945° E" for a place in millionths of a degree.
fn place(latitude: i32, longitude: i32) -> Text {
    let degrees = |millionths: i32| f64::from(millionths.unsigned_abs()) / 1_000_000.0;
    let (north, east) = (degrees(latitude), degrees(longitude));
    match (latitude >= 0, longitude >= 0) {
        (true, true) => t!("atlas-inside-north-east", north = north, east = east),
        (true, false) => t!("atlas-inside-north-west", north = north, west = east),
        (false, true) => t!("atlas-inside-south-east", south = north, east = east),
        (false, false) => t!("atlas-inside-south-west", south = north, west = east),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::said;

    const TAKEN: Taken = Taken { year: 2026, month: 8, day: 3, hour: 19, minute: 41, second: 7 };

    fn line_of(facts: Vec<Fact>, text: Option<&str>) -> Option<String> {
        line(&About { facts, text: text.map(str::to_owned) }).map(|line| said(&line))
    }

    #[test]
    fn a_line_says_what_is_worth_it_of_each_kind() {
        let photo = vec![
            Fact::Size { width: 4032, height: 3024 },
            Fact::Taken(TAKEN),
            Fact::Camera("Pixel 9".into()),
        ];
        assert_eq!(line_of(photo, None).unwrap(), "4032 × 3024 · Pixel 9");
        let song = vec![
            Fact::Title("Theme".into()),
            Fact::Artist("Harbor Lights".into()),
            Fact::Plays(222_400),
        ];
        assert_eq!(line_of(song, None).unwrap(), "Harbor Lights · 3:42");
        let letter = vec![Fact::Title("Property tax".into()), Fact::Pages(1)];
        assert_eq!(line_of(letter, None).unwrap(), "Property tax · 1 page");
        let notes = "\n  Walk Duke at 7.\nBuy more\tkibble.\n";
        assert_eq!(line_of(Vec::new(), Some(notes)).unwrap(), "Walk Duke at 7. Buy more kibble.");
        assert_eq!(line_of(vec![Fact::Taken(TAKEN)], Some(" \n")), None);
    }

    #[test]
    fn what_others_wrote_stays_one_line_of_a_length() {
        let fact = Fact::Artist("Harbor\nLights\u{7}".into());
        assert_eq!(line_of(vec![fact], None).unwrap(), "Harbor Lights");
        let long = "word ".repeat(10_000);
        assert!(line_of(Vec::new(), Some(&long)).unwrap().len() < 2 * LINE);
        let one = "x".repeat(10_000);
        assert_eq!(line_of(Vec::new(), Some(&one)).unwrap().len(), LINE);
    }

    #[test]
    fn what_others_wrote_turns_no_words_around() {
        let fact = Fact::Title("Theme\u{202e}\u{200b}".into());
        assert_eq!(line_of(vec![fact], None).unwrap(), "Theme□□");
        assert_eq!(line_of(Vec::new(), Some("a\u{2067}b")).unwrap(), "a□b");
    }

    #[test]
    fn each_fact_says_what_it_is_of() {
        let today = Date::new(2026, 12, 24).unwrap();
        let facts = [
            Fact::Taken(TAKEN),
            Fact::Taken(Taken { month: 13, ..TAKEN }),
            Fact::Place { latitude: 48_858_400, longitude: -2_294_500 },
        ];
        let said: Vec<_> =
            pairs(&facts, today).map(|(label, value)| (said(&label), said(&value))).collect();
        let expected = [("Taken", "August 3, 19:41"), ("Place", "48.8584° N, 2.2945° W")];
        assert_eq!(said, expected.map(|(label, value)| (label.to_owned(), value.to_owned())));
    }
}
