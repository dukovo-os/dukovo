// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules for what a worker says. One that does not keep to them is
//! broken, or no longer its own master: nothing of its answer is used.
//!
//! What passes is safe to hand on as it is: a program that shows it need
//! not ask whether a part of a text lies within the text, or whether the
//! pixels are as many as the picture says.

use file_work::inside::{Colored, Fact, LINES_MAX, NAMES_MAX, Name, PARTS_MAX, Part, Picture};
use file_work::inside::{Preview, TEXT_MAX, Taken, WORD_MAX};
use file_work::said::Group;

/// The longest name of a thing in an archive, with its folders, in bytes:
/// what a path on Radix may have.
pub const PATH_MAX: usize = 4096;

/// How many bytes of pixels follow for `picture`, which was asked for with
/// no side longer than `side`. None if it is no such picture.
#[must_use]
pub fn picture(picture: &Picture, side: u32) -> Option<usize> {
    picture.bytes().filter(|_| picture.width <= side && picture.height <= side)
}

/// Whether `preview` may be shown, asked for with a picture of `side`.
#[must_use]
pub fn preview(preview: &Preview, side: u32) -> bool {
    let facts = &preview.facts;
    let once = |fact: &Fact| {
        let like = |other: &&Fact| std::mem::discriminant(*other) == std::mem::discriminant(fact);
        facts.iter().filter(like).count() == 1
    };
    facts.iter().all(|fact| once(fact) && self::fact(fact))
        && preview.picture.as_ref().is_none_or(|it| picture(it, side).is_some())
        && preview.text.as_ref().is_none_or(text)
}

fn fact(fact: &Fact) -> bool {
    match fact {
        Fact::Size { width, height } => *width > 0 && *height > 0,
        Fact::Taken(taken) => is_a_time(*taken),
        Fact::Place { latitude, longitude } => {
            (-90_000_000..=90_000_000).contains(latitude)
                && (-180_000_000..=180_000_000).contains(longitude)
        }
        Fact::Plays(_) | Fact::Pages(_) => true,
        words => words.words().is_some_and(|words| word(words) && !words.trim().is_empty()),
    }
}

/// Whether `word` is short, and one line without anything that is no
/// letter: a line's end or an escape in a title could look like something
/// that the program says itself.
#[must_use]
pub fn word(word: &str) -> bool {
    word.len() <= WORD_MAX && !word.contains(char::is_control)
}

/// Whether a calendar and a clock can show it.
#[must_use]
pub fn is_a_time(taken: Taken) -> bool {
    let is_leap = |year: u16| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let days = match taken.month {
        2 => 28 + u8::from(is_leap(taken.year)),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    (1..=9999).contains(&taken.year)
        && (1..=days).contains(&taken.day)
        && taken.hour < 24
        && taken.minute < 60
        // A leap second.
        && taken.second <= 60
}

fn text(colored: &Colored) -> bool {
    let Colored { text, parts, .. } = colored;
    let mut before = 0;
    let mut follows = |part: &Part| {
        let (start, end) = (part.start as usize, part.end as usize);
        let is_next = before <= start && start < end;
        before = end;
        // Within the text too, or it would be no boundary there.
        is_next && text.is_char_boundary(start) && text.is_char_boundary(end)
    };
    text.len() <= TEXT_MAX
        && text.lines().count() <= LINES_MAX
        && !text.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t'))
        && parts.len() <= PARTS_MAX
        && parts.iter().all(&mut follows)
}

/// Whether `group` may follow `before` names of an archive's.
#[must_use]
pub fn names(group: &Group<Name>, before: usize) -> bool {
    let name = |name: &Name| {
        name.path.len() <= PATH_MAX
            && !name.path.is_empty()
            && !name.path.contains(char::is_control)
    };
    // One without names would go on for ever.
    !group.rows.is_empty() && before + group.rows.len() <= NAMES_MAX && group.rows.iter().all(name)
}

/// Mends `pixels` whose colors are more than their alpha lets them be, for
/// which a renderer has no meaning.
pub fn mend(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = *pixel;
        *pixel = [red.min(alpha), green.min(alpha), blue.min(alpha), alpha];
    }
}

#[cfg(test)]
mod tests {
    use file_work::inside::{Colored, Fact, Kind, LINES_MAX, NAMES_MAX, Name, PARTS_MAX, Part};
    use file_work::inside::{Picture, Preview, SIDE_MAX, TEXT_MAX, Taken, WORD_MAX, What};
    use file_work::said::Group;

    use super::{PATH_MAX, mend, names, picture, preview};

    #[test]
    fn a_picture_is_no_larger_than_asked() {
        let of = |width, height| Picture { width, height, frames: vec![] };
        assert_eq!(picture(&of(256, 100), 256), Some(256 * 100 * 4));
        assert_eq!(picture(&of(257, 100), 256), None);
        assert_eq!(picture(&of(100, 257), 256), None);
        assert_eq!(picture(&of(0, 0), 256), None);
        assert_eq!(picture(&of(SIDE_MAX + 1, 1), u32::MAX), None);
    }

    fn with(facts: Vec<Fact>) -> bool {
        preview(&Preview { facts, ..Preview::default() }, 256)
    }

    #[test]
    fn a_fact_is_said_once_and_can_be_true() {
        let taken = Taken { year: 2024, month: 2, day: 29, hour: 23, minute: 59, second: 59 };
        let place = |latitude, longitude| Fact::Place { latitude, longitude };
        let title = |title: &str| Fact::Title(title.into());
        for good in [
            vec![],
            vec![Fact::Size { width: 1, height: 1 }, Fact::Taken(taken), title("Straße 7")],
            vec![place(-90_000_000, 180_000_000), title(&"x".repeat(WORD_MAX))],
        ] {
            assert!(with(good.clone()), "{good:?}");
        }
        for bad in [
            vec![title("a"), title("b")],
            vec![title("")],
            vec![title("  ")],
            vec![title("a\u{1b}[31mb")],
            vec![title("a\nb")],
            vec![title(&"x".repeat(WORD_MAX + 1))],
            vec![Fact::Size { width: 0, height: 1 }],
            vec![Fact::Taken(Taken { year: 2025, ..taken })],
            vec![Fact::Taken(Taken { month: 13, day: 1, ..taken })],
            vec![Fact::Taken(Taken { month: 0, ..taken })],
            vec![Fact::Taken(Taken { hour: 24, ..taken })],
            vec![Fact::Taken(Taken { day: 0, ..taken })],
            vec![place(90_000_001, 0)],
            vec![place(0, i32::MIN)],
        ] {
            assert!(!with(bad.clone()), "{bad:?}");
        }
    }

    fn colored(text: &str, parts: &[(u32, u32)]) -> bool {
        let parts = parts.iter().map(|&(start, end)| Part { start, end, what: What::Keyword });
        let text = Colored { text: text.into(), parts: parts.collect(), ..Colored::default() };
        preview(&Preview { text: Some(text), ..Preview::default() }, 256)
    }

    #[test]
    fn the_parts_of_a_text_lie_in_it_one_after_the_other() {
        assert!(colored("fn ä()\n\tx", &[(0, 2), (3, 5), (5, 6)]));
        for parts in [
            &[(0, 0)][..],
            &[(2, 0)],
            &[(3, 4)],
            &[(4, 5)],
            &[(0, 2), (1, 3)],
            &[(3, 5), (0, 2)],
            &[(0, 100)],
            &[(100, 101)],
            &[(0, u32::MAX)],
        ] {
            assert!(!colored("fn ä()\n\tx", parts), "{parts:?}");
        }
        let text = "x".repeat(PARTS_MAX + 1);
        let parts: Vec<(u32, u32)> = (0..).zip(1..).take(PARTS_MAX + 1).collect();
        assert!(colored(&text, &parts[1..]) && !colored(&text, &parts));
    }

    #[test]
    fn a_text_is_as_short_as_asked_and_plain() {
        assert!(colored(&"x\n".repeat(LINES_MAX), &[]));
        assert!(!colored(&"x\n".repeat(LINES_MAX + 1), &[]));
        assert!(colored(&"x".repeat(TEXT_MAX), &[]));
        assert!(!colored(&"x".repeat(TEXT_MAX + 1), &[]));
        assert!(!colored("a\u{1b}b", &[]));
        assert!(!colored("a\0", &[]));
    }

    #[test]
    fn an_archive_names_only_so_many_and_no_nonsense() {
        let group = |path: &str, count| {
            let name = Name { path: path.into(), kind: Kind::File, size: None, changed: None };
            Group { rows: vec![name; count], more: true }
        };
        assert!(names(&group("../a", 2), NAMES_MAX - 2), "where it leads is not asked here");
        assert!(!names(&group("a", 2), NAMES_MAX - 1));
        assert!(!names(&group("a", 0), 0));
        assert!(!names(&group("", 1), 0));
        assert!(!names(&group("a\nb", 1), 0));
        assert!(!names(&group(&"a".repeat(PATH_MAX + 1), 1), 0));
    }

    #[test]
    fn no_color_is_more_than_its_alpha() {
        let mut pixels = [9, 8, 7, 8, 1, 2, 3, 255, 1, 1, 1, 0];
        mend(&mut pixels);
        assert_eq!(pixels, [8, 8, 7, 8, 1, 2, 3, 255, 0, 0, 0, 0]);
    }
}
