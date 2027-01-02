// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Terminal opens in the app's window for what the person does and for
//! nothing else, and the app hears what became of all it asked. Where it
//! stands is in `tests/place.rs`.

mod golden;
mod place;

use std::cell::RefCell;
use std::rc::Rc;

use self::Act::{Bring, Drop, Ended, In, Laid, Line, Lines, More, Open, Said, Second, Show, Turn};
use dukui_platform::terminal_pane::State;

use super::{CannotOpen, LaidLine, TerminalPane, TerminalState};
use crate::access::Role;
use crate::controls::golden::env;
use crate::style::Scheme;
use crate::testing::TestApp;
use crate::window_tree::env::Direction;
use crate::{
    Commands, Component, Cx, Element, FileRef, Origin, PermissionKind, PermissionState, Window,
};

thread_local! {
    /// What the app heard, in order, in words.
    static HEARD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

#[derive(Commands)]
enum Act {
    #[command(internal)]
    Open,
    /// Opens it in this folder.
    #[command(internal)]
    In(String),
    /// Opens as many more, each in a pane of its own.
    #[command(internal)]
    More(usize),
    #[command(internal)]
    Said(TerminalState),
    #[command(internal)]
    Line(String),
    /// Asks for this many lines.
    #[command(internal)]
    Lines(u32),
    #[command(internal)]
    Laid(LaidLine),
    #[command(internal)]
    Bring,
    #[command(internal)]
    Drop,
    #[command(internal)]
    Ended,
    #[command(internal)]
    Show(place::Shape),
    /// Opens a second window for the same pane.
    #[command(internal)]
    Second,
    #[command(internal)]
    Turn(place::WorkPage),
}

/// An app that opens Terminal in its folder.
#[derive(Default)]
struct Work {
    pane: Rc<TerminalPane>,
    /// More panes, for the most there may be.
    more: Vec<TerminalPane>,
    shape: place::Shape,
    page: place::WorkPage,
}

fn say(what: impl Into<String>) {
    HEARD.with_borrow_mut(|heard| heard.push(what.into()));
}

/// The folder that the app has open: one that is there.
fn folder() -> FileRef {
    FileRef::at(env!("CARGO_MANIFEST_DIR"))
}

impl Component for Work {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        self.shaped()
    }

    fn run(&mut self, command: Act, cx: &mut Cx<Work>) {
        match command {
            Open => cx.open_terminal(&self.pane, &folder(), Said),
            In(folder) => cx.open_terminal(&self.pane, &FileRef::at(folder), Said),
            More(many) => {
                let before = self.more.len();
                self.more.extend((0..many).map(|_| TerminalPane::new()));
                for pane in &self.more[before..] {
                    cx.open_terminal(pane, &folder(), Said);
                }
            }
            Said(state) => say(format!("{state:?}")),
            Line(line) => cx.put_line(&self.pane, line, Laid),
            Lines(many) => {
                for line in 0..many {
                    cx.put_line(&self.pane, format!("make {line}"), Laid);
                }
            }
            Laid(answer) => say(format!("{answer:?}")),
            Bring => cx.bring_back(&self.pane),
            Drop => self.pane = Rc::default(),
            Ended => say("look again"),
            Show(shape) => self.shape = shape,
            Turn(page) => self.page = page,
            Second => {
                let second = Work { pane: Rc::clone(&self.pane), ..Work::default() };
                cx.open_window(Window::new(second));
            }
        }
    }
}

/// What the app heard since this was asked last.
fn heard(app: &mut TestApp) -> Vec<String> {
    app.settle();
    HEARD.take()
}

/// The app, to which the person gave the permission before.
fn allowed() -> TestApp {
    let mut app = TestApp::showing(Work::default());
    app.set_permission(PermissionKind::Terminal, PermissionState::Granted);
    app
}

/// The app with its Terminal open.
fn open() -> TestApp {
    let mut app = allowed();
    app.run(Open);
    assert_eq!(heard(&mut app), ["Opening", "Open"]);
    app
}

#[test]
fn the_first_terminal_asks_the_person_and_opens_by_itself_once_they_allow_it() {
    let mut app = TestApp::showing(Work::default());
    app.run(Open);
    let (kind, why) = app.permission_question().expect("the person is asked");
    assert_eq!(kind, PermissionKind::Terminal);
    assert!(why.contains("dukui"), "the folder's name is in {why:?}");
    assert_eq!(heard(&mut app), ["Opening"]);
    assert!(app.panes_opened().is_empty(), "nothing opens before they answer");
    app.answer_permission(PermissionState::Granted);
    assert_eq!(heard(&mut app), ["Open"]);
    assert!(app.terminal_shows());
    app.run(Open);
    assert_eq!(app.permissions_asked().len(), 1, "they are asked once");
}

#[test]
fn a_terminal_that_the_person_does_not_allow_is_not_opened_and_one_they_put_off_may_be_asked_again()
{
    for (answer, says) in [
        (PermissionState::Denied, "NotAllowed"),
        (PermissionState::Restricted, "NotAllowed"),
        (PermissionState::NotAsked, "Cannot(NotNow)"),
    ] {
        let mut app = TestApp::showing(Work::default());
        app.when_asked(PermissionKind::Terminal, answer);
        app.run(Open);
        assert_eq!(heard(&mut app), ["Opening", says], "{answer:?}");
        assert!(app.panes_opened().is_empty() && !app.terminal_shows(), "{answer:?}");
    }
}

#[test]
fn what_no_person_began_opens_nothing_asks_nobody_and_is_told_so() {
    for origin in [Origin::App, Origin::client("Notes")] {
        for state in [PermissionState::NotAsked, PermissionState::Granted] {
            let mut app = TestApp::showing(Work::default());
            app.set_permission(PermissionKind::Terminal, state);
            app.send_as(Open, origin.clone());
            assert_eq!(heard(&mut app), ["Cannot(NotNow)"], "{origin:?} at {state:?}");
            assert_eq!(app.permissions_asked(), [], "{origin:?} at {state:?}");
            assert!(app.panes_opened().is_empty(), "{origin:?} at {state:?}");
        }
    }
}

#[test]
fn a_line_and_a_bring_back_that_no_person_began_go_nowhere() {
    for origin in [Origin::App, Origin::client("Notes")] {
        let mut app = open();
        app.send_as(Line("make".to_owned()), origin.clone());
        assert_eq!(heard(&mut app), ["NotNow"], "{origin:?}");
        assert_eq!(app.terminal_lines(), [""; 0], "{origin:?}");
        app.terminal_leaves();
        app.send_as(Bring, origin.clone());
        assert_eq!(heard(&mut app), ["OwnWindow"], "{origin:?}: it stays where it is");
        assert_eq!(app.panes_opened()[0].taken_back, 0, "{origin:?}");
    }
}

#[test]
fn a_system_without_the_protocol_says_so_at_once_and_asks_nobody() {
    let mut app = TestApp::showing(Work::default());
    app.set_shows_terminals(false);
    app.run(Open);
    assert_eq!(heard(&mut app), ["Cannot(NotHere)"]);
    assert_eq!(app.permissions_asked(), []);
    app.find_containing(Role::Label, "shows no Terminal");
}

#[test]
fn a_folder_that_does_not_open_gives_no_terminal_and_the_next_one_may() {
    let mut app = allowed();
    for wrong in ["no such folder", "Cargo.toml"] {
        app.run(In(format!("{}/{wrong}", env!("CARGO_MANIFEST_DIR"))));
        assert_eq!(heard(&mut app), ["Opening", "Cannot(Folder)"], "{wrong}");
    }
    assert!(app.panes_opened().is_empty());
    app.run(Open);
    assert_eq!(heard(&mut app), ["Opening", "Open"]);
}

#[test]
fn a_terminal_starts_in_the_folder_as_the_person_knows_it() {
    let mut app = open();
    let folder = std::fs::canonicalize(env!("CARGO_MANIFEST_DIR")).expect("it is there");
    assert_eq!(app.panes_opened()[0].opened, [folder]);
}

#[cfg(unix)]
#[test]
fn a_folder_behind_a_link_is_told_by_the_path_that_has_none() {
    let scratch = std::env::temp_dir().join(format!("dukui-pane-{}", std::process::id()));
    let (folder, link) = (scratch.join("project"), scratch.join("link"));
    std::fs::create_dir_all(&folder).expect("a folder is made");
    std::os::unix::fs::symlink(&folder, &link).expect("a link is made");
    let mut app = allowed();
    app.run(In(link.to_string_lossy().into_owned()));
    let opened = app.panes_opened()[0].opened.clone();
    let folder = std::fs::canonicalize(folder).expect("it is there");
    std::fs::remove_dir_all(&scratch).expect("they are removed");
    assert_eq!(opened, [folder]);
}

#[test]
fn an_app_has_sixteen_terminals_at_most_and_those_that_ended_are_none_of_them() {
    let mut app = allowed();
    for _ in 0..16 {
        app.run(More(1));
        assert_eq!(heard(&mut app), ["Opening", "Open"]);
    }
    app.run(More(1));
    assert_eq!(heard(&mut app), ["Cannot(TooMany)"]);
    // What runs in one that the person closed goes on, so it counts.
    app.close_terminal();
    app.run(More(1));
    assert_eq!(heard(&mut app), ["Closed", "Cannot(TooMany)"]);
    app.terminal_ends();
    for (more, says) in [(1, &["Opening", "Open"][..]), (1, &["Cannot(TooMany)"])] {
        let _ = heard(&mut app);
        app.run(More(more));
        assert_eq!(heard(&mut app), says);
    }
    let held = app.panes_opened().iter().filter(|pane| !pane.is_gone()).count();
    assert_eq!(held, 16, "the window server has no more of them at a time");
}

#[test]
fn what_the_person_does_opens_one_terminal_and_puts_one_line() {
    let mut app = allowed();
    app.run(More(2));
    assert_eq!(heard(&mut app), ["Opening", "Opening", "Open", "Cannot(NotNow)"]);
    app.run(Open);
    assert_eq!(heard(&mut app), ["Opening", "Open"]);
    app.run(Lines(2));
    assert_eq!(heard(&mut app), ["There", "NotNow"]);
}

#[test]
fn a_line_is_at_the_prompt_and_what_the_shell_says_of_it_is_heard() {
    let mut app = open();
    app.run(Line("git rebase --continue".to_owned()));
    assert_eq!(heard(&mut app), ["There"]);
    assert_eq!(app.terminal_lines(), ["git rebase --continue"]);
    for (meets, says) in [
        (LaidLine::Busy, "Busy"),
        (LaidLine::NotThisShell, "NotThisShell"),
        (LaidLine::NotThisLine, "NotThisLine"),
        (LaidLine::NotNow, "NotNow"),
    ] {
        app.set_terminal_prompt(meets);
        app.run(Line("make".to_owned()));
        assert_eq!(heard(&mut app), [says]);
    }
    assert_eq!(app.terminal_lines().len(), 1, "no other line is there");
}

#[test]
fn a_line_that_no_prompt_takes_is_not_sent() {
    let mut app = open();
    for line in ["", "a\0b", &"x".repeat(1025)] {
        app.run(Line(line.to_owned()));
        assert_eq!(heard(&mut app), ["NotThisLine"], "{} bytes", line.len());
    }
    app.run(Line("x".repeat(1024)));
    assert_eq!(heard(&mut app), ["There"]);
    assert_eq!(app.terminal_lines().len(), 1);
}

#[test]
fn a_line_without_a_terminal_is_answered_at_once() {
    let mut app = allowed();
    app.run(Line("make".to_owned()));
    assert_eq!(heard(&mut app), ["NotNow"]);
    app.run(Open);
    app.terminal_leaves();
    let _ = heard(&mut app);
    app.run(Line("make".to_owned()));
    assert_eq!(heard(&mut app), ["NotNow"], "one in a window of its own takes none");
}

#[test]
fn the_person_brings_a_terminal_back_from_a_window_of_its_own() {
    let mut app = open();
    app.run(Bring);
    assert_eq!(app.panes_opened()[0].taken_back, 0, "there is none to bring back");
    app.terminal_leaves();
    assert_eq!(heard(&mut app), ["OwnWindow"]);
    assert!(!app.terminal_shows());
    app.find(Role::Label, "Terminal is in its own window");
    app.run(Bring);
    assert_eq!(heard(&mut app), ["Open"]);
    assert!(app.terminal_shows());
}

#[test]
fn a_terminal_that_the_person_closes_goes_on_and_shows_again_when_it_is_opened() {
    let mut app = open();
    app.close_terminal();
    assert_eq!(heard(&mut app), ["Closed"]);
    assert!(!app.terminal_shows() && !app.panes_opened()[0].is_gone());
    // The app puts it away then, which the window server tells of.
    app.terminal_says(State::PutAway);
    assert_eq!(heard(&mut app), [""; 0], "it stays closed");
    app.run(Open);
    assert_eq!(heard(&mut app), ["Opening", "Open"]);
    assert!(app.terminal_shows());
    assert_eq!(app.panes_opened().len(), 1, "it is the same one");
}

#[test]
fn a_shell_that_ends_leaves_the_pane_closed_and_ready_for_the_next() {
    let mut app = open();
    app.terminal_ends();
    assert_eq!(heard(&mut app), ["Closed"]);
    assert!(!app.terminal_shows());
    app.run(Open);
    assert!(app.terminal_shows());
}

#[test]
fn a_pane_that_the_app_drops_lets_go_of_its_terminal_also_on_its_way() {
    let mut app = open();
    app.run(Drop);
    assert!(app.panes_opened()[0].is_gone() && !app.terminal_shows());
    drop(app);
    let mut app = TestApp::showing(Work::default());
    app.run(Open);
    app.run(Drop);
    app.answer_permission(PermissionState::Granted);
    assert!(!app.terminal_shows());
    assert!(app.panes_opened().iter().all(dukui_platform::headless::Pane::is_gone));
}

#[test]
fn a_window_server_that_ends_closes_the_terminals_and_the_next_opens_them_again() {
    let mut app = open();
    app.end_window_server();
    assert_eq!(heard(&mut app), ["Closed"]);
    app.start_window_server();
    app.run(Line("make".to_owned()));
    assert_eq!(heard(&mut app), ["NotNow"]);
    app.run(Open);
    assert_eq!(heard(&mut app), ["Opening", "Open"]);
}

#[test]
fn an_app_that_never_opens_one_asks_the_window_server_nothing() {
    let mut app = TestApp::showing(Work::default());
    assert!(!app.terminal_shows());
    assert!(app.panes_opened().is_empty() && heard(&mut app).is_empty());
}

#[test]
fn a_state_in_which_none_shows_has_a_sentence_and_the_others_none() {
    use TerminalState::{Cannot, Closed, NotAllowed, Open, Opening, OwnWindow, TooSmall};
    assert!([Closed, Opening, Open].iter().all(|state| state.reason().is_none()));
    let cannot = [
        CannotOpen::Folder,
        CannotOpen::TooMany,
        CannotOpen::NotHere,
        CannotOpen::NotNow,
        CannotOpen::Failed,
    ];
    let states = [OwnWindow, TooSmall, NotAllowed].into_iter().chain(cannot.map(Cannot));
    let env = env(Scheme::Dark, 1.0, Direction::LeftToRight, 1.0);
    let said: Vec<String> =
        states.filter_map(TerminalState::reason).map(|it| env.text(&it)).collect();
    assert_eq!(said.len(), 8);
    for sentence in &said {
        assert!(!sentence.contains("dukui-"), "{sentence} has words");
        assert_eq!(said.iter().filter(|it| *it == sentence).count(), 1, "{sentence}");
    }
}
