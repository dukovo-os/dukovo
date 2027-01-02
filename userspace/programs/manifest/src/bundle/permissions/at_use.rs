// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The permissions that a person is asked for while an app runs (ADR 1270):
//! which they are, how long a yes to each holds, where one stands, and what
//! bundled(8) and windowd(8) say to each other of them.
//!
//! bundled keeps the answers and knows which app a process is. windowd knows
//! which press led to a request, and draws the question. windowd connects to
//! bundled's socket and says [`LINK`]; bundled looks at who connects, as
//! the kernel tells it, and takes nothing from another program. Each side
//! then says lines, tab-separated, at any time: windowd an [`Ask`], bundled a
//! [`Told`]. Neither waits for the other, and an app never speaks here.
//!
//! The link carries two more questions, the other way: whether the person pressed
//! a button that an app has on its page in Settings ([`Told::Press`]), and
//! whether they pressed anything there at all ([`Told::Did`]). bundled knows the
//! button and windowd the press, so the button's command runs only where both
//! agree (ADR 1273), and Settings gives an app a permission back only for a press
//! of the person's.
//!
//! bundled also says which apps are of a later maker than their ID had first
//! ([`Told::Maker`]), for windowd keeps the keys that the person gave an app
//! under the name that goes with its maker ([`said_of`](crate::bundle::said_of),
//! ADR 1291).
//!
//! What holds an app to a permission inside bundled reads it there. A
//! service of its own, such as a camera's, will follow its apps on this link
//! as windowd does.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;

use crate::bundle::is_developed;

/// The request that opens the link, without its newline.
pub const LINK: &str = "permissions";

/// The longest line of the link: the longest ID and name and what stands
/// around them.
pub const LINE_MAX: usize = 1024;

/// The most bytes of an app's name in a [`Told::Run`]. bundled cuts a longer
/// one.
pub const NAME_MAX: usize = 256;

/// A permission that is asked for while the app runs. Its name and words are
/// the list's ([`super::LIST`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// To be given what a window or a screen shows. The person picks which,
    /// each time.
    ScreenCapture,
    /// To press and type in the person's place.
    InputControl,
    /// To read the person's name, email and signing key from Git's
    /// settings. docd(8) reads them for the app.
    GitSettings,
    /// To have the system's Terminal in a place of its window. windowd(1)
    /// lays it there, and the app neither reads it nor types in it.
    Terminal,
    /// To list the fonts that the person installed. The list reserves its
    /// name: no manifest names it until something lists those fonts.
    Fonts,
}

/// For how long the person can give a [`Kind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// Until they take it back.
    Kept,
    /// Until they take it back, or for this run alone.
    KeptOrOnce,
    /// For this run alone: nobody is to forget that they gave it.
    Once,
}

impl Kind {
    /// Every kind.
    pub const ALL: [Kind; 5] =
        [Kind::ScreenCapture, Kind::InputControl, Kind::GitSettings, Kind::Terminal, Kind::Fonts];

    /// Its name in a manifest and in the list.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Kind::ScreenCapture => "screen.capture",
            Kind::InputControl => "input.control",
            Kind::GitSettings => "git.settings",
            Kind::Terminal => "terminal",
            Kind::Fonts => "fonts",
        }
    }

    /// The kind that `name` names.
    #[must_use]
    pub fn of(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// For how long the person can give it to the app `id`. One that runs
    /// from its developer's folder gets nothing for good that watches the
    /// person or stands in for them: any program of theirs can change such a
    /// folder (ADR 1252).
    #[must_use]
    pub fn holds(self, id: &str) -> Holds {
        match self {
            Kind::ScreenCapture if is_developed(id) => Holds::Once,
            Kind::ScreenCapture => Holds::KeptOrOnce,
            Kind::InputControl => Holds::Once,
            Kind::GitSettings | Kind::Terminal | Kind::Fonts => Holds::Kept,
        }
    }
}

/// What a person says to the question for a [`Kind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Allow it, until they take it back.
    Allow,
    /// Allow it until the app closes or the session locks.
    Once,
    /// Don't allow it.
    Never,
}

impl Said {
    /// Every answer.
    pub const ALL: [Said; 3] = [Said::Allow, Said::Once, Said::Never];

    fn word(self) -> &'static str {
        match self {
            Said::Allow => "allow",
            Said::Once => "once",
            Said::Never => "never",
        }
    }

    /// Whether the question for what `holds` so long has this answer.
    #[must_use]
    pub fn is_for(self, holds: Holds) -> bool {
        match self {
            Said::Allow => holds != Holds::Once,
            Said::Once => holds != Holds::Kept,
            Said::Never => true,
        }
    }
}

/// Where a [`Kind`] stands for one run of an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The app's manifest does not ask for it, so nobody is asked.
    Undeclared,
    /// The person was not asked.
    NotAsked,
    /// The app may.
    Granted,
    /// This run may, until it ends or the session locks.
    GrantedOnce,
    /// The person said no, or took it back.
    Denied,
}

impl State {
    /// Every state.
    pub const ALL: [State; 5] =
        [State::Undeclared, State::NotAsked, State::Granted, State::GrantedOnce, State::Denied];

    /// Its word on the link.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            State::Undeclared => "undeclared",
            State::NotAsked => "not-asked",
            State::Granted => "granted",
            State::GrantedOnce => "granted-once",
            State::Denied => "denied",
        }
    }

    /// Whether the app may.
    #[must_use]
    pub const fn gives(self) -> bool {
        matches!(self, State::Granted | State::GrantedOnce)
    }
}

/// What windowd says to bundled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Where the permissions of the process `process` stand, now and at each
    /// change, until it ends: [`Told::Run`] and a [`Told::State`] for each
    /// kind, or [`Told::NoRun`].
    Follow {
        /// The process, as the kernel names it on the app's connection.
        process: u64,
    },
    /// The person answered the question for `kind` that `process` brought up.
    /// The [`Told::State`] that follows says what came of it.
    Answer {
        /// The process.
        process: u64,
        /// What it asked for.
        kind: Kind,
        /// What they said.
        said: Said,
    },
    /// `process` was let use `kind`. What it did with it is not said.
    Used {
        /// The process.
        process: u64,
        /// What it used.
        kind: Kind,
    },
    /// The session was locked: what holds once ends.
    Locked,
    /// What came of [`Told::Press`] or [`Told::Did`] `number`.
    Ran {
        /// Which.
        number: u64,
        /// Whether the person pressed it, and for a button, the app was told or
        /// is started.
        ran: bool,
    },
}

/// What bundled says to windowd.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// `process` is a run of the app `id`.
    Run {
        /// The process.
        process: u64,
        /// The app's ID.
        id: String,
        /// What its manifest calls it, on one line, of at most [`NAME_MAX`]
        /// bytes.
        name: String,
    },
    /// `process` is no app that authd(8) started, or ended.
    NoRun {
        /// The process.
        process: u64,
    },
    /// Where `kind` stands for `process` from now on.
    State {
        /// The process.
        process: u64,
        /// Which permission.
        kind: Kind,
        /// Where it stands.
        state: State,
    },
    /// Settings, the process `process`, says that the person pressed the
    /// button of `command` on the page of the app `id`, by the event with
    /// this serial. bundled knows that it is Settings, and that the app's
    /// manifest has the button. [`Ask::Ran`] is the answer.
    Press {
        /// Its number, which no other on this link has.
        number: u64,
        /// The process of Settings.
        process: u64,
        /// The serial of the event that Settings was told of the press by, 0
        /// for an act that reaches a program as no event.
        serial: u32,
        /// The app's ID.
        id: String,
        /// The command's ID.
        command: String,
    },
    /// Settings, the process `process`, says that the person did something in its
    /// window by the event with this serial, which only they may do. bundled
    /// knows that it is Settings, and does it itself. [`Ask::Ran`] is the answer.
    Did {
        /// Its number, which no other on this link has.
        number: u64,
        /// The process of Settings.
        process: u64,
        /// The serial, as in [`Told::Press`].
        serial: u32,
    },
    /// The person's app `id` is of a later maker than the first that the ID
    /// had on this computer. It holds from the next [`Told::Makers`] on.
    Maker {
        /// The app's full ID.
        id: String,
        /// The number of its maker, from 0.
        maker: u32,
    },
    /// Every app that came with no [`Told::Maker`] since the last of these is
    /// of the first maker of its ID. It is said as the link opens and after
    /// each change.
    Makers,
}

/// The number of a process.
fn number(word: &str) -> Option<u64> {
    word.parse().ok()
}

impl Ask {
    /// The line, with its newline.
    #[must_use]
    pub fn line(self) -> String {
        match self {
            Ask::Follow { process } => format!("follow\t{process}\n"),
            Ask::Answer { process, kind, said } => {
                format!("answer\t{process}\t{}\t{}\n", kind.name(), said.word())
            }
            Ask::Used { process, kind } => format!("used\t{process}\t{}\n", kind.name()),
            Ask::Locked => "locked\n".into(),
            Ask::Ran { number, ran } => {
                format!("ran\t{number}\t{}\n", if ran { "yes" } else { "no" })
            }
        }
    }

    /// What `line` says, which has no newline; nothing for one that is none
    /// of these.
    #[must_use]
    pub fn read(line: &str) -> Option<Ask> {
        let mut words = line.split('\t');
        let word = words.next()?;
        let ask = match word {
            "follow" => Ask::Follow { process: number(words.next()?)? },
            "answer" => {
                let (process, kind) = (number(words.next()?)?, Kind::of(words.next()?)?);
                let said = words.next()?;
                let said = Said::ALL.into_iter().find(|one| one.word() == said)?;
                Ask::Answer { process, kind, said }
            }
            "used" => Ask::Used { process: number(words.next()?)?, kind: Kind::of(words.next()?)? },
            "locked" => Ask::Locked,
            "ran" => {
                let number = number(words.next()?)?;
                let ran = match words.next()? {
                    "yes" => true,
                    "no" => false,
                    _ => return None,
                };
                Ask::Ran { number, ran }
            }
            _ => return None,
        };
        words.next().is_none().then_some(ask)
    }
}

impl Told {
    /// The line, with its newline. A name's control characters are spaces.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Told::Run { process, id, name } => {
                let name = name.replace(|letter: char| letter.is_control(), " ");
                format!("run\t{process}\t{id}\t{name}\n")
            }
            Told::NoRun { process } => format!("no-run\t{process}\n"),
            Told::State { process, kind, state } => {
                format!("state\t{process}\t{}\t{}\n", kind.name(), state.word())
            }
            Told::Press { number, process, serial, id, command } => {
                format!("press\t{number}\t{process}\t{serial}\t{id}\t{command}\n")
            }
            Told::Did { number, process, serial } => {
                format!("did\t{number}\t{process}\t{serial}\n")
            }
            Told::Maker { id, maker } => format!("maker\t{maker}\t{id}\n"),
            Told::Makers => "makers\n".into(),
        }
    }

    /// What `line` says, which has no newline; nothing for one that is none
    /// of these.
    #[must_use]
    pub fn read(line: &str) -> Option<Told> {
        let mut words = line.split('\t');
        let word = words.next()?;
        if word == "makers" {
            return words.next().is_none().then_some(Told::Makers);
        }
        let process = number(words.next()?)?;
        let told = match word {
            "run" => {
                let (id, name) = (words.next()?.to_owned(), words.next()?.to_owned());
                (!id.is_empty() && name.len() <= NAME_MAX).then_some(Told::Run {
                    process,
                    id,
                    name,
                })?
            }
            "no-run" => Told::NoRun { process },
            "state" => {
                let (kind, state) = (Kind::of(words.next()?)?, words.next()?);
                let state = State::ALL.into_iter().find(|one| one.word() == state)?;
                Told::State { process, kind, state }
            }
            "maker" => {
                // The number is the maker's.
                let id = words.next().filter(|id| !id.is_empty())?.into();
                Told::Maker { id, maker: u32::try_from(process).ok()? }
            }
            "press" => {
                // The first number is the question's.
                let (number, process) = (process, number(words.next()?)?);
                let serial = words.next()?.parse().ok()?;
                let (id, command) = (words.next()?.to_owned(), words.next()?.to_owned());
                (!id.is_empty() && !command.is_empty()).then_some(Told::Press {
                    number,
                    process,
                    serial,
                    id,
                    command,
                })?
            }
            "did" => {
                let (number, process) = (process, number(words.next()?)?);
                Told::Did { number, process, serial: words.next()?.parse().ok()? }
            }
            _ => return None,
        };
        words.next().is_none().then_some(told)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{LIST, Takes, Tier, find};
    use super::*;

    #[test]
    fn each_kind_is_a_permission_of_the_list_that_is_asked_at_use_and_no_other_is() {
        for kind in Kind::ALL {
            let listed = find(kind.name()).unwrap();
            assert_eq!((listed.tier, listed.takes), (Tier::AtUse, Takes::Nothing), "{kind:?}");
            // Nothing lists a person's fonts yet, so nobody is asked for them.
            assert_eq!(listed.reserved_until.is_some(), kind == Kind::Fonts, "{kind:?}");
            assert_eq!(Kind::of(listed.name), Some(kind));
        }
        let at_use = LIST.iter().filter(|listed| listed.tier == Tier::AtUse);
        assert_eq!(at_use.count(), Kind::ALL.len());
    }

    #[test]
    fn mouse_and_keys_are_never_given_for_good_nor_the_screen_to_an_app_in_the_making() {
        // Allow, only this time, and don't allow.
        let answers = |kind: Kind, id| Said::ALL.map(|said| said.is_for(kind.holds(id)));
        let (installed, made) = ("org.lantern.meeting", "org.lantern.meeting.dev");
        assert_eq!(answers(Kind::ScreenCapture, installed), [true, true, true]);
        assert_eq!(answers(Kind::ScreenCapture, made), [false, true, true]);
        for id in [installed, made] {
            assert_eq!(answers(Kind::InputControl, id), [false, true, true]);
            assert_eq!(answers(Kind::Fonts, id), [true, false, true]);
            assert_eq!(answers(Kind::GitSettings, id), [true, false, true]);
            assert_eq!(answers(Kind::Terminal, id), [true, false, true]);
        }
    }

    #[test]
    fn each_line_reads_as_it_was_written() {
        let (process, kind) = (71, Kind::ScreenCapture);
        let follow = [Ask::Follow { process }, Ask::Used { process, kind }, Ask::Locked];
        let answers = Said::ALL.map(|said| Ask::Answer { process, kind, said });
        let ran = [true, false].map(|ran| Ask::Ran { number: 7, ran });
        for ask in follow.into_iter().chain(answers).chain(ran) {
            let line = ask.line();
            assert_eq!(line.strip_suffix('\n').and_then(Ask::read), Some(ask), "{line:?}");
        }
        let (id, name) = ("org.lantern.meeting".to_owned(), "Meeting".to_owned());
        let states = State::ALL.map(|state| Told::State { process, kind, state });
        let command = "log.open".to_owned();
        let press = Told::Press { number: 7, process, serial: 31, id: id.clone(), command };
        let did = Told::Did { number: 8, process, serial: 32 };
        let maker = Told::Maker { id: id.clone(), maker: 2 };
        let run = Told::Run { process, id, name };
        let others = [press, did, maker, Told::Makers, run, Told::NoRun { process }];
        for told in others.iter().chain(&states) {
            let line = told.line();
            assert_eq!(line.strip_suffix('\n').and_then(Told::read).as_ref(), Some(told));
        }
    }

    #[test]
    fn a_name_makes_no_line_and_no_word_of_its_own() {
        let name = "Meeting\tx\nstate\t71\tfonts\tgranted".to_owned();
        let line = Told::Run { process: 71, id: "org.lantern.meeting".into(), name }.line();
        assert_eq!(line.matches('\n').count(), 1);
        let read = Told::read(line.trim_end_matches('\n'));
        assert!(
            matches!(read, Some(Told::Run { name, .. }) if name.starts_with("Meeting x state"))
        );
    }

    #[test]
    fn a_line_with_too_little_or_too_much_or_another_kind_is_none() {
        for line in [
            "",
            "follow",
            "follow\tme",
            "follow\t71\t72",
            "locked\t71",
            "used\t71\tdevices.camera",
            "answer\t71\tscreen.capture\talways",
            "answer\t71\tscreen.capture",
            "ran\t7",
            "ran\t7\tperhaps",
            "ran\t7\tyes\tno",
        ] {
            assert_eq!(Ask::read(line), None, "{line:?}");
        }
        for line in [
            "run\t71\t\tMeeting",
            "run\t71",
            "state\t71\tfonts\tyes",
            "no-run\t",
            "press\t7\t71\t31\torg.example.water",
            "press\t7\t71\t-1\torg.example.water\tlog.open",
            "press\t7\t71\t31\t\tlog.open",
            "did\t7\t71",
            "did\t7\t71\t-1",
            "did\t7\t71\t31\torg.example.water",
            "maker\t1",
            "maker\t1\t",
            "maker\t-1\torg.example.water",
            "maker\t4294967296\torg.example.water",
            "maker\t1\torg.example.water\t2",
            "makers\t1",
            "press\t7\t71\t31\torg.example.water\tlog.open\tmore",
        ] {
            assert_eq!(Told::read(line), None, "{line:?}");
        }
        let long = format!("run\t71\torg.lantern.meeting\t{}", "x".repeat(NAME_MAX + 1));
        assert_eq!(Told::read(&long), None);
    }
}
