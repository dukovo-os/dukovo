// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clients' calls that are open in the app (section 43.4 of the
//! design): each from the moment the service brings it until the service
//! hears how it ended.
//!
//! A call finds its target (`find`), waits until that is ready, and asks
//! it whether the command can run. If the person is to be asked, it says
//! what their card is to say and waits for the yes. The words are then
//! made again in the batch that would run the command, and only the same
//! ones run it. Where all that a command changes is a plan of an
//! administrator's, the trusted prompt asks in the card's place: the leave to
//! run has the prompt asked, and the command runs once the plan is done. A call that would change what the person looks at waits
//! while they use that window. Once its command ran, the call is open for
//! as long as the work it stands for: a `returns` command's reply, a
//! `long` one's tasks, a card for something it set going, and last the
//! frame that shows what it changed. A query is answered at once, or once
//! its task has the answer, and one the person is asked about once they
//! said yes to its card.
//!
//! The table is plain state that is told the time. The app host has it
//! work twice in a turn: [`Calls::turn`] in the first batch, after what the
//! person did and for [`SLICE`] at most, and [`Calls::look`] once the
//! batches ran and the frames were handed over. What it has to say to the
//! service it keeps for the host to take. When a call is answered late or
//! never, [`Stage`] says what it waits for.

mod find;
#[cfg(test)]
mod tests;
mod touched;
mod watch;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;

use dukui_actions_protocol::{
    Arguments, AskNumber, CALLS_MOST, Call, CallNumber, Digest, End, FromApp, Go, Item, Shown,
    Stricter, ToApp, Touched,
};
use serde_json::Value;

use super::Answer;
use crate::chain::{Chain, ClientCall, Refusal};
use crate::command::{AnyCommand, Returns, uses};
use crate::context;
use crate::element::Node;
use crate::ids::{Address, InstanceId};
use crate::runtime::called::{Fell, First, Work};
use crate::runtime::takers::Took;
use crate::runtime::{Runtime, out_of_range};
use crate::{AdministratorPlan, NotAdministered, Reason, Text, log};
use find::{Found, Sought, find};
use watch::Watches;

/// Why a client's work is refused that the person is to be asked about more
/// strictly than an older service can be told.
pub(crate) const OLDER_SYSTEM: &str = "This computer's system is older than the app and cannot \
     ask the person about this as it should. It works after a system update.";

/// How much of a batch goes to clients' calls, in nanoseconds: the person's
/// input ran before them, and the frame that answers it is still to be
/// built.
const SLICE: u64 = 2 * MILLISECOND;

/// How long a call waits for the app, for its target, and for the answer
/// of a query that comes later.
const WITHIN: u64 = 10 * SECOND;

/// How long after the person did something in a window a call that changes
/// what it shows waits, and how long it waits at most.
const PERSON_HAS: u64 = 2 * SECOND;
const PERSON_MOST: u64 = 10 * SECOND;

/// How long a call that is over waits for the frame that shows it: a few
/// refreshes of a slow screen. A frame that comes later than that is held
/// up by something else than the call.
const FRAME_WITHIN: u64 = 250 * MILLISECOND;

/// How far apart two reports of one call's progress are.
const PROGRESS_APART: u64 = 100 * MILLISECOND;

const MILLISECOND: u64 = 1_000_000;
const SECOND: u64 = 1000 * MILLISECOND;

/// A window that clients may reach, as a turn finds it.
pub(crate) struct Showing {
    /// Its number for clients.
    pub(crate) number: u32,
    /// The number of its surface.
    pub(crate) surface: u32,
    /// Its root component.
    pub(crate) root: InstanceId,
    /// Its view as last shown.
    pub(crate) view: Option<Rc<Node>>,
    /// The path of the focus in it.
    pub(crate) focus: Vec<usize>,
}

/// The window with the keyboard, a private one too.
#[derive(Clone, Copy)]
pub(crate) struct Front {
    /// Its root component.
    pub(crate) root: InstanceId,
    /// When the person last did something in it.
    pub(crate) person: Option<u64>,
}

/// What the app host gives the calls in a turn.
pub(crate) struct Desk<'a> {
    /// The clock the calls go by, in nanoseconds.
    pub(crate) clock: fn() -> u64,
    /// The windows clients may reach, the one used last first.
    pub(crate) windows: &'a [Showing],
    pub(crate) front: Option<Front>,
    /// The app takes no commands for now, as it restarts.
    pub(crate) away: bool,
    /// Reads a text in the person's language.
    pub(crate) words: &'a dyn Fn(&Text) -> String,
}

/// How far the frames of an open window are.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frames {
    /// The window's root component.
    pub(crate) root: InstanceId,
    /// The frame that shows the window as it is, by its serial, while that
    /// one is not on its way to the screen.
    pub(crate) awaited: Option<u64>,
    /// The last frame that is.
    pub(crate) drawn: u64,
}

/// The open calls, and the other questions of the service's.
#[derive(Default)]
pub(crate) struct Calls {
    /// In the order they came.
    open: Vec<Open>,
    questions: VecDeque<Question>,
    watches: Watches,
    /// What the service is to be told, in order.
    says: Vec<FromApp>,
    /// Something ran since the waiting calls were looked at last, which may
    /// be what one of them waits for.
    stale: bool,
    /// Whether the app took no commands then.
    away: bool,
}

/// An open call.
struct Open {
    call: Call,
    stage: Stage,
    /// The serial that the last leave to run it came with.
    may_act: Option<NonZeroU32>,
    /// Whether the call was looked at since what it waits for may have
    /// come.
    looked: bool,
    /// Whether the service knows which window it is for.
    placed: bool,
    for_app: Wait,
    for_target: Wait,
    for_person: Wait,
    /// When to look at it again, while it waits for the person's keys.
    again: Option<u64>,
}

/// What an open call waits for.
enum Stage {
    /// To find its target and begin.
    Comes,
    /// The person's yes.
    Asked(Asked),
    /// To run, as the person said yes to the words with this digest.
    Allowed(Asked, Digest),
    /// The person's yes to what its query reads there.
    ReadAsked(Address),
    /// To answer its query, as the person said yes to the words with this
    /// digest.
    ReadAllowed(Address, Digest),
    /// Its command ran, and goes on.
    Runs(Box<Running>),
    /// The trusted prompt's question about its plan, which the command runs
    /// after.
    Prompts(Asked, Box<Prompting>),
    /// To run, as an administrator allowed this plan and it is done.
    Administered(Asked, AdministratorPlan, Before),
    /// The answer of its query.
    Answers(Answering),
    /// It is over, and a frame is on its way that shows it.
    Shows(Showed),
}

/// A command that goes to its target once the person said yes.
struct Asked {
    to: Address,
    command: Box<dyn AnyCommand>,
    /// The window whose history takes the undo step of a model's.
    history: Option<InstanceId>,
}

impl Clone for Asked {
    fn clone(&self) -> Asked {
        Asked { command: self.command.clone_command(), ..*self }
    }
}

/// A call whose command ran.
struct Running {
    to: Address,
    command: Box<dyn AnyCommand>,
    chain: Arc<Chain>,
    /// The items the command names, as they were before.
    before: Vec<Item>,
    /// Whether the call waits for the tasks of its chain, and for a reply
    /// of this type.
    long: bool,
    returns: Option<Returns>,
    /// Whether the command changes only what a window shows.
    views: bool,
    /// When its progress was last told, and whether more waits.
    told: Option<u64>,
    tells: bool,
    /// The client gave it up.
    canceled: bool,
}

/// What a command says of what it acts on before any of it is changed.
#[derive(Clone)]
struct Before {
    /// How much stricter than its marks say it is asked about.
    strict: Option<Stricter>,
    /// The items it names.
    items: Vec<Item>,
}

/// A plan that the trusted prompt asks about.
struct Prompting {
    chain: Arc<Chain>,
    plan: AdministratorPlan,
    before: Before,
    came: Rc<RefCell<Option<Result<(), NotAdministered>>>>,
}

/// A query that is answered later.
struct Answering {
    chain: Arc<Chain>,
    answer: Rc<RefCell<Option<Result<Value, String>>>>,
    until: u64,
}

/// A call that is over.
struct Showed {
    end: End,
    touched: Vec<Touched>,
    /// The frames that show it, by their windows' roots.
    frames: Vec<(InstanceId, u64)>,
    until: u64,
}

/// A question the app answers from what it has.
enum Question {
    Complete { ask: AskNumber, action: String, argument: String, typed: String },
    Prompt { ask: AskNumber, prompt: String, arguments: Arguments },
}

/// Why a call does not go on in a batch.
enum Halt {
    /// It waits, in the stage it is in.
    Waits,
    /// It is over.
    Ends(Box<End>),
}

impl Halt {
    fn ends(end: End) -> Halt {
        Halt::Ends(Box::new(end))
    }
}

/// Since when a call waits for something, while it does.
#[derive(Debug, Default)]
struct Wait(Option<u64>);

impl Wait {
    /// Goes on waiting at `now`, or ends with `end` once that was too long.
    fn or(&mut self, now: u64, end: End) -> Halt {
        let since = *self.0.get_or_insert(now);
        if now < since.saturating_add(WITHIN) { Halt::Waits } else { Halt::ends(end) }
    }

    fn until(&self) -> Option<u64> {
        self.0.map(|since| since.saturating_add(WITHIN))
    }
}

impl Open {
    /// When it waited for too long, or is to be looked at again.
    fn due(&self) -> Option<u64> {
        match &self.stage {
            Stage::Comes | Stage::Allowed(..) | Stage::ReadAllowed(..) => {
                [self.for_app.until(), self.for_target.until(), self.again]
                    .into_iter()
                    .flatten()
                    .min()
            }
            Stage::Asked(_)
            | Stage::ReadAsked(_)
            | Stage::Prompts(..)
            | Stage::Administered(..) => None,
            Stage::Runs(running) => running
                .told
                .filter(|_| running.tells)
                .map(|told| told.saturating_add(PROGRESS_APART)),
            Stage::Answers(answering) => Some(answering.until),
            Stage::Shows(showed) => Some(showed.until),
        }
    }

    /// It as the chain of its command has it.
    fn called(&self, runtime: &Runtime) -> ClientCall {
        let called = runtime.client_call(self.call.client.clone(), self.call.call);
        ClientCall { may_act: self.may_act, ..called }
    }

    /// Whether it goes on in a batch, and not by what was looked at after.
    fn goes_in_batch(&self) -> bool {
        matches!(
            self.stage,
            Stage::Comes | Stage::Allowed(..) | Stage::ReadAllowed(..) | Stage::Administered(..)
        )
    }
}

impl Calls {
    /// Takes what the service said, before the turn's batch.
    pub(crate) fn hear(&mut self, runtime: &mut Runtime, message: ToApp) {
        match message {
            // The connection took it (`link.rs`).
            ToApp::Hello { .. } => {}
            ToApp::Call(call) => self.take(call),
            ToApp::Run { call, said_yes_to, may_act } => {
                let Some(open) = self.open_mut(call) else { return };
                open.may_act = may_act;
                // Any other was not asked about, or runs.
                open.stage = match &open.stage {
                    Stage::Asked(asked) => Stage::Allowed(asked.clone(), said_yes_to),
                    Stage::ReadAsked(to) => Stage::ReadAllowed(*to, said_yes_to),
                    _ => return,
                };
                open.looked = false;
            }
            ToApp::Cancel { call } => self.cancel(runtime, call),
            ToApp::Hold { call } => {
                self.hold(runtime, call);
                self.cancel(runtime, call);
            }
            ToApp::Answered { ask, answer } => runtime.card_answered(ask, answer),
            ToApp::EndMarks { marks } => runtime.end_marks(&marks),
            ToApp::Watch { queries } => self.watches.replace(runtime, queries),
            ToApp::Complete { ask, action, argument, typed } => {
                self.question(Question::Complete { ask, action, argument, typed });
            }
            ToApp::Prompt { ask, prompt, arguments } => {
                self.question(Question::Prompt { ask, prompt, arguments });
            }
        }
    }

    fn open_mut(&mut self, call: CallNumber) -> Option<&mut Open> {
        self.open.iter_mut().find(|open| open.call.call == call)
    }

    fn take(&mut self, call: Call) {
        if self.open_mut(call.call).is_some() {
            // The service gives no number twice.
            return;
        }
        if self.open.len() >= CALLS_MOST {
            return self.ended(call.call, End::NotNow, Vec::new());
        }
        self.open.push(Open {
            call,
            stage: Stage::Comes,
            may_act: None,
            looked: false,
            placed: false,
            for_app: Wait::default(),
            for_target: Wait::default(),
            for_person: Wait::default(),
            again: None,
        });
    }

    fn question(&mut self, question: Question) {
        // The service asks no more at once than it calls.
        if self.questions.len() < CALLS_MOST {
            return self.questions.push_back(question);
        }
        self.says.push(match question {
            Question::Complete { ask, .. } => {
                FromApp::Completed { ask, values: Vec::new(), more: true }
            }
            Question::Prompt { ask, .. } => {
                FromApp::Prompted { ask, messages: Err("The app is busy.".to_owned()) }
            }
        });
    }

    /// The person stopped whoever made `call`: what it started is told to
    /// hold still where it can, before it hears that nobody waits for it.
    fn hold(&mut self, runtime: &Runtime, call: CallNumber) {
        if let Some(Open { stage: Stage::Runs(running), .. }) = self.open_mut(call) {
            runtime.hold_call(&running.chain);
        }
    }

    /// The client gave up `call`: what has not run does not, and what it
    /// started stops.
    fn cancel(&mut self, runtime: &mut Runtime, call: CallNumber) {
        self.questions.retain(|question| match question {
            Question::Complete { ask, .. } | Question::Prompt { ask, .. } => *ask != call,
        });
        let Some(at) = self.open.iter().position(|open| open.call.call == call) else { return };
        match &mut self.open[at].stage {
            Stage::Runs(running) => {
                runtime.give_up_call(&running.chain);
                running.canceled = true;
                return;
            }
            // It says in a moment how it ended.
            Stage::Shows(_) => return,
            Stage::Answers(answering) => runtime.give_up_call(&answering.chain),
            // The question goes from the screen with its task.
            Stage::Prompts(_, prompting) => runtime.give_up_call(&prompting.chain),
            Stage::Comes
            | Stage::Asked(_)
            | Stage::Allowed(..)
            | Stage::Administered(..)
            | Stage::ReadAsked(_)
            | Stage::ReadAllowed(..) => {}
        }
        self.open.remove(at);
        self.ended(call, End::Stopped { why: None }, Vec::new());
    }

    /// The connection is over: every call is given up as by its client, and
    /// nobody hears how it ends.
    pub(crate) fn gone(&mut self, runtime: &mut Runtime) {
        for open in &self.open {
            match &open.stage {
                Stage::Runs(running) => {
                    runtime.give_up_call(&running.chain);
                    runtime.end_call(&running.chain);
                }
                Stage::Answers(answering) => runtime.give_up_call(&answering.chain),
                Stage::Prompts(_, prompting) => runtime.give_up_call(&prompting.chain),
                Stage::Comes
                | Stage::Asked(_)
                | Stage::Allowed(..)
                | Stage::Administered(..)
                | Stage::ReadAsked(_)
                | Stage::ReadAllowed(..)
                | Stage::Shows(_) => {}
            }
        }
        runtime.watch_changes(false);
        *self = Calls::default();
    }

    /// Whether a call that came waits for a window: one for no model of the
    /// app's, that names none of its windows.
    pub(crate) fn needs_window(&self, runtime: &mut Runtime) -> bool {
        self.open.iter().filter(|open| matches!(open.stage, Stage::Comes)).any(|open| {
            let Sought { action, arguments, window, target } = Sought::of(&open.call);
            let names_none = window.is_none() && target.is_none();
            names_none && runtime.model_taking(action, arguments).is_none()
        })
    }

    /// Goes on with what the service asked for, in a batch, for [`SLICE`] at
    /// most: what is left waits for the next one, in order. `ran` says that
    /// something ran in the batch before. Returns whether a command ran.
    pub(crate) fn turn(&mut self, runtime: &mut Runtime, desk: &Desk<'_>, ran: bool) -> bool {
        let began = (desk.clock)();
        let over = || (desk.clock)().saturating_sub(began) >= SLICE;
        self.watches.see(runtime);
        // The questions read what the app has and wait for nothing.
        while !over()
            && let Some(question) = self.questions.pop_front()
        {
            self.answer(runtime, question);
        }
        if ran {
            self.ran_something();
        }
        self.look_again(desk.away, began);
        let waiting: Vec<CallNumber> = self
            .open
            .iter()
            .filter(|open| open.goes_in_batch() && !open.looked)
            .map(|open| open.call.call)
            .collect();
        let mut ran = false;
        for (done, call) in waiting.into_iter().enumerate() {
            // One goes on in every batch, however long the questions took.
            if done > 0 && over() {
                break;
            }
            ran |= self.go_on(runtime, desk, call);
        }
        if ran {
            self.ran_something();
        }
        while !over() && !desk.away && self.watches.is_due() {
            self.watches.learn(runtime, desk.windows);
        }
        ran
    }

    /// Has the calls that wait looked at again if what they wait for may
    /// have come: at once, but for those a batch did not get to, which come
    /// first.
    fn look_again(&mut self, away: bool, now: u64) {
        let changed = std::mem::replace(&mut self.away, away) != away;
        let left = self.open.iter().any(|open| open.goes_in_batch() && !open.looked);
        let all = changed || (!left && std::mem::take(&mut self.stale));
        for open in &mut self.open {
            open.looked &= !all && open.due().is_none_or(|due| now < due);
        }
    }

    /// Something ran since the calls were looked at, which one that waits
    /// may have waited for.
    pub(crate) fn ran_something(&mut self) {
        self.stale = true;
        self.watches.try_again();
    }

    /// Goes on with `call`. Returns whether its command ran.
    fn go_on(&mut self, runtime: &mut Runtime, desk: &Desk<'_>, call: CallNumber) -> bool {
        let Some(at) = self.open.iter().position(|open| open.call.call == call) else {
            return false;
        };
        let mut open = self.open.remove(at);
        open.looked = true;
        match self.step(runtime, desk, &mut open) {
            Ok(stage) => {
                let ran = matches!(stage, Stage::Runs(_));
                open.stage = stage;
                self.open.insert(at, open);
                ran
            }
            Err(Halt::Waits) => {
                self.open.insert(at, open);
                false
            }
            Err(Halt::Ends(end)) => {
                self.ended(call, *end, Vec::new());
                false
            }
        }
    }

    fn ended(&mut self, call: CallNumber, end: End, touched: Vec<Touched>) {
        self.says.push(FromApp::Ended { call, end, touched });
    }

    /// Takes `open`, which has yet to run, as far as it goes now, and
    /// returns the stage it comes to.
    fn step(
        &mut self,
        runtime: &mut Runtime,
        desk: &Desk<'_>,
        open: &mut Open,
    ) -> Result<Stage, Halt> {
        let now = (desk.clock)();
        let _asked_for = context::Calling::by(Some(&open.call.client));
        if desk.away {
            return Err(open.for_app.or(now, End::NotNow));
        }
        open.for_app = Wait::default();
        let (asked, yes) = match &open.stage {
            Stage::Allowed(asked, yes) => (asked.clone(), Some(yes.clone())),
            Stage::Administered(asked, plan, before) => {
                let (asked, plan, before) = (asked.clone(), plan.clone(), before.clone());
                return Calls::administered(runtime, open, asked, plan, before);
            }
            Stage::ReadAllowed(to, yes) => {
                let (to, yes) = (*to, yes.clone());
                return self.read(runtime, open, to, Some(&yes), now);
            }
            _ => match self.find(runtime, desk, open)? {
                (to, None) => return self.read(runtime, open, to, None, now),
                (_, Some(asked)) => (asked, None),
            },
        };
        self.run(runtime, desk, open, asked, yes.as_ref(), now)
    }

    /// Finds the target of `open`, with the command for it, or none for a
    /// query.
    fn find(
        &mut self,
        runtime: &mut Runtime,
        desk: &Desk<'_>,
        open: &mut Open,
    ) -> Result<(Address, Option<Asked>), Halt> {
        let (taker, showing) = match find(runtime, desk.windows, Sought::of(&open.call)) {
            Found::At(taker, showing) => (taker, showing),
            Found::Several(targets) => return Err(Halt::ends(End::Ambiguous { targets })),
            Found::Nowhere => return Err(Halt::ends(End::NoTarget)),
        };
        if let Some(showing) = showing
            && !std::mem::replace(&mut open.placed, true)
        {
            let (call, surface) = (open.call.call, showing.surface);
            self.says.push(FromApp::Target { call, surface });
        }
        let to = taker.to;
        let command = match taker.took {
            Took::Query => return Ok((to, None)),
            Took::Command(Ok(command)) => command,
            Took::Command(Err(why)) => return Err(Halt::ends(End::Refused { why })),
        };
        // The service checked this by what the app is built with.
        let attributes = command.attributes();
        if attributes.internal || attributes.not_scriptable {
            return Err(refused(&Refusal::NotScriptable.reason()));
        }
        let named = desk.windows.iter().find(|showing| Some(showing.number) == open.call.window);
        let history = named.or(desk.windows.first()).map(|showing| showing.root);
        Ok((to, Some(Asked { to, command, history })))
    }

    /// Waits for `to` to be ready.
    fn ready(runtime: &mut Runtime, open: &mut Open, to: Address, now: u64) -> Result<(), Halt> {
        match runtime.is_ready(to) {
            Some(true) => {
                open.for_target = Wait::default();
                Ok(())
            }
            Some(false) => Err(open.for_target.or(now, End::Loading)),
            None => Err(Halt::ends(End::NoTarget)),
        }
    }

    /// Asks `to` the query of `open`, or says what the person is to be asked
    /// first. `yes` is the digest of the words they allowed, which counts
    /// while they are still the words.
    fn read(
        &mut self,
        runtime: &mut Runtime,
        open: &mut Open,
        to: Address,
        yes: Option<&Digest>,
        now: u64,
    ) -> Result<Stage, Halt> {
        Calls::ready(runtime, open, to, now)?;
        let Call { call, action, arguments, .. } = &open.call;
        // The arguments may reach what the person is asked about, in a query
        // that the service let go by its marks.
        let stricter = runtime.query_strictness(to, action, arguments);
        if open.call.go == Go::Ask || yes.is_some() || stricter.is_some() {
            let shown = runtime
                .query_card(to, action, arguments)
                .map_err(|why| Halt::ends(End::Refused { why }))?;
            let shown = as_told(runtime, shown, open.call.go)?;
            if yes != Some(&shown.digest()) {
                self.says.push(FromApp::Ready { call: *call, shown });
                return Ok(Stage::ReadAsked(to));
            }
        }
        self.ask(runtime, open, to, now)
    }

    /// Asks `to` the query of `open`.
    fn ask(
        &mut self,
        runtime: &mut Runtime,
        open: &mut Open,
        to: Address,
        now: u64,
    ) -> Result<Stage, Halt> {
        Calls::ready(runtime, open, to, now)?;
        let Call { call, client, action, arguments, .. } = &open.call;
        self.watches.see(runtime);
        let (answer, reads) = context::reads_of(|| runtime.ask(to, action, arguments));
        self.watches.asked((action, arguments), to, &reads, &answer);
        match answer {
            Err(why) => Err(Halt::ends(End::Refused { why })),
            Ok(Answer::Now(answer)) => Err(Halt::ends(answered(answer))),
            Ok(Answer::Later(later)) => {
                let chain = Arc::new(Chain::asked(runtime.client_call(client.clone(), *call)));
                let answer = Rc::new(RefCell::new(None));
                let slot = Rc::clone(&answer);
                runtime.answer_later(to, &chain, later, move |answer| {
                    *slot.borrow_mut() = Some(answer);
                });
                let until = now.saturating_add(WITHIN);
                Ok(Stage::Answers(Answering { chain, answer, until }))
            }
        }
    }

    /// Runs the command of `open`, or says what the person is to be asked:
    /// with `yes`, the digest of the words they allowed, if those are still
    /// the words.
    fn run(
        &mut self,
        runtime: &mut Runtime,
        desk: &Desk<'_>,
        open: &mut Open,
        asked: Asked,
        yes: Option<&Digest>,
        now: u64,
    ) -> Result<Stage, Halt> {
        let (to, command) = (asked.to, &*asked.command);
        Calls::ready(runtime, open, to, now)?;
        if !command.in_range() {
            return Err(refused(&out_of_range()));
        }
        let Some(state) = runtime.state_at(to, command) else {
            return Err(Halt::ends(End::NoTarget));
        };
        if !state.is_available() {
            let reason = state.reason().cloned().unwrap_or_else(crate::text::no_answer);
            if !state.is_managed() {
                return Err(refused(&reason));
            }
            return Err(Halt::ends(End::Managed {
                why: reason.in_english(),
                managed: (desk.words)(&reason),
                shown: runtime.card_of(to, command).map_err(|why| refused(&why))?,
            }));
        }
        let call = open.call.call;
        // The values may say that the person is asked about a command that
        // the service let go by its marks, and the desktop's own app has a
        // serial for what it does.
        let acted_on = runtime.acted_on(to, command);
        if acted_on.plan().is_some() && !command.attributes().uses.contains(&uses::SYSTEM_ELEVATE) {
            log::bug(format_args!(
                "{} says a plan of an administrator's, and its `uses` do not name {}",
                command.id(),
                uses::SYSTEM_ELEVATE
            ));
            return Err(refused(&NotAdministered::NotAllowed.reason()));
        }
        if open.call.go == Go::Ask || yes.is_some() || acted_on.is_told_first() {
            // The person's own use of the window comes first, and only then
            // are the words made that the yes is held against.
            if yes.is_some() && person_first(runtime, desk, open, to, now) {
                return Err(Halt::Waits);
            }
            let shown = runtime.card_of(to, command).map_err(|why| refused(&why))?;
            let shown = as_told(runtime, shown, open.call.go)?;
            if yes != Some(&shown.digest()) {
                self.says.push(FromApp::Ready { call, shown });
                return Ok(Stage::Asked(asked));
            }
        } else if person_first(runtime, desk, open, to, now) {
            return Err(Halt::Waits);
        }
        let before = Before { strict: acted_on.how_strict(), items: runtime.items_of(to, command) };
        if let Some(plan) = acted_on.plan() {
            let (called, plan) = (open.called(runtime), plan.clone());
            let chain = Arc::new(Chain::called(called, command).raised(before.strict));
            let came = Rc::new(RefCell::new(None));
            let slot = Rc::clone(&came);
            runtime.asks_before(to, &chain, plan.clone(), move |answer| {
                *slot.borrow_mut() = Some(answer);
            });
            return Ok(Stage::Prompts(asked, Box::new(Prompting { chain, plan, before, came })));
        }
        let called = open.called(runtime);
        Ok(Calls::begin(runtime, asked, called, before))
    }

    /// Runs the command of `open` once `plan` is done, which was all that it
    /// changes, with what it said `before` that. One whose target is gone has
    /// nothing left to do.
    fn administered(
        runtime: &mut Runtime,
        open: &Open,
        asked: Asked,
        plan: AdministratorPlan,
        before: Before,
    ) -> Result<Stage, Halt> {
        if runtime.state_at(asked.to, &*asked.command).is_none() {
            return Err(Halt::ends(End::Done { undo: None }));
        }
        let called = ClientCall { administered: Some(plan), ..open.called(runtime) };
        Ok(Calls::begin(runtime, asked, called, before))
    }

    /// Runs the command of `asked`, which said `before` what it acts on, for the
    /// client's call `called`.
    fn begin(runtime: &mut Runtime, asked: Asked, called: ClientCall, before: Before) -> Stage {
        let Asked { to, command, history } = asked;
        let attributes = command.attributes();
        let chain = Arc::new(Chain::called(called, &*command).raised(before.strict));
        runtime.run_call(to, command.clone_command(), &chain, history);
        Stage::Runs(Box::new(Running {
            to,
            command,
            chain,
            before: before.items,
            long: attributes.long,
            returns: attributes.returns,
            views: attributes.view,
            told: None,
            tells: false,
            canceled: false,
        }))
    }

    /// Answers a question of the service's.
    fn answer(&mut self, runtime: &mut Runtime, question: Question) {
        self.says.push(match question {
            Question::Complete { ask, action, argument, typed } => {
                let (values, more) = runtime.complete(&action, &argument, &typed);
                FromApp::Completed { ask, values, more }
            }
            Question::Prompt { ask, prompt, arguments } => {
                FromApp::Prompted { ask, messages: runtime.prompt(&prompt, &arguments) }
            }
        });
    }

    /// Looks at how the calls stand that ran or wait for an answer, once the
    /// turn's batches ran and its frames were handed over: `frames` says how
    /// far those are, for every open window.
    pub(crate) fn look(&mut self, runtime: &mut Runtime, now: u64, frames: &[Frames]) {
        for mut open in std::mem::take(&mut self.open) {
            let call = open.call.call;
            match &mut open.stage {
                Stage::Runs(running) => {
                    self.tell_progress(runtime, call, running, now);
                    let Some(end) = outcome(runtime, running) else {
                        self.open.push(open);
                        continue;
                    };
                    let touched = touched_by(runtime, running);
                    let shows = !matches!(end, End::Refused { .. }) && !running.canceled;
                    let frames: Vec<(InstanceId, u64)> = frames
                        .iter()
                        .filter_map(|window| Some((window.root, window.awaited?)))
                        .filter(|_| shows)
                        .collect();
                    if frames.is_empty() {
                        self.ended(call, end, touched);
                        continue;
                    }
                    let until = now.saturating_add(FRAME_WITHIN);
                    open.stage = Stage::Shows(Showed { end, touched, frames, until });
                    self.open.push(open);
                }
                Stage::Prompts(asked, prompting) => {
                    let came = prompting.came.borrow_mut().take();
                    match came {
                        None => self.open.push(open),
                        Some(Ok(())) => {
                            let (plan, before) = (prompting.plan.clone(), prompting.before.clone());
                            open.stage = Stage::Administered(asked.clone(), plan, before);
                            open.looked = false;
                            self.open.push(open);
                        }
                        Some(Err(not)) => self.ended(call, not_administered(&not), Vec::new()),
                    }
                }
                Stage::Answers(answering) => match answer_of(runtime, answering, now) {
                    Some(end) => self.ended(call, end, Vec::new()),
                    None => self.open.push(open),
                },
                Stage::Shows(showed) => {
                    let waits = |&(root, serial): &(InstanceId, u64)| {
                        // A window that closed or is hidden draws no more.
                        frames.iter().any(|window| {
                            window.root == root && window.awaited.is_some() && window.drawn < serial
                        })
                    };
                    if now < showed.until && showed.frames.iter().any(waits) {
                        self.open.push(open);
                        continue;
                    }
                    let Stage::Shows(Showed { end, touched, .. }) = open.stage else { continue };
                    self.ended(call, end, touched);
                }
                Stage::Comes
                | Stage::Asked(_)
                | Stage::Allowed(..)
                | Stage::Administered(..)
                | Stage::ReadAsked(_)
                | Stage::ReadAllowed(..) => self.open.push(open),
            }
        }
        self.watches.see(runtime);
        let queries = self.watches.take_changed();
        if !queries.is_empty() {
            self.says.push(FromApp::Changed { queries });
        }
    }

    /// Tells how far `running` is, if that is new and not too soon after the
    /// last time.
    fn tell_progress(
        &mut self,
        runtime: &mut Runtime,
        call: CallNumber,
        running: &mut Running,
        now: u64,
    ) {
        let Some(work) = runtime.work_of(&running.chain) else { return };
        let soon = running.told.is_some_and(|told| now < told.saturating_add(PROGRESS_APART));
        running.tells = work.told.is_some() && !running.canceled;
        if soon || !running.tells {
            return;
        }
        if let Some(report) = work.told.take() {
            let text = report.text().map_or_default(Text::in_english);
            self.says.push(FromApp::Progress { call, part: report.fraction(), text });
            (running.told, running.tells) = (Some(now), false);
        }
    }

    /// Whether the calls wait to hear which frames were drawn, or will after
    /// this turn.
    pub(crate) fn follow_frames(&self) -> bool {
        self.open.iter().any(|open| matches!(open.stage, Stage::Runs(_) | Stage::Shows(_)))
    }

    /// When the calls have something to do that no event brings: at once
    /// while some wait for their part of a batch.
    pub(crate) fn due(&self) -> Option<u64> {
        let waits = |open: &Open| open.goes_in_batch() && (!open.looked || self.stale);
        if !self.questions.is_empty()
            || self.open.iter().any(waits)
            || (!self.away && self.watches.is_due())
        {
            return Some(0);
        }
        self.open.iter().filter_map(Open::due).min()
    }

    /// Lets `call` go, whose end is told already.
    pub(crate) fn forget(&mut self, call: CallNumber) {
        self.open.retain(|open| open.call.call != call);
    }

    /// What the service is to be told, once.
    pub(crate) fn take_says(&mut self) -> Vec<FromApp> {
        std::mem::take(&mut self.says)
    }
}

/// `shown` as the service is told it for a call it gave with `go`: the yes that
/// comes back is to the words it read.
fn as_told(runtime: &Runtime, shown: Shown, go: Go) -> Result<Shown, Halt> {
    let version = runtime.version_spoken();
    if shown.is_asked_whole(version, go) {
        return Ok(shown.in_version(version));
    }
    Err(Halt::ends(End::Refused { why: OLDER_SYSTEM.to_owned() }))
}

/// The end of a call that is refused for `why`.
fn refused(why: &Text) -> Halt {
    Halt::ends(End::Refused { why: why.in_english() })
}

/// The end of a call whose plan was not done.
fn not_administered(not: &NotAdministered) -> End {
    let why = not.reason().in_english();
    match not {
        NotAdministered::Canceled => End::Declined,
        NotAdministered::NotNow
        | NotAdministered::PersonOnly
        | NotAdministered::NotAdministrator
        | NotAdministered::NotAllowed => End::Refused { why },
        NotAdministered::Gone | NotAdministered::Failed(_) | NotAdministered::Partly(_) => {
            End::Failed { why }
        }
    }
}

/// The end of a query with `answer`.
fn answered(answer: Result<Value, String>) -> End {
    match answer {
        Ok(value) => End::Value { value },
        Err(why) => End::Failed { why },
    }
}

/// Whether `open`, which `to` would run, waits for the person: it changes
/// what the window with the keyboard shows, and they did something there a
/// moment ago.
fn person_first(
    runtime: &Runtime,
    desk: &Desk<'_>,
    open: &mut Open,
    to: Address,
    now: u64,
) -> bool {
    open.again = None;
    let Some(Front { root, person: Some(last) }) = desk.front else { return false };
    let rests = last.saturating_add(PERSON_HAS);
    if now >= rests || !runtime.shows(root, to) {
        return false;
    }
    let since = *open.for_person.0.get_or_insert(now);
    let until = since.saturating_add(PERSON_MOST);
    open.again = Some(until.min(rests)).filter(|again| now < *again);
    now < until
}

/// How `running` ended, once it did.
fn outcome(runtime: &mut Runtime, running: &Running) -> Option<End> {
    if running.canceled {
        return Some(End::Stopped { why: None });
    }
    let held = runtime.holds_work_of(&running.chain) || runtime.sends_in(&running.chain);
    let works = runtime.goes_on(&running.chain);
    let Some(Work { first, fell, unopened, stopped, .. }) = runtime.work_of(&running.chain) else {
        return Some(End::Stopped { why: None });
    };
    let reply = match first {
        Some(First::Refused(why)) => return Some(End::Refused { why: why.in_english() }),
        Some(First::Failed(why)) => return Some(End::Failed { why: why.in_english() }),
        Some(First::Ran(reply)) => reply.clone(),
        // It waits for a card, or what it was for ended before it ran.
        None if held => return None,
        None => return Some(End::NoTarget),
    };
    match fell {
        Some(Fell::Refused(why)) => return Some(End::Refused { why: why.in_english() }),
        Some(Fell::Failed(why)) => return Some(End::Failed { why: why.in_english() }),
        None => {}
    }
    let answers = running.returns.is_some() && reply.is_none();
    if running.long || answers {
        if let Some(why) = stopped {
            return Some(End::Stopped { why: why.as_ref().map(Text::in_english) });
        }
        if works {
            return None;
        }
    }
    if held {
        return None;
    }
    if let Some(value) = reply {
        return Some(End::Value { value });
    }
    if let Some(why) = unopened {
        return Some(End::Refused { why: why.in_english() });
    }
    if let Some(returns) = running.returns {
        // The service reads an end without a value as no answer.
        log::bug(format_args!(
            "{} returns {}, but its call ended with neither a reply nor a failure",
            running.command.id(),
            returns.name()
        ));
    }
    let undo = runtime.undo_of(&running.chain);
    Some(End::Done { undo })
}

/// What `running`, which is over, touched.
fn touched_by(runtime: &mut Runtime, running: &mut Running) -> Vec<Touched> {
    let before = std::mem::take(&mut running.before);
    let after = if runtime.is_there(running.to) {
        runtime.items_of(running.to, &*running.command)
    } else {
        // Nobody is left to say what became of them.
        before.clone()
    };
    match runtime.end_call(&running.chain) {
        Some(work) => touched::touched(runtime, before, after, &work, running.views),
        None => Vec::new(),
    }
}

/// How the query of `answering` ended, once it did.
fn answer_of(runtime: &mut Runtime, answering: &Answering, now: u64) -> Option<End> {
    if let Some(answer) = answering.answer.borrow_mut().take() {
        return Some(answered(answer));
    }
    if !runtime.goes_on(&answering.chain) {
        // Whoever answers it ended.
        return Some(End::Stopped { why: None });
    }
    if now < answering.until {
        return None;
    }
    runtime.give_up_call(&answering.chain);
    Some(End::TookTooLong)
}
