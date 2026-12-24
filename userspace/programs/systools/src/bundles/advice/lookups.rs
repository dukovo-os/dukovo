// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names an app looked up, so that a refused connection is said by the
//! name its developer wrote and not by an address.
//!
//! The trace shows each question the C library sends a resolver, never the
//! answer: whose name an address is can only be told from what was asked
//! just before. A thread that looks a name up and connects is taken to
//! connect to it. An app that looks names up on one thread and connects on
//! another gets the name when no other was asked for in the last seconds;
//! otherwise the address is said, which is never wrong.

use std::collections::VecDeque;

/// How many questions are kept: more than a page's worth of servers asked
/// for at once, and few enough to look through for each connection.
const KEPT: usize = 32;

/// How long after its question a name stands for an address: a slow
/// resolver's patience, and a connection's right after.
const FRESH_NS: u64 = 20_000_000_000;

/// The longest name the domain name system has.
const NAME_MOST: usize = 253;

/// The length of a question's header, before the name.
const HEADER: usize = 12;

/// A name that was asked for: by which thread, and when.
struct Lookup {
    thread: u64,
    time_ns: u64,
    name: String,
}

/// The names asked for last.
#[derive(Default)]
pub(in crate::bundles) struct Lookups(VecDeque<Lookup>);

impl Lookups {
    /// Notes that `thread` asked for `name` at `time_ns`.
    pub(in crate::bundles) fn note(&mut self, thread: u64, time_ns: u64, name: String) {
        if self.0.len() >= KEPT {
            self.0.pop_front();
        }
        self.0.push_back(Lookup { thread, time_ns, name });
    }

    /// The name that `thread` most likely connects to at `time_ns`: the
    /// last it asked for, else the only one any thread did.
    pub(in crate::bundles) fn name(&self, thread: u64, time_ns: u64) -> Option<&str> {
        let fresh =
            |lookup: &&Lookup| lookup.time_ns <= time_ns && time_ns - lookup.time_ns <= FRESH_NS;
        if let Some(own) = self.0.iter().rev().filter(fresh).find(|l| l.thread == thread) {
            return Some(&own.name);
        }
        let mut names = self.0.iter().filter(fresh).map(|lookup| lookup.name.as_str());
        let first = names.next()?;
        names.all(|name| name == first).then_some(first)
    }
}

/// The name the domain name system's question `bytes` asks for, if it is
/// one with a name that people write: letters, digits, dots, hyphens and
/// underscores. An app can send any bytes there, and what it sent is shown
/// to its developer.
pub(super) fn asked_name(bytes: &[u8]) -> Option<String> {
    let mut rest = bytes.get(HEADER..)?;
    let mut name = String::new();
    loop {
        let (&length, after) = rest.split_first()?;
        if length == 0 {
            break;
        }
        // A length of 64 or more is a pointer, which no question has.
        let label = after.get(..usize::from(length)).filter(|_| length < 64)?;
        let plain = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
        if !label.iter().all(plain) || name.len() + 1 + label.len() > NAME_MOST {
            return None;
        }
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(core::str::from_utf8(label).ok()?);
        rest = &after[usize::from(length)..];
    }
    (!name.is_empty()).then_some(name)
}

/// A question for `name`, as the C library sends one, for tests here and
/// of what reads the trace.
#[cfg(test)]
pub(in crate::bundles) fn question(name: &str) -> Vec<u8> {
    let mut bytes = vec![0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        bytes.push(label.len() as u8);
        bytes.extend_from_slice(label.as_bytes());
    }
    bytes.extend_from_slice(&[0, 0, 1, 0, 1]);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_gives_its_name_and_nothing_else_does() {
        assert_eq!(asked_name(&question("sync.example.org")), Some("sync.example.org".into()));
        assert_eq!(asked_name(&question("a\u{1b}[2J.example.org")), None);
        assert_eq!(asked_name(&question(&"a".repeat(64))), None);
        let long = vec!["a".repeat(60); 5].join(".");
        assert_eq!(asked_name(&question(&long)), None);
        for short in [&[][..], &[0; 12], &[0; 13], b"no question at all"] {
            assert_eq!(asked_name(short), None);
        }
    }

    #[test]
    fn a_thread_connects_to_the_name_it_asked_for_last() {
        let mut lookups = Lookups::default();
        lookups.note(1, 1_000, "one.example.org".into());
        lookups.note(2, 2_000, "two.example.org".into());
        assert_eq!(lookups.name(1, 3_000), Some("one.example.org"));
        assert_eq!(lookups.name(2, 3_000), Some("two.example.org"));
        // Another thread could mean either.
        assert_eq!(lookups.name(3, 3_000), None);
        // Nothing is asked for after the connection, or long before it.
        assert_eq!(lookups.name(1, 500), None);
        assert_eq!(lookups.name(1, 2_000 + FRESH_NS + 1), None);
    }

    #[test]
    fn the_only_name_asked_for_is_the_one_connected_to() {
        let mut lookups = Lookups::default();
        for _ in 0..2 * KEPT {
            lookups.note(1, 1_000, "sync.example.org".into());
        }
        assert_eq!(lookups.name(7, 2_000), Some("sync.example.org"));
        assert_eq!(lookups.0.len(), KEPT);
    }
}
