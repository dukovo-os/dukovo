// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd asks of bundled(8), which keeps the apps, on a connection that
//! speaks for the person's account and that authd(8) opens.
//!
//! Each request is a line, and is answered before the next one is asked.
//! `changed`, which bundled says when an app was installed or removed, comes
//! between the answers and is passed over: docd asks each time it needs to
//! know. A connection that ended, as with a bundled that was started again,
//! is opened anew once for the request it failed.
//!
//! Whoever asks waits, so no thread that has something else to do does.

use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use launchers::openers::{self, At, Openers};
use sysapi::deadline::Quiet;

use crate::authd::Authd;
use crate::who::{App, AppKey};

/// The longest line of bundled's.
const LINE_MAX: u64 = 32 << 10;

/// How long an answer may take: bundled may be busy with an install.
const WAITS: Duration = Duration::from_secs(10);

/// How many processes of one connection are asked about. An app's own
/// processes are few deep, and one that starts them without end is not
/// worth more questions.
const PROCESSES_MAX: usize = 32;

/// How a connection to bundled is made.
type Connect = dyn Fn() -> io::Result<UnixStream> + Send + Sync;

/// The connection to bundled, once there was something to ask.
pub struct Bundled {
    connect: Box<Connect>,
    link: Mutex<Option<BufReader<Quiet>>>,
}

impl Bundled {
    /// The one that `authd` connects to.
    #[must_use]
    pub fn of(authd: Authd) -> Bundled {
        Bundled::by(move || authd.connect()?.bundled())
    }

    /// The one that `connect` connects to.
    pub fn by(connect: impl Fn() -> io::Result<UnixStream> + Send + Sync + 'static) -> Bundled {
        Bundled { connect: Box::new(connect), link: Mutex::new(None) }
    }

    /// Which app the processes are in, the one that connected first and then
    /// each one's parent: the one whose first process is among them. None if
    /// bundled knows of none.
    ///
    /// # Errors
    ///
    /// When bundled does not answer, or says what makes no sense.
    pub fn app_of(&self, processes: &[u64]) -> io::Result<Option<App>> {
        for process in processes.iter().take(PROCESSES_MAX) {
            let said = self.ask(&format!("run-of\t{process}\n"))?;
            if said.starts_with("error ") {
                continue;
            }
            return app(&said, *process).map(Some).ok_or_else(|| odd(&said));
        }
        Ok(None)
    }

    /// The apps that open files of the kind `kind`, a media type. With the
    /// file's `name` bundled may know another, which an app brings.
    ///
    /// # Errors
    ///
    /// When bundled does not answer, or says what makes no sense.
    pub fn openers(&self, kind: &str, name: Option<&str>) -> io::Result<Openers> {
        let kinds = self.ask_with(&openers::request(kind, name, At::Desktop), openers::read)?;
        let unknown = || Openers { kind: kind.to_owned(), ..Openers::default() };
        Ok(kinds.into_iter().next().unwrap_or_else(unknown))
    }

    /// The apps for every kind that some app opens.
    ///
    /// # Errors
    ///
    /// As [`Bundled::openers`]'s.
    pub fn all_openers(&self) -> io::Result<Vec<Openers>> {
        self.ask_with(&openers::all_request(At::Desktop), openers::read)
    }

    /// The lines that apps add to the menu of files (ADR 1291), by the kinds
    /// of the files.
    ///
    /// # Errors
    ///
    /// As [`Bundled::openers`]'s.
    pub fn file_lines(&self) -> io::Result<Vec<Openers>> {
        self.ask_with(&format!("{}\n", openers::LINES), openers::read_lines)
    }

    /// The IDs of the apps that the person can run.
    ///
    /// # Errors
    ///
    /// As [`Bundled::openers`]'s.
    pub fn apps(&self) -> io::Result<HashSet<String>> {
        self.ask_with("apps\n", |open| {
            let mut apps = HashSet::new();
            loop {
                let said = one_line(open)?;
                match said.split('\t').collect::<Vec<_>>()[..] {
                    ["end"] => return Ok(apps),
                    ["app", id, ..] if !id.is_empty() => apps.insert(id.to_owned()),
                    // One that is left out here would be taken for gone.
                    _ => return Err(odd(&said)),
                };
            }
        })
    }

    /// Passes on that the app whose first process is `run` would like to
    /// open its kinds by itself.
    ///
    /// # Errors
    ///
    /// As [`Bundled::openers`]'s.
    pub fn wishes(&self, run: u64) -> io::Result<()> {
        self.ask(&format!("wish\t{run}\n")).map(drop)
    }

    /// The line that answers the line `asked`.
    fn ask(&self, asked: &str) -> io::Result<String> {
        self.ask_with(asked, one_line)
    }

    /// What `read` reads of the answer to the line `asked`.
    fn ask_with<T>(
        &self,
        asked: &str,
        read: fn(&mut BufReader<Quiet>) -> io::Result<T>,
    ) -> io::Result<T> {
        let ask = |open: &mut BufReader<Quiet>| {
            open.get_mut().write_all(asked.as_bytes())?;
            read(open)
        };
        let mut link = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        // One that was there before may have ended since: then a new one is
        // asked the same.
        if let Some(mut open) = link.take()
            && let Ok(said) = ask(&mut open)
        {
            *link = Some(open);
            return Ok(said);
        }
        let stream = (self.connect)()?;
        let mut open = BufReader::new(Quiet::new(stream, WAITS)?);
        let said = ask(&mut open)?;
        *link = Some(open);
        Ok(said)
    }
}

/// Reads the line that answers a request of one.
fn one_line(open: &mut BufReader<Quiet>) -> io::Result<String> {
    loop {
        let mut line = String::new();
        open.by_ref().take(LINE_MAX).read_line(&mut line)?;
        let Some(said) = line.strip_suffix('\n') else {
            return Err(io::ErrorKind::UnexpectedEof.into());
        };
        if said != "changed" {
            return Ok(said.to_owned());
        }
    }
}

/// The app in `run ID KEY HOW VERSION WORD...`, whose first process is
/// `run`. Words this docd does not know are passed over.
fn app(line: &str, run: u64) -> Option<App> {
    let mut fields = line.split('\t');
    if fields.next() != Some("run") {
        return None;
    }
    let (id, key) = (fields.next()?, fields.next()?);
    let (_how, _version) = (fields.next()?, fields.next()?);
    let words: Vec<&str> = fields.collect();
    let has = |word: &str| words.contains(&word);
    let (network, git_settings) = (has("network"), has("git-settings"));
    let key = AppKey { id: id.to_owned(), key: key.to_owned() };
    (!id.is_empty()).then(|| App { key, run, network, git_settings, in_place: has("in-place") })
}

fn odd(said: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("bundled said {said:?}"))
}

#[cfg(test)]
mod tests {
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::{Bundled, app};
    use crate::who::AppKey;

    /// A bundled that knows process 71, ends each connection after `most`
    /// answers, and the number of connections it had.
    fn played(most: usize) -> (Bundled, Arc<AtomicUsize>) {
        let connections = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&connections);
        let bundled = Bundled::by(move || {
            count.fetch_add(1, Ordering::Relaxed);
            let (ours, theirs) = UnixStream::pair()?;
            thread::spawn(move || -> io::Result<()> {
                for line in BufReader::new(&theirs).lines().take(most) {
                    let said = match line?.as_str() {
                        "run-of\t71" => "changed\nrun\torg.example.draw\tkey\tlaunched\t2.1\n",
                        "run-of\t72" => "run\n",
                        "apps" => {
                            "app\torg.one\t1\tkey\tother\t/a\nchanged\napp\torg.two\t2\nend\n"
                        }
                        _ => "error that is no app\n",
                    };
                    (&theirs).write_all(said.as_bytes())?;
                }
                Ok(())
            });
            Ok(ours)
        });
        (bundled, connections)
    }

    #[test]
    fn a_process_is_in_the_app_whose_first_process_is_above_it() {
        let (bundled, connections) = played(usize::MAX);
        let app = bundled.app_of(&[90, 80, 71, 1]).unwrap().unwrap();
        assert_eq!(app.key, AppKey { id: "org.example.draw".into(), key: "key".into() });
        assert_eq!((app.run, app.network), (71, false));
        assert_eq!(bundled.app_of(&[90, 80, 1]).unwrap(), None);
        assert_eq!(bundled.app_of(&[]).unwrap(), None);
        assert!(bundled.app_of(&[72]).is_err(), "it made no sense");
        assert_eq!(connections.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn the_apps_there_are_are_all_of_them_or_none() {
        let (bundled, _) = played(usize::MAX);
        let apps = bundled.apps().unwrap();
        assert_eq!(apps, ["org.one", "org.two"].map(String::from).into());
        let refuses = Bundled::by(|| {
            let (ours, theirs) = UnixStream::pair()?;
            thread::spawn(move || (&theirs).write_all(b"app\torg.one\t1\nerror it is late\n"));
            Ok(ours)
        });
        assert!(refuses.apps().is_err());
    }

    #[test]
    fn a_connection_that_ended_is_made_again_once() {
        let (bundled, connections) = played(1);
        for _ in 0..3 {
            assert!(bundled.app_of(&[71]).unwrap().is_some());
        }
        assert_eq!(connections.load(Ordering::Relaxed), 3);
        let (bundled, connections) = played(0);
        assert!(bundled.app_of(&[71]).is_err());
        assert_eq!(connections.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn what_a_later_bundled_adds_is_passed_over() {
        let read = |line: &str| app(line, 71).map(|app| (app.key.id, app.network));
        let id = || "org.example.draw".to_owned();
        assert_eq!(read("run\torg.example.draw\tk\tasked\t1\tnetwork"), Some((id(), true)));
        assert_eq!(read("run\torg.example.draw\tk\tasked\t1\tcritical\tx"), Some((id(), false)));
        for bad in ["", "ok done", "run\t\tk\tasked\t1", "run\torg.example.draw\tk"] {
            assert_eq!(read(bad), None, "{bad:?}");
        }
    }
}
