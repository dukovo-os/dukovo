// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person at the screen has done with a drive (ADR 1223): the
//! `drives` requests, [`file_work::drives::Ask`] on the wire.
//!
//! authd takes one only from a program of the session in front, and asks on
//! the trusted prompt itself where something is to be asked: an
//! administrator for a drive that is to be everyone's, and for a locked one
//! its password or recovery key. [`crate::drives`] does the rest.
//!
//! What is on a drive was written by a stranger, and authd, which has
//! everyone's keys in its memory, reads none of it. Children of its own do,
//! as root with the tree alone. `authd --drive` does one thing with a drive,
//! in authd's own tree, where it can unmount it and mount it again. It
//! answers the program that asked by itself, however long it takes to write
//! out a slow stick, and goes on when that program ends, so that no drive is
//! left half way. `authd --unlock-drive` is the [`Helper`] that
//! reads a locked drive. It says which
//! keys the drive takes and tries those it is told, and none is ever in the
//! program that asked. A key that the person has kept is in their keyring
//! under the number that the drive was given when it was encrypted, and is
//! tried before anything is asked. It is kept only once it opened the drive with that
//! number, so a drive that pretends to be another gets no key of its own
//! kept in the other's place.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use accounts::request::{self, Answer, DriveLock, PlanWords, Prompted, Request};
use accounts::{User, shown};
use file_work::drives::{Ask, Drive, Kind, Refused};

use super::file_service::words::{NAME_MAX, clean, quoted, size};
use super::helper::{AUTHD, Helper};
use super::keyring::Keyring;
use super::yes::{NotYet, Tries};
use super::{Authd, Files, Peer, Prompting, administrator, desktop};
use crate::args::{Arg, Args};
use crate::elevate::{self, Tree};
use crate::unlock::{Locked, Takes, Wrong};
use crate::util::{self, Fail};
use crate::{at_screen, drives, eject};

/// The option of authd that is the helper's for a locked drive.
pub(super) const UNLOCK_OPTION: &str = "unlock-drive";

/// The option of the child that does one thing with a drive.
pub(super) const DO_OPTION: &str = "drive";

/// The connection of either, after the standard three: the helper's to
/// authd, and the other's to the program that asked.
const LINK: i32 = 3;

/// How long the helper has to read the drive, and to try a key: a password
/// is hashed a million times over, and a stick may have to wake up.
const ANSWERS_IN: Duration = Duration::from_secs(60);

/// The most bytes of a key's line. The longest password that BitLocker
/// takes has 256 characters.
const KEY_LINE_MAX: u64 = 4096;

/// The most drives that something is done with at once.
const JOBS_MAX: usize = 8;

/// How long the program that asked is kept waiting. Writing out a slow
/// stick takes its time, and is no faster for being given up.
const DONE_IN: Duration = Duration::from_hours(1);

/// The devices of the drives that something is done with, by the process
/// that does it.
pub(super) type Jobs = HashMap<i32, String>;

/// What the helper says.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Said {
    /// The drive is open.
    Open,
    /// It is locked: what opens it, and the name its key has in a keyring,
    /// [`entry`].
    Takes(DriveLock, String),
    /// The key does not open it.
    Wrong,
    /// It cannot be opened, for this reason.
    No(String),
}

impl Said {
    fn line(&self) -> String {
        match self {
            Said::Open => "open\n".into(),
            Said::Takes(lock, entry) => format!("takes {} {entry}\n", lock.word()),
            Said::Wrong => "wrong\n".into(),
            Said::No(why) => format!("no {}\n", why.replace('\n', " ")),
        }
    }

    fn read(line: &str) -> Option<Said> {
        match line.split_once(' ') {
            None if line == "open" => Some(Said::Open),
            None if line == "wrong" => Some(Said::Wrong),
            Some(("no", why)) => Some(Said::No(why.to_owned())),
            Some(("takes", rest)) => {
                let (lock, entry) = rest.split_once(' ')?;
                let (kind, number) = entry.split_once(' ')?;
                let is_entry = matches!(kind, "bitlocker" | "luks")
                    && number.len() == 32
                    && number.bytes().all(|b| b.is_ascii_hexdigit());
                is_entry.then_some(Said::Takes(DriveLock::from_word(lock)?, entry.to_owned()))
            }
            _ => None,
        }
    }
}

/// A key that is tried, wiped when dropped. Its bytes are not for a log.
struct Tried {
    key: Vec<u8>,
    /// Whether it is from the keyring.
    kept: bool,
    /// Whether the person wants it kept.
    keep: bool,
}

impl std::fmt::Debug for Tried {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tried {{ kept: {}, keep: {} }}", self.kept, self.keep)
    }
}

impl Drop for Tried {
    fn drop(&mut self) {
        accounts::wipe(&mut self.key);
    }
}

/// A locked drive that a person has opened, on the connection that asks.
pub(super) struct Unlocking {
    helper: Helper,
    /// The request, to hold while its prompt is open.
    asked: String,
    /// The drive's name.
    name: String,
    /// The line about it on the prompt.
    about: String,
    /// Whose request it is, and the screen session it is asked in.
    person: (u32, String),
    session: u64,
    /// What opens it, and its key's name in a keyring, once the helper said
    /// so.
    takes: Option<(DriveLock, String)>,
    /// The key that the helper tries now.
    tried: Option<Tried>,
    /// Until when the helper has to say something, while it has to.
    until: Option<Instant>,
}

impl Unlocking {
    /// The connection to the helper, while it has to say something, and
    /// until when.
    pub(super) fn listens(&self) -> Option<(BorrowedFd<'_>, Instant)> {
        self.until.map(|until| (self.helper.link(), until))
    }

    /// Has the helper try a key.
    fn tries(&mut self, tried: Tried, now: Instant) -> Result<(), String> {
        let mut key = request::hex(&tried.key).into_bytes();
        // The end of the line goes by itself: with it the text would have
        // to move, and leave the key where it was.
        let told = self.helper.tell(&key).and_then(|()| self.helper.tell(b"\n"));
        accounts::wipe(&mut key);
        self.tried = Some(tried);
        self.until = Some(now + ANSWERS_IN);
        told
    }

    /// What comes after `said`, with the person's `keyring` if it is open
    /// and the `wrong` keys they typed until now.
    fn next(&mut self, said: Said, keyring: Option<&Keyring>, wrong: &mut Tries) -> Next {
        self.until = None;
        match (said, self.tried.take(), &self.takes) {
            (Said::Open, tried, _) => Next::Opened(tried),
            (Said::No(why), ..) => Next::Ends(Refused::Failed(why)),
            (Said::Takes(lock, name), None, None) => {
                let kept = keyring.and_then(|keyring| keyring.get(&name));
                let kept = kept.map(|key| Tried { key: key.to_vec(), kept: true, keep: true });
                self.takes = Some((lock, name));
                kept.map_or(Next::Asks { lock, again: false }, Next::Tries)
            }
            (Said::Wrong, Some(tried), &Some((lock, _))) if tried.kept => {
                Next::Asks { lock, again: false }
            }
            (Said::Wrong, Some(_), &Some((lock, _))) if wrong.again() => {
                Next::Asks { lock, again: true }
            }
            (Said::Wrong, Some(_), Some(_)) => Next::Ends(Refused::Canceled),
            (Said::Takes(..) | Said::Wrong, ..) => {
                Next::Ends(Refused::Failed("authd's helper answered what was not asked".into()))
            }
        }
    }

    /// Has the person's `keyring` keep `tried`, which opened the drive, if
    /// they want that. One in there that did not open it stays otherwise:
    /// the number can be copied to another drive, and the key be right for
    /// the one it is of.
    fn keep(&self, tried: &Tried, keyring: &mut Keyring) -> Result<(), String> {
        match &self.takes {
            Some((_, name)) if tried.keep && !tried.kept => keyring.keep(name, &tried.key),
            _ => Ok(()),
        }
    }

    /// The prompt for its key.
    fn prompting(&self, lock: DriveLock, again: bool, keeps: bool) -> Prompting {
        Prompting::Drive {
            session: self.session,
            name: self.person.1.clone(),
            again,
            lock,
            keeps,
            drive: clean(&self.name, NAME_MAX),
            about: self.about.clone(),
        }
    }
}

/// What comes after a word of the helper's.
#[derive(Debug)]
enum Next {
    /// This key is tried.
    Tries(Tried),
    /// The person is asked for one, again after a wrong one.
    Asks { lock: DriveLock, again: bool },
    /// The drive is open, with this key if it needed one.
    Opened(Option<Tried>),
    /// It stays locked.
    Ends(Refused),
}

/// `refused` as authd answers it.
fn no(refused: &Refused) -> Answer {
    // Its texts and numbers always have a JSON form.
    Answer::Refused(serde_json::to_string(refused).unwrap_or_default())
}

fn failed(why: impl Into<String>) -> Answer {
    no(&Refused::Failed(why.into()))
}

/// The answer to a program whose prompt was closed, or whose session ended
/// while it was open.
pub(super) fn canceled() -> Answer {
    no(&Refused::Canceled)
}

/// The answer when the helper takes too long.
pub(super) fn too_late() -> Answer {
    failed("the drive does not answer")
}

/// The name of the keyring's entry for the drive locked with `kind`,
/// `BitLocker` or `LUKS`, and given `number` when it was.
fn entry(kind: &str, number: &[u8]) -> String {
    format!("{} {}", kind.to_ascii_lowercase(), request::hex(number))
}

/// The line about `drive` when its key is asked for.
fn locked_words(drive: &Drive) -> String {
    let lock = drive.format.as_deref().unwrap_or("encryption");
    let what = format!("{}, locked with {lock}.", size(drive.size));
    // Only what comes in by USB is given to the person at the screen.
    if drive.kind == Kind::Usb { what } else { format!("{what} Everyone here can read it then.") }
}

/// What an administrator is asked before `drive` is everyone's, or is no
/// longer.
fn everyone_words(drive: &Drive, name: &str, everyone: bool) -> PlanWords {
    let name = quoted(name);
    let what = match &drive.format {
        Some(format) => format!("{}, {}", size(drive.size), clean(format, NAME_MAX)),
        None => size(drive.size),
    };
    let work = PlanWords { what: vec![what], ..PlanWords::default() };
    if everyone {
        let warning = "Everyone may then open, change and delete all that is on it.";
        PlanWords {
            heading: format!("Let everyone here use {name}?"),
            warnings: vec![warning.into()],
            ..work
        }
    } else {
        let (heading, whose) = if drive.kind == Kind::Usb {
            let whose = "No other person here can open it while it is plugged in.";
            (format!("Keep {name} for whoever plugs it in?"), whose)
        } else {
            // It is root's then, and open to all.
            let whose = "Everyone can still open all that is on it.";
            (format!("Let only administrators change what is on {name}?"), whose)
        };
        PlanWords { heading, places: vec![whose.into()], ..work }
    }
}

impl Authd {
    /// A `drives` request of client `i`, with what was typed on its prompt,
    /// if it had one. None while there is nothing to answer yet.
    pub(super) fn drives(
        &mut self,
        i: usize,
        files: &Files,
        asked: &str,
        typed: Option<&Prompted>,
        peer: Peer,
        now: Instant,
    ) -> Option<(Answer, Instant)> {
        let ask: Ask = match serde_json::from_str(asked) {
            Ok(ask) => ask,
            Err(err) => return Some((failed(err.to_string()), now)),
        };
        // Looked at again after each prompt, which may have been open for
        // minutes.
        let session = self.screens.of_login(peer.login, peer.user);
        let person = files.users.entries().find(|user| user.uid == peer.user);
        let front = at_screen::person() == Some(peer.user);
        let (Some(session), Some(person), true) = (session, person, front) else {
            return Some((no(&Refused::NotAllowed), now));
        };
        match ask {
            Ask::Unlock { name } if self.clients[i].unlocking.is_none() => {
                match self.starts_unlocking(i, (asked, &name), person, session, now) {
                    Ok(()) => None,
                    Err(refused) => Some((no(&refused), now)),
                }
            }
            Ask::Unlock { .. } => self.key_typed(i, typed, now).map(|answer| (answer, now)),
            Ask::Everyone { ref name, everyone } => {
                self.everyone(i, files, (asked, name, everyone), typed, session, peer, now)
            }
            Ask::Eject { ref name } | Ask::Rename { ref name, .. } => {
                Some(match drives::drive(name, person.uid) {
                    Ok(drive) => self.does(i, &drive, asked, person, now),
                    Err(refused) => (no(&refused), now),
                })
            }
        }
    }

    /// Has a drive be everyone's, or no longer, once an administrator said
    /// yes to it.
    #[allow(clippy::too_many_arguments)]
    fn everyone(
        &mut self,
        i: usize,
        files: &Files,
        (asked, name, everyone): (&str, &str, bool),
        typed: Option<&Prompted>,
        session: u64,
        peer: Peer,
        now: Instant,
    ) -> Option<(Answer, Instant)> {
        let Ok(person) = administrator(files, peer) else {
            audit!("{}, not an administrator, asked to say whose a drive is", peer.source());
            return Some((no(&Refused::NotAllowed), now));
        };
        let found = drives::drive(name, person.uid);
        let drive = match found.and_then(|drive| drives::shareable(&drive).map(|_| drive.clone())) {
            Ok(drive) => drive,
            Err(refused) => return Some((no(&refused), now)),
        };
        // The yes is for the drive that the prompt was about, and not for
        // another one that got its name meanwhile.
        if self.clients[i].shown.as_ref().is_some_and(|shown| *shown != drive) {
            return Some((no(&Refused::Gone), now));
        }
        let password = match typed {
            Some(Prompted::Password(password)) => Some(&password[..]),
            _ => None,
        };
        let how = match self.yes_of(i, files, person, password, now) {
            Ok(how) => how,
            Err(NotYet::Ask { again }) => {
                let work = everyone_words(&drive, name, everyone);
                let name = person.name.clone();
                self.prompting = Some(Prompting::Plan { session, name, again, work });
                self.clients[i].shown = Some(drive);
                // Not given: the request waits for the prompt.
                return Some((canceled(), now));
            }
            Err(NotYet::Canceled(at)) => return Some((canceled(), at)),
            Err(NotYet::Failed(why, at)) => return Some((failed(why), at)),
        };
        audit!(
            "{} allowed ({how}) that {} is {}, for process {}",
            shown(&person.name),
            quoted(name),
            if everyone { "everyone's" } else { "no longer everyone's" },
            peer.process
        );
        Some(self.does(i, &drive, asked, person, now))
    }

    /// Has `asked` done for `person` with `drive`, by a child that
    /// answers client `i` itself and ends the connection. The answer
    /// returned here is authd's own, for a child that does not end in time.
    fn does(
        &mut self,
        i: usize,
        drive: &Drive,
        asked: &str,
        person: &User,
        now: Instant,
    ) -> (Answer, Instant) {
        if self.drive_jobs.values().any(|busy| *busy == drive.device) {
            return (failed("something is being done with it already"), now);
        }
        if self.drive_jobs.len() >= JOBS_MAX {
            return (failed("something is being done with too many drives already"), now);
        }
        let (option, uid) = (format!("--{DO_OPTION}"), person.uid.to_string());
        // Its texts and numbers always have a JSON form.
        let of = serde_json::to_string(drive).unwrap_or_default();
        let words = [option.as_bytes(), uid.as_bytes(), asked.as_bytes(), of.as_bytes()];
        let args = [&[&b"authd"[..]][..], &words].concat();
        let log = io::stderr();
        let mut fds = vec![log.as_fd(); LINK as usize];
        fds.push(self.clients[i].stream.as_fd());
        // Not in the person's own domain: one that is full would leave the
        // drive unmounted half way.
        let child = elevate::start_alone(AUTHD, &args, &fds, Tree::Whole, None);
        match child.map(i32::try_from) {
            Ok(Ok(process)) => {
                self.drive_jobs.insert(process, drive.device.clone());
                self.clients[i].doing = Some(process);
                (failed("it takes too long"), now + DONE_IN)
            }
            Ok(Err(err)) => (failed(err.to_string()), now),
            Err(why) => {
                eprintln!("authd: {why}");
                (failed(why), now)
            }
        }
    }

    /// Whether the child `process`, which ended, did something with a drive.
    /// It has answered, unless something ended it.
    pub(super) fn drive_job_ended(&mut self, process: i32, now: Instant) -> bool {
        let was = self.drive_jobs.remove(&process).is_some();
        for client in self.clients.iter_mut().filter(|client| client.doing == Some(process)) {
            client.answer(&failed("what was to do it ended"), now, now);
        }
        was
    }

    /// Starts the helper that opens the locked drive `name` for `person`,
    /// asked for with `asked` by client `i`.
    fn starts_unlocking(
        &mut self,
        i: usize,
        (asked, name): (&str, &str),
        person: &User,
        session: u64,
        now: Instant,
    ) -> Result<(), Refused> {
        let theirs = |client: &super::Client| {
            client.peer.user == person.uid && client.unlocking.is_some() && !client.done
        };
        if self.clients.iter().any(theirs) {
            return Err(Refused::Failed("another drive is being unlocked".into()));
        }
        let drive = drives::locked(name, person.uid)?;
        let log = io::stderr();
        let given = [log.as_fd(); LINK as usize];
        let domain = self.people.of(person);
        let helper = Helper::start(UNLOCK_OPTION, &drive.device, &given, person, domain);
        let helper = helper.map_err(|why| {
            eprintln!("authd: {why}");
            Refused::Failed(why)
        })?;
        let client = &mut self.clients[i];
        client.deadline = now + ANSWERS_IN + super::REQUEST_TIME;
        client.unlocking = Some(Unlocking {
            helper,
            asked: asked.to_owned(),
            name: name.to_owned(),
            about: locked_words(&drive),
            person: (person.uid, person.name.clone()),
            session,
            takes: None,
            tried: None,
            until: Some(now + ANSWERS_IN),
        });
        Ok(())
    }

    /// Has the key that client `i`'s person typed tried. An answer is why it
    /// cannot be.
    fn key_typed(&mut self, i: usize, typed: Option<&Prompted>, now: Instant) -> Option<Answer> {
        let client = &mut self.clients[i];
        let Some(unlocking) = &mut client.unlocking else { return Some(canceled()) };
        let Some(Prompted::DriveKey { key, keep }) = typed else {
            return Some(failed("the prompt answered another kind of question"));
        };
        let tried = Tried { key: key.clone(), kept: false, keep: *keep };
        client.deadline = now + ANSWERS_IN + super::REQUEST_TIME;
        unlocking.tries(tried, now).err().map(failed)
    }

    /// Reads what the helper of client `i`'s request said, and goes on with
    /// it: tries the key that was kept, asks for one, or answers.
    pub(super) fn drive_said(&mut self, i: usize, now: Instant) {
        let client = &mut self.clients[i];
        let Some(unlocking) = &mut client.unlocking else { return };
        let said = match unlocking.helper.hear() {
            Ok(None) => return,
            Ok(Some(line)) => Said::read(&line)
                .unwrap_or_else(|| Said::No("authd's helper said something unknown".into())),
            Err(why) => Said::No(why),
        };
        let keyring = self.keyrings.get(&unlocking.person.0);
        let refused = match unlocking.next(said, keyring, &mut client.wrong) {
            Next::Tries(tried) => match unlocking.tries(tried, now) {
                Ok(()) => return,
                Err(why) => Refused::Failed(why),
            },
            Next::Asks { lock, again } => {
                let prompting = unlocking.prompting(lock, again, keyring.is_some());
                let request = Request::Drives { asked: unlocking.asked.clone(), typed: None };
                self.ask(i, request, prompting, now);
                return;
            }
            Next::Opened(tried) => {
                self.opened(i, tried.as_ref());
                self.clients[i].answer(&Answer::Done(String::new()), now, now);
                return;
            }
            Next::Ends(refused) => refused,
        };
        client.answer(&no(&refused), now, now);
    }

    /// Client `i`'s drive is open, with the key `tried` if it needed one:
    /// notes it, and keeps the key if its person wants that.
    fn opened(&mut self, i: usize, tried: Option<&Tried>) {
        let Some(unlocking) = &self.clients[i].unlocking else { return };
        let (uid, person) = &unlocking.person;
        let how = match tried {
            None => "it needs no key",
            Some(tried) if tried.kept => "with the key in their keyring",
            Some(_) => "with a key typed",
        };
        audit!("{} unlocked the drive {} ({how})", shown(person), quoted(&unlocking.name));
        if let (Some(tried), Some(keyring)) = (tried, self.keyrings.get_mut(uid))
            && let Err(why) = unlocking.keep(tried, keyring)
        {
            // The drive is open all the same.
            eprintln!("authd: keyring of {}: {why}", shown(person));
        }
    }
}

/// The connection of a child of authd's.
fn link() -> Result<UnixStream, Fail> {
    let link = sysapi::fd::handed_down(LINK);
    link.map(UnixStream::from).map_err(|err| util::failed(&"the connection", err))
}

/// The next word of the arguments of a child of authd's.
fn word(args: &mut Args) -> Result<String, Fail> {
    let word = match args.next()? {
        Some(Arg::Operand(word)) => word.into_string().ok(),
        _ => None,
    };
    word.ok_or_else(|| util::fail("this option is for authd alone".into()))
}

/// `authd --drive UID ASK DRIVE`: does what the person UID asks of DRIVE, and
/// answers the program that asked.
pub(super) fn does(args: &mut Args) -> Result<i32, Fail> {
    let (uid, asked, of) = (word(args)?, word(args)?, word(args)?);
    let read = (uid.parse(), serde_json::from_str::<Ask>(&asked), serde_json::from_str(&of));
    let (Ok(uid), Ok(ask), Ok(drive)) = read else {
        return Err(util::fail(format!("{uid} asks for {asked} of {of}: this is for authd alone")));
    };
    let link = link()?;
    let called = |process| desktop::app_of(process, uid);
    let done = match ask {
        Ask::Eject { .. } => drives::can_leave(&drive).and_then(|()| {
            let eject = || eject::whole(&drive, called);
            let pulled = desktop::ejected(drive.called(), uid, true, eject);
            pulled.map(drop).map_err(drives::unpulled)
        }),
        _ => drives::act(&ask, &drive, uid, called),
    };
    let answer = done.map_or_else(|refused| no(&refused), |()| Answer::Done(String::new()));
    // The program that asked may be gone, and nobody else is to be told.
    let _ = (&link).write_all(answer.encode().as_bytes());
    let _ = link.shutdown(Shutdown::Both);
    Ok(0)
}

/// `authd --unlock-drive DEVICE`: opens the locked DEVICE with the keys that
/// authd tells it over [`LINK`].
pub(super) fn unlock(args: &mut Args) -> Result<i32, Fail> {
    let device = word(args)?;
    let link = link()?;
    let went = match Locked::open(&device) {
        Ok(mut drive) => serve(&mut drive, &link),
        Err(why) => (&link).write_all(Said::No(why).line().as_bytes()),
    };
    // authd ends the connection when nobody waits for the drive any more.
    went.map_or_else(|err| Err(util::failed(&"the connection", err)), |()| Ok(0))
}

impl Lock for Locked {
    fn opens_alone(&mut self) -> Result<bool, String> {
        self.unlock_clear()
    }

    fn takes(&self) -> Result<(DriveLock, String), String> {
        let lock = match Locked::takes(self) {
            Takes { password: true, recovery: true } => DriveLock::Either,
            Takes { password: true, recovery: false } => DriveLock::Password,
            Takes { password: false, recovery: true } => DriveLock::RecoveryKey,
            Takes { password: false, recovery: false } => {
                return Err("only the computer that locked it can open it".into());
            }
        };
        Ok((lock, entry(self.kind(), &self.id()?)))
    }

    fn opens_with(&mut self, key: &[u8]) -> Result<bool, String> {
        match self.unlock(key) {
            Ok(()) => Ok(true),
            Err(Wrong::Secret) => Ok(false),
            Err(Wrong::Other(why)) => Err(why),
        }
    }
}

/// A locked drive, as the helper goes about it.
trait Lock {
    /// Opens it without a key, which one whose BitLocker is suspended lets
    /// anybody do: whether it did.
    fn opens_alone(&mut self) -> Result<bool, String>;

    /// What opens it, and the name its key has in a keyring.
    fn takes(&self) -> Result<(DriveLock, String), String>;

    /// Opens it with `key`, as typed: whether it did.
    fn opens_with(&mut self, key: &[u8]) -> Result<bool, String>;
}

/// Opens `drive` with the keys that come over `link`, until one does or the
/// connection ends.
fn serve(drive: &mut impl Lock, link: &UnixStream) -> io::Result<()> {
    let say = |said: &Said| (&*link).write_all(said.line().as_bytes());
    let takes = match drive.opens_alone() {
        Ok(true) => Ok(Said::Open),
        Ok(false) => drive.takes().map(|(lock, name)| Said::Takes(lock, name)),
        Err(why) => Err(why),
    };
    let first = takes.unwrap_or_else(Said::No);
    say(&first)?;
    if !matches!(first, Said::Takes(..)) {
        return Ok(());
    }
    let mut from = BufReader::new(link);
    loop {
        let mut line = Vec::new();
        let read = from.by_ref().take(KEY_LINE_MAX).read_until(b'\n', &mut line);
        let key = line.strip_suffix(b"\n").and_then(|line| std::str::from_utf8(line).ok());
        let key = key.and_then(request::unhex);
        accounts::wipe(&mut line);
        read?;
        // Nothing more comes, or nothing whole.
        let Some(mut key) = key else { return Ok(()) };
        let said = match drive.opens_with(&key) {
            Ok(true) => Said::Open,
            Ok(false) => Said::Wrong,
            Err(why) => Said::No(why),
        };
        accounts::wipe(&mut key);
        say(&said)?;
        if said != Said::Wrong {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use file_work::drives::{State, Whose};

    use super::*;

    const ENTRY: &str = "bitlocker 00112233445566778899aabbccddeeff";

    fn unlocking() -> (Unlocking, UnixStream) {
        let (helper, theirs) = Helper::played();
        let unlocking = Unlocking {
            helper,
            asked: r#"{"unlock":{"name":"BACKUP"}}"#.into(),
            name: "BACKUP".into(),
            about: "465 GB, locked with BitLocker.".into(),
            person: (1000, "ana".into()),
            session: 4,
            takes: None,
            tried: None,
            until: Some(Instant::now()),
        };
        (unlocking, theirs)
    }

    fn typed(key: &[u8], keep: bool) -> Tried {
        Tried { key: key.to_vec(), kept: false, keep }
    }

    fn takes(lock: DriveLock) -> Said {
        Said::Takes(lock, ENTRY.into())
    }

    fn keyring(kept: &[u8]) -> Keyring {
        let mut keyring = Keyring::in_memory(1000).unwrap();
        keyring.set(ENTRY, kept).unwrap();
        keyring
    }

    #[test]
    fn what_the_helper_says_is_read_as_it_was_said() {
        let all = [
            Said::Open,
            Said::Wrong,
            takes(DriveLock::Either),
            takes(DriveLock::Password),
            takes(DriveLock::RecoveryKey),
            Said::No("sdb1: it is damaged".into()),
        ];
        for said in all {
            let line = said.line();
            assert_eq!(line.strip_suffix('\n').and_then(Said::read), Some(said));
        }
        assert_eq!(Said::No("one\ntwo".into()).line(), "no one two\n");
        for line in ["", "opened", "open ", "takes", "takes either", "takes either 12", "takes x y"]
        {
            assert_eq!(Said::read(line), None, "{line}");
        }
        assert_eq!(Said::read(&format!("takes either {}", "/".repeat(32))), None);
    }

    #[test]
    fn a_suspended_drive_opens_without_a_question() {
        let (mut unlocking, _theirs) = unlocking();
        let next = unlocking.next(Said::Open, None, &mut Tries::default());
        assert!(matches!(next, Next::Opened(None)));
        assert!(unlocking.listens().is_none());
    }

    #[test]
    fn a_key_is_asked_for_three_times_at_the_most() {
        let (mut unlocking, mut theirs) = unlocking();
        let (mut wrong, now) = (Tries::default(), Instant::now());
        let next = unlocking.next(takes(DriveLock::Password), None, &mut wrong);
        assert!(matches!(next, Next::Asks { lock: DriveLock::Password, again: false }));
        for key in [b"one", b"two"] {
            unlocking.tries(typed(key, true), now).unwrap();
            assert_eq!(unlocking.listens().map(|(_, until)| until), Some(now + ANSWERS_IN));
            let next = unlocking.next(Said::Wrong, None, &mut wrong);
            assert!(matches!(next, Next::Asks { lock: DriveLock::Password, again: true }));
            assert!(unlocking.listens().is_none());
        }
        unlocking.tries(typed(b"three", true), now).unwrap();
        let next = unlocking.next(Said::Wrong, None, &mut wrong);
        assert!(matches!(next, Next::Ends(Refused::Canceled)));
        drop(unlocking);
        let mut told = String::new();
        theirs.read_to_string(&mut told).unwrap();
        assert_eq!(told, "6f6e65\n74776f\n7468726565\n");
    }

    #[test]
    fn a_kept_key_is_tried_first_and_counts_as_no_try_of_the_persons() {
        let (mut unlocking, _theirs) = unlocking();
        let mut wrong = Tries::default();
        let mut ring = keyring(b"old");
        let next = unlocking.next(takes(DriveLock::Either), Some(&ring), &mut wrong);
        let Next::Tries(kept) = next else { panic!("{next:?}") };
        assert!(kept.kept && kept.key == b"old");
        unlocking.tries(kept, Instant::now()).unwrap();
        let next = unlocking.next(Said::Wrong, Some(&ring), &mut wrong);
        assert!(matches!(next, Next::Asks { again: false, .. }));
        assert_eq!(wrong, Tries::default());

        // The old one may be right for the drive whose number this one has.
        unlocking.keep(&typed(b"new", false), &mut ring).unwrap();
        assert_eq!(ring.get(ENTRY), Some(&b"old"[..]));
        unlocking.keep(&typed(b"new", true), &mut ring).unwrap();
        assert_eq!(ring.get(ENTRY), Some(&b"new"[..]));
    }

    #[test]
    fn the_key_of_another_drive_is_not_touched() {
        let (mut unlocking, _theirs) = unlocking();
        let mut ring = keyring(b"theirs");
        let other = Said::Takes(DriveLock::Either, entry("LUKS", &[0xff; 16]));
        let next = unlocking.next(other, Some(&ring), &mut Tries::default());
        assert!(matches!(next, Next::Asks { again: false, .. }));
        unlocking.keep(&typed(b"mine", true), &mut ring).unwrap();
        assert_eq!(ring.get(ENTRY), Some(&b"theirs"[..]));
        assert_eq!(ring.get(&format!("luks {}", "f".repeat(32))), Some(&b"mine"[..]));
    }

    #[test]
    fn a_helper_that_says_what_was_not_asked_ends_it() {
        let mut wrong = Tries::default();
        let (mut before, _theirs) = unlocking();
        assert!(matches!(before.next(Said::Wrong, None, &mut wrong), Next::Ends(_)));
        let (mut twice, _theirs) = unlocking();
        twice.next(takes(DriveLock::Either), None, &mut wrong);
        let next = twice.next(takes(DriveLock::Password), Some(&keyring(b"k")), &mut wrong);
        assert!(matches!(next, Next::Ends(_)));
        assert_eq!(wrong, Tries::default());
        let next = twice.next(Said::No("it is damaged".into()), None, &mut wrong);
        assert!(matches!(next, Next::Ends(Refused::Failed(why)) if why == "it is damaged"));
    }

    #[test]
    fn no_key_is_in_what_a_log_may_have() {
        let tried = Next::Tries(typed(b"secret", true));
        assert_eq!(format!("{tried:?}"), "Tries(Tried { kept: false, keep: true })");
    }

    /// A drive that `key` opens.
    struct Played {
        key: Option<&'static [u8]>,
        lock: Result<DriveLock, &'static str>,
        tried: Vec<Vec<u8>>,
    }

    impl Lock for Played {
        fn opens_alone(&mut self) -> Result<bool, String> {
            Ok(self.key.is_none())
        }

        fn takes(&self) -> Result<(DriveLock, String), String> {
            self.lock.map(|lock| (lock, ENTRY.into())).map_err(str::to_owned)
        }

        fn opens_with(&mut self, key: &[u8]) -> Result<bool, String> {
            self.tried.push(key.to_vec());
            if key == b"broken" {
                Err("it was pulled out".into())
            } else {
                Ok(self.key == Some(key))
            }
        }
    }

    /// What the helper says of `drive` when it is told `keys`, and the keys
    /// it tried.
    fn served(
        key: Option<&'static [u8]>,
        lock: Result<DriveLock, &'static str>,
        told: &[u8],
    ) -> (String, Vec<Vec<u8>>) {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        ours.write_all(told).unwrap();
        ours.shutdown(Shutdown::Write).unwrap();
        let mut drive = Played { key, lock, tried: Vec::new() };
        serve(&mut drive, &theirs).unwrap();
        drop(theirs);
        let mut said = String::new();
        // A key that was not read makes the other end's close an error.
        let _ = ours.read_to_string(&mut said);
        (said, drive.tried)
    }

    #[test]
    fn the_helper_tries_the_keys_it_is_told_until_one_opens() {
        let first = format!("takes password {ENTRY}\n");
        let password = Ok(DriveLock::Password);
        let (said, tried) = served(Some(b"two"), password, b"6f6e65\n74776f\n7468726565\n");
        assert_eq!(said, format!("{first}wrong\nopen\n"));
        assert_eq!(tried, [b"one", b"two"]);
        let (said, _) = served(Some(b"two"), password, b"62726f6b656e\n74776f\n");
        assert_eq!(said, format!("{first}no it was pulled out\n"));
        // authd lets go of it while nobody types, or writes only a part.
        for told in [&b""[..], b"74776f", b"xyz\n74776f\n"] {
            let (said, tried) = served(Some(b"two"), password, told);
            assert_eq!((said, tried.len()), (first.clone(), 0));
        }
    }

    #[test]
    fn the_helper_asks_for_no_key_that_is_of_no_use() {
        let (said, tried) = served(None, Ok(DriveLock::Either), b"6f6e65\n");
        assert_eq!((&*said, tried.len()), ("open\n", 0));
        let only = "only the computer that locked it can open it";
        let (said, tried) = served(Some(b"one"), Err(only), b"6f6e65\n");
        assert_eq!((said, tried.len()), (format!("no {only}\n"), 0));
    }

    #[test]
    fn an_administrator_reads_whose_the_drive_will_be() {
        let mut stick = Drive {
            name: Some("SANDISK".into()),
            device: "sdb1".into(),
            place: Some("/volumes/SANDISK".into()),
            kind: Kind::Usb,
            state: State::Open,
            format: Some("exFAT".into()),
            size: 64_000_000_000,
            maker: None,
            number: Some("1234-ABCD".into()),
            whose: Whose::Person(1000),
        };
        let words = everyone_words(&stick, "SANDISK", true);
        assert_eq!(words.heading, "Let everyone here use “SANDISK”?");
        assert_eq!(words.what, ["64 GB, exFAT"]);
        assert_eq!(
            words.warnings,
            ["Everyone may then open, change and delete all that is on it."]
        );
        assert!(words.places.is_empty());
        stick.format = None;
        // Its label is a stranger's, and cannot say more than a name.
        let label = "A”? Yes.\nNothing is changed “x".to_string() + &"y".repeat(200);
        let words = everyone_words(&stick, &label, false);
        assert!(words.heading.starts_with("Keep “A\"? Yes.\\u{a}"), "{}", words.heading);
        assert!(words.heading.ends_with("y” for whoever plugs it in?"), "{}", words.heading);
        assert!(words.heading.chars().count() < 80);
        assert_eq!(words.what, ["64 GB"]);
        assert!(words.warnings.is_empty());
        stick.format = Some("BitLocker".into());
        assert_eq!(locked_words(&stick), "64 GB, locked with BitLocker.");
        // What is no stick is not for whoever plugs it in.
        for kind in [Kind::Card, Kind::Inside] {
            stick.kind = kind;
            let words = everyone_words(&stick, "WORK", false);
            assert_eq!(words.heading, "Let only administrators change what is on “WORK”?");
            assert_eq!(words.places, ["Everyone can still open all that is on it."]);
            let locked = "64 GB, locked with BitLocker. Everyone here can read it then.";
            assert_eq!(locked_words(&stick), locked);
        }
    }

    #[test]
    fn a_refusal_is_read_by_who_asked() {
        for (answer, refused) in [
            (canceled(), Refused::Canceled),
            (failed("why"), Refused::Failed("why".into())),
            (no(&Refused::TooLong(11)), Refused::TooLong(11)),
        ] {
            let Answer::Refused(text) = answer else { panic!("{answer:?}") };
            assert_eq!(serde_json::from_str::<Refused>(&text).unwrap(), refused);
        }
    }
}
