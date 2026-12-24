// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way of an app to the files it is handed (ADR 1225), if it shows
//! windows or names what it opens. Its view has two things for them: the
//! socket that docd(8), the person's file service, has for confined apps,
//! and `/documents`, a filesystem of this run's own that docd serves.
//!
//! The runner makes the filesystem, since it builds the view, and hands
//! docd its connection to the kernel once it knows the app's first process:
//! by that docd learns from bundled(8) whose files are to be in there. The
//! app starts after docd took it.
//!
//! The runner keeps the connection to the kernel as well. A docd that ends
//! leaves the calls of the app to wait, and the runner brings the
//! connection to the next one, which answers them. When none takes it, the
//! runner lets it go, and the calls fail.
//!
//! When an app finds nothing at `/documents`, the runner has said why on the
//! standard error.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use file_work::allow::socket;
use file_work::apps::{Answer as Said, Manage, Refused};
use file_work::ask::{Answer, Answered, Ask, Asked, Hello, VERSION};
use file_work::wire::{self, Reader};
use sysapi::poll::{self, PollFd};

/// Where the app finds the files, below the root of its view.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const AT: &str = "documents";

/// How long docd has to take the filesystem. It asks bundled one thing.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long the next docd has to take it after one ended. authd starts it
/// for the runner's connection, but lets one that fails again and again rest
/// for up to 30 seconds.
const FINDS_WITHIN: Duration = Duration::from_secs(60);

/// How long the runner waits between two tries.
const TRIES_EVERY: Duration = Duration::from_millis(250);

/// How a connection to docd's socket is made.
type Connect = Box<dyn Fn() -> io::Result<UnixStream> + Send>;

/// The filesystem of a run, and the docd that is to serve it.
pub struct Handed {
    connect: Connect,
    /// The filesystem's connection to the kernel.
    served: File,
    docd: Docd,
    /// How many docds were asked to serve it before this one.
    before: u32,
}

/// A connection to docd.
struct Docd {
    stream: UnixStream,
    said: Reader,
}

/// Follows a run until this is dropped.
pub struct Following(Option<(UnixStream, JoinHandle<()>)>);

/// Why docd does not serve the filesystem.
#[derive(Debug)]
enum Not {
    /// It is not there, or ended.
    There(io::Error),
    /// It will not.
    Refused(Refused),
}

impl From<io::Error> for Not {
    fn from(error: io::Error) -> Not {
        Not::There(error)
    }
}

impl std::fmt::Display for Not {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Not::There(error) => write!(f, "{}", crate::util::strip_os_error(error)),
            Not::Refused(Refused::Unknown) => f.write_str("it cannot tell which app this is"),
            Not::Refused(why) => write!(f, "it refused: {why:?}"),
        }
    }
}

impl Docd {
    /// Greets the docd at the other end of `stream`.
    fn greet(stream: UnixStream) -> io::Result<Docd> {
        let mut docd = Docd { stream, said: Reader::default() };
        docd.write(&Hello { version: VERSION }, None)?;
        let hello: Hello = docd.read(Instant::now() + PATIENCE)?;
        if hello.version == VERSION {
            Ok(docd)
        } else {
            Err(io::Error::other(format!("docd speaks version {}", hello.version)))
        }
    }

    fn write(&self, said: &impl serde::Serialize, beside: Option<&File>) -> io::Result<()> {
        let mut line = serde_json::to_vec(said)?;
        line.push(b'\n');
        let beside: Vec<_> = beside.iter().map(AsFd::as_fd).collect();
        wire::send(&self.stream, &line, &beside)
    }

    fn read<T: serde::de::DeserializeOwned>(&mut self, until: Instant) -> io::Result<T> {
        loop {
            if let Some(line) = self.said.line()? {
                return Ok(serde_json::from_slice(line)?);
            }
            let left = until.saturating_duration_since(Instant::now());
            if !poll::wait_readable(&self.stream, left)? {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if !self.said.receive(&self.stream)? {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
    }

    /// Has docd serve `served` for the app whose first process is `process`,
    /// as `before` docds did before it.
    fn serve(&mut self, served: &File, process: u64, before: u32) -> Result<(), Not> {
        let ask = Ask::Manage(Manage::Documents { process, before });
        self.write(&Asked { id: 1, ask }, Some(served))?;
        let answered: Answered = self.read(Instant::now() + PATIENCE)?;
        match answered.answer {
            Answer::App(Said::Ok) => Ok(()),
            Answer::App(Said::Refused(why)) => Err(Not::Refused(why)),
            other => Err(io::Error::other(format!("docd said {other:?}")).into()),
        }
    }
}

impl Handed {
    /// Readies the filesystem that is served through `served` for an app of
    /// the account `uid`.
    ///
    /// # Errors
    ///
    /// When there is no docd.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn new(uid: u32, served: File) -> io::Result<Handed> {
        Handed::by(Box::new(move || UnixStream::connect(socket(uid))), served)
    }

    fn by(connect: Connect, served: File) -> io::Result<Handed> {
        let docd = Docd::greet(connect()?)?;
        Ok(Handed { connect, served, docd, before: 0 })
    }

    /// Has docd serve the files of the app whose first process is `process`,
    /// before that runs. It opens nothing.
    ///
    /// # Errors
    ///
    /// Why the app gets no files.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn begin(&mut self, process: u64) -> Result<(), String> {
        self.docd.serve(&self.served, process, self.before).map_err(|why| why.to_string())
    }

    /// Follows docd from now on for as long as what this returns is there,
    /// for the app whose first process is `process`.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn follow(self, process: u64) -> Following {
        let following = UnixStream::pair().and_then(|(ours, run)| {
            let thread = std::thread::Builder::new().name("documents".into());
            Ok((ours, thread.spawn(move || self.follows(process, &run))?))
        });
        if let Err(why) = &following {
            eprintln!("bundle: the app loses its files if docd ends: {why}");
        }
        Following(following.ok())
    }

    fn follows(mut self, process: u64, run: &UnixStream) {
        loop {
            // docd says nothing more on it: what comes is its end.
            let mut byte = [0];
            loop {
                if ends(Some(&self.docd.stream), run, None) {
                    return;
                }
                if !matches!((&self.docd.stream).read(&mut byte), Ok(1..)) {
                    break;
                }
            }
            match self.again(process, run) {
                Ok(true) => {}
                Ok(false) => return,
                Err(why) => {
                    eprintln!("bundle: the app has no files from now on: {why}");
                    return;
                }
            }
        }
    }

    /// Brings the filesystem to the next docd. False if the run ended first.
    fn again(&mut self, process: u64, run: &UnixStream) -> Result<bool, Not> {
        let until = Instant::now() + FINDS_WITHIN;
        loop {
            match self.next(process) {
                Ok(()) => return Ok(true),
                Err(Not::There(_)) if Instant::now() < until => {}
                Err(why) => return Err(why),
            }
            if ends(None, run, Some(TRIES_EVERY)) {
                return Ok(false);
            }
        }
    }

    /// Has the docd that is there now serve the filesystem.
    fn next(&mut self, process: u64) -> Result<(), Not> {
        self.docd = Docd::greet((self.connect)()?)?;
        // Counted before it is asked: one that ends before it answers may
        // have handed files over already.
        self.before += 1;
        self.docd.serve(&self.served, process, self.before)
    }
}

/// Waits until `docd` says something or ends, for `time` at the most, and
/// says whether the run ended.
fn ends(docd: Option<&UnixStream>, run: &UnixStream, time: Option<Duration>) -> bool {
    let mut fds = vec![PollFd::new(run.as_fd(), libc::POLLIN)];
    fds.extend(docd.map(|docd| PollFd::new(docd.as_fd(), libc::POLLIN)));
    loop {
        match poll::poll(&mut fds, time) {
            Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return true,
            Ok(_) => return fds[0].revents() != 0,
        }
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        if let Some((run, thread)) = self.0.take() {
            drop(run);
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    /// A docd at the other end of a connection.
    struct Played {
        stream: UnixStream,
        said: Reader,
    }

    impl Played {
        fn new(stream: UnixStream) -> Played {
            Played { stream, said: Reader::default() }
        }

        fn hear<T: serde::de::DeserializeOwned>(&mut self) -> T {
            loop {
                if let Some(line) = self.said.line().unwrap() {
                    return serde_json::from_slice(line).unwrap();
                }
                assert!(poll::wait_readable(&self.stream, PATIENCE).unwrap());
                assert!(self.said.receive(&self.stream).unwrap(), "the runner went");
            }
        }

        fn say(&self, said: &impl serde::Serialize) {
            let line = serde_json::to_string(said).unwrap() + "\n";
            (&self.stream).write_all(line.as_bytes()).unwrap();
        }

        fn greets(&mut self) {
            let hello: Hello = self.hear();
            assert_eq!(hello.version, VERSION);
            self.say(&hello);
        }

        /// What it is asked to serve, and the file that is beside it.
        fn is_asked(&mut self) -> (Manage, File) {
            let asked: Asked = self.hear();
            assert_eq!(asked.id, 1);
            let Ask::Manage(manage) = asked.ask else { panic!("{:?}", asked.ask) };
            let served = self.said.beside(1).unwrap().remove(0);
            (manage, File::from(served))
        }

        fn answers(&self, answer: Said) {
            self.say(&Answered { id: 1, answer: Answer::App(answer) });
        }
    }

    /// A way to docd, and the docds that are connected to by it.
    fn way() -> (Connect, Receiver<Played>) {
        let (to, docds) = channel();
        let connect = move || {
            let (ours, docd) = UnixStream::pair()?;
            to.send(Played::new(docd)).map_err(|_| io::ErrorKind::ConnectionRefused)?;
            Ok(ours)
        };
        (Box::new(connect), docds)
    }

    fn files(process: u64, before: u32) -> Manage {
        Manage::Documents { process, before }
    }

    fn inode(file: &File) -> u64 {
        file.metadata().unwrap().ino()
    }

    fn served() -> File {
        File::open("/dev/null").unwrap()
    }

    #[test]
    fn each_docd_in_turn_gets_the_filesystem_until_the_run_ends() {
        let (connect, docds) = way();
        let served = served();
        let same = inode(&served);
        let docd = std::thread::spawn(move || {
            for before in 0..3 {
                let mut docd = docds.recv().unwrap();
                docd.greets();
                let (asked, served) = docd.is_asked();
                assert_eq!((asked, inode(&served)), (files(71, before), same));
                // The second ends without a word: it may have begun.
                if before != 1 {
                    docd.answers(Said::Ok);
                }
                if before == 2 {
                    return (docd, docds);
                }
            }
            unreachable!()
        });
        let mut handed = Handed::by(connect, served).unwrap();
        handed.begin(71).unwrap();
        let following = handed.follow(71);
        let (docd, docds) = docd.join().unwrap();
        drop(following);
        assert_eq!((&docd.stream).read(&mut [0]).unwrap(), 0, "the run ended");
        assert!(docds.recv().is_err(), "nobody is asked after the run");
    }

    #[test]
    fn a_run_that_docd_refuses_or_never_answers_gets_no_files() {
        let (connect, docds) = way();
        let docd = std::thread::spawn(move || {
            let mut docd = docds.recv().unwrap();
            docd.greets();
            docd.is_asked();
            docd.answers(Said::Refused(Refused::Unknown));
        });
        let mut handed = Handed::by(connect, served()).unwrap();
        let why = handed.begin(71).unwrap_err();
        assert_eq!(why, "it cannot tell which app this is");
        docd.join().unwrap();

        let (connect, docds) = way();
        let docd = std::thread::spawn(move || {
            let mut docd = docds.recv().unwrap();
            let _: Hello = docd.hear();
            docd.say(&Hello { version: VERSION + 1 });
        });
        assert!(Handed::by(connect, served()).is_err());
        docd.join().unwrap();
        let gone = Box::new(|| Err(io::ErrorKind::ConnectionRefused.into()));
        assert!(Handed::by(gone, served()).is_err());
    }

    #[test]
    fn a_refusal_of_a_later_docd_is_the_end_of_the_files() {
        let (connect, docds) = way();
        let docd = std::thread::spawn(move || {
            let mut docd = docds.recv().unwrap();
            docd.greets();
            docd.is_asked();
            docd.answers(Said::Ok);
            drop(docd);
            let mut docd = docds.recv().unwrap();
            docd.greets();
            assert_eq!(docd.is_asked().0, files(71, 1));
            docd.answers(Said::Refused(Refused::Unknown));
            docd
        });
        let mut handed = Handed::by(connect, served()).unwrap();
        handed.begin(71).unwrap();
        let _following = handed.follow(71);
        let docd = docd.join().unwrap();
        assert_eq!((&docd.stream).read(&mut [0]).unwrap(), 0, "the runner let go");
    }
}
