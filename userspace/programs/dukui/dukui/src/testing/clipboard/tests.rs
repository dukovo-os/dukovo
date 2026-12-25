// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Copying and pasting in a whole test app: the person's copy and paste,
//! the refusals of the chains that are not the person's, the secret that
//! expires, and Paste dimmed when nothing on the clipboard fits.

use std::any::TypeId;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use super::*;
use crate::access::Role;
use crate::clipboard::{DataKind, PasteError};
use crate::element::Element;
use crate::{
    Attributes, Carried, CommandState, Commands, Component, Cx, Origin, Text, button, col, text,
};

type Pasted = Carried<Result<ClipboardData, PasteError>>;

#[derive(Clone, Debug, PartialEq)]
enum NoteCommand {
    /// The standard Copy: copies the note.
    Copy,
    /// The standard Paste: takes text from the clipboard.
    Paste,
    /// Copies the note as a secret.
    CopySecret,
    /// Copies the image the note holds, beside its text.
    CopyBoth,
    /// Runs `CopyNow` apart, in a chain of the app's own.
    CopySoon,
    CopyNow,
    /// Runs `PasteNow` apart, in a chain of the app's own.
    PasteSoon,
    /// Pastes in whatever chain it runs in, as a timer's command would.
    PasteNow,
    /// Pastes in the result of a task it spawns.
    PasteAfterWork,
    /// Spawns a task whose result runs `PasteNow` next.
    PasteWhenWorked,
    Worked,
    Pasted(Pasted),
}

impl Commands for NoteCommand {
    fn id(&self) -> &'static str {
        match self {
            NoteCommand::Copy => "edit.copy",
            NoteCommand::Paste => "edit.paste",
            NoteCommand::CopySecret => "note.copy-secret",
            NoteCommand::CopyBoth => "note.copy-both",
            NoteCommand::CopySoon => "note.copy-soon",
            NoteCommand::CopyNow => "note.copy-now",
            NoteCommand::PasteSoon => "note.paste-soon",
            NoteCommand::PasteNow => "note.paste-now",
            NoteCommand::PasteAfterWork => "note.paste-after-work",
            NoteCommand::PasteWhenWorked => "note.paste-when-worked",
            NoteCommand::Worked => "note.worked",
            NoteCommand::Pasted(_) => "note.pasted",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            NoteCommand::Copy => Attributes::new().standard("edit.copy"),
            NoteCommand::Paste => Attributes::new().standard("edit.paste"),
            NoteCommand::CopySoon => Attributes::new().shortcuts(&["Ctrl+Shift+K"]),
            NoteCommand::CopyNow | NoteCommand::PasteNow | NoteCommand::Pasted(_) => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            NoteCommand::Copy => "Copy",
            NoteCommand::Paste => "Paste",
            NoteCommand::CopySecret => "Copy Secret",
            NoteCommand::CopyBoth => "Copy Both",
            NoteCommand::CopySoon => "Copy Soon",
            NoteCommand::PasteSoon => "Paste Soon",
            NoteCommand::PasteAfterWork => "Paste After Work",
            NoteCommand::PasteWhenWorked => "Paste When Worked",
            NoteCommand::Worked => "Worked",
            NoteCommand::CopyNow | NoteCommand::PasteNow | NoteCommand::Pasted(_) => return None,
        }))
    }
}

/// A note that copies its text and pastes text into itself.
struct Note {
    words: String,
    /// What each paste ended as, in order.
    ended: Vec<Result<String, PasteError>>,
}

impl Note {
    fn new(words: &str) -> Note {
        Note { words: words.to_owned(), ended: Vec::new() }
    }
}

impl Note {
    /// How the last paste ended: `data` or the error's name.
    fn last(&self) -> String {
        match self.ended.last() {
            None => "none".to_owned(),
            Some(Ok(_)) => "data".to_owned(),
            Some(Err(error)) => format!("{error:?}"),
        }
    }
}

impl Component for Note {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        col![
            text(format!("Note: {}", self.words)).heading(),
            text(format!("Pastes: {}", self.ended.len())).heading(),
            text(format!("Last: {}", self.last())).heading(),
            button(NoteCommand::Copy),
            button(NoteCommand::Paste),
            button(NoteCommand::CopySecret),
            button(NoteCommand::CopyBoth),
            button(NoteCommand::CopySoon),
            button(NoteCommand::PasteSoon),
            button(NoteCommand::PasteAfterWork),
            button(NoteCommand::PasteWhenWorked),
        ]
    }

    fn run(&mut self, command: NoteCommand, cx: &mut Cx<Note>) {
        match command {
            NoteCommand::Copy | NoteCommand::CopyNow => {
                cx.copy(ClipboardData::text(self.words.clone()));
            }
            NoteCommand::CopySecret => cx.copy(ClipboardData::secret(self.words.clone())),
            NoteCommand::CopyBoth => {
                cx.copy(
                    ClipboardData::text(self.words.clone())
                        .and(ClipboardData::image(vec![0x89, b'P', b'N', b'G'])),
                );
            }
            NoteCommand::CopySoon => cx.run_apart(NoteCommand::CopyNow),
            NoteCommand::Paste | NoteCommand::PasteNow => {
                cx.paste(&[DataKind::Text], NoteCommand::Pasted);
            }
            NoteCommand::PasteSoon => cx.run_apart(NoteCommand::PasteNow),
            NoteCommand::PasteAfterWork => {
                cx.spawn_compute(|| (), |()| NoteCommand::PasteNow);
            }
            NoteCommand::PasteWhenWorked => {
                cx.spawn_compute(|| (), |()| NoteCommand::Worked);
            }
            NoteCommand::Worked => cx.run_next(NoteCommand::PasteNow),
            NoteCommand::Pasted(carried) => {
                let ended =
                    carried.into_inner().map(|data| data.as_text().unwrap_or("").to_owned());
                if let Ok(words) = &ended {
                    self.words.clone_from(words);
                }
                self.ended.push(ended);
            }
        }
    }

    fn command_state(&self, command: &NoteCommand) -> CommandState {
        match command {
            NoteCommand::Paste => crate::system::clipboard().paste_state(&[DataKind::Text]),
            _ => CommandState::available(),
        }
    }
}

fn app(words: &str) -> TestApp {
    TestApp::showing(Note::new(words))
}

/// What the app's note says now.
fn note_of(app: &mut TestApp) -> String {
    app.find_containing(Role::Heading, "Note: ").text().replace("Note: ", "")
}

/// Sends `command` to the window's component in a new chain of `origin`.
fn send_as(app: &mut TestApp, command: NoteCommand, origin: Origin) {
    app.start();
    let engine = app.engine_mut();
    let root = engine.host.shown().root();
    let runtime = engine.host.runtime_mut();
    let to =
        runtime.owner_of(root, TypeId::of::<NoteCommand>()).expect("the note owns its commands");
    runtime.send(to, Box::new(command), origin);
    app.settle();
}

fn text_of(data: Option<ClipboardData>) -> Option<String> {
    data.and_then(|data| data.as_text().map(str::to_owned))
}

#[test]
fn a_copy_comes_back_as_a_paste_of_the_same_text() {
    let mut app = app("hello");
    app.click(Role::Button, "Copy");
    assert_eq!(text_of(app.clipboard()), Some("hello".to_owned()));
    app.set_clipboard(&ClipboardData::text("from elsewhere"));
    app.paste();
    app.expect(Role::Heading, "Note: from elsewhere");
    app.expect(Role::Heading, "Pastes: 1");
}

#[test]
fn the_persons_copy_and_paste_shortcuts_go_through_the_clipboard() {
    let mut app = app("kept");
    app.press("Ctrl+C");
    assert_eq!(text_of(app.clipboard()), Some("kept".to_owned()));
    app.set_clipboard(&ClipboardData::text("other"));
    app.paste();
    app.expect(Role::Heading, "Note: other");
}

#[test]
fn the_paste_key_pastes_as_the_shortcut_does() {
    let mut app = app("kept");
    app.set_clipboard(&ClipboardData::text("picked"));
    // As xkbcommon names it, at its place on a keyboard that has one.
    app.press_key(&dukui_platform::Key::Other(0x1008_ff6d), 135);
    app.settle();
    app.expect(Role::Heading, "Note: picked");
    app.expect(Role::Heading, "Pastes: 1");
}

#[test]
fn a_paste_that_the_clipboard_cannot_fill_sends_the_error_not_the_data() {
    let mut app = app("same");
    app.set_clipboard(&ClipboardData::image(vec![1, 2, 3]));
    send_as(&mut app, NoteCommand::PasteNow, Origin::Person);
    app.expect(Role::Heading, "Last: NothingFits");
    assert_eq!(note_of(&mut app), "same");
}

#[test]
fn a_paste_from_the_apps_own_chain_with_no_input_is_not_asked_for() {
    let mut app = app("same");
    app.set_clipboard(&ClipboardData::text("secret of someone else"));
    send_as(&mut app, NoteCommand::PasteNow, Origin::App);
    app.expect(Role::Heading, "Last: NotAsked");
    assert_eq!(note_of(&mut app), "same");
    assert!(crate::log::take().iter().any(|line| line.contains("note.paste-now")));
}

#[test]
fn a_paste_the_app_runs_apart_after_the_persons_click_is_not_asked_for() {
    let mut app = app("same");
    app.set_clipboard(&ClipboardData::text("theirs"));
    app.click(Role::Button, "Paste Soon");
    app.expect(Role::Heading, "Last: NotAsked");
    assert_eq!(note_of(&mut app), "same");
}

#[test]
fn a_paste_in_a_clients_chain_is_not_asked_for() {
    let mut app = app("same");
    app.set_clipboard(&ClipboardData::text("theirs"));
    send_as(&mut app, NoteCommand::PasteNow, Origin::client("Terminal"));
    app.expect(Role::Heading, "Last: NotAsked");
    assert_eq!(note_of(&mut app), "same");
}

#[test]
fn the_standard_paste_answers_in_the_apps_own_chain_a_moment_after_input() {
    let mut app = app("same");
    app.press("Ctrl+Shift+K");
    app.set_clipboard(&ClipboardData::text("pasted"));
    send_as(&mut app, NoteCommand::Paste, Origin::App);
    app.expect(Role::Heading, "Note: pasted");
}

#[test]
fn the_standard_paste_in_a_clients_chain_is_not_asked_for() {
    let mut app = app("mine");
    app.set_clipboard(&ClipboardData::text("someone else's"));
    send_as(&mut app, NoteCommand::Paste, Origin::client("Terminal"));
    app.expect(Role::Heading, "Note: mine");
    app.expect(Role::Heading, "Last: NotAsked");
}

#[test]
fn a_paste_a_tasks_result_runs_next_is_not_asked_for() {
    let mut app = app("mine");
    app.set_clipboard(&ClipboardData::text("someone else's"));
    app.click(Role::Button, "Paste When Worked");
    app.settle();
    app.expect(Role::Heading, "Note: mine");
    app.expect(Role::Heading, "Last: NotAsked");
}

#[test]
fn the_standard_paste_in_the_apps_own_chain_with_no_input_is_not_asked_for() {
    let mut app = app("mine");
    app.set_clipboard(&ClipboardData::text("someone else's"));
    send_as(&mut app, NoteCommand::Paste, Origin::App);
    app.expect(Role::Heading, "Note: mine");
    app.expect(Role::Heading, "Last: NotAsked");
}

#[test]
fn a_paste_in_a_tasks_result_is_not_asked_for_though_the_person_began_it() {
    let mut app = app("mine");
    app.set_clipboard(&ClipboardData::text("someone else's"));
    app.click(Role::Button, "Paste After Work");
    app.settle();
    app.expect(Role::Heading, "Note: mine");
    app.expect(Role::Heading, "Last: NotAsked");
}

#[test]
fn a_copy_in_a_clients_chain_does_nothing() {
    let mut app = app("client's words");
    app.set_clipboard(&ClipboardData::text("the person's"));
    send_as(&mut app, NoteCommand::Copy, Origin::client("Terminal"));
    assert_eq!(text_of(app.clipboard()), Some("the person's".to_owned()));
    assert!(crate::log::take().iter().any(|line| line.contains("edit.copy")));
}

#[test]
fn a_copy_in_a_pages_chain_does_nothing() {
    let mut app = app("page's words");
    let page = "https://example.org/".parse().expect("a URL");
    send_as(&mut app, NoteCommand::Copy, Origin::page(&page));
    assert_eq!(app.clipboard(), None);
}

#[test]
fn the_apps_own_chain_copies_only_within_a_second_of_the_persons_input() {
    let mut app = app("first");
    // The person's key sets the chain going, and the app copies in its own.
    app.press("Ctrl+Shift+K");
    assert_eq!(text_of(app.clipboard()), Some("first".to_owned()));
    app.set_clipboard(&ClipboardData::text("another app's"));
    app.advance(Duration::from_secs(2));
    send_as(&mut app, NoteCommand::CopyNow, Origin::App);
    assert_eq!(text_of(app.clipboard()), Some("another app's".to_owned()));
    // Input again, and the app's chain may copy once more.
    app.press("Ctrl+Shift+K");
    assert_eq!(text_of(app.clipboard()), Some("first".to_owned()));
}

#[test]
fn the_apps_own_chain_with_no_input_at_all_copies_nothing() {
    let mut app = app("never");
    send_as(&mut app, NoteCommand::CopyNow, Origin::App);
    assert_eq!(app.clipboard(), None);
}

#[test]
fn a_secret_is_sensitive_and_leaves_the_clipboard_after_its_expiry_unless_replaced() {
    let mut app = app("hunter2");
    app.click(Role::Button, "Copy Secret");
    let data = app.clipboard().expect("the secret is on the clipboard");
    assert!(data.is_sensitive());
    assert_eq!(data.as_text(), Some("hunter2"));
    app.advance(Duration::from_secs(89));
    assert!(app.clipboard().is_some());
    app.advance(Duration::from_secs(2));
    assert_eq!(app.clipboard(), None);

    app.click(Role::Button, "Copy Secret");
    app.set_clipboard(&ClipboardData::text("something else"));
    app.advance(Duration::from_secs(100));
    assert_eq!(text_of(app.clipboard()), Some("something else".to_owned()));
}

#[test]
fn a_clock_that_is_set_back_does_not_keep_a_secret_on_the_clipboard() {
    let mut app = app("hunter2");
    app.click(Role::Button, "Copy Secret");
    app.set_now("1999-12-31T00:00:00Z".parse().expect("an instant"));
    app.advance(Duration::from_secs(89));
    assert!(app.clipboard().is_some());
    app.advance(Duration::from_secs(2));
    assert_eq!(app.clipboard(), None);
}

#[test]
fn a_copy_that_is_not_sensitive_stays() {
    let mut app = app("plain");
    app.click(Role::Button, "Copy");
    assert!(!app.clipboard().expect("copied").is_sensitive());
    app.advance(Duration::from_secs(3600));
    assert!(app.clipboard().is_some());
}

#[test]
fn several_kinds_are_copied_at_once_and_each_is_read_by_its_kind() {
    let mut app = app("both");
    app.click(Role::Button, "Copy Both");
    let data = app.clipboard().expect("copied");
    assert_eq!(data.kinds(), [DataKind::Text, DataKind::Image]);
    assert_eq!(data.as_image(), Some(&[0x89, b'P', b'N', b'G'][..]));
}

#[test]
fn paste_is_dimmed_with_dukuis_reason_when_nothing_on_the_clipboard_fits() {
    let mut app = app("note");
    assert!(!app.find(Role::Button, "Paste").is_enabled());
    let refusal = catch_unwind(AssertUnwindSafe(|| app.run(NoteCommand::Paste)))
        .expect_err("a dimmed Paste is not run");
    let refusal = refusal.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(
        refusal.ends_with("There is nothing on the clipboard that can be pasted here."),
        "{refusal}"
    );
    app.set_clipboard(&ClipboardData::image(vec![1]));
    assert!(!app.find(Role::Button, "Paste").is_enabled());
    app.set_clipboard(&ClipboardData::text("fits"));
    assert!(app.find(Role::Button, "Paste").is_enabled());
    app.set_clipboard(&ClipboardData::text("fits").and(ClipboardData::image(vec![1])));
    assert!(app.find(Role::Button, "Paste").is_enabled());
}
