// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking whoever is at the computer, in every place where someone may be:
//! at the screen, and at each serial console. Each place is a thread of its
//! own that shows what it is told and sends what is typed there. The first
//! right answer counts, wherever it comes from. The network is such a place
//! as well, where nobody types and a key server answers, and so are the
//! security keys on USB, whose place is also given what was typed for them.
//!
//! The places ([`crate::screen`], [`crate::serial`], [`crate::network`],
//! [`crate::security_keys`]) are made when somebody is first asked, so that
//! a start the TPM opens opens no display, no line, no network and no key.

use std::fmt;
use std::io::{self, PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use zeroize::Zeroizing;

use crate::security_keys::{News, Order};

/// What a person is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The passphrase or the recovery key, whichever they have.
    Passphrase,
    /// The PIN that the TPM wants.
    Pin,
    /// The PIN that a security key wants.
    KeyPin,
    /// Nothing that is typed: the security key is to be touched.
    Touch,
}

/// What a place says while the security key blinks.
pub const TOUCH: &str = "Touch your security key when it blinks.";

/// What a place says when a security key is found while the passphrase is
/// typed.
pub const KEY_IS_THERE: &str = "Your security key is plugged in.";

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
    /// Whether something else may be used instead ([`Reply::Other`]), which
    /// is a button, or a key that the place names: the passphrase, or if
    /// that is asked for, the security key that is plugged in.
    pub other: bool,
}

impl Question {
    /// Whether `next` has to wait while something is typed for this one. A
    /// security key may be found late, and a person in the middle of the
    /// passphrase goes on with it: the rest must not be typed into the
    /// field of a PIN, where it would cost the key one of its tries.
    #[must_use]
    pub fn outlasts(&self, next: &Question) -> bool {
        self.what == What::Passphrase && matches!(next.what, What::KeyPin | What::Touch)
    }
}

/// What a place is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tell {
    /// Ask this, in place of what was asked before. What was typed and not
    /// sent stays if `what` is the same, and if it was for a question that
    /// [`Question::outlasts`] this one, so does that question.
    Ask(Question),
    /// An answer is being tried, which takes a second or longer: nothing
    /// can be typed for now.
    Trying,
    /// The disk is open, by what was typed at the place named, or by none
    /// if it is not a person's doing. The place says so and ends.
    Open(Option<String>),
}

/// What was typed.
pub enum Reply {
    /// An answer to what the place asked for, which may be another thing by
    /// now.
    Secret(What, Zeroizing<String>),
    /// What opens a disk, from a key server or a security key, whatever was
    /// asked.
    Key(Zeroizing<Vec<u8>>),
    /// What became of the security keys.
    SecurityKey(News),
    /// Something else is wanted than this, which the place asked for.
    Other(What),
    /// The computer is to be turned off.
    PowerOff,
}

/// What was typed is never written out.
impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Reply::Secret(..) => "Secret(..)",
            Reply::Key(_) => "Key(..)",
            Reply::SecurityKey(_) => "SecurityKey(..)",
            Reply::Other(_) => "Other(..)",
            Reply::PowerOff => "PowerOff",
        })
    }
}

/// How the places are told, once they are, that they have to be gone: long
/// enough for a serial line to send its last words, and for the voice to
/// say that the disk is open.
const ENDING: Duration = Duration::from_secs(5);

/// The error of [`People::ask`] when somebody asked for the computer to be
/// turned off.
#[derive(Debug)]
struct PoweredOff;

impl fmt::Display for PoweredOff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the computer is to be turned off")
    }
}

impl std::error::Error for PoweredOff {}

/// The error that ends the asking when the computer is to be turned off.
#[must_use]
pub fn power_off() -> io::Error {
    io::Error::other(PoweredOff)
}

/// Whether `err` says that somebody asked for the computer to be turned off.
#[must_use]
pub fn is_power_off(err: &io::Error) -> bool {
    err.get_ref().is_some_and(<dyn std::error::Error + Send + Sync>::is::<PoweredOff>)
}

/// What came from a place.
#[derive(Debug)]
pub struct Answer {
    /// The place, as the others are told of it: `at the screen`, `on the
    /// serial console ttyS0`, `by the key server at 10.0.0.7`, `with the
    /// security key`.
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

    /// Waits for the next answer, with nothing asked anew.
    ///
    /// # Errors
    ///
    /// As [`People::ask`].
    fn hear(&mut self) -> io::Result<Answer>;

    /// Tells every place.
    fn tell(&mut self, what: &Tell);

    /// Tells the place of the security keys, and no other. What comes of it
    /// is [`Reply::SecurityKey`] or [`Reply::Key`].
    fn order(&mut self, order: Order);
}

/// A place's ear: what it is told, and a descriptor that is readable once
/// it is told something, to wait for beside a keyboard.
#[derive(Debug)]
pub struct Ear<T = Tell> {
    told: Receiver<T>,
    bell: PipeReader,
    /// Whether [`Ear::is_over`] heard that it is.
    over: bool,
}

/// What tells an [`Ear`].
struct Mouth<T> {
    tell: Sender<T>,
    ring: PipeWriter,
}

impl<T> Mouth<T> {
    /// Tells it `what`; false once it is gone.
    fn say(&mut self, what: T) -> bool {
        self.tell.send(what).is_ok() && self.ring.write_all(&[0]).is_ok()
    }
}

/// An ear, and what tells it.
fn ear<T>() -> io::Result<(Mouth<T>, Ear<T>)> {
    let (tell, told) = mpsc::channel();
    let (bell, ring) = io::pipe()?;
    Ok((Mouth { tell, ring }, Ear { told, bell, over: false }))
}

impl<T> Ear<T> {
    /// The next that it is told; `None` if there is nothing new. To be
    /// called until then whenever the descriptor is readable.
    ///
    /// # Errors
    ///
    /// If nobody will tell it anything any more, which ends the place.
    pub fn next(&mut self) -> io::Result<Option<T>> {
        match self.told.try_recv() {
            Ok(told) => {
                // One byte for each: the descriptor is readable as long as
                // there is more.
                self.bell.read_exact(&mut [0])?;
                Ok(Some(told))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
}

impl Ear {
    /// Whether the place is to end: the disk is open, or nobody tells it
    /// anything any more. For one that shows nothing of what it is told.
    pub fn is_over(&mut self) -> bool {
        while !self.over {
            match self.next() {
                Ok(None) => return false,
                Ok(Some(Tell::Open(_))) | Err(_) => self.over = true,
                Ok(Some(_)) => {}
            }
        }
        true
    }
}

impl<T> AsFd for Ear<T> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.bell.as_fd()
    }
}

/// Makes the places, when somebody is first asked.
type Places = Box<dyn FnOnce(&mut Everywhere)>;

/// Every place, each in its thread.
pub struct Everywhere {
    places: Vec<Mouth<Tell>>,
    /// What tells the place of the security keys.
    orders: Option<Mouth<Order>>,
    answers: Receiver<Answer>,
    /// Kept for [`Everywhere::add`].
    answer: Option<Sender<Answer>>,
    later: Option<Places>,
    /// Each place's thread holds one of `running` while it runs, and
    /// `ended` fails once none does.
    running: Option<Sender<()>>,
    ended: Receiver<()>,
}

impl Everywhere {
    /// No place yet.
    #[must_use]
    pub fn new() -> Everywhere {
        let (answer, answers) = mpsc::channel();
        let (running, ended) = mpsc::channel();
        let (answer, running) = (Some(answer), Some(running));
        let places = Vec::new();
        Everywhere { places, orders: None, answers, answer, later: None, running, ended }
    }

    /// No place yet, and `places` makes them when somebody is first asked.
    #[must_use]
    pub fn when_asked(places: impl FnOnce(&mut Everywhere) + 'static) -> Everywhere {
        Everywhere { later: Some(Box::new(places)), ..Everywhere::new() }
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
        let (Some(answer), Some(running)) = (self.answer.clone(), self.running.clone()) else {
            return Ok(());
        };
        let (mouth, ear) = ear()?;
        thread::Builder::new().name(name.to_owned()).spawn(move || {
            run(ear, answer);
            drop(running);
        })?;
        self.places.push(mouth);
        Ok(())
    }

    /// [`Everywhere::add`], for the place that takes [`People::order`].
    ///
    /// # Errors
    ///
    /// As [`Everywhere::add`].
    pub fn add_ordered(
        &mut self,
        name: &str,
        run: impl FnOnce(Ear, Ear<Order>, Sender<Answer>) + Send + 'static,
    ) -> io::Result<()> {
        let (mouth, orders) = ear()?;
        self.add(name, move |ear, answers| run(ear, orders, answers))?;
        self.orders = Some(mouth);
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
        if let Some(places) = self.later.take() {
            places(self);
        }
        // From here on the places alone keep the channel: once all have
        // ended, waiting for an answer fails instead of lasting for good.
        self.answer = None;
        self.tell(&Tell::Ask(question.clone()));
        self.hear()
    }

    fn hear(&mut self) -> io::Result<Answer> {
        let answer = self.answers.recv().map_err(|_| {
            io::Error::new(io::ErrorKind::NotFound, "there is no keyboard and no line to ask on")
        })?;
        match answer.reply {
            Reply::PowerOff => Err(power_off()),
            _ => Ok(answer),
        }
    }

    fn tell(&mut self, what: &Tell) {
        // A place that ended is told nothing any more.
        self.places.retain_mut(|place| place.say(what.clone()));
        // The program ends after this: the screen is let go of and the
        // lines have sent their words first. A line held back by XOFF for
        // good is not waited for.
        if matches!(what, Tell::Open(_)) {
            self.running = None;
            let _ = self.ended.recv_timeout(ENDING);
        }
    }

    fn order(&mut self, order: Order) {
        // A place that ended said so as the last it did, which is heard
        // after this.
        if let Some(orders) = &mut self.orders
            && !orders.say(order)
        {
            self.orders = None;
        }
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
                        let reply = Reply::Secret(What::Pin, Zeroizing::new(text.into()));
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
        let ((one, by_one), (two, by_two)) = (mpsc::channel(), mpsc::channel());
        let mut people = Everywhere::new();
        people.add("one", place("", one)).unwrap();
        people.add("two", place("two", two)).unwrap();
        let answer = people.ask(&question(What::Pin)).unwrap();
        assert_eq!(answer.place, "two");
        let open = Tell::Open(Some(answer.place));
        people.tell(&open);
        let [by_one, by_two] = [by_one, by_two].map(|heard| heard.iter().collect::<Vec<Tell>>());
        assert_eq!(by_one, [Tell::Ask(question(What::Pin)), open.clone()]);
        assert_eq!(by_two, [open]);
    }

    #[test]
    fn the_places_are_made_by_the_first_question_and_waited_for_once_open() {
        let (heard, hears) = mpsc::channel();
        let (made, making) = mpsc::channel();
        let mut people = Everywhere::when_asked(move |people| {
            made.send(()).unwrap();
            people.add("one", place("one", heard)).unwrap();
        });
        assert!(making.try_recv().is_err());
        people.ask(&question(What::Passphrase)).unwrap();
        assert!(making.try_recv().is_ok());
        people.tell(&Tell::Open(None));
        // The place has ended by now, so nothing is left to hear.
        assert_eq!(hears.try_iter().collect::<Vec<_>>(), [Tell::Open(None)]);
        assert!(matches!(hears.recv(), Err(mpsc::RecvError)));
    }

    #[test]
    fn turning_off_ends_the_asking_and_a_typed_answer_is_not_written_out() {
        let mut people = Everywhere::new();
        people
            .add("one", |mut ear, answers| {
                while ear.next().is_ok_and(|tell| tell.is_none()) {}
                let _ = answers.send(Answer { place: "x".into(), reply: Reply::PowerOff });
            })
            .unwrap();
        let err = people.ask(&question(What::Pin)).unwrap_err();
        assert!(is_power_off(&err));
        assert!(!is_power_off(&io::Error::other("no")));
        let typed = Reply::Secret(What::KeyPin, Zeroizing::new("hunter2".into()));
        let answer = Answer { place: "at the screen".into(), reply: typed };
        assert!(!format!("{answer:?}").contains("hunter2"));
    }

    #[test]
    fn with_nobody_left_to_ask_it_does_not_wait() {
        let mut people = Everywhere::new();
        people.add("gone", |_, _| {}).unwrap();
        assert!(people.ask(&question(What::Passphrase)).is_err());
        assert!(Everywhere::new().ask(&question(What::Passphrase)).is_err());
    }
}
