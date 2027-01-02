// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The table of calls with a clock the test sets, on the runtime of a small
//! app and with no window host: how each call begins, waits and ends, and
//! what the service hears of it.

use std::cell::Cell;
use std::num::NonZeroU32;
use std::time::Duration;

use dukui_actions_protocol::{
    Answer, Ask, CALLS_MOST, Call, Client, Digest, End, FromApp, Go, Held, Stricter, Target, ToApp,
    Touched, Watched,
};
use serde_json::{Value, json};

use super::{Calls, Desk, Frames, Front, Showing};
use crate::actions::memos_app::{HELP, MemoCommand, MemoId, Memos, Page, Post, arguments, started};
use crate::ids::InstanceId;
use crate::runtime::Runtime;
use crate::{DesktopAct, Origin, Shared};

const MS: u64 = 1_000_000;
const SECOND: u64 = 1000 * MS;

thread_local! {
    /// The calls' clock.
    static NOW: Cell<u64> = const { Cell::new(0) };
    /// What each look at the clock adds to it.
    static STEP: Cell<u64> = const { Cell::new(0) };
}

fn clock() -> u64 {
    NOW.replace(NOW.get() + STEP.get())
}

/// The app with its open calls.
struct Test {
    calls: Calls,
    runtime: Runtime,
    windows: Vec<Showing>,
    front: Option<Front>,
    away: bool,
    frames: Vec<Frames>,
}

impl Test {
    /// The app with one window, of `boards` lists.
    fn new(boards: usize) -> Test {
        let mut test = Test::of(started(true));
        test.open(boards);
        test
    }

    /// The app on `runtime`, with no window, once the service has said
    /// hello.
    fn of(mut runtime: Runtime) -> Test {
        assert!(runtime.marks_for_hello().is_empty());
        NOW.set(100 * SECOND);
        STEP.set(0);
        Test {
            calls: Calls::default(),
            runtime,
            windows: Vec::new(),
            front: None,
            away: false,
            frames: Vec::new(),
        }
    }

    /// Opens a window of `boards` lists, behind those there are.
    fn open(&mut self, boards: usize) -> InstanceId {
        let root = self.runtime.open_root(Page::new(boards));
        self.runtime.run_until_idle();
        let number = u32::try_from(self.windows.len() + 1).unwrap();
        let view = self.runtime.take_window_view(root);
        self.windows.push(Showing { number, surface: 10 * number, root, view, focus: Vec::new() });
        root
    }

    fn hear(&mut self, message: ToApp) {
        self.calls.hear(&mut self.runtime, message);
    }

    /// The client calls `action` with `with`, as call `call`.
    fn call(&mut self, call: u64, action: &str, with: Value) -> Vec<FromApp> {
        self.hear(ToApp::Call(called(call, action, with)));
        self.turn()
    }

    /// As [`Test::call`], but the person is asked first.
    fn ask(&mut self, call: u64, action: &str, with: Value) -> Vec<FromApp> {
        self.hear(ToApp::Call(Call { go: Go::Ask, ..called(call, action, with) }));
        self.turn()
    }

    /// The app host's turn. Returns what the service hears of it.
    fn turn(&mut self) -> Vec<FromApp> {
        let desk = Desk {
            clock,
            windows: &self.windows,
            front: self.front,
            away: self.away,
            words: &|text| format!("[{}]", text.in_english()),
        };
        let calls = &mut self.calls;
        let mut ran = self.runtime.run_batch_with(|runtime, ran| calls.turn(runtime, &desk, ran));
        while self.runtime.has_input() {
            ran |= self.runtime.run_batch();
        }
        if ran {
            self.calls.ran_something();
        }
        self.calls.look(&mut self.runtime, NOW.get(), &self.frames);
        self.calls.take_says()
    }

    /// Turns until the service hears something, as tasks go on.
    fn turn_until_said(&mut self) -> Vec<FromApp> {
        for _ in 0..2000 {
            let says = self.turn();
            if !says.is_empty() {
                return says;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the service hears nothing");
    }

    fn pass(&mut self, time: u64) -> Vec<FromApp> {
        NOW.set(NOW.get() + time);
        self.turn()
    }

    /// The one card the service is asked for, beside the marks it is told.
    fn card(&mut self) -> Ask {
        let mut asks = self.runtime.take_for_service().into_iter().filter_map(|said| match said {
            FromApp::Ask(ask) => Some(ask),
            _ => None,
        });
        let ask = asks.next().expect("a card is asked for");
        assert!(asks.next().is_none());
        ask
    }

    /// The app itself runs `command`.
    fn run(&mut self, command: MemoCommand) {
        self.runtime.send(Memos::address(), Box::new(command), Origin::App);
    }

    /// How many undo steps there are in the window whose root is `root`, or
    /// in the app's own history.
    fn steps(&self, root: Option<InstanceId>) -> usize {
        self.runtime.steps(root, false).len()
    }

    /// How often each list of the first window was sorted.
    fn sorted(&mut self) -> Vec<u32> {
        let sorted = |page: &dyn std::any::Any| -> Vec<u32> {
            page.downcast_ref::<Page>().unwrap().boards.iter().map(|board| board.sorted).collect()
        };
        self.runtime.with_component(self.windows[0].root, sorted).unwrap()
    }

    /// The first window is in front, and the person did something in it.
    fn use_window(&mut self) {
        self.front = Some(Front { root: self.windows[0].root, person: Some(NOW.get()) });
    }
}

fn client() -> Client {
    Client { number: 1, name: "Terminal's client".to_owned(), app: None, key: "7f".into() }
}

fn called(call: u64, action: &str, with: Value) -> Call {
    Call {
        call,
        client: client(),
        action: action.to_owned(),
        arguments: arguments(with),
        window: None,
        target: None,
        go: Go::Run,
    }
}

fn rename(memo: u32, title: &str) -> Value {
    json!({ "memo": memo, "title": title })
}

fn ended(call: u64, end: End) -> FromApp {
    FromApp::Ended { call, end, touched: Vec::new() }
}

fn done() -> End {
    End::Done { undo: None }
}

fn refused(why: &str) -> End {
    End::Refused { why: why.to_owned() }
}

/// What `says` tells of the end of a call.
fn end_in(says: &[FromApp]) -> &End {
    let [FromApp::Ended { end, .. }] = says else { panic!("{says:?} is not one end") };
    end
}

/// The words the service is given for a card.
fn words_in(says: &[FromApp]) -> Digest {
    let [FromApp::Ready { shown, .. }] = says else { panic!("{says:?} are no words") };
    shown.digest()
}

fn named(memo: u32, before: Option<&str>, after: Option<&str>, changed: bool) -> Touched {
    let name = |name: &str| name.to_owned();
    Touched {
        kind: "memo-id".to_owned(),
        id: memo.to_string(),
        before: before.map(name),
        after: after.map(name),
        changed,
    }
}

#[test]
fn a_command_of_a_model_s_runs_and_leaves_its_undo_step_in_the_window_used_last() {
    let mut test = Test::new(0);
    let behind = test.open(0);
    let says = test.call(1, "memo.rename", rename(1, "Trip"));

    assert_eq!(Memos::title(1).as_deref(), Some("Trip"));
    let undo = Some("Rename".to_owned());
    let touched = vec![named(1, Some("Plans"), Some("Trip"), true)];
    assert_eq!(says, [FromApp::Ended { call: 1, end: End::Done { undo }, touched }]);
    let front = test.windows[0].root;
    assert_eq!(test.steps(Some(front)), 1);
    assert_eq!(test.steps(Some(behind)), 0);
}

#[test]
fn a_model_s_step_goes_to_the_window_the_call_names() {
    let mut test = Test::new(0);
    let behind = test.open(0);
    let named = Call { window: Some(2), ..called(1, "memo.rename", rename(1, "Trip")) };
    test.hear(ToApp::Call(named));
    test.turn();
    assert_eq!(test.steps(Some(behind)), 1);
    assert_eq!(test.steps(Some(test.windows[0].root)), 0);
}

#[test]
fn a_model_s_step_waits_in_the_app_s_history_while_no_window_is_open() {
    let mut quiet = Test::of(started(true));
    let says = quiet.call(1, "memo.rename", rename(1, "Trip"));
    assert!(matches!(end_in(&says), End::Done { undo: Some(_) }));
    assert_eq!(quiet.steps(None), 1);
}

#[test]
fn a_component_s_command_goes_to_the_first_window_that_takes_it_or_to_the_named_one() {
    let mut test = Test::new(0);
    test.open(0);
    let says = test.call(1, "page.zoom", json!({}));
    assert_eq!(says, [FromApp::Target { call: 1, surface: 10 }, ended(1, done())]);

    test.hear(ToApp::Call(Call { window: Some(2), ..called(2, "page.zoom", json!({})) }));
    assert_eq!(test.turn(), [FromApp::Target { call: 2, surface: 20 }, ended(2, done())]);

    test.hear(ToApp::Call(Call { window: Some(7), ..called(3, "page.zoom", json!({})) }));
    assert_eq!(test.turn(), [ended(3, End::NoTarget)]);
    assert_eq!(test.call(4, "page.unknown", json!({})), [ended(4, End::NoTarget)]);
}

#[test]
fn several_parts_that_take_a_command_are_named_and_one_of_them_can_be_called() {
    let mut test = Test::new(2);
    let says = test.call(1, "board.sort", json!({}));
    let End::Ambiguous { targets } = end_in(&says) else { panic!("{says:?}") };
    let roles: Vec<&str> = targets.iter().map(|target| target.role.as_str()).collect();
    assert_eq!(roles, ["list 1", "list 2"]);
    assert!(targets.iter().all(|target| target.window == 1));

    let Target { number, .. } = targets[1];
    let to_second = Call { target: Some(number), ..called(2, "board.sort", json!({})) };
    test.hear(ToApp::Call(to_second.clone()));
    assert_eq!(test.turn(), [FromApp::Target { call: 2, surface: 10 }, ended(2, done())]);
    assert_eq!(test.sorted(), [0, 1]);

    test.hear(ToApp::Call(Call { call: 3, target: Some(number + 1000), ..to_second }));
    assert_eq!(test.turn(), [ended(3, End::NoTarget)]);
}

#[test]
fn the_nearest_part_on_the_focus_path_takes_a_command_several_could() {
    let mut test = Test::new(2);
    // Past the zoom's text, into what the second list's part shows.
    test.windows[0].focus = vec![1, 1, 0];
    let says = test.call(1, "board.sort", json!({}));
    assert_eq!(says, [FromApp::Target { call: 1, surface: 10 }, ended(1, done())]);
    assert_eq!(test.sorted(), [0, 1]);
}

#[test]
fn a_call_waits_ten_seconds_for_its_target_to_load() {
    let mut test = Test::of(started(false));
    assert_eq!(test.call(1, "memo.rename", rename(1, "Trip")), []);
    assert_eq!(test.calls.due(), Some(NOW.get() + 10 * SECOND));
    assert_eq!(test.pass(9 * SECOND), []);
    test.run(MemoCommand::Load);
    assert!(matches!(end_in(&test.turn()), End::Done { .. }), "asked again once something ran");
}

#[test]
fn a_call_whose_target_does_not_load_in_ten_seconds_ends_so() {
    let mut test = Test::of(started(false));
    assert_eq!(test.call(1, "memo.titles", json!({})), []);
    assert_eq!(test.pass(10 * SECOND), [ended(1, End::Loading)]);
}

#[test]
fn a_call_waits_ten_seconds_for_an_app_that_takes_none_now() {
    let mut test = Test::new(0);
    test.away = true;
    assert_eq!(test.call(1, "memo.rename", rename(1, "Trip")), []);
    assert_eq!(test.call(2, "memo.titles", json!({})), []);
    assert_eq!(test.pass(9 * SECOND), []);
    assert_eq!(test.pass(SECOND), [ended(1, End::NotNow), ended(2, End::NotNow)]);

    assert_eq!(test.call(3, "memo.rename", rename(1, "Trip")), []);
    test.away = false;
    assert!(matches!(end_in(&test.turn()), End::Done { .. }));
}

#[test]
fn a_command_that_cannot_run_is_refused_with_its_reason_and_nobody_is_asked() {
    let mut test = Test::new(0);
    let gone = refused("That memo is gone.");
    assert_eq!(test.ask(1, "memo.rename", rename(8, "Trip")), [ended(1, gone)]);
    let says = test.call(2, "memo.size", json!({ "points": 101 }));
    let outside = refused("The value is outside the range this accepts.");
    assert_eq!(says, [ended(2, outside)]);
    let says = test.call(3, "memo.locked", json!({}));
    let closed = refused("This command is not open to scripts or clients.");
    assert_eq!(says, [ended(3, closed)]);
    let says = test.call(4, "memo.rename", json!({ "memo": 1 }));
    assert_eq!(says, [ended(4, refused("missing field `title`"))]);
    // An internal command is none a client could know of.
    assert_eq!(test.call(5, "memo.imported", json!({})), [ended(5, End::NoTarget)]);
}

#[test]
fn what_someone_else_set_comes_with_the_words_for_its_card() {
    let mut test = Test::new(0);
    let says = test.call(1, "memo.policy", json!({}));
    let End::Managed { why, managed, shown } = end_in(&says) else { panic!("{says:?}") };
    assert_eq!(why, "Someone else set this.");
    assert_eq!(managed, "[Someone else set this.]", "the card is in the person's language");
    assert_eq!(shown.says.len(), 1);
}

#[test]
fn a_query_that_asks_is_answered_at_the_yes_to_the_words_it_gave() {
    let mut test = Test::new(1);
    let says = test.ask(1, "memo.titles", json!({}));
    let to = words_in(&says);
    assert!(!says.iter().any(|said| matches!(said, FromApp::Ended { .. })), "{says:?}");
    test.hear(ToApp::Run { call: 1, said_yes_to: to, may_act: None });
    let says = test.turn();
    let value = json!(["Plans", "Bread"]);
    assert_eq!(says, [ended(1, End::Value { value })]);
}

#[test]
fn a_yes_to_other_words_than_a_query_s_asks_again() {
    let mut test = Test::new(1);
    let words = words_in(&test.ask(1, "memo.titles", json!({})));
    test.hear(ToApp::Run { call: 1, said_yes_to: Digest::of_link("other words"), may_act: None });
    assert_eq!(words_in(&test.turn()), words);
}

#[test]
fn a_call_that_asks_runs_at_the_yes_to_the_words_it_gave() {
    let mut test = Test::new(0);
    let words = words_in(&test.ask(1, "memo.rename", rename(1, "Trip")));
    assert_eq!(test.turn(), [], "it waits for the person");
    assert_eq!(Memos::title(1).as_deref(), Some("Plans"));

    test.hear(ToApp::Run { call: 1, said_yes_to: words, may_act: None });
    assert!(matches!(end_in(&test.turn()), End::Done { .. }));
    assert_eq!(Memos::title(1).as_deref(), Some("Trip"));
}

#[test]
fn a_yes_to_words_that_changed_since_asks_again_with_the_new_ones() {
    let mut test = Test::new(0);
    let words = words_in(&test.ask(1, "memo.rename", rename(1, "Trip")));

    test.run(MemoCommand::Rename { memo: MemoId(1), title: "Journal".to_owned() });
    test.hear(ToApp::Run { call: 1, said_yes_to: words.clone(), may_act: None });
    let changed = words_in(&test.turn());
    assert_ne!(changed, words);
    assert_eq!(Memos::title(1).as_deref(), Some("Journal"), "nothing ran");
    // The yes that was given goes for nothing else.
    test.hear(ToApp::Run { call: 1, said_yes_to: words, may_act: None });
    assert_eq!(words_in(&test.turn()), changed);

    test.hear(ToApp::Run { call: 1, said_yes_to: changed, may_act: None });
    assert!(matches!(end_in(&test.turn()), End::Done { .. }));
}

#[test]
fn a_command_whose_values_are_stricter_than_its_marks_waits_for_a_yes_to_them() {
    let mut test = Test::new(0);
    // The service let it go, as its marks say.
    let says = test.call(1, "memo.rename", rename(1, "Diary"));
    let [FromApp::Ready { shown, .. }] = &*says else { panic!("{says:?}") };
    assert_eq!(shown.stricter, Some(Stricter::AlwaysAsked), "the strictest that was said");
    assert_eq!(Memos::title(1).as_deref(), Some("Plans"), "nothing ran");
    // No other words' yes goes for it, though the marks ask for none.
    test.hear(ToApp::Run { call: 1, said_yes_to: Digest::of_link("other words"), may_act: None });
    assert_eq!(words_in(&test.turn()), shown.digest());

    test.hear(ToApp::Run { call: 1, said_yes_to: shown.digest(), may_act: None });
    assert!(matches!(end_in(&test.turn()), End::Done { .. }));
    assert_eq!(Memos::title(1).as_deref(), Some("Diary"));
    let says = test.call(2, "memo.rename", rename(1, "Plans"));
    assert!(matches!(end_in(&says), End::Done { .. }), "another title is as its marks say");
}

#[test]
fn what_the_desktop_does_runs_with_the_serial_for_those_very_acts() {
    let mut test = Test::new(0);
    // The service let it go, and hears of the acts before anything runs.
    let says = test.call(1, "memo.rename", rename(1, "Front"));
    let [FromApp::Ready { shown, .. }] = &*says else { panic!("{says:?}") };
    assert_eq!((&shown.acts[..], shown.stricter), (&[DesktopAct::Show { window: 1 }][..], None));
    assert_eq!(Memos::title(1).as_deref(), Some("Plans"), "nothing ran");
    // Another window is other words.
    let says = test.call(2, "memo.rename", rename(2, "Front"));
    assert_ne!(words_in(&says), shown.digest());

    let may_act = NonZeroU32::new(41);
    test.hear(ToApp::Run { call: 1, said_yes_to: shown.digest(), may_act });
    assert!(matches!(end_in(&test.turn()), End::Done { .. }));
    assert_eq!(Memos::title(1).as_deref(), Some("Front 41"));
    // The next call has none of it.
    let says = test.call(3, "memo.rename", rename(1, "Plans"));
    assert!(matches!(end_in(&says), End::Done { .. }));
    assert_eq!(Memos::title(1).as_deref(), Some("Plans"));
}

#[test]
fn a_query_whose_arguments_are_stricter_than_its_marks_waits_for_a_yes_to_them() {
    let mut test = Test::new(0);
    let says = test.call(1, "memo.titles", json!({ "from": 1 }));
    let [FromApp::Ready { shown, .. }] = &*says else { panic!("{says:?}") };
    assert_eq!(shown.stricter, Some(Stricter::Reads));
    test.hear(ToApp::Run { call: 1, said_yes_to: shown.digest(), may_act: None });
    let value = json!(["Plans", "Bread"]);
    assert_eq!(test.turn(), [ended(1, End::Value { value })]);
    let says = test.call(2, "memo.titles", json!({ "from": 2 }));
    assert_eq!(says, [ended(2, End::Value { value: json!(["Bread"]) })]);
}

#[test]
fn a_command_that_cannot_run_any_more_at_the_yes_is_refused() {
    let mut test = Test::new(0);
    let words = words_in(&test.ask(1, "memo.rename", rename(1, "Trip")));
    test.run(MemoCommand::Remove { memo: MemoId(1) });
    test.hear(ToApp::Run { call: 1, said_yes_to: words, may_act: None });
    assert_eq!(test.turn(), [ended(1, refused("That memo is gone."))]);
}

#[test]
fn a_call_that_changes_what_the_person_uses_waits_until_they_rest() {
    let mut test = Test::new(0);
    test.use_window();
    assert_eq!(test.call(1, "page.zoom", json!({})), [FromApp::Target { call: 1, surface: 10 }]);
    assert_eq!(test.calls.due(), Some(NOW.get() + 2 * SECOND));
    // A query changes nothing.
    assert!(matches!(end_in(&test.call(2, "memo.titles", json!({}))), End::Value { .. }));
    assert_eq!(test.pass(SECOND), []);
    test.use_window();
    assert_eq!(test.pass(SECOND), []);
    assert_eq!(test.pass(SECOND), [ended(1, done())]);
}

#[test]
fn a_call_waits_for_the_person_for_ten_seconds_at_most() {
    let mut test = Test::new(0);
    test.use_window();
    test.call(1, "page.zoom", json!({}));
    for _ in 0..9 {
        test.use_window();
        assert_eq!(test.pass(SECOND), []);
    }
    test.use_window();
    assert_eq!(test.pass(SECOND), [ended(1, done())]);
}

#[test]
fn the_person_s_use_of_a_window_holds_no_call_for_another() {
    let mut test = Test::new(0);
    test.open(0);
    test.use_window();
    test.hear(ToApp::Call(Call { window: Some(2), ..called(1, "page.zoom", json!({})) }));
    assert_eq!(test.turn(), [FromApp::Target { call: 1, surface: 20 }, ended(1, done())]);
}

#[test]
fn the_calls_have_two_milliseconds_of_a_batch_and_go_on_in_order() {
    let mut test = Test::new(0);
    for call in 1..=6 {
        test.hear(ToApp::Call(called(call, "memo.titles", json!({}))));
    }
    // A look at the clock for the slice and one for the call itself.
    STEP.set(MS / 2);
    let mut batches = Vec::new();
    while test.calls.due() == Some(0) {
        let of = |says: Vec<FromApp>| -> Vec<u64> {
            let call = |said| match said {
                FromApp::Ended { call, .. } => call,
                other => panic!("{other:?}"),
            };
            says.into_iter().map(call).collect()
        };
        batches.push(of(test.turn()));
    }
    assert_eq!(batches.concat(), [1, 2, 3, 4, 5, 6]);
    assert!(batches.len() > 1 && batches.iter().all(|batch| !batch.is_empty()), "{batches:?}");
}

#[test]
fn waiting_calls_do_not_keep_the_app_awake_once_each_was_looked_at() {
    let mut test = Test::of(started(false));
    for call in 1..=20 {
        test.hear(ToApp::Call(called(call, "memo.titles", json!({}))));
    }
    STEP.set(MS / 2);
    let turns = (0..100).take_while(|_| {
        assert_eq!(test.turn(), []);
        test.calls.due() == Some(0)
    });
    assert!(turns.count() < 20);
    assert!(test.calls.due().is_some_and(|due| due > NOW.get()));
}

#[test]
fn a_call_is_answered_once_the_frame_that_shows_it_is_drawn() {
    let mut test = Test::new(0);
    let root = test.windows[0].root;
    let frames = |awaited, drawn| vec![Frames { root, awaited, drawn }];
    test.frames = frames(Some(5), 4);
    assert_eq!(test.call(1, "memo.rename", rename(1, "Trip")), []);
    assert!(test.calls.follow_frames());
    test.frames = frames(Some(6), 4);
    assert_eq!(test.turn(), []);
    test.frames = frames(Some(6), 5);
    assert!(matches!(end_in(&test.turn()), End::Done { .. }));

    // A frame that does not come holds nobody, and a refusal shows none.
    test.frames = frames(Some(7), 5);
    assert_eq!(test.call(2, "memo.rename", rename(1, "Trip")), []);
    assert_eq!(test.pass(249 * MS), []);
    assert_eq!(test.pass(MS).len(), 1);
    assert_eq!(test.call(3, "memo.mail", json!({})).len(), 1);
    // Nor does a window that closed.
    assert_eq!(test.call(4, "memo.rename", rename(1, "Trip")), []);
    test.frames.clear();
    assert_eq!(test.turn().len(), 1);
    assert!(!test.calls.follow_frames());
}

#[test]
fn a_command_that_fails_and_one_that_it_forwards_and_is_refused_end_so() {
    let mut test = Test::new(0);
    let failed = End::Failed { why: "The disk is full.".to_owned() };
    assert_eq!(test.call(1, "memo.break", json!({})), [ended(1, failed)]);
    let says = test.call(2, "memo.mail", json!({}));
    assert_eq!(says, [ended(2, refused("There is no network."))]);
}

#[test]
fn a_call_waits_while_a_card_holds_something_it_set_going() {
    let mut test = Test::new(0);
    assert_eq!(test.call(1, "memo.file", json!({ "memo": 1 })), []);
    assert_eq!(test.pass(SECOND), []);
    let Ask { ask, held, .. } = test.card();
    let Held::Command { shown, .. } = held else { panic!("{held:?}") };
    test.hear(ToApp::Answered { ask, answer: Answer::Yes { to: shown.digest() } });
    assert!(matches!(end_in(&test.turn()), End::Done { .. }));
    assert_eq!(Shared::<Post>::of_app().get().ran, 1);
}

#[test]
fn a_no_to_something_a_call_set_going_ends_the_call_with_the_reason() {
    let mut test = Test::new(0);
    let no = |test: &mut Test, why: &str| {
        let Ask { ask, held, .. } = test.card();
        test.hear(ToApp::Answered { ask, answer: Answer::No { why: why.to_owned() } });
        assert_eq!(end_in(&test.turn()), &refused(why), "the service knows why");
        held
    };
    test.call(1, "memo.file", json!({ "memo": 1 }));
    no(&mut test, "Too many cards are waiting.");
    assert_eq!(Shared::<Post>::of_app().get().ran, 0);
    test.call(2, "memo.help", json!({}));
    let held = no(&mut test, "The person declined.");
    assert!(matches!(held, Held::Link { address, .. } if address == HELP));
}

#[test]
fn what_a_call_set_going_that_no_card_says_whole_is_refused_with_nobody_asked() {
    let mut test = Test::new(0);
    let title = "a\n".repeat(consent::PARTS_MOST + 1);
    test.call(1, "memo.new", json!({ "title": title }));
    test.call(2, "memo.file", json!({ "memo": 1 }));
    let asked = test.runtime.take_for_service();
    assert!(!asked.iter().any(|said| matches!(said, FromApp::Ask(_))), "{asked:?}");
    let why = "A card has no room for all that this would do. Ask for less at once.";
    assert_eq!(end_in(&test.turn()), &refused(why));
    assert_eq!(Shared::<Post>::of_app().get().ran, 0);
}

#[test]
fn a_command_that_returns_ends_with_its_reply_also_when_a_task_brings_it() {
    let mut test = Test::new(0);
    let says = test.call(1, "memo.new", json!({ "title": "Songs" }));
    let made = vec![named(3, None, Some("Songs"), true)];
    let value = json!(3);
    assert_eq!(says, [FromApp::Ended { call: 1, end: End::Value { value }, touched: made }]);

    assert_eq!(test.call(2, "memo.fetch", json!({})), []);
    Memos::open_gate();
    let value = json!(7);
    assert_eq!(test.turn_until_said(), [ended(2, End::Value { value })]);
}

#[test]
fn a_command_that_replies_later_may_be_run_with_nobody_to_hear_it() {
    let mut test = Test::new(0);
    test.run(MemoCommand::Fetch);
    test.turn();
    Memos::open_gate();
    test.runtime.settle();
    assert_eq!(test.runtime.tasks_left(), 0);
}

#[test]
fn a_long_command_tells_its_progress_and_ends_with_its_tasks() {
    let mut test = Test::new(0);
    let progress = |part, text: &str| {
        vec![FromApp::Progress { call: 1, part: Some(part), text: text.to_owned() }]
    };
    assert_eq!(test.call(1, "memo.import", json!({})), progress(0.25, "Opening"));
    Memos::open_gate();
    // The next report comes no sooner than a tenth of a second after.
    let soon = std::time::Instant::now() + Duration::from_secs(10);
    while test.calls.due().is_none() {
        assert_eq!(test.turn(), []);
        assert!(std::time::Instant::now() < soon, "no report came");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(test.calls.due(), Some(NOW.get() + 100 * MS));
    assert_eq!(test.pass(100 * MS), progress(0.5, "Reading"));

    Memos::open_gate();
    let made = vec![named(9, None, Some("Imported"), true)];
    let says = test.turn_until_said();
    assert_eq!(says, [FromApp::Ended { call: 1, end: done(), touched: made }]);
}

#[test]
fn a_long_command_whose_task_the_app_stops_ends_with_the_reason() {
    let mut test = Test::new(0);
    test.call(1, "memo.import", json!({}));
    test.run(MemoCommand::Stop);
    let why = Some("The disk is gone.".to_owned());
    assert_eq!(test.turn(), [ended(1, End::Stopped { why })]);
}

#[test]
fn a_canceled_call_does_not_run_and_what_runs_of_it_stops() {
    let mut test = Test::new(0);
    let words = words_in(&test.ask(1, "memo.rename", rename(1, "Trip")));
    test.hear(ToApp::Cancel { call: 1 });
    test.hear(ToApp::Run { call: 1, said_yes_to: words, may_act: None });
    let stopped = |call| ended(call, End::Stopped { why: None });
    assert_eq!(test.turn(), [stopped(1)]);
    assert_eq!(Memos::title(1).as_deref(), Some("Plans"));

    test.call(2, "memo.import", json!({}));
    test.hear(ToApp::Cancel { call: 2 });
    assert_eq!(test.turn(), [stopped(2)]);
    Memos::open_gate();
    Memos::open_gate();
    test.runtime.settle();
    assert_eq!(Memos::title(9), None, "the result of its task never comes");
    // One that nobody made is passed over.
    test.hear(ToApp::Cancel { call: 40 });
    assert_eq!(test.turn(), []);
}

#[test]
fn a_canceled_call_says_what_it_had_named() {
    let mut test = Test::new(0);
    test.call(1, "memo.file", json!({ "memo": 1 }));
    test.hear(ToApp::Cancel { call: 1 });
    let touched = vec![named(1, Some("Plans"), Some("Plans (filed)"), true)];
    let end = End::Stopped { why: None };
    assert_eq!(test.turn(), [FromApp::Ended { call: 1, end, touched }]);
}

#[test]
fn the_calls_of_a_connection_that_ends_stop_and_nobody_hears_of_them() {
    let mut test = Test::new(0);
    test.call(1, "memo.import", json!({}));
    test.ask(2, "memo.rename", rename(1, "Trip"));
    test.call(3, "memo.titles-later", json!({}));
    test.calls.gone(&mut test.runtime);
    assert_eq!(test.turn(), []);
    assert_eq!(test.runtime.tasks_left(), 0);
    assert_eq!(test.calls.due(), None);
}

#[test]
fn a_query_ends_with_its_value_and_one_that_fails_with_why() {
    let mut test = Test::new(0);
    let value = json!(["Plans", "Bread"]);
    assert_eq!(test.call(1, "memo.titles", json!({})), [ended(1, End::Value { value })]);
    let value = json!(["Bread"]);
    let says = test.call(2, "memo.titles", json!({ "from": 2 }));
    assert_eq!(says, [ended(2, End::Value { value })]);
    let failed = End::Failed { why: "The memos are locked.".to_owned() };
    assert_eq!(test.call(3, "memo.titles-failed", json!({})), [ended(3, failed)]);
    let says = test.call(4, "memo.titles", json!({ "from": "x" }));
    let End::Refused { why } = end_in(&says) else { panic!("{says:?}") };
    assert!(why.contains("`from`"), "{why}");
    assert_eq!(test.call(5, "memo.titles-unknown", json!({})), [ended(5, End::NoTarget)]);
}

#[test]
fn a_query_that_answers_later_has_ten_seconds() {
    let mut test = Test::new(0);
    assert_eq!(test.call(1, "memo.titles-later", json!({ "from": 2 })), []);
    Memos::open_gate();
    let value = json!(["Bread"]);
    assert_eq!(test.turn_until_said(), [ended(1, End::Value { value })]);
    assert_eq!(test.call(4, "memo.titles-read", json!({})), []);
    let value = json!(["Plans", "Bread"]);
    assert_eq!(test.turn_until_said(), [ended(4, End::Value { value })]);

    assert_eq!(test.call(2, "memo.titles-later", json!({})), []);
    assert_eq!(test.calls.due(), Some(NOW.get() + 10 * SECOND));
    assert_eq!(test.pass(10 * SECOND - 1), []);
    assert_eq!(test.pass(1), [ended(2, End::TookTooLong)]);
    assert_eq!(test.runtime.tasks_left(), 0, "its task ends with it");
}

#[test]
fn a_full_table_takes_no_more_calls_and_a_number_that_is_open_no_other() {
    let mut test = Test::of(started(false));
    let most = u64::try_from(CALLS_MOST).unwrap();
    for call in 1..=most {
        test.hear(ToApp::Call(called(call, "memo.titles", json!({}))));
    }
    test.hear(ToApp::Call(called(1, "memo.titles", json!({}))));
    test.hear(ToApp::Call(called(most + 1, "memo.titles", json!({}))));
    assert_eq!(test.turn(), [ended(most + 1, End::NotNow)]);
    test.run(MemoCommand::Load);
    assert_eq!(test.turn().len(), CALLS_MOST);
}

#[test]
fn a_removed_item_has_no_name_after_and_one_only_named_is_not_changed() {
    let mut test = Test::new(0);
    let says = test.call(1, "memo.remove-next", json!({ "after": 1 }));
    let only_named = named(1, Some("Plans"), Some("Plans"), false);
    let next = named(2, None, None, true);
    assert_eq!(says, [FromApp::Ended { call: 1, end: done(), touched: vec![only_named, next] }]);

    let says = test.call(2, "memo.remove", json!({ "memo": 1 }));
    let gone = vec![named(1, Some("Plans"), None, true)];
    assert_eq!(says, [FromApp::Ended { call: 2, end: done(), touched: gone }]);
}

fn watched(number: u32, query: &str) -> Watched {
    Watched { number, query: query.to_owned(), arguments: arguments(json!({})) }
}

fn changed(queries: &[u32]) -> Vec<FromApp> {
    vec![FromApp::Changed { queries: queries.to_vec() }]
}

#[test]
fn a_watched_query_tells_a_change_once_until_it_is_asked_again() {
    let mut test = Test::new(0);
    test.hear(ToApp::Watch { queries: vec![watched(4, "memo.titles")] });
    assert_eq!(test.turn(), []);
    assert_eq!(test.calls.due(), None);

    let retitle = |title: &str| MemoCommand::Rename { memo: MemoId(1), title: title.to_owned() };
    test.run(retitle("Trip"));
    assert_eq!(test.turn(), changed(&[4]));
    test.run(retitle("Journey"));
    assert_eq!(test.turn(), [], "its client knows");

    // What changed before the answer is in it.
    test.run(retitle("Voyage"));
    let says = test.call(1, "memo.titles", json!({}));
    assert!(matches!(end_in(&says), End::Value { .. }));
    test.run(retitle("Tour"));
    assert_eq!(test.turn(), changed(&[4]));

    test.hear(ToApp::Watch { queries: Vec::new() });
    test.call(2, "memo.titles", json!({}));
    test.run(retitle("Way"));
    assert_eq!(test.turn(), []);
}

#[test]
fn a_change_that_the_answer_does_not_show_is_not_told() {
    let mut test = Test::new(0);
    test.hear(ToApp::Watch { queries: vec![watched(4, "memo.titles")] });
    let says = test.call(1, "memo.titles", json!({}));
    assert!(matches!(end_in(&says), End::Value { .. }));
    let retitle = |title: &str| MemoCommand::Rename { memo: MemoId(1), title: title.to_owned() };
    for _ in 0..2 {
        test.run(retitle("Plans"));
        assert_eq!(test.turn(), [], "it was called so before");
        assert_eq!(test.calls.due(), None);
    }
    test.run(retitle("Trip"));
    assert_eq!(test.turn(), changed(&[4]));

    // What another client's call found is told the one that watches.
    test.call(2, "memo.titles", json!({}));
    test.run(retitle("Tour"));
    let says = test.call(3, "memo.titles", json!({}));
    assert!(says.contains(&FromApp::Changed { queries: vec![4] }), "{says:?}");
}

#[test]
fn a_query_watched_before_it_can_be_answered_tells_once_it_can() {
    let mut test = Test::of(started(false));
    test.hear(ToApp::Watch { queries: vec![watched(4, "memo.titles"), watched(5, "no.query")] });
    assert_eq!(test.turn(), []);
    assert_eq!(test.calls.due(), None);
    test.run(MemoCommand::Load);
    let mut says = test.turn();
    while test.calls.due() == Some(0) {
        says.extend(test.turn());
    }
    assert_eq!(says, changed(&[4]));
}

#[test]
fn questions_are_answered_in_order_and_a_canceled_one_is_not() {
    let mut test = Test::new(0);
    let complete = |ask| ToApp::Complete {
        ask,
        action: "memo.titles".to_owned(),
        argument: "from".to_owned(),
        typed: "1".to_owned(),
    };
    test.hear(complete(1));
    test.hear(complete(2));
    let prompt = "memo.lost".to_owned();
    test.hear(ToApp::Prompt { ask: 3, prompt, arguments: arguments(json!({})) });
    test.hear(ToApp::Cancel { call: 2 });
    let says = test.turn();
    let values = vec!["1".to_owned()];
    assert_eq!(says[0], FromApp::Completed { ask: 1, values, more: false });
    assert!(matches!(says[1..], [FromApp::Prompted { ask: 3, messages: Err(_) }]), "{says:?}");
}

#[test]
fn the_marks_the_person_ends_are_gone_from_the_app() {
    let mut test = Test::new(0);
    test.call(1, "memo.rename", rename(1, "Trip"));
    let marks = test.runtime.marks_for_hello();
    let [mark] = &marks[..] else { panic!("{marks:?}") };
    assert_eq!(mark.item, "Trip");
    test.hear(ToApp::EndMarks { marks: vec![mark.number] });
    assert_eq!(test.runtime.marks_for_hello(), []);
}

#[test]
fn the_undo_step_of_a_call_names_its_client() {
    let mut test = Test::new(0);
    test.call(1, "memo.rename", rename(1, "Trip"));
    let steps = test.runtime.steps(Some(test.windows[0].root), false);
    assert_eq!(steps[0].by, Some("Terminal's client"));
}
