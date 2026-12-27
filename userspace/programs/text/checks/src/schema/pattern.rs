// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A schema's `pattern` as Rust's expressions write it.
//!
//! JSON Schema has the expressions of JavaScript. Most read the same in Rust;
//! those that Rust reads otherwise are written anew here, and one that has no
//! like in Rust, such as a look ahead, gives none.

use regex::{Regex, RegexBuilder};

/// The most memory the automaton of one expression may take.
const BYTES_MAX: usize = 1 << 18;

/// Compiles `written`, or gives none where Rust cannot tell what it matches.
pub(super) fn compile(written: &str) -> Option<Regex> {
    RegexBuilder::new(&in_rust(written)?).size_limit(BYTES_MAX).build().ok()
}

/// `written` with the same meaning in Rust.
fn in_rust(written: &str) -> Option<String> {
    let mut out = String::with_capacity(written.len());
    let mut chars = written.chars().peekable();
    // Whether the place is between `[` and `]`.
    let mut in_set = false;
    while let Some(next) = chars.next() {
        match next {
            '\\' => out.push_str(&escape(chars.next()?, in_set, &mut chars)?),
            '[' if !in_set => {
                in_set = true;
                out.push('[');
                out.extend(chars.next_if_eq(&'^'));
                // An empty set, which Rust reads as one that starts with `]`.
                if chars.peek() == Some(&']') {
                    return None;
                }
            }
            ']' if in_set => {
                in_set = false;
                out.push(']');
            }
            // Within a set Rust nests sets and takes them from one another.
            '[' | '&' | '~' if in_set => out.extend(['\\', next]),
            // A flag such as `(?x)` changes how Rust reads the rest.
            '(' if chars.peek() == Some(&'?') => {
                chars.next();
                match chars.next()? {
                    ':' => out.push_str("(?:"),
                    '<' if chars.peek().is_some_and(|c| c.is_alphabetic()) => out.push_str("(?<"),
                    _ => return None,
                }
            }
            // `{,3}` is text in JavaScript.
            '{' if !in_set && chars.peek() == Some(&',') => return None,
            other => out.push(other),
        }
    }
    Some(out)
}

/// The escape of `letter`. The classes of JavaScript hold ASCII alone.
fn escape(
    letter: char,
    in_set: bool,
    rest: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Option<String> {
    let class = |inner: &str| Some(if in_set { inner.to_string() } else { format!("[{inner}]") });
    match letter {
        'd' => class("0-9"),
        'w' => class("0-9A-Za-z_"),
        'D' => Some("[^0-9]".to_string()),
        'W' => Some("[^0-9A-Za-z_]".to_string()),
        's' | 'S' | 'n' | 'r' | 't' | 'f' | 'v' | 'x' | 'p' | 'P' => Some(format!("\\{letter}")),
        'b' if !in_set => Some("(?-u:\\b)".to_string()),
        // `\\u{1F600}` and `\\u00e9`; half of a pair has no like in Rust,
        // which then refuses the whole.
        'u' if rest.peek().is_some() => Some("\\u".to_string()),
        sign if sign.is_ascii_punctuation() => Some(format!("\\{sign}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> Option<bool> {
        compile(pattern).map(|expression| expression.is_match(text))
    }

    #[test]
    fn an_expression_matches_what_it_does_in_javascript() {
        for (pattern, text, expected) in [
            ("^\\w+$", "caf\u{e9}", false),
            ("^\\W$", "\u{e9}", true),
            ("^[\\w-]+$", "a-b_1", true),
            ("^[^\\d]$", "\u{663}", true),
            ("^[a&&b]$", "&", true),
            ("^[[a]$", "[", true),
            ("^[a~~b]$", "a", true),
            ("^\\/a\\-b$", "/a-b", true),
            ("^\\u00e9$", "\u{e9}", true),
            ("\\bb", "\u{e9}b", true),
            ("^(?<year>\\d{4})(?:-|/)", "2026-", true),
        ] {
            assert_eq!(matches(pattern, text), Some(expected), "{pattern} {text}");
        }
    }

    #[test]
    fn an_expression_that_rust_lacks_or_reads_otherwise_asks_nothing() {
        for pattern in
            ["(?=a)", "(?<!a)b", "(a)\\1", "[]", "[^]", "\\Aa", "(?x)a b", "a{,3}", "(", "a\\"]
        {
            assert_eq!(matches(pattern, "a"), None, "{pattern}");
        }
    }
}
