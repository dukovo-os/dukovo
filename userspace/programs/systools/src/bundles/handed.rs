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
//! On the same connection docd says which folders the app is to have in place
//! ([`super::in_place`], ADR 1471), and which were taken back from it. Each of
//! its lines is done before the next, and one that comes while a folder is
//! looked through ends that. The next docd hears from the runner which folders
//! are in place, as the person may have taken one back while there was none.
//!
//! When an app finds nothing at `/documents`, the runner has said why on the
//! standard error.

use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use file_work::allow::socket;
use file_work::apps::{Answer as Said, Manage, NotInPlace, Refused};
use file_work::ask::{Answer, Answered, Ask, Asked, Hello, VERSION};
use file_work::wire::{self, Reader};
use sysapi::poll::{self, PollFd};

use super::in_place::Places;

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

/// How long a folder is looked through at the most: the person waits for it.
const SEARCHES_FOR: Duration = Duration::from_secs(30);

/// The number of what docd is told that it did not ask by one.
const TOLD: u32 = 2;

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
    /// What it said that was not done yet, with the descriptors beside it.
    waits: VecDeque<(Said, Vec<OwnedFd>)>,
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
        let mut docd = Docd { stream, said: Reader::default(), waits: VecDeque::new() };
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

    /// Takes in what it says, and whether more can come.
    fn hear(&mut self) -> io::Result<bool> {
        let more = self.said.receive(&self.stream)?;
        self.take_in()?;
        Ok(more)
    }

    /// Takes what came with the answer before as what it says now.
    fn take_in(&mut self) -> io::Result<()> {
        while let Some(line) = self.said.line()? {
            let Answered { answer, .. }: Answered = serde_json::from_slice(line)?;
            let beside = self.said.beside(answer.beside())?;
            if let Answer::App(said) = answer {
                self.waits.push_back((said, beside));
            }
        }
        Ok(())
    }

    /// Whether it waits for something other than what is being done.
    fn says_more(&self) -> bool {
        !self.waits.is_empty() || poll::wait_readable(&self.stream, Duration::ZERO).unwrap_or(true)
    }

    /// Tells it what came of what it asked by `number`.
    fn tell(&self, number: u64, done: Result<(), NotInPlace>) -> io::Result<()> {
        self.says(Manage::InPlace { number, refused: done.err() })
    }

    /// Says `what`, which it does not answer.
    fn says(&self, what: Manage) -> io::Result<()> {
        self.write(&Asked { id: TOLD, ask: Ask::Manage(what) }, None)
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
    /// for the app whose first process is `process`. `places` has its folders
    /// in place, if it may have any.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn follow(self, process: u64, places: Option<Places>) -> Following {
        let following = UnixStream::pair().and_then(|(ours, run)| {
            let thread = std::thread::Builder::new().name("documents".into());
            Ok((ours, thread.spawn(move || self.follows(process, places, &run))?))
        });
        if let Err(why) = &following {
            eprintln!("bundle: the app loses its files if docd ends: {why}");
        }
        Following(following.ok())
    }

    fn follows(mut self, process: u64, mut places: Option<Places>, run: &UnixStream) {
        loop {
            if !self.hears(&mut places, run) {
                return;
            }
            match self.again(process, run) {
                Ok(true) => {
                    for path in places.iter().flat_map(Places::paths) {
                        // One that hears nothing has ended, which is seen next.
                        let _ = self.docd.says(Manage::WorksIn { folder: path.to_owned() });
                    }
                }
                Ok(false) => return,
                Err(why) => {
                    eprintln!("bundle: the app has no files from now on: {why}");
                    return;
                }
            }
        }
    }

    /// Does what docd says until it ends. False if the run ended first.
    fn hears(&mut self, places: &mut Option<Places>, run: &UnixStream) -> bool {
        let mut more = self.docd.take_in().is_ok();
        loop {
            while let Some((said, beside)) = self.docd.waits.pop_front() {
                // One that hears no answer has ended.
                more &= self.does(places, said, beside, run).is_ok();
            }
            if !more {
                return true;
            }
            if ends(Some(&self.docd.stream), run, None) {
                return false;
            }
            // What makes no sense is its end too: the next one begins anew.
            more = self.docd.hear().unwrap_or(false);
        }
    }

    /// Does one thing that docd says.
    fn does(
        &mut self,
        places: &mut Option<Places>,
        said: Said,
        mut beside: Vec<OwnedFd>,
        run: &UnixStream,
    ) -> io::Result<()> {
        match said {
            Said::InPlace(asked) => {
                let until = Instant::now() + SEARCHES_FOR;
                let goes_on = || {
                    Instant::now() < until
                        && !self.docd.says_more()
                        && !ends(None, run, Some(Duration::ZERO))
                };
                let done = match (places, beside.pop()) {
                    (Some(places), Some(folder)) => places.does(&asked, folder, &goes_on),
                    _ => Err(NotInPlace::Failed),
                };
                self.docd.tell(asked.number, done)
            }
            Said::TakenBack { number, path } => {
                let done = places.as_mut().map_or(Ok(()), |places| places.taken_back(&path));
                self.docd.tell(number, done)
            }
            _ => Ok(()),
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
    use std::io::{Read, Write};
    use std::os::unix::fs::MetadataExt;
    use std::sync::mpsc::{Receiver, channel};

    use file_work::apps::{InPlace, Step};

    use super::super::boxed::tests::Home;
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
        let following = handed.follow(71, None);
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
        let _following = handed.follow(71, None);
        let docd = docd.join().unwrap();
        assert_eq!((&docd.stream).read(&mut [0]).unwrap(), 0, "the runner let go");
    }

    /// A run that notes that it is to end, and takes what it is given.
    struct Ends(std::sync::mpsc::Sender<String>);

    impl super::super::in_place::Run for Ends {
        fn attach(&self, _: &str, _: &OwnedFd) -> Result<(), String> {
            Ok(())
        }

        fn detach(&self, _: &str) -> Result<(), String> {
            Ok(())
        }

        fn end(&self, line: String) -> bool {
            self.0.send(line).is_ok()
        }
    }

    impl Played {
        /// Has the runner do `step` with the folder at `path`, and hears what
        /// comes of it.
        fn gives(&mut self, path: &str, step: Step) -> Option<NotInPlace> {
            self.gives_and_says(path, step, []);
            match self.says() {
                Manage::InPlace { number: 5, refused } => refused,
                other => panic!("{other:?}"),
            }
        }

        /// The same, with `more` that comes at once, and hears nothing.
        fn gives_and_says(&self, path: &str, step: Step, more: impl IntoIterator<Item = Said>) {
            let folder = File::open(path).unwrap();
            let asked = Said::InPlace(InPlace { number: 5, path: path.into(), step });
            let lines = std::iter::once(asked).chain(more).map(|said| {
                serde_json::to_string(&Answered { id: 1, answer: Answer::App(said) }).unwrap()
            });
            let lines = lines.collect::<Vec<_>>().join("\n") + "\n";
            wire::send(&self.stream, lines.as_bytes(), &[folder.as_fd()]).unwrap();
        }

        fn says(&mut self) -> Manage {
            let asked: Asked = self.hear();
            let Ask::Manage(manage) = asked.ask else { panic!("{:?}", asked.ask) };
            manage
        }
    }

    /// A run with the process 71 and the home `home`, its docd, the way of
    /// those after that, and what the run says as it is to end.
    fn follows(home: &Home) -> (Following, Played, Receiver<Played>, Receiver<String>) {
        let (connect, docds) = way();
        let (ends, ended) = channel();
        let at = home.0.to_str().unwrap();
        let places = Places::new(Box::new(Ends(ends)), "org.example.code".into(), at, []);
        let begun = std::thread::spawn(move || Handed::by(connect, served()));
        let mut docd = docds.recv().unwrap();
        docd.greets();
        let mut handed = begun.join().unwrap().unwrap();
        let begun = std::thread::spawn(move || handed.begin(71).map(|()| handed));
        docd.is_asked();
        docd.answers(Said::Ok);
        let handed = begun.join().unwrap().unwrap();
        (handed.follow(71, Some(places)), docd, docds, ended)
    }

    /// A folder is looked through no longer once docd has more to say.
    #[test]
    fn no_search_keeps_a_folder_from_being_taken_back() {
        let home = Home::new("handed-search");
        let work = home.folder("work");
        for number in 0..300 {
            home.file(&format!("work/{number}"));
        }
        // No folder is looked through before a key has a second name.
        home.file(".ssh/id_ed25519");
        std::fs::hard_link(home.at(".ssh/id_ed25519"), home.at("other")).unwrap();
        let (mut handed, mut docd, _docds, _ended) = follows(&home);
        assert_eq!(docd.gives(&work, Step::Search), None);
        let back = Said::TakenBack { number: 9, path: work.clone() };
        docd.gives_and_says(&work, Step::Search, [back]);
        let refused = Some(NotInPlace::TooLarge);
        assert_eq!(docd.says(), Manage::InPlace { number: 5, refused });
        assert_eq!(docd.says(), Manage::InPlace { number: 9, refused: None });
        handed.0.take();
    }

    /// The person may take a folder back while there is no docd to say so to
    /// the runner.
    #[test]
    fn the_next_docd_hears_what_is_in_place_and_can_have_the_app_end_for_it() {
        let home = Home::new("handed-again");
        let work = home.folder("work");
        let (mut handed, mut docd, docds, ended) = follows(&home);
        assert_eq!(docd.gives(&work, Step::Search), None);
        assert_eq!(docd.gives(&work, Step::Attach), None);
        drop(docd);
        let mut docd = docds.recv().unwrap();
        docd.greets();
        assert_eq!(docd.is_asked().0, files(71, 1));
        docd.answers(Said::Ok);
        assert_eq!(docd.says(), Manage::WorksIn { folder: work.clone() });
        docd.answers(Said::TakenBack { number: 9, path: work.clone() });
        assert_eq!(docd.says(), Manage::InPlace { number: 9, refused: None });
        assert!(ended.recv().unwrap().contains(&work));
        handed.0.take();
    }
}
