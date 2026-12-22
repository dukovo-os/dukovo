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
//! what windowd or the desktop keeps (`keys.rs`'s chords, the window
//! manager's, the secure key, the screen reader's), and a key another
//! app holds is refused too. Each is answered `refused` at once, and
//! nothing is kept of it.
//!
//! **Whose.** The person's answers are kept for a bundle's ID, which
//! the runner of its sandbox vouched for when the app connected
//! ([`crate::clients`]) and which no app chooses. A program that is no
//! bundle's has no shortcut. An app hears of its own commands alone: an
//! event goes to the object that proposed the command.
//!
//! **The card.** A proposal that can be had and was never answered is
//! put to the person on a card ([`window_frame::card`]), one at a time,
//! naming the app, the label and the key. Allow keeps the key, Change
//! key takes the next chord the person presses, and Don't allow keeps a
//! refusal. Each answer is kept in the person's settings
//! (`global_shortcuts` in windowd.json(5)) and the app is not asked
//! again. A card that is not answered in [`ASK_WITHIN_NS`] goes, the
//! app is told `refused` and nothing is kept, so the app asks again
//! when it next starts.
//!
//! **When.** [`Shortcuts::fired`] finds the accepted shortcut a key
//! press is, and fires none while the session is locked or this desktop
//! is not in front ([`Shortcuts::set_session`]). The desktop's key path
//! (`desktop.rs`, `keyed`) asks it before it gives a key to the program
//! that has the keyboard, and tells it of each release
//! ([`Shortcuts::released`]). The card is drawn and answered through
//! [`Shortcuts::settle`], [`Shortcuts::over`], [`Shortcuts::point`],
//! [`Shortcuts::press`], [`Shortcuts::release`] and
//! [`Shortcuts::key`].
//!
//! The tests are in `global_shortcuts/tests.rs`, and the keys' in
//! `chord.rs`.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::CString;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::Arc;

use input::abi::KEY_ESC;
use keymap::Keymap;
use smithay::input::keyboard::ModifiersState;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::card::{Card, Choice, Step};
use window_protocols::global_shortcuts::{
    COMMAND_MOST, COMMANDS_MOST, GLOBAL_SHORTCUTS, KEY_MOST, LABEL_MOST, Reason, object,
};

use crate::clients::Peer;
use crate::keys;
use crate::look::Dress;
use crate::picture::On;
use crate::scene::Over;
use crate::session_protocol::names_of;
use crate::settings;
use crate::shell::Shell;

mod chord;
mod showing;
#[cfg(test)]
mod tests;

pub use chord::{Chord, Layout, Parsed, is_key};
use showing::Showing;

/// How long a card waits for the person's answer, in nanoseconds.
pub const ASK_WITHIN_NS: u64 = 60_000_000_000;

/// What the person has chosen, by bundle ID and then command ID: the
/// key, or no text for a shortcut they did not allow.
pub type Kept = BTreeMap<String, BTreeMap<String, String>>;

/// The group of windowd.json(5) that holds [`Kept`].
pub const GROUP: &str = "global_shortcuts";

/// What a program did wrong, which ends its connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A text is empty where it may not be, too long or not UTF-8.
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
    /// The app's program, which was sent it.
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

/// A proposal the person has yet to answer.
#[derive(Clone, Debug)]
struct Asked {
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
    fn card(&self) -> Card<'_> {
        Card {
            step: self.step,
            app: &self.app,
            label: &self.label,
            key: &self.key.written,
            note: self.note.as_deref(),
        }
    }
}

/// An argument that is `text`.
fn text(of: &str) -> Argument<ObjectId, RawFd> {
    let cleaned = of.replace('\0', " ");
    Argument::Str(Some(Box::new(CString::new(cleaned).unwrap_or_default())))
}

/// `text` for a card: each control character is a space, so that no
/// program draws a line break or a mark of its own.
fn plain(text: &str) -> String {
    text.chars().map(|character| if shown_as_is(character) { character } else { ' ' }).collect()
}

/// Whether `character` of an app's words shows on the card as it is: not
/// a control, nor a character that formats, as the marks that turn the
/// direction of text or join or part letters unseen do, which would let
/// a label reorder or hide the card's own words.
fn shown_as_is(character: char) -> bool {
    // Unicode's characters of the general category Cf, Format.
    let formats = matches!(
        u32::from(character),
        0xAD | 0x600..=0x605
            | 0x61C
            | 0x6DD
            | 0x70F
            | 0x890..=0x891
            | 0x8E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    );
    !character.is_control() && !formats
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
    objects: Vec<Bound>,
    entries: Vec<Entry>,
    held: Vec<Held>,
    /// The proposals the person has yet to answer; the first is the
    /// card that shows.
    asking: VecDeque<Asked>,
    showing: Option<Showing>,
    /// When the card that shows was first shown, on the monotonic
    /// clock.
    shown_at: u64,
    kept: Kept,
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
            layout: Layout::new(typing),
            objects: Vec::new(),
            entries: Vec::new(),
            held: Vec::new(),
            asking: VecDeque::new(),
            showing: None,
            shown_at: 0,
            kept: Kept::new(),
            chose: Vec::new(),
            locked: false,
            front: false,
        }
    }

    /// The keyboard has the layout `typing`, whose keys type the
    /// characters a shortcut names. Told once, before a program
    /// connects.
    pub fn set_layout(&mut self, typing: Keymap) {
        self.layout = Layout::new(typing);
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
    /// what is kept.
    pub fn set_kept(&mut self, kept: &Kept) {
        self.kept.clone_from(kept);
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
        self.objects.push(Bound { id, bundle, app: plain(app), commands });
    }

    /// The object `id` is gone, or its program is: its shortcuts stop
    /// working, and its proposals are dropped.
    pub fn unbound(&mut self, id: &ObjectId) {
        self.objects.retain(|bound| bound.id != *id);
        self.entries.retain(|entry| entry.object != *id);
        self.held.retain(|held| held.object != *id);
        let was_front = self.asking.front().is_some_and(|asked| asked.object == *id);
        self.asking.retain(|asked| asked.object != *id);
        if was_front {
            self.showing = None;
        }
    }

    /// Why `chord` cannot be the key of `command` of the bundle
    /// `bundle`: [`Chord::refusal`], or another app or command holds
    /// it, or the person chose it for another, running or not.
    fn why_not(&self, bundle: &str, command: &str, chord: Chord) -> Option<Reason> {
        if let Some(reason) = chord.refusal() {
            return Some(reason);
        }
        let other = |entry: &&Entry| entry.bundle != bundle || entry.command != command;
        let held = self.entries.iter().filter(other).any(|entry| entry.key.chord.clashes(chord));
        let chosen = self.kept.iter().any(|(kept_for, commands)| {
            commands.iter().any(|(kept_command, key)| {
                (kept_for != bundle || kept_command != command)
                    && self.layout.read(key).is_ok_and(|kept| kept.chord.clashes(chord))
            })
        });
        (held || chosen).then_some(Reason::Taken)
    }

    /// The program of the object `id` proposes the key `key` for the
    /// command `command`, which `label` names.
    ///
    /// # Errors
    ///
    /// What the program did wrong.
    pub fn propose(
        &mut self,
        id: &ObjectId,
        [command, label, key]: [&str; 3],
    ) -> Result<(), Fault> {
        let fits = |text: &str, most: usize| !text.is_empty() && text.len() <= most;
        if !fits(command, COMMAND_MOST) || !fits(label, LABEL_MOST) || key.len() > KEY_MOST {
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
        self.withdraw(id, command);
        match self.layout.read(key) {
            Ok(proposed) => self.consider(id, (&bundle, &app), (command, &plain(label)), proposed),
            Err(reason) => self.refuse(id, command, reason),
        }
        Ok(())
    }

    /// What the person chose of `command` of the bundle `bundle`
    /// before.
    fn chosen(&self, bundle: &str, command: &str) -> Chosen {
        match self.kept.get(bundle).and_then(|commands| commands.get(command)) {
            None => Chosen::Nothing,
            Some(key) if key.is_empty() => Chosen::Declined,
            // A key that does not read, as in a file written by hand, is
            // asked again.
            Some(key) => self.layout.read(key).map_or(Chosen::Nothing, Chosen::Key),
        }
    }

    /// Answers the proposal of the key `proposed` for `command` of the
    /// app `app` of the bundle `bundle`: from what the person chose
    /// before, or at once if the key cannot be had, or by asking.
    fn consider(
        &mut self,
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
        if let Some(reason) = self.why_not(bundle, command, proposed.chord) {
            return self.refuse(id, command, reason);
        }
        // An app's cards wait no deeper than the commands it may propose
        // for, however many objects it binds: more is refused as the
        // person's refusal, the one reason that says nothing of the key,
        // and nothing is kept of it.
        if self.asking.iter().filter(|asked| asked.bundle == bundle).count() >= COMMANDS_MOST {
            return self.refuse(id, command, Reason::Declined);
        }
        self.asking.push_back(Asked {
            object: id.clone(),
            bundle: bundle.to_owned(),
            app: app.to_owned(),
            command: command.to_owned(),
            label: label.to_owned(),
            proposed: proposed.written.clone(),
            key: proposed,
            step: Step::Ask,
            note: None,
        });
    }

    /// Drops what the object `id` has of `command`: its shortcut, a
    /// proposal that waits for the person, and the key that is down.
    fn withdraw(&mut self, id: &ObjectId, command: &str) {
        let same = |object: &ObjectId, other: &str| object == id && other == command;
        self.entries.retain(|entry| !same(&entry.object, &entry.command));
        self.held.retain(|held| !same(&held.object, &held.command));
        let was_front =
            self.asking.front().is_some_and(|asked| same(&asked.object, &asked.command));
        self.asking.retain(|asked| !same(&asked.object, &asked.command));
        if was_front {
            self.showing = None;
        }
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
        let (object, bundle, command) = (id.clone(), bundle.to_owned(), command.to_owned());
        self.entries.push(Entry { object, bundle, command, key });
    }

    /// Keeps the person's answer for the command of the bundle: the
    /// key, or no text for a refusal.
    fn keep(&mut self, bundle: &str, command: &str, key: &str) {
        self.kept.entry(bundle.to_owned()).or_default().insert(command.to_owned(), key.to_owned());
        self.chose.push(settings::Choice {
            group: GROUP,
            entry: Some(bundle.to_owned()),
            key: command.to_owned(),
            value: key.into(),
        });
    }

    /// The accepted shortcut that pressing the key `code` with `held`
    /// held down is, if there is one and the session is unlocked with
    /// this desktop in front. The program that owns it is sent
    /// `pressed`; the key is the desktop's and goes to no other program.
    pub fn fired(&mut self, held: &ModifiersState, code: u16) -> Option<Fired> {
        if self.locked || !self.front {
            return None;
        }
        let entry = self.entries.iter().find(|entry| entry.key.chord.is(held, code))?;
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

    /// The time the card that shows is given up at, on the monotonic
    /// clock, if one shows.
    pub fn due(&self) -> Option<u64> {
        self.showing.as_ref().map(|_| self.shown_at.saturating_add(ASK_WITHIN_NS))
    }

    /// Shows the next card if none shows, on the screen `on`, and
    /// gives up one that was not answered in time: the app is told
    /// `refused`, and nothing is kept.
    pub fn settle(&mut self, now_ns: u64, dress: &Dress, on: On) {
        if self.due().is_some_and(|due| now_ns >= due) {
            if let Some(asked) = self.asking.pop_front() {
                self.refuse(&asked.object, &asked.command, Reason::Declined);
            }
            self.showing = None;
        }
        if self.showing.is_none()
            && let Some(asked) = self.asking.front()
        {
            self.showing = Some(Showing::new(dress, on, &asked.card()));
            self.shown_at = now_ns;
        }
    }

    /// Draws the card anew, for a change of the look.
    pub fn dress_in(&mut self, dress: &Dress) {
        self.redraw(dress);
    }

    fn redraw(&mut self, dress: &Dress) {
        if let (Some(showing), Some(asked)) = (&mut self.showing, self.asking.front()) {
            showing.draw(dress, &asked.card());
        }
    }

    /// The card that shows, over the windows.
    pub fn over(&self) -> Option<Over<'_>> {
        self.showing.as_ref().map(Showing::over)
    }

    /// The card's area of the desktop, if one shows.
    pub fn area(&self) -> Option<Rectangle<i32, Logical>> {
        self.showing.as_ref().map(Showing::area)
    }

    /// The pointer is at the place `at`. Returns whether the card
    /// changed.
    pub fn point(&mut self, dress: &Dress, at: Point<f64, Logical>) -> bool {
        let changed = self.showing.as_mut().is_some_and(|showing| showing.point(at));
        if changed {
            self.redraw(dress);
        }
        changed
    }

    /// The pointer's button went down at `at`. Returns whether that is
    /// on the card, whose press and release no window is given.
    pub fn press(&mut self, at: Point<f64, Logical>, code: u16) -> bool {
        self.showing.as_mut().is_some_and(|showing| showing.press(at, code))
    }

    /// The pointer's button went up at `at`: a button the press was on
    /// is chosen. Returns whether the press was the card's.
    pub fn release(&mut self, dress: &Dress, at: Point<f64, Logical>, code: u16) -> bool {
        let Some(showing) = &mut self.showing else { return false };
        let (consumed, chosen) = showing.release(at, code);
        if let Some(choice) = chosen {
            self.choose(dress, choice);
        }
        consumed
    }

    /// The person chose the button `choice` of the card that shows.
    fn choose(&mut self, dress: &Dress, choice: Choice) {
        let Some(asked) = self.asking.front().cloned() else { return };
        match choice {
            Choice::ChangeKey => self.go(Step::Press, None),
            Choice::Back => self.go(Step::Ask, None),
            Choice::Refuse => {
                self.keep(&asked.bundle, &asked.command, "");
                self.refuse(&asked.object, &asked.command, Reason::Declined);
                self.done();
            }
            Choice::Allow => {
                let why = self.why_not(&asked.bundle, &asked.command, asked.key.chord);
                if let Some(reason) = why {
                    self.go(Step::Press, Some(note(reason, &asked.key.written)));
                } else {
                    self.keep(&asked.bundle, &asked.command, &asked.key.written);
                    let names = (&asked.bundle[..], &asked.command[..]);
                    self.answer(&asked.object, names, &asked.proposed, asked.key.clone());
                    self.done();
                }
            }
        }
        self.redraw(dress);
    }

    /// The card that shows goes to `step`, with `note`.
    fn go(&mut self, step: Step, note: Option<String>) {
        if let Some(asked) = self.asking.front_mut() {
            (asked.step, asked.note) = (step, note);
        }
    }

    /// The card that shows is answered.
    fn done(&mut self) {
        self.asking.pop_front();
        self.showing = None;
    }

    /// Whether the card that shows waits for the person to press the
    /// key they want, which windowd keeps from every program meanwhile.
    pub fn takes_keys(&self) -> bool {
        self.showing.is_some() && self.asking.front().is_some_and(|asked| asked.step == Step::Press)
    }

    /// The person pressed the key `code` with `held` held down. While
    /// the card waits for a key, the key is the card's: returns whether
    /// it was. A modifier is never, so that a chord can be made; Escape
    /// alone goes back to the card's first question.
    pub fn key(&mut self, dress: &Dress, held: &ModifiersState, code: u16) -> bool {
        if !self.takes_keys() || keys::modifier(code) {
            return false;
        }
        let bare = !(held.ctrl || held.alt || held.shift || held.logo);
        if code == KEY_ESC && bare {
            self.go(Step::Ask, None);
        } else if let Some(front) = self.asking.front() {
            let (bundle, command) = (front.bundle.clone(), front.command.clone());
            match self.layout.pressed(held, code) {
                None => {
                    let said = note(Reason::InvalidKey, "");
                    self.go(Step::Press, Some(said));
                }
                Some(pressed) => match self.why_not(&bundle, &command, pressed.chord) {
                    Some(reason) => {
                        let said = note(reason, &pressed.written);
                        self.go(Step::Press, Some(said));
                    }
                    None => {
                        if let Some(front) = self.asking.front_mut() {
                            front.key = pressed;
                        }
                        self.go(Step::Ask, None);
                    }
                },
            }
        }
        self.redraw(dress);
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
            .and_then(|texts| shell.shortcuts.propose(&request.sender_id, texts));
        match proposal {
            Ok(()) => {}
            Err(Fault::BadText) => {
                let said = c"a command, a label or a key is empty, too long or not UTF-8";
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
        shell.shortcuts.unbound(&id);
    }
}
