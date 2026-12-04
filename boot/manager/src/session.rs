// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu's run: waiting for keys and the countdown, the writes before a
//! start, the start, and what follows a start that came back (design 3.6.1,
//! steps 6 to 8, and 3.6.2).
//!
//! The plan is made once. [`Session::run`] opens its menu, takes the
//! [`Picked`] start it ends in, makes the writes `Plan::start` names in
//! GRUB's order (`grubenv`'s saved entry, the try of changes bisect taken
//! and read back, the slot state over the older copy), starts it, and, when
//! it comes back, asks the plan what follows and opens that screen. Every
//! write that cannot be made is noted below the menu and the start goes on
//! as the plan's `if_unwritten` and `Plan::start` say.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::time::Duration;

use boot_manager::look;
use boot_manager::menu::{Chosen, Effect, Menu, Screen};
use boot_manager::plan::{
    Action, Attempt, Item, Kind, Next, Notice, Plan, SavedEntry, Start, StateWrite, TrialStep,
};
use boot_manager::text::{Scene, Stopped};
use boot_manager::tune;
use boot_manager::words::{self, Fixed};
use efiapi::Firmware;
use efiapi::event::{self, Event};
use efiapi::speaker;
use slots::trial::{self, Trial};
use slots::{envblock, once, rescue};

use crate::disk::Disk;
use crate::input::Input;
use crate::screen::Drawer;
use crate::start::Starter;
use crate::times::Times;

/// The time between two looks at the keys, and what the countdown counts.
const TICK_MS: u32 = 10;

/// A start the menu or the countdown ended in.
struct Picked {
    start: Start,
    attempt: Attempt,
    title: String,
}

/// A start that came back.
struct Failed {
    title: String,
    reason: String,
    attempt: Attempt,
}

/// What a screen is drawn from besides the menu's state.
struct Context<'a> {
    plan: &'a Plan,
    next: Option<&'a Next>,
    notices: Vec<String>,
    stopped: Option<(String, String, String, bool)>,
}

/// The program's state from the start sequence on.
pub struct Session<'fw> {
    pub firmware: &'fw Firmware,
    pub disk: Disk<'fw>,
    pub starter: Starter<'fw>,
    pub screen: Box<dyn Drawer<'fw> + 'fw>,
    pub input: Input<'fw>,
    pub times: Times,
    /// The root's UUID, for the sentence about a system that is not found.
    pub root: String,
    /// Writes that failed and ports that were left out, said below the
    /// menu.
    pub notes: Vec<String>,
    /// How many of `notes` the screen has shown.
    pub printed: usize,
    /// Whether the stick's tune has played: it plays once, when the menu
    /// first shows.
    pub tuned: bool,
}

impl Session<'_> {
    /// The first write, before the menu shows: `once` written back empty
    /// and flushed, so that a choice that fails is not tried again. False
    /// when the plan acts on a choice that could not be written back: it
    /// would be made again at every start, so the caller plans without it.
    pub fn clear_once(&mut self, plan: &Plan) -> bool {
        match plan.once_clear {
            Some(serial) => self.write(once::FILE, &once::cleared(serial)),
            None => true,
        }
    }

    /// The write after `once`'s: Rescue's count of starts that were not
    /// seen through.
    pub fn count_rescue_starts(&mut self, plan: &Plan) {
        if let Some(starts) = plan.rescue_count_write {
            self.write(rescue::COUNT, &rescue::encode(starts));
        }
    }

    /// Runs the menu and starts what it ends in, again after each start
    /// that comes back.
    pub fn run(&mut self, plan: &mut Plan) -> ! {
        let mut next: Option<Next> = None;
        let mut failed: Option<Failed> = None;
        loop {
            let picked = self.run_menu(plan, next.as_ref(), failed.as_ref());
            let came_back = self.start(plan, picked);
            next = Some(plan.after_failure(came_back.attempt));
            failed = Some(came_back);
        }
    }

    /// Opens the screen the plan or the failure asks for and waits until a
    /// start is chosen or its countdown ends.
    fn run_menu(&mut self, plan: &Plan, next: Option<&Next>, failed: Option<&Failed>) -> Picked {
        let (mut menu, effect) = match next {
            None => Menu::open(plan),
            Some(next) => Menu::failed(plan, next),
        };
        let context = self.context(plan, next, failed);
        let timer = Event::periodic(self.firmware, Duration::from_millis(u64::from(TICK_MS))).ok();
        self.times.wait_begins();
        let mut effects = Vec::from([effect]);
        loop {
            for effect in effects.drain(..) {
                if let Some(picked) = self.apply(&context, &menu, effect, failed) {
                    return picked;
                }
            }
            match &timer {
                Some(timer) => {
                    // A wait that fails is a look at the keys sooner.
                    let _ = event::wait_for_event(self.firmware, &[timer]);
                }
                None => {
                    let _ =
                        event::stall(self.firmware, usize::try_from(TICK_MS * 1000).unwrap_or(0));
                }
            }
            let hidden = menu.screen() == Screen::Hidden;
            for key in self.input.poll(self.screen.ports(), TICK_MS, hidden) {
                effects.push(menu.key(key));
            }
            effects.push(menu.tick(TICK_MS));
        }
    }

    fn context<'a>(
        &self,
        plan: &'a Plan,
        next: Option<&'a Next>,
        failed: Option<&Failed>,
    ) -> Context<'a> {
        let mut notices = Vec::new();
        let mut stopped = None;
        match (next, failed) {
            (Some(Next::Start { title, previous, .. }), Some(failed)) => {
                stopped =
                    Some((failed.title.clone(), failed.reason.clone(), title.clone(), *previous));
            }
            (Some(Next::Menu { .. }), Some(failed)) => {
                notices.push(words::could_not_start(&failed.title));
                notices.push(failed.reason.clone());
            }
            _ => notices = self.plan_notices(plan),
        }
        Context { plan, next, notices, stopped }
    }

    /// The lines the plan's notice says, above the menu's rows.
    fn plan_notices(&self, plan: &Plan) -> Vec<String> {
        let say = |text: &str| String::from(text);
        match plan.notice {
            None => Vec::new(),
            Some(Notice::NoSystem { rescue }) => {
                let mut lines =
                    Vec::from([words::no_system(&self.root), say(Fixed::NoSystemAdvice.text())]);
                if rescue {
                    lines.push(say(Fixed::RescueStartsNoSystem.text()));
                }
                lines
            }
            Some(Notice::SettingsMissing) => Vec::from([say(Fixed::SettingsMissing.text())]),
            Some(Notice::ThreeUnfinished) => Vec::from([say(Fixed::RescueStartsAfterThree.text())]),
            Some(Notice::OnceMissing(choice)) => Vec::from([say(words::not_here(choice))]),
        }
    }

    /// Does what the menu asked: draws, or returns the start it ended in.
    fn apply<'p>(
        &mut self,
        context: &Context<'_>,
        menu: &Menu<'p>,
        effect: Effect<'p>,
        failed: Option<&Failed>,
    ) -> Option<Picked> {
        match effect {
            Effect::Nothing => None,
            Effect::Open(_) => {
                self.draw(context, menu, true);
                None
            }
            Effect::Redraw(_) => {
                self.draw(context, menu, false);
                None
            }
            Effect::Start(chosen) => picked(context, chosen, failed),
        }
    }

    fn draw(&mut self, context: &Context<'_>, menu: &Menu<'_>, clear: bool) {
        let stopped = context.stopped.as_ref().map(|(title, reason, next, previous)| Stopped {
            title,
            reason,
            next,
            previous: *previous,
        });
        let starts = context.plan.trouble.as_ref().map_or(1, |trouble| trouble.starts);
        let scene = Scene { menu, starts, notices: &context.notices, stopped: stopped.as_ref() };
        self.screen.show(&scene, clear);
        if clear {
            self.printed = 0;
        }
        for note in &self.notes[self.printed..] {
            self.screen.note(note);
        }
        self.printed = self.notes.len();
        if clear && menu.screen() != Screen::Hidden {
            self.play_tune(context.plan);
        }
    }

    /// Plays the rising tune as the install stick's or DVD's menu shows,
    /// for a person who cannot see the screen (ADR 0324), once.
    fn play_tune(&mut self, plan: &Plan) {
        if self.tuned || plan.kind() != Kind::Live {
            return;
        }
        self.tuned = true;
        for note in tune::RISING {
            // A machine with no speaker, or one that refuses a tone, is
            // silent: the tune is for those who cannot see, and the
            // screen still says everything.
            let _ = speaker::tone(self.firmware, note.hertz, note.milliseconds);
        }
    }

    /// Makes the writes of `picked` in GRUB's order and starts it. Returns
    /// only when the start came back.
    fn start(&mut self, plan: &mut Plan, picked: Picked) -> Failed {
        let Start { saved_entry, trial, step } = picked.start;
        if let Some(entry) = saved_entry {
            self.save_entry(entry);
        }
        let (step, mut attempt) = match trial {
            Some(trial) if self.take_trial(&trial) => (trial.step, Attempt::Trial),
            _ => (step, picked.attempt),
        };
        let written = self.write_state(plan, step.slot_write.as_ref());
        let launch = match step.if_unwritten {
            Some(instead) if !written => instead,
            _ => step.launch,
        };
        if let Attempt::Slot(_) = attempt {
            attempt = launch.slot().map_or(Attempt::Other { rescue: false }, Attempt::Slot);
        }
        self.screen.leaving(look::leaving(&launch));
        self.times.publish(self.firmware);
        let reason = self.starter.run(&launch);
        Failed { title: picked.title, reason, attempt }
    }

    /// Writes the slot state over the copy the plan names. True when it was
    /// written, or there was nothing to write.
    fn write_state(&mut self, plan: &mut Plan, write: Option<&StateWrite>) -> bool {
        let Some(write) = write else { return true };
        if !self.write(write.over.path(), &write.state.encode()) {
            return false;
        }
        plan.wrote(write);
        true
    }

    /// Takes the try of changes bisect as `trial_take` does: `trial_taken`
    /// written, flushed, and read back whole and taken. True when it did.
    fn take_trial(&mut self, step: &TrialStep) -> bool {
        let Some(block) = self.read(trial::PATH) else { return false };
        let Some(mut variables) = envblock::parse(&block) else { return false };
        set(&mut variables, trial::VARIABLES[4], &step.number.to_string());
        if !self.write_variables(trial::PATH, &variables) {
            return false;
        }
        let taken = self.read(trial::PATH).and_then(|block| Trial::decode(&block));
        let read_back = matches!(taken, Some((trial, true)) if trial.number == step.number);
        if !read_back {
            self.notes.push(format!("{} does not read back as taken", trial::PATH));
        }
        read_back
    }

    /// Writes `saved_entry` into `grubenv`, keeping its other variables.
    fn save_entry(&mut self, entry: SavedEntry) {
        const GRUBENV: &str = "boot/grub/grubenv";
        let Some(block) = self.read(GRUBENV) else { return };
        let mut variables = envblock::parse(&block).unwrap_or_default();
        set(&mut variables, "saved_entry", entry.id());
        self.write_variables(GRUBENV, &variables);
    }

    fn write_variables(&mut self, path: &str, variables: &[(String, String)]) -> bool {
        let pairs: Vec<(&str, &str)> =
            variables.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        match envblock::write(&[], &pairs) {
            Some(block) => self.write(path, &block),
            None => {
                self.notes
                    .push(format!("{path} cannot be written: its variables do not fit a block"));
                false
            }
        }
    }

    /// The env block at `path`, noting why it could not be read.
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        match self.disk.read_env(path) {
            Ok(Some(block)) => Some(block),
            Ok(None) => {
                self.notes.push(format!("{path} is not there"));
                None
            }
            Err(error) => {
                self.notes.push(format!("{path} cannot be read: {error}"));
                None
            }
        }
    }

    /// Writes an env block in place; false, and a note, when it was not
    /// written.
    fn write(&mut self, path: &str, block: &[u8]) -> bool {
        match self.disk.write_env(path, block) {
            Ok(()) => true,
            Err(error) => {
                self.notes.push(format!("{path} was not written: {error}"));
                false
            }
        }
    }
}

/// The start `chosen` names, or none for a choice the plan refuses.
fn picked(context: &Context<'_>, chosen: Chosen<'_>, failed: Option<&Failed>) -> Option<Picked> {
    let plan = context.plan;
    match chosen {
        Chosen::Entry(entry) => {
            let Item::Start(action) = &entry.item else { return None };
            Some(Picked {
                start: plan.start(action),
                attempt: attempt_of(action),
                title: entry.title.clone(),
            })
        }
        Chosen::Edited(entry, edit) => {
            let Item::Start(action) = &entry.item else { return None };
            let start = plan.start_edited(action, &edit).ok()?;
            Some(Picked { start, attempt: attempt_of(action), title: entry.title.clone() })
        }
        Chosen::Next => {
            let Some(Next::Start { title, start, .. }) = context.next else { return None };
            // After a slot's own start the other slot is the fallback; a
            // second failure has no other.
            let attempt = match failed.map(|failed| failed.attempt) {
                Some(Attempt::Slot(_)) => Attempt::Fallback,
                _ => Attempt::Slot(slots::state::Slot::A),
            };
            Some(Picked { start: (**start).clone(), attempt, title: title.clone() })
        }
    }
}

/// What an entry's start counts as if it comes back. A slot's start is told
/// by the slot it launches, which is not always the entry's.
fn attempt_of(action: &Action) -> Attempt {
    match action {
        Action::Dukovo { .. } | Action::Slot(_) => Attempt::Slot(slots::state::Slot::A),
        Action::Rescue => Attempt::Other { rescue: true },
        _ => Attempt::Other { rescue: false },
    }
}

/// Sets `name` among `variables`, in place when it is there.
fn set(variables: &mut Vec<(String, String)>, name: &str, value: &str) {
    // GRUB reads the last line of a name, so every line of it is set.
    let mut found = false;
    for (_, current) in variables.iter_mut().filter(|(known, _)| known == name) {
        *current = String::from(value);
        found = true;
    }
    if !found {
        variables.push((String::from(name), String::from(value)));
    }
}
