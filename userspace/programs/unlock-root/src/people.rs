// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking whoever is at the computer, in every place where someone may be:
//! at the screen, and at each serial console. Each place is a thread of its
//! own that shows what it is told and sends what is typed there. The first
//! right answer counts, wherever it comes from.

use std::io::{self, PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use zeroize::Zeroizing;

/// What a person is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The passphrase or the recovery key, whichever they have.
    Passphrase,
    /// The PIN that the TPM wants.
    Pin,
}

/// A question, as each place shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// What is asked for.
    pub what: What,
    /// Why, when the computer usually starts without asking, or asks for
    /// something else: a sentence or two.
    pub why: Option<String>,
    /// What was wrong with the last answer: a sentence or two.
    pub wrong: Option<String>,
    /// Whether the other of the two may be given instead
    /// ([`Reply::Other`]): a button, or a key that the place names.
    pub other: bool,
}

/// What a place is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tell {
    /// Ask this, in place of what was asked before. What was typed and not
    /// sent stays if `what` is the same and nothing was wrong.
    Ask(Question),
    /// An answer is being tried, which takes a second or longer: nothing
    /// can be typed for now.
    Trying,
    /// The disk is open, by what was typed at the place named, or by none
    /// if it is not a person's doing. The place says so and ends.
    Open(Option<String>),
}

/// What was typed.
#[derive(Debug)]
pub enum Reply {
    /// An answer to what was asked.
    Secret(Zeroizing<String>),
    /// The other of passphrase and PIN is wanted instead.
    Other,
}

/// What came from a place.
#[derive(Debug)]
pub struct Answer {
    /// The place, as the others are told of it: `at the screen`, `on the
    /// serial console ttyS0`.
    pub place: String,
    /// What was typed.
    pub reply: Reply,
}

/// Those who are asked.
pub trait People {
    /// Asks `question` everywhere, and waits for an answer.
    ///
    /// # Errors
    ///
    /// If there is nobody to ask: no place is left.
    fn ask(&mut self, question: &Question) -> io::Result<Answer>;

    /// Tells every place.
    fn tell(&mut self, what: &Tell);
}

/// A place's ear: what it is told, and a descriptor that is readable once
/// it is told something, to wait for beside a keyboard.
#[derive(Debug)]
pub struct Ear {
    told: Receiver<Tell>,
    bell: PipeReader,
}

impl Ear {
    /// The next that it is told; `None` if there is nothing new. To be
    /// called until then whenever the descriptor is readable.
    ///
    /// # Errors
    ///
    /// If nobody will tell it anything any more, which ends the place.
    pub fn next(&mut self) -> io::Result<Option<Tell>> {
        match self.told.try_recv() {
            Ok(tell) => {
                // One byte for each: the descriptor is readable as long as
                // there is more.
                self.bell.read_exact(&mut [0])?;
                Ok(Some(tell))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
}

impl AsFd for Ear {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.bell.as_fd()
    }
}

/// Every place, each in its thread.
#[derive(Debug)]
pub struct Everywhere {
    places: Vec<(Sender<Tell>, PipeWriter)>,
    answers: Receiver<Answer>,
    /// Kept for [`Everywhere::add`].
    answer: Option<Sender<Answer>>,
}

impl Everywhere {
    /// No place yet.
    #[must_use]
    pub fn new() -> Everywhere {
        let (answer, answers) = mpsc::channel();
        Everywhere { places: Vec::new(), answers, answer: Some(answer) }
    }

    /// Adds a place: `run` shows what its [`Ear`] is told and sends what is
    /// typed until the disk is open. It may end early, if its keyboard or
    /// line is gone for good.
    ///
    /// # Errors
    ///
    /// If its thread or its pipe cannot be made.
    pub fn add(
        &mut self,
        name: &str,
        run: impl FnOnce(Ear, Sender<Answer>) + Send + 'static,
    ) -> io::Result<()> {
        let Some(answer) = self.answer.clone() else { return Ok(()) };
        let (tell, told) = mpsc::channel();
        let (bell, ring) = io::pipe()?;
        thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run(Ear { told, bell }, answer))?;
        self.places.push((tell, ring));
        Ok(())
    }
}

impl Default for Everywhere {
    fn default() -> Everywhere {
        Everywhere::new()
    }
}

impl People for Everywhere {
    fn ask(&mut self, question: &Question) -> io::Result<Answer> {
        // From here on the places alone keep the channel: once all have
        // ended, waiting for an answer fails instead of lasting for good.
        self.answer = None;
        self.tell(&Tell::Ask(question.clone()));
        self.answers.recv().map_err(|_| {
            io::Error::new(io::ErrorKind::NotFound, "there is no keyboard and no line to ask on")
        })
    }

    fn tell(&mut self, what: &Tell) {
        // A place that ended is told nothing any more.
        self.places.retain_mut(|(tell, ring)| {
            tell.send(what.clone()).is_ok() && ring.write_all(&[0]).is_ok()
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn question(what: What) -> Question {
        Question { what, why: None, wrong: None, other: false }
    }

    /// A place that answers the first question with `text`, and sends what
    /// it is told after that.
    fn place(text: &'static str, heard: Sender<Tell>) -> impl FnOnce(Ear, Sender<Answer>) + Send {
        move |mut ear, answers| {
            loop {
                match ear.next() {
                    Ok(Some(Tell::Ask(_))) if !text.is_empty() => {
                        let reply = Reply::Secret(Zeroizing::new(text.into()));
                        let _ = answers.send(Answer { place: text.into(), reply });
                    }
                    Ok(Some(tell)) => {
                        let end = matches!(tell, Tell::Open(_));
                        let _ = heard.send(tell);
                        if end {
                            return;
                        }
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(1)),
                    Err(_) => return,
                }
            }
        }
    }

    #[test]
    fn the_first_answer_counts_and_all_are_told() {
        let (heard, hears) = mpsc::channel();
        let mut people = Everywhere::new();
        people.add("one", place("", heard.clone())).unwrap();
        people.add("two", place("two", heard)).unwrap();
        let answer = people.ask(&question(What::Pin)).unwrap();
        assert_eq!(answer.place, "two");
        let open = Tell::Open(Some(answer.place));
        people.tell(&open);
        let heard: Vec<Tell> = hears.iter().collect();
        assert_eq!(heard, [Tell::Ask(question(What::Pin)), open.clone(), open]);
    }

    #[test]
    fn with_nobody_left_to_ask_it_does_not_wait() {
        let mut people = Everywhere::new();
        people.add("gone", |_, _| {}).unwrap();
        assert!(people.ask(&question(What::Passphrase)).is_err());
        assert!(Everywhere::new().ask(&question(What::Passphrase)).is_err());
    }
}
