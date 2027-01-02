// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The check of a line written a second way, from what each character is to
//! the eye and to the shell, and held against the first on random lines.

use alloc::string::String;
use alloc::vec::Vec;

use crate::{Line, Refused};

/// How many lines the two are held against.
const LINES: u32 = 100_000;

/// What a character is to the eye.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    /// Seen as it is.
    Seen,
    Space,
    /// Seen as a space, and none for the shell.
    Blank,
    /// The end of a line.
    End,
    /// Never seen.
    Unseen,
    /// A pictograph.
    Picture,
    /// A letter that joins the next one.
    Joining,
    /// Says how the pictograph before it is drawn.
    Look,
    /// Joins what stands on both sides of it.
    Joiner,
    /// Parts the letters on both sides of it.
    Parter,
}

/// The characters that the check looks at, and a few that it does not.
const CHARACTERS: [(char, Is); 32] = [
    ('a', Is::Seen),
    ('1', Is::Seen),
    ('#', Is::Seen),
    ('*', Is::Seen),
    ('$', Is::Seen),
    ('=', Is::Seen),
    ('(', Is::Seen),
    ('é', Is::Seen),
    ('!', Is::Seen),
    ('!', Is::Seen),
    ('^', Is::Seen),
    ('\'', Is::Seen),
    ('\'', Is::Seen),
    ('"', Is::Seen),
    ('"', Is::Seen),
    ('\\', Is::Seen),
    ('\\', Is::Seen),
    (' ', Is::Space),
    (' ', Is::Space),
    (' ', Is::Space),
    ('\u{a0}', Is::Blank),
    ('\u{3000}', Is::Blank),
    ('\n', Is::End),
    ('\u{2029}', Is::End),
    ('\t', Is::Unseen),
    ('\u{202e}', Is::Unseen),
    ('🌊', Is::Picture),
    ('☀', Is::Picture),
    ('ب', Is::Joining),
    ('\u{fe0f}', Is::Look),
    ('\u{200d}', Is::Joiner),
    ('\u{200c}', Is::Parter),
];

/// The verdict on `line`, as [`Line::new`] is to give it.
fn judged(line: &[(char, Is)]) -> Result<(), Refused> {
    let kinds: Vec<Is> = line.iter().map(|&(_, is)| is).collect();
    if kinds.is_empty() {
        Err(Refused::Empty)
    } else if kinds.contains(&Is::End) {
        Err(Refused::Ends)
    } else if !(0..kinds.len()).all(|at| is_seen(&kinds[..at], kinds[at], &kinds[at + 1..])) {
        Err(Refused::Hidden)
    } else if kinds.contains(&Is::Blank)
        || kinds.first() == Some(&Is::Space)
        || kinds.last() == Some(&Is::Space)
        || kinds.windows(3).any(|row| row == [Is::Space; 3])
    {
        Err(Refused::Spaces)
    } else {
        let text: String = line.iter().map(|&(c, _)| c).collect();
        if text.starts_with('^') || unquoted(&text) { Err(Refused::History) } else { Ok(()) }
    }
}

/// Whether the character `is` shows, or what it does, between `before` and
/// `after`.
fn is_seen(before: &[Is], is: Is, after: &[Is]) -> bool {
    let joins = before.last() == Some(&Is::Joining) && after.first() == Some(&Is::Joining);
    match is {
        Is::Unseen => false,
        Is::Look => before.last() == Some(&Is::Picture),
        Is::Parter => joins,
        Is::Joiner => {
            let picture = matches!(before, [.., Is::Picture] | [.., Is::Picture, Is::Look]);
            joins || picture && after.first() == Some(&Is::Picture)
        }
        _ => true,
    }
}

/// Whether the shell looks into its history for some of `text`, which starts
/// outside of quotes.
fn unquoted(text: &str) -> bool {
    let Some((mark, rest)) = next_of(text, &['\'', '"', '\\', '!']) else { return false };
    match mark {
        '\'' => rest.split_once('\'').is_some_and(|(_, rest)| unquoted(rest)),
        '"' => double_quoted(rest),
        '\\' => unquoted(escaped(rest)),
        _ => !matches!(rest.chars().next(), None | Some(' ' | '=' | '(')) || unquoted(rest),
    }
}

/// The same for a `text` that starts within double quotes.
fn double_quoted(text: &str) -> bool {
    let Some((mark, rest)) = next_of(text, &['"', '\\', '!']) else { return false };
    match mark {
        '"' => unquoted(rest),
        '\\' => double_quoted(escaped(rest)),
        _ => {
            !matches!(rest.chars().next(), None | Some(' ' | '=' | '(' | '"'))
                || double_quoted(rest)
        }
    }
}

/// The first of `marks` in `text`, and what follows it.
fn next_of<'a>(text: &'a str, marks: &[char]) -> Option<(char, &'a str)> {
    let rest = &text[text.find(marks)?..];
    let mark = rest.chars().next()?;
    Some((mark, &rest[mark.len_utf8()..]))
}

/// `rest` without the character that a backslash before it takes the meaning
/// from: any but an exclamation mark.
fn escaped(rest: &str) -> &str {
    let mut characters = rest.chars();
    if characters.next() == Some('!') { rest } else { characters.as_str() }
}

/// Random numbers, the same in each run (xorshift, Marsaglia 2003).
struct Random(u32);

impl Random {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % most
    }
}

#[test]
fn two_ways_to_judge_a_line_agree() {
    let mut random = Random(0x5eed_1479);
    let mut accepted = 0;
    for _ in 0..LINES {
        // Half of the lines are of what is seen, or few would get far.
        let known = if random.below(2) == 0 { 20 } else { CHARACTERS.len() };
        let length = random.below(13);
        let line: Vec<(char, Is)> = (0..length).map(|_| CHARACTERS[random.below(known)]).collect();
        let text: String = line.iter().map(|&(c, _)| c).collect();
        let given = Line::new(&text).map(|line| assert_eq!(line.as_str(), text));
        assert_eq!(given, judged(&line), "{text:?}");
        accepted += u32::from(given.is_ok());
    }
    assert!((LINES / 20..LINES / 2).contains(&accepted), "{accepted} of {LINES} are lines");
}
