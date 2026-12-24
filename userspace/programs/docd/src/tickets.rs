// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tickets for files on their way from one program to another (ADR 1227).
//!
//! A program whose files are dragged or copied gets a ticket for them, and
//! the window server passes it to the one program that the person dropped or
//! pasted them on. Whoever brings the ticket is handed the files. That makes
//! it a secret: it is long enough that nobody guesses it, good for one use,
//! and only for a moment, since it is asked for when it is passed on.

use std::collections::BTreeMap;
use std::io;
use std::time::Duration;

use file_work::apps::TICKET_SECONDS;

use crate::who::AppKey;

/// How many tickets of one app are out at the most, and of all programs
/// outside a sandbox. One that nobody brings is gone after
/// [`TICKET_SECONDS`].
const TICKETS_MAX: usize = 32;

/// A file that a ticket is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Its real path.
    pub place: String,
    /// Whether whoever brings the ticket may change it, if the person says
    /// so.
    pub change: bool,
    /// Whether it is a copy that docd made for whoever brings the ticket.
    pub copy: bool,
}

#[derive(Debug)]
struct Ticket {
    /// The app that it was given to; none for a program outside a sandbox.
    whose: Option<AppKey>,
    files: Vec<File>,
    until: Duration,
}

/// The tickets that are out.
#[derive(Debug, Default)]
pub struct Tickets(BTreeMap<String, Ticket>);

impl Tickets {
    /// A ticket for the `files` of the app `whose`, or of a program outside a
    /// sandbox, made at `now`; none if it has too many out.
    ///
    /// # Errors
    ///
    /// When the system has no random numbers.
    pub fn give(
        &mut self,
        whose: Option<&AppKey>,
        files: Vec<File>,
        now: Duration,
    ) -> io::Result<Option<String>> {
        if !self.has_room(whose) {
            return Ok(None);
        }
        let random: [u8; 16] = sysapi::random::bytes()?;
        let ticket = format!("{:032x}", u128::from_be_bytes(random));
        let until = now + Duration::from_secs(TICKET_SECONDS);
        self.0.insert(ticket.clone(), Ticket { whose: whose.cloned(), files, until });
        Ok(Some(ticket))
    }

    /// Whether `whose` can have one more ticket.
    #[must_use]
    pub fn has_room(&self, whose: Option<&AppKey>) -> bool {
        self.0.values().filter(|ticket| ticket.whose.as_ref() == whose).count() < TICKETS_MAX
    }

    /// The files of `ticket`, which is used up by that.
    #[must_use]
    pub fn take(&mut self, ticket: &str, now: Duration) -> Option<Vec<File>> {
        // One whose time is over is left to be tidied up.
        if self.0.get(ticket)?.until <= now {
            return None;
        }
        self.0.remove(ticket).map(|ticket| ticket.files)
    }

    /// Drops the tickets whose time is over, and gives their copies' places.
    #[must_use]
    pub fn tidy(&mut self, now: Duration) -> Vec<String> {
        let over = self.0.extract_if(.., |_, ticket| ticket.until <= now);
        let files = over.flat_map(|(_, ticket)| ticket.files);
        files.filter(|file| file.copy).map(|file| file.place).collect()
    }

    /// When [`Tickets::tidy`] has something to do next.
    #[must_use]
    pub fn next(&self) -> Option<Duration> {
        self.0.values().map(|ticket| ticket.until).min()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use super::{File, TICKETS_MAX, Tickets};
    use crate::who::AppKey;

    fn file(place: &str, copy: bool) -> File {
        File { place: place.into(), change: false, copy }
    }

    #[test]
    fn a_ticket_is_good_once_and_for_a_moment() {
        let mut tickets = Tickets::default();
        let mut give = |place, copy, at| {
            tickets.give(None, vec![file(place, copy)], Duration::from_secs(at)).unwrap().unwrap()
        };
        let (a, b, c) = (give("/a", false, 0), give("/b", true, 0), give("/c", true, 20));
        assert_eq!((a.len(), BTreeSet::from([&a, &b, &c]).len()), (32, 3));
        let second = Duration::from_secs;
        assert_eq!(tickets.take("", second(1)), None);
        assert_eq!(tickets.take(&a, second(1)), Some(vec![file("/a", false)]));
        assert_eq!(tickets.take(&a, second(1)), None, "it was used");
        assert_eq!((tickets.next(), tickets.tidy(second(29))), (Some(second(30)), vec![]));
        assert_eq!(tickets.tidy(second(30)), ["/b"]);
        assert_eq!(tickets.take(&c, second(50)), None, "it is over");
        assert_eq!(tickets.tidy(second(50)), ["/c"]);
        assert_eq!(tickets.next(), None);
    }

    #[test]
    fn no_more_are_out_than_a_person_can_need() {
        let mut tickets = Tickets::default();
        let app = AppKey { id: "org.one".into(), key: "k".into() };
        let mut gives = |whose| tickets.give(whose, Vec::new(), Duration::ZERO).unwrap().is_some();
        for _ in 0..TICKETS_MAX {
            assert!(gives(Some(&app)));
        }
        assert!(!gives(Some(&app)));
        assert!(gives(None), "one app takes nothing from the others");
        let _ = tickets.tidy(Duration::from_secs(30));
        assert!(tickets.give(Some(&app), Vec::new(), Duration::ZERO).unwrap().is_some());
    }
}
