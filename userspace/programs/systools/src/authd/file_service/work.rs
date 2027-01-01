// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A job with a person's files that needs an administrator (ADR 1222), from
//! docd's question to the job itself.
//!
//! authd itself opens none of the files, and does not wait for docd to
//! write its plan: a child of its own does, `authd --file-work`, as root and
//! with nothing of the asker's but the three descriptors that came with the
//! question. The child reads the plan, refuses what nobody may have done
//! ([`check`]), notes what each file is, and tells authd the words of the
//! prompt ([`words`]). Then it waits. On the administrator's yes it hands
//! the plan, with those notes, to `file-job` and becomes it; so the job
//! does what the words said, and what docd wrote is read once. If there is
//! no yes, authd lets go of it and it ends.
//!
//! A single file that gets another text ([`super::write`]) is asked about in
//! the same way, by a child that writes it itself.

use std::fs::File;
use std::io::{self, BufReader, Read, Write as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use accounts::request::{Answer, FileWork};
use accounts::{User, shown};
use file_job::start::Asked;
use file_job::system::System;
use file_work::allow::{PLAN_SECONDS, Refused};
use file_work::plan::{Item, Moment, Step, Word};
use file_work::write::Write;
use file_work::{is_plain, lines};
use sysapi::fd::{self, Standard};
use sysapi::memory::MemoryFile;

use super::super::helper::Helper;
use super::super::yes::NotYet;
use super::super::{Authd, Files, Peer, Prompting, Session, administrator, desktop, run_notes};
use super::check::{self, Person};
use super::words::{Names, words};
use super::write::{Told, WRITE_OPTION, called};
use crate::args::{Arg, Args};
use crate::proc;
use crate::util::{self, Fail};

/// The option of authd that is the child's.
pub(in super::super) const CHECK_OPTION: &str = "file-work";

/// The program that does a job (file-job(8)).
const FILE_JOB: &str = "/system/commands/file-job";

/// The child's descriptors: the plan, the reports and the log are 0, 1 and
/// 2; then what the job hears words from, and the connection to authd.
const WORDS: &str = "3";
const LINK: i32 = 4;

/// What a job's session names as its terminal, in the audit log.
const TERMINAL: &str = "the file service";

/// How long the child has to look at the files, once it read the plan.
const LOOK_FOR: Duration = Duration::from_secs(20);

/// The most jobs as root that one person's file service has at once.
const JOBS_MAX: usize = 4;

/// The child's yes to the plan, before the prompt's words, and its no,
/// before the refusal.
const ASK: &str = "ask ";
const NO: &str = "no ";

/// authd's word that the job is allowed.
const YES: &[u8] = b"yes\n";

/// A job that waits for the administrator's yes, on the connection that
/// asks for it.
pub(in super::super) struct Work {
    /// The child, until it is the job.
    child: Helper,
    /// docd's question, to take up again.
    asked: String,
    /// The screen session it is asked in.
    screen: Option<u64>,
    /// The prompt's words, once the child said them.
    words: Option<FileWork>,
    /// Until when the child has to have said them.
    until: Instant,
}

impl Work {
    /// The connection to the child, while it has yet to say something, and
    /// until when it has to.
    pub(in super::super) fn listens(&self) -> Option<(BorrowedFd<'_>, Instant)> {
        self.words.is_none().then(|| (self.child.link(), self.until))
    }
}

/// `refused` as authd answers it.
fn no(refused: &Refused) -> Answer {
    Answer::Refused(refused.write())
}

/// The answer to a file service whose prompt was closed, or whose session
/// ended while it was open.
pub(in super::super) fn canceled() -> Answer {
    no(&Refused::Canceled)
}

/// The answer when the child takes too long.
pub(in super::super) fn too_late() -> Answer {
    no(&Refused::Failed("it took too long to look at the files".into()))
}

impl Authd {
    /// docd's question, `asked`, to have a plan done as root, or one file
    /// written, for the person's program `program`. The first time, it has the plan looked
    /// at; again when the prompt's words are there; and again with each
    /// password. None while there is nothing to answer yet.
    pub(super) fn allow(
        &mut self,
        i: usize,
        files: &Files,
        (asked, program, write): (&str, u32, Option<Write>),
        password: Option<&[u8]>,
        peer: Peer,
        now: Instant,
    ) -> Option<(Answer, Instant)> {
        let person = match administrator(files, peer) {
            Ok(person) => person.clone(),
            Err(_) => {
                audit!("{}, not an administrator, asked for a job with files", peer.source());
                return Some((no(&Refused::NotAdministrator), now));
            }
        };
        if self.clients[i].file_work.is_some() {
            return self.decide(i, files, &person, password, peer, now);
        }
        match self.look_at_plan(i, files, (asked, program, write), &person, now) {
            Ok(()) => None,
            Err(refused) => Some((no(&refused), now)),
        }
    }

    /// Starts the child that looks at what client `i` sent with its question:
    /// a plan, or the text for a file.
    fn look_at_plan(
        &mut self,
        i: usize,
        files: &Files,
        (asked, program, write): (&str, u32, Option<Write>),
        person: &User,
        now: Instant,
    ) -> Result<(), Refused> {
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        let (option, count) = if write.is_some() { (WRITE_OPTION, 2) } else { (CHECK_OPTION, 3) };
        if descriptors.len() != count {
            return Err(Refused::Unclear(format!("it comes with {count} descriptors")));
        }
        let theirs = |client: &&super::super::Client| {
            client.peer.user == person.uid && client.file_work.is_some() && !client.done
        };
        let jobs = self.sessions.values();
        let jobs = jobs.filter(|job| job.number == person.uid && job.terminal == TERMINAL).count();
        if self.clients.iter().any(|client| theirs(&client)) || jobs >= JOBS_MAX {
            return Err(Refused::Busy);
        }
        // On the screen the person started that program from, and on no one
        // else's.
        let asker = proc::process(u64::from(program)).ok();
        let asker = asker.filter(|asker| asker.user == person.uid && !asker.zombie());
        let screen = asker.and_then(|asker| self.screens.of_login(asker.login, person.uid));
        if screen.is_none() && !accounts::elevates_without_password(person, &files.groups) {
            return Err(Refused::NoScreen);
        }
        let log = io::stderr();
        let mut given: Vec<BorrowedFd<'_>> = descriptors.iter().map(AsFd::as_fd).collect();
        given.insert(2, log.as_fd());
        // In the asker's own domain, as what they elevate (ADR 0946).
        let domain = self.people.of(person);
        let uid = person.uid.to_string();
        let child = Helper::start(option, &uid, &given, person, domain);
        let told = child.and_then(|mut child| {
            if let Some(write) = write {
                child.tell(&told_of(write, program, person.uid)?)?;
            }
            Ok(child)
        });
        let child = told.map_err(|why| {
            eprintln!("authd: {why}");
            Refused::Failed(why)
        })?;
        let until = now + Duration::from_secs(PLAN_SECONDS) + LOOK_FOR;
        let client = &mut self.clients[i];
        client.deadline = until + super::super::REQUEST_TIME;
        client.file_work =
            Some(Work { child, asked: asked.to_owned(), screen, words: None, until });
        Ok(())
    }

    /// Reads what the child of client `i`'s question said: the words to ask
    /// with, or a refusal.
    pub(in super::super) fn file_work_said(&mut self, i: usize, now: Instant) {
        let client = &mut self.clients[i];
        let Some(work) = &mut client.file_work else { return };
        let answer = match work.child.hear() {
            Ok(None) => return,
            Ok(Some(said)) => match said.strip_prefix(ASK).map(FileWork::decode) {
                Some(Some(words)) => {
                    work.words = Some(words);
                    let asked = work.asked.clone();
                    self.run(i, accounts::request::Request::Files { asked, password: None }, now);
                    return;
                }
                _ => match said.strip_prefix(NO).map(Refused::read) {
                    Some(refused) => no(&refused),
                    None => no(&Refused::Failed("the check of the plan said nothing".into())),
                },
            },
            Err(why) => no(&Refused::Failed(why)),
        };
        client.answer(&answer, now, now);
    }

    /// Asks `person` for the yes to client `i`'s job, or, with their
    /// `password`, has it done.
    fn decide(
        &mut self,
        i: usize,
        files: &Files,
        person: &User,
        password: Option<&[u8]>,
        peer: Peer,
        now: Instant,
    ) -> Option<(Answer, Instant)> {
        let work = self.clients[i].file_work.as_ref()?;
        let (words, screen) = (work.words.clone()?, work.screen);
        match self.yes_of(i, files, person, password, now) {
            Ok(how) => Some((self.allowed(i, person, &words, how, peer), now)),
            Err(NotYet::Ask { again }) => self.ask_for_files(person, screen, again, words),
            Err(NotYet::Canceled(at)) => Some((canceled(), at)),
            Err(NotYet::Failed(why, at)) => Some((no(&Refused::Failed(why)), at)),
        }
    }

    /// Has the trusted prompt ask `person` in screen session `screen`. The
    /// answer that is returned is not given: the request waits.
    fn ask_for_files(
        &mut self,
        person: &User,
        screen: Option<u64>,
        again: bool,
        work: FileWork,
    ) -> Option<(Answer, Instant)> {
        if let Some(session) = screen {
            let name = person.name.clone();
            self.prompting = Some(Prompting::Files { session, name, again, work });
        }
        Some((no(&Refused::NoScreen), Instant::now()))
    }

    /// Lets client `i`'s child become the job.
    fn allowed(
        &mut self,
        i: usize,
        person: &User,
        words: &FileWork,
        how: &str,
        peer: Peer,
    ) -> Answer {
        let Some(mut work) = self.clients[i].file_work.take() else { return canceled() };
        if let Err(why) = work.child.tell(YES) {
            return no(&Refused::Failed(why));
        }
        let Some(process) = work.child.let_go() else { return canceled() };
        let said = [&words.files[..], &words.places, &words.warnings].concat().join("; ");
        audit!(
            "{} allowed a job with files ({how}): process {process} does \"{}\" ({said}), for \
             process {}",
            shown(&person.name),
            words.heading,
            peer.process
        );
        let session = Session {
            name: person.name.clone(),
            terminal: TERMINAL.into(),
            from: String::new(),
            number: person.uid,
            group: person.gid,
            elevated: true,
            remote: false,
            recorded: false,
            job: None,
        };
        self.sessions.insert(process, session);
        Answer::Done(String::new())
    }
}

/// `authd --file-work UID`: looks at the plan on its standard input for the
/// person UID, says on [`LINK`] what is to be asked or why nobody is, and
/// becomes the job on authd's word.
pub(in super::super) fn check_and_run(args: &mut Args) -> Result<i32, Fail> {
    let uid = person_of(args, CHECK_OPTION)?;
    let link = fd::handed_down(LINK).map_err(|err| util::failed(&"the connection", err))?;
    let mut link = UnixStream::from(link);
    let Some(asked) = ask(&mut link, looked_at(uid))? else { return Ok(1) };
    let plan = written(&asked).map_err(|err| util::failed(&"the plan", err))?;
    let err = Command::new(FILE_JOB).arg(WORDS).stdin(plan).exec();
    Err(util::failed(&FILE_JOB, err))
}

/// The person whose number is the operand of the child's option `option`.
pub(super) fn person_of(args: &mut Args, option: &str) -> Result<u32, Fail> {
    let uid = match args.next()? {
        Some(Arg::Operand(word)) => word.to_str().and_then(|word| word.parse::<u32>().ok()),
        _ => None,
    };
    uid.ok_or_else(|| util::fail(format!("--{option} is for authd alone")))
}

/// Says on `link` the words to ask with that the child `looked` up, and waits
/// for the yes: what is to be done then, or none when it is not allowed.
pub(super) fn ask<T>(
    link: &mut UnixStream,
    looked: Result<(T, FileWork), Refused>,
) -> Result<Option<T>, Fail> {
    let failed = |err| util::failed(&"the connection", err);
    let (what, words) = match looked {
        Ok(looked) => looked,
        Err(refused) => {
            link.write_all(format!("{NO}{}\n", refused.write()).as_bytes()).map_err(failed)?;
            return Ok(None);
        }
    };
    link.write_all(format!("{ASK}{}\n", words.encode()).as_bytes()).map_err(failed)?;
    let mut yes = Vec::new();
    link.take(YES.len() as u64).read_to_end(&mut yes).map_err(failed)?;
    Ok((yes == YES).then_some(what))
}

/// What the child is told of the file that is to be written for `program`, a
/// program of the account `uid`.
fn told_of(write: Write, program: u32, uid: u32) -> Result<Vec<u8>, String> {
    let program = u64::from(program);
    let id = run_notes::read(Path::new(run_notes::FOLDER), program, uid).map(|note| note.id);
    let app = called(desktop::app_of(program, uid), id);
    let mut line = serde_json::to_vec(&Told { write, app }).map_err(|err| err.to_string())?;
    line.push(b'\n');
    Ok(line)
}

/// `err` as authd refuses for it.
pub(super) fn failed(err: &io::Error) -> Refused {
    Refused::Failed(util::strip_os_error(err))
}

/// The plan on the standard input with what authd fills in, for the person
/// `uid`, and the words to ask with.
fn looked_at(uid: u32) -> Result<(Asked, FileWork), Refused> {
    let from = File::from(fd::take_standard(Standard::Input).map_err(|err| failed(&err))?);
    let until = Instant::now() + Duration::from_secs(PLAN_SECONDS);
    let mut asked = check::read(BufReader::new(Timely { from, until }))?;
    let (person, names) = person_now(uid)?;
    check::is_fit(&asked, &person)?;
    // From here on nothing that is changed counts.
    let things = check::fill(&System, &mut asked, &person, wall_now());
    let words = words(&things, &asked.plan, &names)?;
    Ok((asked, words))
}

/// The person `uid` as the accounts say now, and the names in the words for
/// them.
pub(super) fn person_now(uid: u32) -> Result<(Person, Names), Refused> {
    let files = Files::read().map_err(Refused::Failed)?;
    person(&files, uid).ok_or(Refused::NotAdministrator)
}

/// Whom the job is for, and the names in its words.
fn person(files: &Files, uid: u32) -> Option<(Person, Names)> {
    let user = files.users.entries().find(|user| user.uid == uid)?;
    let mut groups = super::super::guest::other_groups(files, user);
    groups.push(user.gid);
    let others = files.users.entries().filter(|other| {
        other.uid != uid && other.home != "/" && other.home != user.home && is_plain(&other.home)
    });
    let homes: Vec<(String, String)> =
        others.map(|other| (other.home.clone(), other.name.clone())).collect();
    let person = Person {
        uid,
        groups,
        home: user.home.clone(),
        homes: homes.iter().map(|(home, _)| home.clone()).collect(),
    };
    let names = Names {
        home: user.home.clone(),
        homes,
        people: files.users.entries().map(|user| (user.uid, user.name.clone())).collect(),
        groups: files.groups.entries().map(|group| (group.gid, group.name.clone())).collect(),
    };
    Some((person, names))
}

fn wall_now() -> Moment {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    Moment(i64::try_from(since.as_secs()).unwrap_or(i64::MAX), since.subsec_nanos())
}

/// `asked` as a job reads it, in a file that no one else has.
fn written(asked: &Asked) -> io::Result<File> {
    let mut file = File::from(MemoryFile::new()?.into_fd()?);
    let mut to = io::BufWriter::new(&mut file);
    lines::write(&mut to, &asked.plan)?;
    let size = |item: &Item| 300 + item.path.len() + item.to.as_ref().map_or(0, String::len);
    for items in lines::grouped(asked.items.clone(), size) {
        lines::write(&mut to, &Word::Items(items))?;
    }
    for steps in lines::grouped(asked.steps.clone(), Step::size) {
        lines::write(&mut to, &Word::Steps(steps))?;
    }
    lines::write(&mut to, &Word::Begin)?;
    to.flush()?;
    drop(to);
    fd::seek(&file, io::SeekFrom::Start(0))?;
    Ok(file)
}

/// A reader that gives up at a moment, however slowly the other end writes.
pub(super) struct Timely<T> {
    pub from: T,
    pub until: Instant,
}

impl<T: Read + AsFd> Read for Timely<T> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if !sysapi::poll::wait_readable(&self.from, left)? {
            return Err(io::Error::other(format!("it took longer than {PLAN_SECONDS} seconds")));
        }
        self.from.read(buffer)
    }
}
