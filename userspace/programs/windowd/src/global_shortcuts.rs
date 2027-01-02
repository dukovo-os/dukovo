// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shortcuts that work while another program is in front
//! (`dukovo_global_shortcuts_v1`, ADR 1087).
//!
//! An app proposes a key for each command that wants one. windowd keeps
//! the keys itself, so that no program reads what is typed in another;
//! when the person presses one it sends the app `pressed`, and
//! `released` when the key or a modifier of it is let go.
//!
//! **Which keys.** [`Chord::refusal`] refuses what is typed with and
//! what windowd or the desktop keeps (the desktop's table of keys as the
//! person has it, the secure key, the screen reader's), and a key another
//! app holds is not had either. What is typed with is answered `refused`
//! at once, and nothing is kept of it. For a key the desktop keeps or
//! another has, the card asks the person for another, and the app hears
//! nothing until they answer.
//!
//! **Whose.** The person's answers are kept for a bundle's ID, which
//! the runner of its sandbox vouched for when the app connected
//! ([`crate::clients`]) and which no app chooses. A program that is no
//! bundle's has no shortcut. An app hears of its own commands alone: an
//! event goes to the object that proposed the command.
//!
//! **The card.** A proposal that can be had and was never answered is
//! put to the person on one of windowd's cards ([`crate::cards`]), naming
//! the app, the label and the key. Allow keeps the key, Change key takes
//! the next chord the person presses, and Don't allow keeps a refusal.
//! Each answer is kept in the person's settings (`global_shortcuts` in
//! windowd.json(5)) and the app is not asked again. Of a card that
//! nobody answers the app is told `refused`, and nothing is kept, so the
//! app may propose again. After such a card and after a refusal it has the
//! next only once a pause is over ([`pauses`]), and what it proposes before
//! is refused at once.
//!
//! **When.** [`Shortcuts::fired`] finds the accepted shortcut a key
//! press is, and fires none while the session is locked or this desktop
//! is not in front ([`Shortcuts::set_session`]). The desktop's key path
//! (`desktop.rs`, `keyed`) asks it before it gives a key to the program
//! that has the keyboard, and tells it of each release
//! ([`Shortcuts::released`]). It hands the proposals that wait to the
//! cards ([`Shortcuts::settle`]), and tells this what became of each
//! ([`Shortcuts::told`]) and which key was pressed while a card waits for
//! one ([`Shortcuts::key`]).
//!
//! **An app that does not run** is started when the person presses the key
//! they chose for one of its commands, and is sent the press once it has
//! proposed the command again ([`waking`]).
//!
//! **A button of an app's page in Settings** reaches the app here as well, by an
//! event of its own that needs no proposal ([`buttons`]).
//!
//! The tests are in `global_shortcuts/tests.rs`, and the keys' in
//! `chord.rs`.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::Arc;

use input::abi::KEY_ESC;
use keymap::Keymap;
use manifest::bundle::{id_said, said_of};
use smithay::input::keyboard::ModifiersState;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use sysapi::time::monotonic_ns;
use window_frame::consent::Icon;
use window_protocols::global_shortcuts::{
    COMMAND_MOST, COMMANDS_MOST, GLOBAL_SHORTCUTS, KEY_MOST, LABEL_MOST, Reason, object,
};

use crate::cards::{Button, Cards, Id, Owner, Part, Place, Sheet, Told, Words};
use crate::clients::Peer;
use crate::consent::shown;
use crate::keys;
use crate::look::Dress;
use crate::session_protocol::names_of;
use crate::settings;
use crate::shell::Shell;

pub mod buttons;
mod chord;
pub mod pauses;
#[cfg(test)]
mod tests;
mod waking;

pub use chord::{Chord, Layout, Parsed, code_of, is_key};
pub use pauses::Pauses;
use waking::Waking;

/// What the person has chosen, by the name that goes with the bundle's ID and
/// its maker ([`said_of`], ADR 1291) and then command ID: the
/// key, or no text for a shortcut they did not allow.
pub type Kept = BTreeMap<String, BTreeMap<String, String>>;

/// The group of windowd.json(5) that holds [`Kept`].
pub const GROUP: &str = "global_shortcuts";

/// What a program did wrong, which ends its connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A text is empty where it may not be, or shows as nothing, is too
    /// long or not UTF-8.
    BadText,
    /// It proposed for more commands than [`COMMANDS_MOST`].
    TooMany,
}

/// The accepted shortcut a key press is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fired {
    /// The bundle's ID of the app the shortcut is of.
    pub bundle: String,
    /// The command's ID, as the app proposed it.
    pub command: String,
    /// The app's program, which was sent it. None for an app that does not
    /// run, and is started for it.
    pub program: Option<ClientId>,
}

/// What the person chose of a command before.
#[derive(Debug)]
enum Chosen {
    /// Nothing: they were not asked, or what they chose is no key.
    Nothing,
    /// Not to have a shortcut.
    Declined,
    /// This key.
    Key(Parsed),
}

/// A program's object.
#[derive(Debug)]
struct Bound {
    id: ObjectId,
    /// The bundle's ID, if the program is an app.
    bundle: Option<String>,
    /// What the card calls the app.
    app: String,
    /// The commands it proposed for.
    commands: Vec<String>,
}

/// A shortcut that works.
#[derive(Debug)]
struct Entry {
    object: ObjectId,
    bundle: String,
    command: String,
    key: Parsed,
}

/// A shortcut whose key is down.
#[derive(Debug)]
struct Held {
    object: ObjectId,
    command: String,
    chord: Chord,
}

/// What the card is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The person is asked to allow the key, change it or refuse.
    Ask,
    /// The person is asked to press the key they want.
    Press,
    /// The key that was wanted cannot be had: the person is asked to press
    /// another.
    Instead,
}

/// What a button of the card does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    /// The program has the key.
    Allow,
    /// The next chord the person presses is the key.
    ChangeKey,
    /// The program has no shortcut for the command.
    Refuse,
    /// The card asks again with the key it had.
    Back,
}

impl Choice {
    const fn button(self) -> Button {
        match self {
            Choice::Allow => Button::yes("Allow"),
            Choice::ChangeKey => Button::on("Change key"),
            Choice::Refuse => Button::no("Don't allow"),
            Choice::Back => Button::on("Back"),
        }
    }
}

impl Step {
    /// The buttons the card has, in the order they stand: the last is the
    /// default.
    const fn choices(self) -> &'static [Choice] {
        match self {
            Step::Ask => &[Choice::Allow, Choice::ChangeKey, Choice::Refuse],
            Step::Press => &[Choice::Back, Choice::Refuse],
            // There is no key to go back to.
            Step::Instead => &[Choice::Refuse],
        }
    }
}

/// A proposal the person has yet to answer.
#[derive(Clone, Debug)]
struct Asked {
    /// Its card, once the cards have it.
    card: Option<Id>,
    /// Whether that has shown.
    shown: bool,
    /// Where in the line that goes.
    place: Place,
    object: ObjectId,
    bundle: String,
    app: String,
    command: String,
    label: String,
    /// The key the app proposed.
    proposed: String,
    /// The key the card offers now.
    key: Parsed,
    step: Step,
    note: Option<String>,
}

impl Asked {
    /// The card that asks the person.
    fn sheet(&self) -> Sheet {
        let choices = self.step.choices();
        let mut parts = match self.step {
            Step::Ask => {
                let asks = Words::new().name(&self.app);
                vec![
                    Part::Sentence(asks.say(" wants a shortcut that works in every window.")),
                    Part::Line { label: "For".into(), value: self.label.clone() },
                    Part::Line { label: "Key".into(), value: self.key.written.clone() },
                ]
            }
            Step::Press => {
                let asks = Words::new().say("Press the keys you want for “");
                vec![
                    Part::Sentence(asks.name(&self.label).say("”.")),
                    Part::Quiet(Words::new().say("Escape goes back.")),
                ]
            }
            Step::Instead => {
                let asks = Words::new().name(&self.app);
                let wants = " wants a shortcut that works in every window, for “";
                vec![Part::Sentence(asks.say(wants).name(&self.label).say("”."))]
            }
        };
        parts.extend(
            self.note
                .as_ref()
                .map(|note| Part::Flag { warns: true, words: Words::new().say(note) }),
        );
        Sheet {
            about: "Shortcut",
            locked: false,
            icon: Icon::Key,
            parts,
            buttons: choices.iter().map(|choice| choice.button()).collect(),
            default: choices.len() - 1,
            takes_key: self.step != Step::Ask,
        }
    }
}

/// An argument that is `text`.
fn text(of: &str) -> Argument<ObjectId, RawFd> {
    let cleaned = of.replace('\0', " ");
    Argument::Str(Some(Box::new(CString::new(cleaned).unwrap_or_default())))
}

/// What the card says of a key that cannot be had.
fn note(reason: Reason, key: &str) -> String {
    match reason {
        Reason::Kept => format!("{key} is kept by the desktop. Press another key."),
        Reason::Taken => format!("{key} is held by another program. Press another key."),
        Reason::Types => format!("{key} types. Hold Ctrl, Alt or Super with it."),
        _ => "That cannot be a shortcut. Press another key.".to_owned(),
    }
}

/// The global's and each program's shortcuts, and what the person has
/// chosen.
#[derive(Debug)]
pub struct Shortcuts {
    display: DisplayHandle,
    layout: Layout,
    typing: Keymap,
    /// The desktop's own keys, which go before any app's.
    pub own: keys::Table,
    objects: Vec<Bound>,
    entries: Vec<Entry>,
    held: Vec<Held>,
    /// The proposals the person has yet to answer.
    asking: Vec<Asked>,
    /// The cards of those whose app is gone or proposed again.
    gone: Vec<Id>,
    /// The apps that are being started for a key that was pressed.
    waking: Waking,
    /// The apps that wait for their next card.
    pauses: Pauses,
    kept: Kept,
    /// The apps of a later maker of their ID, by their full ID. None until
    /// bundled(8) said them ([`Shortcuts::await_makers`]).
    makers: Option<BTreeMap<String, u32>>,
    /// The proposals that wait for that, each by its object, with the command,
    /// the label and the key.
    early: Vec<(ObjectId, [String; 3])>,
    /// What the person chose since this was last asked, for their
    /// settings file.
    chose: Vec<settings::Choice>,
    locked: bool,
    front: bool,
}

impl Shortcuts {
    /// No shortcut, for a desktop that serves on `display` whose
    /// keyboard has the layout `typing`.
    pub fn new(display: &DisplayHandle, typing: Keymap) -> Shortcuts {
        Shortcuts {
            display: display.clone(),
            own: keys::Table::built(&typing),
            layout: Layout::new(typing.clone()),
            typing,
            objects: Vec::new(),
            entries: Vec::new(),
            held: Vec::new(),
            asking: Vec::new(),
            gone: Vec::new(),
            waking: Waking::default(),
            pauses: Pauses::default(),
            kept: Kept::new(),
            makers: Some(BTreeMap::new()),
            early: Vec::new(),
            chose: Vec::new(),
            locked: false,
            front: false,
        }
    }

    /// The keyboard has the layout `typing`, whose keys type the
    /// characters a shortcut names. Told once, before a program
    /// connects.
    pub fn set_layout(&mut self, typing: Keymap) {
        self.own = keys::Table::built(&typing);
        self.layout = Layout::new(typing.clone());
        self.typing = typing;
    }

    /// The desktop's own keys are those of `table`, with the person's
    /// changes in it.
    pub fn set_own(&mut self, table: desktop_keys::Table) {
        // The settings are read for other things far more often.
        if !self.own.is_of(&table) {
            self.own = keys::Table::new(table, &self.typing);
        }
    }

    /// Sends the event `opcode` with `args` from `object`. An object
    /// whose program is gone hears nothing.
    fn tell(&self, object: &ObjectId, opcode: u16, args: Vec<Argument<ObjectId, RawFd>>) {
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        let _ = self.display.backend_handle().send_event(event);
    }

    fn refuse(&self, object: &ObjectId, command: &str, reason: Reason) {
        self.tell(object, object::REFUSED, vec![text(command), Argument::Uint(reason as u32)]);
    }

    /// What the person chose, which the settings are read as: replaces
    /// what is kept. An app that runs is told of each command that the
    /// person gave another key or none since, as in Settings, and what was
    /// chosen holds from then on. The desktop's own keys are to be set
    /// before ([`Shortcuts::set_own`]).
    pub fn set_kept(&mut self, kept: &Kept) {
        let before = std::mem::replace(&mut self.kept, kept.clone());
        let chosen = |kept: &Kept, said: &str, command: &str| {
            kept.get(said).and_then(|commands| commands.get(command)).cloned()
        };
        let mut told = Vec::new();
        for bound in &self.objects {
            let Some(bundle) = &bound.bundle else { continue };
            let Some(said) = self.said(bundle) else { continue };
            for command in &bound.commands {
                let key = chosen(kept, &said, command);
                // What was chosen on a card is kept before the file has it.
                if key.is_some() && key != chosen(&before, &said, command) {
                    told.push((bound.id.clone(), bundle.clone(), command.clone()));
                }
            }
        }
        // Each gives up what it had before any is given keys, as one may
        // have been given another's.
        for (id, _, command) in &told {
            let down = |held: &Held| held.object == *id && held.command == *command;
            if self.held.iter().any(down) {
                self.tell(id, object::RELEASED, vec![text(command)]);
            }
            self.withdraw(monotonic_ns(), id, command);
        }
        for (id, bundle, command) in told {
            match self.chosen(&bundle, &command) {
                Chosen::Declined => self.refuse(&id, &command, Reason::Declined),
                Chosen::Key(key) => self.answer(&id, (&bundle, &command), "", key),
                Chosen::Nothing => self.refuse(&id, &command, Reason::InvalidKey),
            }
        }
    }

    /// bundled says which apps are of a later maker of their ID, as in a screen
    /// session: until it does no app has a key, as it might be one that the
    /// person gave another maker's app.
    pub fn await_makers(&mut self) {
        self.makers = None;
    }

    /// The apps of a later maker of their ID are `makers`. Those that proposed
    /// a key before this was known are answered at `now_ns`.
    pub fn set_makers(&mut self, now_ns: u64, makers: BTreeMap<String, u32>) {
        self.makers = Some(makers);
        for (id, [command, label, key]) in std::mem::take(&mut self.early) {
            // It was looked at as it came.
            let _ = self.propose(now_ns, &id, [&command, &label, &key]);
        }
    }

    /// The name by which what the person chose for the app of `bundle` is kept,
    /// once it is known of whom the app is.
    fn said(&self, bundle: &str) -> Option<String> {
        let later = self.makers.as_ref()?.get(bundle);
        Some(said_of(bundle, later.copied().unwrap_or(0)))
    }

    /// What the person chose since this was last asked, for their
    /// settings file.
    pub fn take_chose(&mut self) -> Vec<settings::Choice> {
        core::mem::take(&mut self.chose)
    }

    /// Whether the session is locked, and whether this desktop is in
    /// front on the screens, as sessiond and the screens say. No
    /// shortcut fires while the session is locked or the desktop is
    /// not in front, and a key that is down then is let go.
    pub fn set_session(&mut self, locked: bool, front: bool) {
        (self.locked, self.front) = (locked, front);
        if locked || !front {
            for held in std::mem::take(&mut self.held) {
                self.tell(&held.object, object::RELEASED, vec![text(&held.command)]);
            }
        }
    }

    /// A program made the object `id`. An app is the bundle `bundle`,
    /// which the card calls `app`.
    pub fn bound(&mut self, id: ObjectId, bundle: Option<String>, app: &str) {
        let commands = Vec::new();
        if let Some(bundle) = &bundle {
            self.runs_waiting(&id, bundle, monotonic_ns());
        }
        self.objects.push(Bound { id, bundle, app: shown(app), commands });
    }

    /// The object `id` is gone at `now_ns`, or its program is: its
    /// shortcuts stop working, and its proposals are dropped.
    pub fn unbound(&mut self, now_ns: u64, id: &ObjectId) {
        for gone in self.objects.extract_if(.., |bound| bound.id == *id) {
            if let Some(bundle) = &gone.bundle {
                self.waking.ended(bundle);
            }
        }
        self.entries.retain(|entry| entry.object != *id);
        self.held.retain(|held| held.object != *id);
        self.early.retain(|(object, _)| object != id);
        self.drop_asked(now_ns, |asked| asked.object == *id);
    }

    /// Drops the proposals that `is` finds, which their app takes back at
    /// `now_ns`, and their cards.
    fn drop_asked(&mut self, now_ns: u64, is: impl Fn(&Asked) -> bool) {
        for asked in self.asking.extract_if(.., |asked| is(asked)) {
            if asked.shown {
                self.pauses.took_back(now_ns, &asked.bundle);
            }
            self.gone.extend(asked.card);
        }
    }

    /// Why `chord` cannot be the key of `command` of the bundle
    /// `bundle`: [`Chord::refusal`], or another app or command holds
    /// it, or the person chose it for another, running or not.
    fn why_not(&self, bundle: &str, command: &str, chord: Chord) -> Option<Reason> {
        if let Some(reason) = chord.refusal(&self.own) {
            return Some(reason);
        }
        let other = |entry: &&Entry| entry.bundle != bundle || entry.command != command;
        let held = self.entries.iter().filter(other).any(|entry| entry.key.chord.clashes(chord));
        let said = self.said(bundle);
        let chosen = self.kept.iter().any(|(kept_for, commands)| {
            commands.iter().any(|(kept_command, key)| {
                (Some(kept_for) != said.as_ref() || kept_command != command)
                    && self.layout.read(key).is_ok_and(|kept| kept.chord.clashes(chord))
            })
        });
        (held || chosen).then_some(Reason::Taken)
    }

    /// The program of the object `id` proposes at `now_ns` the key `key`
    /// for the command `command`, which `label` names.
    ///
    /// # Errors
    ///
    /// What the program did wrong.
    pub fn propose(
        &mut self,
        now_ns: u64,
        id: &ObjectId,
        [command, label, key]: [&str; 3],
    ) -> Result<(), Fault> {
        let fits = |text: &str, most: usize| !text.is_empty() && text.len() <= most;
        if !fits(command, COMMAND_MOST) || label.len() > LABEL_MOST || key.len() > KEY_MOST {
            return Err(Fault::BadText);
        }
        // The card names the command by its label alone, so one that shows
        // as nothing is none.
        let label = consent::plain(label);
        let label = label.trim();
        if label.is_empty() {
            return Err(Fault::BadText);
        }
        let Some(bound) = self.objects.iter_mut().find(|bound| bound.id == *id) else {
            return Ok(());
        };
        if !bound.commands.iter().any(|known| known == command) {
            if bound.commands.len() >= COMMANDS_MOST {
                return Err(Fault::TooMany);
            }
            bound.commands.push(command.to_owned());
        }
        let Some(bundle) = bound.bundle.clone() else {
            self.refuse(id, command, Reason::NoApp);
            return Ok(());
        };
        let app = bound.app.clone();
        self.withdraw(now_ns, id, command);
        if self.makers.is_none() {
            self.early.push((id.clone(), [command, label, key].map(str::to_owned)));
            return Ok(());
        }
        match self.layout.read(key) {
            Ok(proposed) => {
                self.consider(now_ns, id, (&bundle, &app), (command, label), proposed);
            }
            Err(reason) => self.refuse(id, command, reason),
        }
        Ok(())
    }

    /// What the person chose of `command` of the bundle `bundle`
    /// before.
    fn chosen(&self, bundle: &str, command: &str) -> Chosen {
        let commands = self.said(bundle).and_then(|said| self.kept.get(&said));
        match commands.and_then(|commands| commands.get(command)) {
            None => Chosen::Nothing,
            Some(key) if key.is_empty() => Chosen::Declined,
            // A key that does not read, as in a file written by hand, is
            // asked again.
            Some(key) => self.layout.read(key).map_or(Chosen::Nothing, Chosen::Key),
        }
    }

    /// Answers the proposal of the key `proposed` for `command` of the
    /// app `app` of the bundle `bundle`: from what the person chose
    /// before, or at once if the key cannot be had or the app has to wait
    /// for its next card at `now_ns`, or by asking.
    fn consider(
        &mut self,
        now_ns: u64,
        id: &ObjectId,
        (bundle, app): (&str, &str),
        (command, label): (&str, &str),
        proposed: Parsed,
    ) {
        match self.chosen(bundle, command) {
            Chosen::Declined => return self.refuse(id, command, Reason::Declined),
            Chosen::Key(chosen) => {
                return self.answer(id, (bundle, command), &proposed.written, chosen);
            }
            Chosen::Nothing => {}
        }
        // A key that the desktop keeps or that another has is for the person
        // to give another in place of. One that types is the app's mistake.
        let why = self.why_not(bundle, command, proposed.chord);
        let (step, note) = match why {
            None => (Step::Ask, None),
            Some(reason @ (Reason::Kept | Reason::Taken)) => {
                (Step::Instead, Some(note(reason, &proposed.written)))
            }
            Some(reason) => return self.refuse(id, command, reason),
        };
        // An app's cards wait no deeper than the commands it may propose
        // for, however many objects it binds: more is refused as the
        // person's refusal, the one reason that says nothing of the key,
        // and nothing is kept of it. So is what it proposes in a pause.
        let waiting = self.asking.iter().filter(|asked| asked.bundle == bundle).count();
        if waiting >= COMMANDS_MOST || self.pauses.holds(now_ns, bundle) {
            return self.refuse(id, command, Reason::Declined);
        }
        self.asking.push(Asked {
            card: None,
            shown: false,
            place: Place::Patient,
            object: id.clone(),
            bundle: bundle.to_owned(),
            app: app.to_owned(),
            command: command.to_owned(),
            label: label.to_owned(),
            proposed: proposed.written.clone(),
            key: proposed,
            step,
            note,
        });
    }

    /// Drops what the object `id` has of `command` at `now_ns`: its
    /// shortcut, a proposal that waits for the person, and the key that is
    /// down.
    fn withdraw(&mut self, now_ns: u64, id: &ObjectId, command: &str) {
        let same = |object: &ObjectId, other: &str| object == id && other == command;
        self.entries.retain(|entry| !same(&entry.object, &entry.command));
        self.held.retain(|held| !same(&held.object, &held.command));
        self.early.retain(|(object, [early, ..])| !same(object, early));
        self.drop_asked(now_ns, |asked| same(&asked.object, &asked.command));
    }

    /// Gives the command `(bundle, command)` of the object `id` the key
    /// `key`, which the person chose in place of `proposed`, or says
    /// why it cannot have it.
    fn answer(
        &mut self,
        id: &ObjectId,
        (bundle, command): (&str, &str),
        proposed: &str,
        key: Parsed,
    ) {
        if let Some(reason) = self.why_not(bundle, command, key.chord) {
            self.refuse(id, command, reason);
            return;
        }
        let opcode = if key.written == proposed { object::ACCEPTED } else { object::CHANGED };
        self.tell(id, opcode, vec![text(command), text(&key.written)]);
        if self.waking.take(bundle, command, monotonic_ns()) {
            // The key that started the app may be up by now.
            self.tell(id, object::PRESSED, vec![text(command)]);
            self.tell(id, object::RELEASED, vec![text(command)]);
        }
        let (object, bundle, command) = (id.clone(), bundle.to_owned(), command.to_owned());
        self.entries.push(Entry { object, bundle, command, key });
    }

    /// Keeps the person's answer for the command of the bundle: the
    /// key, or no text for a refusal.
    fn keep(&mut self, bundle: &str, command: &str, key: &str) {
        let Some(said) = self.said(bundle) else { return };
        self.kept.entry(said.clone()).or_default().insert(command.to_owned(), key.to_owned());
        self.chose.push(settings::Choice {
            group: GROUP,
            entry: Some(said),
            key: command.to_owned(),
            value: key.into(),
            layout: None,
        });
    }

    /// The accepted shortcut that pressing the key `code` with `held`
    /// held down is, if there is one and the session is unlocked with
    /// this desktop in front. The program that owns it is sent
    /// `pressed`, and an app that does not run is started for it; the key
    /// is the desktop's and goes to no other program.
    pub fn fired(&mut self, held: &ModifiersState, code: u16) -> Option<Fired> {
        if self.locked || !self.front {
            return None;
        }
        let Some(entry) = self.entries.iter().find(|entry| entry.key.chord.is(held, code)) else {
            let sleeps = self.kept_as(held, code)?;
            self.waking.wake(&sleeps.bundle, &sleeps.command, monotonic_ns());
            return Some(sleeps);
        };
        let down = |other: &Held| other.object == entry.object && other.command == entry.command;
        if !self.held.iter().any(down) {
            self.tell(&entry.object, object::PRESSED, vec![text(&entry.command)]);
            let (object, command) = (entry.object.clone(), entry.command.clone());
            self.held.push(Held { object, command, chord: entry.key.chord });
        }
        let handle = self.display.backend_handle();
        let program = handle.get_client(entry.object.clone()).ok();
        Some(Fired { bundle: entry.bundle.clone(), command: entry.command.clone(), program })
    }

    /// The shortcut the person chose the key `code` with `held` held down
    /// for, of an app that does not run.
    fn kept_as(&self, held: &ModifiersState, code: u16) -> Option<Fired> {
        // No key alone is a shortcut, so what is typed is not looked up.
        if !(held.ctrl || held.alt || held.logo) {
            return None;
        }
        let runs =
            |bundle: &str| self.objects.iter().any(|bound| bound.bundle.as_deref() == Some(bundle));
        let is_this = |key: &String| {
            let read = self.layout.read(key).map(|key| key.chord);
            read.is_ok_and(|chord| chord.is(held, code) && chord.refusal(&self.own).is_none())
        };
        self.kept.iter().find_map(|(said, commands)| {
            let bundle = id_said(said);
            // What was said of another maker's app starts no app.
            if runs(bundle) || self.said(bundle).as_ref() != Some(said) {
                return None;
            }
            let (command, _) = commands.iter().find(|(_, key)| is_this(key))?;
            Some(Fired { bundle: bundle.to_owned(), command: command.clone(), program: None })
        })
    }

    /// Has `start` start the apps a key was pressed for, each once, which
    /// returns the request's number.
    pub fn start_apps(&mut self, start: impl FnMut(&str) -> Option<u32>) {
        self.waking.start(start);
    }

    /// The request `serial` to start an app started none.
    pub fn not_started(&mut self, serial: u32) {
        self.waking.failed(serial);
    }

    /// The key `code` was let go: each shortcut it or a modifier of it
    /// is part of is sent `released`.
    pub fn released(&mut self, code: u16) {
        let (ended, held): (Vec<Held>, Vec<Held>) =
            std::mem::take(&mut self.held).into_iter().partition(|held| held.chord.ends_with(code));
        self.held = held;
        for held in ended {
            self.tell(&held.object, object::RELEASED, vec![text(&held.command)]);
        }
    }

    /// Has the `cards` ask what waits for the person at `now_ns`, and no
    /// more what does not.
    pub fn settle(&mut self, now_ns: u64, dress: &Dress, cards: &mut Cards) {
        for gone in std::mem::take(&mut self.gone) {
            cards.withdraw(dress, now_ns, gone);
        }
        for asked in self.asking.iter_mut().filter(|asked| asked.card.is_none()) {
            let owner = Owner::App(asked.bundle.clone());
            asked.card = Some(cards.ask(now_ns, owner, asked.place, asked.sheet()));
        }
    }

    /// Of the card `id`, `told` was told at `now_ns`. Returns whether it is
    /// a card of these.
    pub fn told(
        &mut self,
        now_ns: u64,
        dress: &Dress,
        cards: &mut Cards,
        id: Id,
        told: Told,
    ) -> bool {
        let Some(at) = self.asking.iter().position(|asked| asked.card == Some(id)) else {
            return false;
        };
        match told {
            Told::Shown => self.asking[at].shown = true,
            Told::Unanswered => {
                let asked = self.asking.remove(at);
                self.refuse(&asked.object, &asked.command, Reason::Declined);
                self.pause(now_ns, &asked.bundle);
            }
            // The person did not leave it unanswered: they were not there,
            // or it never showed.
            Told::Waited | Told::Away => {
                let asked = self.asking.remove(at);
                self.refuse(&asked.object, &asked.command, Reason::Declined);
            }
            Told::Answered(answer) => {
                if let Some(choice) = self.asking[at].step.choices().get(answer.button) {
                    self.choose(now_ns, dress, cards, at, *choice);
                }
            }
        }
        true
    }

    /// A card of `bundle` brought no yes at `now_ns`: the app has its next
    /// one after a pause, and what it has waiting is refused with it.
    fn pause(&mut self, now_ns: u64, bundle: &str) {
        self.pauses.begin(now_ns, bundle);
        let waited: Vec<Asked> =
            self.asking.extract_if(.., |asked| asked.bundle == bundle).collect();
        for asked in waited {
            self.refuse(&asked.object, &asked.command, Reason::Declined);
            self.gone.extend(asked.card);
        }
    }

    /// The person chose the button `choice` of the card of the proposal at
    /// place `at`, at `now_ns`.
    fn choose(&mut self, now_ns: u64, dress: &Dress, cards: &mut Cards, at: usize, choice: Choice) {
        match choice {
            Choice::ChangeKey => self.go(dress, cards, at, Step::Press, None),
            Choice::Back => self.go(dress, cards, at, Step::Ask, None),
            Choice::Refuse => {
                let asked = self.asking.remove(at);
                self.keep(&asked.bundle, &asked.command, "");
                self.refuse(&asked.object, &asked.command, Reason::Declined);
                self.pause(now_ns, &asked.bundle);
            }
            Choice::Allow => {
                let asked = self.asking.remove(at);
                self.pauses.forget(&asked.bundle);
                let why = self.why_not(&asked.bundle, &asked.command, asked.key.chord);
                if let Some(reason) = why {
                    // Another app was given the key while the card waited.
                    // The next card asks for another.
                    let note = Some(note(reason, &asked.key.written));
                    let (step, place) = (Step::Instead, Place::Next);
                    let (card, shown) = (None, false);
                    self.asking.push(Asked { card, shown, place, step, note, ..asked });
                } else {
                    self.keep(&asked.bundle, &asked.command, &asked.key.written);
                    let names = (&asked.bundle[..], &asked.command[..]);
                    self.answer(&asked.object, names, &asked.proposed, asked.key);
                }
            }
        }
    }

    /// The card of the proposal at place `at` goes to `step`, with `note`.
    fn go(
        &mut self,
        dress: &Dress,
        cards: &mut Cards,
        at: usize,
        step: Step,
        note: Option<String>,
    ) {
        let asked = &mut self.asking[at];
        (asked.step, asked.note) = (step, note);
        if let Some(card) = asked.card {
            cards.change(dress, card, asked.sheet());
        }
    }

    /// The person pressed the key `code` with `held` held down. While the
    /// card that shows waits for a key ([`Cards::waits_for_key`]), the key
    /// is the card's: returns whether it was. A modifier is never, so that
    /// a chord can be made; Escape alone goes back to the card's first
    /// question.
    pub fn key(
        &mut self,
        dress: &Dress,
        cards: &mut Cards,
        held: &ModifiersState,
        code: u16,
    ) -> bool {
        let Some(card) = cards.waits_for_key().filter(|_| !keys::modifier(code)) else {
            return false;
        };
        let Some(at) = self.asking.iter().position(|asked| asked.card == Some(card)) else {
            return false;
        };
        let bare = !(held.ctrl || held.alt || held.shift || held.logo);
        if code == KEY_ESC && bare {
            if self.asking[at].step == Step::Press {
                self.go(dress, cards, at, Step::Ask, None);
            }
            return true;
        }
        let asked = &self.asking[at];
        let wrong = match self.layout.pressed(held, code) {
            None => note(Reason::InvalidKey, ""),
            Some(pressed) => match self.why_not(&asked.bundle, &asked.command, pressed.chord) {
                Some(reason) => note(reason, &pressed.written),
                None => {
                    self.asking[at].key = pressed;
                    self.go(dress, cards, at, Step::Ask, None);
                    return true;
                }
            },
        };
        let step = self.asking[at].step;
        self.go(dress, cards, at, step, Some(wrong));
        true
    }
}

/// The three texts of a `propose` request, or what the program did
/// wrong; `None` for a request of another shape.
fn texts(args: &[Argument<ObjectId, OwnedFd>]) -> Option<Result<[&str; 3], Fault>> {
    let [Argument::Str(Some(command)), Argument::Str(Some(label)), Argument::Str(Some(key))] = args
    else {
        return None;
    };
    fn read(text: &CString) -> Result<&str, Fault> {
        text.to_str().map_err(|_| Fault::BadText)
    }
    Some(read(command).and_then(|command| Ok([command, read(label)?, read(key)?])))
}

/// What a program that has the global is given: the global itself,
/// which each object is made from, and the object's data. Neither keeps
/// anything: what an object knows is in [`Shortcuts`].
#[derive(Debug)]
struct Offer;

/// Offers the global on `display`. It stays for as long as the display
/// does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(
        &GLOBAL_SHORTCUTS,
        GLOBAL_SHORTCUTS.version,
        Arc::new(Offer),
    )
}

impl GlobalHandler<Shell> for Offer {
    fn bind(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        _global: GlobalId,
        id: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        let data: Option<Arc<dyn ClientData>> = handle.get_client_data(client).ok();
        let peer = data.as_ref().and_then(|data| data.downcast_ref::<Peer>());
        let bundle = peer.and_then(Peer::app).map(str::to_owned);
        let named = peer.filter(|_| bundle.is_some());
        let app = named.map_or_default(|peer| names_of(peer).app);
        shell.shortcuts.bound(id, bundle, &app);
        self
    }
}

impl ObjectData<Shell> for Offer {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // `destroy` has no arguments and is told of in `destroyed`.
        if request.opcode != object::PROPOSE {
            return None;
        }
        let proposal = texts(&request.args[..])
            .unwrap_or(Err(Fault::BadText))
            .and_then(|texts| shell.shortcuts.propose(monotonic_ns(), &request.sender_id, texts));
        match proposal {
            Ok(()) => {}
            Err(Fault::BadText) => {
                let said = c"a command or a label is empty, or a text is too long or not UTF-8";
                handle.post_error(request.sender_id, object::BAD_TEXT, said.to_owned());
            }
            Err(Fault::TooMany) => {
                let said = c"the program proposed for more commands than it may";
                handle.post_error(request.sender_id, object::TOO_MANY, said.to_owned());
            }
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        id: ObjectId,
    ) {
        shell.shortcuts.unbound(monotonic_ns(), &id);
    }
}
