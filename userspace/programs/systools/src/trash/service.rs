// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd(8), as trash(1) and open(1) ask it: one thing at a time, and it
//! waits for the end. What only a person in front of a window could answer ends the work,
//! or leaves out what it is about, and is said.

use std::collections::BTreeSet;
use std::io::BufReader;
use std::os::unix::net::UnixStream;

use file_work::allow::{self, Refused};
use file_work::apps;
use file_work::ask::{
    Answer, Answered, Ask, Asked, End, Hello, Refusal, Row, Say, Saying, State, Trashed, VERSION,
};
use file_work::lines;
use file_work::said::{Answer as Choices, Choice, Clash, Why};

use super::{complain, shown};
use crate::util::{self, Fail, fail};

/// The number of a request, which its answers carry.
type Number = u32;

/// A connection to the person's docd.
pub(crate) struct Service {
    from: BufReader<UnixStream>,
    to: UnixStream,
    next: Number,
}

impl Service {
    /// The docd of who runs this. authd starts it, if it does not run.
    pub(crate) fn connect() -> Result<Service, Fail> {
        let uid = util::own_user();
        if uid == 0 {
            let why = "root has no file service: run it as who the files belong to";
            return Err(fail(why.into()));
        }
        let to = UnixStream::connect(allow::socket(uid)).map_err(|err| no_answer(&err))?;
        Service::over(to)
    }

    pub(super) fn over(mut to: UnixStream) -> Result<Service, Fail> {
        let mut from = BufReader::new(to.try_clone().map_err(|err| no_answer(&err))?);
        lines::write(&mut to, &Hello { version: VERSION }).map_err(|err| no_answer(&err))?;
        match lines::read::<Hello>(&mut from).map_err(|err| no_answer(&err))? {
            Some(Hello { version: VERSION }) => Ok(Service { from, to, next: 0 }),
            _ => Err(fail("the file service is of another version: restart the computer".into())),
        }
    }

    /// What is in the Trash of each drive.
    pub(super) fn trash(&mut self) -> Result<Vec<Trashed>, Fail> {
        let asked = self.ask(Ask::Trash)?;
        let mut there = Vec::new();
        loop {
            match self.answer()? {
                Answered { id, answer: Answer::Trashed(group) } if id == asked => {
                    there.extend(group.rows);
                    if !group.more {
                        return Ok(there);
                    }
                }
                Answered { id, answer: Answer::Refused(why) } if id == asked => {
                    return Err(refused(&why));
                }
                _ => {}
            }
        }
    }

    /// What docd answers to `ask`, about files and the apps that open them.
    pub(crate) fn manage(&mut self, ask: apps::Manage) -> Result<apps::Answer, Fail> {
        let asked = self.ask(Ask::Manage(ask))?;
        loop {
            match self.answer()? {
                Answered { id, answer: Answer::App(answer) } if id == asked => return Ok(answer),
                Answered { id, answer: Answer::Refused(why) } if id == asked => {
                    return Err(refused(&why));
                }
                _ => {}
            }
        }
    }

    /// Takes all files back that the app `app` was handed, whichever maker's
    /// it is.
    pub(crate) fn take_back_all(&mut self, app: &str) -> Result<(), Fail> {
        let all = apps::Manage::TakeBack { app: app.into(), files: Vec::new() };
        match self.manage(all)? {
            apps::Answer::Ok => Ok(()),
            _ => Err(fail("the file service answered out of turn".into())),
        }
    }

    /// What the apps have in their hands.
    pub(crate) fn held(&mut self) -> Result<Vec<apps::Held>, Fail> {
        let asked = self.ask(Ask::Manage(apps::Manage::Held { app: None }))?;
        let mut held = Vec::new();
        loop {
            match self.answer()? {
                Answered { id, answer: Answer::App(apps::Answer::Held(group)) } if id == asked => {
                    held.extend(group.rows);
                    if !group.more {
                        return Ok(held);
                    }
                }
                Answered { id, answer: Answer::Refused(why) } if id == asked => {
                    return Err(refused(&why));
                }
                _ => {}
            }
        }
    }

    /// Asks `ask` for work and waits for its end.
    pub(super) fn work(&mut self, ask: Ask) -> Result<End, Fail> {
        let asked = self.ask(ask)?;
        let mut shows: Option<Shows> = None;
        loop {
            let Answered { id, answer } = self.answer()?;
            match answer {
                Answer::Refused(why) if id == asked => return Err(refused(&why)),
                Answer::Job(job) if id == asked => {
                    // It takes longer, or something is in its way.
                    self.ask(Ask::Jobs)?;
                    shows = Some(Shows { job, ..Shows::default() });
                }
                Answer::Ended(end) if id == asked => {
                    if let Some(Shows { job, .. }) = shows.filter(|_| end.ended.left > 0) {
                        // What was left out is said here, so its row can go.
                        self.has_seen(job)?;
                    }
                    return Ok(*end);
                }
                Answer::Jobs(group) => {
                    for row in &group.rows {
                        self.sees(&mut shows, row)?;
                    }
                }
                Answer::Row(row) => self.sees(&mut shows, &row)?,
                Answer::Clashes(group) => {
                    let Some(shows) = &mut shows else { continue };
                    shows.says_taken(&group.rows);
                    if !group.more {
                        let rows = Vec::new();
                        let others = Choice::LeaveOut;
                        let answer =
                            Choices { rows, unchosen: Vec::new(), others, leave_same: false };
                        self.say(shows.job, Saying::Answer(answer))?;
                    }
                }
                _ => {}
            }
        }
    }

    /// Takes how a job is. Of the one that is waited for it says what holds
    /// it, or answers it.
    fn sees(&mut self, shows: &mut Option<Shows>, row: &Row) -> Result<(), Fail> {
        let Some(shows) = shows.as_mut().filter(|shows| shows.job == row.doing.id) else {
            return Ok(());
        };
        match &row.state {
            State::Clashes(_) => {
                self.ask(Ask::Clashes { job: shows.job })?;
            }
            // What the drive cannot hold is left out, and said at the end.
            State::Before(_) => {
                self.say(shows.job, Saying::Go)?;
            }
            State::Held { why, path, by_itself } => {
                shows.says(format!("{}: {}", shown(path), self::why(why)));
                if !by_itself {
                    self.say(shows.job, Saying::Stop)?;
                }
            }
            State::Paused => shows.says("the work is paused, and goes on from Atlas".into()),
            State::Asking => shows.says("an administrator is asked on the screen".into()),
            State::CutOff => {
                return Err(fail("the work was cut off: Atlas can go on with it".into()));
            }
            // It works on no archive.
            State::Waiting
            | State::Running
            | State::Stopping
            | State::Locked { .. }
            | State::Ended(_) => {}
        }
        Ok(())
    }

    /// Takes the row of the job `job`, which ended, off the list.
    fn has_seen(&mut self, job: u64) -> Result<(), Fail> {
        let said = self.say(job, Saying::Seen)?;
        while self.answer()?.id != said {}
        Ok(())
    }

    fn say(&mut self, job: u64, say: Saying) -> Result<Number, Fail> {
        self.ask(Ask::Say(Say { job, say }))
    }

    /// Asks `ask`, and gives the number its answers have.
    fn ask(&mut self, ask: Ask) -> Result<Number, Fail> {
        let id = self.next;
        self.next += 1;
        match ask {
            Ask::Do(work) => {
                let (work, rest) = work.in_lines();
                self.write(id, Ask::Do(work))?;
                rest.into_iter().try_for_each(|items| self.write(id, Ask::Items(items)))?;
            }
            ask => self.write(id, ask)?,
        }
        Ok(id)
    }

    fn write(&mut self, id: Number, ask: Ask) -> Result<(), Fail> {
        lines::write(&mut self.to, &Asked { id, ask }).map_err(|err| no_answer(&err))
    }

    fn answer(&mut self) -> Result<Answered, Fail> {
        let answer = lines::read(&mut self.from).map_err(|err| no_answer(&err))?;
        answer.ok_or_else(|| fail("the file service ended before the work did".into()))
    }
}

/// What was said of the job that is waited for.
#[derive(Default)]
struct Shows {
    job: u64,
    /// The numbers of the names that were taken.
    taken: BTreeSet<u32>,
    last: String,
}

impl Shows {
    /// Says `what`, unless it was the last thing said.
    fn says(&mut self, what: String) {
        if self.last != what {
            complain(&what);
            self.last = what;
        }
    }

    fn says_taken(&mut self, clashes: &[Clash]) {
        for clash in clashes {
            if self.taken.insert(clash.id) {
                let name = shown(&clash.to.path);
                complain(&format!("{name}: there is another file by this name now"));
            }
        }
    }
}

fn no_answer(err: &std::io::Error) -> Fail {
    fail(format!("the file service does not answer: {}", util::strip_os_error(err)))
}

/// Why nothing was done.
fn refused(why: &Refusal) -> Fail {
    fail(match why {
        Refusal::Kept(path) => {
            format!("{}: the system looks after this, so nothing was done", shown(path))
        }
        Refusal::Handed(path) => {
            format!("{}: the app that asks has files there", shown(path))
        }
        Refusal::TooMany => "the file service has too much to do: try again later".into(),
        Refusal::TooLong => "these are too many at once".into(),
        Refusal::NotLast | Refusal::NoJob | Refusal::Words => {
            "the file service did not understand".into()
        }
        Refusal::NotAllowed(Refused::Failed(why)) => why.clone(),
        Refusal::NotAllowed(_) => "an administrator did not allow it".into(),
    })
}

/// Why something was left out.
pub(crate) fn why(why: &Why) -> &str {
    match why {
        Why::Denied => "permission denied",
        Why::Missing => "it is not there any more",
        Why::Unreadable => "it cannot be read: the drive may be failing",
        Why::Full => "there is no room left on the drive",
        Why::ReadOnly => "the drive can only be read",
        Why::Name => "the drive cannot have this name",
        Why::Unnamed => "its name cannot be read here",
        Why::TooLarge => "it is too large for the drive",
        Why::InUse => "a program is using it",
        Why::Changed => "it was changed meanwhile",
        Why::Taken => "there is another file by this name now",
        Why::Special => "it is a socket, a pipe or a device",
        Why::OtherDrive => "another drive is attached there",
        Why::IntoItself => "it cannot go into itself",
        Why::NoLinks => "the drive cannot have links",
        Why::NoTrash => "its drive has no Trash: rm deletes it for good",
        Why::TooDeep => "its path is too long",
        Why::Differs => "what was written is not what was read: the drive may be failing",
        Why::DriveGone => "the drive was taken out",
        Why::ServerGone => "the other computer does not answer",
        Why::Kept(_) => "the system looks after this",
        Why::Archive(_) => "it is an archive that cannot be unpacked",
        Why::NotBack => "not all that was packed into it is back",
        Why::Other(words) => words,
    }
}
