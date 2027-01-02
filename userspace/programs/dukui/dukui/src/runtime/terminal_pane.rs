// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Terminals that the app asked for in its windows, from
//! `cx.open_terminal` until the app drops the pane. Each asks for the
//! permission where the person was not asked for it yet, then has its folder
//! opened off the UI thread, and then goes to the window server with its
//! window. What that tells of one becomes its state here, which the views read
//! and its component hears. Where a Terminal is refused, the log says why.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use dukui_platform::Waker;
use dukui_platform::terminal_pane::{Link, PANES_MOST, State, Told};

use super::Runtime;
use crate::chain::Chain;
use crate::ids::{Address, InstanceId};
use crate::inspector::record::SystemValue;
use crate::permission::{PermissionKind, PermissionState};
use crate::pool::ask::Ask;
use crate::terminal_pane::{
    CannotOpen, Kept, LaidLine, LineAsk, OpenAsk, PaneAsk, SaysLine, SaysState, TerminalState,
};
use crate::{Origin, Priority, log};

/// The panes of one app.
#[derive(Default)]
pub(crate) struct Terminals {
    /// The panes that the app asked for a Terminal in, by their numbers.
    panes: BTreeMap<u32, Pane>,
    /// What the commands asked, each with its window, until the window takes
    /// it to the window server.
    asks: Vec<(InstanceId, PaneAsk)>,
    /// How many Terminals were asked for, which numbers each opening of a
    /// pane.
    openings: u32,
    /// The folders that are being opened.
    folders: Vec<(InstanceId, OpenAsk, Ask<io::Result<Folder>>)>,
    /// The number of the last line, and those without an answer yet.
    last_line: u32,
    lines: Vec<Line>,
}

/// A line that the window server has, and who hears what became of it.
struct Line {
    pane: u32,
    number: u32,
    to: Address,
    says: SaysLine,
    chain: Arc<Chain>,
}

impl Line {
    fn answer(self, answer: LaidLine, runtime: &mut Runtime) {
        let Line { to, says, chain, .. } = self;
        let command = chain.making(|| says(answer));
        runtime.send_answer(to, command, chain);
    }
}

/// A folder that is open, and its path as the person knows it.
pub(crate) struct Folder {
    pub(crate) path: String,
    pub(crate) open: File,
}

/// What the app has of a pane.
struct Pane {
    /// What the app holds: none once it dropped it.
    kept: Weak<Kept>,
    /// The window it is in.
    window: InstanceId,
    /// Who hears of its state, and how.
    to: Address,
    says: SaysState,
    /// What there is of it, but for how much room it has.
    is: TerminalState,
    /// Whether the element it shows in is too small for it.
    small: bool,
    /// The person closed it: what the window server tells of it until the app
    /// opens it again is of a Terminal that the app no longer shows.
    shut: bool,
    /// The number of its last opening, and 0 before the first: a place counts
    /// for one opening.
    opened: u32,
}

impl Pane {
    /// The state as the app reads it.
    fn state(&self) -> TerminalState {
        match self.is {
            TerminalState::Open if self.small => TerminalState::TooSmall,
            state => state,
        }
    }
}

impl Terminals {
    /// Whether there is room for the pane `number`, beside the others. One
    /// whose Terminal is over is let go of for it, as the window server counts
    /// it for as long as the app has it there. The app may open it again.
    fn has_room(&mut self, number: u32) -> bool {
        // One that was refused before the window server heard of it is none.
        let counts = |pane: &Pane| pane.opened != 0 || pane.is == TerminalState::Opening;
        let others = self.panes.iter().filter(|(other, pane)| **other != number && counts(pane));
        if others.count() < PANES_MOST {
            return true;
        }
        let is_over = |pane: &Pane| {
            pane.opened != 0
                && !pane.shut
                && !pane.is.has_one()
                && pane.is != TerminalState::Opening
        };
        let over = self.panes.iter().find(|(_, pane)| is_over(pane)).map(|(number, _)| *number);
        let Some(over) = over.and_then(|number| self.panes.remove(&number)) else { return false };
        if let Some(kept) = over.kept.upgrade() {
            kept.let_go();
        }
        true
    }
}

impl Runtime {
    /// Takes what a command of the window `window` asked of a pane. Nothing
    /// that the person did not begin goes to the window server, which would
    /// refuse it too.
    pub(crate) fn take_pane_ask(&mut self, window: InstanceId, ask: PaneAsk) {
        let (chain, what) = match &ask {
            PaneAsk::Open(ask) => (&ask.chain, "cx.open_terminal"),
            PaneAsk::Line(ask) => (&ask.chain, "cx.put_line"),
            PaneAsk::Back { chain, .. } => (chain, "cx.bring_back"),
        };
        if chain.origin().is_person() && !self.is_from_outside(&Arc::clone(chain)) {
            self.terminals.asks.push((window, ask));
            return;
        }
        log::info(format_args!("{what} runs only for the person's own command; it does nothing"));
        match ask {
            PaneAsk::Open(ask) => self.refuse_terminal(window, ask, CannotOpen::NotNow),
            PaneAsk::Line(ask) => self.answer_line(ask, LaidLine::NotNow),
            PaneAsk::Back { .. } => {}
        }
    }

    /// What the window `window` has to take to the window server, in order.
    pub(crate) fn take_pane_asks(&mut self, window: InstanceId) -> Vec<PaneAsk> {
        let asks = &mut self.terminals.asks;
        asks.extract_if(.., |(asking, _)| *asking == window).map(|it| it.1).collect()
    }

    /// Goes on with `ask` of `window`, on a system that shows Terminals: asks
    /// the person, or has the folder opened, which wakes the loop of `waker`.
    pub(crate) fn open_terminal(&mut self, window: InstanceId, ask: OpenAsk, waker: Option<Waker>) {
        self.terminals.panes.retain(|_, pane| pane.kept.strong_count() > 0);
        if !self.terminals.has_room(ask.pane.number) {
            log::info(format_args!("the app has {PANES_MOST} Terminals, and may have no more"));
            self.refuse_terminal(window, ask, CannotOpen::TooMany);
            return;
        }
        let known = self.terminals.panes.get(&ask.pane.number);
        let there = known.filter(|pane| pane.is.has_one()).map_or(window, |pane| pane.window);
        if there != window {
            log::info(format_args!(
                "{} asks for a Terminal that is in another window of the app, where it stays",
                ask.place
            ));
        }
        let window = there;
        match crate::permission::current(PermissionKind::Terminal) {
            PermissionState::NotAsked => {
                self.pane_opens(window, &ask);
                self.ask_for_terminal(window, ask);
            }
            PermissionState::Granted | PermissionState::GrantedOnce => {
                self.pane_opens(window, &ask);
                let (at, place) = (ask.folder.path(), ask.folder.place());
                let work = move || opened(&at, place);
                let folder = Ask::start(Priority::UserInitiated, waker, work);
                self.terminals.folders.push((window, ask, folder));
            }
            state => self.terminal_decided(window, ask, state),
        }
    }

    /// The permission of `ask` stands at `state`, which the person said or did
    /// not.
    pub(crate) fn terminal_decided(
        &mut self,
        window: InstanceId,
        ask: OpenAsk,
        state: PermissionState,
    ) {
        match state {
            // It goes on by itself.
            PermissionState::Granted | PermissionState::GrantedOnce => {
                self.terminals.asks.push((window, PaneAsk::Open(ask)));
            }
            // A question that was not answered may be put again.
            PermissionState::NotAsked => self.refuse_terminal(window, ask, CannotOpen::NotNow),
            PermissionState::Denied | PermissionState::Restricted => {
                self.pane_of(window, &ask).is = TerminalState::NotAllowed;
                self.say_state(ask.pane.number);
            }
        }
    }

    /// The folders that are open now, each with the window and the pane it is
    /// for. What does not open is refused.
    pub(crate) fn take_open_folders(&mut self) -> Vec<(InstanceId, OpenAsk, Folder)> {
        let ready = self.terminals.folders.extract_if(.., |(_, _, folder)| folder.is_ready());
        let mut open = Vec::new();
        for (window, ask, folder) in ready.collect::<Vec<_>>() {
            match folder.take() {
                // One that the app dropped meanwhile opens for nobody.
                Some(Ok(_)) if ask.pane.is_gone() => {}
                Some(Ok(folder)) => open.push((window, ask, folder)),
                Some(Err(error)) => {
                    log::info(format_args!("no Terminal opens in this folder: {error}"));
                    self.refuse_terminal(window, ask, CannotOpen::Folder);
                }
                None => self.refuse_terminal(window, ask, CannotOpen::Failed),
            }
        }
        open
    }

    /// The window server has the pane of `ask`, which `link` lets go of.
    pub(crate) fn terminal_asked(
        &mut self,
        window: InstanceId,
        ask: &OpenAsk,
        link: Arc<dyn Link>,
    ) {
        ask.pane.held_by(link);
        self.terminals.openings = self.terminals.openings.wrapping_add(1).max(1);
        let opening = self.terminals.openings;
        let pane = self.pane_of(window, ask);
        (pane.shut, pane.opened) = (false, opening);
    }

    /// No Terminal opens for `ask`, for this reason. One that is there stays,
    /// and its component hears that it does.
    pub(crate) fn refuse_terminal(&mut self, window: InstanceId, ask: OpenAsk, why: CannotOpen) {
        let has_one = self.terminals.panes.get(&ask.pane.number).is_some_and(|it| it.is.has_one());
        if !has_one {
            let pane = self.pane_of(window, &ask);
            pane.is = TerminalState::Cannot(why);
            if ask.pane.hold(TerminalState::Cannot(why)) {
                self.rebuild_every_view(SystemValue::Terminal);
            }
        }
        let command = ask.chain.making(|| (ask.says)(ask.pane.state()));
        self.send_in(ask.to, command, ask.chain);
    }

    /// The pane of `ask` has a Terminal on its way, unless it has one.
    fn pane_opens(&mut self, window: InstanceId, ask: &OpenAsk) {
        let pane = self.pane_of(window, ask);
        if !pane.is.has_one() {
            pane.is = TerminalState::Opening;
            pane.shut = false;
        }
        self.say_state(ask.pane.number);
    }

    /// What the app has of the pane of `ask`, whose state its component hears
    /// from now on.
    fn pane_of(&mut self, window: InstanceId, ask: &OpenAsk) -> &mut Pane {
        let says = Rc::clone(&ask.says);
        let pane = self.terminals.panes.entry(ask.pane.number).or_insert_with(|| Pane {
            kept: Rc::downgrade(&ask.pane),
            window,
            to: ask.to,
            says: Rc::clone(&says),
            is: TerminalState::Closed,
            small: false,
            shut: false,
            opened: 0,
        });
        (pane.to, pane.says) = (ask.to, says);
        if !pane.is.has_one() {
            pane.window = window;
        }
        pane
    }

    /// Has the views read the state of the pane `number`, and its component
    /// hear it, where it is another one than it was. What the window server
    /// says of a Terminal is no act of the person's, so nothing of it may open
    /// another or put a line in it.
    fn say_state(&mut self, number: u32) {
        let Some(pane) = self.terminals.panes.get(&number) else { return };
        let (Some(kept), state) = (pane.kept.upgrade(), pane.state()) else { return };
        if !kept.hold(state) || kept.is_gone() {
            return;
        }
        let (to, command) = (pane.to, (pane.says)(state));
        self.rebuild_every_view(SystemValue::Terminal);
        let window = self.window_of(to);
        self.queue_new_chain(to, command, Origin::App, window);
    }

    /// Takes in what the window server told of the pane `number`, but that a
    /// command ended in it, which is for its element.
    pub(crate) fn pane_told(&mut self, number: u32, told: Told) {
        let Some(pane) = self.terminals.panes.get_mut(&number) else { return };
        match told {
            Told::State(state) => {
                let shows = matches!(state, State::Opening | State::Shown | State::PutAway);
                if pane.shut && shows {
                    return;
                }
                pane.shut = false;
                pane.is = match state {
                    State::Closed => TerminalState::Closed,
                    State::Opening => TerminalState::Opening,
                    State::Shown | State::PutAway => TerminalState::Open,
                    State::OwnWindow => TerminalState::OwnWindow,
                    State::NotNow => TerminalState::Cannot(CannotOpen::NotNow),
                    State::NotAllowed => TerminalState::NotAllowed,
                    State::NoFolder => TerminalState::Cannot(CannotOpen::Folder),
                    State::Failed => TerminalState::Cannot(CannotOpen::Failed),
                };
                self.say_state(number);
            }
            Told::ClosedByPerson => {
                (pane.is, pane.shut) = (TerminalState::Closed, true);
                self.say_state(number);
            }
            Told::Answer(line, answer) => {
                let lines = &mut self.terminals.lines;
                if let Some(at) = lines.iter().position(|sent| sent.number == line) {
                    let sent = lines.remove(at);
                    sent.answer(LaidLine::of(answer), self);
                }
            }
            Told::CommandEnded => {}
        }
    }

    /// The line of `ask` goes to the window server with the number this gives,
    /// unless no Terminal shows that could take it.
    pub(crate) fn line_to_send(&mut self, ask: LineAsk) -> Option<(u32, u32, String)> {
        let number = ask.pane.number;
        if ask.pane.state() != TerminalState::Open {
            self.answer_line(ask, LaidLine::NotNow);
            return None;
        }
        // The window server ends the connection of an app that sends another.
        let most = dukui_platform::terminal_pane::LINE_MOST;
        if ask.line.is_empty() || ask.line.len() > most || ask.line.contains('\0') {
            self.answer_line(ask, LaidLine::NotThisLine);
            return None;
        }
        // What became of a line in a pane that the app dropped is for nobody.
        let Terminals { panes, lines, .. } = &mut self.terminals;
        lines.retain(|sent| panes.get(&sent.pane).is_some_and(|it| it.kept.strong_count() > 0));
        self.terminals.last_line = self.terminals.last_line.wrapping_add(1);
        let line = self.terminals.last_line;
        let LineAsk { to, says, chain, .. } = ask;
        self.terminals.lines.push(Line { pane: number, number: line, to, says, chain });
        Some((number, line, ask.line))
    }

    /// Answers the line of `ask`, which went nowhere, in its own chain.
    fn answer_line(&mut self, ask: LineAsk, answer: LaidLine) {
        let command = ask.chain.making(|| (ask.says)(answer));
        self.send_in(ask.to, command, ask.chain);
    }

    /// Which opening of the pane `number` has its place in `window`. None for
    /// one that has no Terminal to place there.
    pub(crate) fn pane_opening(&self, number: u32, window: InstanceId) -> Option<u32> {
        let pane = self.terminals.panes.get(&number).filter(|pane| pane.window == window)?;
        let placed = pane.opened > 0 && (pane.is.has_one() || pane.is == TerminalState::Opening);
        placed.then_some(pane.opened)
    }

    /// Whether the element of the pane `number` is too small for it.
    pub(crate) fn pane_is_small(&mut self, number: u32, small: bool) {
        if let Some(pane) = self.terminals.panes.get_mut(&number)
            && std::mem::replace(&mut pane.small, small) != small
        {
            self.say_state(number);
        }
    }

    /// The window server ended, and with it the app's places for a Terminal:
    /// what ran in them goes on in windows of its own.
    pub(crate) fn terminals_ended(&mut self) {
        let asks = std::mem::take(&mut self.terminals.asks);
        for (window, ask) in asks {
            match ask {
                PaneAsk::Open(ask) => self.refuse_terminal(window, ask, CannotOpen::NotNow),
                PaneAsk::Line(ask) => self.answer_line(ask, LaidLine::NotNow),
                PaneAsk::Back { .. } => {}
            }
        }
        for (window, ask, _) in std::mem::take(&mut self.terminals.folders) {
            self.refuse_terminal(window, ask, CannotOpen::NotNow);
        }
        let panes: Vec<u32> = self.terminals.panes.keys().copied().collect();
        self.close_panes(&panes);
    }

    /// The window `window` closed, and its panes with it.
    pub(crate) fn terminals_of_closed(&mut self, window: InstanceId) {
        self.terminals.asks.retain(|(asking, _)| *asking != window);
        self.terminals.folders.retain(|(asking, ..)| *asking != window);
        let of = self.terminals.panes.iter().filter(|(_, pane)| pane.window == window);
        let panes: Vec<u32> = of.map(|(number, _)| *number).collect();
        self.close_panes(&panes);
    }

    /// The window server has the panes `numbers` no more.
    fn close_panes(&mut self, numbers: &[u32]) {
        let lines = self.terminals.lines.extract_if(.., |line| numbers.contains(&line.pane));
        for line in lines.collect::<Vec<_>>() {
            line.answer(LaidLine::NotNow, self);
        }
        for number in numbers {
            let Some(pane) = self.terminals.panes.get_mut(number) else { continue };
            if let Some(kept) = pane.kept.upgrade() {
                kept.let_go();
            }
            if pane.is.has_one() || pane.is == TerminalState::Opening {
                (pane.is, pane.small, pane.opened) = (TerminalState::Closed, false, 0);
            }
            self.say_state(*number);
        }
    }
}

/// The folder at `at` in the app's own sight, whose path is `place` for the
/// person. Terminal takes a path that no link is on, so one that the app sees
/// as the person does is told as it is without them.
fn opened(at: &Path, place: PathBuf) -> io::Result<Folder> {
    let refused = |why| io::Error::new(io::ErrorKind::InvalidInput, why);
    if !std::fs::metadata(at)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_FLAG_BACKUP_SEMANTICS, without which no folder opens there.
        options.custom_flags(0x0200_0000);
    }
    let open = options.open(at)?;
    let path = if place == at { std::fs::canonicalize(at)? } else { place };
    let path = path.into_os_string().into_string().map_err(|_| refused("its path is not UTF-8"))?;
    if path.len() > dukui_platform::terminal_pane::FOLDER_MOST {
        return Err(refused("its path is too long"));
    }
    Ok(Folder { path, open })
}
