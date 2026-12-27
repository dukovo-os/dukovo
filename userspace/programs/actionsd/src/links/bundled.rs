// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The connection to bundled that authd opened for the account: which app
//! a process is (`run-of`), a connection to an app (`reach`), which apps
//! offer actions (`apps`), and of a run that waits before it reaches an
//! app's data, what it asks (`asked`) and the person's yes (`allow`).
//!
//! Requests go one at a time and each is answered before the next is sent,
//! so an answer needs no number. Between the answers bundled says `changed`
//! when an app was installed, updated or removed, on which `apps` is asked
//! again. Anything else it says ends the connection, and actionsd with it.

use std::collections::VecDeque;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use consent::Reach;

use super::{Gone, Waiting, received};
use crate::catalog::From;
use crate::who::AppKey;

/// The longest line of bundled's: a command that waits, of 16 KiB at the
/// most, with the app it is about.
const LINE_MOST: usize = 32 << 10;

/// The most read of it at once.
const PART_MOST: usize = 4096;

/// The most requests that wait to be sent: a process or a run asked about
/// for each of the clients at once and an app for each that runs, with
/// room.
const ASKS_MOST: usize = 256;

/// The most apps one list holds: more than a machine has installed.
const APPS_MOST: usize = 4096;

/// What bundled is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Which app the process of this number is.
    RunOf(u64),
    /// A connection to this app, which runs.
    Reach(AppKey),
    /// Which apps offer actions.
    Apps,
    /// What the run that waits under this number asks.
    Asked(u64),
    /// Nothing: the person allowed that run.
    Allow(u64),
}

/// A run that waits for the person's yes before it reaches an app's data,
/// as bundled knows it. The texts are as a shell reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waits {
    /// The app and the key that signed it.
    pub app: AppKey,
    /// The process that asked for the run.
    pub process: u64,
    /// What it does with the data.
    pub reach: Reach,
    /// The folder it runs in.
    pub folder: String,
    /// The program.
    pub program: String,
    /// Its arguments.
    pub args: String,
}

/// An app, by its line of the answer to `apps`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The app and its key.
    pub key: AppKey,
    /// Its installed version.
    pub version: String,
    /// Where it is from.
    pub from: From,
    /// The folder of the installed version.
    pub folder: PathBuf,
}

/// An app that runs, by `run-of`'s answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The app and the key that signed the version that runs.
    pub app: AppKey,
    /// Whether the person's desktop started it, with no program between.
    pub launched: bool,
    /// The version that runs.
    pub version: String,
}

/// Why there is no connection to an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreached {
    /// It does not run, or does not answer, for this reason: it may be
    /// started.
    Gone(String),
    /// It is a program of the system that runs, and no client may use it as
    /// it was opened (ADR 1266). This tells the person what to do.
    Refused(String),
}

/// What bundled answered.
#[derive(Debug)]
pub enum FromBundled {
    /// The app the process is, if it is one.
    Run {
        /// The process asked about.
        process: u64,
        /// The app.
        run: Option<Run>,
    },
    /// A connection to an app, which does not block, or why there is none.
    Reached {
        /// The app asked for.
        app: AppKey,
        /// The connection.
        link: Result<UnixStream, Unreached>,
    },
    /// The apps that offer actions, all of them.
    Installed(Vec<Listed>),
    /// What a run asks, or why it is asked about no more.
    Asked {
        /// The run.
        run: u64,
        /// What.
        waits: Result<Box<Waits>, String>,
    },
    /// Whether a run that the person allowed goes on, or why not.
    Allowed {
        /// The run.
        run: u64,
        /// Whether it does.
        goes: Result<(), String>,
    },
}

/// The connection to bundled.
#[derive(Debug)]
pub struct Bundled {
    stream: UnixStream,
    /// What was read of the next line.
    line: Vec<u8>,
    /// The descriptor that came with what was read.
    fds: Vec<OwnedFd>,
    asks: VecDeque<Ask>,
    /// The request that is not answered yet.
    sent: Option<Ask>,
    /// The apps of the list that is being read.
    listed: Vec<Listed>,
    out: Waiting,
}

impl Bundled {
    /// The connection on `stream`, which does not block.
    pub fn new(stream: UnixStream) -> Bundled {
        Bundled {
            stream,
            line: Vec::new(),
            fds: Vec::new(),
            asks: VecDeque::new(),
            sent: None,
            listed: Vec::new(),
            // One request is out at a time, a line of bundled's length.
            out: Waiting::new(LINE_MOST),
        }
    }

    /// The stream, to be polled.
    pub fn stream(&self) -> &UnixStream {
        &self.stream
    }

    /// Asks `ask`, after what was asked before. One that already waits is
    /// not asked twice. False when too many wait, and `ask` is not among
    /// them.
    ///
    /// # Errors
    ///
    /// [`Gone`] when the request cannot be queued.
    pub fn ask(&mut self, ask: Ask) -> Result<bool, Gone> {
        if !self.asks.contains(&ask) {
            if self.asks.len() == ASKS_MOST {
                return Ok(false);
            }
            self.asks.push_back(ask);
        }
        self.send_next()?;
        Ok(true)
    }

    /// Sends the next request, when the last one was answered.
    fn send_next(&mut self) -> Result<(), Gone> {
        if self.sent.is_some() {
            return Ok(());
        }
        let Some(ask) = self.asks.pop_front() else { return Ok(()) };
        let line = match &ask {
            Ask::RunOf(process) => format!("run-of\t{process}\n"),
            Ask::Reach(app) => format!("reach\t{}\n", app.id),
            Ask::Apps => "apps\n".into(),
            Ask::Asked(run) => format!("asked\t{run}\n"),
            Ask::Allow(run) => format!("allow\t{run}\n"),
        };
        self.out.push(line.as_bytes())?;
        self.sent = Some(ask);
        Ok(())
    }

    /// Whether something waits to be written.
    pub fn wants_write(&self) -> bool {
        self.out.len() > 0
    }

    /// Writes what the stream takes now.
    ///
    /// # Errors
    ///
    /// [`Gone`] when the write fails.
    pub fn write(&mut self) -> Result<(), Gone> {
        self.out.write_to(&mut self.stream)
    }

    /// Reads from the stream once, and gives the answers that are whole.
    ///
    /// # Errors
    ///
    /// [`Gone`] at the stream's end, when the read fails, and for a line
    /// that answers nothing asked.
    pub fn read(&mut self) -> Result<Vec<FromBundled>, Gone> {
        let mut chunk = [0; PART_MOST];
        // One request is out at a time, so one descriptor comes at most.
        let read = sysapi::net::receive_with_fds(&self.stream, &mut chunk, &mut self.fds, 1);
        let count = received(read)?;
        let mut answers = Vec::new();
        for part in chunk[..count].split_inclusive(|byte| *byte == b'\n') {
            if self.line.len() + part.len() > LINE_MOST {
                return Err(Gone::Protocol("bundled sent a line that is too long".into()));
            }
            self.line.extend_from_slice(part);
            if self.line.last() != Some(&b'\n') {
                continue;
            }
            let mut line = std::mem::take(&mut self.line);
            line.pop();
            let line = String::from_utf8(line)
                .map_err(|_| Gone::Protocol("bundled sent a line that is not text".into()))?;
            answers.extend(self.line_said(&line)?);
        }
        // A descriptor that no answer took is closed, unless its line is
        // still to come.
        if self.line.is_empty() {
            self.fds.clear();
        }
        self.send_next()?;
        Ok(answers)
    }

    /// Takes one line of bundled's.
    fn line_said(&mut self, line: &str) -> Result<Option<FromBundled>, Gone> {
        let odd = || Gone::Protocol(format!("bundled said {line:?} unasked"));
        if line == "changed" {
            if !self.asks.contains(&Ask::Apps) {
                // It is one more than the bound at most.
                self.asks.push_back(Ask::Apps);
            }
            return Ok(None);
        }
        let error = line.strip_prefix("error ");
        let answer = match self.sent.clone().ok_or_else(odd)? {
            Ask::RunOf(process) => {
                let run = match error {
                    Some(_) => None,
                    None => Some(run(line).ok_or_else(odd)?),
                };
                FromBundled::Run { process, run }
            }
            Ask::Reach(app) => {
                let refused = line.strip_prefix("refused\t");
                let link = match (error, refused) {
                    (Some(why), _) => Err(Unreached::Gone(why.to_owned())),
                    (_, Some(why)) => Err(Unreached::Refused(why.to_owned())),
                    _ if line.starts_with("ok ") => Ok(self.link()?),
                    _ => return Err(odd()),
                };
                FromBundled::Reached { app, link }
            }
            Ask::Asked(run) => {
                let waits = match error {
                    Some(why) => Err(why.to_owned()),
                    None => Ok(Box::new(waits(line).ok_or_else(odd)?)),
                };
                FromBundled::Asked { run, waits }
            }
            Ask::Allow(run) => {
                let goes = match error {
                    Some(why) => Err(why.to_owned()),
                    None if line.starts_with("ok ") => Ok(()),
                    None => return Err(odd()),
                };
                FromBundled::Allowed { run, goes }
            }
            Ask::Apps if line == "end" => FromBundled::Installed(std::mem::take(&mut self.listed)),
            Ask::Apps => {
                if self.listed.len() == APPS_MOST {
                    return Err(Gone::Protocol("bundled lists too many apps".into()));
                }
                self.listed.push(listed(line).ok_or_else(odd)?);
                return Ok(None);
            }
        };
        self.sent = None;
        Ok(Some(answer))
    }

    /// The connection to an app that came with `ok`.
    fn link(&mut self) -> Result<UnixStream, Gone> {
        let link = self.fds.pop().map(UnixStream::from);
        let link = link.ok_or_else(|| Gone::Protocol("bundled reached no descriptor".into()))?;
        link.set_nonblocking(true).map_err(|err| Gone::Failed(err.kind()))?;
        Ok(link)
    }
}

/// `run ID KEY HOW VERSION`, tab-separated, with a word for notifyd(8) after
/// it for some apps.
fn run(line: &str) -> Option<Run> {
    let ["run", id, key, how, version, ..] = line.split('\t').collect::<Vec<_>>()[..] else {
        return None;
    };
    let launched = match how {
        "launched" => true,
        "asked" => false,
        _ => return None,
    };
    let app = AppKey { id: (!id.is_empty()).then(|| id.to_owned())?, key: key.to_owned() };
    Some(Run { app, launched, version: version.to_owned() })
}

/// `app ID VERSION KEY sealed|dukovo|other FOLDER`, tab-separated.
fn listed(line: &str) -> Option<Listed> {
    let ["app", id, version, key, from, folder] = line.split('\t').collect::<Vec<_>>()[..] else {
        return None;
    };
    let from = match from {
        "sealed" => From::Sealed,
        "dukovo" => From::Dukovo,
        "other" => From::Other,
        _ => return None,
    };
    let folder = PathBuf::from(folder);
    if id.is_empty() || !folder.is_absolute() {
        return None;
    }
    let key = AppKey { id: id.to_owned(), key: key.to_owned() };
    Some(Listed { key, version: version.to_owned(), from, folder })
}

/// `wants ID KEY PROCESS REACH FOLDER PROGRAM ARGUMENTS`, tab-separated.
fn waits(line: &str) -> Option<Waits> {
    let ["wants", id, key, process, reach, folder, program, args] =
        line.split('\t').collect::<Vec<_>>()[..]
    else {
        return None;
    };
    let reach = match reach {
        "read" => Reach::Read,
        "change" => Reach::Change,
        "arguments" => Reach::Arguments { once: false },
        _ => Reach::Snapshot(reach.strip_prefix("snapshot:")?.to_owned()),
    };
    let app = AppKey { id: (!id.is_empty()).then(|| id.to_owned())?, key: key.to_owned() };
    let [folder, program, args] = [folder, program, args].map(str::to_owned);
    Some(Waits { app, process: actions::number(process)?, reach, folder, program, args })
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::fd::AsFd;

    use super::*;

    /// The connection, and bundled's end of it.
    fn connected() -> (Bundled, BufReader<UnixStream>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        (Bundled::new(ours), BufReader::new(theirs))
    }

    /// The request bundled reads next.
    fn asked(bundled: &mut Bundled, theirs: &mut BufReader<UnixStream>) -> String {
        bundled.write().unwrap();
        let mut line = String::new();
        theirs.read_line(&mut line).unwrap();
        line
    }

    fn says(
        bundled: &mut Bundled,
        theirs: &BufReader<UnixStream>,
        text: &str,
    ) -> Result<Vec<FromBundled>, Gone> {
        theirs.get_ref().write_all(text.as_bytes()).unwrap();
        bundled.read()
    }

    fn app(id: &str) -> AppKey {
        AppKey { id: id.into(), key: "K".into() }
    }

    #[test]
    fn requests_go_one_at_a_time_and_are_answered_in_order() {
        let (mut bundled, mut theirs) = connected();
        for ask in [Ask::RunOf(7), Ask::RunOf(8), Ask::RunOf(8)] {
            assert_eq!(bundled.ask(ask), Ok(true));
        }
        assert_eq!(asked(&mut bundled, &mut theirs), "run-of\t7\n");
        assert!(!bundled.wants_write(), "the second waits for the first's answer");
        let answers = says(&mut bundled, &theirs, "run\tmail\tK\tlaunched\t1.2\n").unwrap();
        let mail = Run { app: app("mail"), launched: true, version: "1.2".into() };
        assert!(matches!(&answers[..], [FromBundled::Run { process: 7, run: Some(run) }]
            if *run == mail));
        assert_eq!(asked(&mut bundled, &mut theirs), "run-of\t8\n");
        let answers = says(&mut bundled, &theirs, "error process 8 is no app\n").unwrap();
        assert!(matches!(&answers[..], [FromBundled::Run { process: 8, run: None }]));
        assert!(!bundled.wants_write(), "one that waited was not asked twice");
    }

    #[test]
    fn an_app_is_reached_by_the_descriptor_that_comes_with_the_answer() {
        let (mut bundled, mut theirs) = connected();
        bundled.ask(Ask::Reach(app("mail"))).unwrap();
        assert_eq!(asked(&mut bundled, &mut theirs), "reach\tmail\n");
        let (link, mut far) = UnixStream::pair().unwrap();
        sysapi::net::send_with_fds(theirs.get_ref(), b"ok reached mail\n", &[link.as_fd()])
            .unwrap();
        let mut answers = bundled.read().unwrap();
        let Some(FromBundled::Reached { link: Ok(mut link), .. }) = answers.pop() else {
            panic!("{answers:?}");
        };
        link.write_all(b"x").unwrap();
        let mut byte = [0];
        far.read_exact(&mut byte).unwrap();

        bundled.ask(Ask::Reach(app("notes"))).unwrap();
        asked(&mut bundled, &mut theirs);
        let answers = says(&mut bundled, &theirs, "error notes takes nothing now\n").unwrap();
        assert!(
            matches!(&answers[..], [FromBundled::Reached { link: Err(Unreached::Gone(why)), .. }]
            if why.contains("nothing"))
        );
        bundled.ask(Ask::Reach(app("atlas"))).unwrap();
        asked(&mut bundled, &mut theirs);
        let answers = says(&mut bundled, &theirs, "refused\tClose Atlas.\n").unwrap();
        assert!(
            matches!(&answers[..], [FromBundled::Reached { link: Err(Unreached::Refused(why)), .. }]
            if why == "Close Atlas.")
        );
        bundled.ask(Ask::Reach(app("notes"))).unwrap();
        asked(&mut bundled, &mut theirs);
        let bare = says(&mut bundled, &theirs, "ok reached notes\n");
        assert!(matches!(bare, Err(Gone::Protocol(_))), "no descriptor");
    }

    #[test]
    fn a_change_has_the_apps_asked_for_again() {
        let (mut bundled, mut theirs) = connected();
        bundled.ask(Ask::Apps).unwrap();
        assert_eq!(asked(&mut bundled, &mut theirs), "apps\n");
        // Changed while the list is on its way, and cut anywhere.
        assert!(says(&mut bundled, &theirs, "app\tmail\t1\tK\tdu").unwrap().is_empty());
        let rest = "kovo\t/apps/mail\nchanged\nchanged\napp\tfiles\t2\t\tsealed\t/system/f\nend\n";
        let answers = says(&mut bundled, &theirs, rest).unwrap();
        let [FromBundled::Installed(apps)] = &answers[..] else { panic!("{answers:?}") };
        assert_eq!(apps.len(), 2);
        assert_eq!((&apps[0].key, apps[0].from), (&app("mail"), From::Dukovo));
        assert_eq!((apps[1].key.key.as_str(), apps[1].from), ("", From::Sealed));
        assert_eq!(asked(&mut bundled, &mut theirs), "apps\n");
        assert_eq!(says(&mut bundled, &theirs, "end\n").unwrap().len(), 1);
        assert!(says(&mut bundled, &theirs, "changed\n").unwrap().is_empty());
        assert_eq!(asked(&mut bundled, &mut theirs), "apps\n", "asked unprompted");
    }

    #[test]
    fn a_run_that_waits_is_asked_about_and_allowed_by_its_number() {
        let (mut bundled, mut theirs) = connected();
        bundled.ask(Ask::Asked(4)).unwrap();
        assert_eq!(asked(&mut bundled, &mut theirs), "asked\t4\n");
        let args = "x ".repeat(8 << 10);
        let line = format!("wants\tmail\tK\t310\tsnapshot:daily 2\t/users/ada\tgrep\t{args}\n");
        let mut answers = says(&mut bundled, &theirs, &line).unwrap();
        while answers.is_empty() {
            answers = bundled.read().unwrap();
        }
        let [FromBundled::Asked { run: 4, waits: Ok(waits) }] = &answers[..] else {
            panic!("{answers:?}")
        };
        let reach = Reach::Snapshot("daily 2".into());
        let wanted = Waits {
            app: app("mail"),
            process: 310,
            reach,
            folder: "/users/ada".into(),
            program: "grep".into(),
            args,
        };
        assert_eq!(**waits, wanted);
        for (said, does) in [("ok allowed\n", Ok(())), ("error it ended\n", Err("it ended"))] {
            bundled.ask(Ask::Allow(4)).unwrap();
            assert_eq!(asked(&mut bundled, &mut theirs), "allow\t4\n");
            let answers = says(&mut bundled, &theirs, said).unwrap();
            assert!(matches!(&answers[..], [FromBundled::Allowed { run: 4, goes }]
                if goes.as_ref().map_err(String::as_str) == does.as_ref().map_err(|why| *why)));
        }
        bundled.ask(Ask::Asked(5)).unwrap();
        asked(&mut bundled, &mut theirs);
        let answers = says(&mut bundled, &theirs, "error it has ended\n").unwrap();
        assert!(matches!(&answers[..], [FromBundled::Asked { run: 5, waits: Err(_) }]));
    }

    #[test]
    fn a_line_that_answers_nothing_ends_the_connection() {
        for (ask, said) in [
            (None, "end\n"),
            (Some(Ask::Apps), "app\tmail\t1\tK\tmine\t/a\n"),
            (Some(Ask::Apps), "app\tmail\t1\tK\tother\ta\n"),
            (Some(Ask::RunOf(1)), "ok then\n"),
            (Some(Ask::Reach(app("a"))), "run\ta\tK\tasked\t1\n"),
            (Some(Ask::Allow(4)), "wants\ta\tK\t310\tread\t/\tls\t\n"),
            (Some(Ask::Asked(4)), "ok allowed\n"),
            (Some(Ask::Asked(4)), "wants\ta\tK\t310\twrite\t/\tls\t\n"),
            (Some(Ask::Asked(4)), "wants\ta\tK\t310\tread\t/\tls\n"),
        ] {
            let (mut bundled, theirs) = connected();
            if let Some(ask) = ask {
                bundled.ask(ask).unwrap();
            }
            let gone = says(&mut bundled, &theirs, said);
            assert!(matches!(gone, Err(Gone::Protocol(_))), "{said:?}");
        }
        let (mut bundled, theirs) = connected();
        let part = "x".repeat(PART_MOST);
        for _ in 0..LINE_MOST / PART_MOST {
            assert!(says(&mut bundled, &theirs, &part).unwrap().is_empty());
        }
        assert!(matches!(says(&mut bundled, &theirs, "x\n"), Err(Gone::Protocol(_))));
    }

    #[test]
    fn the_requests_that_wait_have_a_bound() {
        let (mut bundled, _theirs) = connected();
        let taken = (0..1000).filter(|&n| bundled.ask(Ask::RunOf(n)).unwrap()).count();
        // One is out, and the rest wait.
        assert_eq!(taken, ASKS_MOST + 1);
    }
}
