// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app as it was, in a second window (section 24.4 of the design): the
//! app starts its own program again with `DUKUI_PAST=1` (`past.rs`), which
//! plays the recording it is given up to a step and stands still there. For
//! each step the person goes to there is a process of its own, which takes
//! the place of the one before once its windows show, so that nothing
//! flickers. While one comes, the last step asked for waits.
//!
//! The two talk through the copy's standard output and input. It says how
//! far it was played, in one line, once it shows, and it ends when its input
//! does, as when the app that started it is gone.
//!
//! A test of the app's own (`Beside::make_test`) is `dukovo`'s to write, for
//! it has the project: the recording goes to it in a line on standard error.

use std::ffi::OsString;
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::{fs, thread};

use dukui_platform::{Platform, PlatformError, Waker};
use serde_json::{Value as Json, json};

use super::past::{PAST, SAYS, line};
use crate::host::AppHost;
use crate::host::beside::{Beside, News, PlayedFile, message, test_text};
use crate::recording::Recording;
use crate::{Text, log};

/// The start of the line that has `dukovo` write a test. JSON follows: the
/// `step` it begins after, and the `recording` up to there, as its file's
/// text.
const TEST: &str = "dukovo-test: ";

/// A variable of the environment, and the folder it names.
type Home = (&'static str, PathBuf);

/// Starts a copy that plays the recording of a file up to a step.
type Start = dyn FnMut(&Path, usize) -> io::Result<Child>;

/// The copies of the app that show it as it was.
pub(crate) struct Copies {
    played: PlayedFile,
    /// Starts one that plays that file up to a step.
    start: Box<Start>,
    /// Whether `dukovo` reads what this app says.
    for_dukovo: bool,
    waker: Waker,
    /// What the copies say, each with its number.
    says: mpsc::Sender<(u64, Heard)>,
    said: mpsc::Receiver<(u64, Heard)>,
    /// How many were started.
    started: u64,
    /// The one that shows, and the one that comes in its place.
    shows: Option<Copy>,
    comes: Option<Copy>,
    /// The step asked for since that one was started.
    wants: Option<usize>,
    /// Why there is none, which is still to be told.
    failed: Option<News>,
}

/// A process that shows the app as it was. It ends with this.
struct Copy {
    number: u64,
    child: Child,
}

impl Drop for Copy {
    fn drop(&mut self) {
        // One that ended by itself has nothing to stop.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What came from a copy.
#[derive(Debug)]
enum Heard {
    /// It shows, and how far it was played.
    Shows(Json),
    Ended,
}

impl Copies {
    /// Copies of this program, whose data is in `data`, for the loop that
    /// `waker` wakes. Where the app's folders are made for the run, `home`
    /// is the variable of the environment that names them, and their folder.
    pub(crate) fn of_this_program(data: &Path, waker: Waker, home: Option<Home>) -> Copies {
        let for_dukovo = std::env::var_os("DUKUI_RECORD").is_some_and(|value| value != "0");
        let start = move |file: &Path, step| start_again_at(file, step, home.as_ref());
        Copies::new(data, waker, for_dukovo, start)
    }

    fn new(
        data: &Path,
        waker: Waker,
        for_dukovo: bool,
        start: impl FnMut(&Path, usize) -> io::Result<Child> + 'static,
    ) -> Copies {
        let (says, said) = mpsc::channel();
        Copies {
            played: PlayedFile::of_app(data),
            start: Box::new(start),
            for_dukovo,
            waker,
            says,
            said,
            started: 0,
            shows: None,
            comes: None,
            wants: None,
            failed: None,
        }
    }

    /// Starts the copy that is asked for, unless one is on its way.
    fn start_wanted(&mut self) -> io::Result<()> {
        if self.comes.is_some() {
            return Ok(());
        }
        let Some(step) = self.wants.take() else { return Ok(()) };
        let mut child = (self.start)(self.played.path(), step)?;
        self.started += 1;
        let number = self.started;
        let output = child.stdout.take();
        // From here on it ends with its `Copy`.
        self.comes = Some(Copy { number, child });
        let (says, waker) = (self.says.clone(), self.waker.clone());
        thread::Builder::new().name("beside".into()).spawn(move || {
            let tell = |heard| {
                // Nobody asks any more once the app ends.
                let _ = says.send((number, heard));
                waker.wake();
            };
            for line in output.into_iter().flat_map(|output| BufReader::new(output).lines()) {
                let Ok(line) = line else { break };
                match line.strip_prefix(SAYS).and_then(|says| serde_json::from_str(says).ok()) {
                    Some(says) => tell(Heard::Shows(says)),
                    // The app's own words, from before it was launched.
                    None => eprintln!("{line}"),
                }
            }
            tell(Heard::Ended);
        })?;
        Ok(())
    }

    /// Takes in what the copy `number` said. Returns what there is to tell
    /// the inspector of it.
    fn hear(&mut self, number: u64, heard: &Heard) -> Option<News> {
        let is = |copy: &mut Copy| copy.number == number;
        match heard {
            Heard::Shows(played) => {
                let copy = self.comes.take_if(is)?;
                // The one before goes now that this one is in its place.
                self.shows = Some(copy);
                let number = |name: &str| played[name].as_u64();
                let steps = number("steps").unwrap_or_default();
                Some(News::shown(steps, played["why"].as_str(), number("differs")))
            }
            Heard::Ended => {
                if self.comes.take_if(is).is_some() {
                    // The one before is of another step than the last asked
                    // for.
                    (self.wants, self.shows) = (None, None);
                    return Some(News::Failed(message("ended")));
                }
                self.shows.take_if(is)?;
                // One that comes shows the app again.
                self.comes.is_none().then_some(News::Closed)
            }
        }
    }
}

impl Beside for Copies {
    fn go(&mut self, recording: &Recording, step: usize) {
        self.wants = Some(step);
        if let Err(error) = self.played.write(recording).and_then(|()| self.start_wanted()) {
            (self.wants, self.shows) = (None, None);
            self.failed = Some(News::not_started(&error.to_string()));
            self.waker.wake();
        }
    }

    fn end(&mut self) {
        (self.wants, self.comes, self.shows) = (None, None, None);
        self.played.remove();
    }

    fn news(&mut self) -> Vec<News> {
        let mut news: Vec<News> = self.failed.take().into_iter().collect();
        while let Ok((number, heard)) = self.said.try_recv() {
            news.extend(self.hear(number, &heard));
        }
        if let Err(error) = self.start_wanted() {
            self.shows = None;
            news.push(News::not_started(&error.to_string()));
        }
        news
    }

    fn can_make_tests(&self) -> bool {
        self.for_dukovo
    }

    fn make_test(&mut self, recording: &Recording, step: usize) -> Result<(), Text> {
        let text = test_text(recording)?;
        eprintln!("{TEST}{}", json!({ "step": step, "recording": text }));
        Ok(())
    }
}

impl Drop for Copies {
    fn drop(&mut self) {
        self.end();
    }
}

/// Starts this program again, to play `file` up to `step`, with its files
/// where `home` says.
fn start_again_at(file: &Path, step: usize, home: Option<&Home>) -> io::Result<Child> {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    Command::new(std::env::current_exe()?)
        .args(arguments)
        .env(PAST, "1")
        .env("DUKUI_REPLAY", file)
        .env("DUKUI_REPLAY_TO", step.to_string())
        .envs(home.map(|(name, folder)| (name, folder)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
}

/// Runs the app of `host`, which shows its past, until its windows close or
/// the app that started it is done with it. `to` is what that one hears.
///
/// # Errors
///
/// As [`AppHost::run`]'s.
pub(crate) fn run_past<P: Platform>(
    host: &mut AppHost<P>,
    mut to: fs::File,
) -> Result<(), PlatformError> {
    let (ends, ended) = mpsc::channel::<()>();
    let waker = host.waker();
    let hears = thread::Builder::new().name("beside".into()).spawn(move || {
        let _ = io::copy(&mut io::stdin(), &mut io::sink());
        drop(ends);
        waker.wake();
    });
    if let Err(error) = hears {
        log::info(format_args!("the app's past stays when the app ends: {error}"));
    }
    host.run_with(|host| {
        if let Some(played) = host.take_past_shown()
            && let Err(error) = writeln!(to, "{SAYS}{}", line(&played))
        {
            log::info(format_args!("nobody hears how far the app was played: {error}"));
        }
        ended.try_recv() == Err(mpsc::TryRecvError::Empty)
    })
}

#[cfg(all(test, unix))]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use dukui_platform::EventLoop;

    use super::*;
    use crate::element::IntoElement as _;
    use crate::stored::store::OWN;
    use crate::testing::TestApp;
    use crate::{App, Component, Cx, Element, Standard, text};

    struct Page;

    impl Component for Page {
        type Command = Standard;

        fn view(&self) -> Element<Standard> {
            text(Text::data("a page")).into_element()
        }

        fn run(&mut self, _: Standard, _: &mut Cx<Page>) {}
    }

    /// Copies that are each a shell which does what `does` says for a step,
    /// and the steps they were started for.
    struct Stage {
        copies: Copies,
        wakes: EventLoop,
        started: Rc<RefCell<Vec<usize>>>,
        folder: PathBuf,
        recording: Recording,
    }

    impl Stage {
        fn new(name: &str, does: impl Fn(usize) -> String + 'static) -> Stage {
            let folder = format!("dukui-beside-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let wakes = EventLoop::new().unwrap();
            let started = Rc::new(RefCell::new(Vec::new()));
            let steps = Rc::clone(&started);
            let start = move |file: &Path, step: usize| {
                assert!(file.exists());
                steps.borrow_mut().push(step);
                Command::new("sh")
                    .args(["-c", &does(step)])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()
            };
            let copies = Copies::new(&folder, wakes.waker(), false, start);
            let recording = TestApp::new(App::new("org.example.page").window(|| Page)).recording();
            Stage { copies, wakes, started, folder, recording }
        }

        /// The news up to the next, or none within a while.
        fn news(&mut self) -> Vec<News> {
            let until = Instant::now() + Duration::from_secs(20);
            while Instant::now() < until {
                let news = self.copies.news();
                if !news.is_empty() {
                    return news;
                }
                self.wakes.wait(&mut [], Some(until)).unwrap();
            }
            Vec::new()
        }
    }

    impl Drop for Stage {
        fn drop(&mut self) {
            self.copies.end();
            // They are empty by now.
            fs::remove_dir(self.folder.join(OWN)).unwrap();
            fs::remove_dir(&self.folder).unwrap();
        }
    }

    fn shows(says: &Json) -> String {
        format!("echo '{SAYS}{says}'; cat")
    }

    #[test]
    fn a_step_shows_in_place_of_the_one_before_and_the_last_asked_for_is_next() {
        let mut stage = Stage::new("next", |step| shows(&json!({ "steps": step, "of": 9 })));
        let recording = stage.recording.clone();
        for step in [3, 4, 5] {
            stage.copies.go(&recording, step);
        }
        let shown = [News::Shown { trouble: None }];
        assert_eq!(stage.news(), shown);
        assert_eq!(stage.news(), shown);
        assert_eq!(*stage.started.borrow(), [3, 5], "4 was asked for and no longer");
        let last = stage.copies.shows.as_ref().map(|copy| copy.number);
        assert_eq!((last, stage.copies.comes.is_none()), (Some(2), true));
        // The first one's end is no news.
        assert!(stage.copies.news().is_empty());
    }

    #[test]
    fn what_stood_in_the_way_is_told_with_it() {
        let says = json!({ "steps": 2, "of": 9, "why": "`AddNote` takes one thing more" });
        let mut stage = Stage::new("trouble", move |_| format!("echo hello; {}", shows(&says)));
        let recording = stage.recording.clone();
        stage.copies.go(&recording, 3);
        let news = stage.news();
        let [News::Shown { trouble: Some(trouble) }] = &news[..] else { panic!("{news:?}") };
        let says = crate::i18n::Translations::english().format(trouble);
        assert!(says.contains("`AddNote` takes one thing more"), "{says}");
    }

    #[test]
    fn one_that_the_person_closes_and_one_that_never_shows_are_told_apart() {
        let mut stage = Stage::new("ends", |step| match step {
            1 => format!("echo '{SAYS}{{}}'"),
            _ => "exit 1".to_owned(),
        });
        let recording = stage.recording.clone();
        stage.copies.go(&recording, 1);
        let mut news = stage.news();
        if news.len() < 2 {
            news.extend(stage.news());
        }
        assert_eq!(news, [News::Shown { trouble: None }, News::Closed]);
        stage.copies.go(&recording, 2);
        assert_eq!(stage.news(), [News::Failed(message("ended"))]);
    }

    #[test]
    fn a_program_that_does_not_start_is_told_with_why() {
        let mut stage = Stage::new("none", |_| String::new());
        stage.copies.start = Box::new(|_, _| Err(io::ErrorKind::NotFound.into()));
        let recording = stage.recording.clone();
        stage.copies.go(&recording, 1);
        assert_eq!(
            stage.news(),
            [News::not_started(&io::Error::from(io::ErrorKind::NotFound).to_string())]
        );
        assert!(stage.copies.news().is_empty());
    }
}
