// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `sample` mode: an app of notes, `org.example.notes`, with everything
//! an AI client can call (ADR 1045), for the boot test `dukui-actions`. The
//! test puts this program in a bundle whose manifest the bundle build makes
//! from the `commands/` folder and `skills/` beside this file's crate, so
//! the app is held to the rules any app is held to.
//!
//! `dukui-test sample [LINK]` runs the app. Its notes are kept in
//! `notes.toml`, a file that reports keys, so that what a client changed
//! stays marked across a restart. Its window lists them. The links are how
//! a person, or a test in their terminal, asks for what a key would:
//! `notes://send/3` puts the note 3 in the outbox, `notes://private` opens a
//! private window and `notes://close` closes the window. The outbox sends
//! from a timer and asks [`dukui::outbound::outbound`] first, so a note that
//! a client changed waits for the person's card. Nothing leaves the machine:
//! the check is all that the app does of a send.
//!
//! It says one line on its standard output for each thing a test waits for.

use std::time::Duration;

use dukui::{
    App, CommandArg, CommandState, Commands, Component, Cx, Declare, Element, IntoElement, Model,
    ModelCx, Names, Opened, Origin, Prompt, QueryValue, Shared, Stored, Subscriptions, Text, Url,
    Window, button, col, every, prompts, queries, subscriptions, t, text,
};

/// The app ID, which is the bundle's.
pub const ID: &str = "org.example.notes";

/// How long the notes take to load, so that a call that starts the app has
/// to wait for them.
const LOADS_IN: Duration = Duration::from_secs(2);

/// How often the outbox looks for something to send.
const SENDS_EVERY: Duration = Duration::from_secs(2);

/// Where the outbox says it sends. No request is made.
const SERVER: &str = "https://example.org/notes";

/// How many notes a client's `note.new` may bring the app to, so that no
/// client fills the person's file without end.
const NOTES_MOST: usize = 100;

/// How many messages wait in the outbox, more than a test or a person at
/// the keyboard adds before the timer takes them.
const WAITING_MOST: usize = 100;

/// Runs the app until its last window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    app().launch().map_err(|error| error.to_string())
}

fn app() -> App {
    App::new(ID)
        .stored::<Notes>()
        .model(Outbox::default())
        .window(|| ListPage::new(false))
        .on_open(ListCommand::Opened)
}

/// Says one line, which the test's relay passes on to the system's log.
fn say(line: &str) {
    println!("{line}");
    #[cfg(test)]
    tests::SAID.with_borrow_mut(|said| said.push(line.to_owned()));
}

/// Who began the chain, as the lines name them.
fn by(origin: &Origin) -> String {
    match origin {
        Origin::Client(name) => name.name().to_owned(),
        Origin::Person => "the person".to_owned(),
        _ => "the app".to_owned(),
    }
}

/// The key of a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, CommandArg)]
pub struct NoteId(pub u32);

/// A note.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub struct Note {
    id: u32,
    title: String,
    text: String,
    pinned: bool,
    archived: bool,
}

/// The notes, kept in `notes.toml`.
#[derive(Stored, Clone, Debug, PartialEq)]
#[stored(name = "notes")]
pub struct Notes {
    notes: Vec<Note>,
    /// Whether they are loaded: no call reaches them before.
    #[stored(skip)]
    loaded: bool,
    /// How many commands of each name ran, which the lines end with.
    #[stored(skip)]
    ran: Vec<(&'static str, u32)>,
}

/// The notes the app starts with, whose numbers count from 1. There are as
/// many as the test has steps that need one no client changed: the ID of a
/// note that a client changed carries data, so naming it asks the person.
const BEGINS_WITH: [(&str, &str); 7] = [
    ("Groceries", "Milk and bread"),
    ("Trip", "Train at nine"),
    ("Garden", "Water the roses"),
    ("Books", "Back by Friday"),
    ("Birthdays", "Ann in May"),
    ("Recipes", "Soup for six"),
    ("Repairs", "The kitchen lamp"),
];

impl Default for Notes {
    fn default() -> Notes {
        let note = |(id, (title, text)): (u32, (&str, &str))| Note {
            id,
            title: title.to_owned(),
            text: text.to_owned(),
            pinned: false,
            archived: false,
        };
        let notes = (1..).zip(BEGINS_WITH).map(note).collect();
        Notes { notes, loaded: false, ran: Vec::new() }
    }
}

impl Notes {
    fn note(&self, id: NoteId) -> Option<&Note> {
        self.notes.iter().find(|note| note.id == id.0)
    }

    fn note_mut(&mut self, id: NoteId) -> Option<&mut Note> {
        self.notes.iter_mut().find(|note| note.id == id.0)
    }

    /// How often `name` ran, this run among them.
    fn count(&mut self, name: &'static str) -> u32 {
        if let Some((_, count)) = self.ran.iter_mut().find(|(had, _)| *had == name) {
            *count += 1;
            return *count;
        }
        self.ran.push((name, 1));
        1
    }
}

/// What the notes do.
#[derive(Commands)]
#[commands(model = Notes, prefix = "note")]
pub enum NoteCommand {
    /// Pins or unpins a note.
    #[command(local)]
    SetPinned {
        /// The note.
        note: NoteId,
        /// Whether it is pinned.
        pinned: bool,
    },
    /// Archives a note, or takes it back.
    #[command(local)]
    Archive {
        /// The note.
        note: NoteId,
        /// Whether it is archived.
        archived: bool,
    },
    /// Makes a note, and answers with its ID.
    #[command(returns = u32, local)]
    New {
        /// The note's title.
        title: String,
    },
    /// Sends a message to someone.
    #[command(uses("network.outbound"))]
    Send {
        /// Whom it is for.
        to: String,
        /// What it says.
        text: String,
    },
    /// Exports the notes, which takes until it is canceled.
    #[command(long, local)]
    Export,
    /// Publishes a note, which the person is asked about each time.
    #[command(always_ask, local)]
    Publish {
        /// The note.
        note: NoteId,
    },
    /// Deletes a note.
    #[command(destructive, local)]
    Delete {
        /// The note.
        note: NoteId,
    },
    /// Removes every note.
    #[command(confirm, local)]
    Wipe,
    /// Backs the notes up. It declares nothing that it uses, so what it has
    /// sent is refused.
    Backup,
    /// Locks the notes, which only the person may do.
    #[command(not_scriptable, local)]
    Lock,
    /// The notes are loaded.
    #[command(internal)]
    Loaded,
    /// The export is over.
    #[command(internal)]
    Exported,
}

/// Says that the export was given up, when its task is dropped.
struct Canceled;

impl Drop for Canceled {
    fn drop(&mut self) {
        say("cancels note.export");
    }
}

impl Model for Notes {
    type Command = NoteCommand;

    fn declare(d: &mut Declare<Notes>) {
        d.reports_touched().names::<NoteId>().queries().prompts();
    }

    fn start(&self, cx: &mut ModelCx<Notes>) {
        cx.spawn_blocking(|| std::thread::sleep(LOADS_IN), |()| NoteCommand::Loaded);
    }

    fn ready(&self) -> bool {
        self.loaded
    }

    fn command_state(&self, command: &NoteCommand) -> CommandState {
        match command {
            NoteCommand::SetPinned { note, .. }
            | NoteCommand::Archive { note, .. }
            | NoteCommand::Publish { note }
            | NoteCommand::Delete { note }
                if self.note(*note).is_none() =>
            {
                CommandState::gone(t!("sample-gone"))
            }
            NoteCommand::New { .. } if self.notes.len() >= NOTES_MOST => {
                CommandState::unavailable(t!("sample-full"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: NoteCommand, cx: &mut ModelCx<Notes>) {
        let who = by(cx.origin());
        match command {
            NoteCommand::SetPinned { note, pinned } => {
                let count = self.count("note.set-pinned");
                say(&format!("runs note.set-pinned for {who}, {count}"));
                let Some(had) = self.note_mut(note) else { return };
                let before = std::mem::replace(&mut had.pinned, pinned);
                cx.touched(note);
                cx.undo(NoteCommand::SetPinned { note, pinned: before });
            }
            NoteCommand::Archive { note, archived } => {
                let Some(had) = self.note_mut(note) else { return };
                let before = std::mem::replace(&mut had.archived, archived);
                cx.touched(note);
                cx.undo(NoteCommand::Archive { note, archived: before });
            }
            NoteCommand::New { title } => {
                let id = self.notes.iter().map(|note| note.id).max().unwrap_or(0) + 1;
                self.notes.push(Note { id, title, ..Note::default() });
                cx.touched(NoteId(id));
                cx.reply(id);
            }
            NoteCommand::Send { to, text } => {
                let outbox = Shared::<Outbox>::of_app();
                cx.send(&outbox, OutboxCommand::Queue { note: None, to, text });
            }
            NoteCommand::Export => {
                say(&format!("exports as process {}", std::process::id()));
                cx.spawn_with_progress(
                    |progress| async move {
                        let _canceled = Canceled;
                        progress.report(0.5, t!("sample-halfway"));
                        std::future::pending::<()>().await;
                    },
                    |()| NoteCommand::Exported,
                );
            }
            NoteCommand::Publish { note } => say(&format!("publishes note {} for {who}", note.0)),
            NoteCommand::Delete { note } => {
                self.notes.retain(|had| had.id != note.0);
                cx.removed(note);
            }
            NoteCommand::Wipe => {
                for note in std::mem::take(&mut self.notes) {
                    cx.removed(NoteId(note.id));
                }
            }
            NoteCommand::Backup => {
                say(&format!("backs up for {who}"));
                cx.send(&Shared::<Outbox>::of_app(), OutboxCommand::Deliver);
            }
            NoteCommand::Loaded => {
                self.loaded = true;
                say("loaded");
            }
            NoteCommand::Lock | NoteCommand::Exported => {}
        }
    }
}

impl Names<NoteId> for Notes {
    fn name(&self, id: &NoteId) -> Option<Text> {
        self.note(*id).map(|note| Text::data(&note.title))
    }
}

/// A note as the list of them has it.
#[derive(QueryValue)]
pub struct Listed {
    /// The note.
    id: NoteId,
    /// Its title.
    title: String,
    /// Whether it is pinned.
    pinned: bool,
}

/// A note's title and words.
#[derive(QueryValue)]
pub struct Read {
    /// Its title.
    title: String,
    /// What it says.
    text: String,
}

#[queries]
impl Notes {
    /// The notes, by ID and title.
    #[query(local)]
    fn list(&self) -> Vec<Listed> {
        say("answers note.list");
        let listed = |note: &Note| Listed {
            id: NoteId(note.id),
            title: note.title.clone(),
            pinned: note.pinned,
        };
        self.notes.iter().map(listed).collect()
    }

    /// The title of a note.
    #[query(local)]
    fn title(&self, note: NoteId) -> Result<String, Text> {
        let note = self.note(note).ok_or_else(|| t!("sample-gone"))?;
        Ok(note.title.clone())
    }

    /// What a note says.
    #[query(sensitive, local)]
    fn read(&self, note: NoteId) -> Result<Read, Text> {
        let note = self.note(note).ok_or_else(|| t!("sample-gone"))?;
        say("answers note.read");
        Ok(Read { title: note.title.clone(), text: note.text.clone() })
    }
}

#[prompts]
impl Notes {
    /// Asks for a summary of a note.
    #[expect(clippy::unused_self, reason = "`#[prompts]` asks the model for its prompts")]
    fn summarize(&self, note: NoteId) -> Prompt {
        say(&format!("says the prompt of note {}", note.0));
        Prompt::new()
    }
}

/// The messages that wait to be sent.
#[derive(Default)]
pub struct Outbox {
    /// At most [`WAITING_MOST`], the oldest first.
    waiting: Vec<Message>,
    /// Whether one is on its way.
    sending: bool,
}

/// A message that waits.
#[derive(Clone, Debug)]
struct Message {
    /// The note it sends, whose marks then hold it, or none for words that
    /// were handed over as they are.
    note: Option<NoteId>,
    text: String,
}

/// What the outbox does.
#[derive(Commands)]
#[commands(model = Outbox, prefix = "outbox")]
pub enum OutboxCommand {
    /// Puts a message in the outbox.
    #[command(internal)]
    Queue { note: Option<u32>, to: String, text: String },
    /// Sends the oldest message.
    #[command(internal, uses("network.outbound"))]
    Flush,
    /// Sends everything at once.
    #[command(internal, uses("network.outbound"))]
    Deliver,
    /// The oldest message was sent, or may not be.
    #[command(internal)]
    Sent {
        /// Why it was not.
        refused: Option<String>,
    },
}

impl Model for Outbox {
    type Command = OutboxCommand;

    fn subscriptions(&self) -> Subscriptions<OutboxCommand> {
        let waits = !self.sending && !self.waiting.is_empty();
        subscriptions![waits.then(|| every(SENDS_EVERY, |_| OutboxCommand::Flush).in_background())]
    }

    fn run(&mut self, command: OutboxCommand, cx: &mut ModelCx<Outbox>) {
        match command {
            OutboxCommand::Queue { note, to, text } => {
                if self.waiting.len() < WAITING_MOST {
                    say(&format!("queues a message for {to}"));
                    self.waiting.push(Message { note: note.map(NoteId), text });
                }
            }
            OutboxCommand::Flush => {
                if self.sending {
                    return;
                }
                let Some(message) = self.waiting.first() else { return };
                if let Some(note) = message.note {
                    cx.sending_from(&Shared::<Notes>::of_app(), &note);
                }
                self.sending = true;
                cx.spawn(
                    async move {
                        let url: Url = SERVER.parse().map_err(|_| "no address".to_owned())?;
                        dukui::outbound::outbound(&url).await.map_err(|refused| refused.to_string())
                    },
                    |sent: Result<(), String>| OutboxCommand::Sent { refused: sent.err() },
                );
            }
            OutboxCommand::Sent { refused } => {
                self.sending = false;
                if self.waiting.is_empty() {
                    return;
                }
                let message = self.waiting.remove(0);
                match refused {
                    None => say(&format!("sends {}", message.text)),
                    Some(why) => say(&format!("does not send {}: {why}", message.text)),
                }
            }
            // Only what `note.backup` sets going reaches it, which is
            // refused before it runs.
            OutboxCommand::Deliver => say("delivers"),
        }
    }
}

/// The app's window: the list of notes.
pub struct ListPage {
    notes: Shared<Notes>,
    /// Whether no client reaches this window.
    private: bool,
    /// The note the window shows.
    shown: NoteId,
}

impl ListPage {
    fn new(private: bool) -> ListPage {
        say(if private { "opens a private window" } else { "opens a window" });
        ListPage { notes: Shared::of_app(), private, shown: NoteId(1) }
    }

    /// The words for this window in a line.
    fn which(&self) -> &'static str {
        if self.private { "private" } else { "list" }
    }
}

/// What the window does.
#[derive(Commands)]
#[commands(component = ListPage, prefix = "list")]
pub enum ListCommand {
    /// Sorts the list.
    #[command(view, local)]
    Sort,
    /// Shows a note.
    #[command(view, local)]
    Show {
        /// The note.
        note: NoteId,
    },
    /// Pins the note that is shown, though it says it only changes the view.
    #[command(view, local)]
    PinShown,
    /// Publishes the note that is shown.
    #[command(local)]
    PublishShown,
    /// Deletes the note that is shown.
    #[command(local)]
    DeleteShown,
    /// Removes every note.
    #[command(local)]
    WipeShown,
    /// Locks the notes.
    #[command(local)]
    LockShown,
    /// What the program was started with, now or again.
    #[command(internal)]
    Opened(Opened),
}

impl Component for ListPage {
    type Command = ListCommand;

    fn view(&self) -> Element<ListCommand> {
        let titles: Vec<String> =
            self.notes.get().notes.iter().map(|note| note.title.clone()).collect();
        let shown = self.notes.get().note(self.shown).map(|note| note.title.clone());
        col![
            text(Text::data(&format!("The {} window", self.which()))),
            text(Text::data(&titles.join(", "))),
            text(Text::data(&format!("Shows {}", shown.unwrap_or_default()))),
            button(ListCommand::Sort),
        ]
        .into_element()
    }

    fn run(&mut self, command: ListCommand, cx: &mut Cx<ListPage>) {
        let notes = Shared::<Notes>::of_app();
        let note = self.shown;
        match command {
            ListCommand::Sort => say(&format!("sorts the {} window", self.which())),
            ListCommand::Show { note } => {
                self.shown = note;
                if let Some(title) = self.notes.get().note(note).map(|note| note.title.clone()) {
                    say(&format!("shows {title}"));
                }
            }
            ListCommand::PinShown => {
                cx.send(&notes, NoteCommand::SetPinned { note, pinned: true });
            }
            ListCommand::PublishShown => {
                say(&format!("publishes what the {} window shows", self.which()));
                cx.send(&notes, NoteCommand::Publish { note });
            }
            ListCommand::DeleteShown => {
                cx.send(&notes, NoteCommand::Delete { note });
            }
            ListCommand::WipeShown => {
                cx.send(&notes, NoteCommand::Wipe);
            }
            ListCommand::LockShown => {
                cx.send(&notes, NoteCommand::Lock);
            }
            ListCommand::Opened(opened) => {
                for link in opened.links() {
                    self.open_link(&link.to_string(), cx);
                }
            }
        }
    }
}

impl ListPage {
    fn open_link(&mut self, link: &str, cx: &mut Cx<ListPage>) {
        if let Some(note) = link.strip_prefix("notes://send/").and_then(|note| note.parse().ok()) {
            let Some(text) = self.notes.get().note(NoteId(note)).map(|note| note.text.clone())
            else {
                return;
            };
            let outbox = Shared::<Outbox>::of_app();
            let to = "Bo".to_owned();
            cx.send(&outbox, OutboxCommand::Queue { note: Some(note), to, text });
            return;
        }
        match link {
            "notes://private" => {
                cx.open_window(Window::new(ListPage::new(true)).private());
            }
            "notes://close" => cx.close_window(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use dukui::Origin;
    use dukui::testing::{Answer, TestApp, json};

    use super::*;

    thread_local! {
        /// The lines the app said on this thread.
        pub(super) static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn said() -> Vec<String> {
        SAID.with_borrow_mut(std::mem::take)
    }

    /// The app, its notes loaded.
    fn started() -> TestApp {
        said();
        let mut test = TestApp::new(app());
        test.settle();
        test
    }

    fn follow(test: &mut TestApp, link: &str) {
        test.open_link(link, Origin::Person);
        test.settle();
    }

    #[test]
    fn the_notes_are_ready_only_once_they_are_loaded() {
        assert!(!Notes::default().ready());
        let mut test = started();
        assert_eq!(test.stored::<Notes>().notes.len(), BEGINS_WITH.len());
        assert!(said().contains(&"loaded".to_owned()));
    }

    #[test]
    fn a_pinned_note_is_kept_and_can_be_unpinned_by_undo() {
        let mut test = started();
        test.run(NoteCommand::SetPinned { note: NoteId(1), pinned: true });
        assert!(test.stored::<Notes>().notes[0].pinned);
        assert!(said().contains(&"runs note.set-pinned for the person, 1".to_owned()));
        assert_eq!(test.undo_names().len(), 1);
    }

    #[test]
    fn a_new_note_takes_the_next_number_and_there_is_an_end_to_them() {
        let mut test = started();
        test.run(NoteCommand::New { title: "Bread".to_owned() });
        assert_eq!(test.stored::<Notes>().notes.last().map(|note| note.id), Some(8));
        let full =
            Notes { notes: vec![Note::default(); NOTES_MOST], loaded: true, ran: Vec::new() };
        let new = NoteCommand::New { title: String::new() };
        assert!(!full.command_state(&new).is_available());
    }

    #[test]
    fn the_outbox_sends_the_note_of_a_link_from_its_timer() {
        let mut test = started();
        follow(&mut test, "notes://send/1");
        test.advance(SENDS_EVERY);
        test.settle();
        assert_eq!(test.cards(), []);
        let said = said();
        assert!(said.contains(&"queues a message for Bo".to_owned()), "{said:?}");
        assert!(said.contains(&"sends Milk and bread".to_owned()), "{said:?}");
    }

    #[test]
    fn a_client_s_change_marks_the_one_note_and_what_it_sends_marks_none() {
        let mut test = started();
        test.mcp_call("note.set-pinned", json!({"note": 2, "pinned": true}));
        test.answer_card(Answer::Allow);
        test.mcp_call("note.send", json!({"to": "bo", "text": "first"}));
        test.answer_card(Answer::Allow);
        let marks = test.marks::<Notes>();
        let marks: Vec<_> =
            marks.iter().map(|mark| (mark.key.as_deref(), mark.first.as_str())).collect();
        assert_eq!(marks, [(Some("2"), "note.set-pinned")]);

        // The outbox sends the client's words, which were on the card of its
        // command, and a note that no client changed, with no other card.
        follow(&mut test, "notes://send/3");
        test.advance(SENDS_EVERY * 2);
        assert_eq!(test.cards().len(), 2);
        let said = said();
        assert!(said.contains(&"sends first".to_owned()), "{said:?}");
        assert!(said.contains(&"sends Water the roses".to_owned()), "{said:?}");
    }

    #[test]
    fn a_client_hears_in_english_why_the_app_does_not_do_it() {
        let mut test = started();
        let gone = test.mcp_call("note.publish", json!({"note": 99}));
        test.settle();
        assert_eq!(gone.result().text(), "That note is gone.");
    }

    #[test]
    fn a_client_s_command_for_the_window_acts_on_what_the_window_shows() {
        let mut test = started();
        let call = test.mcp_call("list.show", json!({"note": 3}));
        assert!(call.result().is_ok(), "{}", call.result().text());
        assert!(said().contains(&"shows Garden".to_owned()));
    }

    #[test]
    fn a_link_opens_a_private_window_and_another_closes_the_window_in_front() {
        let mut test = started();
        follow(&mut test, "notes://private");
        assert_eq!(test.windows(), 2);
        assert!(said().contains(&"opens a private window".to_owned()));
        follow(&mut test, "notes://close");
        assert_eq!(test.windows(), 1);
    }

    #[test]
    fn a_note_the_window_shows_is_the_one_its_commands_act_on() {
        let mut test = started();
        test.run(ListCommand::Show { note: NoteId(2) });
        test.run(ListCommand::PublishShown);
        let said = said();
        assert!(said.contains(&"shows Trip".to_owned()), "{said:?}");
        assert!(said.contains(&"publishes note 2 for the person".to_owned()), "{said:?}");
    }
}
