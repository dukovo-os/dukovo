// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words and operators of a command line, each with the bytes of the
//! line it stands in. Quotes are taken off words; nothing is expanded.

use std::ops::Range;

/// The operators, a longer one before those it begins with.
const OPERATORS: &[&str] =
    &["&>>", "<<<", "&&", "&>", "||", ">>", ">&", ">|", "<<", "<&", "<>", "|", "&", ";", ">", "<"];

/// What a lexeme is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Word,
    /// `|`, `||`, `&&`, `;`, `&`.
    Op(String),
    /// `>`, `>>`, `<`, `2>`, `&>`, ... with what it names.
    Redirect(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lexeme {
    pub kind: Kind,
    /// A word, or what a redirection names, without its quotes.
    pub value: String,
    /// The bytes of the word; of a redirection, from its operator on.
    pub range: Range<usize>,
    /// The bytes of the word alone, which a redirection's operator is not
    /// part of.
    pub word: Range<usize>,
}

#[derive(Default)]
struct Lexer {
    out: Vec<Lexeme>,
    value: String,
    start: Option<usize>,
    /// A redirection that waits for its word.
    pending: Option<(String, usize)>,
}

impl Lexer {
    fn flush(&mut self, end: usize) {
        let Some(start) = self.start.take() else { return };
        let value = std::mem::take(&mut self.value);
        let (kind, from) = match self.pending.take() {
            Some((op, from)) => (Kind::Redirect(op), from),
            None => (Kind::Word, start),
        };
        self.out.push(Lexeme { kind, value, range: from..end, word: start..end });
    }
}

/// The lexemes of `line`. A quote without an end runs to the line's end.
pub(crate) fn lex(line: &str) -> Vec<Lexeme> {
    let mut lexer = Lexer::default();
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            ' ' | '\t' | '\n' => lexer.flush(at),
            '\'' | '"' => {
                lexer.start.get_or_insert(at);
                while let Some((_, d)) = chars.next() {
                    if d == c {
                        break;
                    }
                    // A backslash in double quotes stands for itself before
                    // any other letter, as POSIX has it.
                    match chars.peek() {
                        Some(&(_, next @ ('$' | '`' | '"' | '\\' | '\n')))
                            if c == '"' && d == '\\' =>
                        {
                            if next != '\n' {
                                lexer.value.push(next);
                            }
                            chars.next();
                        }
                        _ => lexer.value.push(d),
                    }
                }
            }
            // A backslash at a line's end joins the next one to it.
            '\\' if chars.next_if(|(_, d)| *d == '\n').is_some() => {}
            '\\' if chars.peek().is_some() => {
                lexer.start.get_or_insert(at);
                lexer.value.extend(chars.next().map(|(_, d)| d));
            }
            '|' | '&' | ';' | '>' | '<' => {
                let Some(operator) = OPERATORS.iter().find(|op| line[at..].starts_with(**op))
                else {
                    continue;
                };
                for _ in 1..operator.len() {
                    chars.next();
                }
                let end = at + operator.len();
                if !operator.contains(['>', '<']) {
                    lexer.flush(at);
                    lexer.out.push(Lexeme {
                        kind: Kind::Op((*operator).to_string()),
                        value: String::new(),
                        range: at..end,
                        word: at..end,
                    });
                    continue;
                }
                // A digit just before a redirection is its descriptor.
                let digits = matches!(c, '>' | '<')
                    && lexer.start.is_some()
                    && !lexer.value.is_empty()
                    && lexer.value.bytes().all(|d| d.is_ascii_digit());
                let (descriptor, from) = match lexer.start {
                    Some(start) if digits => {
                        lexer.start = None;
                        (std::mem::take(&mut lexer.value), start)
                    }
                    _ => {
                        lexer.flush(at);
                        (String::new(), at)
                    }
                };
                if operator.ends_with('&')
                    && chars.next_if(|(_, d)| d.is_ascii_digit() || *d == '-').is_some()
                {
                    // `2>&1` names a descriptor, not a file.
                    while chars.next_if(|(_, d)| d.is_ascii_digit()).is_some() {}
                } else {
                    lexer.pending = Some((descriptor + operator, from));
                }
            }
            _ => {
                lexer.start.get_or_insert(at);
                lexer.value.push(c);
            }
        }
    }
    lexer.flush(line.len());
    lexer.out
}
