// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The permissions that an app asks for while it runs
//! (`dukovo_permissions_v1`, ADR 1270): when the person is asked, and with
//! which words.
//!
//! **Whoever asks is taken for hostile.** An app says what it asks for and
//! why, and nothing else it says counts. Who it is, its process, is what the
//! kernel said as it connected; which app that is, its name and what its
//! manifest asks for come from bundled(8) ([`link`]). bundled's word for the
//! app has to agree with that of the runner whose socket it came through.
//!
//! **Only what the person did asks**, and once ([`Acts`]): a key or a button
//! that the app was sent in the last second, or an act of theirs that reaches
//! it as no event.
//!
//! **The card** says what is asked for in windowd's words and quotes the
//! app's under them. One of an app's waits or shows at a time. After one
//! that brought no yes the app has its next after a pause ([`Pauses`]). What
//! no card ever asks, such as while bundled is away, is told as "not now",
//! which does not say why.
//!
//! **The answer** goes to bundled, and the app hears of it once bundled says
//! where the permission stands: what holds the app to it has it by then.
//! While bundled is away an app may nothing ([`Permissions::may`]).
//!
//! When an app says that it cannot ask, `log desktop windowd` has a line
//! that begins with `permissions:` and says why, once for each reason and
//! process.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::CString;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::Arc;

use manifest::bundle::permissions::at_use::{Ask, Holds, Kind, Said, State, Told as Heard};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use sysapi::time::monotonic_ns;
use window_frame::consent::Icon;
use window_protocols::permissions::{
    Outcome, PERMISSION_MOST, PERMISSIONS, REASON_MOST, State as Stands, object,
};

use crate::acts::Acts;
use crate::cards::{Button, Cards, Id, Owner, Part, Place, Sheet, Told, Words};
use crate::clients::Peer;
use crate::clipboard::input::Inputs;
use crate::consent::shown;
use crate::global_shortcuts::buttons::Button as PressedButton;
use crate::global_shortcuts::pauses::Pauses;
use crate::log;
use crate::look::Dress;
use crate::shell::Shell;
use crate::typed;

pub mod link;
#[cfg(test)]
mod pictures;

/// The most objects of one program: a toolkit makes one, and each is told of
/// every change.
const OBJECTS_MOST: usize = 16;

/// How many of the log's last lines are remembered, so that none is said
/// twice: every reason for each of some ten processes.
const SAID_MOST: usize = 64;

/// How long after the person's yes an app may use it as something they
/// did: bundled says where the permission stands and the app asks for what
/// it was for, while the press that led to the question is long over.
const YES_COUNTS_NS: u64 = 5_000_000_000;

/// A text that is empty, shows as nothing, is too long or is not UTF-8,
/// which ends the program's connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadText;

/// A program's object.
#[derive(Debug)]
struct Bound {
    id: ObjectId,
    program: ClientId,
    process: u64,
    /// The bundle's ID, if the program is an app.
    bundle: Option<String>,
}

/// A run of an app, as bundled knows it.
#[derive(Debug)]
struct Run {
    name: String,
    stands: BTreeMap<Kind, State>,
}

/// Why nobody is asked now, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Undeclared,
    NoApp,
    Unlinked,
    NoPress,
    Asking,
    Pause,
    Locked,
}

impl Why {
    fn words(self) -> &'static str {
        match self {
            Why::Undeclared => "its manifest does not name it",
            Why::NoApp => "it is no app, or not the app's first process",
            Why::Unlinked => "bundled has not said yet which app it is",
            Why::NoPress => {
                "it names no key or button event that it was sent in the last second, or one \
                 from before its last question was over"
            }
            Why::Asking => "the person has another question of the app's before them",
            Why::Pause => "its last question brought no yes, and it has to wait",
            Why::Locked => "the session is locked or not in front",
        }
    }

    fn outcome(self) -> Outcome {
        match self {
            Why::Undeclared => Outcome::Undeclared,
            Why::NoApp => Outcome::NoApp,
            _ => Outcome::NotNow,
        }
    }
}

/// A question the person has yet to answer.
#[derive(Debug)]
struct Asked {
    /// Its card, once the cards have it.
    card: Option<Id>,
    /// Whether that has shown.
    shown: bool,
    object: ObjectId,
    process: u64,
    bundle: String,
    kind: Kind,
    name: String,
    reason: String,
}

/// The buttons of the question for `kind` of the app `bundle`, in the order
/// they stand, with what each says to bundled. The last is the default.
fn choices(kind: Kind, bundle: &str) -> Vec<(Button, Said)> {
    let once = match kind {
        Kind::InputControl => "Allow until I stop it",
        Kind::ScreenCapture | Kind::GitSettings | Kind::Terminal | Kind::Fonts => "Only this time",
    };
    let (allow, once) = (Button::yes("Allow"), Button::yes(once));
    let mut choices = match kind.holds(bundle) {
        Holds::Kept => vec![(allow, Said::Allow)],
        Holds::KeptOrOnce => vec![(allow, Said::Allow), (once, Said::Once)],
        Holds::Once => vec![(once, Said::Once)],
    };
    choices.push((Button::no("Don't allow"), Said::Never));
    choices
}

impl Asked {
    /// The card that asks the person.
    fn sheet(&self) -> Sheet {
        let (icon, wants, means) = match self.kind {
            Kind::ScreenCapture => (
                Icon::Note,
                " wants to show your screen to others.",
                "You pick a window or a screen each time. A sign shows while it goes on.",
            ),
            Kind::InputControl => (
                Icon::Key,
                " wants to use your mouse and keys.",
                "It can do what you can do, until it closes or the screen locks.",
            ),
            Kind::GitSettings => (
                Icon::Key,
                " wants to read your name, email and signing key from Git's settings.",
                "It also sees the folders and servers your rules there name. \
                 It sees no password and cannot change the settings.",
            ),
            Kind::Terminal => (
                Icon::Key,
                " wants to show Terminal in its window.",
                "It cannot read what is there or type in it. \
                 It can put a line at the prompt, which runs when you press Enter.",
            ),
            Kind::Fonts => (
                Icon::Note,
                " wants to list the fonts you installed.",
                "It sees which there are, and no other files of yours.",
            ),
        };
        let choices = choices(self.kind, &self.bundle);
        Sheet {
            about: "Permission",
            locked: false,
            icon,
            parts: vec![
                Part::Sentence(Words::new().name(&self.name).say(wants)),
                Part::Text(Words::new().say(means)),
                Part::Quote {
                    whose: Words::new().name(&self.name).say(" says:"),
                    words: self.reason.clone(),
                },
                Part::Line { label: "App".into(), value: self.bundle.clone() },
            ],
            default: choices.len() - 1,
            buttons: choices.into_iter().map(|(button, _)| button).collect(),
            takes_key: false,
        }
    }
}

/// Where each app's permissions stand, and the questions for them.
#[derive(Debug)]
pub struct Permissions {
    display: DisplayHandle,
    objects: Vec<Bound>,
    /// The runs of the processes that have an object, or that bundled knows
    /// no app for.
    runs: BTreeMap<u64, Option<Run>>,
    asking: Vec<Asked>,
    /// The answers that bundled was told and has not said a state for.
    answered: Vec<(ObjectId, u64, Kind)>,
    /// The cards of those whose app is gone.
    gone: Vec<Id>,
    acts: Acts,
    pauses: Pauses,
    /// What the log says already, by the process, the oldest first.
    said: VecDeque<(u64, Why)>,
    /// The processes that the person said yes to, for what and when.
    yes: Vec<(u64, Kind, u64)>,
    /// The buttons in Settings that bundled asks about.
    pressed: Vec<PressedButton>,
    /// The apps of a later maker of their ID that bundled says one by one, and
    /// all of them once it said the last.
    later: BTreeMap<String, u32>,
    makers: Option<BTreeMap<String, u32>>,
    /// What bundled is to be told.
    says: Vec<Ask>,
    /// Whether bundled is there.
    linked: bool,
    /// Whether the session is locked, and whether nobody can be asked.
    locked: bool,
    away: bool,
}

impl Permissions {
    /// No app, for a desktop that serves on `display`.
    pub fn new(display: &DisplayHandle) -> Permissions {
        Permissions {
            display: display.clone(),
            objects: Vec::new(),
            runs: BTreeMap::new(),
            asking: Vec::new(),
            answered: Vec::new(),
            gone: Vec::new(),
            acts: Acts::default(),
            pauses: Pauses::default(),
            said: VecDeque::new(),
            yes: Vec::new(),
            pressed: Vec::new(),
            later: BTreeMap::new(),
            makers: None,
            says: Vec::new(),
            linked: false,
            locked: false,
            away: false,
        }
    }

    /// bundled is there from now on, or not: what it said before holds no
    /// more.
    pub fn set_linked(&mut self, linked: bool) {
        self.linked = linked;
        self.yes.clear();
        self.runs.clear();
        self.says.clear();
        self.pressed.clear();
        self.later.clear();
        for (object, _, kind) in std::mem::take(&mut self.answered) {
            self.done(&object, kind, Outcome::NotNow);
        }
        for asked in self.end(|_| true) {
            self.done(&asked.object, asked.kind, Outcome::NotNow);
            self.gone.extend(asked.card);
        }
        if linked {
            let apps = self.objects.iter().filter(|bound| bound.bundle.is_some());
            self.says.extend(apps.map(|bound| Ask::Follow { process: bound.process }));
        }
    }

    /// The buttons in Settings that bundled asked about since this was last
    /// asked.
    pub fn take_pressed(&mut self) -> Vec<PressedButton> {
        std::mem::take(&mut self.pressed)
    }

    /// Which apps are of a later maker of their ID, by their full ID, if
    /// bundled said it since this was last asked.
    pub fn take_makers(&mut self) -> Option<BTreeMap<String, u32>> {
        self.makers.take()
    }

    /// Tells bundled whether what it asked with `number` was the person's
    /// press.
    pub fn ran(&mut self, number: u64, ran: bool) {
        self.says.push(Ask::Ran { number, ran });
    }

    /// What bundled is to be told since this was last asked.
    pub fn take_says(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.says)
    }

    /// Whether the session is locked, and whether this desktop is in front.
    /// "Only this time" ends as it locks, and a yes that nothing was asked
    /// with yet counts for nothing once the desktop was out of sight.
    pub fn set_session(&mut self, locked: bool, front: bool) {
        if locked || !front {
            self.yes.clear();
        }
        if locked && !self.locked && self.linked {
            self.says.push(Ask::Locked);
            // At once here, and bundled says so to each app.
            let stands = self.runs.values_mut().flatten().flat_map(|run| run.stands.values_mut());
            for state in stands.filter(|state| **state == State::GrantedOnce) {
                *state = State::NotAsked;
            }
        }
        (self.locked, self.away) = (locked, locked || !front);
    }

    /// What the app that runs as `process` is called, as bundled says.
    pub fn name_of(&self, process: u64) -> Option<&str> {
        self.runs.get(&process)?.as_ref().map(|run| &*run.name)
    }

    /// Whether the app that runs as `process` may use `kind` now. One that
    /// ended may nothing, though a program that it started may still have its
    /// connection: bundled says nothing of a run's end until it is asked.
    pub fn may(&self, process: u64, kind: Kind) -> bool {
        let run = self.runs.get(&process).and_then(Option::as_ref);
        let gives = run.and_then(|run| run.stands.get(&kind)).is_some_and(|state| match state {
            // bundled may have said so before it heard that the session is
            // locked.
            State::GrantedOnce => !self.locked,
            state => state.gives(),
        });
        gives && typed::runs(process)
    }

    /// Whether bundled says of an app that runs as the bundle `bundle` that
    /// it may not use `kind`.
    pub fn refuses(&self, bundle: &str, kind: Kind) -> bool {
        let of = self.objects.iter().filter(|bound| bound.bundle.as_deref() == Some(bundle));
        of.filter_map(|bound| self.runs.get(&bound.process)?.as_ref()?.stands.get(&kind))
            .any(|state| !state.gives())
    }

    /// When the person said yes to `kind` for the app that runs as `process`,
    /// if that was a moment before `now_ns`. Each yes counts once.
    pub fn take_yes(&mut self, now_ns: u64, process: u64, kind: Kind) -> Option<u64> {
        let is = |yes: &(u64, Kind, u64)| (yes.0, yes.1) == (process, kind);
        let (.., at) = self.yes.remove(self.yes.iter().position(is)?);
        (now_ns.saturating_sub(at) <= YES_COUNTS_NS).then_some(at)
    }

    /// The card of the question that waits.
    #[cfg(test)]
    pub fn card(&self) -> Option<Id> {
        self.asking.first()?.card
    }

    /// The objects of the programs that run as `process`.
    #[cfg(test)]
    pub fn objects_of(&self, process: u64) -> Vec<ObjectId> {
        let objects = self.objects.iter().filter(|bound| bound.process == process);
        objects.map(|bound| bound.id.clone()).collect()
    }

    /// What the question that waits calls the app, and the words it quotes.
    #[cfg(test)]
    pub fn quoted(&self) -> Option<(String, String)> {
        let sheet = self.asking.first()?.sheet();
        sheet.parts.into_iter().find_map(|part| match part {
            Part::Quote { words, .. } => Some((self.asking[0].name.clone(), words)),
            _ => None,
        })
    }

    /// Sends the event `opcode` of `kind` with `number` to `object`. One
    /// whose program is gone hears nothing.
    fn tell(&self, object: &ObjectId, opcode: u16, kind: &str, number: u32) {
        let kind = CString::new(kind).unwrap_or_default();
        let args: [Argument<ObjectId, RawFd>; 2] =
            [Argument::Str(Some(Box::new(kind))), Argument::Uint(number)];
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        let _ = self.display.backend_handle().send_event(event);
    }

    fn done(&self, object: &ObjectId, kind: Kind, outcome: Outcome) {
        self.tell(object, object::ANSWERED, kind.name(), outcome as u32);
    }

    fn tell_state(&self, object: &ObjectId, kind: Kind, state: State) {
        let stands = match state {
            State::Undeclared => Stands::Undeclared,
            State::NotAsked => Stands::NotAsked,
            State::Granted => Stands::Granted,
            State::GrantedOnce => Stands::GrantedOnce,
            State::Denied => Stands::Denied,
        };
        self.tell(object, object::STATE, kind.name(), stands as u32);
    }

    /// The questions that `which` chooses are over.
    fn end(&mut self, which: impl Fn(&Asked) -> bool) -> Vec<Asked> {
        let ended: Vec<_> = self.asking.extract_if(.., |asked| which(asked)).collect();
        ended.iter().for_each(|asked| self.acts.over(&asked.bundle));
        ended
    }

    /// The program `program`, which runs as `process`, made the object `id`.
    /// An app is the bundle `bundle`. Returns false for one more than it may.
    fn bound(
        &mut self,
        id: ObjectId,
        program: ClientId,
        process: u64,
        bundle: Option<String>,
    ) -> bool {
        if self.objects.iter().filter(|bound| bound.program == program).count() >= OBJECTS_MOST {
            return false;
        }
        match self.runs.get(&process) {
            Some(Some(run)) => {
                for (kind, state) in &run.stands {
                    self.tell_state(&id, *kind, *state);
                }
            }
            _ if bundle.is_some() => self.follow(process),
            _ => {}
        }
        self.objects.push(Bound { id, program, process, bundle });
        true
    }

    /// Has bundled asked which app runs as `process`, once for each turn of
    /// the desktop, however often a program has it asked.
    fn follow(&mut self, process: u64) {
        let ask = Ask::Follow { process };
        if self.linked && !self.says.contains(&ask) {
            self.says.push(ask);
        }
    }

    /// The object `id` is gone at `now_ns`, or its program is, and its
    /// question with it.
    fn unbound(&mut self, now_ns: u64, id: &ObjectId) {
        for gone in self.objects.extract_if(.., |bound| bound.id == *id).collect::<Vec<_>>() {
            if !self.objects.iter().any(|bound| bound.process == gone.process) {
                self.runs.remove(&gone.process);
            }
        }
        self.answered.retain(|(object, ..)| object != id);
        for asked in self.end(|asked| asked.object == *id) {
            if asked.shown {
                self.pauses.took_back(now_ns, &asked.bundle);
            }
            self.gone.extend(asked.card);
        }
    }

    /// bundled said `heard`.
    pub fn hear(&mut self, heard: Heard) {
        if let Heard::Run { process, .. } | Heard::NoRun { process } | Heard::State { process, .. } =
            &heard
            && !self.objects.iter().any(|bound| bound.process == *process)
        {
            // It ended while bundled looked it up.
            return;
        }
        match heard {
            Heard::Press { number, process, serial, id: bundle, command } => {
                let runs = Some((bundle, command));
                self.pressed.push(PressedButton { number, process, serial, runs });
            }
            Heard::Did { number, process, serial } => {
                self.pressed.push(PressedButton { number, process, serial, runs: None });
            }
            Heard::Maker { id, maker } => {
                self.later.insert(id, maker);
            }
            Heard::Makers => self.makers = Some(std::mem::take(&mut self.later)),
            Heard::Run { process, id, name } => {
                // Its runner said which app it is, and bundled as authd
                // started it. Two answers are none.
                let same = |bound: &Bound| {
                    bound.process == process && bound.bundle.as_deref() == Some(&*id)
                };
                let run = Run { name: shown(&name), stands: BTreeMap::new() };
                let run = self.objects.iter().any(same).then_some(run);
                self.runs.insert(process, run);
            }
            Heard::NoRun { process } => {
                self.runs.insert(process, None);
                self.settled(process, |_| true, Outcome::NoApp);
            }
            Heard::State { process, kind, state } => {
                let Some(Some(run)) = self.runs.get_mut(&process) else { return };
                run.stands.insert(kind, state);
                for bound in self.objects.iter().filter(|bound| bound.process == process) {
                    self.tell_state(&bound.id, kind, state);
                }
                if state != State::NotAsked {
                    self.settled(process, |of| of == kind, Outcome::Decided);
                }
            }
        }
    }

    /// What the app that runs as `process` waits to hear of what `is`
    /// chooses came to `outcome`.
    fn settled(&mut self, process: u64, is: impl Fn(Kind) -> bool, outcome: Outcome) {
        let heard: Vec<_> =
            self.answered.extract_if(.., |(_, of, kind)| *of == process && is(*kind)).collect();
        let decided = self.end(|asked| asked.process == process && is(asked.kind));
        for (object, _, kind) in heard {
            self.done(&object, kind, outcome);
        }
        // They decided elsewhere, as in Settings, while the card was up.
        for asked in decided {
            self.done(&asked.object, asked.kind, outcome);
            self.gone.extend(asked.card);
        }
    }

    /// The program of the object `id` asks for the permission `named` at
    /// `now_ns`, for `reason`, after the event `serial`. `inputs` knows what
    /// the person did.
    ///
    /// # Errors
    ///
    /// When a text is none that can be shown.
    pub fn ask(
        &mut self,
        now_ns: u64,
        id: &ObjectId,
        [named, reason]: [&str; 2],
        serial: u32,
        inputs: &Inputs,
    ) -> Result<(), BadText> {
        if named.is_empty() || named.len() > PERMISSION_MOST || reason.len() > REASON_MOST {
            return Err(BadText);
        }
        let reason = consent::plain(reason);
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(BadText);
        }
        let Some(at) = self.objects.iter().position(|bound| bound.id == *id) else {
            return Ok(());
        };
        let refused = match Kind::of(named) {
            Some(kind) => match self.consider(now_ns, at, kind, serial, inputs) {
                Ok(None) => {
                    self.done(id, kind, Outcome::Decided);
                    return Ok(());
                }
                Ok(Some((bundle, name))) => {
                    self.asking.push(Asked {
                        card: None,
                        shown: false,
                        object: id.clone(),
                        process: self.objects[at].process,
                        bundle,
                        kind,
                        name,
                        reason: reason.to_owned(),
                    });
                    return Ok(());
                }
                Err(why) => why,
            },
            None => Why::Undeclared,
        };
        self.tell(id, object::ANSWERED, named, refused.outcome() as u32);
        if refused == Why::NoApp && self.objects[at].bundle.is_some() {
            // It may have been asked about before authd had said so.
            self.follow(self.objects[at].process);
        }
        let bound = &self.objects[at];
        // By the process, or a program that makes its object anew each time
        // would fill the log.
        if !self.said.contains(&(bound.process, refused)) {
            if self.said.len() == SAID_MOST {
                self.said.pop_front();
            }
            self.said.push_back((bound.process, refused));
            let who = bound.bundle.as_deref().unwrap_or("a program");
            let (process, what) = (bound.process, shown(named));
            log::say(&format!(
                "permissions: {who} (process {process}) did not get to ask for {what}: {}",
                refused.words()
            ));
        }
        Ok(())
    }

    /// Whether the person is asked at `now_ns` for `kind` of the program at
    /// place `at`: the app's ID and name if so, and none if they decided
    /// before.
    fn consider(
        &self,
        now_ns: u64,
        at: usize,
        kind: Kind,
        serial: u32,
        inputs: &Inputs,
    ) -> Result<Option<(String, String)>, Why> {
        let Bound { program, process, bundle, .. } = &self.objects[at];
        let bundle = bundle.clone().ok_or(Why::NoApp)?;
        let (stands, name) = match self.runs.get(process) {
            Some(Some(run)) => (run.stands.get(&kind).copied(), run.name.clone()),
            Some(None) => return Err(Why::NoApp),
            None => return Err(Why::Unlinked),
        };
        match stands {
            Some(State::NotAsked) => {}
            Some(State::Undeclared) => return Err(Why::Undeclared),
            Some(_) => return Ok(None),
            None => return Err(Why::Unlinked),
        }
        if self.away {
            return Err(Why::Locked);
        }
        if !self.acts.count(inputs, (&bundle, program), serial, now_ns) {
            return Err(Why::NoPress);
        }
        if self.asking.iter().any(|asked| asked.bundle == bundle) {
            return Err(Why::Asking);
        }
        if self.pauses.holds(now_ns, &bundle) {
            return Err(Why::Pause);
        }
        Ok(Some((bundle, name)))
    }

    /// Has the `cards` ask what waits for the person at `now_ns`, and no
    /// more what does not.
    pub fn settle(&mut self, now_ns: u64, dress: &Dress, cards: &mut Cards) {
        for gone in std::mem::take(&mut self.gone) {
            cards.withdraw(dress, now_ns, gone);
        }
        for asked in self.asking.iter_mut().filter(|asked| asked.card.is_none()) {
            let owner = Owner::App(asked.bundle.clone());
            asked.card = Some(cards.ask(now_ns, owner, Place::InLine, asked.sheet()));
        }
    }

    /// Of the card `id`, `told` was told at `now_ns`. Returns whether it is
    /// a card of these.
    pub fn told(&mut self, now_ns: u64, id: Id, told: Told) -> bool {
        if told == Told::Shown {
            let asked = self.asking.iter_mut().find(|asked| asked.card == Some(id));
            return asked.is_some_and(|asked| {
                asked.shown = true;
                true
            });
        }
        let Some(asked) = self.end(|asked| asked.card == Some(id)).pop() else { return false };
        let said = match told {
            Told::Answered(answer) => {
                let choices = choices(asked.kind, &asked.bundle);
                choices.get(answer.button).map(|(_, said)| *said)
            }
            _ => None,
        };
        // "This time" ended as the session locked, which bundled was told
        // before it hears of this.
        let said = said.filter(|said| *said != Said::Once || !self.locked);
        match said {
            Some(Said::Allow | Said::Once) => {
                self.pauses.forget(&asked.bundle);
                self.yes.retain(|(.., at)| now_ns.saturating_sub(*at) <= YES_COUNTS_NS);
                self.yes.push((asked.process, asked.kind, now_ns));
            }
            // The person was there, and did not want this now.
            Some(Said::Never) => self.pauses.begin(now_ns, &asked.bundle),
            None if told == Told::Unanswered => self.pauses.begin(now_ns, &asked.bundle),
            None => {}
        }
        let (process, kind) = (asked.process, asked.kind);
        match said {
            Some(said) => {
                self.says.push(Ask::Answer { process, kind, said });
                self.answered.push((asked.object, process, kind));
            }
            None => self.done(&asked.object, kind, Outcome::NotNow),
        }
        true
    }
}

/// What a program that has the global is given, as
/// [`crate::global_shortcuts`]'s.
#[derive(Debug)]
struct Offer;

/// Offers the global on `display`. It stays for as long as the display
/// does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(
        &PERMISSIONS,
        PERMISSIONS.version,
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
        let data: Option<Arc<dyn ClientData>> = handle.get_client_data(client.clone()).ok();
        let peer = data.as_ref().and_then(|data| data.downcast_ref::<Peer>());
        let bundle = peer.and_then(Peer::app).map(str::to_owned);
        let process = peer.map_or(0, |peer| peer.who.process);
        if !shell.permissions.bound(id.clone(), client, process, bundle) {
            let said = c"the program has as many of these objects as it may";
            handle.post_error(id, object::TOO_MANY, said.to_owned());
        }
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
        if request.opcode != object::ASK {
            return None;
        }
        let asked = match &request.args[..] {
            [Argument::Str(Some(kind)), Argument::Str(Some(reason)), Argument::Uint(serial)] => {
                let texts = kind.to_str().ok().zip(reason.to_str().ok());
                texts.ok_or(BadText).and_then(|(kind, reason)| {
                    let inputs = &shell.clipboard.inputs;
                    let texts = [kind, reason];
                    shell.permissions.ask(
                        monotonic_ns(),
                        &request.sender_id,
                        texts,
                        *serial,
                        inputs,
                    )
                })
            }
            _ => Err(BadText),
        };
        if asked.is_err() {
            let said = c"a permission or a reason is empty, too long or not UTF-8";
            handle.post_error(request.sender_id, object::BAD_TEXT, said.to_owned());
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
        shell.permissions.unbound(monotonic_ns(), &id);
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use smithay::reexports::wayland_server::Display;

    use super::*;

    #[test]
    fn an_app_that_ended_may_nothing_though_its_connection_is_held() {
        let display = Display::<Shell>::new().unwrap();
        let mut permissions = Permissions::new(&display.handle());
        let mut app = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
        let process = u64::from(app.id());
        let stands = BTreeMap::from([(Kind::ScreenCapture, State::GrantedOnce)]);
        permissions.runs.insert(process, Some(Run { name: "Meeting".into(), stands }));
        assert!(permissions.may(process, Kind::ScreenCapture));
        drop(app.stdin.take());
        app.wait().unwrap();
        assert!(!permissions.may(process, Kind::ScreenCapture));
    }
}
