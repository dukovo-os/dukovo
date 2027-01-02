// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The format of git's settings, read as git reads it or not at all.

use std::rc::Rc;

use super::Unreadable;

/// What a line says of its key. It has no `Debug`, as it can be a password.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Value {
    /// The name stands alone, which git takes for true.
    Bare,
    /// This text.
    Text(Rc<[u8]>),
    /// Releases of git differ in what it says: a tab or a lone carriage
    /// return is between words that no quotes hold.
    Unsure,
}

/// The bytes of a file as git's reader takes them.
struct Chars<'a> {
    rest: &'a [u8],
    has_ended: bool,
}

impl Chars<'_> {
    /// The next one. A line's `\r\n` is one end, and the end of the file is
    /// one more, however often it is asked for.
    fn next(&mut self) -> u8 {
        let (next, rest) = match self.rest {
            [b'\r', b'\n', rest @ ..] => (b'\n', rest),
            [first, rest @ ..] => (*first, rest),
            [] => {
                self.has_ended = true;
                (b'\n', self.rest)
            }
        };
        self.rest = rest;
        next
    }

    fn skip_line(&mut self) {
        while self.next() != b'\n' {}
    }
}

/// git's idea of white space.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

fn is_of_a_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-'
}

/// Gives `each` every key in the text of one file with its value, in the
/// file's order. The key is as `git config --list` writes it: the section
/// and the name in lowercase, a subsection as it stands there.
///
/// # Errors
///
/// For what git does not take, and for a zero byte.
pub fn parse(text: &[u8], each: &mut dyn FnMut(&[u8], Value)) -> Result<(), Unreadable> {
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    if text.contains(&0) {
        return Err(Unreadable);
    }
    let mut chars = Chars { rest: text, has_ended: false };
    // The section, which the name of each of its lines is put behind: a copy
    // for each line would let a long header cost its length times the lines.
    let (mut key, mut section) = (Vec::new(), 0);
    loop {
        match chars.next() {
            b'\n' if chars.has_ended => return Ok(()),
            b'#' | b';' => chars.skip_line(),
            b'[' => {
                key.clear();
                header(&mut chars, &mut key)?;
                section = key.len();
            }
            c if c.is_ascii_alphabetic() => {
                key.truncate(section);
                let value = line(&mut chars, c, &mut key)?;
                each(&key, value);
            }
            c if is_space(c) => {}
            _ => return Err(Unreadable),
        }
    }
}

/// Reads a section's header behind its `[` into `key`, as the start of its
/// keys.
fn header(chars: &mut Chars<'_>, key: &mut Vec<u8>) -> Result<(), Unreadable> {
    loop {
        match chars.next() {
            b']' => break,
            c if is_of_a_name(c) || c == b'.' => key.push(c.to_ascii_lowercase()),
            c if is_space(c) => {
                subsection(chars, c, key)?;
                break;
            }
            _ => return Err(Unreadable),
        }
    }
    if key.is_empty() {
        return Err(Unreadable);
    }
    key.push(b'.');
    Ok(())
}

/// Reads the rest of `[name "subsection"]` into `key`, from the white space
/// `c` on.
fn subsection(chars: &mut Chars<'_>, mut c: u8, key: &mut Vec<u8>) -> Result<(), Unreadable> {
    while c != b'"' {
        if c == b'\n' || !is_space(c) {
            return Err(Unreadable);
        }
        c = chars.next();
    }
    key.push(b'.');
    loop {
        let c = match chars.next() {
            b'"' => break,
            b'\\' => chars.next(),
            c => c,
        };
        if c == b'\n' {
            return Err(Unreadable);
        }
        key.push(c);
    }
    if chars.next() == b']' { Ok(()) } else { Err(Unreadable) }
}

/// Reads the line whose name begins with `c`: the name to the end of `key`,
/// and its value.
fn line(chars: &mut Chars<'_>, mut c: u8, key: &mut Vec<u8>) -> Result<Value, Unreadable> {
    while is_of_a_name(c) {
        key.push(c.to_ascii_lowercase());
        c = chars.next();
    }
    while c == b' ' || c == b'\t' {
        c = chars.next();
    }
    match c {
        b'\n' => Ok(Value::Bare),
        b'=' => value(chars),
        _ => Err(Unreadable),
    }
}

/// What stands behind the `=`, up to the end of the line.
fn value(chars: &mut Chars<'_>) -> Result<Value, Unreadable> {
    let mut text = Vec::new();
    let (mut is_quoted, mut is_unsure) = (false, false);
    // The white space since the last word, which counts only if another
    // comes, and whether it is more than spaces.
    let (mut spaces, mut is_odd) = (0_usize, false);
    loop {
        let c = chars.next();
        if !is_quoted {
            if c == b'#' || c == b';' {
                chars.skip_line();
            }
            if matches!(c, b'#' | b';' | b'\n') {
                return Ok(if is_unsure { Value::Unsure } else { Value::Text(text.into()) });
            }
            if is_space(c) {
                if !text.is_empty() {
                    spaces += 1;
                    is_odd |= c != b' ';
                }
                continue;
            }
        }
        is_unsure |= is_odd;
        text.resize(text.len() + spaces, b' ');
        (spaces, is_odd) = (0, false);
        match c {
            b'\n' => return Err(Unreadable),
            b'"' => is_quoted = !is_quoted,
            b'\\' => match chars.next() {
                b'\n' => {}
                b't' => text.push(b'\t'),
                b'n' => text.push(b'\n'),
                b'b' => text.push(8),
                c @ (b'\\' | b'"') => text.push(c),
                _ => return Err(Unreadable),
            },
            _ => text.push(c),
        }
    }
}
