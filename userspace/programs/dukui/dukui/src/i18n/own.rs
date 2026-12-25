// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's own messages (`dukui-` IDs), in English, each read when it is
//! first asked for. There are some seven hundred of them, most for a
//! chooser, an inspector or an error that an app may never show, and to
//! read them all took an eighth of an app's start.

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::sync::LazyLock;

use super::{Written, add};

/// What each ID of DukUI's own begins with, which no app's may.
const PREFIX: &str = "dukui-";

const ENGLISH: &str = include_str!("../../i18n/en-US/dukui.ftl");

/// The lines of each message of [`ENGLISH`], by its ID.
static MESSAGES: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| messages(ENGLISH));

/// DukUI's own messages, as one person reads them.
pub(super) struct Own {
    /// Those that were asked for.
    read: RefCell<Written>,
}

impl Own {
    /// The messages, put in `empty` as they are asked for.
    pub(super) fn new(empty: Written) -> Own {
        Own { read: RefCell::new(empty) }
    }

    /// What was read, the message `id` with it if DukUI has one.
    pub(super) fn with(&self, id: &str) -> Ref<'_, Written> {
        if id.starts_with(PREFIX)
            && !self.read.borrow().words.has_message(id)
            && let Some(message) = MESSAGES.get(id)
        {
            add(&mut self.read.borrow_mut().words, message);
        }
        self.read.borrow()
    }
}

/// The lines of each message of the Fluent file `file`, by its ID. A
/// message goes on to the next line that begins as only a message, a term
/// or a comment does.
fn messages(file: &str) -> HashMap<&str, &str> {
    let begins = |line: &str| {
        line.starts_with(|first: char| first.is_ascii_alphabetic() || matches!(first, '-' | '#'))
    };
    let mut starts = Vec::new();
    let mut at = 0;
    for line in file.split_inclusive('\n') {
        if begins(line) {
            starts.push(at);
        }
        at += line.len();
    }
    let ends = starts.iter().skip(1).copied().chain([file.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&start, end)| &file[start..end])
        .filter(|entry| entry.starts_with(|first: char| first.is_ascii_alphabetic()))
        .filter_map(|entry| Some((entry.split_once('=')?.0.trim_end(), entry)))
        .collect()
}

#[cfg(test)]
mod tests {
    use fluent_bundle::{FluentArgs, FluentResource};

    use super::super::{bundle, english};
    use super::*;

    fn own() -> Own {
        let shown_in = english();
        Own::new(Written { words: bundle(english(), &shown_in, []), shown_in })
    }

    /// The value and each attribute of the message `id`, with no arguments.
    fn said(written: &Written, id: &str) -> Vec<String> {
        let message = written.words.get_message(id).unwrap_or_else(|| panic!("no {id}"));
        let attributes = message.attributes().map(|attribute| attribute.value());
        let args = FluentArgs::new();
        message
            .value()
            .into_iter()
            .chain(attributes)
            .map(|pattern| {
                written.words.format_pattern(pattern, Some(&args), &mut Vec::new()).into_owned()
            })
            .collect()
    }

    #[test]
    fn a_message_read_alone_says_what_it_says_among_all() {
        let shown_in = english();
        let all = Written { words: bundle(english(), &shown_in, [ENGLISH]), shown_in };
        let resource = FluentResource::try_new(ENGLISH.to_owned()).unwrap();
        let mut ids = 0;
        for entry in resource.entries() {
            let fluent_syntax::ast::Entry::Message(message) = entry else { continue };
            let id = message.id.name;
            // One that named another would find it here only by chance.
            assert_eq!(said(&own().with(id), id), said(&all, id), "{id}");
            ids += 1;
        }
        assert_eq!(ids, MESSAGES.len());
        assert!(ids > 600, "{ids}");
    }

    #[test]
    fn a_message_is_read_once_and_only_when_asked_for() {
        let own = own();
        assert!(!own.with("greeting").words.has_message("dukui-menu-help"));
        assert_eq!(said(&own.with("dukui-menu-help"), "dukui-menu-help"), ["Help", "H"]);
        assert!(!own.with("dukui-no-such").words.has_message("dukui-no-such"));
        let words = &own.with("dukui-menu-edit").words;
        assert!(words.has_message("dukui-menu-help"));
        assert!(!words.has_message("dukui-menu-view"));
    }

    #[test]
    fn a_message_goes_on_to_the_next_entry() {
        let file = "# A comment.\n\n## Part\n\none = 1\ntwo =\n    { $n ->\n        [one] a\n       \
                    *[other] b\n}\n\n# Of three.\n-term = x\nthree = 3\n    .label = = 3";
        let messages = messages(file);
        assert_eq!(messages.len(), 3);
        assert_eq!(messages["one"], "one = 1\n");
        assert!(messages["two"].ends_with("b\n}\n\n"));
        assert_eq!(messages["three"], "three = 3\n    .label = = 3");
    }
}
