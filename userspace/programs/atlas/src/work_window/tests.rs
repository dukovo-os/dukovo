// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window with the work and the one on taken names, played against a
//! docd that answers as the test says.

use std::io::BufReader;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use file_kit::places::Places;
use file_kit::work::{Docd, JobsNews};
use file_work::archive::{Password, Unpack};
use file_work::ask::{Answer, Answered, Ask, Asked, Doing, End, Hello, Row, Say, Saying, State};
use file_work::lines;
use file_work::plan::{Act, Moment};
use file_work::said::{
    Answer as Choices, Checked, Choice, Clash, Ended, Group, How, Left, Limits, Progress, Side, Why,
};

mod pictures;

use super::WorkWindow;
use crate::common::{Common, CommonCommand};
use crate::scratch::Scratch;

/// How long a test waits for what is to come.
const PATIENCE: Duration = Duration::from_secs(20);

/// A docd that keeps what is asked and answers from what the test gave it.
#[derive(Clone, Default)]
struct Played {
    asked: Arc<Mutex<Vec<Ask>>>,
    clashes: Vec<Clash>,
    left: Vec<Left>,
}

impl Played {
    /// Listens at `socket` for one window.
    fn listen(&self, socket: &str) {
        let listener = UnixListener::bind(socket).unwrap();
        let played = self.clone();
        std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                played.serve(stream);
            }
        });
    }

    fn serve(&self, mut stream: UnixStream) {
        let mut read = BufReader::new(stream.try_clone().unwrap());
        let Ok(Some(hello)) = lines::read::<Hello>(&mut read) else { return };
        lines::write(&mut stream, &hello).unwrap();
        while let Ok(Some(Asked { id, ask })) = lines::read(&mut read) {
            let answer = match &ask {
                Ask::Say(Say { say: Saying::Again { .. }, .. }) => Answer::Job(99),
                Ask::Say(_) => Answer::Ok,
                Ask::Clashes { .. } => {
                    Answer::Clashes(Group { rows: self.clashes.clone(), more: false })
                }
                Ask::Left { .. } => Answer::Left(Group { rows: self.left.clone(), more: false }),
                _ => continue,
            };
            let second_try = matches!(&ask, Ask::Say(Say { say: Saying::Again { .. }, .. }));
            self.asked.lock().unwrap().push(ask);
            if lines::write(&mut stream, &Answered { id, answer }).is_err() {
                return;
            }
            // The second try ends at once, as docd says after its job.
            if second_try {
                let answer = Answer::Ended(Box::new(end_of(0)));
                lines::write(&mut stream, &Answered { id, answer }).unwrap();
            }
        }
    }

    /// What was said to jobs.
    fn said(&self) -> Vec<(u64, Saying)> {
        let asked = self.asked.lock().unwrap();
        let said = asked.iter().filter_map(|ask| match ask {
            Ask::Say(say) => Some((say.job, say.say.clone())),
            _ => None,
        });
        said.collect()
    }
}

/// The window on a played docd, and the home of its person.
struct Stage {
    app: TestApp,
    played: Played,
    _home: Scratch,
}

impl Stage {
    fn new(rows: Vec<Row>) -> Stage {
        Stage::with(Played::default(), rows)
    }

    fn with(played: Played, rows: Vec<Row>) -> Stage {
        let mut stage = Stage::opened_for(None, played);
        stage.jobs(rows);
        stage
    }

    /// The window that `job` opened, if one did, before docd told of any.
    fn opened_for(job: Option<u64>, played: Played) -> Stage {
        let home = Scratch::new();
        let socket = home.path("docd");
        played.listen(&socket);
        let places = Places::new("/users/dana");
        let common = Common::new(places, 4_000_000_000);
        let docd = Docd::new(socket);
        let app = App::new("org.dukovo.atlas.test").model_with(move || common).window(move || {
            let window = WorkWindow::new(Shared::of_app(), docd.clone());
            WorkWindow { opened_for: job, ..window }.framed()
        });
        let mut stage = Stage { app: TestApp::new(app), played, _home: home };
        stage.app.settle();
        stage
    }

    fn jobs(&mut self, rows: Vec<Row>) {
        self.hear(JobsNews::All(rows));
    }

    fn hear(&mut self, news: JobsNews) {
        self.app.run(CommonCommand::Jobs(news));
        self.app.settle();
    }

    /// Settles until `done` holds: docd answers from a thread of its own.
    fn until(&mut self, mut done: impl FnMut(&mut Stage) -> bool) {
        let start = Instant::now();
        loop {
            self.app.settle();
            if done(self) {
                return;
            }
            assert!(start.elapsed() < PATIENCE, "it did not come to be");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn says(&mut self, said: &[(u64, Saying)]) {
        self.until(|stage| stage.played.said().len() >= said.len());
        assert_eq!(self.played.said(), said);
    }

    /// The app, at the second window.
    fn other(&mut self) -> &mut TestApp {
        self.app.window(1);
        &mut self.app
    }

    fn click(&mut self, name: &str) {
        self.app.click(Role::Button, name);
        self.app.settle();
    }

    fn press(&mut self, keys: &str) {
        self.app.press(keys);
        self.app.settle();
    }

    /// The title of the window `n`, as a person reads it.
    fn title(&mut self, n: usize) -> String {
        self.app.window(n).title().replace(['\u{2068}', '\u{2069}'], "")
    }

    fn shows(&mut self, words: &str) {
        self.app.find_containing(Role::Label, words);
    }
}

/// A job that copies 14 items from Pictures to a stick.
fn row(id: u64, state: State) -> Row {
    Row {
        doing: Doing {
            id,
            act: Act::Copy,
            count: 14,
            first: "a.jpg".into(),
            from: Some("/users/dana/pictures".into()),
            to: Some("/media/SANDISK".into()),
            client: None,
        },
        back: false,
        administrator: false,
        check: false,
        began: Moment(0, 0),
        state,
        progress: Some(progress(9, 41_000_000)),
        left: 0,
    }
}

fn progress(done: u64, bytes: u64) -> Progress {
    Progress {
        done,
        of: 14,
        bytes,
        bytes_of: 64_000_000,
        now: Some("/users/dana/pictures/IMG_2041.jpg".into()),
        left_s: Some(20),
    }
}

/// The end of a job that did all but `left` of 14.
fn end_of(left: u64) -> End {
    let ended = Ended {
        how: How::Done,
        done: 14 - left,
        of: 14,
        bytes: 1,
        stayed: 0,
        left,
        not_kept: Vec::new(),
        checked: Checked::No,
    };
    End { act: None, ended, left: Vec::new(), made: Vec::new(), went: Vec::new() }
}

fn ended(left: u64) -> State {
    State::Ended(Box::new(end_of(left)))
}

fn held() -> State {
    State::Held { why: Why::ServerGone, path: "/media/nas".into(), by_itself: true }
}

#[test]
fn each_state_of_a_job_has_its_own_words_and_buttons() {
    let limits =
        Limits { too_large: vec![("/a/film.mkv".into(), 5)], too_large_of: 1, ..Limits::default() };
    let cases = [
        (State::Running, "About 20 seconds left", vec!["Pause", "Stop"]),
        (State::Waiting, "Waits for the one above", vec!["Do this first", "Stop"]),
        (State::Paused, "Paused", vec!["Go on", "Stop"]),
        (held(), "does not answer", vec!["Try now", "Stop"]),
        (State::Before(Box::new(limits)), "film.mkv", vec!["Leave it out", "Stop"]),
        (State::CutOff, "cut off", vec!["Go on", "Leave it"]),
        (State::Asking, "administrator", vec!["Stop"]),
    ];
    for (state, words, buttons) in cases {
        let mut stage = Stage::new(vec![row(1, state)]);
        stage.app.find_containing(Role::Label, words);
        for button in buttons {
            stage.app.expect(Role::Button, button);
        }
    }
}

#[test]
fn the_buttons_say_to_the_job_what_they_read() {
    let mut stage = Stage::new(vec![row(7, State::Running)]);
    stage.click("Pause");
    stage.says(&[(7, Saying::Pause)]);
    stage.jobs(vec![row(7, State::Waiting)]);
    stage.click("Do this first");
    stage.says(&[(7, Saying::Pause), (7, Saying::First)]);
    stage.click("Stop");
    stage.says(&[(7, Saying::Pause), (7, Saying::First), (7, Saying::Stop)]);
}

#[test]
fn a_bar_is_never_full_while_the_work_goes_on() {
    let mut whole = row(1, State::Running);
    whole.progress = Some(progress(14, 64_000_000));
    let mut stage = Stage::new(vec![whole]);
    let bar = stage.app.find(Role::ProgressBar, "").value();
    assert_eq!(bar, "0.99");
    assert!(stage.title(0).ends_with(": 99%"), "{}", stage.title(0));
}

#[test]
fn the_title_says_what_the_first_job_does_and_how_far_it_is() {
    let mut stage = Stage::new(vec![row(1, State::Running)]);
    assert_eq!(stage.title(0), "Copying 14 items to SANDISK: 64%");
}

#[test]
fn space_pauses_the_chosen_job_and_the_arrows_go_to_the_next() {
    let mut stage = Stage::new(vec![row(1, State::Running), row(2, State::Paused)]);
    stage.press("Space");
    stage.says(&[(1, Saying::Pause)]);
    stage.press("Down");
    stage.press("Space");
    stage.says(&[(1, Saying::Pause), (2, Saying::Go)]);
}

#[test]
fn delete_asks_before_a_stop_that_throws_work_away() {
    let mut fresh = row(2, State::Waiting);
    fresh.progress = None;
    let mut stage = Stage::new(vec![row(1, State::Running), fresh]);
    stage.press("Delete");
    stage.app.expect(Role::Heading, "Stop this work?");
    assert!(stage.played.said().is_empty());
    stage.click("Keep it");
    stage.press("Delete");
    stage.click("Stop");
    stage.says(&[(1, Saying::Stop)]);
    stage.press("Down");
    stage.press("Delete");
    stage.says(&[(1, Saying::Stop), (2, Saying::Stop)]);
}

#[test]
fn the_window_closes_itself_once_nothing_is_left() {
    let mut stage = Stage::new(vec![row(1, State::Running)]);
    stage.jobs(Vec::new());
    assert_eq!(stage.app.windows(), 0);
}

#[test]
fn a_window_whose_work_ended_before_it_saw_it_run_closes_itself() {
    // The row comes with the end of a job that took little longer than it
    // takes to open the window.
    let mut stage = Stage::opened_for(Some(3), Played::default());
    stage.hear(JobsNews::Row(Box::new(row(3, ended(0)))));
    assert_eq!(stage.app.windows(), 1);
    stage.hear(JobsNews::Off(3));
    assert_eq!(stage.app.windows(), 0);
}

#[test]
fn a_window_that_another_program_opened_too_late_closes_itself() {
    // The desktop opened it for a job that ended while Atlas started.
    let mut stage = Stage::opened_for(Some(3), Played::default());
    stage.jobs(Vec::new());
    assert_eq!(stage.app.windows(), 1);
    stage.hear(JobsNews::Off(3));
    assert_eq!(stage.app.windows(), 0);
}

#[test]
fn a_window_waits_for_the_work_that_opened_it() {
    let mut stage = Stage::opened_for(Some(3), Played::default());
    stage.hear(JobsNews::Row(Box::new(row(2, ended(0)))));
    stage.hear(JobsNews::Off(2));
    assert_eq!(stage.app.windows(), 1);
    stage.hear(JobsNews::Row(Box::new(row(3, State::Running))));
    stage.hear(JobsNews::Off(3));
    assert_eq!(stage.app.windows(), 0);
}

#[test]
fn a_window_that_the_person_used_stays_until_they_close_it() {
    let mut stage = Stage::new(vec![row(1, State::Running)]);
    stage.click("Pause");
    stage.jobs(Vec::new());
    assert_eq!(stage.app.windows(), 1);
    stage.shows("No work is running");
    stage.press("Escape");
    assert_eq!(stage.app.windows(), 0);
}

#[test]
fn a_window_that_the_person_reads_in_with_the_arrows_stays() {
    let mut stage = Stage::new(vec![row(1, State::Running), row(2, State::Waiting)]);
    stage.press("Down");
    assert!(stage.played.said().is_empty());
    stage.jobs(Vec::new());
    assert_eq!(stage.app.windows(), 1);
}

#[test]
fn a_window_that_the_person_asked_for_while_it_was_open_stays() {
    let mut stage = Stage::new(vec![row(1, State::Running)]);
    let _ = WorkWindow::by_hand(Shared::of_app());
    stage.jobs(Vec::new());
    assert_eq!(stage.app.windows(), 1);
}

#[test]
fn a_window_that_found_no_work_stays() {
    let mut stage = Stage::new(Vec::new());
    stage.shows("No work is running");
    stage.shows("Closing this window does not stop the work.");
    assert_eq!(stage.app.windows(), 1);
}

#[test]
fn the_speed_is_measured_as_the_seconds_go_by() {
    let mut stage = Stage::new(vec![row(1, State::Running)]);
    stage.app.click(Role::Button, "More");
    stage.app.settle();
    stage.shows("9 of 14 items, 41 MB of 64 MB");
    stage.shows("Now: IMG_2041.jpg");
    stage.app.advance(Duration::from_secs(1));
    let mut further = row(1, State::Running);
    further.progress = Some(progress(9, 45_000_000));
    stage.jobs(vec![further]);
    stage.app.advance(Duration::from_secs(1));
    stage.app.settle();
    stage.shows("Speed now:");
}

#[test]
fn what_was_left_out_shows_why_and_can_be_tried_again() {
    let left =
        Left { path: "/users/dana/pictures/b.jpg".into(), to: None, entry: None, why: Why::Denied };
    let played = Played { left: vec![left], ..Played::default() };
    let mut done = row(3, ended(1));
    done.left = 1;
    let mut stage = Stage::with(played, vec![done]);
    stage.until(|stage| stage.played.asked.lock().unwrap().contains(&Ask::Left { job: 3 }));
    stage.app.click(Role::Button, "What was left out");
    stage.app.settle();
    stage.app.expect(Role::ListItem, "b.jpg");
    stage.app.expect(Role::Button, "Try again");
    stage.click("Try again as administrator");
    // The old row goes once docd has a job for the second try.
    stage.says(&[(3, Saying::Again { administrator: true }), (3, Saying::Seen)]);
}

/// A name taken: `coming` seconds against `there`.
fn clash(id: u32, name: &str, coming: i64, there: i64) -> Clash {
    let side = |folder: &str, seconds, size| Side {
        path: format!("{folder}/{name}"),
        folder: false,
        size,
        modified: Moment(seconds, 0),
    };
    Clash {
        id,
        from: side("/users/dana/downloads", coming, 49_000),
        to: side("/media/SANDISK", there, 48_000),
        trash: true,
    }
}

fn clashing(clashes: Vec<Clash>) -> Stage {
    let count = clashes.len() as u64;
    let played = Played { clashes, ..Played::default() };
    clashing_at(played, row(4, State::Clashes(count)), None)
}

/// The window on the work and the one on the names of `job`, at `now` if it
/// is said.
fn clashing_at(played: Played, job: Row, now: Option<DateTime>) -> Stage {
    let mut stage = Stage::with(played, Vec::new());
    if let Some(now) = now {
        stage.app.set_now(now);
    }
    stage.jobs(vec![job]);
    stage.click("Answer…");
    stage.until(|stage| stage.app.windows() == 2);
    stage.until(|stage| {
        let asked = stage.played.asked.lock().unwrap();
        asked.contains(&Ask::Clashes { job: 4 })
    });
    stage
}

#[test]
fn names_that_are_taken_are_asked_about_and_answered() {
    let mut stage = clashing(vec![
        clash(1, "budget.ods", 9, 5),
        clash(2, "duke.jpg", 5, 9),
        clash(3, "notes.txt", 5, 9),
    ]);
    assert_eq!(stage.title(1), "Copying 14 items to SANDISK");
    stage.other().find_containing(Role::Heading, "3 files are there already");
    stage.other().click(Role::Button, "Go on");
    let choices = Choices {
        rows: Vec::new(),
        unchosen: vec![(1, Choice::Replace)],
        others: Choice::KeepBoth,
        leave_same: true,
    };
    stage.says(&[(4, Saying::Answer(choices))]);
    stage.until(|stage| stage.app.windows() == 1);
}

#[test]
fn replace_older_ones_and_a_choice_of_ones_own_go_into_the_answer() {
    let mut stage = clashing(vec![clash(1, "a.txt", 9, 5), clash(2, "b.txt", 5, 9)]);
    stage.other().click(Role::Button, "Replace older ones");
    stage.other().click(Role::CheckBox, "Leave out files that are the same");
    stage.other().click(Role::Button, "Go on");
    let choices = Choices {
        rows: Vec::new(),
        unchosen: vec![(2, Choice::LeaveOut)],
        others: Choice::Replace,
        leave_same: false,
    };
    stage.says(&[(4, Saying::Answer(choices))]);
}

/// A job that unpacks an archive, which has done so many `bytes`.
fn unpacks(state: State, bytes: u64) -> Row {
    let mut job = row(4, state);
    job.doing.act = Act::Unpack(Unpack::default());
    job.doing.first = "fonts.zip".into();
    (job.doing.count, job.progress) = (1, Some(progress(0, bytes)));
    job
}

fn locked(wrong: bool) -> Row {
    unpacks(State::Locked { path: "/users/dana/fonts.zip".into(), wrong }, 0)
}

#[test]
fn a_password_is_asked_for_until_the_archive_opens() {
    let mut stage = Stage::new(vec![locked(false)]);
    stage.click("Answer…");
    stage.until(|stage| stage.app.windows() == 2);
    let app = stage.other();
    app.expect(Role::Heading, "fonts.zip is locked");
    app.check_accessibility();
    app.resize(400, 190);
    app.settle();
    app.snapshot("locked");
    assert!(!app.find(Role::Button, "Go on").is_enabled());
    app.type_text("rosebud");
    app.settle();
    app.press("Enter");
    let said = |word: &str| (4, Saying::Password(Password(word.into())));
    stage.says(&[said("rosebud")]);
    // It is tried, and is not the right one: the window says so.
    stage.jobs(vec![unpacks(State::Running, 0)]);
    assert_eq!(stage.app.windows(), 2);
    stage.jobs(vec![locked(true)]);
    let app = stage.other();
    app.snapshot("locked-wrong");
    app.type_text("sled");
    app.settle();
    app.press("Enter");
    stage.says(&[said("rosebud"), said("sled")]);
    stage.jobs(vec![unpacks(State::Running, 0)]);
    assert_eq!(stage.app.windows(), 2);
    stage.jobs(vec![unpacks(State::Running, 100)]);
    assert_eq!(stage.app.windows(), 1);
}

#[test]
fn a_password_can_wait_or_the_work_stops() {
    let mut stage = Stage::new(vec![locked(false)]);
    for (key, windows) in [("Escape", 1), ("", 2)] {
        stage.app.window(0);
        stage.click("Answer…");
        stage.until(|stage| stage.app.windows() == 2);
        stage.other();
        if key.is_empty() {
            stage.click("Stop");
        } else {
            stage.press(key);
        }
        assert_eq!(stage.app.windows(), windows);
    }
    stage.says(&[(4, Saying::Stop)]);
    stage.jobs(Vec::new());
    assert_eq!(stage.app.windows(), 1);
}

#[test]
fn one_taken_name_is_a_small_question_and_escape_leaves_it_out() {
    let mut stage = clashing(vec![clash(1, "notes.txt", 5, 9)]);
    stage.other().find_containing(Role::Heading, "Replace");
    stage.other().find_containing(Role::Label, "It would go to the Trash.");
    stage.other().press("Escape");
    let choices = Choices {
        rows: Vec::new(),
        unchosen: Vec::new(),
        others: Choice::LeaveOut,
        leave_same: false,
    };
    stage.says(&[(4, Saying::Answer(choices))]);
}
