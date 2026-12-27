// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desk does with what was copied: it has the last copy read,
//! offers it when its program ended, and pastes one of the history.

use dukui::shell::{Pasted, ShellCopy, copied};

use super::*;
use crate::copies::{Next, Now, Reading, Taken, WRITTEN_WITHIN};

/// What is asked of the copies, or came of it.
#[derive(Clone, Debug, PartialEq)]
pub enum CopiesCommand {
    /// The copy of this number was read, or there is nothing of it to keep.
    Read(u32, Option<Taken>),
    /// One may have been in the history for as long as they stay.
    Late,
    /// Turn the history on.
    TurnOn,
    /// Paste one, by its ID.
    Paste {
        /// Which.
        id: u64,
        /// Its text alone.
        plain: bool,
    },
    /// Have one be the last copy again.
    Copy(u64),
    /// Pin one, or unpin it.
    Pin(u64),
    /// Remove one.
    Remove(u64),
    /// Remove all that are not pinned.
    Clear,
}

impl Desk {
    /// The copies.
    #[must_use]
    pub fn copies(&self) -> &Copies {
        &self.copies
    }

    /// How long a copy stays in the history.
    fn copies_stay(&self) -> Duration {
        Duration::from_hours(u64::from(self.settings().clipboard.hours))
    }

    /// `wall`, the app's time, with the clock that is never set.
    fn copies_now(wall: DateTime) -> Now {
        Now { wall, steady: Instant::now() }
    }

    /// Has the copies be as the settings are at `now`. Whether that changed
    /// anything.
    pub(super) fn follow_copies(&mut self, now: DateTime) -> bool {
        let (on, stay) = (self.settings().clipboard.history, self.copies_stay());
        self.copies.follow(on, stay, Desk::copies_now(now))
    }

    /// When the history has something to drop next.
    pub(super) fn copies_due(&self) -> Option<DateTime> {
        self.copies.due(self.copies_stay(), Desk::copies_now(self.clock.wall))
    }

    /// The window server told how the last copy is.
    pub(super) fn copy_told(&mut self, copy: &ShellCopy, cx: &mut ModelCx<Desk>) {
        match self.copies.told(copy, Desk::copies_now(cx.now())) {
            Some(Next::Read(number)) => {
                if let Err(why) = self.read_copy(number, copy.kinds, cx) {
                    log::say(&format!("what was copied cannot be read: {why}"));
                }
            }
            Some(Next::Offer(number, contents)) => {
                let offer = Arc::new(contents.offer(false));
                cx.ask_shell(ShellRequest::OfferCopy { offer, instead: Some(number) });
            }
            None => {}
        }
    }

    /// Has the copy `number` be read as each of `kinds`, the bits of
    /// [`copied`], beside the thread that draws.
    fn read_copy(&self, number: u32, kinds: u32, cx: &mut ModelCx<Desk>) -> io::Result<()> {
        let mut pipes = Vec::new();
        for kind in [copied::TEXT, copied::RICH, copied::PICTURE, copied::FILES] {
            if kinds & kind != 0 {
                let (reader, writer) = io::pipe()?;
                pipes.push((kind, reader));
                let into = Arc::new(writer);
                cx.ask_shell(ShellRequest::ReadCopy { number, kind, into });
            }
        }
        let reading = Reading { number, pipes, wanted: self.copies.wanted() };
        let pictures = self.copies.on() && !self.plain;
        let read = move || reading.read(WRITTEN_WITHIN).map(|read| Taken::new(read, pictures));
        cx.spawn_blocking(read, move |taken| {
            DeskCommand::Copies(CopiesCommand::Read(number, taken))
        });
        Ok(())
    }

    /// What became of the paste that was asked for last.
    pub(super) fn copy_pasted(&mut self, how: Pasted) {
        self.copies.answered(how);
        match how {
            Pasted::Elevated => self.refused(t!("copies-elevated")),
            // The panel closes all the same, with nothing to be seen.
            Pasted::NoWindow => self.refused(t!("copies-no-window")),
            Pasted::Pressed | Pasted::Refused => {}
        }
    }

    /// Removes the copy `id`, or all that are not pinned.
    fn remove_copies(&mut self, id: Option<u64>, cx: &mut ModelCx<Desk>) {
        if self.copies.remove(id) {
            cx.ask_shell(ShellRequest::DropCopy);
        }
    }

    /// Does what is asked of the copies, or takes in what came of it.
    pub(super) fn copies_command(&mut self, command: CopiesCommand, cx: &mut ModelCx<Desk>) {
        let contents =
            |desk: &Desk, id| desk.copies.entry(id).map(|entry| Arc::clone(&entry.taken.contents));
        match command {
            CopiesCommand::Read(number, taken) => {
                self.copies.read(number, taken, Desk::copies_now(cx.now()));
            }
            // Every command drops what is over before it does anything.
            CopiesCommand::Late => {}
            CopiesCommand::TurnOn => {
                let done = self.preferences.keep_copies();
                self.changed(done, cx);
                self.follow_copies(cx.now());
            }
            CopiesCommand::Paste { id, plain } => {
                let Some(contents) = contents(self, id) else { return };
                cx.ask_shell(ShellRequest::Paste(Arc::new(contents.offer(plain))));
                self.copies.pastes(contents);
            }
            CopiesCommand::Copy(id) => {
                let Some(contents) = contents(self, id) else { return };
                let offer = Arc::new(contents.offer(false));
                cx.ask_shell(ShellRequest::OfferCopy { offer, instead: None });
                self.copies.holds(contents);
            }
            CopiesCommand::Pin(id) => {
                if !self.copies.may_pin(id) {
                    self.refused(t!("copies-pins-full"));
                }
                self.copies.pin(id);
            }
            CopiesCommand::Remove(id) => self.remove_copies(Some(id), cx),
            CopiesCommand::Clear => self.remove_copies(None, cx),
        }
    }
}
