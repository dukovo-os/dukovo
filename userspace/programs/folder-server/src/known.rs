// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether an open file is still the same once its connection was lost.
//!
//! SMB and SFTP have an open file by its connection. On the next one it is
//! opened again by its path, where another may be by then. Half of each would
//! make a file that never was, so the size and the times have to be the ones
//! that this side knows of.

use std::time::{Duration, Instant};

use crate::Errno;

/// What the answer to opening a file said of it, for the look that follows.
/// Whoever looks after they read or wrote wants to hear whether the file
/// changed under them, which this cannot tell.
#[derive(Clone, Copy, Debug)]
pub struct Said<V> {
    what: Option<V>,
    until: Instant,
}

impl<V: Clone> Said<V> {
    /// `what` was said just now, and is good for `keeps`.
    #[must_use]
    pub fn new(what: V, keeps: Duration) -> Said<V> {
        Said { what: Some(what), until: Instant::now() + keeps }
    }

    /// What was said, if the server need not be asked again.
    #[must_use]
    pub fn get(&self) -> Option<V> {
        self.what.clone().filter(|_| Instant::now() < self.until)
    }

    /// Notes that something was read or written, or may have changed.
    pub fn forget(&mut self) {
        self.what = None;
    }
}

/// What is known of an open file.
#[derive(Clone, Copy, Debug, Default)]
pub struct Known {
    /// The fewest and the most bytes it can have: a change of its size that
    /// was asked for and not answered may have been made.
    size: Option<(u64, u64)>,
    /// When it was written last and when it was made, until something here
    /// writes to it: a server that keeps no time of the making says the
    /// earliest of the others.
    modified: Option<u64>,
    created: Option<u64>,
    /// Whether something was written that is not saved.
    is_unsaved: bool,
    /// Whether that was before the connection was lost.
    may_lack: bool,
}

impl Known {
    /// A file of `size` bytes, last written and made at these times, in the
    /// server's own measure. None is what a server does not say.
    #[must_use]
    pub fn new(size: Option<u64>, modified: Option<u64>, created: Option<u64>) -> Known {
        let size = size.map(|size| (size, size));
        Known { size, modified, created, ..Known::default() }
    }

    /// Notes that the file is asked to be `size` bytes long.
    pub fn resizes(&mut self, size: u64) {
        self.size = self.size.map(|(least, most)| (least.min(size), most.max(size)));
        (self.modified, self.created) = (None, None);
    }

    /// Notes that something is written up to `end`.
    pub fn writes(&mut self, end: u64) {
        self.size = self.size.map(|(least, most)| (least, most.max(end)));
        (self.modified, self.created) = (None, None);
        self.is_unsaved = true;
    }

    /// Notes that the server has what was written up to `end`.
    pub fn wrote(&mut self, end: u64) {
        self.size = self.size.map(|(least, most)| (least.max(end), most));
    }

    /// Notes what the server said just now of the file, which is `now`.
    pub fn is_now(&mut self, now: &Known) {
        (self.size, self.modified, self.created) = (now.size, now.modified, now.created);
    }

    /// Takes the file that was opened again, which is `now`, for the one that
    /// was open.
    ///
    /// # Errors
    ///
    /// `ESTALE` when it is another, or was written to by somebody else.
    pub fn is_again(&mut self, now: &Known) -> Result<(), Errno> {
        let fits = |(least, most): (u64, u64), size| least <= size && size <= most;
        let is_other = |one: Option<u64>, other| one.zip(other).is_some_and(|(a, b)| a != b);
        let has_size = self.size.zip(now.size).is_none_or(|(was, (size, _))| fits(was, size));
        if !has_size || is_other(self.modified, now.modified) || is_other(self.created, now.created)
        {
            return Err(libc::ESTALE);
        }
        self.may_lack |= std::mem::take(&mut self.is_unsaved);
        Ok(())
    }

    /// Notes that the server saved the file.
    pub fn is_saved(&mut self) {
        self.is_unsaved = false;
    }

    /// Whether what was saved last is all that was written.
    ///
    /// # Errors
    ///
    /// `EIO`, once, when some of it was written before the connection was
    /// lost: if that was the server starting again, it may have lost it, and
    /// does not say so.
    pub fn is_whole(&mut self) -> Result<(), Errno> {
        if std::mem::take(&mut self.may_lack) { Err(libc::EIO) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(size: u64, modified: u64) -> Known {
        Known::new(Some(size), Some(modified), Some(1))
    }

    #[test]
    fn another_file_at_the_path_is_not_the_one_that_was_open() {
        let known = file(10, 5);
        assert_eq!(known.clone().is_again(&file(10, 5)), Ok(()));
        assert_eq!(known.clone().is_again(&file(11, 5)), Err(libc::ESTALE));
        assert_eq!(known.clone().is_again(&file(10, 6)), Err(libc::ESTALE));
        let newer = Known::new(Some(10), Some(5), Some(2));
        assert_eq!(known.clone().is_again(&newer), Err(libc::ESTALE));
        assert_eq!(known.clone().is_again(&Known::default()), Ok(()), "it does not say");
    }

    #[test]
    fn what_opening_said_is_good_until_something_is_read_or_its_time_is_over() {
        let mut said = Said::new(5, Duration::from_secs(60));
        assert_eq!(said.get(), Some(5));
        assert_eq!(said.get(), Some(5));
        said.forget();
        assert_eq!(said.get(), None);
        assert_eq!(Said::new(5, Duration::ZERO).get(), None);
    }

    #[test]
    fn a_write_without_an_answer_may_have_been_made_or_not() {
        let mut known = file(10, 5);
        known.writes(30);
        for size in [10, 20, 30] {
            assert_eq!(known.clone().is_again(&file(size, 9)), Ok(()));
        }
        assert_eq!(known.clone().is_again(&file(31, 9)), Err(libc::ESTALE));
        known.wrote(30);
        assert_eq!(known.clone().is_again(&file(20, 9)), Err(libc::ESTALE), "it lost some");
        known.resizes(4);
        assert_eq!(known.clone().is_again(&file(4, 9)), Ok(()));
        known.is_now(&file(4, 12));
        assert_eq!(known.is_again(&file(4, 9)), Err(libc::ESTALE));
    }

    #[test]
    fn what_was_written_before_the_connection_was_lost_is_not_called_saved() {
        let mut known = file(0, 5);
        known.writes(3);
        known.is_saved();
        known.is_again(&file(3, 5)).unwrap();
        assert_eq!(known.is_whole(), Ok(()), "it was saved before");
        known.writes(6);
        known.is_again(&file(6, 7)).unwrap();
        known.is_saved();
        assert_eq!(known.is_whole(), Err(libc::EIO));
        assert_eq!(known.is_whole(), Ok(()));
    }
}
