// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ID of a request whose line is too long to keep, so that its refusal
//! goes out under it. An answer with no ID belongs to no request, and the
//! client's call would hang until the client gives it up.
//!
//! The common client libraries write a message's ID last, after the
//! parameters that make it long, so the line is read to its end. It is
//! read as it goes by, and nothing of it is kept but the members' names and
//! values, one at a time and of at most [`WORD_MAX`] bytes. Whether the
//! rest is JSON is not looked at: the request is refused either way.

use serde_json::Value;

use crate::rpc::Id;

/// The longest name or value of a member that is read, in bytes.
const WORD_MAX: usize = 1024;

/// A line that is too long, read so far.
#[derive(Debug, Default)]
pub(crate) struct Overlong {
    /// How many objects and lists are open.
    depth: usize,
    /// The message's own object has ended.
    ended: bool,
    in_string: bool,
    /// The last byte was a backslash that takes the next one with it.
    escaped: bool,
    /// The name of the member being read, once its colon has come.
    name: Vec<u8>,
    /// What stands in the message's own object since its last colon or
    /// comma. A value that is an object or a list is its first byte alone.
    word: Vec<u8>,
    id: Option<Id>,
    /// The message names a method, so its ID is a request's.
    asks: bool,
}

impl Overlong {
    /// Reads the next `bytes` of the line.
    pub(crate) fn read(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.byte(*byte);
        }
    }

    /// The request's ID, once the line has ended.
    pub(crate) fn id(self) -> Option<Id> {
        self.id.filter(|_| self.asks)
    }

    fn byte(&mut self, byte: u8) {
        if self.ended {
            return;
        }
        if self.in_string {
            self.keep(byte);
            match byte {
                _ if self.escaped => self.escaped = false,
                b'\\' => self.escaped = true,
                b'"' => self.in_string = false,
                _ => {}
            }
            return;
        }
        match byte {
            b'"' => {
                self.keep(byte);
                self.in_string = true;
            }
            b'{' | b'[' => {
                self.keep(byte);
                self.depth += 1;
            }
            b'}' | b']' => {
                self.depth = self.depth.saturating_sub(1);
                if self.depth == 0 {
                    self.member();
                    self.ended = true;
                }
            }
            b':' if self.depth == 1 => self.name = std::mem::take(&mut self.word),
            b',' if self.depth == 1 => self.member(),
            _ if byte.is_ascii_whitespace() => {}
            _ => self.keep(byte),
        }
    }

    /// Keeps a byte that stands in the message's own object. One past the
    /// most is kept too, so that a word that was cut is known for one.
    fn keep(&mut self, byte: u8) {
        if self.depth == 1 && self.word.len() <= WORD_MAX {
            self.word.push(byte);
        }
    }

    /// Takes the member that has ended.
    fn member(&mut self) {
        let name = std::mem::take(&mut self.name);
        let value = std::mem::take(&mut self.word);
        match name.as_slice() {
            br#""method""# => self.asks = true,
            br#""id""# if value.len() <= WORD_MAX => {
                let value: Option<Value> = serde_json::from_slice(&value).ok();
                self.id = value.as_ref().and_then(Id::of);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The ID read from `line`, whichever way its bytes are cut.
    fn id(line: &str) -> Option<Value> {
        let read = |piece: usize| {
            let mut overlong = Overlong::default();
            line.as_bytes().chunks(piece).for_each(|bytes| overlong.read(bytes));
            overlong.id().map(|id| id.json())
        };
        let whole = read(line.len());
        assert_eq!(read(1), whole, "{line}");
        whole
    }

    #[test]
    fn a_request_s_id_is_found_wherever_it_stands() {
        for (line, found) in [
            (r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"id":1}}"#, json!(7)),
            (r#"{"method":"tools/call","params":{"id":1},"jsonrpc":"2.0","id":7}"#, json!(7)),
            (r#"{ "method" : "a" , "id" : "a, \"}\\" }"#, json!("a, \"}\\")),
            (r#"{"params":["{",{"id":2},"\"}"],"id":-3,"method":"a"}"#, json!(-3)),
            // The last of two counts, as where the whole is read.
            (r#"{"id":1,"id":2,"method":"a"}"#, json!(2)),
            // Cut off after its ID.
            (r#"{"id":4,"method":"a","params":{"x":"#, json!(4)),
        ] {
            assert_eq!(id(line), Some(found), "{line}");
        }
    }

    #[test]
    fn what_is_no_request_has_no_id() {
        for line in [
            r#"{"method":"notifications/x","params":{"id":1}}"#,
            // An answer's ID is one of the server's own.
            r#"{"jsonrpc":"2.0","id":1,"result":{"method":"a"}}"#,
            r#"[{"id":1,"method":"a"}]"#,
            r#"{"id":null,"method":"a"}"#,
            r#"{"id":1.5,"method":"a"}"#,
            r#"{"id":{"id":1},"method":"a"}"#,
            r#"{"id":[1],"method":"a"}"#,
            r#""id":1,"method":"a""#,
            r#"{"a":1}{"id":1,"method":"a"}"#,
            "}}]]{",
            "x",
        ] {
            assert_eq!(id(line), None, "{line}");
        }
    }

    #[test]
    fn an_id_has_a_longest_length() {
        let line = |length: usize| {
            format!(r#"{{"id":"{}","method":"{}"}}"#, "a".repeat(length), "m".repeat(WORD_MAX * 2))
        };
        assert_eq!(id(&line(WORD_MAX - 2)), Some("a".repeat(WORD_MAX - 2).into()));
        assert_eq!(id(&line(WORD_MAX - 1)), None);
        // Digits that were cut would be another number.
        let digits = format!(r#"{{"id":{}1,"method":"a"}}"#, "0".repeat(WORD_MAX));
        assert_eq!(id(&digits), None);
    }
}
