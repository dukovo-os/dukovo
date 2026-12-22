// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Network panel: what the app sent to other machines, as it asked
//! `dukui::outbound` for each, and what was refused and why (sections 18.7
//! and 24.1 of the design).
//!
//! DukUI cannot see the app's own sockets, so a send that never asked is
//! not here. An address is kept without its query, its fragment and its
//! user, which may hold a password or what the person typed.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::seen::{Fact, Key, Line, Outline, message};
use crate::{DateTime, Origin, Text, Url};

/// How many sends are kept.
const MOST: usize = 500;

/// A send the app asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sent {
    /// Its number, counted from 0 since the inspector opened.
    number: u64,
    at: DateTime,
    to: String,
    /// The identifier it used.
    uses: &'static str,
    /// The command whose task it was in, and who began its chain.
    command: &'static str,
    by: Origin,
    /// Why it was refused, if it was.
    refused: Option<Text>,
}

/// The sends the app asked for since an inspector opened, while one is
/// open: a send may come from any thread.
#[derive(Debug, Default)]
pub(crate) struct Sends(Mutex<Option<(u64, VecDeque<Sent>)>>);

impl Sends {
    fn lock(&self) -> MutexGuard<'_, Option<(u64, VecDeque<Sent>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps the sends from now on, or keeps none.
    pub(crate) fn listen(&self, listens: bool) {
        *self.lock() = listens.then(Default::default);
    }

    /// The app asked to send to `url`, in a task of `command` whose chain
    /// `by` began, and was `refused` or not.
    pub(crate) fn asked(
        &self,
        url: &Url,
        uses: &'static str,
        command: &'static str,
        by: &Origin,
        refused: Option<Text>,
    ) {
        let mut sent = self.lock();
        let Some((count, sends)) = &mut *sent else { return };
        if sends.len() == MOST {
            sends.pop_front();
        }
        let to = address(url.as_str());
        let (at, by) = (crate::system::now(), by.clone());
        sends.push_back(Sent { number: *count, at, to, uses, command, by, refused });
        *count += 1;
    }
}

/// `url` without its user, its query and its fragment.
fn address(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or(url);
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_owned() };
    let host = rest.find('/').unwrap_or(rest.len());
    let from = rest[..host].rfind('@').map_or(0, |at| at + 1);
    format!("{scheme}://{}", &rest[from..])
}

/// What `sends` keeps, the newest first, with what is told of `chosen`: a
/// line's key is its send's number.
pub(crate) fn network(sends: &Sends, chosen: Option<Key>) -> (Outline, Vec<Fact>) {
    let sent = sends.lock();
    let mut outline = Outline::default();
    let mut facts = Vec::new();
    for send in sent.iter().flat_map(|(_, sends)| sends.iter().rev()) {
        let note = match &send.refused {
            Some(_) => message("send-refused").arg("command", send.command),
            None => message("send-by").arg("command", send.command),
        };
        let line = Line::new(Text::data(&send.to)).note(Some(note));
        outline.add(None, send.number, line.wrong(send.refused.is_some()));
        if chosen == Some(send.number) {
            facts = vec![
                Fact::new("address", Text::data(&send.to)),
                Fact::new("uses", Text::data(send.uses)),
                Fact::new("command", Text::data(send.command)),
                Fact::new("by", super::commands::by(&send.by)),
                Fact::new("ran-at", Text::data(&format!("{:?}", send.at))),
            ];
            facts.extend(send.refused.clone().map(|why| Fact::new("refused", why)));
        }
    }
    (outline, facts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_kept_without_what_may_be_secret() {
        for (url, kept) in [
            ("https://dukovo.org/a/b?token=1#x", "https://dukovo.org/a/b"),
            ("https://ada:secret@dukovo.org/a@b", "https://dukovo.org/a@b"),
            ("https://dukovo.org", "https://dukovo.org"),
            ("mailto:ada@dukovo.org?body=hi", "mailto:ada@dukovo.org"),
        ] {
            assert_eq!(address(url), kept);
        }
    }
}
