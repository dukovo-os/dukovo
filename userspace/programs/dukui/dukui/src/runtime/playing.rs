// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runtime while a recording is played (section 24.4 of the design):
//! what came from outside then comes from the recording, at the time it
//! says, and what the app does with it goes nowhere. No task runs, no
//! subscription connects, and nothing is copied, opened, posted or asked.
//! What is still open at the end, a task that works on or a question that
//! waits, starts then.

use std::sync::Arc;

use super::stored::Instead;
use super::{By, EditBy, Queued, Runtime};
use crate::chain::Chain;
use crate::command::AnyCommand;
use crate::ids::Address;
use crate::inspector::record::{SystemValue, Via};
use crate::permission::PermissionKind;
use crate::recording::batch::{Asked, Batch, Changes, Head, Input, Name, Told};
use crate::recording::kept::{Own, Unfit};
use crate::recording::past::{CHECKED, Past};
use crate::recording::play::{GoesOn, Misfit, Player};
use crate::rng::Rng;
use crate::system::{WindowTraits, time_settings};
use crate::task::tasks::Outcome;
use crate::{DateTime, Origin, log};

impl Runtime {
    /// Has the app play the recording that `head` begins, up to the
    /// `until`th command. It is called for an app that has no model yet.
    pub(crate) fn begin_play(&mut self, head: &Arc<Head>, until: Option<usize>) {
        self.now = head.at;
        if let Some(random) = Rng::at(&head.random) {
            self.rng = random;
        }
        let mut past = Past::new(&head.app, self.now, &self.rng);
        past.has_head(Arc::clone(head));
        past.player = Some(Player { until, ..Player::default() });
        self.past.begin(past);
        self.play_around(&head.around);
        self.store.begin_with(head.stored.clone());
        self.tasks.count_spawned();
        self.tasks.put_off();
        self.permissions.hold_questions(true);
    }

    /// The first check number the app did not come to, by the count of
    /// commands it stands after.
    pub(crate) fn play_differs(&self) -> Option<usize> {
        self.past.get()?.player.as_ref()?.differs
    }

    /// The app reads of the system what the recording says it was as the app
    /// began, whatever it was told of the machine since.
    pub(crate) fn hold_recorded(&self) {
        if let Some(past) = self.past.get() {
            past.around().hold();
        }
    }

    /// Ends the playing, of the `whole` recording or a part: the app goes on
    /// from here as `goes_on` says, and what is still open starts.
    pub(crate) fn end_play(&mut self, goes_on: GoesOn, whole: bool) {
        if self.past.get_mut().and_then(|past| past.player.take()).is_none() {
            return;
        }
        self.input.clear();
        self.later.clear();
        self.now = (self.clock)();
        if !whole && matches!(goes_on, GoesOn::AsNext | GoesOn::Apart) {
            // What the app made after this part had the numbers that follow.
            self.rng = Rng::from_system();
        }
        // The times of the runs of edits are the recording's.
        for step in &mut self.history {
            step.run = None;
        }
        self.tasks.start_put_off(self.now);
        self.permissions.hold_questions(false);
        self.ask_first();
        match goes_on {
            GoesOn::Apart => log::info(format_args!(
                "the app began with a recording, so it leaves its stored files as they are"
            )),
            _ => self.store.was_played(whole),
        }
    }

    /// The app stays as it is now that the recording was played, to be
    /// looked at: its clock stands, and nothing that comes for a component
    /// or a model of the app's reaches it any more. DukUI's own windows, as
    /// the inspector is one, go on.
    pub(crate) fn stand_still(&mut self) {
        let Some(player) = self.past.get_mut().and_then(|past| past.player.as_mut()) else {
            return;
        };
        player.stands = true;
        let now = self.now;
        self.clock = Box::new(move || now);
        self.let_app_be();
    }

    /// Whether the app stands still ([`Runtime::stand_still`]).
    pub(crate) fn is_still(&self) -> bool {
        let player = self.past.get().and_then(|past| past.player.as_ref());
        player.is_some_and(|player| player.stands)
    }

    /// Lets go of what came for the app itself.
    pub(super) fn let_app_be(&mut self) {
        let Some(past) = self.past.get() else { return };
        let is_apps = |item: &Queued| past.names.has(item.to);
        self.input.retain(|group| !group.iter().any(is_apps));
        self.later.retain(|item| !is_apps(item));
    }

    /// Whether `whose` is a part of the app, and that stands still.
    pub(super) fn is_still_app_s(&self, whose: Address) -> bool {
        let named = |past: &Past| past.names.has(whose);
        self.is_still() && self.past.get().is_some_and(named)
    }

    /// Whether the playing has come to the command it was to go up to.
    pub(crate) fn play_is_over(&self) -> bool {
        let Some(past) = self.past.get() else { return false };
        let player = past.player.as_ref().filter(|player| !player.stands);
        let until = player.and_then(|player| player.until);
        until.is_some_and(|until| past.steps().len() >= until)
    }

    /// How many commands ran.
    pub(crate) fn steps_run(&self) -> usize {
        self.past.get().map_or(0, |past| past.steps().len())
    }

    /// Plays `batch`, whose [`Batch::before`] the host has played already
    /// and which is `line` in the recording. What does not fit the app ends
    /// it, and what came before that is run.
    pub(crate) fn play_batch(&mut self, batch: &Batch, line: &Arc<str>) -> Result<(), Misfit> {
        self.now = batch.at;
        // A recording holds the time of the clock on the wall alone.
        self.began = batch.at.since(DateTime::UNIX_EPOCH);
        if !batch.around.is_empty() {
            self.play_around(&batch.around);
        }
        if let Some(random) = batch.random.as_deref().and_then(Rng::at) {
            self.rng = random;
        }
        if let Some(past) = self.past.get_mut() {
            past.batch_began(self.now, &self.rng);
        }
        self.begin_batch();
        self.recorded.clear();
        self.take_answers();
        // A batch that took nothing in runs what the one before left.
        let none = [Vec::new()];
        let rounds = if batch.rounds.is_empty() { &none[..] } else { &batch.rounds[..] };
        let mut ended = Ok(());
        // Where the playing ended, by the round and the input in it.
        let mut cut = None;
        for (nth, round) in rounds.iter().enumerate() {
            self.pass_over_due();
            for (at, input) in round.iter().enumerate() {
                ended = self.play(input);
                if ended.is_err() {
                    cut = Some((nth, at));
                    break;
                }
            }
            self.run_input();
            self.build_views();
            if cut.is_none() && self.play_is_over() && nth + 1 < rounds.len() {
                cut = Some((nth, round.len()));
            }
            if cut.is_some() {
                break;
            }
        }
        self.end_batch();
        self.let_asks_go();
        self.write_played(batch, line, cut);
        ended
    }

    /// Writes `batch`, which was played, `line` of the recording, down for
    /// the app's own: up to where it was `cut`, if it was.
    fn write_played(&mut self, batch: &Batch, line: &Arc<str>, cut: Option<(usize, usize)>) {
        let Some(past) = self.past.get_mut() else { return };
        let (check, ran) = (past.checks(), past.steps().len());
        let steps = u32::try_from(past.steps_of_batch()).unwrap_or(u32::MAX);
        if let (Some(ours), Some(theirs)) = (check, batch.check)
            && ours != theirs
            && let Some(player) = &mut past.player
        {
            player.differs.get_or_insert(ran - ran % CHECKED);
        }
        if cut.is_none() && check == batch.check && steps == batch.steps {
            past.write_line(Arc::clone(line));
            return;
        }
        let mut played = Batch { check, steps, ..batch.clone() };
        if let Some((nth, at)) = cut {
            played.rounds.truncate(nth + 1);
            if let Some(last) = played.rounds.last_mut() {
                last.truncate(at);
            }
        }
        past.write(&played);
    }

    /// The values of the system's are as `changes` say from here on.
    fn play_around(&mut self, changes: &Changes) {
        let Some(past) = self.past.get_mut() else { return };
        let around = past.around().clone().after(changes);
        around.hold();
        past.takes(around, self.rng.clone());
        self.system_changed(SystemValue::Look);
    }

    /// Passes over the timers whose time has come and what the system told:
    /// the recording says what they brought.
    fn pass_over_due(&mut self) {
        self.listeners.pass_over();
        let (now, zone) = (self.now, time_settings().zone());
        let mut timers = std::mem::take(&mut self.timers);
        timers.due(now, zone, |owner| {
            self.window_of(owner).is_none_or(|window| !self.is_hidden(window))
        });
        self.timers = timers;
    }

    /// Lets go of what the batch asked of the windows and of the system
    /// that no answer comes to.
    fn let_asks_go(&mut self) {
        self.focus_asks.clear();
        self.reveal_asks.clear();
        self.edit_asks.clear();
        self.scroll_asks.clear();
        self.menu_asks.clear();
        self.picture_asks.clear();
        self.announcements.clear();
        self.bars.clear();
        self.feedback.clear();
        self.links.clear();
        self.folder_asks.clear();
        self.shell_asks.clear();
        self.fell_short = None;
        // What was posted was shown then.
        self.show_due_notifications();
        self.take_outgoing_notifications();
    }

    /// Takes in `input`, which came from outside, as it was then.
    pub(crate) fn play(&mut self, input: &Input) -> Result<(), Misfit> {
        match input {
            Input::Sent { to, command, how, by, window, edit, opened } => {
                let (to, command) = self.brought_back(to, command)?;
                let by = by.origin().unwrap_or(Origin::App);
                if *opened {
                    self.queue_opened(to, command, by);
                    return Ok(());
                }
                let window = window.and_then(|nth| self.past.get()?.names.root(nth));
                let edit_by = edit.as_ref().and_then(EditBy::back);
                let chain = Arc::new(Chain::begun(by, &*command));
                let via = Via::from(*how);
                let queued = Queued { window, edit_by, via, ..Queued::new(to, command, chain) };
                self.input.push_back(vec![queued]);
            }
            Input::Heard { to, command, how, by_person } => {
                let (to, command) = self.brought_back(to, command)?;
                let by = if *by_person { Origin::Person } else { Origin::App };
                let chain = Arc::new(Chain::begun(by, &*command));
                self.input.push_back(vec![Queued {
                    window: self.window_of(to),
                    reports: true,
                    via: Via::from(*how),
                    ..Queued::new(to, command, chain)
                }]);
            }
            Input::Task { to, spawned, nth, brought, command } => {
                let (owner, command) = match command {
                    Some(told) => {
                        let (owner, command) = self.brought_back(to, told)?;
                        (owner, Some(command))
                    }
                    None => (self.found(to, None)?, None),
                };
                let mut outcome = Outcome::default();
                let which = (owner, spawned.as_ref(), *nth);
                if !self.tasks.brings(which, *brought, command, &mut outcome) {
                    return Err(Misfit::no_task(spawned));
                }
                self.deliver(outcome);
            }
            Input::Answer { asked, command } => self.play_answer(asked, command)?,
            Input::Card { nth, answer } => self.play_card(*nth, answer),
            Input::Undo { window, redo } => {
                let root = match window {
                    Some(window) => Some(self.root_of(*window)?),
                    None => None,
                };
                let _ = if *redo { self.redo(root) } else { self.undo(root) };
            }
            Input::Hide { window, hidden } => {
                let root = self.root_of(*window)?;
                self.set_hidden(root, *hidden);
            }
            Input::Class { window, size, idiom, full_screen, covered } => {
                let root = self.root_of(*window)?;
                let (size, idiom, full_screen) = (*size, *idiom, *full_screen);
                let covered = *covered;
                let traits = WindowTraits { class: size, idiom, full_screen, covered };
                self.set_window_traits(root, traits);
            }
            Input::Use(window) => {
                let root = self.root_of(*window)?;
                self.window_used(root);
            }
            Input::EndRun => self.end_run(),
            Input::Stored { model, holds, by_person } => {
                if let (Address::Model(model), Ok(table)) =
                    (self.found(model, None)?, holds.parse())
                {
                    self.take_stored(model, Instead::Recorded(table), *by_person);
                }
            }
            Input::Picked(window) => {
                let root = self.root_of(*window)?;
                self.emoji_asks.retain(|(window, _)| *window != root);
            }
            Input::Open(_) | Input::OpenAsked | Input::Close(_) => {
                log::bug(format_args!("the host plays the windows that open and close"));
            }
        }
        Ok(())
    }

    /// Answers what the app asked, as `asked` says, with `command`.
    fn play_answer(&mut self, asked: &Asked, told: &Told) -> Result<(), Misfit> {
        let not_asked = || Misfit::not_asked(told);
        // Who waits is not taken before the command is known to fit it.
        let (to, chain) = match asked {
            Asked::Files { window, folder } => {
                let root = self.root_of(*window)?;
                let Some(By::Component { asker, chain, .. }) = self.take_chooser(root) else {
                    return Err(not_asked());
                };
                self.choosers.answered_in(folder.as_ref().map(std::path::PathBuf::from));
                (asker, chain)
            }
            Asked::Permission(kind) => {
                let kind = PermissionKind::back(kind).ok_or_else(not_asked)?;
                self.permissions.take_waiting(kind).ok_or_else(not_asked)?
            }
            Asked::SignIn => self.take_signing_in().ok_or_else(not_asked)?,
            Asked::Emoji { window } => {
                let root = self.root_of(*window)?;
                let pick = self.emoji_asks.iter().position(|(window, _)| *window == root);
                let (_, pick) = self.emoji_asks.remove(pick.ok_or_else(not_asked)?);
                let (to, _, chain) = pick.answer(None);
                (to, chain)
            }
            Asked::Print { window } => {
                let root = self.root_of(*window)?;
                self.take_print(root).ok_or_else(not_asked)?
            }
        };
        let command = self.read_told(to, told)?;
        self.send_answer(to, command, chain);
        Ok(())
    }

    /// The root of the `nth` window of the app's.
    pub(crate) fn root_of(&self, nth: usize) -> Result<crate::ids::InstanceId, Misfit> {
        self.past.get().and_then(|past| past.names.root(nth)).ok_or(Misfit::NoWindow)
    }

    /// Who is called `name`, for `told`.
    fn found(&self, name: &Name, told: Option<&Told>) -> Result<Address, Misfit> {
        let found = self.past.get().and_then(|past| past.names.find(name));
        found.ok_or_else(|| Misfit::no_one(&name.kind, told))
    }

    /// Who is called `name`, and the command `told` of its group.
    fn brought_back(
        &mut self,
        name: &Name,
        told: &Told,
    ) -> Result<(Address, Box<dyn AnyCommand>), Misfit> {
        let to = self.found(name, Some(told))?;
        Ok((to, self.read_told(to, told)?))
    }

    /// The command `told`, for `to`.
    fn read_told(&mut self, to: Address, told: &Told) -> Result<Box<dyn AnyCommand>, Misfit> {
        if let Some(lost) = &told.lost {
            return Err(Misfit::lost(told, lost));
        }
        let read = match to {
            Address::Instance(instance) => {
                super::reach(&mut self.roots, &self.instances, instance, |component| {
                    component.read_down(&told.id, &told.with)
                })
            }
            Address::Model(model) => {
                self.model(model).map(|model| model.read_down(&told.id, &told.with))
            }
        };
        read.unwrap_or(Err(Unfit::NoCommand)).map_err(|why| Misfit::command(told, why))
    }
}
