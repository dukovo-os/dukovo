// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A job's line to whoever started it: lines on two descriptors for a job
//! in a process of its own.

use std::io::{self, BufRead, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::{Duration, Instant};

use file_work::lines;
use file_work::plan::Word;
use file_work::said::Report;

/// What a job says and hears.
pub trait Talk {
    /// Says `report`.
    fn say(&mut self, report: Report);
    /// The next word, if one came. Once nobody listens any more it is
    /// [`Word::Stop`]: a job does nothing that nobody hears of.
    fn heard(&mut self) -> Option<Word>;
    /// Waits for the next word, `at_most` this long. None when nothing came.
    fn hear(&mut self, at_most: Option<Duration>) -> Option<Word>;
    /// How long the job has run, by a clock that is never set.
    fn elapsed(&self) -> Duration;
}

/// The two descriptors of a job in a process of its own.
pub struct Lines<W> {
    words: Receiver<Word>,
    to: W,
    /// Whether what it says could not be written.
    deaf: bool,
    began: Instant,
}

impl<W: Write> Lines<W> {
    /// Reads words from `from` on a thread of its own, so that a job hears
    /// them while it copies, and says its reports to `to`.
    pub fn new(mut from: impl BufRead + Send + 'static, to: W) -> Lines<W> {
        let (sender, words) = channel();
        // Ends with the last word: at a line that is none the starter has
        // lost its way, and the job stops as when it had gone.
        std::thread::spawn(move || {
            while let Ok(Some(word)) = lines::read(&mut from) {
                if sender.send(word).is_err() {
                    break;
                }
            }
        });
        Lines { words, to, deaf: false, began: Instant::now() }
    }

    fn after(&self, word: Result<Word, bool>) -> Option<Word> {
        match word {
            _ if self.deaf => Some(Word::Stop),
            Ok(word) => Some(word),
            Err(gone) => gone.then_some(Word::Stop),
        }
    }
}

impl<W: Write> Talk for Lines<W> {
    fn say(&mut self, report: Report) {
        let said: io::Result<()> = lines::write(&mut self.to, &report);
        self.deaf |= said.is_err();
    }

    fn heard(&mut self) -> Option<Word> {
        let word = self.words.try_recv().map_err(|e| e == TryRecvError::Disconnected);
        self.after(word)
    }

    fn hear(&mut self, at_most: Option<Duration>) -> Option<Word> {
        let word = match at_most {
            _ if self.deaf => Err(true),
            Some(wait) => {
                self.words.recv_timeout(wait).map_err(|e| e == RecvTimeoutError::Disconnected)
            }
            None => self.words.recv().map_err(|_| true),
        };
        self.after(word)
    }

    fn elapsed(&self) -> Duration {
        self.began.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::time::Duration;

    use file_work::plan::Word;
    use file_work::said::Report;

    use super::{Lines, Talk};

    #[test]
    fn words_come_in_turn_and_the_end_is_a_stop() {
        let mut said = Vec::new();
        let from = Cursor::new("\"pause\"\n\"go\"\nnonsense\n\"pause\"\n");
        let mut lines = Lines::new(from, &mut said);
        assert_eq!(lines.hear(None), Some(Word::Pause));
        assert_eq!(lines.hear(Some(Duration::from_mins(1))), Some(Word::Go));
        assert_eq!(lines.hear(None), Some(Word::Stop));
        assert_eq!(lines.heard(), Some(Word::Stop));
        lines.say(Report::Going);
        assert_eq!(said, b"\"going\"\n");
    }

    #[test]
    fn a_job_that_nobody_hears_stops() {
        struct Closed;
        impl std::io::Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (kept, waits) = std::io::pipe().unwrap();
        let mut lines = Lines::new(std::io::BufReader::new(kept), Closed);
        assert_eq!(lines.heard(), None);
        lines.say(Report::Going);
        assert_eq!(lines.heard(), Some(Word::Stop));
        assert_eq!(lines.hear(None), Some(Word::Stop));
        drop(waits);
    }
}
