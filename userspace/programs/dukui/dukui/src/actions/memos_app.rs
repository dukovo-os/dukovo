// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A small app of memos that the tests of clients' calls call: a model
//! with a command for each way a call goes and queries that answer at once,
//! later and not at all, a page that shows the memos, and on it two lists
//! that take the same command.

use std::collections::BTreeMap;
use std::sync::Arc;

use dukui_actions_protocol::Arguments;
use serde_json::Value;
use tokio::sync::Notify;

use crate::app::Folders;
use crate::element::{Element, IntoElement as _};
use crate::ids::Address;
use crate::part::part;
use crate::rng::Rng;
use crate::runtime::Runtime;
use crate::window::Window;
use crate::{
    ActsOn, App, CommandArg, CommandState, Commands, Component, Cx, Declare, DesktopAct, Later,
    Model, ModelCx, Names, Part, Shared, Stricter, Text, Url, col, list, queries, text,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, CommandArg)]
pub(crate) struct MemoId(pub(crate) u32);

/// The arguments `value` holds.
pub(crate) fn arguments(value: Value) -> Arguments {
    match value {
        Value::Object(arguments) => arguments,
        other => panic!("{other} is no record"),
    }
}

/// Where the memos' help is.
pub(crate) const HELP: &str = "https://memos.example.org/help";

/// The app's memos, by their IDs.
pub(crate) struct Memos {
    pub(crate) titles: BTreeMap<MemoId, String>,
    ready: bool,
    /// Opens for the tasks that wait.
    gate: Arc<Notify>,
}

impl Memos {
    fn new(ready: bool) -> Memos {
        let titles = [(MemoId(1), "Plans".to_owned()), (MemoId(2), "Bread".to_owned())];
        Memos { titles: titles.into(), ready, gate: Arc::default() }
    }

    /// Lets one task that waits go on, now or when it comes to wait.
    pub(crate) fn open_gate() {
        Shared::<Memos>::of_app().get().gate.notify_one();
    }

    pub(crate) fn title(memo: u32) -> Option<String> {
        Shared::<Memos>::of_app().get().titles.get(&MemoId(memo)).cloned()
    }

    pub(crate) fn address() -> Address {
        Address::Model(Shared::<Memos>::of_app().id())
    }
}

#[derive(Commands)]
#[commands(model = Memos, prefix = "memo")]
pub(crate) enum MemoCommand {
    /// Gives a memo another title.
    Rename { memo: MemoId, title: String },
    /// Removes a memo.
    Remove { memo: MemoId },
    /// Removes one memo and names no other.
    RemoveNext { after: MemoId },
    /// Makes a memo, and returns its number.
    #[command(returns = u32)]
    New { title: String },
    #[command(internal)]
    Load,
    /// Fails after it changed a title.
    Break,
    /// Sets the size of the words.
    #[command(range = 0..=100)]
    Size {
        #[value]
        points: u32,
    },
    /// Opens the memos' help on the web.
    #[command(uses("link.open"))]
    Help,
    /// Is for the person alone.
    #[command(not_scriptable)]
    Locked,
    /// Is set by someone else.
    Policy,
    /// Forwards a command that the post refuses.
    Mail,
    /// Has the post send a memo.
    Share { memo: MemoId },
    /// Files a memo, and has the post empty its tray, for which the person
    /// is asked.
    File { memo: MemoId },
    /// Imports a memo in a task that waits at the gate.
    #[command(long)]
    Import,
    #[command(internal)]
    Imported,
    /// Replies once a task has passed the gate.
    #[command(returns = u32)]
    Fetch,
    #[command(internal)]
    Fetched,
    /// Stops the import.
    #[command(internal)]
    Stop,
    /// Shows the memos on a page of their own.
    #[command(view)]
    Show,
}

impl Model for Memos {
    type Command = MemoCommand;

    fn ready(&self) -> bool {
        self.ready
    }

    fn declare(d: &mut Declare<Memos>) {
        d.reports_touched().names::<MemoId>().queries();
    }

    fn command_state(&self, command: &MemoCommand) -> CommandState {
        match command {
            MemoCommand::Rename { memo, .. }
            | MemoCommand::Remove { memo }
            | MemoCommand::Share { memo }
            | MemoCommand::File { memo }
                if !self.titles.contains_key(memo) =>
            {
                CommandState::gone(Text::data("That memo is gone."))
            }
            MemoCommand::Policy => {
                CommandState::unavailable(Text::data("Someone else set this.")).managed()
            }
            _ => CommandState::available(),
        }
    }

    /// A memo that is to be a diary is always asked about, and one that is to
    /// be in front has the desktop show a window.
    fn acts_on(&self, command: &MemoCommand, on: &mut ActsOn) {
        if let MemoCommand::Rename { title, memo } = command
            && title == "Front"
        {
            on.act(DesktopAct::Show { window: memo.0.into() });
        }
        if let MemoCommand::Rename { title, .. } = command
            && title == "Diary"
        {
            on.stricter(Stricter::AlwaysAsked);
            on.stricter(Stricter::Reads);
        }
    }

    /// The first memo is a private one.
    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn) {
        if query == "memo.titles" && arguments.get("from").is_some_and(|from| from == 1) {
            on.stricter(Stricter::Reads);
        }
    }

    fn run(&mut self, command: MemoCommand, cx: &mut ModelCx<Memos>) {
        match command {
            MemoCommand::Rename { memo, title } => {
                // The serial it had for the desktop stands behind the title.
                let title =
                    cx.may_act().map_or(title.clone(), |serial| format!("{title} {serial}"));
                let before = self.titles.insert(memo, title).unwrap_or_default();
                cx.touched(memo);
                cx.undo(MemoCommand::Rename { memo, title: before });
            }
            MemoCommand::Remove { memo } => {
                self.titles.remove(&memo);
                cx.removed(memo);
            }
            MemoCommand::RemoveNext { after } => {
                let next = MemoId(after.0 + 1);
                self.titles.remove(&next);
                cx.removed(next);
            }
            MemoCommand::New { title } => {
                self.titles.insert(MemoId(3), title);
                cx.touched(MemoId(3));
                cx.reply(3_u32);
            }
            MemoCommand::Load => self.ready = true,
            MemoCommand::Break => {
                cx.fail(Text::data("The disk is full."));
            }
            MemoCommand::Mail => {
                cx.send(&Shared::<Post>::of_app(), PostCommand::Send);
            }
            MemoCommand::Share { memo } => {
                cx.sending_from(&Shared::<Memos>::of_app(), &memo);
                cx.send(&Shared::<Post>::of_app(), PostCommand::Deliver);
            }
            MemoCommand::File { memo } => {
                self.titles.entry(memo).or_default().push_str(" (filed)");
                cx.touched(memo);
                cx.send(&Shared::<Post>::of_app(), PostCommand::EmptyTray);
            }
            MemoCommand::Help => {
                cx.open_url(&Url::parse(HELP).unwrap());
            }
            MemoCommand::Import => {
                let gate = Arc::clone(&self.gate);
                cx.progress(0.25, Text::data("Opening"));
                cx.spawn_with_progress(
                    move |progress| async move {
                        gate.notified().await;
                        progress.report(0.5, Text::data("Reading"));
                        gate.notified().await;
                    },
                    |()| MemoCommand::Imported,
                )
                .replacing("import");
            }
            MemoCommand::Imported => {
                self.titles.insert(MemoId(9), "Imported".to_owned());
                cx.touched(MemoId(9));
            }
            MemoCommand::Fetch => {
                let gate = Arc::clone(&self.gate);
                cx.spawn(async move { gate.notified().await }, |()| MemoCommand::Fetched);
            }
            MemoCommand::Fetched => cx.reply(7_u32),
            MemoCommand::Stop => {
                cx.cancel_with("import", Text::data("The disk is gone."));
            }
            MemoCommand::Show => {
                cx.open_window(Window::new(Page::new(2)));
            }
            MemoCommand::Size { .. } | MemoCommand::Locked | MemoCommand::Policy => {}
        }
    }
}

impl Names<MemoId> for Memos {
    fn name(&self, memo: &MemoId) -> Option<Text> {
        self.titles.get(memo).map(|title| Text::data(title))
    }
}

// Methods as an app writes them, whatever each reads.
#[allow(clippy::unused_self)]
#[queries]
impl Memos {
    /// The titles, from a memo on.
    fn titles(&self, #[arg(choices = starts)] from: Option<u32>) -> Vec<String> {
        let from = from.unwrap_or(0);
        self.titles.range(MemoId(from)..).map(|(_, title)| title.clone()).collect()
    }

    /// The numbers a list of titles can start at.
    fn starts(&self) -> Vec<u32> {
        self.titles.keys().map(|memo| memo.0).collect()
    }

    /// Never has an answer.
    fn titles_failed(&self) -> Result<Vec<String>, Text> {
        Err(Text::data("The memos are locked."))
    }

    /// The titles, once a task has passed the gate.
    fn titles_later(&self, from: Option<u32>) -> Later<Vec<String>> {
        let (gate, titles) = (Arc::clone(&self.gate), self.titles(from));
        Later::spawn(async move {
            gate.notified().await;
            titles
        })
    }

    /// The titles, from a thread that may wait for the disk.
    fn titles_read(&self) -> Later<Vec<String>> {
        let titles = self.titles(None);
        Later::spawn_blocking(move || titles)
    }
}

/// What sends the memos.
pub(crate) struct Post {
    /// How often it did anything.
    pub(crate) ran: u32,
}

#[derive(Commands)]
#[commands(model = Post, prefix = "post")]
pub(crate) enum PostCommand {
    /// Can never run.
    Send,
    /// Sends out of the app.
    #[command(uses("mail.send"))]
    Deliver,
    /// Throws away what was not sent.
    #[command(destructive)]
    EmptyTray,
}

impl Model for Post {
    type Command = PostCommand;

    fn command_state(&self, command: &PostCommand) -> CommandState {
        match command {
            PostCommand::Send => CommandState::unavailable(Text::data("There is no network.")),
            PostCommand::Deliver | PostCommand::EmptyTray => CommandState::available(),
        }
    }

    fn acts_on(&self, command: &PostCommand, on: &mut ActsOn) {
        // The memo that was made last is in the tray.
        if let (PostCommand::EmptyTray, Some(memo)) = (command, Memos::title(3)) {
            for line in memo.lines() {
                on.text(Text::data("Line"), Text::data(line));
            }
        }
    }

    fn run(&mut self, _command: PostCommand, _cx: &mut ModelCx<Post>) {
        self.ran += 1;
    }
}

/// A list on the page, of the memos' titles.
pub(crate) struct Board {
    memos: Shared<Memos>,
    pub(crate) sorted: u32,
}

#[derive(Commands)]
#[commands(component = Board, prefix = "board")]
pub(crate) enum BoardCommand {
    /// Sorts the list.
    #[command(view)]
    Sort,
}

impl Component for Board {
    type Command = BoardCommand;

    fn view(&self) -> Element<BoardCommand> {
        let titles =
            |board: &Board| -> Vec<MemoId> { board.memos.get().titles.keys().copied().collect() };
        let rows = list(titles, |board: &Board, memo: &MemoId| {
            text(board.memos.get().titles.get(memo).cloned().unwrap_or_default())
        });
        col![text(format!("{} memos", self.memos.get().titles.len())), rows]
    }

    fn run(&mut self, BoardCommand::Sort: BoardCommand, _cx: &mut Cx<Board>) {
        self.sorted += 1;
    }
}

/// The app's window.
pub(crate) struct Page {
    pub(crate) boards: Vec<Part<Board>>,
    pub(crate) zoom: u32,
}

impl Page {
    /// A page with so many lists.
    pub(crate) fn new(boards: usize) -> Page {
        let board = |_| Part::new(Board { memos: Shared::of_app(), sorted: 0 });
        Page { boards: (0..boards).map(board).collect(), zoom: 0 }
    }
}

#[derive(Commands)]
#[commands(component = Page, prefix = "page")]
pub(crate) enum PageCommand {
    /// Makes the page larger.
    #[command(view)]
    Zoom,
}

impl Component for Page {
    type Command = PageCommand;

    fn view(&self) -> Element<PageCommand> {
        let boards = (0..self.boards.len()).map(|at| {
            part(&self.boards[at], move |page: &mut Page| page.boards.get_mut(at)).key(at)
        });
        col![text(format!("{}", self.zoom)), crate::wrap(boards)]
    }

    fn run(&mut self, PageCommand::Zoom: PageCommand, _cx: &mut Cx<Page>) {
        self.zoom += 1;
    }
}

/// The app's runtime, whose memos are `ready` or have yet to load.
pub(crate) fn started(ready: bool) -> Runtime {
    started_in(ready, Folders::nowhere())
}

/// The same, whose files are in `folders`.
pub(crate) fn started_in(ready: bool, folders: Folders) -> Runtime {
    let now = "2026-12-12T11:32:00Z".parse().unwrap();
    let app = App::new("org.dukovo.test").model(Memos::new(ready)).model(Post { ran: 0 });
    app.start(Box::new(move || now), Rng::seeded(1), folders)
}

/// The memos' app with its page, for a test on screen.
pub(crate) fn on_screen() -> App {
    let app = App::new("org.dukovo.test").model(Memos::new(true)).model(Post { ran: 0 });
    app.window(|| Window::new(Page::new(1)))
}
