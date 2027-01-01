// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app host with the service at the other end of a connection: which
//! windows it is told of, when a client's call runs beside what the person
//! does, when its end is told, what becomes of work with no service, and an
//! app that is started for a client alone.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use dukui_actions_protocol::{
    Ask, Call, Client, End, FromApp, Go, Held, ToApp, VERSION, Wants, Window as Told,
};
use dukui_platform::{
    Event, Headless, Key, KeyEvent, Look, Modifiers, Named, Platform, Scheme, WindowOptions,
    WindowState,
};
use serde_json::{Value, json};

use super::first::FirstFrame;
use super::opening::Opens;
use super::windows::Opening;
use super::{AppHost, OwnWindow, OwnWindows};
use crate::actions::calls::OLDER_SYSTEM;
use crate::actions::link::Far;
use crate::actions::memos_app::{
    HELP, MemoCommand, MemoId, Memos, Page, Post, arguments, started, started_in,
};
use crate::app::Folders;
use crate::launch::Request;
use crate::launch::single::{self, Joined};
use crate::print::Kit;
use crate::restore::{Restore, Restorer};
use crate::runtime::Runtime;
use crate::window::{Window, WindowId as PublicId};
use crate::window_tree::env::Shared;
use crate::{Component, Origin, Stored};

pub(super) const MS: u64 = 1_000_000;
const SECOND: u64 = 1000 * MS;

thread_local! {
    /// The host's clock, which each test sets.
    static NOW: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn clock() -> u64 {
    NOW.get()
}

pub(super) fn pass(time: u64) {
    NOW.set(NOW.get() + time);
}

/// The memos' app with no window, which nothing reaches yet.
pub(super) fn app() -> AppHost<Headless> {
    app_of(started(true))
}

fn app_of(runtime: Runtime) -> AppHost<Headless> {
    NOW.set(100 * SECOND);
    let options = WindowOptions { app_id: "org.dukovo.test".into(), ..WindowOptions::default() };
    AppHost::start(Headless::default(), runtime, Shared::for_tests(), options, clock).unwrap()
}

/// Opens `window` in `host`, and returns the window's ID.
pub(super) fn open<C: Component>(host: &mut AppHost<Headless>, window: Window<C>) -> PublicId {
    let (page, spec) = window.into_parts();
    let root = host.app.runtime.open_root(page);
    let public = PublicId::new();
    host.open_window(public, root, &spec, Opening::default()).unwrap();
    public
}

fn page() -> Window<Page> {
    Window::new(Page::new(1))
}

/// The service connects to `host`, and what it hears first.
pub(super) fn connect(host: &mut AppHost<Headless>) -> (Far, FromApp) {
    connect_older(host, VERSION)
}

/// The same with a service that speaks `version`.
fn connect_older(host: &mut AppHost<Headless>, version: u32) -> (Far, FromApp) {
    let (link, mut far) = Far::pair(host.app.event_loop.waker(), version);
    host.greet(link);
    let hello = far.hears().remove(0);
    (far, hello)
}

/// The app with one window that has shown, and the service.
fn connected() -> (AppHost<Headless>, Far) {
    let mut host = app();
    open(&mut host, page());
    let (mut far, _) = connect(&mut host);
    settle(&mut host);
    far.hears();
    (host, far)
}

/// Turns `host` until it wants no more frames.
pub(super) fn settle(host: &mut AppHost<Headless>) {
    for _ in 0..100 {
        host.turn().unwrap();
        match host.windows.iter().filter_map(|window| window.due).min() {
            Some(due) => NOW.set(due.max(clock())),
            None if host.behind() || host.app.runtime.has_input() => {}
            None => return,
        }
    }
    panic!("the app does not come to rest");
}

/// Turns `host` until the service hears something, with the render thread
/// at work and the clock at rest.
fn heard(host: &mut AppHost<Headless>, far: &mut Far) -> Vec<FromApp> {
    for _ in 0..10_000 {
        host.turn().unwrap();
        let says = far.hears();
        if !says.is_empty() {
            return says;
        }
        if let Some(due) = host.windows.iter().filter_map(|window| window.due).min() {
            NOW.set(due.max(clock()));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the service hears nothing");
}

pub(super) fn call(call: u64, action: &str, with: Value) -> ToApp {
    ToApp::Call(Call {
        call,
        client: Client {
            number: 1,
            name: "Terminal's client".to_owned(),
            app: None,
            key: "7f".into(),
        },
        action: action.to_owned(),
        arguments: arguments(with),
        window: None,
        target: None,
        go: Go::Run,
    })
}

fn rename(number: u64, title: &str) -> ToApp {
    call(number, "memo.rename", json!({ "memo": 1, "title": title }))
}

fn numbers(windows: &[Told]) -> Vec<u32> {
    windows.iter().map(|window| window.number).collect()
}

/// The numbers of the windows that `says` tells of, and nothing else.
fn windows_in(says: &[FromApp]) -> Vec<u32> {
    let [FromApp::Windows { windows }] = says else { panic!("{says:?}") };
    numbers(windows)
}

fn is_end_of(said: &FromApp, of: u64) -> bool {
    matches!(said, FromApp::Ended { call, .. } if *call == of)
}

/// The app itself runs `command`.
fn run(host: &mut AppHost<Headless>, command: MemoCommand) {
    host.app.runtime.send(Memos::address(), Box::new(command), Origin::App);
}

/// Has the app itself share the first memo, which a client changed: that
/// waits for the person.
fn share(host: &mut AppHost<Headless>) {
    run(host, MemoCommand::Share { memo: MemoId(1) });
    host.turn().unwrap();
}

/// Turns `host` until the call `of` ends, and returns all that the service
/// hears until then.
fn until_end(host: &mut AppHost<Headless>, far: &mut Far, of: u64) -> Vec<FromApp> {
    let mut says = Vec::new();
    while !says.iter().any(|said| is_end_of(said, of)) {
        says.extend(heard(host, far));
    }
    says
}

/// The card about marks that `says` asks for.
fn card_in(says: &[FromApp]) -> &Ask {
    let ask = says.iter().find_map(|said| match said {
        FromApp::Ask(ask) => Some(ask),
        _ => None,
    });
    ask.filter(|ask| matches!(ask.held, Held::Marked { .. })).expect("a card is asked for")
}

/// How often the post sent something.
fn sent() -> u32 {
    crate::Shared::<Post>::of_app().get().ran
}

/// The person presses a key that no command has in the window `at`.
fn press(host: &mut AppHost<Headless>, at: usize) {
    let window = host.windows[at].id;
    host.app.platform.push(Event::Key(KeyEvent {
        window,
        key: Key::Named(Named::Insert),
        code: 63,
        text: None,
        latin: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        time: Duration::from_nanos(clock()),
    }));
}

/// The keyboard comes to the window `at`.
fn focus(host: &mut AppHost<Headless>, at: usize) {
    for index in 0..host.windows.len() {
        let window = host.windows[index].id;
        host.app.platform.push(Event::Focus { window, focused: index == at });
    }
}

#[test]
fn the_service_hears_of_the_windows_that_are_not_private_the_one_used_last_first() {
    let mut host = app();
    open(&mut host, page());
    open(&mut host, page().private());
    let (mut far, hello) = connect(&mut host);
    let FromApp::Hello { version, windows, documents, marks } = hello else { panic!("{hello:?}") };
    assert_eq!((version, documents.len(), marks.len()), (VERSION, 0, 0));
    let surface = host.app.platform.surface(host.windows[0].id).unwrap();
    assert_eq!(windows, [Told { number: 1, surface }]);
    settle(&mut host);
    assert_eq!(far.hears(), []);

    let third = open(&mut host, page());
    focus(&mut host, 2);
    host.turn().unwrap();
    assert_eq!(windows_in(&far.hears()), [2, 1], "a private window takes no number");
    focus(&mut host, 0);
    host.turn().unwrap();
    assert_eq!(windows_in(&far.hears()), [1, 2]);
    // The person's use of the private one says nothing.
    focus(&mut host, 1);
    host.turn().unwrap();
    assert_eq!(far.hears(), []);

    let gone = host.windows.iter().position(|window| window.public == third).unwrap();
    host.windows[gone].close(&mut host.app);
    host.turn().unwrap();
    assert_eq!(windows_in(&far.hears()), [1]);
}

#[test]
fn a_call_ends_once_the_frame_that_shows_it_is_on_the_screen() {
    let (mut host, mut far) = connected();
    far.say(&call(1, "page.zoom", json!({})));
    host.turn().unwrap();
    let surface = host.app.platform.surface(host.windows[0].id).unwrap();
    let says = far.hears();
    assert!(says.contains(&FromApp::Target { call: 1, surface }), "{says:?}");
    assert!(!says.iter().any(|said| is_end_of(said, 1)), "no frame shows it yet");
    let then = clock();
    let says = heard(&mut host, &mut far);
    assert!(is_end_of(&says[0], 1), "{says:?}");
    // The render thread told of the frame: the call did not give up on it.
    assert!(host.windows[0].shown.drawn > 0 && clock() < then + 250 * MS);
}

#[test]
fn the_app_s_first_frame_is_told_of_once() {
    let mut host = app();
    let told = Rc::new(Cell::new(Vec::new()));
    let tell = Rc::clone(&told);
    let started = clock();
    NOW.set(started + 41 * MS);
    host.tell_first_frame(started, move |first| {
        tell.set([tell.take(), vec![first]].concat());
    });
    host.turn().unwrap();
    assert_eq!(told.take(), [], "it has no window yet");

    open(&mut host, page());
    let size = host.windows[0].size;
    // The clock is at rest, and the render thread at work.
    let first = (0..10_000).find_map(|_| {
        host.turn().unwrap();
        std::thread::sleep(Duration::from_millis(1));
        told.take().pop()
    });
    assert_eq!(first, Some(FirstFrame { after_ms: 41, size }));
    open(&mut host, page());
    settle(&mut host);
    assert_eq!(told.take(), [], "it is told of once");
}

#[test]
fn a_call_whose_change_no_window_shows_ends_with_its_batch() {
    let (mut host, mut far) = connected();
    let id = host.windows[0].id;
    let state = WindowState { suspended: true, ..WindowState::default() };
    host.app.platform.push(Event::Configure {
        window: id,
        size: None,
        state,
        scale: 1.0,
        serial: None,
    });
    settle(&mut host);
    far.say(&rename(1, "Trip"));
    host.turn().unwrap();
    let says = far.hears();
    assert!(says.iter().any(|said| is_end_of(said, 1)), "{says:?}");
}

#[test]
fn the_undo_of_a_call_is_named_for_its_client() {
    let (mut host, mut far) = connected();
    far.say(&rename(1, "Trip"));
    heard(&mut host, &mut far);
    let names = host.windows[0].undo_names(&host.app, false);
    let [name] = &names[..] else { panic!("{names:?}") };
    assert!(name.contains(", by \u{2068}Terminal's client\u{2069}"), "{name}");
}

#[test]
fn a_call_waits_while_the_person_uses_the_window_it_changes() {
    let (mut host, mut far) = connected();
    focus(&mut host, 0);
    press(&mut host, 0);
    host.turn().unwrap();
    far.say(&rename(1, "Trip"));
    host.turn().unwrap();
    assert_eq!(Memos::title(1).as_deref(), Some("Plans"));
    assert!(host.wake_in() <= Duration::from_secs(2));

    pass(2 * SECOND);
    heard(&mut host, &mut far);
    assert_eq!(Memos::title(1).as_deref(), Some("Trip"));
}

#[test]
fn what_a_call_left_is_told_before_the_call_ends() {
    let (mut host, mut far) = connected();
    far.say(&rename(1, "Trip"));
    let says = until_end(&mut host, &mut far, 1);
    let [FromApp::Marks { left, ended }, FromApp::Ended { .. }] = &says[..] else {
        panic!("{says:?}")
    };
    assert_eq!((left.len(), ended.len()), (1, 0));
    assert_eq!((left[0].action.as_str(), left[0].item.as_str()), ("memo.rename", "Trip"));
}

#[test]
fn every_mark_is_told_to_a_service_that_comes_anew() {
    let mut host = app();
    let (mut far, _) = connect(&mut host);
    far.say(&rename(1, "Trip"));
    far.say(&call(2, "memo.new", json!({ "title": "Songs" })));
    host.turn().unwrap();
    far.hang_up();
    host.turn().unwrap();
    let (_far, hello) = connect(&mut host);
    let FromApp::Hello { marks, .. } = hello else { panic!("{hello:?}") };
    let mut items: Vec<&str> = marks.iter().map(|mark| mark.item.as_str()).collect();
    items.sort_unstable();
    assert_eq!(items, ["Songs", "Trip"]);
}

#[test]
fn a_connection_that_ends_gives_up_its_calls_and_a_new_one_takes_its_place() {
    let (mut host, mut far) = connected();
    far.say(&call(1, "memo.import", json!({})));
    host.turn().unwrap();
    assert_eq!(host.app.runtime.tasks_left(), 1);
    far.hang_up();
    host.turn().unwrap();
    assert_eq!(host.app.runtime.tasks_left(), 0);
    assert!(far.was_let_go());

    let (mut second, _) = connect(&mut host);
    second.say(&call(1, "memo.import", json!({})));
    host.turn().unwrap();
    let (mut third, _) = connect(&mut host);
    assert!(second.was_let_go());
    assert_eq!(host.app.runtime.tasks_left(), 0);
    third.say(&call(1, "memo.titles", json!({})));
    host.turn().unwrap();
    assert!(is_end_of(&third.hears()[0], 1), "the number is another call's on this one");
}

#[test]
fn a_message_that_does_not_belong_ends_the_connection() {
    let (mut host, mut far) = connected();
    far.say(&ToApp::Hello { version: VERSION });
    host.turn().unwrap();
    assert!(far.was_let_go());
    host.turn().unwrap();
}

#[test]
fn a_card_outlives_the_connection_and_is_asked_for_on_the_next() {
    let folder = folder("outlives");
    let (mut host, mut far) = connected();
    be_reached(&mut host, &folder);
    far.say(&rename(1, "Trip"));
    until_end(&mut host, &mut far, 1);
    share(&mut host);
    card_in(&far.hears());
    far.hang_up();
    host.turn().unwrap();
    assert!(host.app.runtime.needs_service());

    let (mut second, _) = connect(&mut host);
    host.turn().unwrap();
    let says = second.hears();
    let Held::Marked { wants, marks, .. } = &card_in(&says).held else { panic!("{says:?}") };
    assert_eq!((wants, marks.len()), (&Wants::Send, 1));
    assert_eq!(sent(), 0);
    drop(host);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_card_that_no_message_holds_is_answered_no() {
    let (mut host, mut far) = connected();
    far.say(&rename(1, "Trip"));
    until_end(&mut host, &mut far, 1);
    share(&mut host);
    let Ask { ask, .. } = *card_in(&far.hears());
    // The words of a card are far shorter: this stands for whatever else a
    // connection does not take.
    let address = "a".repeat(5 << 20);
    let client =
        Client { number: 1, name: "Terminal's client".to_owned(), app: None, key: "7f".into() };
    let held = Held::Link { client, call: 1, address };
    host.say(FromApp::Ask(Ask { ask, follows: None, held }));
    host.turn().unwrap();
    assert!(!host.app.runtime.needs_service(), "nobody else would answer it");
    assert_eq!(sent(), 0);
}

#[test]
fn an_answer_that_is_too_long_for_a_message_fails_the_call() {
    let (mut host, mut far) = connected();
    let title = "a".repeat(5 << 20);
    run(&mut host, MemoCommand::Rename { memo: MemoId(1), title });
    host.turn().unwrap();
    far.say(&call(1, "memo.titles", json!({})));
    host.turn().unwrap();
    let end = End::Failed { why: "The answer is too long.".to_owned() };
    assert_eq!(far.hears(), [FromApp::Ended { call: 1, end, touched: Vec::new() }]);
}

/// A folder of a test's own, for the app's socket.
fn folder(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("dukui-service-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn join(folder: &Path, request: &Request) -> Joined {
    let service = single::Service::Brought;
    single::join(folder, "org.dukovo.test", request, &service, Duration::from_secs(10)).unwrap()
}

/// Has launches reach `host` through a socket in `folder`.
fn be_reached(host: &mut AppHost<Headless>, folder: &Path) {
    let Joined::App(serving) = join(folder, &Request::default()) else { panic!("it runs") };
    host.serve(Some(serving));
}

/// Launches the app of `folder` with `request`, as another process does,
/// and turns `host` until it took the request.
fn launch(host: &mut AppHost<Headless>, folder: &Path, request: Request) {
    let folder = folder.to_owned();
    let launch = std::thread::spawn(move || {
        assert!(matches!(join(&folder, &request), Joined::HandedOver));
    });
    while !launch.is_finished() {
        host.turn().unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    launch.join().unwrap();
}

// Also one that is built with the `testing` feature, as `dukui-test` is.
#[test]
fn an_app_that_runs_has_no_answer_of_a_test_s() {
    let (mut host, mut far) = connected();
    far.say(&rename(1, "Trip"));
    heard(&mut host, &mut far);
    far.hang_up();
    settle(&mut host);
    host.app.runtime.set_consent(|_| false);
    share(&mut host);
    assert!(!host.app.runtime.needs_service());

    be_reached(&mut host, &folder("runs"));
    share(&mut host);
    assert!(host.app.runtime.needs_service());
}

#[test]
fn work_that_needs_the_service_asks_for_it_and_is_given_up_after_ten_seconds() {
    let (mut host, mut far) = connected();
    far.say(&rename(1, "Trip"));
    heard(&mut host, &mut far);
    far.hang_up();
    host.serve(None);
    settle(&mut host);
    assert_eq!(host.app.platform.services_wanted(), 0);

    // Nobody can come to an app that no launch reaches.
    share(&mut host);
    assert_eq!(host.app.platform.services_wanted(), 0);
    assert!(!host.app.runtime.needs_service());

    let folder = folder("asks");
    be_reached(&mut host, &folder);
    share(&mut host);
    pass(9 * SECOND);
    host.turn().unwrap();
    assert_eq!(host.app.platform.services_wanted(), 1, "it is asked for once");
    assert!(host.app.runtime.needs_service());
    assert!(host.wake_in() <= Duration::from_secs(1));
    pass(SECOND);
    host.turn().unwrap();
    assert!(!host.app.runtime.needs_service());

    // What comes to wait later asks again, and is not given up once a
    // service came.
    share(&mut host);
    assert_eq!(host.app.platform.services_wanted(), 2);
    let _far = connect(&mut host);
    pass(10 * SECOND);
    host.turn().unwrap();
    assert!(host.app.runtime.needs_service());
    assert_eq!(sent(), 0);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The windows of the memos' app, for one that opens none at first.
fn own() -> OwnWindows {
    OwnWindows {
        first: OwnWindow::new(page),
        single: false,
        preferences: None,
        about: OwnWindow::new(page),
        opens: Opens::default(),
        restorers: Vec::new(),
        stays: None,
    }
}

/// The app as it is started for a client.
fn quiet() -> AppHost<Headless> {
    let mut host = app();
    host.open_quietly(own());
    host
}

#[test]
fn an_app_started_for_a_client_answers_it_and_ends_with_the_connection() {
    let mut host = quiet();
    let (mut far, hello) = connect(&mut host);
    assert!(matches!(hello, FromApp::Hello { windows, .. } if windows.is_empty()));
    far.say(&rename(1, "Trip"));
    host.turn().unwrap();
    let says = far.hears();
    assert!(says.iter().any(|said| is_end_of(said, 1)), "there is no frame to wait for: {says:?}");
    far.say(&call(2, "memo.fetch", json!({})));
    Memos::open_gate();
    assert!(is_end_of(&heard(&mut host, &mut far)[0], 2), "tasks run too");
    pass(120 * SECOND);
    host.turn().unwrap();
    assert!(host.is_quiet_start() && host.leaving.is_none());

    far.hang_up();
    // It returns, as nothing is left to do.
    host.run().unwrap();
    assert!(!host.is_leaving());
    assert!(host.windows.is_empty());
}

/// The page as a window that opens again.
impl Restore for Page {
    type Saved = Zoom;

    fn name(&self) -> String {
        "page".to_owned()
    }

    fn save(&self) -> Zoom {
        Zoom { zoom: self.zoom }
    }

    fn restore(saved: Zoom) -> Page {
        Page { zoom: saved.zoom, ..Page::new(1) }
    }
}

#[derive(Stored, Clone, Default)]
pub(crate) struct Zoom {
    zoom: u32,
}

#[test]
fn an_app_started_for_a_client_tells_of_the_marks_on_the_windows_it_does_not_open() {
    let folder = folder("saved");
    let list = folder.join(".dukui").join("windows.toml");
    std::fs::create_dir_all(list.parent().unwrap()).unwrap();
    let marked = |number: u32| {
        format!(
            "[[windows.marks]]\nclient = \"Client {number}\"\nfirst = \"page.zoom\"\n\
             command = \"page.zoom\"\nnumber = {number}\n"
        )
    };
    let window = "[[windows]]\ncomponent = \"Page\"\nname = \"page\"\n";
    let saved = "[windows.saved]\nzoom = 3\n";
    std::fs::write(&list, format!("{window}{}{}{saved}", marked(41), marked(42))).unwrap();

    let mut host = app_of(started_in(true, Folders::in_data(folder.clone())));
    host.open_quietly(OwnWindows { restorers: vec![Restorer::of::<Page>()], ..own() });
    let (mut far, hello) = connect(&mut host);
    let FromApp::Hello { windows, marks, .. } = hello else { panic!("{hello:?}") };
    let numbers: Vec<u64> = marks.iter().map(|mark| mark.number).collect();
    assert_eq!((windows.len(), numbers), (0, vec![41, 42]));

    // The person takes the app back before they open it.
    far.say(&ToApp::EndMarks { marks: vec![41] });
    settle(&mut host);
    let ended = |says: Vec<FromApp>| -> Vec<u64> {
        let ended = says.into_iter().filter_map(|said| match said {
            FromApp::Marks { ended, .. } => Some(ended),
            _ => None,
        });
        ended.flatten().collect()
    };
    assert!(ended(far.hears()).is_empty(), "the window's file has it still");
    host.wake_quiet(Request::default());
    settle(&mut host);
    let page = |page: &dyn std::any::Any| page.downcast_ref::<Page>().map(|page| page.zoom);
    let root = host.windows[0].root;
    assert_eq!(host.app.runtime.with_component(root, page), Some(Some(3)));
    assert_eq!(ended(far.hears()), [41]);
    drop(host);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// How many boards each open page of `host` has, the one opened first at the
/// start: a page that a client asked for has two.
fn boards(host: &mut AppHost<Headless>) -> Vec<usize> {
    let roots: Vec<_> = host.windows.iter().filter(|w| w.open).map(|w| w.root).collect();
    let boards =
        |page: &dyn std::any::Any| page.downcast_ref::<Page>().map(|page| page.boards.len());
    let found = roots.into_iter().map(|root| host.app.runtime.with_component(root, boards));
    found.flatten().flatten().collect()
}

#[test]
fn a_window_that_a_model_opens_for_a_client_is_the_only_new_one() {
    let mut host = quiet();
    let (mut far, _) = connect(&mut host);
    far.say(&call(1, "memo.show", json!({})));
    assert!(heard(&mut host, &mut far).iter().any(|said| is_end_of(said, 1)));
    settle(&mut host);
    assert_eq!(boards(&mut host), [2], "the app's first window is for the person's launch");
    // The next one is beside it.
    far.say(&call(2, "memo.show", json!({})));
    settle(&mut host);
    assert_eq!(boards(&mut host), [2, 2]);
    // The app is the person's by now, who goes on without the client.
    far.hang_up();
    settle(&mut host);
    assert!(host.leaving.is_none());
}

#[test]
fn a_window_for_a_client_leaves_none_of_the_last_run_s_behind() {
    let folder = folder("beside");
    let list = folder.join(".dukui").join("windows.toml");
    std::fs::create_dir_all(list.parent().unwrap()).unwrap();
    let saved = "[[windows]]\ncomponent = \"Page\"\nname = \"page\"\n[windows.saved]\nzoom = 3\n";
    std::fs::write(&list, saved).unwrap();
    let mut host = app_of(started_in(true, Folders::in_data(folder.clone())));
    host.open_quietly(OwnWindows { restorers: vec![Restorer::of::<Page>()], ..own() });
    let (mut far, _) = connect(&mut host);
    far.say(&call(1, "memo.show", json!({})));
    settle(&mut host);
    assert_eq!(boards(&mut host), [1, 2]);
    drop(host);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_app_started_for_a_client_that_never_came_ends_after_a_minute() {
    let mut host = quiet();
    host.turn().unwrap();
    pass(59 * SECOND);
    host.turn().unwrap();
    assert!(host.leaving.is_none());
    assert!(host.wake_in() <= Duration::from_secs(1));
    pass(SECOND);
    host.turn().unwrap();
    assert!(host.leaving.is_some());
}

/// What a client has an app print or draw with no window open.
#[test]
fn an_app_with_no_window_yet_prints_as_its_windows_would() {
    let mut host = quiet();
    let look = Look { scheme: Scheme::Light, languages: vec!["de".to_owned()], ..Look::default() };
    host.app.platform.push(Event::Look(look));
    host.turn().unwrap();
    let kit = Kit::current();
    assert_eq!(kit.language().as_deref(), Some("de"));
    assert_eq!(kit.look().scheme, Scheme::Light);
    assert_eq!(host.open_count(), 0);
}

#[test]
fn the_person_s_launch_of_an_app_started_for_a_client_opens_its_first_window() {
    let mut host = quiet();
    let (mut far, _) = connect(&mut host);
    host.turn().unwrap();
    host.wake_quiet(Request::default());
    assert_eq!(host.open_count(), 1);
    settle(&mut host);
    assert_eq!(windows_in(&far.hears()), [1]);

    // It is the person's app from then on.
    far.hang_up();
    settle(&mut host);
    assert_eq!(host.open_count(), 1);
    assert!(host.leaving.is_none());
    host.windows[0].close(&mut host.app);
    host.turn().unwrap();
    assert!(host.leaving.is_some());
}

#[test]
fn a_client_s_call_for_what_a_window_has_opens_the_first_of_an_app_with_none() {
    let mut host = quiet();
    let (mut far, _) = connect(&mut host);
    far.say(&call(1, "memo.titles", json!({})));
    let says = until_end(&mut host, &mut far, 1);
    assert!(matches!(&says[..], [FromApp::Ended { end: End::Value { .. }, .. }]), "{says:?}");
    assert!(host.is_quiet_start(), "a model's action needs no window");
    let mut elsewhere = call(2, "page.zoom", json!({}));
    if let ToApp::Call(call) = &mut elsewhere {
        call.window = Some(7);
    }
    far.say(&elsewhere);
    let says = until_end(&mut host, &mut far, 2);
    assert!(matches!(&says[..], [FromApp::Ended { end: End::NoTarget, .. }]), "{says:?}");
    assert!(host.is_quiet_start(), "nor does one that names a window which is not there");

    far.say(&call(3, "page.zoom", json!({})));
    let says = until_end(&mut host, &mut far, 3);
    assert!(matches!(&says[0], FromApp::Windows { windows } if windows.len() == 1), "{says:?}");
    assert!(says.iter().any(|said| matches!(said, FromApp::Target { call: 3, .. })), "{says:?}");
    let last = says.last().unwrap();
    assert!(matches!(last, FromApp::Ended { end: End::Done { .. }, .. }), "{says:?}");
    assert_eq!(host.open_count(), 1);
}

#[test]
fn an_app_with_no_window_opens_a_link() {
    let mut host = quiet();
    let _far = connect(&mut host);
    run(&mut host, MemoCommand::Help);
    host.turn().unwrap();
    assert_eq!(host.app.platform.links_opened(), [HELP]);
}

#[test]
fn a_launch_for_a_client_opens_no_window_where_the_person_s_does() {
    let folder = folder("launches");
    let for_client = || Request { quiet: true, ..Request::default() };
    let mut host = quiet();
    be_reached(&mut host, &folder);
    let _far = connect(&mut host);
    launch(&mut host, &folder, for_client());
    assert!(host.is_quiet_start() && host.open_count() == 0);
    launch(&mut host, &folder, Request::default());
    assert_eq!(host.open_count(), 1);
    launch(&mut host, &folder, for_client());
    assert_eq!(host.open_count(), 1, "that the app runs is enough");
    drop(host);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_app_started_for_a_client_ends_as_the_person_signs_out() {
    let mut host = quiet();
    let _far = connect(&mut host);
    host.app.platform.push(Event::SigningOut { serial: 4, forced: false });
    host.turn().unwrap();
    assert!(host.leaving.is_some());
    assert_eq!(host.app.platform.signed_out_told(), [4]);
}

/// The app with one window, and a service of version 1 of the protocol.
fn connected_to_older() -> (AppHost<Headless>, Far) {
    let mut host = app();
    open(&mut host, page());
    let (mut far, _) = connect_older(&mut host, 1);
    settle(&mut host);
    far.hears();
    (host, far)
}

/// The call that `rename` is, as such a service says it.
fn older(call: ToApp, go: Go) -> ToApp {
    match call.in_version(1) {
        ToApp::Call(call) => ToApp::Call(Call { go, ..call }),
        other => panic!("{other:?}"),
    }
}

/// Why the call `of` was refused, in what the service of version 1 `heard`.
#[track_caller]
fn why_refused(heard: &[FromApp], of: u64) -> &str {
    let why = heard.iter().find_map(|said| match said {
        FromApp::Ended { call, end: End::Refused { why }, .. } if *call == of => Some(why),
        _ => None,
    });
    why.unwrap_or_else(|| panic!("{heard:?}"))
}

#[test]
fn an_older_service_shows_the_card_of_a_stricter_call_and_its_yes_counts() {
    let (mut host, mut far) = connected_to_older();
    far.say(&older(rename(1, "Diary"), Go::Ask));
    let heard = heard(&mut host, &mut far);
    let ready = heard.iter().find_map(|said| match said {
        FromApp::Ready { call: 1, shown } => Some(shown.clone()),
        _ => None,
    });
    let shown = ready.unwrap_or_else(|| panic!("{heard:?}"));
    assert_eq!(shown.stricter, None, "it does not know the word");
    far.say(&ToApp::Run { call: 1, said_yes_to: shown.digest(), may_act: None });
    let heard = until_end(&mut host, &mut far, 1);
    assert_eq!(Memos::title(1).as_deref(), Some("Diary"));
    for said in heard {
        assert_eq!(said.clone().in_version(1), said);
    }
}

#[test]
fn a_call_that_an_older_service_lets_run_unasked_is_refused_where_the_person_is_to_be_asked() {
    let (mut host, mut far) = connected_to_older();
    far.say(&older(rename(1, "Diary"), Go::Run));
    let heard = until_end(&mut host, &mut far, 1);
    assert_eq!(why_refused(&heard, 1), OLDER_SYSTEM);
    assert_eq!(Memos::title(1).as_deref(), Some("Plans"));
    // One that its class covers runs as ever.
    far.say(&older(rename(2, "Trip"), Go::Run));
    until_end(&mut host, &mut far, 2);
    assert_eq!(Memos::title(1).as_deref(), Some("Trip"));
}

#[test]
fn what_the_desktop_would_do_is_refused_where_the_service_has_no_leave_for_it() {
    let (mut host, mut far) = connected_to_older();
    for (call, go) in [(1, Go::Ask), (2, Go::Run)] {
        far.say(&older(rename(call, "Front"), go));
        let heard = until_end(&mut host, &mut far, call);
        assert_eq!(why_refused(&heard, call), OLDER_SYSTEM);
    }
    assert_eq!(Memos::title(1).as_deref(), Some("Plans"));
}

#[test]
fn work_that_is_held_for_a_client_of_an_older_service_names_no_key() {
    let (mut host, mut far) = connected_to_older();
    far.say(&older(call(1, "memo.file", json!({ "memo": 1 })), Go::Run));
    let mut heard = Vec::new();
    let client = loop {
        heard.extend(self::heard(&mut host, &mut far));
        let held = heard.iter().find_map(|said| match said {
            FromApp::Ask(Ask { held: Held::Command { client, .. }, .. }) => Some(client.clone()),
            _ => None,
        });
        if let Some(client) = held {
            break client;
        }
    };
    assert_eq!(client.key, "");
    // A newer service that takes its place is told in its own version.
    let (_, hello) = connect(&mut host);
    assert!(matches!(hello, FromApp::Hello { version: VERSION, .. }));
    settle(&mut host);
    assert_eq!(host.app.runtime.version_spoken(), VERSION);
}
