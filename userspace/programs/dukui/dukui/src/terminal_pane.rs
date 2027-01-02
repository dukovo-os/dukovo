// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's Terminal in a place of the app's window (ADR 1476,
//! dukovo-terminal-pane(7)).
//!
//! It is the person's own Terminal, with their shell, their keys and their
//! colors, which the window server shows in the place that the app keeps for
//! it, under a title bar of the system's. The app says which folder it starts
//! in and where it stands. It never learns what shows there, and has no way to
//! type: it may put one line at the prompt ([`Cx::put_line`]), which the
//! person reads and runs with Enter.
//!
//! ```
//! use dukui::prelude::*;
//! use dukui::{FileRef, LaidLine, TerminalPane, TerminalState, terminal_pane};
//!
//! #[derive(Commands)]
//! enum Command {
//!     #[command(internal)]
//!     OpenTerminal,
//!     #[command(internal)]
//!     Terminal(TerminalState),
//!     #[command(internal)]
//!     Build,
//!     #[command(internal)]
//!     Line(LaidLine),
//!     #[command(internal)]
//!     LookAgain,
//! }
//!
//! struct Project {
//!     folder: FileRef,
//!     terminal: TerminalPane,
//!     hint: bool,
//! }
//!
//! impl Component for Project {
//!     type Command = Command;
//!
//!     fn view(&self) -> Element<Command> {
//!         let hint = self.hint.then(|| text(Text::verbatim("Type make to build.")));
//!         let buttons = row![button(Command::OpenTerminal), button(Command::Build), hint];
//!         col![buttons, terminal_pane(&self.terminal).on_command_ended(Command::LookAgain)]
//!             .into_element()
//!     }
//!
//!     fn run(&mut self, command: Command, cx: &mut Cx<Self>) {
//!         match command {
//!             Command::OpenTerminal => {
//!                 cx.open_terminal(&self.terminal, &self.folder, Command::Terminal);
//!             }
//!             // The view is built again, and says what stands there.
//!             Command::Terminal(_) => {}
//!             Command::Build => cx.put_line(&self.terminal, "make", Command::Line),
//!             Command::Line(answer) => self.hint = answer != LaidLine::There,
//!             Command::LookAgain => { /* Read the folder again. */ }
//!         }
//!     }
//! }
//! ```
//!
//! [`Cx::open_terminal`] opens it for what the person does, and asks them for
//! the permission `terminal` the first time; the app's manifest names it. An
//! app that lets go of its [`TerminalPane`] ends nothing of the person's: what
//! runs there goes on, in a window of its own. So does what runs there when
//! the app ends.
//!
//! A pane is in one place. Of two [`terminal_pane`]s for one pane the first in
//! the view has the Terminal, and it stays in the window whose command opened
//! it; any other stays empty, and the app's log says so. Where no Terminal
//! shows, ask [`TerminalPane::state`] first, then the app's log, then the
//! window server's (`log desktop windowd`).

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use dukui_platform::terminal_pane::{Answer, Link};

use crate::chain::Chain;
use crate::command::{AnyCommand, Commands};
use crate::cx::UiCall;
use crate::file::FileRef;
use crate::ids::Address;
use crate::{Component, Cx, Text};

mod view;

#[cfg(all(test, feature = "testing"))]
mod tests;

pub(crate) use view::Shown;
pub use view::{TerminalPaneView, terminal_pane};

/// The number the next pane is given. No two of a process have the same.
static NEXT: AtomicU32 = AtomicU32::new(1);

/// A place for the system's Terminal, which the app keeps for as long as it
/// has one: one for each folder that has a Terminal of its own. It has none at
/// first ([`Cx::open_terminal`]), and [`terminal_pane`] shows it.
///
/// Dropping it lets go of the Terminal. What runs in it goes on, in a window
/// of its own.
#[derive(Default)]
pub struct TerminalPane(Rc<Kept>);

/// What the runtime, the element and the app share of a pane.
pub(crate) struct Kept {
    pub(crate) number: u32,
    state: Cell<TerminalState>,
    /// What lets go of it, once the window server has it.
    link: RefCell<Option<Arc<dyn Link>>>,
    /// The app dropped it: one that is still on its way is let go of as it
    /// comes.
    gone: Cell<bool>,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            state: Cell::new(TerminalState::Closed),
            link: RefCell::new(None),
            gone: Cell::new(false),
        }
    }
}

impl Kept {
    pub(crate) fn state(&self) -> TerminalState {
        self.state.get()
    }

    /// It is so from now on. Returns whether it was not.
    pub(crate) fn hold(&self, state: TerminalState) -> bool {
        self.state.replace(state) != state
    }

    /// The window server has it, and `link` lets go of it.
    pub(crate) fn held_by(&self, link: Arc<dyn Link>) {
        *self.link.borrow_mut() = Some(link);
    }

    /// Whether the app dropped it.
    pub(crate) fn is_gone(&self) -> bool {
        self.gone.get()
    }

    /// Nobody has it any more.
    pub(crate) fn let_go(&self) {
        if let Some(link) = self.link.borrow_mut().take() {
            link.let_go();
        }
    }
}

impl TerminalPane {
    /// A pane with no Terminal yet.
    #[must_use]
    pub fn new() -> TerminalPane {
        TerminalPane::default()
    }

    /// What there is of its Terminal. A view that reads it is built again when
    /// it changes.
    #[must_use]
    pub fn state(&self) -> TerminalState {
        self.0.state()
    }

    pub(crate) fn kept(&self) -> &Rc<Kept> {
        &self.0
    }
}

impl Drop for TerminalPane {
    fn drop(&mut self) {
        self.0.gone.set(true);
        self.0.let_go();
    }
}

impl fmt::Debug for TerminalPane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalPane").field("state", &self.state()).finish_non_exhaustive()
    }
}

/// What there is of a pane's Terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TerminalState {
    /// None: the app opened none, its shell ended, or the person closed it.
    /// What runs in one that they closed goes on, and
    /// [`Cx::open_terminal`] shows it again.
    Closed,
    /// It is on its way: the person is asked whether the app may show it, or
    /// it starts.
    Opening,
    /// It is in the app's window, and shows wherever its [`terminal_pane`]
    /// does.
    Open,
    /// The person gave it a window of its own. [`Cx::bring_back`] asks for it
    /// back.
    OwnWindow,
    /// It is in the app's window, and its [`terminal_pane`] is less than 320
    /// points wide or 120 points high, which is too little for one. It shows
    /// once there is more.
    TooSmall,
    /// The person did not allow the app to show one, or its manifest does not
    /// name the permission `terminal`.
    NotAllowed,
    /// There is none, for this reason.
    Cannot(CannotOpen),
}

/// Why there is no Terminal although the app asked for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CannotOpen {
    /// The folder does not open, or is none that a Terminal starts in.
    Folder,
    /// The app has 16 of them, which is the most. One that the person closed
    /// counts, as what ran in it goes on, and one that ended does not.
    TooMany,
    /// The system that the app runs on has no Terminal to show in a window.
    NotHere,
    /// Nothing that the person just did led to it, or another one of the
    /// app's still starts.
    NotNow,
    /// The system could not start it.
    Failed,
}

/// What became of a line that [`Cx::put_line`] put at the prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LaidLine {
    /// It is at the prompt. It has not run: the person reads it and presses
    /// Enter, or does not.
    There,
    /// A command runs there, or the person types.
    Busy,
    /// The shell takes no such line: it is empty, has more than 1,024 bytes,
    /// or more in it than one line of text.
    NotThisLine,
    /// What runs there is no shell that takes a line.
    NotThisShell,
    /// No Terminal shows, a part of it is off the screen, or nothing that the
    /// person just did led to it.
    NotNow,
}

impl TerminalState {
    /// Why no Terminal shows, in a sentence that the app may show. None while
    /// it is open, on its way, or closed.
    #[must_use]
    pub fn reason(self) -> Option<Text> {
        let message = match self {
            TerminalState::Closed | TerminalState::Opening | TerminalState::Open => return None,
            TerminalState::OwnWindow => "dukui-terminal-own-window",
            TerminalState::TooSmall => "dukui-terminal-too-small",
            TerminalState::NotAllowed => "dukui-terminal-not-allowed",
            TerminalState::Cannot(CannotOpen::Folder) => "dukui-terminal-no-folder",
            TerminalState::Cannot(CannotOpen::TooMany) => "dukui-terminal-too-many",
            TerminalState::Cannot(CannotOpen::NotHere) => "dukui-terminal-not-here",
            TerminalState::Cannot(CannotOpen::NotNow) => "dukui-terminal-not-now",
            TerminalState::Cannot(CannotOpen::Failed) => "dukui-terminal-failed",
        };
        Some(Text::message(message))
    }

    /// Whether there is a Terminal, wherever it shows.
    pub(crate) fn has_one(self) -> bool {
        matches!(self, TerminalState::Open | TerminalState::TooSmall | TerminalState::OwnWindow)
    }
}

impl LaidLine {
    /// What the window server's `answer` is to the app.
    pub(crate) fn of(answer: Answer) -> LaidLine {
        match answer {
            Answer::There => LaidLine::There,
            Answer::Busy => LaidLine::Busy,
            Answer::NotThisLine => LaidLine::NotThisLine,
            Answer::NotThisShell => LaidLine::NotThisShell,
            Answer::NotNow => LaidLine::NotNow,
        }
    }
}

crate::recording::kept::own_variants!(TerminalState {
    Closed,
    Opening,
    Open,
    OwnWindow,
    TooSmall,
    NotAllowed;
    Cannot(why)
});

crate::recording::kept::own_variants!(CannotOpen { Folder, TooMany, NotHere, NotNow, Failed });

crate::recording::kept::own_variants!(LaidLine { There, Busy, NotThisLine, NotThisShell, NotNow });

/// Makes the command that says what there is of a Terminal.
pub(crate) type SaysState = Rc<dyn Fn(TerminalState) -> Box<dyn AnyCommand>>;

/// Makes the command that says what became of a line.
pub(crate) type SaysLine = Box<dyn FnOnce(LaidLine) -> Box<dyn AnyCommand>>;

/// What a command asked of a pane.
pub(crate) enum PaneAsk {
    Open(OpenAsk),
    Line(LineAsk),
    Back { pane: Rc<Kept>, chain: Arc<Chain> },
}

/// A Terminal on its way: the pane it is for, its folder, and who hears of it.
pub(crate) struct OpenAsk {
    pub(crate) to: Address,
    pub(crate) chain: Arc<Chain>,
    pub(crate) pane: Rc<Kept>,
    pub(crate) folder: FileRef,
    pub(crate) says: SaysState,
    /// Where the app asks, for what the app's author is told.
    pub(crate) place: &'static std::panic::Location<'static>,
}

/// A line on its way to the prompt of a pane.
pub(crate) struct LineAsk {
    pub(crate) to: Address,
    pub(crate) chain: Arc<Chain>,
    pub(crate) pane: Rc<Kept>,
    pub(crate) line: String,
    pub(crate) says: SaysLine,
}

impl fmt::Debug for PaneAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (what, pane) = match self {
            PaneAsk::Open(ask) => ("Open", ask.pane.number),
            PaneAsk::Line(ask) => ("Line", ask.pane.number),
            PaneAsk::Back { pane, .. } => ("Back", pane.number),
        };
        f.debug_tuple(what).field(&pane).finish()
    }
}

impl<T: Component> Cx<T> {
    /// Opens a Terminal in `folder` in the place of `pane`, and sends the
    /// command that `make` gives for each [`TerminalState`] it is in from then
    /// on. One that is there already stays as it is, in the folder that it is
    /// in, and one that the person closed shows again.
    ///
    /// The first one asks the person for the permission `terminal`, which the
    /// app's manifest names, and opens by itself once they allow it. Only what
    /// the person does opens one: ask from the command of the button or the
    /// key that shows it. Otherwise nobody is asked and the state is
    /// [`CannotOpen::NotNow`], as it is for a command of a client or a web
    /// page, which is told why. Where the system has no Terminal to show in a
    /// window, the state is [`CannotOpen::NotHere`] at once.
    ///
    /// A Terminal shows in the window that this was called in, where the view
    /// has its [`terminal_pane`].
    #[track_caller]
    pub fn open_terminal(
        &mut self,
        pane: &TerminalPane,
        folder: &FileRef,
        make: impl Fn(TerminalState) -> T::Command + 'static,
    ) {
        if self.core.chain.is_outside() {
            self.core.for_the_person("terminal", "dukui-refused-terminal");
        }
        let ask = OpenAsk {
            to: self.core.me,
            chain: Arc::clone(&self.core.chain),
            pane: Rc::clone(pane.kept()),
            folder: folder.clone(),
            says: Rc::new(move |state| boxed(make(state))),
            place: std::panic::Location::caller(),
        };
        self.core.ui.push(UiCall::Pane(Box::new(PaneAsk::Open(ask))));
    }

    /// Puts `line` at the prompt of the Terminal in `pane`, and sends the
    /// command that `make` gives for what became of it. The line does not run:
    /// the person reads it, changes it if they want to, and presses Enter.
    ///
    /// It is for what the person does, as [`Cx::open_terminal`] is: of a
    /// command that they did not begin the answer is [`LaidLine::NotNow`]. A
    /// prompt that they type at, or under which a command runs, takes none
    /// ([`LaidLine::Busy`]). Show the line beside a button that copies it
    /// then.
    pub fn put_line(
        &mut self,
        pane: &TerminalPane,
        line: impl Into<String>,
        make: impl FnOnce(LaidLine) -> T::Command + 'static,
    ) {
        if self.core.chain.is_outside() {
            self.core.for_the_person("terminal", "dukui-refused-terminal");
        }
        let ask = LineAsk {
            to: self.core.me,
            chain: Arc::clone(&self.core.chain),
            pane: Rc::clone(pane.kept()),
            line: line.into(),
            says: Box::new(move |answer| boxed(make(answer))),
        };
        self.core.ui.push(UiCall::Pane(Box::new(PaneAsk::Line(ask))));
    }

    /// Asks for the Terminal of `pane` back in the app's window, to which the
    /// person gave one of its own ([`TerminalState::OwnWindow`]). Its state is
    /// [`TerminalState::Open`] once it is back.
    ///
    /// It is for what the person does, as the button "Bring it back". Without
    /// that, or where there is nothing to bring back, the Terminal stays where
    /// it is, its state stays as it was, and the app's log says why.
    pub fn bring_back(&mut self, pane: &TerminalPane) {
        if self.core.chain.is_outside() {
            self.core.for_the_person("terminal", "dukui-refused-terminal");
        }
        let (pane, chain) = (Rc::clone(pane.kept()), Arc::clone(&self.core.chain));
        self.core.ui.push(UiCall::Pane(Box::new(PaneAsk::Back { pane, chain })));
    }
}

fn boxed<C: Commands>(command: C) -> Box<dyn AnyCommand> {
    Box::new(command)
}
