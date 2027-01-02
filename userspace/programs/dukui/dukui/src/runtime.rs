// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runtime: the batch that runs commands and rebuilds views (sections
//! 8.4 to 8.8 and 18.2 of the design).
//!
//! One batch takes everything that arrived and runs it in order:
//!
//! 1. each command, then the commands it queued (`run_next`, `send`, the
//!    commands `.then` makes, a model's `changes` and `changed_keys`), in
//!    the order asked, until none are left; each checked first against its
//!    chain (a client's `uses`), against its `range` (a value outside it, or
//!    NaN, is refused from every sender) and by `command_state` unless it is
//!    internal, and then held for a card that asks the person when its chain
//!    needs their yes (`asking.rs`);
//! 2. the undo step each command and its descendants recorded;
//! 3. the views that changed, by the rebuild rule: the component that ran,
//!    its holders up to the window and every part inside it; and every
//!    component whose last view read a model that changed; then the
//!    subscriptions no view read again that were made of one;
//! 4. focus, reveal and renaming, on the rebuilt views;
//! 5. the frame, which the window host builds;
//! 6. the rest: `run_apart`'s commands for the next batch, and the tasks
//!    the batch's commands spawned.
//!
//! What tasks and senders hand back waits in the inbox, and joins the
//! next batch's input, after what is already queued there; a task's
//! result runs in the task's chain,
//! and records its undo into the step of the command that spawned it
//! (section 9.10).
//!
//! A window nobody can see runs its commands but describes no view; the
//! changes its components subscribe to are held, merged for each origin,
//! and delivered before it shows or before any command reaches it.

mod asked;
mod asking;
pub(crate) mod called;
mod capture;
mod chooser;
mod flows;
pub(crate) mod frames;
mod marks;

pub(crate) use chooser::{Ask, By, Chosen, Mode};
use marks::{Changes, Ended, ModelMarks};
pub(crate) use noting::Asking;
use noting::Sending;
pub(crate) use print::Ask as PrintAsk;
pub(crate) use sign_in::SignedIn;
use stored::StoredModel;

use std::any::TypeId;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dukui_platform::shell::ShellRequest;

#[cfg(feature = "testing")]
use crate::ActsOn;
use crate::actions::bridge::Bridge;
use crate::app::Folders;
use crate::bar::{BASE, BarAsk};
use crate::chain::{self, Chain, ChainAge, DialogKind, Mark, Refusal, Terms, WorkOf, age_now};
use crate::clipboard::{self, Exchange};
use crate::command::{AnyCommand, ErasedKeyed, Returns, Route, uses};
use crate::component::AnyComponent;
use crate::context::{self, DocumentEdit, Reads};
use crate::cx::picture::Take;
use crate::cx::{CxCore, OutsideLink, TaskSeam, Then, UiCall};
use crate::document::EditKind;
use crate::element::{Act, Kind, Memos, ModelRoute, Node, RunMark};
use crate::emoji::{Pick, Remembered};
use crate::feedback::Feedback;
use crate::file::FileRef;
use crate::file::service::Service;
use crate::find_window::WindowAsk;
use crate::global_shortcuts::Shortcuts;
use crate::holders::Holders;
use crate::ids::{Address, InstanceId, ModelId, StepId};
use crate::inspector::record::{Because, Place, Recorder, SystemValue, Via};
use crate::keep::{self, Here};
use crate::key::{ElementKey, ModelKey};
use crate::layout::{Edge, Point};
use crate::log;
use crate::model::{AnyModel, Model, Shared};
use crate::network::{self, Connectivity, Network};
use crate::part::{OnCommand, PartNode, Reach};
use crate::permission::{Permissions, SystemService};
use crate::power::{self, Power};
use crate::reconcile::{Retained, reconcile};
use crate::recording::past::Holder;
use crate::rng::Rng;
use crate::stored::store::Store;
use crate::subscription::{Change, Delivery, ErasedSubscription, SubscriptionIdentity, What};
use crate::system::WindowTraits;
use crate::system_event::SystemEvent;
use crate::task::tasks::{self, Asked, Outcome, Spawner, Tasks};
use crate::task::{KeyMode, TaskId};
#[cfg(feature = "testing")]
use crate::testing::OpenedLink;
use crate::time;
use crate::window::WindowCall;
use crate::window_tree::window_mods::watches_window;
use crate::{
    Attributes, CommandState, Component, DateTime, Origin, Priority, Text, TrimLevel, Url,
};

/// The UI thread's runtime: every component and model of a running app,
/// and the commands on their way to them.
pub(crate) struct Runtime {
    roots: HashMap<InstanceId, Root>,
    instances: HashMap<InstanceId, Instance>,
    models: HashMap<ModelId, ModelEntry>,
    /// The app's one model of each type, kept alive with the app.
    app_models: Vec<Rc<dyn AnyModel>>,
    app_model_ids: HashMap<TypeId, ModelId>,
    /// What the next batches run: each group is one undo step's start.
    input: VecDeque<Vec<Queued>>,
    /// `run_apart`'s commands, which the batch after this one runs.
    later: Vec<Queued>,
    held: HashMap<InstanceId, Vec<Held>>,
    /// Parts made and not yet shown, with the commands sent to them,
    /// which run once a view shows them.
    unshown: HashMap<InstanceId, Vec<Queued>>,
    /// The steps to undo, the last one last.
    history: VecDeque<UndoStep>,
    /// The steps undone, the last undone last, which redo runs.
    redo: VecDeque<UndoStep>,
    /// The steps that ran, or were dropped, while tasks still held them
    /// open, emptied: what a result records after that comes back as a step
    /// under the same name (section 9.10).
    cut_short: Vec<CutShort>,
    /// How the undo or the redo that runs falls short.
    shortfall: Shortfall,
    /// What the person is told of the last undo or redo, which fell short.
    fell_short: Option<Undone>,
    /// The windows' roots, the one the person used last last: a closing
    /// window's model steps join the last one's history.
    used: Vec<InstanceId>,
    ui: Vec<(InstanceId, UiCall)>,
    /// The `cx.focus` calls that named an element, by the root of the
    /// window they are for, which its host takes after the views show.
    focus_asks: Vec<FocusAsk>,
    /// The `cx.reveal` calls that named a list, by the root of the window
    /// they are for, with the list's name and the row's key, which its
    /// host takes after the views show.
    reveal_asks: Vec<(InstanceId, InstanceId, ElementKey, (ElementKey, bool))>,
    /// The `cx.edit_row` calls, by the root of the window they are for,
    /// with the list's name and the row's key, which its host takes after
    /// the views show.
    edit_asks: Vec<(InstanceId, InstanceId, ElementKey, ElementKey)>,
    /// The `cx.scroll_to` calls, by the root of the window they are for,
    /// with the scroll's name and the edge, which its host takes after the
    /// views show.
    scroll_asks: Vec<(InstanceId, InstanceId, ElementKey, Option<Edge>)>,
    /// The menus `cx.show_menu` asked for, each as the window's root, the
    /// component that asked and the name of the element.
    menu_asks: Vec<(InstanceId, InstanceId, ElementKey, Option<Point>)>,
    /// The elements `cx.picture_of` named, each as the window's root, the
    /// component that asked and the name, with where what it draws goes.
    picture_asks: Vec<(InstanceId, InstanceId, ElementKey, Take)>,
    /// The `cx.announce` calls, by the root of the window they are for,
    /// which its host takes after the views show.
    announcements: Vec<(InstanceId, Text)>,
    /// The bars `cx.offer_undo` and `cx.show_note` asked for, by the root
    /// of the window they are for; the last of a window is the one shown.
    bars: Vec<(InstanceId, BarAsk)>,
    /// What the batch being run changed in the undo history, by the root of
    /// the window: the step it recorded or merged into, which an offered
    /// Undo needs, or none for an undo, a redo or a merge that left no step.
    /// Any entry takes down the bar of an earlier step.
    recorded: Vec<(Option<InstanceId>, Option<StepId>)>,
    /// The `cx.pick_emoji` calls, by the root of the window they are for,
    /// which its host takes after the views show.
    emoji_asks: Vec<(InstanceId, Pick)>,
    /// The requests to confirm the person.
    verifying: verify::Verifying,
    /// The captures of the screen the app asked for.
    capturing: capture::Capturing,
    /// The Terminals that the app asked for in its windows.
    terminals: terminal_pane::Terminals,
    /// What the models and the windows' components asked of the app's
    /// windows, each with the root of the window it came from, which the app
    /// host takes after the batch. A model's came from none.
    window_calls: Vec<(Option<InstanceId>, WindowCall)>,
    /// The emoji the person picked lately and their skin tone, for every
    /// window of the app.
    emoji: Remembered,
    choosers: chooser::Choosers,
    prints: print::Prints,
    /// The sounds and haptics the commands asked for, in order, which the
    /// window host takes after the views show.
    feedback: Vec<Feedback>,
    clock: Box<dyn FnMut() -> DateTime>,
    now: DateTime,
    /// The monotonic clock, in nanoseconds, by which spans of time are
    /// measured: the wall clock is set while the app runs.
    steady: fn() -> u64,
    /// That clock as the batch began.
    began: Duration,
    /// The clock was set since the last batch.
    clock_set: bool,
    timers: timers::Timers,
    /// The streams that subscriptions run.
    flows: flows::Flows,
    /// Who draws animations of their own.
    frames: Vec<frames::Follower>,
    listeners: subscriptions::Listeners,
    rng: Rng,
    tasks: Tasks,
    /// The undo step of the group running now, and the tasks its commands
    /// spawned that hold it open.
    step: StepId,
    opening: usize,
    /// The documents those commands changed.
    step_documents: Vec<StepDocument>,
    /// The work held until the person answers, and what the actions service
    /// is told.
    asking: asking::Asking,
    /// What copying and pasting reach: the platform's clipboard.
    clipboard: Exchange,
    /// The commands proposed as global shortcuts, and what became of them.
    pub(crate) shortcuts: Shortcuts,
    /// The files the app keeps between runs.
    store: Store,
    /// The file of each stored model.
    stored_models: HashMap<ModelId, StoredModel>,
    /// The stored models whose marks changed since they were handed to the
    /// store.
    marked: HashSet<ModelId>,
    /// The marks of what is being made: those the command running leaves,
    /// or those a window comes back with.
    making: Vec<Mark>,
    /// The marks of what ended, which chains that began before met.
    ended: Ended,
    /// The age no chain had reached as the batch under way, or the last
    /// one, began.
    batch_age: ChainAge,
    /// The permissions, and the requests that wait for the person.
    pub(crate) permissions: Permissions,
    /// The addresses to open outside the app, each with the window that
    /// tells the person when nothing opens it, if one was open, and who began
    /// the chain that opens it.
    links: Vec<(Option<InstanceId>, (Url, Origin))>,
    /// The files to show in their folders, each with the window that tells
    /// the person when one cannot be.
    folder_asks: Vec<(InstanceId, FileRef)>,
    /// What the desktop asks of the window server, and whether it is for
    /// the person.
    shell_asks: Vec<(ShellRequest, bool)>,
    /// What the app asks about the windows of other programs.
    window_asks: Vec<WindowAsk>,
    /// The plans to have done as an administrator, until the window sends
    /// them after the person's last act.
    plans_asked: Vec<administrator::Asks>,
    /// What a test has not yet answered of what docd would be asked, where
    /// the app runs in one.
    #[cfg(feature = "testing")]
    pub(crate) asks_for_test: Option<Vec<administrator::Asks>>,
    /// What the files that a test's administrator let be saved held before.
    #[cfg(feature = "testing")]
    pub(crate) saved_for_test: crate::testing::Before,
    /// The administrator's work that a test says there is.
    #[cfg(feature = "testing")]
    pub(crate) work_for_test: Vec<crate::AdministratorsWork>,
    /// The page that the test unlocked.
    #[cfg(feature = "testing")]
    pub(crate) unlocked_for_test: Option<crate::administrator::Lives>,
    /// The notifications the app has posted.
    pub(crate) notifications: notifications::Notifications,
    /// The sign-in that waits for its answer.
    signing_in: Option<sign_in::SigningIn>,
    /// How many sign-ins began.
    sign_ins_begun: u64,
    /// What the app does, while an inspector is open.
    recorder: Option<Box<Recorder>>,
    /// The app's past, while one is kept to be played again.
    past: Holder,
    /// How the command the host is about to send came, until the batch
    /// that runs it.
    arriving: Via,
    /// The clients' calls that run, and what became of them.
    called: called::Called,
    /// The calls of the app's pages over the bridge.
    pub(crate) bridge: Bridge,
    /// Every chain that ran a command, and every `start`'s, for a test.
    #[cfg(feature = "testing")]
    chains: Vec<Arc<Chain>>,
    /// Every address opened outside the app, for a test.
    #[cfg(feature = "testing")]
    opened_links: Vec<OpenedLink>,
    /// Every file that was to be shown in its folder, for the tests.
    #[cfg(feature = "testing")]
    shown_in_folders: Vec<FileRef>,
    /// What each `cx.focus` that found nothing named, for a test.
    #[cfg(feature = "testing")]
    lost_focus: Vec<String>,
}

/// A window's root component.
struct Root {
    component: Box<dyn AnyComponent>,
    hidden: bool,
    /// One of the window's components was viewed since the window's view
    /// was last taken.
    viewed: bool,
    /// What the window is to its views, which read it.
    traits: WindowTraits,
    /// What the window keeps of its views' arrangement, which they read.
    here: Here,
    /// The window is hidden, but its views are built in the next batch,
    /// for what they say of the window (section 7.3).
    peek: bool,
}

/// A name that `cx.focus` gave, for the window's host to find.
struct FocusAsk {
    window: InstanceId,
    instance: InstanceId,
    name: ElementKey,
    /// The view the component showed then, for a test.
    #[cfg(feature = "testing")]
    view: Option<Rc<Node>>,
}

/// A component's life: a window's root or a part.
struct Instance {
    parent: Option<InstanceId>,
    window: InstanceId,
    depth: usize,
    /// How the holder reaches this part; `None` for a root.
    reach: Option<Reach>,
    on_command: Option<OnCommand>,
    type_name: &'static str,
    /// The type of its group of commands.
    group: TypeId,
    needs_view: bool,
    /// What the last view read of models. Parts are not noted for a view.
    reads: Reads,
    retained: Option<Retained>,
    /// The element tree its last view returned.
    view: Option<Rc<Node>>,
    memos: Memos,
    /// The parts the last view showed.
    parts: Vec<InstanceId>,
    /// The names the last view gave with `.id`.
    names: Vec<ElementKey>,
    /// Whether the last view holds a deferred node, whose content the
    /// window host builds later, so a name it holds is not in `names`.
    defers: bool,
    /// Whether the last view says something of the window that is read
    /// while the window is hidden.
    watches_window: bool,
    offers: Vec<Offer>,
    subscriptions: Vec<ErasedSubscription>,
    /// What its subscriptions were made of.
    subscription_reads: Reads,
    /// Something of that changed since: the age of the chains before the
    /// batch that changed it.
    outdated: Option<ChainAge>,
    marks: Vec<Mark>,
    /// Why its view is to be built again, while an inspector is open.
    because: Vec<Because>,
}

impl Instance {
    fn new(
        parent: Option<InstanceId>,
        window: InstanceId,
        depth: usize,
        type_name: &'static str,
        group: TypeId,
    ) -> Instance {
        Instance {
            parent,
            window,
            depth,
            reach: None,
            on_command: None,
            type_name,
            group,
            needs_view: true,
            reads: Reads::default(),
            retained: None,
            view: None,
            memos: Memos::default(),
            parts: Vec::new(),
            names: Vec::new(),
            defers: false,
            watches_window: false,
            offers: Vec::new(),
            subscriptions: Vec::new(),
            subscription_reads: Reads::default(),
            outdated: None,
            marks: Vec::new(),
            because: Vec::new(),
        }
    }
}

/// A model the runtime knows.
struct ModelEntry {
    model: Weak<dyn AnyModel>,
    reports_touched: bool,
    subscriptions: Vec<ErasedSubscription>,
    /// What its subscriptions were made of.
    subscription_reads: Reads,
    /// Something of that changed since: the age of the chains before the
    /// batch that changed it.
    outdated: Option<ChainAge>,
    /// Who follows this model's changes, by which of their subscriptions.
    subscribers: Vec<(Address, SubscriptionIdentity)>,
    marks: ModelMarks,
}

/// A command on its way.
pub(crate) struct Queued {
    to: Address,
    command: Box<dyn AnyCommand>,
    chain: Arc<Chain>,
    /// The window the step came from, for `is_own` and the undo history.
    window: Option<InstanceId>,
    /// Whether it is part of an undo.
    undo: bool,
    /// Who hears how it ended, and how.
    then: Option<(Address, Then)>,
    /// Whether it reports work already done: a change, a held change, a
    /// task's result, item or end, a sender's command, or the answer that
    /// tells a sender how its command ended. These run even after their
    /// chain failed, since what they report happened; a chain that failed
    /// drops only the commands its commands asked for next.
    reports: bool,
    /// Whether a command that reports sent it, or one such a command sent
    /// on: the person asked for none of these, so like the report itself
    /// it pastes nothing, and copies only a moment after the person's
    /// input (section 16.5). Unlike `reports`, it does not keep the
    /// command running after its chain failed.
    after_report: bool,
    /// The priority it passes on to the tasks its `run` spawns: the one
    /// of the task whose work it continues, or else its chain's.
    priority: Option<Priority>,
    /// The undo step it records into: for a task's result the step of the
    /// command that spawned the task, for a held change the step that
    /// changed the model.
    joins: Option<StepId>,
    /// The task that handed it back, whose cancel stops it until it runs.
    task: Option<TaskId>,
    /// Whether it is one of the inverses an undo or a redo runs, rather
    /// than a command one of them sent on.
    inverse: bool,
    /// Which control sent it as the person's edit, so that its step may
    /// merge with the last (section 9.10).
    edit_by: Option<EditBy>,
    /// On the first command of an undo or a redo: what its inverses
    /// record.
    replay: Option<Replay>,
    /// Whether what it asks for is done: a client's command whose plan an
    /// administrator allowed first. Its state and what it acts on were asked
    /// before that, and would say by now that nothing is left to do.
    is_done: bool,
    /// The person's yes, for a command that waited for one.
    yes: Option<asking::Yes>,
    /// On the first command of a group that was held: how many times the
    /// group holds the step it joins open.
    releases: usize,
    /// What is known of `task`, whose work is over, so that a cancel stops
    /// the command still if it is held.
    landing: Option<tasks::Landing>,
    /// How it came, for an inspector.
    via: Via,
    /// The window whose history its step goes into, for a client's call of
    /// a model's command, which comes from no window (section 9.10).
    history: Option<InstanceId>,
}

/// A step's inverses, each with where it goes.
type Inverses = Vec<(Address, Box<dyn AnyCommand>)>;

/// What an undo or a redo records: its commands' own inverses, the other
/// way's step, named as the step it ran.
struct Replay {
    redo: bool,
    lead: Option<Box<dyn AnyCommand>>,
    edit: Option<TextEdit>,
    by: Option<String>,
    /// The ages of the step it ran.
    ages: (ChainAge, ChainAge),
    /// The documents it changed.
    documents: Vec<StepDocument>,
}

/// The control a command came from as the person edited its value, whose
/// steps merge while the person keeps editing (section 9.10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EditBy {
    /// A value control, whose steps merge while its commands differ only
    /// in their value.
    Value,
    /// The text control numbered `control` in its window, whose editing
    /// core says where a run of typing ends and what kind of edit it is.
    Text { control: u64, mark: RunMark },
}

/// The text edit that a step began with.
#[derive(Clone, Copy, Debug)]
struct TextEdit {
    kind: EditKind,
    /// The number of the control that made it, in its window.
    control: u64,
}

/// What names an undo step: the command that began it, the kind of the
/// text edit it began with, when a text control sent it, and the client
/// whose call it was.
#[derive(Clone, Copy)]
pub(crate) struct StepName<'a> {
    pub(crate) lead: &'a dyn AnyCommand,
    pub(crate) edit: Option<EditKind>,
    pub(crate) by: Option<&'a str>,
}

/// What [`Runtime::undo`] and [`Runtime::redo`] did.
pub(crate) enum Undone {
    /// The window's history holds no step that way.
    Nothing,
    /// The step's inverses are on their way.
    Ran,
    /// An inverse can no longer run, as what it names is gone: the step
    /// is dropped, and the person is told why.
    Gone { lead: Option<Box<dyn AnyCommand>>, edit: Option<EditKind>, reason: Text },
    /// An inverse cannot run now; the step stays.
    Refused(CommandState),
}

/// A step out of the histories that tasks still hold open.
struct CutShort {
    step: UndoStep,
    /// Whether it was a step to redo.
    redo: bool,
}

/// What of an undo or a redo did not run.
#[derive(Default)]
struct Shortfall {
    /// Why the first inverse that did not run did not.
    reason: Option<Text>,
    /// The inverses that may still run, in the order recorded: the ones
    /// after one that failed, or from one on that could not run now.
    left: Inverses,
}

/// How many steps a window's history keeps, the oldest given up first.
pub(crate) const MOST_STEPS: usize = 1000;

/// How many inverses a run of typing in an editor merges into one step:
/// typing that never pauses begins a new one after these.
pub(crate) const MOST_IN_A_RUN: usize = 1000;

/// The pause that ends a run of a control's steps.
const RUN_PAUSE: std::time::Duration = std::time::Duration::from_secs(1);

/// The run of edits a step of a control's keeps merging: where its
/// commands go, what a later edit must match to go on with it, and when
/// the last came.
struct Run {
    to: Address,
    of: RunOf,
    at: Duration,
}

/// What became of an edit that might merge into the last step.
enum Merged {
    No,
    /// It is in this step.
    Into(StepId),
    /// It is, and the step went, as it would set what the edit set.
    Away,
}

/// Whose run of edits a step holds.
enum RunOf {
    /// A value control's: its last command, which a later one equals but
    /// for its value.
    Value(Box<dyn AnyCommand>),
    /// The text control with this number's.
    Text(u64),
}

impl Queued {
    /// `command` on its way to `to` in `chain`, outside any window and
    /// undo, reporting nothing, at its chain's priority.
    fn new(to: Address, command: Box<dyn AnyCommand>, chain: Arc<Chain>) -> Queued {
        Queued {
            to,
            command,
            chain,
            window: None,
            undo: false,
            then: None,
            reports: false,
            after_report: false,
            priority: None,
            joins: None,
            task: None,
            inverse: false,
            edit_by: None,
            replay: None,
            is_done: false,
            yes: None,
            releases: 0,
            landing: None,
            via: Via::App,
            history: None,
        }
    }
}

/// A change held for a component in a window nobody can see.
struct Held {
    to: Address,
    identity: SubscriptionIdentity,
    chain: Arc<Chain>,
    window: Option<InstanceId>,
    change: Change,
    /// The undo step of the group that changed the model.
    step: StepId,
}

/// One undo step: the inverses its commands recorded, in order, and the
/// tasks that still hold it open for their results' inverses.
pub(crate) struct UndoStep {
    id: StepId,
    window: Option<InstanceId>,
    inverses: Vec<(Address, Box<dyn AnyCommand>)>,
    open: usize,
    /// The command that began it, which names it.
    lead: Option<Box<dyn AnyCommand>>,
    /// The kind of the text edit that began it, which names it when its
    /// command is internal, as an editor's is.
    edit: Option<TextEdit>,
    /// The client whose call it was, as the person knows it.
    by: Option<String>,
    /// The run of a control's edits it holds, while it may merge.
    run: Option<Run>,
    /// The bar `cx.offer_undo` asked for before the step held anything,
    /// with who asked, which shows once a result records into it.
    bar: Option<(InstanceId, BarAsk)>,
    /// The ages of the chains as its commands began and as the last of its
    /// inverses was recorded: what those hold is of between.
    ages: (ChainAge, ChainAge),
    /// The documents it changed, which other windows may hold too.
    documents: Vec<StepDocument>,
}

/// A document that a step changed, with the model's command that puts back
/// what was there before, if another window than its own changed it.
type StepDocument = (ModelId, Option<Box<dyn AnyCommand>>);

impl UndoStep {
    /// Whether it is of the window whose root is `root`: a step made while
    /// no window was open is of every window.
    fn in_window(&self, root: Option<InstanceId>) -> bool {
        root.is_none() || self.window.is_none() || self.window == root
    }

    /// Between which ages what its inverses hold was read, those that its
    /// tasks are yet to record among them.
    fn recorded_over(&self) -> (ChainAge, ChainAge) {
        let (from, to) = self.ages;
        (from, if self.open > 0 { ChainAge::MAX } else { to })
    }

    /// The step without its inverses, for the tasks that still hold it.
    fn emptied(&self) -> UndoStep {
        UndoStep {
            id: self.id,
            window: self.window,
            inverses: Vec::new(),
            open: self.open,
            lead: self.lead.as_ref().map(|lead| lead.clone_command()),
            edit: self.edit,
            by: self.by.clone(),
            run: None,
            bar: None,
            ages: self.ages,
            documents: Vec::new(),
        }
    }

    /// `gone` ended, and its inverses with it. What they would have taken
    /// back of a document that is still open is taken back whole instead,
    /// after the inverses that are left.
    fn forget(&mut self, gone: Address) {
        let inverses = self.inverses.len();
        self.inverses.retain(|(to, _)| *to != gone);
        self.documents.retain(|(document, _)| Address::Model(*document) != gone);
        if self.inverses.len() < inverses {
            for (document, before) in &mut self.documents {
                let before = before.take().map(|before| (Address::Model(*document), before));
                self.inverses.splice(0..0, before);
            }
        }
    }

    /// Notes that it changed `documents` too. A step that no window made is
    /// of the first one's own window.
    fn changed(&mut self, documents: Vec<StepDocument>) {
        for (document, before) in documents {
            if self.window.is_none() {
                self.window = context::document_window(document);
            }
            if !self.documents.iter().any(|(known, _)| *known == document) {
                self.documents.push((document, before));
            }
        }
    }
}

/// A command a view offers, with where it goes.
pub(crate) struct Offer {
    pub(crate) name: Option<ElementKey>,
    pub(crate) to: Address,
    pub(crate) command: Rc<dyn AnyCommand>,
}

/// Reaches the component `id`, through its holders, and calls `f` with it.
/// `None` when it is gone or no longer where its holder keeps it. No holder
/// reads the parts on the way.
fn reach<R>(
    roots: &mut HashMap<InstanceId, Root>,
    instances: &HashMap<InstanceId, Instance>,
    id: InstanceId,
    f: impl FnOnce(&mut dyn AnyComponent) -> R,
) -> Option<R> {
    context::unnoted(|| find(roots, instances, id)).map(f)
}

/// The component `id`, through its holders.
fn find<'a>(
    roots: &'a mut HashMap<InstanceId, Root>,
    instances: &HashMap<InstanceId, Instance>,
    id: InstanceId,
) -> Option<&'a mut dyn AnyComponent> {
    let mut path: Vec<(InstanceId, Reach)> = Vec::new();
    let mut at = id;
    while let Some(instance) = instances.get(&at)
        && let (Some(parent), Some(reach)) = (instance.parent, &instance.reach)
    {
        path.push((at, Rc::clone(reach)));
        at = parent;
    }
    let mut component: &mut dyn AnyComponent = roots.get_mut(&at)?.component.as_mut();
    for (part_id, reach) in path.iter().rev() {
        let part = reach(component.as_any_mut())?;
        if part.part_id() != *part_id {
            return None;
        }
        component = part.component_mut();
    }
    Some(component)
}

impl Runtime {
    /// A runtime on this thread, whose clock is `clock`, whose IDs and
    /// random numbers come from `rng`, and whose app has `folders`.
    pub(crate) fn new(clock: Box<dyn FnMut() -> DateTime>, rng: Rng, folders: Folders) -> Runtime {
        context::begin();
        chain::begin();
        context::set_folders(folders.clone());
        time::settings::forget_batches();
        clipboard::hold(Vec::new());
        power::hold(Power::default());
        network::hold(Network::default());
        let mut clock = clock;
        let now = clock();
        let tasks = Tasks::new();
        let store = Store::new(folders.data.clone(), Arc::clone(tasks.inbox()));
        tasks.inbox().set_folders(folders);
        Runtime {
            roots: HashMap::new(),
            instances: HashMap::new(),
            models: HashMap::new(),
            app_models: Vec::new(),
            app_model_ids: HashMap::new(),
            input: VecDeque::new(),
            later: Vec::new(),
            held: HashMap::new(),
            unshown: HashMap::new(),
            history: VecDeque::new(),
            redo: VecDeque::new(),
            cut_short: Vec::new(),
            shortfall: Shortfall::default(),
            fell_short: None,
            used: Vec::new(),
            ui: Vec::new(),
            focus_asks: Vec::new(),
            reveal_asks: Vec::new(),
            edit_asks: Vec::new(),
            scroll_asks: Vec::new(),
            menu_asks: Vec::new(),
            picture_asks: Vec::new(),
            announcements: Vec::new(),
            bars: Vec::new(),
            recorded: Vec::new(),
            emoji_asks: Vec::new(),
            verifying: verify::Verifying::default(),
            capturing: capture::Capturing::default(),
            terminals: terminal_pane::Terminals::default(),
            window_calls: Vec::new(),
            emoji: Remembered::default(),
            choosers: chooser::Choosers::default(),
            prints: print::Prints::default(),
            feedback: Vec::new(),
            clock,
            now,
            steady: sysapi::time::monotonic_ns,
            began: Duration::ZERO,
            clock_set: false,
            timers: timers::Timers::default(),
            flows: flows::Flows::default(),
            frames: Vec::new(),
            listeners: subscriptions::Listeners::default(),
            rng,
            tasks,
            step: StepId::new(),
            opening: 0,
            step_documents: Vec::new(),
            asking: asking::Asking::default(),
            clipboard: Exchange::lacking(),
            shortcuts: Shortcuts::default(),
            store,
            stored_models: HashMap::new(),
            marked: HashSet::new(),
            making: Vec::new(),
            ended: Ended::default(),
            batch_age: age_now(),
            permissions: Permissions::new(Box::new(SystemService)),
            links: Vec::new(),
            folder_asks: Vec::new(),
            shell_asks: Vec::new(),
            window_asks: Vec::new(),
            plans_asked: Vec::new(),
            #[cfg(feature = "testing")]
            asks_for_test: None,
            #[cfg(feature = "testing")]
            saved_for_test: Vec::new(),
            #[cfg(feature = "testing")]
            work_for_test: Vec::new(),
            #[cfg(feature = "testing")]
            unlocked_for_test: None,
            notifications: notifications::Notifications::default(),
            signing_in: None,
            sign_ins_begun: 0,
            recorder: None,
            past: Holder::default(),
            arriving: Via::App,
            called: called::Called::default(),
            bridge: Bridge::default(),
            #[cfg(feature = "testing")]
            chains: Vec::new(),
            #[cfg(feature = "testing")]
            opened_links: Vec::new(),
            #[cfg(feature = "testing")]
            shown_in_folders: Vec::new(),
            #[cfg(feature = "testing")]
            lost_focus: Vec::new(),
        }
    }

    /// Has copying and pasting go through `port`, the clipboard of the
    /// platform the app's window is on.
    pub(crate) fn attach_clipboard(&mut self, port: Arc<dyn dukui_platform::Clipboard>) {
        self.clipboard.attach(port);
    }

    /// A generator of random numbers beside the runtime's own, which begins
    /// where that one is.
    pub(crate) fn split_rng(&mut self) -> Rng {
        Rng::seeded(self.rng.next_u64())
    }

    /// Has files that the person hands over, here or to another program, go
    /// through `service`.
    pub(crate) fn hand_over_by(&mut self, service: Option<Arc<Service>>) {
        self.clipboard.hand_over_by(service);
    }

    /// What hands files over, if it is there.
    pub(crate) fn service(&self) -> Option<&Arc<Service>> {
        self.clipboard.service()
    }

    /// The person gave real input: a key or button pressed, or the screen
    /// reader's action. Work of the app's own may copy for a second after.
    pub(crate) fn person_input(&mut self) {
        let at = self.steady();
        self.clipboard.person_input(at);
    }

    /// The clipboard now holds the kinds `mimes`, which what reads
    /// `system::clipboard()` must see.
    pub(crate) fn clipboard_changed(&mut self, mimes: Vec<String>) {
        clipboard::hold(mimes);
        self.system_changed(SystemValue::Clipboard);
    }

    /// Every view is built again at the next frame, as a change of `value`,
    /// which a view may have read, requires.
    pub(crate) fn rebuild_every_view(&mut self, value: SystemValue) {
        for instance in self.instances.values_mut() {
            instance.needs_view = true;
        }
        self.recorded_change(value, None);
    }

    /// Has every model and component give memory back as `level` asks, and
    /// every view built again, as one may have read what is gone. It is no
    /// command: nothing is recorded, sent or saved.
    pub(crate) fn trim(&mut self, level: TrimLevel) {
        for model in self.models.values().filter_map(|entry| entry.model.upgrade()) {
            model.trim(level);
        }
        let instances: Vec<InstanceId> = self.instances.keys().copied().collect();
        for instance in instances {
            reach(&mut self.roots, &self.instances, instance, |component| component.trim(level));
        }
        self.rebuild_every_view(SystemValue::Memory);
    }

    /// The machine's power is `power` now: views and subscriptions that
    /// may have read it hear of a change, and background tasks go on at
    /// the pace it gives.
    pub(crate) fn power_changed(&mut self, power: Power) {
        if power::hold(power) {
            self.tasks.pace_background(power.background());
            self.tell_of_system(SystemEvent::Power);
            self.system_changed(SystemValue::Power);
        }
    }

    /// The machine's network is `network` now: views and subscriptions that
    /// read it are built again, and streams wait while there is none.
    pub(crate) fn network_changed(&mut self, network: Network) {
        let Some(before) = network::hold(network) else { return };
        self.flows_online(network.connectivity() != Connectivity::Offline);
        if network.online() && !before.online() {
            self.flows_try_now();
        }
        self.tell_of_system(SystemEvent::Network);
        self.system_changed(SystemValue::Network);
    }

    /// How long until the app's copy expires, if one will.
    pub(crate) fn clipboard_expires_in(&mut self) -> Option<Duration> {
        if self.is_still() {
            return None;
        }
        self.clipboard.expires_in(self.steady())
    }

    /// How long until the person's local day ends, when a view that reads
    /// `system::today()` is built again.
    pub(crate) fn midnight_in(&mut self) -> Duration {
        let now = (self.clock)();
        self.midnight_after(now)
    }

    /// How long from `now` until the person's local day ends.
    fn midnight_after(&self, now: DateTime) -> Duration {
        if self.is_still() {
            return Duration::from_hours(24);
        }
        time::settings::until_midnight(now)
    }

    /// Puts `data` on the clipboard for a text control's copy or cut,
    /// which the person's input a moment before must have asked for.
    pub(crate) fn copy_for_control(&mut self, data: clipboard::ClipboardData) {
        let now = self.steady();
        self.clipboard.copy_text(data, now);
    }

    /// Asks the clipboard for its text for a text control's paste, which
    /// the person's input a moment before must have asked for; the answer
    /// is read from its pipe off this thread.
    pub(crate) fn paste_for_control(
        &mut self,
    ) -> Result<clipboard::Reading, clipboard::PasteError> {
        self.clipboard.ask_text(self.steady())
    }

    /// The monotonic clock, from which the time a widget's event carries is
    /// counted, and which a clock that is set does not move.
    pub(crate) fn steady(&self) -> Duration {
        Duration::from_nanos((self.steady)())
    }

    /// Has the app measure spans of time by `steady`, in nanoseconds.
    pub(crate) fn measure_by(&mut self, steady: fn() -> u64) {
        self.steady = steady;
    }

    /// Has what tasks and senders hand back wake the UI thread's loop
    /// through `waker`.
    pub(crate) fn wake_with(&self, waker: dukui_platform::Waker) {
        self.tasks.inbox().set_wake(Box::new(move || waker.wake()));
    }

    /// Makes `model` the app's one model of its type.
    /// [`Runtime::start_app_models`] starts it, once each has been made.
    pub(crate) fn add_app_model<M: Model>(&mut self, model: M) -> Shared<M> {
        let (shared, cell) = Shared::of_app_value(model);
        self.app_model_ids.insert(TypeId::of::<M>(), cell.id());
        self.list_model(&cell);
        self.app_models.push(cell);
        shared
    }

    /// Starts the app's models, in the order they were made.
    pub(crate) fn start_app_models(&mut self) {
        for index in 0..self.app_models.len() {
            let model = Rc::clone(&self.app_models[index]);
            self.start_model(&model);
        }
        // The models their constructors and their `start`s made.
        self.take_lives();
    }

    /// Has what `make` makes carry `marks`: the windows and models a
    /// client's command makes, and a window that comes back with some.
    pub(crate) fn made_with<T>(
        &mut self,
        marks: Vec<Mark>,
        make: impl FnOnce(&mut Runtime) -> T,
    ) -> T {
        let before = std::mem::replace(&mut self.making, marks);
        let made = make(self);
        self.making = before;
        made
    }

    /// Opens a window whose root is `component`, and starts it.
    pub(crate) fn open_root<C: Component>(&mut self, component: C) -> InstanceId {
        // The models the window's constructor made, which its start and
        // subscriptions may name.
        self.take_lives();
        let id = InstanceId::new();
        let root = Root {
            component: Box::new(component),
            hidden: false,
            viewed: false,
            traits: WindowTraits::PLAIN,
            here: Here::default(),
            peek: false,
        };
        self.roots.insert(id, root);
        self.note_window::<C>(id);
        let instance =
            Instance::new(None, id, 0, std::any::type_name::<C>(), TypeId::of::<C::Command>());
        // Those a window comes back with keep the numbers they had.
        let marks: Vec<Mark> = self.making.iter().map(|mark| mark.clone().numbered()).collect();
        if !marks.is_empty() {
            self.asking.marks_changed();
        }
        self.instances.insert(id, Instance { marks, ..instance });
        self.start_instance(id);
        id
    }

    /// Closes the window whose root is `root`: it and its parts end.
    pub(crate) fn close_root(&mut self, root: InstanceId) {
        // Its model steps join the history of the window used last; its
        // components' steps go with them.
        self.used.retain(|used| *used != root);
        let last = self.used.last().copied();
        drop(self.roots.remove(&root));
        // What it announced as it closed, such as that its work is done, is
        // said in a window that is still there.
        if let Some(there) = last.or_else(|| self.roots.keys().next().copied()) {
            let said = self.announcements.iter_mut().filter(|(window, _)| *window == root);
            said.for_each(|(window, _)| *window = there);
        }
        self.close_chooser(root);
        self.sign_in_closed(root);
        self.close_print(root);
        // Ending its components purges their inverses first, so a step
        // that changed a model and a component keeps the model's part.
        self.end_instance(root);
        self.take_lives();
        let cut_short = self.cut_short.iter_mut().map(|cut| &mut cut.step);
        for step in self.history.iter_mut().chain(&mut self.redo).chain(cut_short) {
            if step.window == Some(root)
                && step.inverses.iter().all(|(to, _)| matches!(to, Address::Model(_)))
            {
                let of_document = step.documents.first();
                let own = of_document.and_then(|(model, _)| context::document_window(*model));
                step.window = own.or(last);
            }
        }
    }

    /// The window whose root is `root` has these `traits`: when that changed
    /// and a view has read some of it, its views are built again.
    pub(crate) fn set_window_traits(&mut self, root: InstanceId, traits: WindowTraits) {
        let Some(found) = self.roots.get_mut(&root) else { return };
        if std::mem::replace(&mut found.traits, traits) == traits {
            return;
        }
        self.note_traits(root, traits);
        if !crate::system::window_class_read() {
            return;
        }
        for instance in self.instances.values_mut() {
            if instance.window == root {
                instance.needs_view = true;
            }
        }
        self.recorded_change(SystemValue::SizeClass, Some(root));
    }

    /// The window whose root is `root` keeps its views' arrangement in
    /// `here`, before its first view.
    pub(crate) fn set_window_tables(&mut self, root: InstanceId, here: Here) {
        if let Some(found) = self.roots.get_mut(&root) {
            found.here = here;
        }
    }

    /// The person used the window whose root is `root`, which a closed
    /// window's model steps join next.
    pub(crate) fn window_used(&mut self, root: InstanceId) {
        if self.used.last() == Some(&root) {
            return;
        }
        self.note_used(root);
        self.used.retain(|used| *used != root);
        self.used.push(root);
    }

    /// Hides or shows the window whose root is `root`. Shown again, its
    /// held changes run first in the next batch, then its views.
    pub(crate) fn set_hidden(&mut self, root: InstanceId, hidden: bool) {
        if let Some(window) = self.roots.get_mut(&root)
            && window.hidden != hidden
        {
            window.hidden = hidden;
            self.note_hidden(root, hidden);
        }
        if hidden {
            self.rest_frames(root);
        } else {
            for held in self.held.remove(&root).unwrap_or_default().into_iter().rev() {
                if let Some(item) = self.held_command(held) {
                    self.input.push_front(vec![item]);
                }
            }
        }
    }

    /// Sends `command` to `to` in a new chain begun by `origin`.
    pub(crate) fn send(
        &mut self,
        to: Address,
        command: Box<dyn AnyCommand>,
        origin: Origin,
    ) -> Arc<Chain> {
        let window = self.window_of(to);
        self.note_sent(&Sending {
            to,
            command: &*command,
            by: &origin,
            via: self.arriving,
            window,
            edit: None,
            opened: false,
        });
        self.queue_new_chain(to, command, origin, window)
    }

    /// The whole element tree of the window whose root is `root`, if one of
    /// its components was viewed since this was last asked: each part's
    /// view stands in its place, as the one child of the node that shows
    /// the part.
    pub(crate) fn take_window_view(&mut self, root: InstanceId) -> Option<Rc<Node>> {
        let found = self.roots.get_mut(&root)?;
        if !std::mem::take(&mut found.viewed) {
            return None;
        }
        let view = self.instances.get(&root)?.view.as_ref()?;
        Some(self.with_parts(view, root))
    }

    /// `node`, of the view of `holder`, with the views of the parts in it, and
    /// in the dialogs and the popovers it shows, put in their places.
    fn with_parts(&self, node: &Rc<Node>, holder: InstanceId) -> Rc<Node> {
        let same = |new: &[Rc<Node>], old: &mut dyn Iterator<Item = &Rc<Node>>| {
            new.iter().zip(old).all(|(new, old)| Rc::ptr_eq(new, old))
        };
        let surfaces: Vec<Rc<Node>> =
            node.surfaces().map(|content| self.with_parts(content, holder)).collect();
        let same_surfaces = same(&surfaces, &mut node.surfaces());
        let children: Vec<Rc<Node>> = match &node.kind {
            Kind::Part(part) => {
                let shown = self.instances.get(&part.id).and_then(|found| found.view.as_ref());
                let view = shown.map(|view| self.with_parts(view, part.id));
                let view = match node.children.first() {
                    Some(message) => {
                        let message = self.with_parts(message, holder);
                        view.map(|view| under_bar(view, message, holder))
                    }
                    None if node.modifiers.still => view.map(without_bar),
                    None => view,
                };
                view.into_iter().collect()
            }
            _ => node.children.iter().map(|child| self.with_parts(child, holder)).collect(),
        };
        let is_part = matches!(node.kind, Kind::Part(_));
        if !is_part && same_surfaces && same(&children, &mut node.children.iter()) {
            return Rc::clone(node);
        }
        let mut placed = Node { children, ..Node::clone(node) };
        if !same_surfaces {
            placed.set_surfaces(surfaces);
        }
        Rc::new(placed)
    }

    /// Sends `act`, held by the element at `path` of `view`, the window
    /// view of `root`, as a control of that window does: from the
    /// component whose view holds it, to where its route says, in a new
    /// chain begun by `origin`.
    pub(crate) fn send_act(
        &mut self,
        root: InstanceId,
        view: &Node,
        path: &[usize],
        act: &Act,
        origin: Origin,
    ) {
        self.send_act_by(root, view, path, act, origin, None);
    }

    /// [`Runtime::send_act`], from the control `edit_by` names as the
    /// person edits it, whose steps merge while the person keeps editing.
    pub(crate) fn send_act_by(
        &mut self,
        root: InstanceId,
        view: &Node,
        path: &[usize],
        act: &Act,
        origin: Origin,
        edit_by: Option<EditBy>,
    ) {
        let Some(to) = self.act_address(root, view, path, act) else { return };
        if origin == Origin::Person {
            self.window_used(root);
        }
        let command = act.command.clone_command();
        let via = self.arrives_from(view, path);
        self.note_sent(&Sending {
            to,
            command: &*command,
            by: &origin,
            via,
            window: Some(root),
            edit: edit_by.as_ref(),
            opened: false,
        });
        let chain = Arc::new(Chain::begun(origin, &*command));
        let queued = Queued { window: Some(root), edit_by, via, ..Queued::new(to, command, chain) };
        self.input.push_back(vec![queued]);
    }

    /// What `command_state` answers now for `act`, held by the element at
    /// `path` of `view`, the window view of `root`: asked of where
    /// [`Runtime::send_act`] would send it, unless a value it carries is out
    /// of range. A command nothing receives any more can run. An internal one
    /// is asked about too: an editor's edits and a game's keys are internal,
    /// as no client can send them, and the control that sends them may be
    /// locked as any other.
    pub(crate) fn act_state(
        &mut self,
        root: InstanceId,
        view: &Node,
        path: &[usize],
        act: &Act,
    ) -> CommandState {
        if !act.command.in_range() {
            return CommandState::unavailable(out_of_range());
        }
        self.act_address(root, view, path, act)
            .and_then(|to| self.state_at(to, &*act.command))
            .unwrap_or_else(CommandState::available)
    }

    /// Where `act`, held by the element at `path` of `view`, the window
    /// view of `root`, goes: from the component whose view holds it, by
    /// its route. None when nothing receives it.
    pub(crate) fn address_of(
        &self,
        root: InstanceId,
        view: &Node,
        path: &[usize],
        act: &Act,
    ) -> Option<Address> {
        self.act_address(root, view, path, act)
    }

    /// Where `act`, held by the element at `path` of `view`, the window
    /// view of `root`, goes: from the component whose view holds it, by
    /// its route.
    fn act_address(
        &self,
        root: InstanceId,
        view: &Node,
        path: &[usize],
        act: &Act,
    ) -> Option<Address> {
        let (holders, element) = Holders::along(root, view, path);
        element?;
        let owner = holders.component();
        let type_name = self.type_name(Address::Instance(owner));
        self.route(act, holders.routes(), type_name, owner)
    }

    /// What `to`'s `command_state` answers for `command` now, as a batch
    /// asks it before `run`; none when `to` has ended.
    pub(crate) fn state_at(
        &mut self,
        to: Address,
        command: &dyn AnyCommand,
    ) -> Option<CommandState> {
        context::start_reads();
        let state = match to {
            Address::Instance(instance) => {
                reach(&mut self.roots, &self.instances, instance, |component| {
                    component.command_state(command)
                })
            }
            Address::Model(model) => self.model(model).map(|model| model.command_state(command)),
        };
        // The batch that runs the command asks again, and its chain notes
        // what that asking reads.
        context::stop_reads();
        state
    }

    /// Calls `look` with the component `instance` as it stands, for a list
    /// its view holds to read its items and describe its rows without a
    /// view (section 13.1). The models `look` reads join those the last
    /// view read, so a change to them views the component again. None when
    /// the component has ended.
    pub(crate) fn with_component<R>(
        &mut self,
        instance: InstanceId,
        look: impl FnOnce(&dyn std::any::Any) -> R,
    ) -> Option<R> {
        let of = self.instances.get(&instance)?.type_name;
        context::start_view_reads();
        let named = NamedPanic { of, running: None };
        let looked = reach(&mut self.roots, &self.instances, instance, |component| {
            look(component.as_any_mut())
        });
        drop(named);
        let reads = context::stop_reads();
        if let Some(found) = self.instances.get_mut(&instance) {
            found.reads.add(&reads);
        }
        looked
    }

    /// Sends the command of the `index`th offer of `instance`'s view, as a
    /// control of that window does, in a new chain begun by `origin`.
    pub(crate) fn send_offer(&mut self, instance: InstanceId, index: usize, origin: Origin) {
        let Some(found) = self.instances.get(&instance) else { return };
        let Some(offer) = found.offers.get(index) else { return };
        let (to, command, window) = (offer.to, offer.command.clone_command(), found.window);
        self.note_sent(&Sending {
            to,
            command: &*command,
            by: &origin,
            via: self.arriving,
            window: Some(window),
            edit: None,
            opened: false,
        });
        self.queue_new_chain(to, command, origin, Some(window));
    }

    fn queue_new_chain(
        &mut self,
        to: Address,
        command: Box<dyn AnyCommand>,
        origin: Origin,
        window: Option<InstanceId>,
    ) -> Arc<Chain> {
        let chain = Arc::new(Chain::begun(origin, &*command));
        let via = self.arriving;
        let queued = Queued { window, via, ..Queued::new(to, command, Arc::clone(&chain)) };
        self.input.push_back(vec![queued]);
        chain
    }

    /// Goes on in `chain` with `command`, for `to`: the answer to what the
    /// chain asked for and did not get, which stays that chain's.
    pub(crate) fn send_in(&mut self, to: Address, command: Box<dyn AnyCommand>, chain: Arc<Chain>) {
        let window = self.window_of(to);
        self.input.push_back(vec![Queued { window, ..Queued::new(to, command, chain) }]);
    }

    /// Sends `to` the answer the person, or the system for them, gave to
    /// what `asked` asked for. It goes on in that chain, which keeps what it
    /// met, or begins a new chain of the person's when it was theirs. It
    /// runs even after the chain failed: the answer happened.
    pub(crate) fn send_answer(
        &mut self,
        to: Address,
        command: Box<dyn AnyCommand>,
        asked: Arc<Chain>,
    ) {
        let window = self.window_of(to);
        if asked.origin().is_person() {
            self.queue_new_chain(to, command, Origin::Person, window);
            return;
        }
        let queued = Queued { window, reports: true, ..Queued::new(to, command, asked) };
        self.input.push_back(vec![queued]);
    }

    /// The elements `cx.focus` named in the window whose root is `root`,
    /// the last last: each by the component whose view names it.
    pub(crate) fn take_focus_asks(&mut self, root: InstanceId) -> Vec<(InstanceId, ElementKey)> {
        let (asked, kept) =
            std::mem::take(&mut self.focus_asks).into_iter().partition(|ask| ask.window == root);
        self.focus_asks = kept;
        asked.into_iter().map(|ask| (ask.instance, ask.name)).collect()
    }

    /// The same, which stay asked for, without those whose component was
    /// viewed again since: what they named may have gone with a command
    /// that came before the frame.
    #[cfg(feature = "testing")]
    pub(crate) fn focus_asks(&self, root: InstanceId) -> Vec<(InstanceId, ElementKey)> {
        let stands = |ask: &&FocusAsk| {
            let view = self.instances.get(&ask.instance).and_then(|found| found.view.as_ref());
            ask.window == root && ask.view.as_ref().map(Rc::as_ptr) == view.map(Rc::as_ptr)
        };
        let asks = self.focus_asks.iter().filter(stands);
        asks.map(|ask| (ask.instance, ask.name.clone())).collect()
    }

    /// Notes that nothing shown has the `name` that `cx.focus` of the
    /// component `instance` gave.
    #[cfg(feature = "testing")]
    pub(crate) fn note_lost_focus(&mut self, instance: InstanceId, name: &ElementKey) {
        let of = self.type_name(Address::Instance(instance));
        self.lost_focus.push(format!("cx.focus({name:?}) in {of}"));
    }

    /// What was noted so since this was last asked.
    #[cfg(feature = "testing")]
    pub(crate) fn take_lost_focus(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lost_focus)
    }

    /// What the models and the windows' components asked of the app's
    /// windows since this was last asked, in order, each with the root of
    /// the window it came from; a model's came from none.
    pub(crate) fn take_window_calls(&mut self) -> Vec<(Option<InstanceId>, WindowCall)> {
        std::mem::take(&mut self.window_calls)
    }

    /// The root of the window the person used last, if one is open.
    pub(crate) fn used_last(&self) -> Option<InstanceId> {
        self.used.last().copied()
    }

    /// The windows' roots in the order the person used them, the last at
    /// the end; one never used is not among them.
    pub(crate) fn used(&self) -> &[InstanceId] {
        &self.used
    }

    /// What the global shortcut of the command `id` sends as the person
    /// presses it, and to whom: of the models and components that
    /// proposed it, a model first, then the component in the window the
    /// person used last.
    pub(crate) fn shortcut_pressed(&mut self, id: &str) -> Option<(Address, Box<dyn AnyCommand>)> {
        let (instances, models, used) = (&self.instances, &self.models, &self.used);
        self.shortcuts.pressed(id, |to| match to {
            Address::Model(model) => models.contains_key(&model).then_some(usize::MAX),
            Address::Instance(instance) => {
                let window = instances.get(&instance)?.window;
                Some(used.iter().position(|used| *used == window).map_or(0, |at| at + 1))
            }
        })
    }

    /// Whether the next batch has a window's view to build, or a component
    /// asked something of the app's windows.
    pub(crate) fn windows_wait(&self) -> bool {
        !self.window_calls.is_empty()
            || self.instances.values().any(|found| found.needs_view && self.builds(found.window))
    }

    /// Has the next batch build the views of the hidden window whose root
    /// is `root` that changed, for what they say of the window; its held
    /// changes still wait for it to show.
    pub(crate) fn peek(&mut self, root: InstanceId) {
        if let Some(found) = self.roots.get_mut(&root) {
            found.peek = found.hidden;
        }
    }

    /// Has the next batch build the views of every hidden window that
    /// changed, as [`Runtime::peek`] does those of one.
    pub(crate) fn peek_all(&mut self) {
        for root in self.roots.values_mut() {
            root.peek = root.hidden;
        }
    }

    /// Whether a component of the window whose root is `root` changed
    /// whose view says something of the window that its taskbar button
    /// shows, which is read while the window is hidden (section 7.3).
    pub(crate) fn peek_wanted(&self, root: InstanceId) -> bool {
        self.instances
            .values()
            .any(|found| found.window == root && found.needs_view && found.watches_window)
    }

    /// The `cx.pick_emoji` calls made for the window whose root is `root`,
    /// in order.
    pub(crate) fn take_emoji_asks(&mut self, root: InstanceId) -> Vec<Pick> {
        let (asked, kept) = std::mem::take(&mut self.emoji_asks)
            .into_iter()
            .partition(|(window, _)| *window == root);
        self.emoji_asks = kept;
        asked.into_iter().map(|(_, pick)| pick).collect()
    }

    /// What the person picked lately in the emoji picker, and their skin
    /// tone.
    pub(crate) fn remembered_emoji(&self) -> &Remembered {
        &self.emoji
    }

    /// Reads what the app's last run remembered of the emoji picker.
    pub(crate) fn load_emoji(&mut self) {
        self.emoji.load(&mut self.store);
    }

    /// Changes what the emoji picker remembers as `change` says, and keeps
    /// it.
    pub(crate) fn remember_emoji(&mut self, change: impl FnOnce(&mut Remembered)) {
        change(&mut self.emoji);
        self.emoji.save(&mut self.store);
    }

    /// The lists that `cx.reveal` and `cx.scroll_to_row` named in the window
    /// whose root is `root`, each with the key of the row to scroll to and
    /// whether it goes to the top, the last ask last: each by the component
    /// whose view names it.
    pub(crate) fn take_reveal_asks(
        &mut self,
        root: InstanceId,
    ) -> Vec<(InstanceId, ElementKey, (ElementKey, bool))> {
        let (asked, kept) = std::mem::take(&mut self.reveal_asks)
            .into_iter()
            .partition(|(window, ..)| *window == root);
        self.reveal_asks = kept;
        asked.into_iter().map(|(_, instance, list, row)| (instance, list, row)).collect()
    }

    /// The lists `cx.edit_row` named in the window whose root is `root`,
    /// each with the key of the row to rename, the last ask last: each by
    /// the component whose view names it.
    pub(crate) fn take_edit_asks(
        &mut self,
        root: InstanceId,
    ) -> Vec<(InstanceId, ElementKey, ElementKey)> {
        let (asked, kept) = std::mem::take(&mut self.edit_asks)
            .into_iter()
            .partition(|(window, ..)| *window == root);
        self.edit_asks = kept;
        asked.into_iter().map(|(_, instance, list, key)| (instance, list, key)).collect()
    }

    /// The name of the type of the component `instance`, for the log.
    pub(crate) fn component_type(&self, instance: InstanceId) -> &'static str {
        self.type_name(Address::Instance(instance))
    }

    /// Whether a `cx.focus`, a `cx.reveal`, a `cx.scroll_to`, a
    /// `cx.show_menu` or a `cx.picture_of` waits for the next layout of the
    /// window whose root is `root`.
    pub(crate) fn names_asked(&self, root: InstanceId) -> bool {
        self.focus_asks.iter().any(|ask| ask.window == root)
            || self.reveal_asks.iter().any(|(window, ..)| *window == root)
            || self.scroll_asks.iter().any(|(window, ..)| *window == root)
            || self.menu_asks.iter().any(|(window, ..)| *window == root)
            || self.picture_asks.iter().any(|(window, ..)| *window == root)
    }

    /// The elements whose menus `cx.show_menu` and `cx.show_drop_menu` asked
    /// for in the window whose root is `root`: each by the component whose
    /// view names it, with the point of the window to open it at, if the ask
    /// has one.
    pub(crate) fn take_menu_asks(
        &mut self,
        root: InstanceId,
    ) -> Vec<(InstanceId, ElementKey, Option<Point>)> {
        let (asked, kept) = std::mem::take(&mut self.menu_asks)
            .into_iter()
            .partition(|(window, ..)| *window == root);
        self.menu_asks = kept;
        asked.into_iter().map(|(_, instance, name, at)| (instance, name, at)).collect()
    }

    /// The elements `cx.picture_of` named in the window whose root is `root`:
    /// each by the component whose view names it, with where what it draws
    /// goes.
    pub(crate) fn take_picture_asks(
        &mut self,
        root: InstanceId,
    ) -> Vec<(InstanceId, ElementKey, Take)> {
        let (asked, kept) = std::mem::take(&mut self.picture_asks)
            .into_iter()
            .partition(|(window, ..)| *window == root);
        self.picture_asks = kept;
        asked.into_iter().map(|(_, instance, name, take)| (instance, name, take)).collect()
    }

    /// The scrolls and lists `cx.scroll_to` named in the window whose root
    /// is `root`, each with the edge to scroll to, and with none what is to
    /// be scrolled into sight, the last ask last: each by the component
    /// whose view names it.
    pub(crate) fn take_scroll_asks(
        &mut self,
        root: InstanceId,
    ) -> Vec<(InstanceId, ElementKey, Option<Edge>)> {
        let (asked, kept) = std::mem::take(&mut self.scroll_asks)
            .into_iter()
            .partition(|(window, ..)| *window == root);
        self.scroll_asks = kept;
        asked.into_iter().map(|(_, instance, name, edge)| (instance, name, edge)).collect()
    }

    /// The addresses to open outside the app that the window whose root is
    /// `root` answers for, or with none those no window does, in the order
    /// asked, each with who began the chain that opens it.
    pub(crate) fn take_links(&mut self, root: impl Into<Option<InstanceId>>) -> Vec<(Url, Origin)> {
        let root = root.into();
        let (asked, kept) =
            std::mem::take(&mut self.links).into_iter().partition(|(window, _)| *window == root);
        self.links = kept;
        asked.into_iter().map(|(_, link)| link).collect()
    }

    /// The files to show in their folders that the window whose root is
    /// `root` answers for, in the order asked.
    pub(crate) fn take_folder_asks(&mut self, root: InstanceId) -> Vec<FileRef> {
        let asks = self.folder_asks.extract_if(.., |(window, _)| *window == root);
        asks.map(|(_, file)| file).collect()
    }

    /// Keeps what a `run` in `chain` asked of the window server.
    fn take_shell_asks(&mut self, chain: &Chain, asks: Vec<ShellRequest>) {
        let by_person = chain.origin().is_person();
        self.shell_asks.extend(asks.into_iter().map(|request| (request, by_person)));
    }

    /// What the desktop asks of the window server, in the order asked, and
    /// whether each is for the person.
    pub(crate) fn shell_asked(&mut self) -> Vec<(ShellRequest, bool)> {
        std::mem::take(&mut self.shell_asks)
    }

    /// Keeps what a `run` in `chain` asked about the windows of other
    /// programs. The person alone has one shown.
    fn take_window_asks(&mut self, chain: &Chain, asks: Vec<WindowAsk>) {
        let by_person = chain.origin().is_person();
        self.window_asks.extend(asks.into_iter().filter(|ask| {
            let refused = !by_person && matches!(ask, WindowAsk::Show(_));
            if refused {
                log::info(format_args!(
                    "{} shows no window of another program: the person did not ask for it",
                    chain.first()
                ));
            }
            !refused
        }));
    }

    /// What the app asks about the windows of other programs, in order.
    pub(crate) fn windows_asked(&mut self) -> Vec<WindowAsk> {
        std::mem::take(&mut self.window_asks)
    }

    /// Shows `text` at the foot of the window whose root is `root`, as
    /// `cx.show_note` does.
    pub(crate) fn show_note(&mut self, root: InstanceId, text: Text) {
        self.bars.push((root, BarAsk { text, undo: false, step: None, command: None, time: BASE }));
    }

    /// Opens `url` outside the app, as `to` asked in `chain`, unless the
    /// chain may not send anything there: then the chain fails, and the
    /// reason is answered. The person sees a client's address first, and
    /// those its marks led to, on a card that the actions service shows, as
    /// they see a page's that they did not follow themselves.
    fn open_link(
        &mut self,
        to: Address,
        chain: &Arc<Chain>,
        work: WorkOf,
        OutsideLink { url, followed }: OutsideLink,
    ) -> asking::Opening {
        chain.note_use(work, uses::LINK_OPEN);
        let (chain, allowed) = (Arc::clone(chain), Vec::new());
        self.open_or_ask(asking::Link { to, chain, work, url, followed, allowed })
    }

    /// Opens an address that may go.
    fn opens(&mut self, link: asking::Link) {
        let asking::Link { to, chain, url, .. } = link;
        let origin = chain.origin().clone();
        #[cfg(feature = "testing")]
        self.opened_links.push(OpenedLink { url: url.clone(), origin: origin.clone() });
        self.links.push((self.window_of(to).or(self.used.last().copied()), (url, origin)));
    }

    /// Opens `url` outside the app, as the person asked who followed a link
    /// that a control shows.
    pub(crate) fn open_for_control(&mut self, url: Url) {
        #[cfg(feature = "testing")]
        self.opened_links.push(OpenedLink { url: url.clone(), origin: Origin::Person });
        self.links.push((self.last_used(), (url, Origin::Person)));
    }

    /// The root of the window that the person used last.
    pub(crate) fn last_used(&self) -> Option<InstanceId> {
        self.used.last().copied()
    }

    /// The sounds and haptics asked for since the last call, in order.
    pub(crate) fn take_feedback(&mut self) -> Vec<Feedback> {
        std::mem::take(&mut self.feedback)
    }

    /// Whether the batch just run changed the history of the window whose
    /// root is `root` (a step recorded, merged, undone or redone), which
    /// takes down the bar of an earlier step. Reads once per window.
    pub(crate) fn recorded_step(&mut self, root: InstanceId) -> bool {
        let before = self.recorded.len();
        self.recorded.retain(|(window, _)| *window != Some(root));
        self.recorded.len() != before
    }

    /// The step an Undo of the window whose root is `root` runs now.
    pub(crate) fn next_undo(&self, root: InstanceId) -> Option<StepId> {
        let at = self
            .history
            .iter()
            .rposition(|step| !step.inverses.is_empty() && self.is_in(step, Some(root)))?;
        Some(self.history[at].id)
    }

    /// The step the batch being run recorded or merged into in the window
    /// whose root is `window`.
    fn recorded_in(&self, window: InstanceId) -> Option<StepId> {
        self.recorded.iter().rev().find(|(of, _)| *of == Some(window)).and_then(|(_, step)| *step)
    }

    /// The bar the window whose root is `root` was last asked to show.
    pub(crate) fn take_bar(&mut self, root: InstanceId) -> Option<BarAsk> {
        let (asked, kept) = std::mem::take(&mut self.bars)
            .into_iter()
            .partition::<Vec<_>, _>(|(window, _)| *window == root);
        self.bars = kept;
        asked.into_iter().last().map(|(_, ask)| ask)
    }

    /// What `cx.announce` was given for the window whose root is `root`, in
    /// order. One that is about to close would say it to no one: it is left
    /// for [`Runtime::close_root`].
    pub(crate) fn take_announcements(&mut self, root: InstanceId) -> Vec<Text> {
        let closes = |(of, call): &(Option<InstanceId>, WindowCall)| {
            *of == Some(root) && matches!(call, WindowCall::Close(None))
        };
        if self.window_calls.iter().any(closes) {
            return Vec::new();
        }
        let (asked, kept) = std::mem::take(&mut self.announcements)
            .into_iter()
            .partition(|(window, _)| *window == root);
        self.announcements = kept;
        asked.into_iter().map(|(_, text)| text).collect()
    }

    /// The commands a key reaches without an offer from the element at
    /// `path` of `view`, the window view of `root`, the nearest first:
    /// each component whose view holds the element, from the deepest out,
    /// then the models `.model(&handle)` names around it, the nearest
    /// first, then the app's own models.
    pub(crate) fn keyed_along(
        &mut self,
        root: InstanceId,
        view: &Node,
        path: &[usize],
    ) -> Vec<(Address, ErasedKeyed)> {
        let mut found = Vec::new();
        for owner in self.answering_along(root, view, path) {
            let keyed = match owner {
                Address::Instance(instance) => {
                    reach(&mut self.roots, &self.instances, instance, |component| component.keyed())
                }
                Address::Model(model) => self.model(model).map(|model| model.keyed()),
            };
            found.extend(keyed.into_iter().flatten().map(|keyed| (owner, keyed)));
        }
        found
    }

    /// The components along `path`, the nearest first, then the models
    /// `.model(&handle)` names around it, then the app's own models.
    pub(crate) fn answering_along(
        &mut self,
        root: InstanceId,
        view: &Node,
        path: &[usize],
    ) -> Vec<Address> {
        let (holders, _) = Holders::along(root, view, path);
        let mut models = Vec::new();
        let mut found = Vec::new();
        for (owner, routes) in holders.outward() {
            models.extend(routes.iter().rev().map(|route| route.id));
            found.push(Address::Instance(owner));
        }
        let app = self.app_models.iter().map(|model| model.id());
        for id in models.into_iter().chain(app.collect::<Vec<_>>()) {
            let model = Address::Model(id);
            if !found.contains(&model) {
                found.push(model);
            }
        }
        found
    }

    /// Undoes the last step of the window whose root is `root`, or of any
    /// window when none: its inverses run in the reverse of the order
    /// recorded, as one step of the person's, and what they record is the
    /// redo step.
    pub(crate) fn undo(&mut self, root: Option<InstanceId>) -> Undone {
        self.note_undo(root, false);
        self.replay(root, false)
    }

    /// Redoes the step undone last in the window whose root is `root`.
    pub(crate) fn redo(&mut self, root: Option<InstanceId>) -> Undone {
        self.note_undo(root, true);
        self.replay(root, true)
    }

    /// What names each of the window's steps, the next to undo (or redo,
    /// when `redo`) first.
    pub(crate) fn steps(&self, root: Option<InstanceId>, redo: bool) -> Vec<StepName<'_>> {
        let stack = if redo { &self.redo } else { &self.history };
        stack
            .iter()
            .rev()
            .filter(move |step| !step.inverses.is_empty() && self.is_in(step, root))
            .filter_map(|step| {
                let (lead, edit) = (step.lead.as_deref()?, step.edit.map(|edit| edit.kind));
                Some(StepName { lead, edit, by: step.by.as_deref() })
            })
            .collect()
    }

    /// What the window's next step to undo (or redo) is: the edit of the text
    /// control with this number, or something else. None where there is no
    /// step.
    pub(crate) fn next_edited(&self, root: InstanceId, redo: bool) -> Option<Option<u64>> {
        let (_, step) = self.next_in(Some(root), redo)?;
        Some(step.edit.map(|edit| edit.control))
    }

    /// Whether the window's next undo (or redo) can run now: unavailable
    /// with the reason when its first inverse to run cannot yet, or when
    /// there is nothing to undo. One refused as gone leaves it available,
    /// since pressing it drops that step (section 9.10). What the other
    /// inverses answer now says nothing: they run after the first, which
    /// may bring back what they name.
    pub(crate) fn undo_state(&mut self, root: Option<InstanceId>, redo: bool) -> CommandState {
        let Some((_, inverses)) = self.next_step(root, redo) else {
            return CommandState::unavailable(crate::text::nothing_to_undo(redo));
        };
        inverses
            .last()
            .and_then(|(to, command)| self.state_at(*to, &**command))
            .filter(|state| !state.is_available() && !state.is_gone())
            .unwrap_or_else(CommandState::available)
    }

    /// Where the window's next step to undo (or redo) is, with copies of
    /// its inverses.
    fn next_step(&self, root: Option<InstanceId>, redo: bool) -> Option<(usize, Inverses)> {
        let (at, step) = self.next_in(root, redo)?;
        let inverses =
            step.inverses.iter().map(|(to, command)| (*to, command.clone_command())).collect();
        Some((at, inverses))
    }

    /// The window's next step to undo (or redo), and where it is. A step that
    /// holds nothing yet, waiting on its tasks, is passed over, so a slow job
    /// never holds up the history.
    fn next_in(&self, root: Option<InstanceId>, redo: bool) -> Option<(usize, &UndoStep)> {
        let stack = if redo { &self.redo } else { &self.history };
        let at =
            stack.iter().rposition(|step| !step.inverses.is_empty() && self.is_in(step, root))?;
        Some((at, &stack[at]))
    }

    /// Whether `step` is in the history of the window whose root is `root`:
    /// a document has one history, which every window that holds it shows.
    fn is_in(&self, step: &UndoStep, root: Option<InstanceId>) -> bool {
        let holds = |document: ModelId, root| {
            let reads =
                |found: &Instance| found.window == root && found.reads.models.contains(&document);
            context::document_window(document) == Some(root) || self.instances.values().any(reads)
        };
        step.in_window(root)
            || root.is_some_and(|root| {
                step.documents.iter().any(|(document, _)| holds(*document, root))
            })
    }

    fn replay(&mut self, root: Option<InstanceId>, redo: bool) -> Undone {
        let Some((at, inverses)) = self.next_step(root, redo) else { return Undone::Nothing };
        // The first to run is the last recorded. The others are asked as
        // they run, for they may name what it brings back.
        let state = inverses
            .last()
            .and_then(|(to, command)| self.state_at(*to, &**command))
            .filter(|state| !state.is_available());
        if let Some(state) = state {
            if !state.is_gone() {
                return Undone::Refused(state);
            }
            let Some(step) = self.take_step(at, redo) else { return Undone::Nothing };
            let reason = state.reason().cloned().unwrap_or_else(crate::text::no_answer);
            let edit = step.edit.map(|edit| edit.kind);
            return Undone::Gone { lead: step.lead, edit, reason };
        }
        let Some(step) = self.take_step(at, redo) else { return Undone::Nothing };
        // The history changed under any run of edits: the next edit is a
        // step of its own.
        self.end_runs();
        let chain = Arc::new(Chain::new(
            Origin::Person,
            if redo { "redo" } else { "undo" },
            &Attributes::new().internal(),
        ));
        let mut group: Vec<Queued> = step
            .inverses
            .into_iter()
            .rev()
            .map(|(to, command)| Queued {
                window: step.window,
                undo: true,
                inverse: true,
                via: if redo { Via::Redo } else { Via::Undo },
                ..Queued::new(to, command, Arc::clone(&chain))
            })
            .collect();
        if let Some(first) = group.first_mut() {
            let (lead, edit, by) = (step.lead, step.edit, step.by);
            // What is left of it takes back less than all of it.
            let documents = step.documents.into_iter().map(|(model, _)| (model, None)).collect();
            first.replay = Some(Replay { redo, lead, edit, by, ages: step.ages, documents });
        }
        self.input.push_back(group);
        Undone::Ran
    }

    /// Takes the step at `at` out of the history, or out of the redo steps.
    /// What its open tasks record later is a step again.
    fn take_step(&mut self, at: usize, redo: bool) -> Option<UndoStep> {
        let step = if redo { self.redo.remove(at) } else { self.history.remove(at) }?;
        if step.open > 0 {
            self.cut_short.push(CutShort { step: step.emptied(), redo });
        }
        Some(step)
    }

    /// How the undo or the redo that just ran fell short, if it did: a
    /// step whose inverse could no longer run, or one that stays, in part,
    /// for an inverse that could not run now. Reads once.
    pub(crate) fn take_fell_short(&mut self) -> Option<Undone> {
        self.fell_short.take()
    }

    /// The focus moved in a window, which ends a run of edits (section
    /// 9.10): the next edit is a step of its own.
    pub(crate) fn end_run(&mut self) {
        self.note_run_end();
        self.end_runs();
    }

    fn end_runs(&mut self) {
        for step in &mut self.history {
            step.run = None;
        }
    }

    /// Runs one batch. Returns whether it ran a command: one sent, or a
    /// task's result; or whether a window's marks changed without one, which
    /// is as much a reason to save it.
    pub(crate) fn run_batch(&mut self) -> bool {
        self.run_batch_with(|_, _| false)
    }

    /// Runs one batch, with `calls`, which runs clients' calls, after what
    /// the person did and before the views: it is told whether anything ran
    /// in the batch before it, and says whether it ran any. Returns as
    /// [`Runtime::run_batch`] does.
    pub(crate) fn run_batch_with(
        &mut self,
        calls: impl FnOnce(&mut Runtime, bool) -> bool,
    ) -> bool {
        let _marked = crate::marks::turn();
        self.arriving = Via::App;
        if let Some(record) = &mut self.recorder {
            record.batch_began();
        }
        self.now = (self.clock)();
        self.began = self.steady();
        if let Some(past) = self.past.get_mut() {
            past.batch_began(self.now, &self.rng);
        }
        self.begin_batch();
        self.clipboard.expire(self.began);
        self.show_due_notifications();
        self.recorded.clear();
        self.take_answers();
        let mut arrived = Outcome::default();
        self.tasks.arrived(&mut arrived);
        self.deliver(arrived);
        self.queue_subscriptions();
        let mut ran = !self.input.is_empty();
        self.run_input();
        ran |= calls(self, ran);
        // What they sent beside their groups, such as the answer of a
        // dialog that does not open for a client.
        self.run_input();
        self.build_views();
        for _ in 0..subscriptions::TICK_ROUNDS {
            if !self.queue_first_ticks() {
                break;
            }
            self.run_input();
            self.build_views();
        }
        self.check_parts_shown_once();
        self.record_batch_ended();
        if let Some(past) = self.past.get_mut() {
            past.batch_ended();
        }
        self.end_batch();
        self.take_unsaved_marks() || ran
    }

    /// Steps 0 of a batch at `self.now`: what the time itself changed.
    fn begin_batch(&mut self) {
        self.batch_age = age_now();
        let began = time::settings::begin_batch(self.now);
        self.take_time(began);
    }

    /// Step 3 of a batch, and the subscriptions its commands outdated.
    fn build_views(&mut self) {
        self.views();
        self.reread_outdated();
        if let Some(past) = self.past.get_mut() {
            past.views_built();
        }
    }

    /// What follows a batch's views but for the frame, step 5, which is the
    /// window host's.
    fn end_batch(&mut self) {
        self.apply_ui();
        for item in std::mem::take(&mut self.later) {
            self.input.push_back(vec![item]);
        }
        let mut started = Outcome::default();
        self.tasks.start_spawned(self.now, &mut started);
        self.deliver(started);
        self.give_up_held();
        self.let_go_of_ended();
    }

    /// Runs what waits in the input, each group an undo step of its own.
    fn run_input(&mut self) {
        if self.is_still() {
            self.let_app_be();
        }
        while !self.play_is_over()
            && let Some(group) = self.input.pop_front()
        {
            self.run_group(group);
        }
    }

    /// Runs one group, a command and what follows in its step, and records
    /// the step.
    fn run_group(&mut self, group: Vec<Queued>) {
        let mut queue: VecDeque<Queued> = group.into();
        let Some(first) = queue.front_mut() else { return };
        if first.releases == 0
            && let Some(task) = first.task
            && !self.tasks.is_coming(task)
        {
            // The cancel let go of the step the result would have joined.
            dropped(first);
            return;
        }
        // How many times the group holds the step it joins open: one that
        // was held for each command that waited, and a task's result for its
        // task.
        let releases = match (first.releases, first.task) {
            (0, Some(_)) => 1,
            (releases, _) => releases,
        };
        let window = first.history.take().or(first.window);
        let (undo, edit_by) = (first.undo, first.edit_by.take());
        let replay = first.replay.take();
        if replay.is_some() {
            self.shortfall = Shortfall::default();
        }
        // A task's result leads a group of its own, which records into the
        // step of the command that spawned the task, and so does what was
        // held, into the step it was part of.
        let joins = first.joins;
        // What `record` compares the step with; an undo or what goes on in a
        // step that was held open for it records no step of its own.
        let lead = (!undo && (joins.is_none() || releases == 0))
            .then(|| (first.to, context::name_of(&*first.command)));
        // A held change runs in the middle of the group of the command that
        // reaches its window, whose step goes on after it.
        let around = std::mem::replace(&mut self.step, joins.unwrap_or_else(StepId::new));
        let opening = std::mem::take(&mut self.opening);
        let documents = std::mem::take(&mut self.step_documents);
        let mut step = Vec::new();
        while !self.play_is_over()
            && let Some(mut item) = queue.pop_front()
        {
            // Each lands by itself: what was held together may be of several
            // tasks, one of which may be canceled by the command before.
            match item.task {
                Some(task) if !self.tasks.landed(task, &mut item.landing) => dropped(&item),
                _ => self.process(item, &mut queue, &mut step),
            }
        }
        match (joins, replay, lead) {
            (Some(joins), _, lead) => {
                self.join_step(joins, window, step, lead);
                (0..releases).for_each(|_| self.release_step(joins));
            }
            (None, Some(replay), _) => self.replayed(window, step, replay),
            (None, None, Some(lead)) => self.record(window, step, lead, edit_by),
            (None, None, None) => {}
        }
        self.step = around;
        self.opening = opening;
        self.step_documents = documents;
    }

    /// Queues what tasks handed back, each command a group of its own, and
    /// lets go of the undo steps tasks no longer hold.
    fn deliver(&mut self, mut outcome: Outcome) {
        self.called.tasks(&mut outcome);
        for came in std::mem::take(&mut outcome.came) {
            let delivery = came.delivery.and_then(|at| outcome.deliveries.get(at));
            self.note_task(came, delivery.map(|delivery| &*delivery.command));
        }
        for delivery in outcome.deliveries {
            let tasks::Delivery { owner, command, chain, priority, joins, task } = delivery;
            let window = self.window_of(owner);
            let chain = match chain {
                tasks::Whose::Chain(chain) => chain,
                tasks::Whose::Sent(sent) => {
                    self.note_heard(owner, &*command, Via::Task, false);
                    self.chain_of_sent(sent, &*command)
                }
            };
            self.input.push_back(vec![Queued {
                window,
                reports: true,
                priority,
                joins,
                task,
                via: Via::Task,
                ..Queued::new(owner, command, chain)
            }]);
        }
        for (task, told) in outcome.flowed {
            self.flowed(task, told);
        }
        for step in outcome.released {
            self.release_step(step);
        }
        if outcome.touched {
            self.store.look();
        }
        if !outcome.stored.is_empty() {
            for (file, written) in outcome.stored {
                if let Some(news) = self.store.wrote(file, written) {
                    self.stored_elsewhere(file, news);
                }
            }
            self.show_stored_statuses();
        }
        for chosen in outcome.chosen {
            self.chosen_there(chosen);
        }
        for signed_in in outcome.signed_in {
            self.signed_in(signed_in);
        }
        for owner in outcome.refreshed {
            if let Address::Instance(instance) = owner {
                self.ran(instance);
            }
        }
        for ask in outcome.asks {
            self.use_asked(ask);
        }
    }

    /// A task spawned in `step` holds it open until its result runs: a
    /// step in the history, or the step of the group running now, which
    /// is recorded when the group ends.
    fn hold_step(&mut self, step: StepId) {
        if let Some(found) = self.step_mut(step) {
            found.open += 1;
        } else if step == self.step {
            self.opening += 1;
        }
    }

    /// A task no longer holds `step`: a step left holding nothing is
    /// dropped.
    fn release_step(&mut self, step: StepId) {
        let Some(found) = self.step_mut(step) else {
            if step == self.step {
                self.opening = self.opening.saturating_sub(1);
            }
            return;
        };
        found.open = found.open.saturating_sub(1);
        if found.open == 0 && found.inverses.is_empty() {
            self.history.retain(|kept| kept.id != step);
            self.redo.retain(|kept| kept.id != step);
            self.cut_short.retain(|cut| cut.step.id != step);
        }
    }

    /// The step `id` in the undo or the redo history, for a task an undo or
    /// a redo spawned records into the other way's step, or one cut short.
    fn step_mut(&mut self, id: StepId) -> Option<&mut UndoStep> {
        let cut_short = self.cut_short.iter_mut().map(|cut| &mut cut.step);
        self.history
            .iter_mut()
            .chain(self.redo.iter_mut())
            .chain(cut_short)
            .find(|found| found.id == id)
    }

    /// Ends every task but `.latest` ones, which then run past the pools'
    /// caps: the app quits once none is left (section 7.6).
    pub(crate) fn quit(&mut self) {
        self.end_asking();
        let mut outcome = Outcome::default();
        self.tasks.quit(&mut outcome);
        self.deliver(outcome);
        self.store.quit();
    }

    /// Whether commands wait for the next batch: `run_apart`'s, what tasks
    /// and senders handed back, and those the person said yes to.
    pub(crate) fn has_input(&self) -> bool {
        !self.input.is_empty() || !self.later.is_empty() || self.has_answers()
    }

    /// Tasks not yet ended, and stored files being written.
    pub(crate) fn tasks_left(&self) -> usize {
        self.tasks.len() + self.store.left()
    }

    /// Whether what tasks and senders handed back waits for a batch to
    /// take it. A stream rests while it waits for the answer to what it
    /// asked, and it asks before it rests: so an app has come to rest where
    /// [`Runtime::tasks_left`] is none, and then this is false.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn has_arrivals(&self) -> bool {
        self.tasks.inbox().has_events()
    }

    /// Whether a subscription's stream has something to give that did not
    /// come yet.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn has_waking_streams(&self) -> bool {
        self.tasks.has_waking_streams()
    }

    /// Whether a timer that just started waits for a batch to send its
    /// first tick.
    #[cfg(feature = "testing")]
    pub(crate) fn has_first_ticks(&self) -> bool {
        self.timers.has_new()
    }

    /// Runs batches until nothing is left to run and every task has ended.
    ///
    /// # Panics
    ///
    /// If a task is still running after ten seconds.
    #[cfg(test)]
    pub(crate) fn settle(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            self.run_until_idle();
            if self.tasks.len() == 0 && !self.has_arrivals() {
                return;
            }
            let now = std::time::Instant::now();
            assert!(now < deadline, "a task is still running after 10 s");
            // A stream that comes to rest hands nothing back, so it is
            // looked for.
            let look = now + std::time::Duration::from_millis(10);
            self.tasks.inbox().wait_until(look.min(deadline));
        }
    }

    /// Waits until a task hands something back, or until `deadline`; returns
    /// whether one did.
    pub(crate) fn wait_for_tasks(&self, deadline: std::time::Instant) -> bool {
        self.tasks.inbox().wait_until(deadline)
    }

    /// Runs batches until nothing is left to run.
    #[cfg(test)]
    pub(crate) fn run_until_idle(&mut self) {
        self.run_batch();
        while !self.input.is_empty() {
            self.run_batch();
        }
    }

    /// Records the step `step` of the group that `lead` began, sent by the
    /// control `edit_by` names as the person edited it: merged into the
    /// last step while that one's run of edits goes on (section 9.10).
    fn record(
        &mut self,
        window: Option<InstanceId>,
        mut step: Vec<(Address, Box<dyn AnyCommand>)>,
        lead: (Address, Box<dyn AnyCommand>),
        edit_by: Option<EditBy>,
    ) {
        // A step whose inverse is the command that recorded it changes
        // nothing, as when a client sets a value to what it was. Tasks
        // still open keep it, empty, for their results, in its place in the
        // history, and it changes nothing there until one records:
        // `release_step` drops it if none does.
        let opening = std::mem::take(&mut self.opening);
        let documents = std::mem::take(&mut self.step_documents);
        let changes_nothing =
            matches!(step.as_slice(), [(to, inverse)] if *to == lead.0 && inverse.same(&*lead.1));
        if step.is_empty() && opening == 0 {
            // A command that records nothing never ends a run.
            return;
        }
        // Only an edit that changed the one place it was sent to merges, so
        // that no other change leaves the history with it.
        let one_place = matches!(step.as_slice(), [(to, _)] if *to == lead.0);
        let merges =
            edit_by.is_some() && one_place && opening == 0 && !lead.1.attributes().no_merge;
        let merged = match &edit_by {
            Some(EditBy::Text { control, mark }) if merges && !mark.starts_new_step => {
                self.merge_text(window, &lead, (*control, mark.whole), &mut step)
            }
            Some(EditBy::Value) if merges => self.merge(window, &lead),
            _ => Merged::No,
        };
        match merged {
            Merged::No => {}
            Merged::Into(id) => return self.recorded.push((window, Some(id))),
            // The merge took the step away: there is nothing to undo.
            Merged::Away => return self.recorded.push((window, None)),
        }
        let inverses = if changes_nothing { Vec::new() } else { step };
        if inverses.is_empty() && opening == 0 {
            return;
        }
        if !inverses.is_empty() {
            self.redo.clear();
            self.recorded.push((window, Some(self.step)));
        }
        let (of, edit) = match edit_by {
            Some(EditBy::Text { control, mark }) => {
                (RunOf::Text(control), Some(TextEdit { kind: mark.kind, control }))
            }
            _ => (RunOf::Value(lead.1.clone_command()), None),
        };
        let run = (merges && !inverses.is_empty()).then(|| Run { to: lead.0, of, at: self.began });
        let mut made = UndoStep {
            id: self.step,
            window,
            inverses,
            open: opening,
            lead: Some(lead.1),
            edit,
            by: None,
            run,
            bar: None,
            ages: self.step_ages(),
            documents: Vec::new(),
        };
        made.changed(documents);
        self.push_step(made);
    }

    /// The ages of a step the batch under way has recorded.
    fn step_ages(&self) -> (ChainAge, ChainAge) {
        (self.batch_age, age_now())
    }

    /// Puts `step` at the top of the history, which gives up the window's
    /// oldest ones past the most it keeps.
    fn push_step(&mut self, step: UndoStep) {
        let window = step.window;
        self.history.push_back(step);
        // A step that is still empty undoes nothing yet.
        let counts = |step: &UndoStep| step.window == window && !step.inverses.is_empty();
        let over = self.history.iter().filter(|step| counts(step)).count();
        for _ in MOST_STEPS..over {
            if let Some(oldest) = self.history.iter().position(counts) {
                self.take_step(oldest, false);
            }
        }
    }

    /// Where the last step that holds anything is, when its run of edits
    /// may go on with a command sent to `to` from `window` now: one no task
    /// holds open, whose run went to the same place within a second.
    fn run_going_on(&self, window: Option<InstanceId>, to: Address) -> Option<usize> {
        let at = self.history.iter().rposition(|step| !step.inverses.is_empty())?;
        let top = &self.history[at];
        let run = top.run.as_ref()?;
        let goes_on = top.window == window
            && top.open == 0
            && run.to == to
            && self.began.saturating_sub(run.at) < RUN_PAUSE;
        goes_on.then_some(at)
    }

    /// Merges the step `lead` began into the last step, when that one's
    /// value control's run of edits goes on: the same command but for its
    /// value. The merged step keeps its first inverse, and goes when that
    /// inverse would set the value `lead` set.
    fn merge(
        &mut self,
        window: Option<InstanceId>,
        lead: &(Address, Box<dyn AnyCommand>),
    ) -> Merged {
        let began = self.began;
        let Some(at) = self.run_going_on(window, lead.0) else { return Merged::No };
        let top = &mut self.history[at];
        let Some(Run { of: RunOf::Value(last), at: last_at, .. }) = &mut top.run else {
            return Merged::No;
        };
        if !last.same_but_value(&*lead.1) {
            return Merged::No;
        }
        *last = lead.1.clone_command();
        *last_at = began;
        top.ages.1 = age_now();
        self.redo.clear();
        self.merged_at(at, lead)
    }

    /// The step at `at`, into which the edit `lead` merged: gone when its
    /// one inverse would set what `lead` set.
    fn merged_at(&mut self, at: usize, lead: &(Address, Box<dyn AnyCommand>)) -> Merged {
        let top = &self.history[at];
        let back = matches!(
            top.inverses.as_slice(),
            [(to, first)] if *to == lead.0 && first.same(&*lead.1)
        );
        if back {
            self.history.remove(at);
            return Merged::Away;
        }
        Merged::Into(top.id)
    }

    /// Merges `step`, the inverses of an edit the text control `control`
    /// sent as `lead`, into the last step, when that one holds the same
    /// control's run of typing. A control that sends its whole value, as a
    /// field does, keeps the run's first inverse alone, which undoes all
    /// of it, and the step goes when that inverse would set the value
    /// `lead` set (section 9.10). An editor's inverses each undo their own
    /// splice of the text, so every one is kept, in order, and undo runs
    /// them last first.
    fn merge_text(
        &mut self,
        window: Option<InstanceId>,
        lead: &(Address, Box<dyn AnyCommand>),
        (control, whole): (u64, bool),
        step: &mut Inverses,
    ) -> Merged {
        let began = self.began;
        let Some(at) = self.run_going_on(window, lead.0) else { return Merged::No };
        let top = &mut self.history[at];
        let Some(run) = &mut top.run else { return Merged::No };
        if !matches!(run.of, RunOf::Text(sent) if sent == control)
            || top.inverses.len() >= MOST_IN_A_RUN
        {
            return Merged::No;
        }
        run.at = began;
        top.ages.1 = age_now();
        let id = top.id;
        if !whole {
            top.inverses.append(step);
        }
        self.redo.clear();
        if whole { self.merged_at(at, lead) } else { Merged::Into(id) }
    }

    /// Records what an undo or a redo's inverses recorded as the other
    /// way's step, named as the step that ran. Inverses that may still run
    /// stay a step of this way.
    fn replayed(&mut self, window: Option<InstanceId>, step: Inverses, replay: Replay) {
        self.recorded.push((window, None));
        let Shortfall { reason, left } = std::mem::take(&mut self.shortfall);
        if let Some(reason) = reason {
            let lead = replay.lead.as_ref().map(|lead| lead.clone_command());
            self.fell_short = Some(if left.is_empty() {
                Undone::Gone { lead, edit: replay.edit.map(|edit| edit.kind), reason }
            } else {
                let rest = UndoStep {
                    id: StepId::new(),
                    window,
                    inverses: left,
                    open: 0,
                    lead,
                    edit: replay.edit,
                    by: replay.by.clone(),
                    run: None,
                    bar: None,
                    ages: replay.ages,
                    documents: replay.documents,
                };
                let stack = if replay.redo { &mut self.redo } else { &mut self.history };
                stack.push_back(rest);
                Undone::Refused(CommandState::unavailable(reason))
            });
        }
        // Tasks the inverses spawned keep the step, empty, for their
        // results, as `record` does.
        let opening = std::mem::take(&mut self.opening);
        let documents = std::mem::take(&mut self.step_documents);
        if step.is_empty() && opening == 0 {
            return;
        }
        let mut made = UndoStep {
            id: self.step,
            window,
            inverses: step,
            open: opening,
            lead: replay.lead,
            edit: replay.edit,
            by: replay.by,
            run: None,
            bar: None,
            ages: self.step_ages(),
            documents: Vec::new(),
        };
        made.changed(documents);
        if replay.redo {
            self.push_step(made);
        } else {
            self.redo.push_back(made);
        }
    }

    /// Records `inverses` into the step `id`: that of the command whose
    /// task's result recorded them, or whose change the held command that
    /// recorded them hears. A step cut short while its tasks ran comes back
    /// with them, at the top. Where the step is gone, a held change that
    /// `lead` began records a step of its own.
    fn join_step(
        &mut self,
        id: StepId,
        window: Option<InstanceId>,
        inverses: Inverses,
        lead: Option<(Address, Box<dyn AnyCommand>)>,
    ) {
        let documents = std::mem::take(&mut self.step_documents);
        if let Some(at) = self.cut_short.iter().position(|cut| cut.step.id == id) {
            if !inverses.is_empty() {
                let CutShort { step, redo } = self.cut_short.remove(at);
                let ages = (step.ages.0, age_now());
                let mut step = UndoStep { inverses, ages, ..step };
                step.changed(documents);
                if redo {
                    self.redo.push_back(step);
                } else {
                    self.redo.clear();
                    self.recorded.push((step.window, Some(id)));
                    self.push_step(step);
                }
            }
            return;
        }
        if let Some(found) = self.history.iter_mut().find(|step| step.id == id) {
            let first = found.inverses.is_empty() && !inverses.is_empty();
            found.inverses.extend(inverses);
            found.changed(documents);
            found.ages.1 = age_now();
            if first {
                let (window, bar) = (found.window, found.bar.take());
                self.redo.clear();
                self.recorded.push((window, Some(id)));
                self.ui.extend(bar.map(|(asked, ask)| (asked, UiCall::Bar(ask))));
            }
            return;
        }
        if let Some(found) = self.redo.iter_mut().find(|step| step.id == id) {
            found.inverses.extend(inverses);
            found.changed(documents);
            found.ages.1 = age_now();
        } else if let Some(lead) = lead {
            self.step_documents = documents;
            self.record(window, inverses, lead, None);
        } else if !inverses.is_empty() {
            log::debug(format_args!(
                "a task's result recorded undo for a step that left the history; it is dropped"
            ));
        }
    }

    /// The `cx` core for `me` in `chain`, whose tasks take `priority`, or
    /// else the one the chain gives.
    fn core(&mut self, me: Address, chain: Arc<Chain>, priority: Option<Priority>) -> CxCore {
        let seam = TaskSeam {
            priority: priority.unwrap_or_else(|| tasks::chain_priority(&chain)),
            inbox: Arc::clone(self.tasks.inbox()),
            life: self.tasks.life(me),
        };
        let mut core = CxCore::new(me, chain, self.now, self.rng.clone(), seam);
        core.steady = self.began;
        core.clipboard.recent_input = self.clipboard.recent_input(self.began);
        core
    }

    pub(crate) fn window_of(&self, to: Address) -> Option<InstanceId> {
        match to {
            Address::Instance(instance) => self.instances.get(&instance).map(|found| found.window),
            Address::Model(_) => None,
        }
    }

    fn is_hidden(&self, window: InstanceId) -> bool {
        self.roots.get(&window).is_some_and(|root| root.hidden)
    }

    /// Whether the views of the window whose root is `window` are built:
    /// it shows, or its hidden views are read once (section 7.3).
    fn builds(&self, window: InstanceId) -> bool {
        self.roots.get(&window).is_none_or(|root| !root.hidden || root.peek)
    }

    fn model(&self, id: ModelId) -> Option<Rc<dyn AnyModel>> {
        self.models.get(&id)?.model.upgrade()
    }

    pub(crate) fn type_name(&self, to: Address) -> &'static str {
        match to {
            Address::Instance(instance) => {
                self.instances.get(&instance).map_or("a component", |found| found.type_name)
            }
            Address::Model(model) => self.model(model).map_or("a model", |found| found.type_name()),
        }
    }

    // Step 1: one command.

    fn process(
        &mut self,
        item: Queued,
        queue: &mut VecDeque<Queued>,
        step: &mut Vec<(Address, Box<dyn AnyCommand>)>,
    ) {
        let id = item.command.id();
        if item.chain.has_failed() && !item.reports {
            log::debug(format_args!("{id} is dropped: its chain failed before it"));
            drop_unrun(item, queue);
            return;
        }
        let Some(item) = self.wait_behind(item, queue) else { return };
        let window = match item.to {
            Address::Instance(instance) => match self.instances.get(&instance) {
                Some(found) => Some(found.window),
                None => {
                    if let Some(waiting) = self.unshown.get_mut(&instance) {
                        waiting.push(item);
                    } else {
                        log::debug(format_args!(
                            "{id} is dropped: the component it was sent to has ended"
                        ));
                        drop_unrun(item, queue);
                    }
                    return;
                }
            },
            Address::Model(model) => {
                if self.model(model).is_none() {
                    log::debug(format_args!("{id} is dropped: the model it was sent to has ended"));
                    drop_unrun(item, queue);
                    return;
                }
                None
            }
        };
        if let Some(window) = window
            && self.held.contains_key(&window)
        {
            self.deliver_held(window, queue, step);
        }

        // The command's own target is state the chain is about to change,
        // so its marks are met before the command runs.
        item.chain.note_target(item.to);
        let asked_for = context::Calling::by(item.chain.call().map(|call| &call.client));
        let attributes = item.command.attributes();
        let mut terms = Terms::of(&*item.command);
        // What the values say counts where somebody else's chain is held to
        // what the person allowed. Of a command whose plan is done they said
        // it before, and the chain begins with it.
        if item.is_done {
            terms = item.chain.terms().clone();
        } else if item.chain.is_outside() {
            terms = terms.raised(self.strictness_of(item.to, &*item.command));
        }
        item.chain.note_reached(id, &terms);
        let refusal = item.chain.refusal(&terms);
        if let Some(refusal) = refusal
            && !self.is_asked_about(&item.chain, refusal)
        {
            let apart = if item.chain.is_outside() { "" } else { ", set going by a client's" };
            log::info(format_args!(
                "{id} may not run in the chain that {:?} began with {}{apart}: {refusal}",
                item.chain.origin(),
                item.chain.first()
            ));
            self.refuse_in_chain(item, refusal, queue);
            return;
        }
        // A test's record says which commands name nothing they act on, for
        // the bundle build to warn about.
        #[cfg(feature = "testing")]
        if !item.is_done {
            let mut acts = ActsOn::new();
            self.acts_on_of(item.to, &*item.command, &mut acts);
            if acts.is_empty() {
                item.chain.note_bare(id);
            }
        }
        if !item.command.in_range() {
            self.refuse(item, out_of_range(), false, queue);
            return;
        }
        if !attributes.internal {
            match self.command_state(&item) {
                Some(state) if state.is_available() || item.is_done => {}
                Some(state) => {
                    let reason = state.reason().cloned().unwrap_or_else(crate::text::no_answer);
                    self.refuse(item, reason, !state.is_gone(), queue);
                    return;
                }
                None => {
                    log::debug(format_args!(
                        "{id} is dropped: its part is no longer where its holder keeps it"
                    ));
                    drop_unrun(item, queue);
                    return;
                }
            }
        }
        drop(asked_for);
        // The person is asked last, and only about what can run.
        match self.cleared(item, refusal, attributes.uses) {
            asking::Cleared::Runs(item) => self.run(item, id, queue, step),
            asking::Cleared::Refused(item, refusal) => self.refuse_in_chain(item, refusal, queue),
            asking::Cleared::Waits => {}
        }
    }

    /// Refuses a command that its chain may not reach, which fails the
    /// chain.
    fn refuse_in_chain(&mut self, item: Queued, refusal: Refusal, queue: &mut VecDeque<Queued>) {
        // One that never ran still tells a test of the marks it met.
        #[cfg(feature = "testing")]
        self.list_chain(&item.chain);
        item.chain.note_refused(item.command.id(), refusal);
        item.chain.fail();
        self.refuse(item, refusal.reason(), false, queue);
    }

    /// Refuses a command: it never reaches `run`, and its sender hears why.
    /// An inverse of an undo or a redo that may run another time, as
    /// `stays` says, waits for it with those after it.
    fn refuse(&mut self, item: Queued, reason: Text, stays: bool, queue: &mut VecDeque<Queued>) {
        log::debug(format_args!("{} is refused: {reason:?}", item.command.id()));
        self.record_refusal(&item, &reason);
        self.called.refused(&item, &reason);
        if item.inverse {
            if stays {
                let refused = (item.to, item.command.clone_command());
                self.stop_replay(reason.clone(), Some(refused), queue);
            } else {
                self.shortfall.reason.get_or_insert_with(|| reason.clone());
            }
        }
        tell_sender(item, reason, queue);
    }

    /// Ends the undo or the redo that runs: `refused`, when it may still
    /// run, and the inverses not run yet stay a step.
    fn stop_replay(
        &mut self,
        reason: Text,
        refused: Option<(Address, Box<dyn AnyCommand>)>,
        queue: &mut VecDeque<Queued>,
    ) {
        let (unrun, kept): (VecDeque<Queued>, VecDeque<Queued>) =
            std::mem::take(queue).into_iter().partition(|item| item.inverse);
        *queue = kept;
        // They run in the reverse of the order recorded.
        let unrun = unrun.into_iter().map(|item| (item.to, item.command));
        let mut left: Inverses = refused.into_iter().chain(unrun).collect();
        left.reverse();
        self.shortfall.reason.get_or_insert(reason);
        self.shortfall.left = left;
    }

    fn command_state(&mut self, item: &Queued) -> Option<CommandState> {
        context::start_reads();
        let state = match item.to {
            Address::Instance(instance) => {
                reach(&mut self.roots, &self.instances, instance, |component| {
                    component.command_state(&*item.command)
                })
            }
            Address::Model(model) => {
                self.model(model).map(|model| model.command_state(&*item.command))
            }
        };
        item.chain.note_reads(&context::stop_reads());
        state
    }

    fn run(
        &mut self,
        item: Queued,
        id: &'static str,
        queue: &mut VecDeque<Queued>,
        step: &mut Vec<(Address, Box<dyn AnyCommand>)>,
    ) {
        let counted = self.step_begins(&item);
        let Queued {
            to,
            command,
            chain,
            window,
            undo,
            inverse,
            then,
            priority,
            reports,
            after_report,
            via,
            ..
        } = item;
        let reported = reports || after_report;
        // `view` commands record nothing (section 9.5), so their tasks
        // hold no step open either.
        let view = command.attributes().view;
        let on_command = match to {
            Address::Instance(instance) => {
                self.instances.get(&instance).and_then(|found| found.on_command.clone())
            }
            Address::Model(_) => None,
        };
        let heard = on_command.as_ref().map(|_| command.clone_command());
        let work = WorkOf::command(id, &command.attributes());
        let label = command.message();
        self.making = chain.leaves(id, self.now);
        let recording = self.record_began(to, &*command);
        let Some((core, reads, edits)) = self.call_run(to, id, command, &chain, priority, reported)
        else {
            if let Some(record) = &mut self.recorder {
                record.passed();
            }
            log::debug(format_args!(
                "{id} is dropped: its part is no longer where its holder keeps it"
            ));
            if let Some((sender, then)) = then {
                let answer =
                    chain.making(|| answer(id, None, then, None, Some(crate::text::no_answer())));
                queue.push_back(Queued {
                    window,
                    reports: true,
                    ..Queued::new(sender, answer, chain)
                });
            }
            return;
        };
        let CxCore {
            rng,
            returns,
            priority: task_priority,
            outgoing,
            apart,
            undo: inverses,
            reply,
            failed,
            touched,
            touched_all,
            removed,
            ui,
            keeps_view,
            tasks,
            cancels,
            progress,
            feedback,
            clipboard: calls,
            shortcuts: proposals,
            links,
            shell_asks,
            window_asks,
            administrator_asks,
            permission_calls,
            unopened,
            notices,
            sign_ins,
            handing,
            ..
        } = core;
        #[cfg(feature = "testing")]
        self.list_chain(&chain);
        chain.note_command(id);
        self.rng = rng;
        self.feedback.extend(feedback);
        if !self.plays() {
            self.clipboard.serve(calls, self.began);
        }
        self.shortcuts.propose(proposals);
        self.take_shell_asks(&chain, shell_asks);
        self.take_window_asks(&chain, window_asks);
        self.take_administrator_asks(&chain, work, administrator_asks);
        chain.note_reads(&reads);
        chain.note_target(to);
        self.hand_on(&chain, handing);
        // A later command of the chain may reply, so `actions/calls.rs` looks
        // for the reply to a client once its call is over, and with nobody
        // to hear it one is missed where nothing is left to give it.
        let last = !chain.is_waited_for() && tasks.is_empty() && outgoing.is_empty();
        if let Some(returns) = returns
            && reply.is_none()
            && failed.is_none()
            && (then.is_some() || last)
        {
            log::bug(format_args!(
                "{id} returns {}, but its run neither replied nor failed",
                returns.name()
            ));
        }
        let recorded = recording.map(|recording| {
            let kept = if view || failed.is_some() { &[][..] } else { &inverses };
            recording.ended(self.type_name(to), via, &chain, kept, failed.as_ref())
        });
        let ran = called::Ran {
            to,
            views: view,
            is_heard: then.is_some(),
            returns,
            reply: reply.as_deref(),
            failed: failed.as_ref(),
            progress: &progress,
            touched: &touched,
            removed: &removed,
        };
        let step_number = counted.and_then(|counted| self.step_ended(counted, &ran, &inverses));
        self.called.ran(&chain, &ran);
        if let Some(why) = unopened {
            self.called.unopened(&chain, why);
        }
        match &failed {
            None if view && !inverses.is_empty() => log::debug(format_args!(
                "{id} is a view command, which records no undo; its inverses are dropped"
            )),
            None => {
                // A document's own command that replaces it.
                if let Address::Model(model) = to
                    && !inverses.is_empty()
                    && context::document_window(model).is_some()
                {
                    self.step_documents.push((model, None));
                }
                step.extend(inverses.into_iter().map(|inverse| (to, inverse)));
            }
            Some(reason) if then.is_none() => log::info(format_args!("{id} failed: {reason:?}")),
            Some(_) => {}
        }
        // What an inverse forwarded runs after them all, so the step is
        // undone whether or not that fails.
        if inverse && let Some(reason) = &failed {
            self.stop_replay(reason.clone(), None, queue);
        }
        // Its tasks start after the frame; while their results are coming,
        // they hold the step this command records into (section 9.10):
        // an undo's or a redo's, the other way's step.
        let holds = (!view).then_some(self.step);
        let mut tasks = tasks;
        if let Some(label) = label {
            for task in &mut tasks {
                task.label = Some(label.clone());
            }
        }
        let (mut unopened, mut asked_first) = (None, false);
        for link in links {
            match self.open_link(to, &chain, work, link) {
                asking::Opening::Goes => {}
                asking::Opening::Refused(why) => unopened = unopened.or(Some(why)),
                asking::Opening::Waits => asked_first = true,
            }
        }
        if let (Some(why), None) = (&unopened, &then) {
            self.called.not_done(&chain, why);
        }
        for call in permission_calls {
            self.permission_call(call);
        }
        let asked = tasks::in_order(tasks, cancels);
        self.take_tasks(to, &chain, work, task_priority, holds, asked);
        // One that failed may have changed something before it did.
        self.mark(to, &chain, id, &Changes { touched: &touched, touched_all, removed: &removed });
        self.apply_notifications(to, &chain, notices);
        self.take_sign_ins(to, &chain, Some(work), sign_ins);

        let next = |to, command| Queued {
            window,
            // What an undo forwards is part of the undo.
            undo,
            after_report: reported,
            priority,
            via: Via::Sent(id),
            ..Queued::new(to, command, Arc::clone(&chain))
        };
        // The documents it changed hear of it before anything else does.
        for DocumentEdit { model, tell, before } in edits {
            // It hears of a change of a command that failed too.
            queue.push_back(Queued { reports: true, ..next(Address::Model(model), tell) });
            if !view {
                self.step_documents.push((model, before));
            }
        }
        for outgoing in outgoing {
            let then = outgoing.then.map(|then| (to, then));
            queue.push_back(Queued { then, ..next(outgoing.to, outgoing.command) });
        }
        for command in apart {
            let apart = chain.apart(&*command, id, self.now);
            let via = Via::Sent(id);
            self.later.push(Queued { via, ..Queued::new(to, command, Arc::new(apart)) });
        }
        if let Address::Model(model) = to {
            self.model_changed(model, &touched, touched_all, &chain, window, undo, queue);
        }
        if let Some((sender, then)) = then {
            // Its chain ends with an address that did not open.
            let failed = failed.clone().or(unopened);
            let waits = asked_first && failed.is_none();
            let (its, returns) = (Arc::clone(&chain), returns.map(Returns::name));
            let tell = move |unopened: Option<Text>| {
                let failed = failed.or(unopened);
                let answer = its.making(|| answer(id, returns, then, reply, failed));
                Queued {
                    window,
                    reports: true,
                    after_report: reported,
                    priority,
                    via: Via::Answer(id),
                    ..Queued::new(sender, answer, its)
                }
            };
            if waits {
                self.tell_once_opened(&chain, Box::new(tell));
            } else {
                queue.push_back(tell(None));
            }
        }
        if let (Some(hear), Some(heard), None) = (on_command, heard, &failed)
            && let Some(answer) = chain.making(|| hear(&*heard))
            && let Address::Instance(instance) = to
            && let Some(holder) = self.instances.get(&instance).and_then(|found| found.parent)
        {
            // The holder's view made the closure, which may hold what it read.
            if answer.has_args()
                && let Some(found) = self.instances.get(&holder)
            {
                found.reads.models.iter().for_each(|&model| chain.note_model(model));
            }
            queue.push_back(next(Address::Instance(holder), answer));
        }
        for used in ui.iter().filter_map(UiCall::uses) {
            chain.note_use(work, used);
        }
        self.after_run(to, window, ui, keeps_view);
        self.making.clear();
        if let Some(ran) = recorded {
            self.record_ended(to, step_number, ran);
        }
    }

    /// Calls `to`'s `run` with `command`, noting what it reads; a
    /// panic in it is named before it ends the app (section 7.6). `None`
    /// when a part is no longer where its holder keeps it.
    fn call_run(
        &mut self,
        to: Address,
        id: &'static str,
        command: Box<dyn AnyCommand>,
        chain: &Arc<Chain>,
        priority: Option<Priority>,
        reports: bool,
    ) -> Option<(CxCore, Reads, Vec<DocumentEdit>)> {
        let of = self.type_name(to);
        let _named = NamedPanic { of, running: Some(id) };
        let _marked = crate::marks::command(of, id, chain.origin().is_person());
        let mut core = self.core(to, Arc::clone(chain), priority).running(&*command);
        core.clipboard.reports = reports;
        context::start_reads();
        context::start_edits(self.window_of(to));
        let core = context::running_in(chain, id, || match to {
            Address::Instance(instance) => {
                reach(&mut self.roots, &self.instances, instance, |component| {
                    component.run(command, core)
                })
            }
            Address::Model(model) => self.model(model).map(|model| model.run(command, core)),
        });
        let (reads, edits) = (context::stop_reads(), context::stop_edits());
        core.map(|core| (core, reads, edits))
    }

    /// Takes a command's spawns and cancels, in the order asked.
    fn take_tasks(
        &mut self,
        to: Address,
        chain: &Arc<Chain>,
        work: WorkOf,
        priority: Priority,
        holds: Option<StepId>,
        asked: Vec<Asked>,
    ) {
        let mut outcome = Outcome::default();
        for asked in asked {
            match asked {
                Asked::Spawn(task) => {
                    // A `.latest` write only saves a change the step already
                    // holds, so it keeps nothing open (section 9.10).
                    let latest = matches!(task.key, Some((_, KeyMode::Latest)));
                    let holds = holds.filter(|_| !latest);
                    if let Some(step) = holds {
                        self.hold_step(step);
                    }
                    let chain = Arc::clone(chain);
                    let by = Spawner { owner: to, chain, work, priority, joins: holds };
                    self.tasks.add(by, task, &mut outcome);
                }
                Asked::Cancel(key, reason) => {
                    self.tasks.cancel_key(to, key, reason, &mut outcome);
                }
            }
        }
        self.deliver(outcome);
    }

    /// What follows any command's run in its owner: a component's window
    /// calls and the rebuild rule, the owner's subscriptions read again,
    /// and the models and parts made or dropped. With `keeps_view` the views
    /// stay, unless the window is asked for something. The command came from
    /// the window `window`, if from any.
    fn after_run(
        &mut self,
        to: Address,
        window: Option<InstanceId>,
        mut ui: Vec<UiCall>,
        keeps_view: bool,
    ) {
        for call in &mut ui {
            if let UiCall::Bar(ask) = call
                && ask.undo
            {
                ask.step = Some(self.step);
            }
        }
        // The models `run` made, which the subscriptions may name.
        self.take_lives();
        let keeps_view = keeps_view && ui.is_empty();
        self.hold_ui(to, window, ui);
        match to {
            Address::Instance(instance) => {
                if !keeps_view {
                    self.ran(instance);
                }
                self.called.changed(to);
                if keeps_view || self.window_of(to).is_some_and(|window| self.is_hidden(window)) {
                    self.read_subscriptions(to);
                    // No view reads its holders' again.
                    self.outdate_subscriptions(to);
                }
            }
            Address::Model(_) => self.read_subscriptions(to),
        }
    }

    /// The instant the batch under way, or the last one, began at.
    pub(crate) fn now(&self) -> DateTime {
        self.now
    }

    // A model's change, and the subscribers who hear it.

    #[expect(
        clippy::too_many_arguments,
        reason = "one call site, which hands on what one command did"
    )]
    fn model_changed(
        &mut self,
        model: ModelId,
        touched: &[ModelKey],
        touched_all: bool,
        chain: &Arc<Chain>,
        window: Option<InstanceId>,
        undo: bool,
        queue: &mut VecDeque<Queued>,
    ) {
        let Some(entry) = self.models.get(&model) else { return };
        // A model that reports what it touches and touched nothing changed
        // nothing; one that does not report is taken to have changed all.
        if !touched_all && touched.is_empty() && entry.reports_touched {
            return;
        }
        if let Some(stored) = self.stored_models.get(&model) {
            self.store.changed(stored.file);
        }
        self.outdate_subscriptions(Address::Model(model));
        self.called.changed(Address::Model(model));
        let all = touched_all || touched.is_empty();
        // Taken out while the subscribers hear the change, which no
        // subscription's `make` can reach, and put back after.
        let subscribers = self
            .models
            .get_mut(&model)
            .map_or_else(Vec::new, |entry| std::mem::take(&mut entry.subscribers));
        let because = self.because_of_model(model);
        for instance in self.instances.values_mut() {
            if instance.reads.are_old_by(model) {
                instance.needs_view = true;
                keep_reason(&mut instance.because, because);
            }
        }
        let via = Via::Change(self.type_name(Address::Model(model)));
        for (subscriber, identity) in &subscribers {
            let (subscriber, identity) = (*subscriber, identity);
            let subscriber_window = self.window_of(subscriber);
            let change = Change {
                all,
                keys: if all { Vec::new() } else { touched.to_vec() },
                own: window.is_some() && subscriber_window == window,
                undo,
            };
            match subscriber_window {
                Some(hidden) if self.is_hidden(hidden) => {
                    self.hold(
                        hidden,
                        Held {
                            to: subscriber,
                            identity: identity.clone(),
                            chain: Arc::clone(chain),
                            window,
                            change,
                            step: self.step,
                        },
                    );
                }
                _ => {
                    if let Some(made) = self.make(subscriber, identity, Delivery::Change(change)) {
                        let command = made.within(chain);
                        queue.push_back(Queued {
                            window,
                            reports: true,
                            via,
                            ..Queued::new(subscriber, command, Arc::clone(chain))
                        });
                    }
                }
            }
        }
        if let Some(entry) = self.models.get_mut(&model) {
            entry.subscribers = subscribers;
        }
    }

    /// Holds a change for a window nobody can see, merged with what it
    /// holds already for the same subscriber, subscription, origin and
    /// `uses` of the chain's first command, in a chain that met the marks
    /// of both: no change is charged to another command's (section 8.4) nor
    /// to another client's call, and none is lost to another chain's
    /// failure, before or after.
    fn hold(&mut self, window: InstanceId, held: Held) {
        let list = self.held.entry(window).or_default();
        let same = list.iter_mut().find(|kept| {
            kept.to == held.to
                && kept.identity == held.identity
                && kept.chain.origin() == held.chain.origin()
                && kept.chain.call() == held.chain.call()
                && kept.chain.has_failed() == held.chain.has_failed()
                && kept.chain.declares_as(&held.chain)
                && kept.change.own == held.change.own
                && kept.change.undo == held.change.undo
        });
        match same {
            Some(kept) => {
                // Its own commands may fail yet while others hold it.
                let at_work = Arc::strong_count(&kept.chain) > 1;
                if !Arc::ptr_eq(&kept.chain, &held.chain)
                    && (at_work || !kept.chain.covers(&held.chain))
                {
                    kept.chain = Arc::new(kept.chain.joined(&held.chain));
                }
                kept.change.merge(held.change);
                kept.step = held.step;
            }
            None => list.push(held),
        }
    }

    fn held_command(&self, held: Held) -> Option<Queued> {
        let change = Delivery::Change(held.change);
        let command = self.make(held.to, &held.identity, change)?.within(&held.chain);
        let via = match held.identity.what {
            What::Changes(model) | What::ChangedKeys(model) => {
                Via::Change(self.type_name(Address::Model(model)))
            }
            _ => Via::App,
        };
        Some(Queued {
            window: held.window,
            reports: true,
            joins: Some(held.step),
            via,
            ..Queued::new(held.to, command, held.chain)
        })
    }

    /// Runs what `window` holds, before a command reaches it. What a held
    /// change records belongs to the step that changed the model, which is
    /// the one that runs now when its own command did.
    fn deliver_held(
        &mut self,
        window: InstanceId,
        queue: &mut VecDeque<Queued>,
        step: &mut Inverses,
    ) {
        for held in self.held.remove(&window).unwrap_or_default() {
            let own = held.step == self.step;
            let Some(item) = self.held_command(held) else { continue };
            if own {
                self.process(item, queue, step);
            } else {
                self.run_group(vec![item]);
            }
        }
    }

    // Lives.

    fn register_model(&mut self, model: &Rc<dyn AnyModel>) {
        self.list_model(model);
        self.start_model(model);
    }

    /// The app has `model`, which a test may have made before it ran.
    #[cfg(feature = "testing")]
    pub(crate) fn has_model(&mut self, model: &Rc<dyn AnyModel>) {
        if !self.models.contains_key(&model.id()) {
            self.register_model(model);
        }
    }

    fn list_model(&mut self, model: &Rc<dyn AnyModel>) {
        let id = model.id();
        self.note_model(id, model.type_name());
        self.models.insert(
            id,
            ModelEntry {
                model: Rc::downgrade(model),
                reports_touched: model.reports_touched(),
                subscriptions: Vec::new(),
                subscription_reads: Reads::default(),
                outdated: None,
                subscribers: Vec::new(),
                // What a client's command makes is the client's.
                marks: ModelMarks::on_whole(&self.making),
            },
        );
        if !self.making.is_empty() {
            self.asking.marks_changed();
        }
    }

    fn start_model(&mut self, model: &Rc<dyn AnyModel>) {
        let id = model.id();
        let chain = Arc::new(Chain::of_app("start"));
        // What it starts from is state that may be marked.
        chain.note_model(id);
        let core = self.core(Address::Model(id), Arc::clone(&chain), None);
        context::start_reads();
        let core = context::running_in(&chain, "start", || model.start(core));
        self.started(Address::Model(id), core, &context::stop_reads());
        // The models it made, which its subscriptions may name.
        self.take_lives();
        self.read_subscriptions(Address::Model(id));
    }

    fn start_instance(&mut self, id: InstanceId) {
        self.note_instance(id);
        let chain = Arc::new(Chain::of_app("start"));
        chain.note_instance(id);
        let core = self.core(Address::Instance(id), Arc::clone(&chain), None);
        context::start_reads();
        let core = context::running_in(&chain, "start", || {
            reach(&mut self.roots, &self.instances, id, |component| component.start(core))
        });
        let reads = context::stop_reads();
        if let Some(core) = core {
            self.started(Address::Instance(id), core, &reads);
        }
        // The models `start` made, which its subscriptions may name.
        self.take_lives();
        self.read_subscriptions(Address::Instance(id));
    }

    /// Takes what a `start` asked for: its commands run in a batch of their
    /// own, in its chain of the app's own, which read `reads`.
    fn started(&mut self, me: Address, core: CxCore, reads: &Reads) {
        let CxCore {
            rng,
            chain,
            priority,
            outgoing,
            apart,
            undo,
            ui,
            tasks,
            cancels,
            shortcuts,
            feedback,
            links,
            shell_asks,
            window_asks,
            administrator_asks,
            permission_calls,
            notices,
            sign_ins,
            handing,
            ..
        } = core;
        #[cfg(feature = "testing")]
        self.list_chain(&chain);
        chain.note_reads(reads);
        self.hand_on(&chain, handing);
        self.rng = rng;
        self.shortcuts.propose(shortcuts);
        self.take_shell_asks(&chain, shell_asks);
        self.take_window_asks(&chain, window_asks);
        self.take_administrator_asks(&chain, WorkOf::start(), administrator_asks);
        self.feedback.extend(feedback);
        for link in links {
            self.open_link(me, &chain, WorkOf::start(), link);
        }
        for call in permission_calls {
            self.permission_call(call);
        }
        self.apply_notifications(me, &chain, notices);
        self.take_sign_ins(me, &chain, Some(WorkOf::start()), sign_ins);
        // `start`'s tasks start at once, beside the first frame.
        let mut outcome = Outcome::default();
        for asked in tasks::in_order(tasks, cancels) {
            match asked {
                Asked::Spawn(task) => {
                    let (chain, work) = (Arc::clone(&chain), WorkOf::start());
                    let by = Spawner { owner: me, chain, work, priority, joins: None };
                    let id = self.tasks.add(by, task, &mut outcome);
                    self.tasks.start_now(id, self.now, &mut outcome);
                }
                Asked::Cancel(key, reason) => self.tasks.cancel_key(me, key, reason, &mut outcome),
            }
        }
        self.deliver(outcome);
        if !undo.is_empty() {
            log::debug(format_args!(
                "{} recorded undo in start, which has no step; it is dropped",
                self.type_name(me)
            ));
        }
        let window = self.window_of(me);
        let group: Vec<Queued> = outgoing
            .into_iter()
            .map(|outgoing| Queued {
                window,
                then: outgoing.then.map(|then| (me, then)),
                via: Via::Start,
                ..Queued::new(outgoing.to, outgoing.command, Arc::clone(&chain))
            })
            .collect();
        if !group.is_empty() {
            self.input.push_back(group);
        }
        for command in apart {
            let apart = chain.apart(&*command, "start", self.now);
            let via = Via::Start;
            self.later.push(Queued { via, ..Queued::new(me, command, Arc::new(apart)) });
        }
        self.hold_ui(me, None, ui);
    }

    /// Holds the window calls `from` made for the batch's end. What it asked
    /// of the app's windows no longer needs it: a part that opened a window
    /// and ended in the same batch has its window open.
    ///
    /// A model has no window of its own. A chooser that one asks for goes over
    /// `via`, the window its command came from.
    fn hold_ui(&mut self, from: Address, via: Option<InstanceId>, ui: Vec<UiCall>) {
        let window = self.window_of(from);
        for call in ui {
            match (call, from) {
                (UiCall::Window(call), Address::Model(_)) => self.window_calls.push((None, call)),
                (UiCall::Window(call), _) if window.is_some() => {
                    self.window_calls.push((window, call));
                }
                (call, Address::Instance(instance)) => self.ui.push((instance, call)),
                (call @ UiCall::Choose(..), Address::Model(_)) => {
                    if let Some(window) = via {
                        self.ui.push((window, call));
                    }
                }
                // A model's context has no other call of a window's.
                (_, Address::Model(_)) => {}
            }
        }
    }

    /// Starts the models made and ends the models and parts dropped since
    /// the last call.
    fn take_lives(&mut self) {
        loop {
            let lives = context::take_lives();
            if lives.is_empty() {
                return;
            }
            for model in lives.born {
                if let Some(model) = model.upgrade() {
                    self.register_model(&model);
                }
            }
            for part in lives.born_parts {
                self.unshown.entry(part).or_default();
            }
            for model in lives.ended_models {
                self.end_model(model);
            }
            for part in lives.ended_parts {
                if let Some(waiting) = self.unshown.remove(&part)
                    && !waiting.is_empty()
                {
                    log::debug(format_args!(
                        "{} command(s) sent to a part are dropped: it ended before any view \
                         showed it",
                        waiting.len()
                    ));
                    let mut answers = VecDeque::new();
                    waiting.into_iter().for_each(|item| drop_unrun(item, &mut answers));
                    self.input.extend(answers.into_iter().map(|answer| vec![answer]));
                }
                self.end_instance(part);
            }
        }
    }

    /// A model's end: its subscriptions stop, its undo steps leave every
    /// history, and commands on their way to it are dropped as they come.
    /// Its marks stay for the chains that read it.
    fn end_model(&mut self, model: ModelId) {
        let Some(entry) = self.models.remove(&model) else { return };
        self.note_end(Address::Model(model));
        if !entry.marks.is_empty() {
            self.asking.marks_changed();
        }
        self.ended.keep_model(model, entry.marks);
        for subscription in entry.subscriptions {
            self.unsubscribe(Address::Model(model), &subscription.identity);
        }
        self.forget_subscriptions(Address::Model(model));
        self.purge(Address::Model(model));
        self.drop_dead_buttons(Address::Model(model));
        let mut outcome = Outcome::default();
        self.tasks.owner_ended(Address::Model(model), &mut outcome);
        self.deliver(outcome);
    }

    /// A component's end, as [`end_model`](Runtime::end_model) says.
    fn end_instance(&mut self, instance: InstanceId) {
        self.keep_marks_of(instance);
        let Some(found) = self.instances.remove(&instance) else { return };
        self.note_end(Address::Instance(instance));
        if !found.marks.is_empty() {
            self.asking.marks_changed();
        }
        for subscription in found.subscriptions {
            self.unsubscribe(Address::Instance(instance), &subscription.identity);
        }
        self.forget_subscriptions(Address::Instance(instance));
        self.purge(Address::Instance(instance));
        self.drop_dead_buttons(Address::Instance(instance));
        let mut outcome = Outcome::default();
        self.tasks.owner_ended(Address::Instance(instance), &mut outcome);
        self.deliver(outcome);
        for held in self.held.values_mut() {
            held.retain(|held| held.to != Address::Instance(instance));
        }
        self.held.remove(&instance);
        self.ui.retain(|(owner, _)| *owner != instance);
    }

    fn purge(&mut self, gone: Address) {
        for step in self.history.iter_mut().chain(&mut self.redo) {
            step.forget(gone);
        }
        self.history.retain(|step| !step.inverses.is_empty() || step.open > 0);
        self.redo.retain(|step| !step.inverses.is_empty() || step.open > 0);
    }

    // Step 3: views.

    /// The rebuild rule after a command of `instance`: it, its holders up
    /// to the window, and every part inside it.
    fn ran(&mut self, instance: InstanceId) {
        let ran = self.instances.get(&instance).map_or("", |found| found.type_name);
        let because = |place| self.recorder.as_ref()?.because_ran(place);
        let (here, inside, around) =
            (because(Place::Here), because(Place::Inside(ran)), because(Place::Around(ran)));
        let mut at = Some(instance);
        while let Some(id) = at
            && let Some(found) = self.instances.get_mut(&id)
        {
            found.needs_view = true;
            keep_reason(&mut found.because, if id == instance { here } else { inside });
            at = found.parent;
        }
        let parts =
            self.instances.get(&instance).map_or_else(Vec::new, |found| found.parts.clone());
        self.view_inside(parts, around);
    }

    /// `parts` need a view, and so does every part inside them, down the
    /// parts each last view showed, for the reason `because`.
    fn view_inside(&mut self, mut parts: Vec<InstanceId>, because: Option<Because>) {
        while let Some(id) = parts.pop() {
            if let Some(found) = self.instances.get_mut(&id) {
                found.needs_view = true;
                keep_reason(&mut found.because, because);
                parts.extend(found.parts.iter().copied());
            }
        }
    }

    /// Describes every view that needs it in a window that can be seen,
    /// holders before their parts.
    fn views(&mut self) {
        loop {
            let mut due: Vec<(usize, InstanceId)> = self
                .instances
                .iter()
                .filter(|(_, found)| found.needs_view && self.builds(found.window))
                .map(|(id, found)| (found.depth, *id))
                .collect();
            if due.is_empty() {
                for root in self.roots.values_mut() {
                    root.peek = false;
                }
                return;
            }
            due.sort_unstable();
            for (_, id) in due {
                if self.instances.get(&id).is_some_and(|found| found.needs_view) {
                    self.view(id);
                }
            }
        }
    }

    fn view(&mut self, id: InstanceId) {
        let Some(found) = self.instances.get_mut(&id) else { return };
        found.needs_view = false;
        let because = std::mem::take(&mut found.because);
        let (type_name, depth, window) = (found.type_name, found.depth, found.window);
        let began = self.recorder.is_some().then(Instant::now);
        if let Some(root) = self.roots.get(&window) {
            crate::system::enter_window(root.traits);
            keep::enter(&root.here);
        }
        context::set_memos(Some(std::mem::take(&mut found.memos)));
        context::start_view_reads();
        let named = NamedPanic { of: type_name, running: None };
        let marked = crate::marks::view(type_name);
        let node = reach(&mut self.roots, &self.instances, id, |component| component.view());
        drop(marked);
        measure!(crate::measure::viewed());
        drop(named);
        let reads = context::stop_reads();
        let mut memos = context::set_memos(None).unwrap_or_default();
        memos.finish();
        if let (Some(record), Some(began)) = (&mut self.recorder, began) {
            record.viewed(window, type_name, because, began.elapsed());
        }
        let Some(found) = self.instances.get_mut(&id) else { return };
        found.memos = memos;
        let Some(node) = node else { return };
        let retained = reconcile(found.retained.take(), &node, type_name);
        found.retained = Some(retained);
        found.reads = reads;
        found.watches_window = watches_window(&node);
        found.view = Some(Rc::clone(&node));
        if let Some(root) = self.roots.get_mut(&window) {
            root.viewed = true;
        }

        let mut walk = Walk::default();
        walk.visit(&node, &mut Vec::new(), &mut Vec::new());
        let offers = walk
            .offers
            .into_iter()
            .filter_map(|(name, act, routes)| {
                let to = self.route(&act, &routes, type_name, id)?;
                Some(Offer { name, to, command: act.command })
            })
            .collect();

        let mut shown: Vec<(InstanceId, Vec<usize>)> = Vec::new();
        let mut new_parts = Vec::new();
        for (part, place) in walk.parts {
            if let Some((_, first)) = shown.iter().find(|(shown, _)| *shown == part.id) {
                log::bug(format_args!(
                    "a part of type {} shows twice in the view of {type_name}: at {} and at {}; \
                     it shows at the first",
                    part.type_name,
                    place_text(first),
                    place_text(&place)
                ));
                continue;
            }
            shown.push((part.id, place));
            let PartNode { id: part_id, type_name: part_type, group, reach, on_command } = part;
            let found = self.instances.entry(part_id).or_insert_with(|| {
                new_parts.push(part_id);
                Instance::new(Some(id), window, depth + 1, part_type, group)
            });
            found.parent = Some(id);
            found.window = window;
            found.depth = depth + 1;
            found.reach = Some(reach);
            found.on_command = on_command;
        }
        if let Some(found) = self.instances.get_mut(&id) {
            let parts = shown.into_iter().map(|(part, _)| part).collect();
            let before = std::mem::replace(&mut found.parts, parts);
            found.names = walk.names;
            found.defers = walk.defers;
            found.offers = offers;
            // A part that did not show missed the rebuilds of its holder,
            // which may have changed its fields. A new one has its first
            // view ahead anyway.
            let came_back =
                |part: &&InstanceId| !before.contains(part) && !new_parts.contains(part);
            let back = found.parts.iter().filter(came_back).copied().collect();
            let because = self.recorder.as_ref().map(|_| Because::Back);
            self.view_inside(back, because);
        }
        for part in new_parts {
            self.start_instance(part);
            // Each in a group of its own: the steps they were sent in are
            // closed.
            let waiting = self.unshown.remove(&part).unwrap_or_default();
            self.input.extend(waiting.into_iter().map(|item| vec![item]));
        }
        self.read_subscriptions(Address::Instance(id));
    }

    /// Where a command a view holds goes: a component's own command to the
    /// component; a model's to the app's one model of its type, or else
    /// to the one the nearest `.model(&handle)` names; one of the window's
    /// root component to that; a holder's to the nearest component around
    /// it that has such commands.
    fn route(
        &self,
        act: &Act,
        routes: &[ModelRoute],
        type_name: &str,
        id: InstanceId,
    ) -> Option<Address> {
        match act.route {
            Route::Own => Some(Address::Instance(id)),
            // The host hands it to the control: no component has it.
            Route::Shower => None,
            Route::Model { model, name } => {
                if let Some(app_model) = self.app_model_ids.get(&model) {
                    return Some(Address::Model(*app_model));
                }
                if let Some(route) = routes.iter().rev().find(|route| route.model == model) {
                    return Some(Address::Model(route.id));
                }
                log::bug(format_args!(
                    "{} in the view of {type_name} goes to a model of type {name}, but the app has none and no \
                     `.model(&handle)` around it names one; it is not offered",
                    act.command.id()
                ));
                None
            }
            Route::Window { group } => {
                let root = self.instances.get(&id)?.window;
                self.runs(root, group).then_some(Address::Instance(root))
            }
            // The window finds what is offered for it.
            Route::Standard => None,
            Route::Holder { group, name } => {
                let holder = |at: InstanceId| self.instances.get(&at)?.parent;
                let mut holders = std::iter::successors(holder(id), |at| holder(*at)).peekable();
                if holders.peek().is_none() {
                    log::debug(format_args!(
                        "{} in the view of {type_name} goes to a component that holds it, and \
                         nothing does: it is shown by itself, and what offers the command does \
                         nothing",
                        act.command.id()
                    ));
                    return None;
                }
                let found = holders.find(|at| {
                    self.instances.get(at).is_some_and(|instance| instance.group == group)
                });
                if found.is_none() {
                    log::bug(format_args!(
                        "{} in the view of {type_name} goes to a component with the commands \
                         {name}, but none of those that hold it has them; it is not offered",
                        act.command.id()
                    ));
                }
                found.map(Address::Instance)
            }
        }
    }

    /// A part shows in one place in its window's views.
    fn check_parts_shown_once(&self) {
        let mut shown_by: HashMap<InstanceId, InstanceId> = HashMap::new();
        for (holder, found) in &self.instances {
            for part in &found.parts {
                if let Some(other) = shown_by.insert(*part, *holder)
                    && other != *holder
                {
                    log::bug(format_args!(
                        "a part of type {} shows in the views of both {} and {}",
                        self.type_name(Address::Instance(*part)),
                        self.type_name(Address::Instance(other)),
                        found.type_name
                    ));
                }
            }
        }
    }

    // Step 4: what applies to the rebuilt views.

    /// Holds `pick` for the host of `window` to open, unless its chain is
    /// the app's own and met a mark of a client or a page: the picker is
    /// the person's, so it opens under no one else's request (section 9.6),
    /// and the answer, `None`, comes at once in the same chain, which keeps
    /// what it met.
    fn take_pick(&mut self, window: InstanceId, pick: Pick) {
        if self.is_from_outside(pick.chain()) {
            pick.chain().note_canceled(DialogKind::EmojiPicker);
            log::info(format_args!(
                "cx.pick_emoji in a chain of the app's own that met a mark of a client or a \
                 page does not open the picker; it is answered with None"
            ));
            let (to, command, chain) = pick.answer(None);
            self.send_in(to, command, chain);
        } else {
            self.emoji_asks.push((window, pick));
        }
    }

    /// The step the bar `ask` of the window `window` undoes, unless its
    /// command recorded none: the command's own, or the one that merged
    /// into.
    fn offered_step(&self, window: InstanceId, ask: &BarAsk) -> Option<StepId> {
        let own = self.history.iter().find(|step| Some(step.id) == ask.step);
        match own {
            Some(own) => (!own.inverses.is_empty()).then_some(own.id),
            None => self.recorded_in(window),
        }
    }

    fn apply_ui(&mut self) {
        let calls = std::mem::take(&mut self.ui);
        for (instance, call) in calls {
            let Some(found) = self.instances.get(&instance) else { continue };
            if self.is_hidden(found.window) {
                // It applies when the window shows, to the view it shows.
                self.ui.retain(|(of, kept)| *of != instance || !kept.is_replaced_by(&call));
                self.ui.push((instance, call));
                continue;
            }
            if let UiCall::Announce(text) = call {
                self.announcements.push((found.window, text));
                continue;
            }
            if let UiCall::Bar(ask) = call {
                let mut ask = ask;
                let window = found.window;
                if ask.undo {
                    let step = self.offered_step(window, &ask);
                    // A step that holds nothing yet shows it with its task's
                    // result.
                    if step.is_none()
                        && let Some(open) =
                            self.history.iter_mut().find(|step| Some(step.id) == ask.step)
                    {
                        open.bar = Some((instance, ask));
                        continue;
                    }
                    ask.step = step;
                }
                if ask.undo && ask.step.is_none() {
                    log::debug(format_args!(
                        "cx.offer_undo({:?}) came from a command that recorded no undo step, \
                         so the bar is not shown",
                        ask.text
                    ));
                    continue;
                }
                self.bars.push((window, ask));
                continue;
            }
            if let UiCall::PickEmoji(pick) = call {
                let window = found.window;
                self.take_pick(window, pick);
                continue;
            }
            if let UiCall::Verify(ask) = call {
                let window = found.window;
                self.take_verify(window, *ask);
                continue;
            }
            if let UiCall::Capture(ask) = call {
                let window = found.window;
                self.take_capture(window, *ask);
                continue;
            }
            if let UiCall::Pane(ask) = call {
                let window = found.window;
                self.take_pane_ask(window, *ask);
                continue;
            }
            if let UiCall::Choose(ask, by) = call {
                let window = found.window;
                self.open_chooser(window, *ask, by);
                continue;
            }
            if let UiCall::Chosen(files, folder) = call {
                self.chooser_answered(instance, files, folder);
                continue;
            }
            if let UiCall::Print(ask) = call {
                let window = found.window;
                self.open_print(window, *ask);
                continue;
            }
            if let UiCall::PrintDone(outcome) = call {
                self.print_answered(instance, outcome);
                continue;
            }
            if let UiCall::ShowInFolder(file) = call {
                #[cfg(feature = "testing")]
                self.shown_in_folders.push(file.clone());
                self.folder_asks.push((found.window, file));
                continue;
            }
            let Some(name) = call.name() else { continue };
            if found.names.contains(name) || found.defers {
                match call {
                    UiCall::Focus(name) => self.focus_asks.push(FocusAsk {
                        window: found.window,
                        instance,
                        name,
                        #[cfg(feature = "testing")]
                        view: found.view.clone(),
                    }),
                    UiCall::Reveal { list, key, to_top } => {
                        self.reveal_asks.push((found.window, instance, list, (key, to_top)));
                    }
                    UiCall::ScrollTo { name, edge } => {
                        self.scroll_asks.push((found.window, instance, name, edge));
                    }
                    UiCall::EditRow { list, key } => {
                        self.edit_asks.push((found.window, instance, list, key));
                    }
                    UiCall::ShowMenu(name, at) => {
                        self.menu_asks.push((found.window, instance, name, at));
                    }
                    UiCall::Picture(name, take) => {
                        self.picture_asks.push((found.window, instance, name, take));
                    }
                    UiCall::Announce(_)
                    | UiCall::Choose(..)
                    | UiCall::Chosen(..)
                    | UiCall::Print(_)
                    | UiCall::PrintDone(_)
                    | UiCall::ShowInFolder(_)
                    | UiCall::PickEmoji(_)
                    | UiCall::Verify(_)
                    | UiCall::Capture(_)
                    | UiCall::Pane(_)
                    | UiCall::Bar(_)
                    | UiCall::Window(_) => {}
                }
                continue;
            }
            let what = match &call {
                UiCall::Focus(name) => format!("focus({name:?})"),
                UiCall::Reveal { list, key, to_top: false } => format!("reveal({list:?}, {key:?})"),
                UiCall::Reveal { list, key, to_top: true } => {
                    format!("scroll_to_row({list:?}, {key:?})")
                }
                UiCall::ScrollTo { name, edge: Some(edge) } => {
                    format!("scroll_to({name:?}, {edge:?})")
                }
                UiCall::ScrollTo { name, edge: None } => format!("scroll_into_sight({name:?})"),
                UiCall::EditRow { list, key } => format!("edit_row({list:?}, {key:?})"),
                UiCall::ShowMenu(name, _) => format!("show_menu({name:?})"),
                UiCall::Picture(name, _) => format!("picture_of({name:?})"),
                UiCall::Announce(_)
                | UiCall::Choose(..)
                | UiCall::Chosen(..)
                | UiCall::Print(_)
                | UiCall::PrintDone(_)
                | UiCall::ShowInFolder(_)
                | UiCall::PickEmoji(_)
                | UiCall::Verify(_)
                | UiCall::Capture(_)
                | UiCall::Pane(_)
                | UiCall::Bar(_)
                | UiCall::Window(_) => {
                    continue;
                }
            };
            log::debug(format_args!("cx.{what} in {} names nothing in its view", found.type_name));
            #[cfg(feature = "testing")]
            if let UiCall::Focus(name) = &call {
                self.note_lost_focus(instance, name);
            }
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // Nothing takes what its tasks hand back from now on: they end, but
        // the `.latest` writes.
        self.tasks.quit(&mut Outcome::default());
        self.tasks.inbox().end();
        // The context goes first, so the parts and models dropped with the
        // runtime tell no one.
        context::end();
        time::settings::forget_batches();
    }
}

/// A part's place in a view, as a bug report names it: `[0 > 2]`.
fn place_text(place: &[usize]) -> String {
    let steps: Vec<String> = place.iter().map(usize::to_string).collect();
    format!("[{}]", steps.join(" > "))
}

/// Names, in the log, the owner and command of a `run` or the component of
/// a `view` that panics, before the panic ends the app.
struct NamedPanic {
    of: &'static str,
    /// The command `run` was running; `None` for a `view`.
    running: Option<&'static str>,
}

impl Drop for NamedPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            match self.running {
                Some(id) => log::info(format_args!("{} panicked in run, running {id}", self.of)),
                None => log::info(format_args!("{} panicked in view", self.of)),
            }
        }
    }
}

/// Says that `item` does not run, since the task that handed it back was
/// canceled. No sender waits to hear of a task's.
fn dropped(item: &Queued) {
    log::debug(format_args!(
        "{} is dropped: the task it comes from was canceled",
        item.command.id()
    ));
}

/// Drops a command that cannot run: its sender hears that no answer comes.
fn drop_unrun(item: Queued, queue: &mut VecDeque<Queued>) {
    tell_sender(item, crate::text::no_answer(), queue);
}

/// Tells the sender of `item`, which did not run, why, if it asked to hear.
fn tell_sender(item: Queued, reason: Text, queue: &mut VecDeque<Queued>) {
    if let Some((sender, then)) = item.then {
        let id = item.command.id();
        let answer = item.chain.making(|| answer(id, None, then, None, Some(reason)));
        queue.push_back(Queued {
            window: item.window,
            reports: true,
            via: Via::Answer(id),
            ..Queued::new(sender, answer, item.chain)
        });
    }
}

/// Why a command that carries a value out of range does not run.
pub(crate) fn out_of_range() -> Text {
    Text::message("dukui-refused-out-of-range")
}

/// The command that tells a `.then` how the command `id` ended.
fn answer(
    id: &'static str,
    returns: Option<&'static str>,
    then: Then,
    reply: Option<Box<dyn std::any::Any>>,
    failed: Option<Text>,
) -> Box<dyn AnyCommand> {
    let result = match failed {
        Some(reason) => Err(reason),
        None => Ok(reply.unwrap_or_else(|| Box::new(()))),
    };
    let result = match result {
        Ok(value) if (*value).type_id() != then.expects => {
            log::bug(format_args!(
                "{id} answers with {}, but the `.then` of its sender expects {}",
                returns.unwrap_or("()"),
                then.expects_name
            ));
            Err(crate::text::no_answer())
        }
        other => other,
    };
    (then.make)(result)
}

/// What a view's tree holds, gathered in one walk.
#[derive(Default)]
struct Walk {
    /// Each part shown, with its place: the child indexes down to it, where
    /// what a dialog or a popover shows counts after the element's children.
    parts: Vec<(PartNode, Vec<usize>)>,
    names: Vec<ElementKey>,
    defers: bool,
    offers: Vec<(Option<ElementKey>, Act, Vec<ModelRoute>)>,
}

impl Walk {
    fn visit(&mut self, node: &Node, routes: &mut Vec<ModelRoute>, place: &mut Vec<usize>) {
        let around = routes.len();
        routes.extend(node.models.iter().copied());
        if let Some(name) = &node.name {
            self.names.push(name.clone());
        }
        self.defers |= crate::deferred::is_deferred(node);
        for act in &node.offers {
            self.offers.push((node.name.clone(), act.clone(), routes.clone()));
        }
        if let Kind::Part(part) = &node.kind {
            self.parts.push((part.clone(), place.clone()));
        }
        for (index, child) in node.children.iter().chain(node.surfaces()).enumerate() {
            place.push(index);
            self.visit(child, routes, place);
            place.pop();
        }
        routes.truncate(around);
    }
}

/// Who runs the commands of a group that is known by its type alone: one
/// `App::on_open` makes, or a test's `run`.
impl Runtime {
    /// Whether the component of the window whose root is `root` runs the
    /// commands of `group`.
    pub(crate) fn runs(&self, root: InstanceId, group: TypeId) -> bool {
        self.roots.get(&root).is_some_and(|window| window.component.group() == group)
    }

    /// The window's component that runs the commands of `group`, in the
    /// window whose root is `root`: the root itself, or in the window of a
    /// document the app's own component, which the root holds.
    fn runner(&self, root: InstanceId, group: TypeId) -> Option<InstanceId> {
        if self.runs(root, group) {
            return Some(root);
        }
        context::desk()?.runner(self.roots.get(&root)?.component.as_any(), group)
    }

    /// The component that runs the commands of `group` in the window the
    /// person used last of those that have one, or of those never used in
    /// the oldest.
    pub(crate) fn runner_in_use(&self, group: TypeId) -> Option<InstanceId> {
        let mut used = self.used.iter().rev().filter_map(|root| self.runner(*root, group));
        used.next().or_else(|| {
            let mut roots: Vec<InstanceId> = self.roots.keys().copied().collect();
            roots.sort_unstable();
            roots.into_iter().find_map(|root| self.runner(root, group))
        })
    }

    /// The app's one model that runs the commands of `group`.
    pub(crate) fn model_running(&self, group: TypeId) -> Option<Address> {
        let model = self.app_models.iter().find(|model| model.group() == group)?;
        Some(Address::Model(model.id()))
    }

    /// Where a command of the group `group` that a test runs goes, as
    /// section 23.2's `run` sends it: the window's component when the group
    /// is its own, or else the app's one model of that group.
    #[cfg(feature = "testing")]
    pub(crate) fn owner_of(&self, root: InstanceId, group: TypeId) -> Option<Address> {
        let window = self.runner(root, group).map(Address::Instance);
        window.or_else(|| self.model_running(group))
    }

    /// Reads `command`, given by its ID, as one of the group that has it,
    /// and says where it goes: to the window's root component, or else to
    /// the app's model of the group.
    #[cfg(all(feature = "testing", any(test, feature = "unstable-dynamic")))]
    pub(crate) fn read_command(
        &mut self,
        root: InstanceId,
        command: &crate::dynamic::Command,
    ) -> Option<(Address, crate::command::Read)> {
        let of_window = reach(&mut self.roots, &self.instances, root, |component| {
            component.read_command(command)
        });
        if let Some(read) = of_window.flatten() {
            return Some((Address::Instance(root), read));
        }
        let mut models = self.app_models.iter();
        models.find_map(|model| Some((Address::Model(model.id()), model.read_command(command)?)))
    }

    /// Sends `to` the command that brings it what the app was opened with,
    /// as `by` asked: the person, or a client or a page in whose chain
    /// another app followed a link. For one of those the chain is the
    /// app's own and carries their mark, with the link as its first
    /// command (section 7.7): the app never takes it for the person's.
    pub(crate) fn send_opened(&mut self, to: Address, command: Box<dyn AnyCommand>, by: Origin) {
        self.note_sent(&Sending {
            to,
            command: &*command,
            by: &by,
            via: Via::App,
            window: self.window_of(to),
            edit: None,
            opened: true,
        });
        self.queue_opened(to, command, by);
    }

    fn queue_opened(&mut self, to: Address, command: Box<dyn AnyCommand>, by: Origin) {
        if by.is_person() {
            let window = self.window_of(to);
            self.queue_new_chain(to, command, by, window);
            return;
        }
        self.send_in(to, command, Arc::new(self.opened_by(by)));
    }

    /// The chain of the app's own in which it takes what `by`, a client or a
    /// page, had another app open with it. It carries their mark, which a
    /// window made of a file they sent begins with too.
    pub(crate) fn opened_by(&self, by: Origin) -> Chain {
        let attributes = Attributes::new().uses(&[uses::LINK_OPEN]).internal();
        let followed = Chain::new(by, uses::LINK_OPEN, &attributes);
        followed.opened(uses::LINK_OPEN, &attributes, self.now())
    }
}

#[cfg(test)]
impl Runtime {
    /// A runtime whose clocks stand, the wall clock at `now`, and whose
    /// generator is seeded.
    pub(crate) fn for_test(now: &str) -> Runtime {
        let now: DateTime = now.parse().expect("a test's instant");
        // No test of the runtime alone reads or writes a file.
        let mut runtime = Runtime::new(Box::new(move || now), Rng::seeded(1), Folders::nowhere());
        runtime.measure_by(|| 0);
        runtime
    }

    pub(crate) fn history_len(&self) -> usize {
        self.history.len()
    }

    pub(crate) fn offers(&self, instance: InstanceId) -> &[Offer] {
        &self.instances[&instance].offers
    }

    pub(crate) fn parts(&self, instance: InstanceId) -> &[InstanceId] {
        &self.instances[&instance].parts
    }

    pub(crate) fn is_alive(&self, instance: InstanceId) -> bool {
        self.instances.contains_key(&instance)
    }

    pub(crate) fn needs_view(&self, instance: InstanceId) -> bool {
        self.instances[&instance].needs_view
    }
}

/// What a test reads of the chains.
#[cfg(feature = "testing")]
impl Runtime {
    /// Lists `chain`, as its first command runs or is refused, or a `start`
    /// begins it.
    fn list_chain(&mut self, chain: &Arc<Chain>) {
        if chain.is_new() {
            self.chains.push(Arc::clone(chain));
        }
    }

    /// Every address opened outside the app.
    pub(crate) fn opened_links(&self) -> &[OpenedLink] {
        &self.opened_links
    }

    /// Every file that was to be shown in its folder.
    #[cfg(feature = "testing")]
    pub(crate) fn shown_in_folders(&self) -> &[FileRef] {
        &self.shown_in_folders
    }

    /// The app's one model of the type `kind`.
    pub(crate) fn app_model_of(&self, kind: TypeId) -> Option<ModelId> {
        self.app_model_ids.get(&kind).copied()
    }

    /// The chains so far, in the order they began.
    pub(crate) fn chains(&self) -> &[Arc<Chain>] {
        &self.chains
    }
}

pub(crate) mod administrator;
#[cfg(test)]
mod asking_tests;
#[cfg(test)]
mod held_tests;
mod looking;
#[cfg(test)]
mod marks_tests;
pub(crate) mod notifications;
mod noting;
mod playing;
mod print;
#[cfg(test)]
mod reach_tests;
mod recording;

use recording::keep_reason;
mod sign_in;
mod stored;
mod terminal_pane;
mod under_bar;
mod verify;

use under_bar::{under_bar, without_bar};
mod subscriptions;
pub(crate) mod takers;
#[cfg(test)]
mod tests;
mod timers;
pub(crate) mod writes;
