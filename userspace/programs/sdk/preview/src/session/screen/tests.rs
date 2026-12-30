// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::{Arc, Mutex};

use dukui_host::Room;
use dukui_host::game::Game;
use dukui_host::wire::{Heard as Wire, Painted, Receiver, Sender};
use dukui_platform::{Button, Rect};

use super::*;

mod alive;
mod past;

/// What was asked of the programs, in its order, by their numbers.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<(u64, Asked)>>>);

impl Log {
    fn put(&self, number: u64, asked: Asked) {
        self.0.lock().unwrap().push((number, asked));
    }

    /// What was asked since this was last called.
    pub fn take(&self) -> Vec<(u64, Asked)> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// It was started, with no files or with those there are.
    Started {
        test: Option<String>,
        fresh: bool,
    },
    Told(Tell),
    /// It was to end.
    Dropped,
    /// What all of them left was cleared away.
    Cleared,
}

pub struct Fakes {
    pub log: Log,
    /// The next one does not start.
    pub broken: bool,
}

pub struct Fake {
    log: Log,
    number: u64,
}

impl Starts for Fakes {
    type Runs = Fake;

    fn start(&mut self, which: &Which, fresh: bool, number: u64) -> io::Result<Fake> {
        if self.broken {
            return Err(io::Error::other("there is\nno such program"));
        }
        self.log.put(number, Asked::Started { test: which.test.clone(), fresh });
        Ok(Fake { log: self.log.clone(), number })
    }

    fn recording(&self) -> PathBuf {
        "steps".into()
    }
}

impl Drop for Fakes {
    fn drop(&mut self) {
        self.log.put(0, Asked::Cleared);
    }
}

impl Runs for Fake {
    fn tell(&self, tell: Tell) {
        self.log.put(self.number, Asked::Told(tell));
    }

    fn printed(&self) -> Vec<String> {
        vec!["loaded 3 notes".to_owned()]
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.log.put(self.number, Asked::Dropped);
    }
}

/// A screen, and what its programs were asked.
struct Rig {
    screen: Screen<Fakes>,
    log: Log,
    now: Instant,
}

impl Rig {
    fn new() -> Rig {
        let log = Log::default();
        let starts = Fakes { log: log.clone(), broken: false };
        Rig { screen: Screen::new(starts), log, now: Instant::now() }
    }

    /// One with the program 1, which shows the preview `quick`.
    fn showing() -> Rig {
        let mut rig = Rig::new();
        rig.build("quick");
        rig.paints(1, 7);
        rig.asked();
        rig
    }

    /// One whose program 1 wrote down what was done, which 2 does again.
    fn playing() -> Rig {
        let mut rig = Rig::showing();
        rig.build("quick");
        rig.says(1, Say::Saved { steps: 9 });
        rig.asked();
        rig
    }

    /// A build of the preview `test` ended well.
    fn build(&mut self, test: &str) {
        self.screen.show(which(test), false, self.now);
    }

    fn says(&mut self, number: u64, said: Say) {
        assert_eq!(self.screen.hear(number, Heard::Said(said), self.now), None);
    }

    fn ends(&mut self, number: u64, good: bool) -> Ended {
        let ended = Ended { good, how: "exit status: 1".into(), said: vec!["a word".into()] };
        self.screen.hear(number, Heard::Ended(ended.clone()), self.now);
        ended
    }

    /// The program `number` paints a pixel of `color`.
    fn paints(&mut self, number: u64, color: u32) {
        self.screen.hear(number, Heard::Painted(pixel(color)), self.now);
    }

    /// What the programs were asked since this was last called.
    fn asked(&self) -> Vec<(u64, Asked)> {
        self.log.take()
    }

    /// The color that shows.
    fn color(&self) -> u32 {
        self.screen.scene().unwrap().picture.pixels[0]
    }
}

/// The test `test` was started.
pub fn started(test: &str, fresh: bool) -> Asked {
    Asked::Started { test: Some(test.into()), fresh }
}

fn which(test: &str) -> Which {
    let program = Program { path: "a".into(), project: "b".into(), resources: None };
    Which { program, test: Some(test.to_owned()) }
}

pub fn pixel(color: u32) -> Painted {
    painted(1, 1, &[color])
}

/// The message of a whole picture.
pub fn painted(width: u32, height: u32, pixels: &[u32]) -> Painted {
    let mut pipe = Vec::new();
    let changed = vec![Rect { x: 0, y: 0, width, height }];
    let picture = dukui_host::Picture { width, height, pixels, changed };
    Sender::new(&mut pipe).picture(&picture).unwrap();
    let Some(Wire::Painted(painted)) = Receiver::new(&pipe[..]).heard().unwrap() else {
        panic!("no picture");
    };
    painted
}

fn told(number: u64, tell: Tell) -> (u64, Asked) {
    (number, Asked::Told(tell))
}

fn shown(number: u64) -> (u64, Asked) {
    told(number, Tell::Shown(Box::default()))
}

fn press(pressed: bool) -> Input {
    let kind = PointerKind::Button { button: Button::Primary, pressed };
    Input::Pointer { kind, x: 3.0, y: 4.0, modifiers: Modifiers::default() }
}

#[test]
fn the_first_program_is_told_what_is_around_it_and_shows_itself() {
    let mut rig = Rig::new();
    let room = Input::Room(Room { width: 9, height: 8, scale: 1.0 });
    rig.screen.input(room.clone());
    rig.build("quick");
    let start = (1, started("quick", true));
    let all = [start, told(1, Tell::Input(room)), shown(1), told(1, Tell::Painted)];
    assert_eq!(rig.asked(), all);
    assert!(rig.screen.scene().is_none() && rig.screen.step() == Some(Step::Opens));
    rig.paints(1, 7);
    assert_eq!((rig.color(), rig.screen.step(), rig.screen.number()), (7, None, Some(1)));
}

#[test]
fn the_next_build_does_what_was_done_and_shows_once_the_last_program_has_ended() {
    let mut rig = Rig::showing();
    rig.build("quick");
    let start = (2, started("quick", false));
    assert_eq!(rig.asked(), [start, told(1, Tell::Save("steps".into()))]);

    rig.says(1, Say::Saved { steps: 9 });
    assert_eq!(rig.asked(), [told(2, Tell::Play("steps".into())), shown(2)]);

    rig.says(2, Say::Played { kept: 9, steps: 9, stopped: None, differs: None });
    assert_eq!(rig.asked(), [(1, Asked::Dropped)]);
    assert_eq!(rig.screen.step(), Some(Step::Leaves));

    rig.ends(1, true);
    assert_eq!(rig.asked(), [told(2, Tell::TakeOver), told(2, Tell::Painted)]);
    assert_eq!((rig.color(), rig.screen.number()), (7, Some(1)), "the last picture stays");

    rig.paints(2, 8);
    assert_eq!((rig.color(), rig.screen.number()), (8, Some(2)));
    assert_eq!((rig.screen.kept(), rig.screen.trouble()), (None, None));
}

#[test]
fn what_the_person_does_meanwhile_goes_to_the_next_program() {
    let mut rig = Rig::playing();
    for input in [press(true), press(false)] {
        rig.screen.input(input);
    }
    rig.says(2, Say::Played { kept: 9, steps: 9, stopped: None, differs: None });
    rig.ends(1, true);
    rig.asked();
    rig.paints(2, 8);
    let kinds: Vec<PointerKind> = rig
        .asked()
        .into_iter()
        .map(|(number, asked)| match asked {
            Asked::Told(Tell::Input(Input::Pointer { kind, .. })) if number == 2 => kind,
            other => panic!("{other:?}"),
        })
        .collect();
    let button = |pressed| PointerKind::Button { button: Button::Primary, pressed };
    assert_eq!(kinds, [PointerKind::Enter, PointerKind::Move, button(true), button(false)]);
}

#[test]
fn a_game_is_as_slow_in_the_next_build_and_held_if_it_was() {
    let mut rig = Rig::showing();
    let game = Game { plays: false, speed: 25, ..Game::default() };
    rig.says(1, Say::Game(Some(Box::new(game))));
    rig.build("quick");
    rig.says(1, Say::Saved { steps: 9 });
    rig.says(2, Say::Played { kept: 9, steps: 9, stopped: None, differs: None });
    rig.ends(1, true);
    rig.asked();
    rig.paints(2, 8);
    let game = |plays| told(2, Tell::Game(plays));
    assert_eq!(rig.asked()[..2], [game(Plays::Speed(25)), game(Plays::On(false))]);
    // Another preview has a game of its own.
    rig.says(2, Say::Game(Some(Box::default())));
    rig.build("slow");
    rig.ends(2, true);
    rig.paints(3, 9);
    let is_of_a_game = |asked: &(u64, Asked)| matches!(asked.1, Asked::Told(Tell::Game(_)));
    assert!(!rig.asked().iter().any(is_of_a_game));
}

#[test]
fn the_line_says_up_to_which_step_what_was_done_is_kept() {
    let mut rig = Rig::playing();
    let why = "`AddNote` takes one thing more".to_owned();
    rig.says(2, Say::Played { kept: 4, steps: 9, stopped: Some(why.clone()), differs: None });
    rig.ends(1, true);
    assert_eq!(rig.screen.kept(), None, "it is about what does not show yet");
    rig.paints(2, 8);
    assert_eq!(rig.screen.kept(), Some(&Kept::UpTo { step: 4, steps: 9, why: Some(why) }));
}

#[test]
fn a_program_that_ends_as_it_does_what_was_done_begins_as_the_app_does() {
    let mut rig = Rig::playing();
    let ended = rig.ends(2, false);
    let start = (3, started("quick", false));
    assert_eq!(rig.asked(), [(2, Asked::Dropped), start, (1, Asked::Dropped)]);
    rig.ends(1, true);
    assert_eq!(rig.asked(), [shown(3), told(3, Tell::Painted)]);
    rig.paints(3, 8);
    assert_eq!(rig.screen.kept(), Some(&Kept::Nothing(Lost::Ended(ended))));
    // The next build has it all again.
    rig.build("quick");
    rig.says(3, Say::Saved { steps: 1 });
    rig.says(4, Say::Played { kept: 1, steps: 1, stopped: None, differs: None });
    rig.ends(3, true);
    rig.paints(4, 9);
    assert_eq!(rig.screen.kept(), None);
}

#[test]
fn a_program_that_hangs_is_given_up_after_a_while() {
    let mut rig = Rig::showing();
    assert_eq!(rig.screen.wakes_at(), None, "nothing wakes at rest");
    rig.build("quick");
    let late = rig.screen.wakes_at().unwrap();
    rig.screen.time(late - Duration::from_millis(1));
    assert_eq!(rig.screen.step(), Some(Step::Saves));
    rig.screen.time(late);
    assert_eq!(rig.screen.step(), Some(Step::Leaves));
    rig.ends(1, false);
    rig.paints(2, 8);
    assert_eq!(rig.screen.kept(), Some(&Kept::Nothing(Lost::Hangs)));

    rig.build("quick");
    rig.says(2, Say::Saved { steps: 9 });
    rig.asked();
    rig.screen.time(rig.screen.wakes_at().unwrap());
    assert_eq!(rig.asked()[..2], [(3, Asked::Dropped), (4, started("quick", false))]);
    rig.ends(2, true);
    rig.paints(4, 9);
    assert_eq!(rig.screen.kept(), Some(&Kept::Nothing(Lost::Endless)));
}

#[test]
fn a_program_that_shows_nothing_is_said_to_and_shows_what_it_paints_later() {
    let mut rig = Rig::showing();
    rig.build("other");
    let late = rig.screen.wakes_at().unwrap();
    assert_eq!(late, rig.now + OPENS_MOST);
    rig.screen.time(late);
    assert_eq!(rig.screen.trouble(), Some(&Trouble::Silent));
    assert_eq!((rig.color(), rig.screen.wakes_at()), (7, None), "the last picture stays");
    rig.paints(2, 8);
    assert_eq!((rig.color(), rig.screen.trouble()), (8, None));
    // One that ends without a picture says how.
    rig.build("third");
    rig.screen.time(rig.screen.wakes_at().unwrap());
    let ended = rig.ends(3, false);
    assert_eq!(rig.screen.trouble(), Some(&Trouble::Ended(ended)));
}

#[test]
fn a_program_whose_end_is_never_heard_is_not_waited_for_without_end() {
    let mut rig = Rig::playing();
    rig.says(2, Say::Played { kept: 9, steps: 9, stopped: None, differs: None });
    rig.asked();
    let until = rig.screen.wakes_at().unwrap();
    assert_eq!(until, rig.now + LEAVES_MOST);
    rig.screen.time(until);
    assert_eq!(rig.asked(), [told(2, Tell::TakeOver), told(2, Tell::Painted)]);
    rig.paints(2, 8);
    assert_eq!((rig.color(), rig.screen.wakes_at()), (8, None));
}

#[test]
fn what_was_done_is_written_down_once_though_a_second_build_ends_meanwhile() {
    let mut rig = Rig::showing();
    rig.build("quick");
    let until = rig.screen.wakes_at();
    rig.asked();
    rig.now += Duration::from_secs(1);
    rig.build("quick");
    assert_eq!(rig.asked(), [(2, Asked::Dropped), (3, started("quick", false))]);
    assert_eq!(rig.screen.wakes_at(), until, "it has no more time for it");
    rig.says(1, Say::Saved { steps: 9 });
    assert_eq!(rig.asked(), [told(3, Tell::Play("steps".into())), shown(3)]);
}

#[test]
fn what_the_programs_leave_is_cleared_away_after_the_last_of_them() {
    let Rig { screen, log, .. } = Rig::playing();
    drop(screen);
    assert_eq!(log.take(), [(1, Asked::Dropped), (2, Asked::Dropped), (0, Asked::Cleared)]);
}

#[test]
fn what_cannot_be_written_down_is_lost_and_said() {
    let mut rig = Rig::showing();
    rig.build("quick");
    rig.says(1, Say::NotSaved("the disk is full".into()));
    rig.ends(1, true);
    rig.asked();
    rig.paints(2, 8);
    let lost = Lost::NotSaved("the disk is full".into());
    assert_eq!(rig.screen.kept(), Some(&Kept::Nothing(lost)));
}

#[test]
fn a_build_that_ends_while_another_takes_over_takes_its_place() {
    let mut rig = Rig::playing();
    rig.screen.input(press(true));
    rig.build("quick");
    // What was done is written down already.
    let start = (3, started("quick", false));
    let plays = told(3, Tell::Play("steps".into()));
    assert_eq!(rig.asked(), [(2, Asked::Dropped), start, plays, shown(3)]);
    rig.ends(2, false);
    rig.says(3, Say::Played { kept: 9, steps: 9, stopped: None, differs: None });
    // Even once the last program was told to end.
    rig.build("quick");
    rig.says(4, Say::Played { kept: 9, steps: 9, stopped: None, differs: None });
    assert_eq!(rig.screen.step(), Some(Step::Leaves));
    rig.asked();
    rig.ends(1, true);
    assert_eq!(rig.asked(), [told(4, Tell::TakeOver), told(4, Tell::Painted)]);
    rig.paints(4, 8);
    let last = rig.asked().pop().unwrap();
    assert_eq!(last, told(4, Tell::Input(press(true))), "what was pressed is not lost");
}

#[test]
fn another_preview_begins_with_nothing_and_waits_for_nobody() {
    let mut rig = Rig::playing();
    rig.screen.input(press(true));
    rig.build("other");
    let start = (3, started("other", true));
    let dropped = |number| (number, Asked::Dropped);
    let all = [dropped(2), start, dropped(1), shown(3), told(3, Tell::Painted)];
    assert_eq!(rig.asked(), all);
    rig.screen.input(press(false));
    rig.paints(3, 8);
    let kinds = rig.asked().into_iter().filter(|(_, asked)| {
        matches!(asked, Asked::Told(Tell::Input(Input::Pointer { kind, .. }))
            if matches!(kind, PointerKind::Button { .. }))
    });
    assert_eq!(kinds.count(), 0, "it was pressed in the other one");
}

#[test]
fn a_preview_can_begin_anew() {
    let mut rig = Rig::showing();
    rig.screen.show(which("quick"), true, rig.now);
    assert_eq!(rig.asked()[0], (2, started("quick", true)));
    assert_eq!(rig.screen.step(), Some(Step::Opens));
}

#[test]
fn a_program_that_ends_by_itself_leaves_its_picture_and_says_why() {
    let mut rig = Rig::showing();
    let ended = rig.ends(1, false);
    assert_eq!(rig.screen.trouble(), Some(&Trouble::Ended(ended)));
    assert_eq!(rig.color(), 7);
    // The next build has nothing to do again.
    rig.build("quick");
    assert_eq!(rig.screen.step(), Some(Step::Opens));
    assert!(rig.screen.trouble().is_some(), "until it shows");
    rig.paints(2, 8);
    assert_eq!((rig.color(), rig.screen.trouble()), (8, None));

    rig.ends(2, true);
    assert_eq!(rig.screen.trouble(), Some(&Trouble::Closed));
}

#[test]
fn a_change_that_ends_the_app_at_once_keeps_the_last_picture() {
    let mut rig = Rig::showing();
    rig.build("quick");
    let ended = rig.ends(2, true);
    assert_eq!(rig.screen.trouble(), Some(&Trouble::Ended(ended)));
    assert_eq!((rig.color(), rig.screen.step()), (7, None));
    assert_eq!(rig.asked().last(), Some(&(1, Asked::Dropped)), "it is not the code any more");

    rig.screen.starts.broken = true;
    rig.build("quick");
    let why = Trouble::NotStarted("there is no such program".into());
    assert_eq!(rig.screen.trouble(), Some(&why));
}

#[test]
fn what_was_done_outlasts_a_build_that_ends_as_it_opens() {
    let mut rig = Rig::playing();
    rig.says(2, Say::Played { kept: 9, steps: 9, stopped: None, differs: None });
    rig.ends(1, true);
    rig.ends(2, false);
    rig.asked();
    rig.build("quick");
    let plays = |number| told(number, Tell::Play("steps".into()));
    assert_eq!(rig.asked(), [(3, started("quick", false)), plays(3), shown(3)]);
    // This one ends as it does it again, and once more without it.
    rig.ends(3, false);
    rig.ends(4, false);
    rig.asked();
    rig.build("quick");
    assert_eq!(rig.asked(), [(5, started("quick", false)), plays(5), shown(5)]);
    rig.says(5, Say::Played { kept: 9, steps: 9, stopped: None, differs: None });
    rig.paints(5, 8);
    assert_eq!((rig.color(), rig.screen.kept(), rig.screen.trouble()), (8, None, None));
}

#[test]
fn what_an_app_took_with_it_as_it_ended_by_itself_is_said() {
    let mut rig = Rig::showing();
    let ended = rig.ends(1, false);
    rig.build("quick");
    rig.paints(2, 8);
    assert_eq!(rig.screen.kept(), Some(&Kept::Nothing(Lost::Stopped(ended))));

    let mut rig = Rig::showing();
    rig.screen.starts.broken = true;
    rig.build("quick");
    rig.screen.starts.broken = false;
    rig.build("quick");
    rig.ends(1, true);
    rig.paints(3, 8);
    let lost = Lost::NotSaved("there is no such program".into());
    assert_eq!(rig.screen.kept(), Some(&Kept::Nothing(lost)));

    // An app that the person closed was done with.
    let mut rig = Rig::showing();
    rig.ends(1, true);
    rig.build("quick");
    rig.paints(2, 8);
    assert_eq!(rig.screen.kept(), None);
}

#[test]
fn a_recording_the_next_build_does_otherwise_or_not_at_all_is_said() {
    let mut rig = Rig::playing();
    rig.says(2, Say::Played { kept: 9, steps: 9, stopped: None, differs: Some(4) });
    rig.ends(1, true);
    rig.paints(2, 8);
    assert_eq!(rig.screen.kept(), Some(&Kept::Otherwise { after: 4 }));

    let mut rig = Rig::playing();
    let why = "it is of `org.example.other`".to_owned();
    rig.says(2, Say::Played { kept: 0, steps: 0, stopped: Some(why.clone()), differs: None });
    rig.ends(1, true);
    rig.paints(2, 8);
    assert_eq!(rig.screen.kept(), Some(&Kept::Nothing(Lost::Foreign(why))));
}

#[test]
fn the_program_paints_again_once_its_picture_was_shown() {
    let mut rig = Rig::showing();
    rig.screen.presented();
    rig.screen.presented();
    assert_eq!(rig.asked(), [told(1, Tell::Painted)]);
}

#[test]
fn a_change_of_what_it_is_shown_with_reaches_whoever_shows_next() {
    let light = Shown { text: 200, ..Shown::default() };
    let tell = |number| told(number, Tell::Shown(Box::new(light.clone())));
    let mut rig = Rig::showing();
    rig.screen.show_with(light.clone());
    rig.screen.show_with(light.clone());
    assert_eq!(rig.asked(), [tell(1)]);

    let mut rig = Rig::playing();
    rig.screen.show_with(light.clone());
    assert_eq!(rig.asked(), [tell(2)]);

    let mut rig = Rig::showing();
    rig.build("quick");
    rig.asked();
    rig.screen.show_with(light.clone());
    assert_eq!(rig.asked(), []);
    rig.says(1, Say::Saved { steps: 9 });
    assert_eq!(rig.asked()[1], tell(2));
}

#[test]
fn a_question_is_answered_once() {
    let mut rig = Rig::showing();
    let asks = |question| Say::Asks { question, permission: "location".into(), reason: "x".into() };
    rig.says(1, asks(5));
    rig.screen.answer(true, false);
    rig.screen.answer(true, false);
    let answer = Tell::Answer { question: 5, allow: true, once: false };
    assert_eq!(rig.asked(), [told(1, answer)]);
    rig.says(1, asks(6));
    rig.ends(1, false);
    assert_eq!(rig.screen.scene().unwrap().question, None, "nobody hears the answer");
}
