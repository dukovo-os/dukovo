// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Operators of different rank that a merge brings into one line.
//!
//! `a || b` on one side and `b && c` on the other join to `a || b && c`, which
//! every language reads in one way and perhaps neither person meant. The table
//! holds what the common languages share and knows no grammar: where a sign
//! could be an operator, it counts as one, and the person is asked once more
//! than needed.

/// The signs, longer ones first, each with its rank. Those without one are
/// signs of other uses that start like an operator.
const SIGNS: &[(&str, Option<u8>)] = &[
    ("<=>", Some(6)),
    ("===", Some(6)),
    ("!==", Some(6)),
    ("**=", None),
    ("<<=", None),
    (">>=", None),
    ("&&=", None),
    ("||=", None),
    ("??=", None),
    ("..=", Some(0)),
    ("->", None),
    ("=>", None),
    ("::", None),
    (":=", None),
    ("+=", None),
    ("-=", None),
    ("*=", None),
    ("/=", None),
    ("%=", None),
    ("&=", None),
    ("|=", None),
    ("^=", None),
    ("//", Some(9)),
    ("/*", None),
    ("*/", None),
    ("++", None),
    ("--", None),
    ("??", Some(0)),
    ("?:", Some(0)),
    ("..", Some(0)),
    ("||", Some(1)),
    ("&&", Some(2)),
    ("==", Some(6)),
    ("!=", Some(6)),
    ("<=", Some(6)),
    (">=", Some(6)),
    ("<<", Some(7)),
    (">>", Some(7)),
    ("**", Some(10)),
    ("? ", Some(0)),
    ("|", Some(3)),
    ("^", Some(4)),
    ("&", Some(5)),
    ("<", Some(6)),
    (">", Some(6)),
    ("+", Some(8)),
    ("-", Some(8)),
    ("*", Some(9)),
    ("/", Some(9)),
    ("%", Some(9)),
];

/// The operators that are words.
const WORDS: &[(&str, u8)] = &[("or", 1), ("and", 2), ("in", 6), ("is", 6)];

/// How many ranks there are.
const RANKS: usize = 11;

/// The first operator of each rank in a line.
type Ranks = [Option<&'static str>; RANKS];

/// Two operators of different rank in `joined` that no one of the `lines` it was
/// made of has together, the one that binds less first.
pub(super) fn mixed(joined: &[u8], lines: [&[u8]; 3]) -> Option<(&'static str, &'static str)> {
    let (joined, lines) = (ranks(joined), lines.map(ranks));
    (0..RANKS).find_map(|low| {
        (low + 1..RANKS).find_map(|high| {
            let together = lines.iter().any(|line| line[low].is_some() && line[high].is_some());
            joined[low].zip(joined[high]).filter(|_| !together)
        })
    })
}

fn ranks(line: &[u8]) -> Ranks {
    let line = String::from_utf8_lossy(line);
    let mut ranks = Ranks::default();
    let mut rest = &*line;
    // Whether a value ended just before: else `-`, `*` or `&` is no operator
    // between two values but a sign of the one that follows.
    let mut after_value = false;
    while let Some(letter) = rest.chars().next() {
        let word = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
        if word > 0 {
            let operator = WORDS.iter().find(|(operator, _)| *operator == &rest[..word]);
            if let (true, Some((word, rank))) = (after_value, operator) {
                ranks[usize::from(*rank)].get_or_insert(word);
            }
            after_value = operator.is_none();
            rest = &rest[word..];
        } else if let Some((sign, rank)) = SIGNS.iter().find(|(sign, _)| rest.starts_with(sign)) {
            if let (true, Some(rank)) = (after_value, rank) {
                ranks[usize::from(*rank)].get_or_insert(sign.trim_end());
            }
            after_value = false;
            rest = &rest[sign.len()..];
        } else {
            if !letter.is_whitespace() {
                after_value = matches!(letter, ')' | ']' | '}' | '"' | '\'' | '`' | '?');
            }
            rest = &rest[letter.len_utf8()..];
        }
    }
    ranks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joins(joined: &str, lines: [&str; 3]) -> bool {
        mixed(joined.as_bytes(), lines.map(str::as_bytes)).is_some()
    }

    #[test]
    fn they_are_told_by_name_the_one_that_binds_less_first() {
        let two = |joined: &str, lines: [&str; 3]| {
            mixed(joined.as_bytes(), lines.map(str::as_bytes)).expect("two that were apart")
        };
        assert_eq!(two("b && c || a", ["b", "b && c", "b || a"]), ("||", "&&"));
        assert_eq!(two("a + b * c", ["b", "a + b", "b * c"]), ("+", "*"));
        assert_eq!(two("a or b and c", ["b", "a or b", "b and c"]), ("or", "and"));
        assert_eq!(two("a ? b : c + d", ["a ? b : c", "a ? b : c", "c + d"]), ("?", "+"));
    }

    #[test]
    fn operators_of_two_ranks_that_meet_are_mixed() {
        assert!(joins("a || b && c", ["b", "a || b", "b && c"]));
        assert!(joins("a or b and c", ["b", "a or b", "b and c"]));
        assert!(joins("a + b * c", ["b", "a + b", "b * c"]));
        assert!(joins("x = a ?? b == c", ["x = b", "x = a ?? b", "x = b == c"]));
        // In Python a division, which a comment of other languages looks like.
        assert!(joins("x = a + b // c", ["x = b", "x = a + b", "x = b // c"]));
    }

    #[test]
    fn operators_that_were_together_before_are_not_mixed() {
        assert!(!joins("a || b && d", ["a || b && c", "a || b && d", "a || b && c"]));
        assert!(!joins("a && b && c", ["b", "a && b", "b && c"]));
        assert!(!joins("near(a, far)", ["near(a)", "near(b)", "near(a, far)"]));
        assert!(!joins("x = a + b; // c", ["x = b;", "x = a + b;", "x = b; // c"]));
    }

    #[test]
    fn a_sign_before_a_value_is_no_operator_between_two() {
        assert!(!joins("near(&a, *b)", ["near(a, b)", "near(&a, b)", "near(a, *b)"]));
        assert!(!joins("f(-a) -> b || c", ["f(a) -> b", "f(-a) -> b", "f(a) -> b || c"]));
        assert!(!joins("a::b(c || d)", ["b(c)", "a::b(c)", "b(c || d)"]));
    }
}
