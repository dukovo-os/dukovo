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
//!    chain (a client's `uses`, the marks it met), against its `range` (a
//!    value outside it, or NaN, is refused from every sender) and by
//!    `command_state` unless it is internal;
//! 2. the undo step each command and its descendants recorded;
//! 3. the views that changed, by the rebuild rule: the component that ran,
//!    its holders up to the window and every part inside it; and every
//!    component whose last view read a model that changed;
//! 4. focus, reveal and renaming, on the rebuilt views;
//! 5. the frame (from PR 2e on);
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

use std::any::TypeId;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use crate::bar::BarAsk;
use crate::chain::{self, Chain, ConsentRequest, Mark, Met, Refusal, add_mark};
use crate::clipboard::{self, Exchange};
use crate::command::{AnyCommand, ErasedKeyed, Returns, Route};
use crate::component::AnyComponent;
use crate::context;
use crate::cx::{CxCore, TaskSeam, Then, UiCall};
use crate::deferred::{Idiom, SizeClass};
use crate::document::EditKind;
use crate::element::{Act, Kind, Memos, ModelRoute, Node, RunMark};
use crate::emoji::{Pick, Remembered};
use crate::feedback::Feedback;
use crate::global_shortcuts::Shortcuts;
use crate::ids::{Address, InstanceId, ModelId, StepId};
use crate::key::{ElementKey, ModelKey};
use crate::layout::Edge;
use crate::log;
use crate::model::{AnyModel, Model, Shared};
use crate::part::{OnCommand, PartNode, Reach};
use crate::reconcile::{Retained, reconcile};
use crate::rng::Rng;
use crate::subscription::{Delivery, ErasedSubscription, SubscriptionIdentity};
use crate::task::KeyMode;
use crate::task::tasks::{self, Asked, Outcome, Tasks};
use crate::time;
use crate::window::WindowCall;
use crate::window_tree::window_mods::watches_window;
use crate::{Attributes, CommandState, Component, DateTime, Origin, Priority, Text};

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
    history: Vec<UndoStep>,
    /// The steps undone, the last undone last, which redo runs.
    redo: Vec<UndoStep>,
    /// The windows' roots, the one the person used last last: a closing
    /// window's model steps join the last one's history.
    used: Vec<InstanceId>,
    ui: Vec<(InstanceId, UiCall)>,
    /// The `cx.focus` calls that named an element, by the root of the
    /// window they are for, which its host takes after the views show.
    focus_asks: Vec<(InstanceId, InstanceId, ElementKey)>,
    /// The `cx.reveal` calls that named a list, by the root of the window
    /// they are for, with the list's name and the row's key, which its
    /// host takes after the views show.
    reveal_asks: Vec<(InstanceId, InstanceId, ElementKey, ElementKey)>,
    /// The `cx.edit_row` calls, by the root of the window they are for,
    /// with the list's name and the row's key, which its host takes after
    /// the views show.
    edit_asks: Vec<(InstanceId, InstanceId, ElementKey, ElementKey)>,
    /// The `cx.scroll_to` calls, by the root of the window they are for,
    /// with the scroll's name and the edge, which its host takes after the
    /// views show.
    scroll_asks: Vec<(InstanceId, InstanceId, ElementKey, Edge)>,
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
    /// What the windows' components asked of the app's windows, each with
    /// the root of the window it came from, which the app host takes after
    /// the batch.
    window_calls: Vec<(InstanceId, WindowCall)>,
    /// The emoji the person picked lately and their skin tone, for every
    /// window of the app.
    emoji: Remembered,
    /// The sounds and haptics the commands asked for, in order, which the
    /// window host takes after the views show.
    feedback: Vec<Feedback>,
    clock: Box<dyn FnMut() -> DateTime>,
    now: DateTime,
    rng: Rng,
    tasks: Tasks,
    /// The undo step of the group running now, and the tasks its commands
    /// spawned that hold it open.
    step: StepId,
    opening: usize,
    consent: Box<dyn FnMut(&ConsentRequest<'_>) -> bool>,
    /// What copying and pasting reach: the platform's clipboard.
    clipboard: Exchange,
    /// The commands proposed as global shortcuts, and what became of them.
    pub(crate) shortcuts: Shortcuts,
}

/// A window's root component.
struct Root {
    component: Box<dyn AnyComponent>,
    hidden: bool,
    /// One of the window's components was viewed since the window's view
    /// was last taken.
    viewed: bool,
    /// The window's size class and idiom, which its views read.
    class: (SizeClass, Idiom),
    /// The window is hidden, but its views are built in the next batch,
    /// for what they say of the window (section 7.3).
    peek: bool,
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
    needs_view: bool,
    /// The models the last view read.
    reads: Vec<ModelId>,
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
    marks: Vec<Mark>,
}

impl Instance {
    fn new(
        parent: Option<InstanceId>,
        window: InstanceId,
        depth: usize,
        type_name: &'static str,
    ) -> Instance {
        Instance {
            parent,
            window,
            depth,
            reach: None,
            on_command: None,
            type_name,
            needs_view: true,
            reads: Vec::new(),
            retained: None,
            view: None,
            memos: Memos::default(),
            parts: Vec::new(),
            names: Vec::new(),
            defers: false,
            watches_window: false,
            offers: Vec::new(),
            subscriptions: Vec::new(),
            marks: Vec::new(),
        }
    }
}

/// A model the runtime knows.
struct ModelEntry {
    model: Weak<dyn AnyModel>,
    reports_touched: bool,
    subscriptions: Vec<ErasedSubscription>,
    /// Who follows this model's changes, by which of their subscriptions.
    subscribers: Vec<(Address, SubscriptionIdentity)>,
    /// Marks on the whole model.
    marks: Vec<Mark>,
    /// Marks on single keys, in a model that reports them.
    key_marks: HashMap<ModelKey, Vec<Mark>>,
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
    /// The undo step it records into, a task's result's: the step of the
    /// command that spawned the task.
    joins: Option<StepId>,
    /// Which control sent it as the person's edit, so that its step may
    /// merge with the last (section 9.10).
    edit_by: Option<EditBy>,
    /// On the first command of an undo or a redo: what its inverses
    /// record.
    replay: Option<Replay>,
}

/// A step's inverses, each with where it goes.
type Inverses = Vec<(Address, Box<dyn AnyCommand>)>;

/// What an undo or a redo records: its commands' own inverses, the other
/// way's step, named as the step it ran.
struct Replay {
    redo: bool,
    lead: Option<Box<dyn AnyCommand>>,
    edit: Option<EditKind>,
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

/// What names an undo step: the command that began it, and the kind of
/// the text edit it began with, when a text control sent it.
#[derive(Clone, Copy)]
pub(crate) struct StepName<'a> {
    pub(crate) lead: &'a dyn AnyCommand,
    pub(crate) edit: Option<EditKind>,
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

/// The pause that ends a run of a control's steps.
const RUN_PAUSE: std::time::Duration = std::time::Duration::from_secs(1);

/// The run of edits a step of a control's keeps merging: where its
/// commands go, what a later edit must match to go on with it, and when
/// the last came.
struct Run {
    to: Address,
    of: RunOf,
    at: DateTime,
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
            edit_by: None,
            replay: None,
        }
    }
}

/// A change held for a component in a window nobody can see.
struct Held {
    to: Address,
    identity: SubscriptionIdentity,
    chain: Arc<Chain>,
    window: Option<InstanceId>,
    delivery: Delivery,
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
    edit: Option<EditKind>,
    /// The run of a control's edits it holds, while it may merge.
    run: Option<Run>,
}

impl UndoStep {
    /// Whether it is in the history of the window whose root is `root`:
    /// a step made while no window was open is in every window's.
    fn in_window(&self, root: Option<InstanceId>) -> bool {
        root.is_none() || self.window.is_none() || self.window == root
    }
}

/// A command a view offers, with where it goes.
pub(crate) struct Offer {
    pub(crate) name: Option<ElementKey>,
    pub(crate) to: Address,
    pub(crate) command: Rc<dyn AnyCommand>,
}

/// Reaches the component `id`, through its holders, and calls `f` with it.
/// `None` when it is gone or no longer where its holder keeps it.
fn reach<R>(
    roots: &mut HashMap<InstanceId, Root>,
    instances: &HashMap<InstanceId, Instance>,
    id: InstanceId,
    f: impl FnOnce(&mut dyn AnyComponent) -> R,
) -> Option<R> {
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
    Some(f(component))
}

impl Runtime {
    /// A runtime on this thread, whose clock is `clock` and whose IDs and
    /// random numbers come from `rng`.
    pub(crate) fn new(clock: Box<dyn FnMut() -> DateTime>, rng: Rng) -> Runtime {
        context::begin();
        time::settings::forget_batches();
        clipboard::hold(Vec::new());
        let mut clock = clock;
        let now = clock();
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
            history: Vec::new(),
            redo: Vec::new(),
            used: Vec::new(),
            ui: Vec::new(),
            focus_asks: Vec::new(),
            reveal_asks: Vec::new(),
            edit_asks: Vec::new(),
            scroll_asks: Vec::new(),
            announcements: Vec::new(),
            bars: Vec::new(),
            recorded: Vec::new(),
            emoji_asks: Vec::new(),
            window_calls: Vec::new(),
            emoji: Remembered::default(),
            feedback: Vec::new(),
            clock,
            now,
            rng,
            tasks: Tasks::new(),
            step: StepId::new(),
            opening: 0,
            consent: Box::new(chain::no_consent),
            clipboard: Exchange::lacking(),
            shortcuts: Shortcuts::default(),
        }
    }

    /// Has copying and pasting go through `port`, the clipboard of the
    /// platform the app's window is on.
    pub(crate) fn attach_clipboard(&mut self, port: Arc<dyn dukui_platform::Clipboard>) {
        self.clipboard.attach(port);
    }

    /// The person gave real input: a key or button pressed, or the screen
    /// reader's action. Work of the app's own may copy for a second after.
    pub(crate) fn person_input(&mut self) {
        let at = (self.clock)();
        self.clipboard.person_input(at);
    }

    /// The clipboard now holds the kinds `mimes`: every view is built
    /// again, as one that reads `system::clipboard()` must be.
    pub(crate) fn clipboard_changed(&mut self, mimes: Vec<String>) {
        clipboard::hold(mimes);
        self.rebuild_every_view();
    }

    /// Every view is built again at the next frame, as a change of a system
    /// value a view may have read requires.
    pub(crate) fn rebuild_every_view(&mut self) {
        for instance in self.instances.values_mut() {
            instance.needs_view = true;
        }
    }

    /// How long until the app's copy expires, if one will.
    pub(crate) fn clipboard_expires_in(&mut self) -> Option<Duration> {
        let now = (self.clock)();
        self.clipboard.expires_in(now)
    }

    /// How long until the person's local day ends, when a view that reads
    /// `system::today()` is built again.
    pub(crate) fn midnight_in(&mut self) -> Duration {
        time::settings::until_midnight((self.clock)())
    }

    /// Puts `data` on the clipboard for a text control's copy or cut,
    /// which the person's input a moment before must have asked for.
    pub(crate) fn copy_for_control(&mut self, data: clipboard::ClipboardData) {
        let now = (self.clock)();
        self.clipboard.copy_text(data, now);
    }

    /// Asks the clipboard for its text for a text control's paste, which
    /// the person's input a moment before must have asked for; the answer
    /// is read from its pipe off this thread.
    pub(crate) fn paste_for_control(
        &mut self,
    ) -> Result<clipboard::Reading, clipboard::PasteError> {
        let now = (self.clock)();
        self.clipboard.ask_text(now)
    }

    /// The app's clock, which the time a widget's event carries is read
    /// from.
    pub(crate) fn time(&mut self) -> DateTime {
        (self.clock)()
    }

    /// Has what tasks and senders hand back wake the UI thread's loop
    /// through `waker`.
    pub(crate) fn wake_with(&self, waker: dukui_platform::Waker) {
        self.tasks.inbox().set_wake(Box::new(move || waker.wake()));
    }

    /// Makes `model` the app's one model of its type, and starts it.
    pub(crate) fn add_app_model<M: Model>(&mut self, model: M) {
        let (_, cell) = Shared::of_app_value(model);
        self.app_model_ids.insert(TypeId::of::<M>(), cell.id());
        self.register_model(&cell);
        self.app_models.push(cell);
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
            class: (SizeClass::Regular, Idiom::Desk),
            peek: false,
        };
        self.roots.insert(id, root);
        self.instances.insert(id, Instance::new(None, id, 0, std::any::type_name::<C>()));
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
        // Ending its components purges their inverses first, so a step
        // that changed a model and a component keeps the model's part.
        self.end_instance(root);
        self.take_lives();
        for step in self.history.iter_mut().chain(&mut self.redo) {
            if step.window == Some(root)
                && step.inverses.iter().all(|(to, _)| matches!(to, Address::Model(_)))
            {
                step.window = last;
            }
        }
    }

    /// The window whose root is `root` is of `class` and `idiom`: when they
    /// changed and a view has read either, its views are built again.
    pub(crate) fn set_window_class(&mut self, root: InstanceId, class: SizeClass, idiom: Idiom) {
        let Some(found) = self.roots.get_mut(&root) else { return };
        if std::mem::replace(&mut found.class, (class, idiom)) == (class, idiom)
            || !crate::system::window_class_read()
        {
            return;
        }
        for instance in self.instances.values_mut() {
            if instance.window == root {
                instance.needs_view = true;
            }
        }
    }

    /// The person used the window whose root is `root`, which a closed
    /// window's model steps join next.
    pub(crate) fn window_used(&mut self, root: InstanceId) {
        self.used.retain(|used| *used != root);
        self.used.push(root);
    }

    /// Hides or shows the window whose root is `root`. Shown again, its
    /// held changes run first in the next batch, then its views.
    pub(crate) fn set_hidden(&mut self, root: InstanceId, hidden: bool) {
        if let Some(window) = self.roots.get_mut(&root) {
            window.hidden = hidden;
        }
        if !hidden && let Some(held) = self.held.remove(&root) {
            let group = held.into_iter().filter_map(|held| self.held_command(held)).collect();
            self.input.push_front(group);
        }
    }

    /// Sends `command` to `to` in a new chain begun by `origin`.
    pub(crate) fn send(&mut self, to: Address, command: Box<dyn AnyCommand>, origin: Origin) {
        let window = self.window_of(to);
        self.queue_new_chain(to, command, origin, window);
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
        Some(self.with_parts(view))
    }

    /// `node` with the views of the parts in it put in their places.
    fn with_parts(&self, node: &Rc<Node>) -> Rc<Node> {
        if let Kind::Part(part) = &node.kind {
            let shown = self.instances.get(&part.id).and_then(|found| found.view.as_ref());
            let mut placed = Node::clone(node);
            placed.children = shown.map(|view| self.with_parts(view)).into_iter().collect();
            return Rc::new(placed);
        }
        let children: Vec<Rc<Node>> =
            node.children.iter().map(|child| self.with_parts(child)).collect();
        if children.iter().zip(&node.children).all(|(new, old)| Rc::ptr_eq(new, old)) {
            return Rc::clone(node);
        }
        Rc::new(Node { children, ..Node::clone(node) })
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
        let chain = Arc::new(Chain::new(origin, command.id(), &command.attributes()));
        let queued = Queued { window: Some(root), edit_by, ..Queued::new(to, command, chain) };
        self.input.push_back(vec![queued]);
    }

    /// What `command_state` answers now for `act`, held by the element at
    /// `path` of `view`, the window view of `root`: asked of where
    /// [`Runtime::send_act`] would send it. A command nothing receives any
    /// more, and an internal one, which `command_state` is never asked of,
    /// can run.
    pub(crate) fn act_state(
        &mut self,
        root: InstanceId,
        view: &Node,
        path: &[usize],
        act: &Act,
    ) -> CommandState {
        if act.command.attributes().internal {
            return CommandState::available();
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
        let mut node = view;
        let mut owner = root;
        let mut routes: Vec<ModelRoute> = node.models.clone();
        for &index in path {
            if let Kind::Part(part) = &node.kind {
                owner = part.id;
                routes.clear();
            }
            node = node.children.get(index)?;
            routes.extend(node.models.iter().copied());
        }
        let type_name = self.type_name(Address::Instance(owner));
        self.route(act, &routes, type_name, owner)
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
        context::start_reads();
        let named = NamedPanic { of, running: None };
        let looked = reach(&mut self.roots, &self.instances, instance, |component| {
            look(component.as_any_mut())
        });
        drop(named);
        let reads = context::stop_reads();
        if let Some(found) = self.instances.get_mut(&instance) {
            for read in reads {
                if !found.reads.contains(&read) {
                    found.reads.push(read);
                }
            }
        }
        looked
    }

    /// Sends the command of the `index`th offer of `instance`'s view, as a
    /// control of that window does, in a new chain begun by `origin`.
    pub(crate) fn send_offer(&mut self, instance: InstanceId, index: usize, origin: Origin) {
        let Some(found) = self.instances.get(&instance) else { return };
        let Some(offer) = found.offers.get(index) else { return };
        let (to, command, window) = (offer.to, offer.command.clone_command(), found.window);
        self.queue_new_chain(to, command, origin, Some(window));
    }

    fn queue_new_chain(
        &mut self,
        to: Address,
        command: Box<dyn AnyCommand>,
        origin: Origin,
        window: Option<InstanceId>,
    ) {
        let chain = Arc::new(Chain::new(origin, command.id(), &command.attributes()));
        self.input.push_back(vec![Queued { window, ..Queued::new(to, command, chain) }]);
    }

    /// The elements `cx.focus` named in the window whose root is `root`,
    /// the last last: each by the component whose view names it.
    pub(crate) fn take_focus_asks(&mut self, root: InstanceId) -> Vec<(InstanceId, ElementKey)> {
        let (asked, kept) = std::mem::take(&mut self.focus_asks)
            .into_iter()
            .partition(|(window, ..)| *window == root);
        self.focus_asks = kept;
        asked.into_iter().map(|(_, instance, name)| (instance, name)).collect()
    }

    /// What the windows' components asked of the app's windows since this
    /// was last asked, in order, each with the root of the window it came
    /// from.
    pub(crate) fn take_window_calls(&mut self) -> Vec<(InstanceId, WindowCall)> {
        std::mem::take(&mut self.window_calls)
    }

    /// The root of the window the person used last, if one is open.
    pub(crate) fn used_last(&self) -> Option<InstanceId> {
        self.used.last().copied()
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
    pub(crate) fn remembered_emoji(&mut self) -> &mut Remembered {
        &mut self.emoji
    }

    /// The lists `cx.reveal` named in the window whose root is `root`,
    /// each with the key of the row to scroll to, the last ask last: each
    /// by the component whose view names it.
    pub(crate) fn take_reveal_asks(
        &mut self,
        root: InstanceId,
    ) -> Vec<(InstanceId, ElementKey, ElementKey)> {
        let (asked, kept) = std::mem::take(&mut self.reveal_asks)
            .into_iter()
            .partition(|(window, ..)| *window == root);
        self.reveal_asks = kept;
        asked.into_iter().map(|(_, instance, list, key)| (instance, list, key)).collect()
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

    /// Whether a `cx.reveal` or a `cx.scroll_to` waits for the next layout
    /// of the window whose root is `root`.
    pub(crate) fn scrolls_asked(&self, root: InstanceId) -> bool {
        self.reveal_asks.iter().any(|(window, ..)| *window == root)
            || self.scroll_asks.iter().any(|(window, ..)| *window == root)
    }

    /// The scrolls and lists `cx.scroll_to` named in the window whose root
    /// is `root`, each with the edge to scroll to, the last ask last: each
    /// by the component whose view names it.
    pub(crate) fn take_scroll_asks(
        &mut self,
        root: InstanceId,
    ) -> Vec<(InstanceId, ElementKey, Edge)> {
        let (asked, kept) = std::mem::take(&mut self.scroll_asks)
            .into_iter()
            .partition(|(window, ..)| *window == root);
        self.scroll_asks = kept;
        asked.into_iter().map(|(_, instance, name, edge)| (instance, name, edge)).collect()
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
            .rposition(|step| !step.inverses.is_empty() && step.in_window(Some(root)))?;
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
    /// order.
    pub(crate) fn take_announcements(&mut self, root: InstanceId) -> Vec<Text> {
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
        let mut owners = vec![root];
        let mut models: Vec<ModelId> = view.models.iter().map(|route| route.id).collect();
        let mut node = view;
        for &index in path {
            if let Kind::Part(part) = &node.kind {
                owners.push(part.id);
            }
            let Some(child) = node.children.get(index) else { break };
            node = child;
            models.extend(node.models.iter().map(|route| route.id));
        }
        let mut found = Vec::new();
        for &owner in owners.iter().rev() {
            let keyed =
                reach(&mut self.roots, &self.instances, owner, |component| component.keyed());
            found
                .extend(keyed.into_iter().flatten().map(|keyed| (Address::Instance(owner), keyed)));
        }
        let app = self.app_models.iter().map(|model| model.id());
        let mut seen = Vec::new();
        for id in models.into_iter().rev().chain(app.collect::<Vec<_>>()) {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            if let Some(model) = self.model(id) {
                found.extend(model.keyed().into_iter().map(|keyed| (Address::Model(id), keyed)));
            }
        }
        found
    }

    /// Undoes the last step of the window whose root is `root`, or of any
    /// window when none: its inverses run in the reverse of the order
    /// recorded, as one step of the person's, and what they record is the
    /// redo step.
    pub(crate) fn undo(&mut self, root: Option<InstanceId>) -> Undone {
        self.replay(root, false)
    }

    /// Redoes the step undone last in the window whose root is `root`.
    pub(crate) fn redo(&mut self, root: Option<InstanceId>) -> Undone {
        self.replay(root, true)
    }

    /// What names each of the window's steps, the next to undo (or redo,
    /// when `redo`) first.
    pub(crate) fn steps(&self, root: Option<InstanceId>, redo: bool) -> Vec<StepName<'_>> {
        let stack = if redo { &self.redo } else { &self.history };
        stack
            .iter()
            .rev()
            .filter(|step| !step.inverses.is_empty() && step.in_window(root))
            .filter_map(|step| Some(StepName { lead: step.lead.as_deref()?, edit: step.edit }))
            .collect()
    }

    /// Whether the window's next undo (or redo) can run now: unavailable
    /// with the reason when an inverse cannot run yet, or when there is
    /// nothing to undo. An inverse refused as gone leaves it available,
    /// since pressing it drops that step (section 9.10).
    pub(crate) fn undo_state(&mut self, root: Option<InstanceId>, redo: bool) -> CommandState {
        let Some((_, inverses)) = self.next_step(root, redo) else {
            return CommandState::unavailable(crate::text::nothing_to_undo(redo));
        };
        let refused = inverses
            .iter()
            .filter_map(|(to, command)| self.state_at(*to, &**command))
            .find(|state| !state.is_available() && !state.is_gone());
        refused.unwrap_or_else(CommandState::available)
    }

    /// Where the window's next step to undo (or redo) is, with copies of
    /// its inverses. A step that holds nothing yet, waiting on its tasks,
    /// is passed over, so a slow job never holds up the history.
    fn next_step(&self, root: Option<InstanceId>, redo: bool) -> Option<(usize, Inverses)> {
        let stack = if redo { &self.redo } else { &self.history };
        let at =
            stack.iter().rposition(|step| !step.inverses.is_empty() && step.in_window(root))?;
        let inverses =
            stack[at].inverses.iter().map(|(to, command)| (*to, command.clone_command())).collect();
        Some((at, inverses))
    }

    fn replay(&mut self, root: Option<InstanceId>, redo: bool) -> Undone {
        let Some((at, inverses)) = self.next_step(root, redo) else { return Undone::Nothing };
        let states: Vec<CommandState> = inverses
            .iter()
            .filter_map(|(to, command)| self.state_at(*to, &**command))
            .filter(|state| !state.is_available())
            .collect();
        let stack = if redo { &mut self.redo } else { &mut self.history };
        if let Some(gone) = states.iter().find(|state| state.is_gone()) {
            let step = stack.remove(at);
            let reason = gone.reason().cloned().unwrap_or_else(crate::text::no_answer);
            return Undone::Gone { lead: step.lead, edit: step.edit, reason };
        }
        if let Some(refused) = states.into_iter().next() {
            return Undone::Refused(refused);
        }
        let step = stack.remove(at);
        // The history changed under any run of edits: the next edit is a
        // step of its own.
        self.end_run();
        let chain = Arc::new(Chain::new(
            Origin::Person,
            if redo { "redo" } else { "undo" },
            &Attributes::new(),
        ));
        let mut group: Vec<Queued> = step
            .inverses
            .into_iter()
            .rev()
            .map(|(to, command)| Queued {
                window: step.window,
                undo: true,
                ..Queued::new(to, command, Arc::clone(&chain))
            })
            .collect();
        if let Some(first) = group.first_mut() {
            first.replay = Some(Replay { redo, lead: step.lead, edit: step.edit });
        }
        self.input.push_back(group);
        Undone::Ran
    }

    /// The focus moved in a window, which ends a run of edits (section
    /// 9.10): the next edit is a step of its own.
    pub(crate) fn end_run(&mut self) {
        for step in &mut self.history {
            step.run = None;
        }
    }

    /// Runs one batch. Returns whether it ran a command: one sent, or a
    /// task's result.
    pub(crate) fn run_batch(&mut self) -> bool {
        self.now = (self.clock)();
        if time::settings::begin_batch(self.now) {
            self.rebuild_every_view();
        }
        self.clipboard.expire(self.now);
        self.recorded.clear();
        let mut arrived = Outcome::default();
        self.tasks.arrived(&mut arrived);
        self.deliver(arrived);
        let ran = !self.input.is_empty();
        while let Some(mut group) = self.input.pop_front() {
            let Some(first) = group.first_mut() else { continue };
            let (window, undo, edit_by) = (first.window, first.undo, first.edit_by.take());
            let replay = first.replay.take();
            // A task's result leads a group of its own, which records into
            // the step of the command that spawned the task.
            let joins = first.joins;
            // What `record` compares the step with; an undo or a result
            // records no step of its own.
            let lead =
                (!undo && joins.is_none()).then(|| (first.to, first.command.clone_command()));
            self.step = joins.unwrap_or_else(StepId::new);
            self.opening = 0;
            let mut queue: VecDeque<Queued> = group.into();
            let mut step = Vec::new();
            while let Some(item) = queue.pop_front() {
                self.process(item, &mut queue, &mut step);
            }
            match joins {
                Some(joins) => {
                    self.join_step(joins, step);
                    // The result has run: its task holds the step no more.
                    self.release_step(joins);
                }
                None => {
                    if let Some(lead) = lead {
                        self.record(window, step, lead, edit_by);
                    } else if let Some(replay) = replay {
                        self.replayed(window, step, replay);
                    }
                }
            }
        }
        self.views();
        self.check_parts_shown_once();
        self.apply_ui();
        // Step 5, the frame, is PR 2e's; step 6 runs here.
        for item in std::mem::take(&mut self.later) {
            self.input.push_back(vec![item]);
        }
        let mut started = Outcome::default();
        self.tasks.start_spawned(&mut started);
        self.deliver(started);
        ran
    }

    /// Queues what tasks handed back, each command a group of its own, and
    /// lets go of the undo steps tasks no longer hold.
    fn deliver(&mut self, outcome: Outcome) {
        for delivery in outcome.deliveries {
            let tasks::Delivery { owner, command, chain, priority, joins } = delivery;
            let window = self.window_of(owner);
            self.input.push_back(vec![Queued {
                window,
                reports: true,
                priority,
                joins,
                ..Queued::new(owner, command, chain)
            }]);
        }
        for step in outcome.released {
            self.release_step(step);
        }
        for owner in outcome.refreshed {
            if let Address::Instance(instance) = owner {
                self.ran(instance);
            }
        }
        for ask in outcome.asks {
            let attributes = crate::outbound::attributes_of(ask.identifier);
            let refusal = self.marks_refusal(&ask.chain, "dukui::outbound", &attributes);
            // A task that stopped waiting has nothing to hear.
            let _ = ask.answer.send(refusal);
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
        }
    }

    /// The step `id` in the undo or the redo history: a task an undo or
    /// a redo spawned records into the other way's step.
    fn step_mut(&mut self, id: StepId) -> Option<&mut UndoStep> {
        self.history.iter_mut().chain(self.redo.iter_mut()).find(|found| found.id == id)
    }

    /// Ends every task but `.latest` ones, which then run past the pools'
    /// caps: the app quits once none is left (section 7.6). The window
    /// that names a write still waiting after three seconds is PR 5a's.
    pub(crate) fn quit(&mut self) {
        let mut outcome = Outcome::default();
        self.tasks.quit(&mut outcome);
        self.deliver(outcome);
    }

    /// Whether commands wait for the next batch: `run_apart`'s, and what
    /// tasks and senders handed back.
    pub(crate) fn has_input(&self) -> bool {
        !self.input.is_empty() || !self.later.is_empty()
    }

    /// Tasks not yet ended.
    pub(crate) fn tasks_left(&self) -> usize {
        self.tasks.len()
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
            if self.tasks.len() == 0 {
                return;
            }
            assert!(self.tasks.inbox().wait_until(deadline), "a task is still running after 10 s");
        }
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
        // still open keep it, empty, for their results; `release_step`
        // drops it if none records anything.
        let opening = std::mem::take(&mut self.opening);
        let changes_nothing =
            matches!(step.as_slice(), [(to, inverse)] if *to == lead.0 && inverse.same(&*lead.1));
        if step.is_empty() && opening == 0 {
            // A command that records nothing never ends a run.
            return;
        }
        // Only an edit that changed the one place it was sent to merges, so
        // that no other change leaves the history with it.
        let one_place = matches!(step.as_slice(), [(to, _)] if *to == lead.0);
        let before = self.history.len();
        let merges =
            edit_by.is_some() && one_place && opening == 0 && !lead.1.attributes().no_merge;
        let merged = merges
            && match &edit_by {
                Some(EditBy::Text { control, mark }) => {
                    !mark.starts_new_step
                        && self.merge_text(window, &lead, (*control, mark.whole), &mut step)
                }
                _ => self.merge(window, &lead),
            };
        if merged {
            // A merge that took the step away leaves nothing to undo.
            let kept = self.history.len() == before;
            let id = self.history.last().filter(|_| kept).map(|top| top.id);
            self.recorded.push((window, id));
            return;
        }
        let inverses = if changes_nothing { Vec::new() } else { step };
        if inverses.is_empty() && opening == 0 {
            return;
        }
        self.redo.clear();
        let (of, edit) = match edit_by {
            Some(EditBy::Text { control, mark }) => (RunOf::Text(control), Some(mark.kind)),
            _ => (RunOf::Value(lead.1.clone_command()), None),
        };
        let run = (merges && !inverses.is_empty()).then(|| Run { to: lead.0, of, at: self.now });
        self.history.push(UndoStep {
            id: self.step,
            window,
            inverses,
            open: opening,
            lead: Some(lead.1),
            edit,
            run,
        });
        self.recorded.push((window, Some(self.step)));
    }

    /// The last step, when its run of edits may go on with a command sent
    /// to `to` from `window` now: one no task holds open, whose run went
    /// to the same place within a second.
    fn run_going_on(&mut self, window: Option<InstanceId>, to: Address) -> Option<&mut UndoStep> {
        let now = self.now;
        let top = self.history.last_mut()?;
        let run = top.run.as_ref()?;
        let goes_on =
            top.window == window && top.open == 0 && run.to == to && now.since(run.at) < RUN_PAUSE;
        goes_on.then_some(top)
    }

    /// Merges the step `lead` began into the last step, when that one's
    /// value control's run of edits goes on: the same command but for its
    /// value. The merged step keeps its first inverse, and goes when that
    /// inverse would set the value `lead` set. Returns whether it merged.
    fn merge(&mut self, window: Option<InstanceId>, lead: &(Address, Box<dyn AnyCommand>)) -> bool {
        let now = self.now;
        let Some(top) = self.run_going_on(window, lead.0) else { return false };
        let Some(Run { of: RunOf::Value(last), at, .. }) = &mut top.run else { return false };
        if !last.same_but_value(&*lead.1) {
            return false;
        }
        *last = lead.1.clone_command();
        *at = now;
        let back = matches!(top.inverses.as_slice(), [(to, first)] if *to == lead.0 && first.same(&*lead.1));
        if back {
            self.history.pop();
        }
        self.redo.clear();
        true
    }

    /// Merges `step`, the inverses of an edit the text control `control`
    /// sent as `lead`, into the last step, when that one holds the same
    /// control's run of typing. A control that sends its whole value, as a
    /// field does, keeps the run's first inverse alone, which undoes all
    /// of it, and the step goes when that inverse would set the value
    /// `lead` set (section 9.10). An editor's inverses each undo their own
    /// splice of the text, so every one is kept, in order, and undo runs
    /// them last first. Returns whether it merged.
    fn merge_text(
        &mut self,
        window: Option<InstanceId>,
        lead: &(Address, Box<dyn AnyCommand>),
        (control, whole): (u64, bool),
        step: &mut Vec<(Address, Box<dyn AnyCommand>)>,
    ) -> bool {
        let now = self.now;
        let to = lead.0;
        let Some(top) = self.run_going_on(window, to) else { return false };
        let Some(run) = &mut top.run else { return false };
        if !matches!(run.of, RunOf::Text(sent) if sent == control) {
            return false;
        }
        run.at = now;
        if whole {
            let back = matches!(
                top.inverses.as_slice(),
                [(at, first)] if *at == to && first.same(&*lead.1)
            );
            if back {
                self.history.pop();
            }
        } else {
            top.inverses.append(step);
        }
        self.redo.clear();
        true
    }

    /// Records what an undo or a redo's inverses recorded as the other
    /// way's step, named as the step that ran.
    fn replayed(
        &mut self,
        window: Option<InstanceId>,
        step: Vec<(Address, Box<dyn AnyCommand>)>,
        replay: Replay,
    ) {
        self.recorded.push((window, None));
        // Tasks the inverses spawned keep the step, empty, for their
        // results, as `record` does.
        let opening = std::mem::take(&mut self.opening);
        if step.is_empty() && opening == 0 {
            return;
        }
        let made = UndoStep {
            id: self.step,
            window,
            inverses: step,
            open: opening,
            lead: replay.lead,
            edit: replay.edit,
            run: None,
        };
        if replay.redo {
            self.history.push(made);
        } else {
            self.redo.push(made);
        }
    }

    /// Records `inverses` into `step`, the step of the command that spawned
    /// the task whose result's group recorded them.
    fn join_step(&mut self, step: StepId, inverses: Vec<(Address, Box<dyn AnyCommand>)>) {
        match self.step_mut(step) {
            Some(found) => found.inverses.extend(inverses),
            None if inverses.is_empty() => {}
            None => log::debug(format_args!(
                "a task's result recorded undo for a step already undone; it is dropped"
            )),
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
        core.clipboard.recent_input = self.clipboard.recent_input(self.now);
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

    fn type_name(&self, to: Address) -> &'static str {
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
            return;
        }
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
                    }
                    return;
                }
            },
            Address::Model(model) => {
                if self.model(model).is_none() {
                    log::debug(format_args!("{id} is dropped: the model it was sent to has ended"));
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
        match item.to {
            Address::Model(model) => item.chain.note_model(model),
            Address::Instance(instance) => item.chain.note_instance(instance),
        }
        let attributes = item.command.attributes();
        if let Some(refusal) = item
            .chain
            .refusal(&attributes)
            .or_else(|| self.marks_refusal(&item.chain, id, &attributes))
        {
            item.chain.fail();
            refuse(item, refusal.reason(), queue);
            return;
        }
        if !item.command.in_range() {
            refuse(item, Text::message("dukui-refused-out-of-range"), queue);
            return;
        }
        if !attributes.internal {
            match self.command_state(&item) {
                Some(state) if state.is_available() => {}
                Some(state) => {
                    let reason = state.reason().cloned().unwrap_or_else(crate::text::no_answer);
                    refuse(item, reason, queue);
                    return;
                }
                None => {
                    log::debug(format_args!(
                        "{id} is dropped: its part is no longer where its holder keeps it"
                    ));
                    return;
                }
            }
        }
        self.run(item, id, queue, step);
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
        for read in context::stop_reads() {
            item.chain.note_model(read);
        }
        state
    }

    fn run(
        &mut self,
        item: Queued,
        id: &'static str,
        queue: &mut VecDeque<Queued>,
        step: &mut Vec<(Address, Box<dyn AnyCommand>)>,
    ) {
        let Queued {
            to, command, chain, window, undo, then, priority, reports, after_report, ..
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
        let Some((core, reads)) = self.call_run(to, id, command, &chain, priority, reported) else {
            log::debug(format_args!(
                "{id} is dropped: its part is no longer where its holder keeps it"
            ));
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
            ui,
            tasks,
            cancels,
            progress,
            feedback,
            clipboard: calls,
            shortcuts: proposals,
            ..
        } = core;
        self.rng = rng;
        self.feedback.extend(feedback);
        self.clipboard.serve(calls, self.now);
        self.shortcuts.propose(proposals);
        for read in reads {
            chain.note_model(read);
        }
        match to {
            Address::Instance(instance) => chain.note_instance(instance),
            Address::Model(model) => chain.note_model(model),
        }
        if let Some(returns) = returns
            && reply.is_none()
            && failed.is_none()
        {
            log::bug(format_args!(
                "{id} returns {}, but its run neither replied nor failed",
                returns.name()
            ));
        }
        match &failed {
            None if view && !inverses.is_empty() => log::debug(format_args!(
                "{id} is a view command, which records no undo; its inverses are dropped"
            )),
            None => step.extend(inverses.into_iter().map(|inverse| (to, inverse))),
            Some(reason) if then.is_none() => log::info(format_args!("{id} failed: {reason:?}")),
            Some(_) => {}
        }
        if !progress.is_empty() {
            log::debug(format_args!(
                "{id} reported progress, which a script's or a client's call hears (PR 23b)"
            ));
        }
        // Its tasks start after the frame; while their results are coming,
        // they hold the step this command records into (section 9.10):
        // an undo's or a redo's, the other way's step.
        let holds = (!view).then_some(self.step);
        self.take_tasks(to, &chain, task_priority, holds, tasks::in_order(tasks, cancels));
        if chain.is_outside() && failed.is_none() {
            self.mark(to, &chain, id, &touched, touched_all);
        }

        let next = |to, command| Queued {
            window,
            // What an undo forwards is part of the undo.
            undo,
            after_report: reported,
            priority,
            ..Queued::new(to, command, Arc::clone(&chain))
        };
        for outgoing in outgoing {
            let then = outgoing.then.map(|then| (to, then));
            queue.push_back(Queued { then, ..next(outgoing.to, outgoing.command) });
        }
        for command in apart {
            let chain = Arc::new(Chain::new(Origin::App, command.id(), &command.attributes()));
            self.later.push(Queued::new(to, command, chain));
        }
        if let Address::Model(model) = to {
            self.model_changed(model, &touched, touched_all, &chain, window, undo, queue);
        }
        if let Some((sender, then)) = then {
            let answer = answer(id, returns.map(Returns::name), then, reply, failed.clone());
            queue.push_back(Queued { undo: false, reports: true, ..next(sender, answer) });
        }
        if let (Some(hear), Some(heard), None) = (on_command, heard, &failed)
            && let Some(answer) = hear(&*heard)
            && let Address::Instance(instance) = to
            && let Some(holder) = self.instances.get(&instance).and_then(|found| found.parent)
        {
            queue.push_back(next(Address::Instance(holder), answer));
        }
        self.after_run(to, ui);
    }

    /// Calls `to`'s `run` with `command`, noting the models it reads; a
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
    ) -> Option<(CxCore, Vec<ModelId>)> {
        let _named = NamedPanic { of: self.type_name(to), running: Some(id) };
        let mut core = self.core(to, Arc::clone(chain), priority).running(&*command);
        core.clipboard.reports = reports;
        context::start_reads();
        let core = match to {
            Address::Instance(instance) => {
                reach(&mut self.roots, &self.instances, instance, |component| {
                    component.run(command, core)
                })
            }
            Address::Model(model) => self.model(model).map(|model| model.run(command, core)),
        };
        let reads = context::stop_reads();
        core.map(|core| (core, reads))
    }

    /// Takes a command's spawns and cancels, in the order asked.
    fn take_tasks(
        &mut self,
        to: Address,
        chain: &Arc<Chain>,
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
                    self.tasks.add(to, Arc::clone(chain), priority, holds, task);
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
    /// and the models and parts made or dropped.
    fn after_run(&mut self, to: Address, ui: Vec<UiCall>) {
        match to {
            Address::Instance(instance) => {
                self.hold_ui(instance, ui);
                self.ran(instance);
                if self.window_of(to).is_some_and(|window| self.is_hidden(window)) {
                    self.read_subscriptions(to);
                }
            }
            Address::Model(_) => self.read_subscriptions(to),
        }
        self.take_lives();
    }

    // Chains and marks.

    /// Why `chain` may not reach a command declaring `attributes`' `uses`:
    /// a chain of the app's own that met a mark whose first command did
    /// not declare an identifier the command uses is held for the marks'
    /// card, and fails when the card is not allowed.
    fn marks_refusal(
        &mut self,
        chain: &Chain,
        command: &'static str,
        attributes: &Attributes,
    ) -> Option<Refusal> {
        // Only the app's own chains meet marks; a client's or a page's is
        // held to its first command's `uses` (section 8.4).
        if *chain.origin() != Origin::App {
            return None;
        }
        for &identifier in attributes.uses.iter().filter(|identifier| chain::guarded(identifier)) {
            let met = chain.met();
            let mut holding = Vec::new();
            self.visit_marks(&met, &mut |mark| {
                if mark.holds(identifier, chain) {
                    holding.push(mark.clone());
                }
            });
            if holding.is_empty() {
                continue;
            }
            let request = ConsentRequest { identifier, command, marks: &holding };
            let allowed = (self.consent)(&request);
            log::info(format_args!(
                "{} reaches {} after {} mark(s) of {:?}: {}",
                request.command,
                request.identifier,
                request.marks.len(),
                request
                    .marks
                    .iter()
                    .map(|mark| (&mark.origin, mark.first, mark.command, mark.at))
                    .collect::<Vec<_>>(),
                if allowed { "allowed" } else { "not allowed" }
            ));
            if !allowed {
                return Some(Refusal::Marked(identifier));
            }
            self.visit_marks(&met, &mut |mark| {
                if mark.holds(identifier, chain) {
                    mark.allow(identifier);
                }
            });
        }
        None
    }

    /// Calls `visit` with each mark a chain met.
    fn visit_marks(&mut self, met: &Met, visit: &mut dyn FnMut(&mut Mark)) {
        match met {
            Met::Named(named) => {
                // A named key meets its own marks and its model's whole
                // ones (a keyless model's, or `touched_all`'s), each once.
                let mut whole = HashSet::new();
                for (model, key) in named {
                    let Some(entry) = self.models.get_mut(model) else { continue };
                    if whole.insert(*model) {
                        entry.marks.iter_mut().for_each(&mut *visit);
                    }
                    if let Some(marks) = entry.key_marks.get_mut(key) {
                        marks.iter_mut().for_each(&mut *visit);
                    }
                }
            }
            Met::Read { models, instances } => {
                for model in models {
                    if let Some(entry) = self.models.get_mut(model) {
                        entry
                            .marks
                            .iter_mut()
                            .chain(entry.key_marks.values_mut().flatten())
                            .for_each(&mut *visit);
                    }
                }
                // A component's mark covers its parts: a chain that ran in
                // a part meets its holders' marks.
                let mut seen = HashSet::new();
                for &instance in instances {
                    let mut at = Some(instance);
                    while let Some(id) = at
                        && seen.insert(id)
                        && let Some(found) = self.instances.get_mut(&id)
                    {
                        found.marks.iter_mut().for_each(&mut *visit);
                        at = found.parent;
                    }
                }
            }
        }
    }

    /// Marks what a client's or a page's command `command` changed: each
    /// key it touched in a model that reports keys, a model without keys
    /// whole, a component with its parts whole.
    fn mark(
        &mut self,
        to: Address,
        chain: &Chain,
        command: &'static str,
        touched: &[ModelKey],
        touched_all: bool,
    ) {
        let mark = chain.mark(command, self.now);
        match to {
            Address::Model(model) => {
                let Some(entry) = self.models.get_mut(&model) else { return };
                if entry.reports_touched && !touched_all {
                    for key in touched {
                        add_mark(entry.key_marks.entry(key.clone()).or_default(), mark.clone());
                    }
                } else {
                    add_mark(&mut entry.marks, mark);
                }
            }
            Address::Instance(instance) => {
                if let Some(found) = self.instances.get_mut(&instance) {
                    add_mark(&mut found.marks, mark);
                }
            }
        }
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
        let all = touched_all || touched.is_empty();
        // Taken out while the subscribers hear the change, which no
        // subscription's `make` can reach, and put back after.
        let subscribers = self
            .models
            .get_mut(&model)
            .map_or_else(Vec::new, |entry| std::mem::take(&mut entry.subscribers));
        for instance in self.instances.values_mut() {
            if instance.reads.contains(&model) {
                instance.needs_view = true;
            }
        }
        for (subscriber, identity) in &subscribers {
            let (subscriber, identity) = (*subscriber, identity);
            let subscriber_window = self.window_of(subscriber);
            let delivery = Delivery {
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
                            delivery,
                        },
                    );
                }
                _ => {
                    if let Some(command) = self.make(subscriber, identity, &delivery) {
                        queue.push_back(Queued {
                            window,
                            reports: true,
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

    /// The command `subscriber`'s subscription `identity` makes for
    /// `delivery`, with the subscription's latest `make`.
    fn make(
        &self,
        subscriber: Address,
        identity: &SubscriptionIdentity,
        delivery: &Delivery,
    ) -> Option<Box<dyn AnyCommand>> {
        let subscriptions = match subscriber {
            Address::Instance(instance) => &self.instances.get(&instance)?.subscriptions,
            Address::Model(model) => &self.models.get(&model)?.subscriptions,
        };
        let subscription =
            subscriptions.iter().find(|subscription| subscription.identity == *identity)?;
        (subscription.make)(delivery)
    }

    /// Holds a change for a window nobody can see, merged with what it
    /// holds already for the same subscriber, subscription and origin.
    fn hold(&mut self, window: InstanceId, held: Held) {
        let list = self.held.entry(window).or_default();
        let same = list.iter_mut().find(|kept| {
            kept.to == held.to
                && kept.identity == held.identity
                && kept.chain.origin() == held.chain.origin()
                && kept.delivery.own == held.delivery.own
                && kept.delivery.undo == held.delivery.undo
        });
        match same {
            Some(kept) => kept.delivery.merge(held.delivery),
            None => list.push(held),
        }
    }

    fn held_command(&self, held: Held) -> Option<Queued> {
        let command = self.make(held.to, &held.identity, &held.delivery)?;
        Some(Queued {
            window: held.window,
            reports: true,
            ..Queued::new(held.to, command, held.chain)
        })
    }

    /// Runs what `window` holds, before a command reaches it.
    fn deliver_held(
        &mut self,
        window: InstanceId,
        queue: &mut VecDeque<Queued>,
        step: &mut Vec<(Address, Box<dyn AnyCommand>)>,
    ) {
        for held in self.held.remove(&window).unwrap_or_default() {
            if let Some(item) = self.held_command(held) {
                self.process(item, queue, step);
            }
        }
    }

    // Subscriptions.

    /// Reads `owner`'s subscriptions again, starts the new ones and stops
    /// those that are gone; one that stays keeps running with its new
    /// `make`.
    fn read_subscriptions(&mut self, owner: Address) {
        let new = match owner {
            Address::Instance(instance) => {
                reach(&mut self.roots, &self.instances, instance, |component| {
                    component.subscriptions()
                })
            }
            Address::Model(model) => self.model(model).map(|model| model.subscriptions()),
        };
        let Some(new) = new else { return };
        let old = match owner {
            Address::Instance(instance) => {
                self.instances.get_mut(&instance).map(|found| &mut found.subscriptions)
            }
            Address::Model(model) => {
                self.models.get_mut(&model).map(|entry| &mut entry.subscriptions)
            }
        };
        let Some(old) = old else { return };
        let old = std::mem::replace(old, new.clone());
        for subscription in &new {
            if !old.iter().any(|kept| kept.identity == subscription.identity) {
                match self.models.get_mut(&subscription.identity.source) {
                    Some(source) => source.subscribers.push((owner, subscription.identity.clone())),
                    None => log::debug(format_args!(
                        "{} follows a model that has ended",
                        self.type_name(owner)
                    )),
                }
            }
        }
        for subscription in &old {
            if !new.iter().any(|kept| kept.identity == subscription.identity) {
                self.unsubscribe(owner, &subscription.identity);
            }
        }
    }

    fn unsubscribe(&mut self, owner: Address, identity: &SubscriptionIdentity) {
        if let Some(source) = self.models.get_mut(&identity.source) {
            source
                .subscribers
                .retain(|(subscriber, kept)| !(*subscriber == owner && kept == identity));
        }
    }

    // Lives.

    fn register_model(&mut self, model: &Rc<dyn AnyModel>) {
        let id = model.id();
        self.models.insert(
            id,
            ModelEntry {
                model: Rc::downgrade(model),
                reports_touched: model.reports_touched(),
                subscriptions: Vec::new(),
                subscribers: Vec::new(),
                marks: Vec::new(),
                key_marks: HashMap::new(),
            },
        );
        let core = self.core(Address::Model(id), Arc::new(Chain::of_app("start")), None);
        let core = model.start(core);
        self.started(Address::Model(id), core);
        self.read_subscriptions(Address::Model(id));
    }

    fn start_instance(&mut self, id: InstanceId) {
        let core = self.core(Address::Instance(id), Arc::new(Chain::of_app("start")), None);
        if let Some(core) =
            reach(&mut self.roots, &self.instances, id, |component| component.start(core))
        {
            self.started(Address::Instance(id), core);
        }
        // The models `start` made, which its subscriptions may name.
        self.take_lives();
        self.read_subscriptions(Address::Instance(id));
    }

    /// Takes what a `start` asked for: its commands run in a batch of their
    /// own, in its chain of the app's own.
    fn started(&mut self, me: Address, core: CxCore) {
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
            ..
        } = core;
        self.rng = rng;
        self.shortcuts.propose(shortcuts);
        self.feedback.extend(feedback);
        // `start`'s tasks start at once, beside the first frame.
        let mut outcome = Outcome::default();
        for asked in tasks::in_order(tasks, cancels) {
            match asked {
                Asked::Spawn(task) => {
                    let id = self.tasks.add(me, Arc::clone(&chain), priority, None, task);
                    self.tasks.start_now(id, &mut outcome);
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
                ..Queued::new(outgoing.to, outgoing.command, Arc::clone(&chain))
            })
            .collect();
        if !group.is_empty() {
            self.input.push_back(group);
        }
        for command in apart {
            let chain = Arc::new(Chain::new(Origin::App, command.id(), &command.attributes()));
            self.later.push(Queued::new(me, command, chain));
        }
        if let Address::Instance(instance) = me {
            self.hold_ui(instance, ui);
        }
    }

    /// Holds the window calls `instance` made for the batch's end. What it
    /// asked of the app's windows no longer needs it: a part that opened a
    /// window and ended in the same batch has its window open.
    fn hold_ui(&mut self, instance: InstanceId, ui: Vec<UiCall>) {
        let window = self.window_of(Address::Instance(instance));
        for call in ui {
            match (call, window) {
                (UiCall::Window(call), Some(window)) => self.window_calls.push((window, call)),
                (call, _) => self.ui.push((instance, call)),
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
                }
                self.end_instance(part);
            }
        }
    }

    /// A model's end: its subscriptions stop, its undo steps leave every
    /// history, and commands on their way to it are dropped as they come.
    fn end_model(&mut self, model: ModelId) {
        let Some(entry) = self.models.remove(&model) else { return };
        for subscription in entry.subscriptions {
            self.unsubscribe(Address::Model(model), &subscription.identity);
        }
        self.purge(Address::Model(model));
        let mut outcome = Outcome::default();
        self.tasks.owner_ended(Address::Model(model), &mut outcome);
        self.deliver(outcome);
    }

    /// A component's end, as [`end_model`](Runtime::end_model) says.
    fn end_instance(&mut self, instance: InstanceId) {
        let Some(found) = self.instances.remove(&instance) else { return };
        for subscription in found.subscriptions {
            self.unsubscribe(Address::Instance(instance), &subscription.identity);
        }
        self.purge(Address::Instance(instance));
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
            step.inverses.retain(|(to, _)| *to != gone);
        }
        self.history.retain(|step| !step.inverses.is_empty() || step.open > 0);
        self.redo.retain(|step| !step.inverses.is_empty() || step.open > 0);
    }

    // Step 3: views.

    /// The rebuild rule after a command of `instance`: it, its holders up
    /// to the window, and every part inside it.
    fn ran(&mut self, instance: InstanceId) {
        let mut at = Some(instance);
        while let Some(id) = at
            && let Some(found) = self.instances.get_mut(&id)
        {
            found.needs_view = true;
            at = found.parent;
        }
        // Every part inside it, down the parts each last view showed.
        let mut inside =
            self.instances.get(&instance).map_or_else(Vec::new, |found| found.parts.clone());
        while let Some(id) = inside.pop() {
            if let Some(found) = self.instances.get_mut(&id) {
                found.needs_view = true;
                inside.extend(found.parts.iter().copied());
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
        let (type_name, depth, window) = (found.type_name, found.depth, found.window);
        if let Some(root) = self.roots.get(&window) {
            crate::system::enter_window(root.class.0, root.class.1);
        }
        context::set_memos(Some(std::mem::take(&mut found.memos)));
        context::start_reads();
        let named = NamedPanic { of: type_name, running: None };
        let node = reach(&mut self.roots, &self.instances, id, |component| component.view());
        drop(named);
        let reads = context::stop_reads();
        let mut memos = context::set_memos(None).unwrap_or_default();
        memos.finish();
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
            let PartNode { id: part_id, type_name: part_type, reach, on_command } = part;
            let found = self.instances.entry(part_id).or_insert_with(|| {
                new_parts.push(part_id);
                Instance::new(Some(id), window, depth + 1, part_type)
            });
            found.parent = Some(id);
            found.window = window;
            found.depth = depth + 1;
            found.reach = Some(reach);
            found.on_command = on_command;
        }
        if let Some(found) = self.instances.get_mut(&id) {
            found.parts = shown.into_iter().map(|(part, _)| part).collect();
            found.names = walk.names;
            found.defers = walk.defers;
            found.offers = offers;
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
    /// to the one the nearest `.model(&handle)` names.
    fn route(
        &self,
        act: &Act,
        routes: &[ModelRoute],
        type_name: &str,
        id: InstanceId,
    ) -> Option<Address> {
        match act.route {
            Route::Own => Some(Address::Instance(id)),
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
    /// and the answer, `None`, comes at once.
    fn take_pick(&mut self, window: InstanceId, pick: Pick) {
        let mut asked_from_outside = false;
        if *pick.chain().origin() == Origin::App {
            let met = pick.chain().met();
            self.visit_marks(&met, &mut |mark| {
                asked_from_outside |= matches!(mark.origin, Origin::Client(_) | Origin::Page(_));
            });
        }
        if asked_from_outside {
            log::info(format_args!(
                "cx.pick_emoji in a chain of the app's own that met a mark of a client or a \
                 page does not open the picker; it is answered with None"
            ));
            let (to, command) = pick.answer(None);
            self.send(to, command, Origin::App);
        } else {
            self.emoji_asks.push((window, pick));
        }
    }

    fn apply_ui(&mut self) {
        let calls = std::mem::take(&mut self.ui);
        for (instance, call) in calls {
            let Some(found) = self.instances.get(&instance) else { continue };
            if self.is_hidden(found.window) {
                // It applies when the window shows, to the view it shows.
                self.ui.push((instance, call));
                continue;
            }
            if let UiCall::Announce(text) = call {
                self.announcements.push((found.window, text));
                continue;
            }
            if let UiCall::Bar(ask) = call {
                let mut ask = ask;
                if ask.undo {
                    ask.step = self.recorded_in(found.window);
                }
                if ask.undo && ask.step.is_none() {
                    log::debug(format_args!(
                        "cx.offer_undo({:?}) came from a command that recorded no undo step, \
                         so the bar is not shown",
                        ask.text
                    ));
                    continue;
                }
                self.bars.push((found.window, ask));
                continue;
            }
            if let UiCall::PickEmoji(pick) = call {
                let window = found.window;
                self.take_pick(window, pick);
                continue;
            }
            let Some(name) = call.name() else { continue };
            if found.names.contains(name) || found.defers {
                match call {
                    UiCall::Focus(name) => self.focus_asks.push((found.window, instance, name)),
                    UiCall::Reveal { list, key } => {
                        self.reveal_asks.push((found.window, instance, list, key));
                    }
                    UiCall::ScrollTo { name, edge } => {
                        self.scroll_asks.push((found.window, instance, name, edge));
                    }
                    UiCall::EditRow { list, key } => {
                        self.edit_asks.push((found.window, instance, list, key));
                    }
                    UiCall::Announce(_)
                    | UiCall::PickEmoji(_)
                    | UiCall::Bar(_)
                    | UiCall::Window(_) => {}
                }
                continue;
            }
            let what = match &call {
                UiCall::Focus(name) => format!("focus({name:?})"),
                UiCall::Reveal { list, key } => format!("reveal({list:?}, {key:?})"),
                UiCall::ScrollTo { name, edge } => format!("scroll_to({name:?}, {edge:?})"),
                UiCall::EditRow { list, key } => format!("edit_row({list:?}, {key:?})"),
                UiCall::Announce(_) | UiCall::PickEmoji(_) | UiCall::Bar(_) | UiCall::Window(_) => {
                    continue;
                }
            };
            log::debug(format_args!("cx.{what} in {} names nothing in its view", found.type_name));
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // The context goes first, so the parts and models dropped with the
        // runtime tell no one.
        context::end();
        time::settings::forget_batches();
    }
}

/// Refuses a command: it never reaches `run`, and its sender hears why.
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

fn refuse(item: Queued, reason: Text, queue: &mut VecDeque<Queued>) {
    let id = item.command.id();
    log::debug(format_args!("{id} is refused: {reason:?}"));
    if let Some((sender, then)) = item.then {
        let answer = answer(id, None, then, None, Some(reason));
        queue.push_back(Queued {
            window: item.window,
            reports: true,
            ..Queued::new(sender, answer, item.chain)
        });
    }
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
    /// Each part shown, with its place: the child indexes down to it.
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
        for (index, child) in node.children.iter().enumerate() {
            place.push(index);
            self.visit(child, routes, place);
            place.pop();
        }
        routes.truncate(around);
    }
}

/// What `TestApp` asks of the runtime beside what the window host does.
#[cfg(feature = "testing")]
impl Runtime {
    /// Where a command of the group `group` that a test runs goes, as
    /// section 23.2's `run` sends it: the window's root component when the
    /// group is its own, or else the app's one model of that group.
    pub(crate) fn owner_of(&self, root: InstanceId, group: TypeId) -> Option<Address> {
        if self.roots.get(&root).is_some_and(|window| window.component.group() == group) {
            return Some(Address::Instance(root));
        }
        let model = self.app_models.iter().find(|model| model.group() == group)?;
        Some(Address::Model(model.id()))
    }
}

#[cfg(test)]
impl Runtime {
    /// A runtime whose clock stands at `now` and whose generator is seeded.
    pub(crate) fn for_test(now: &str) -> Runtime {
        let now: DateTime = now.parse().expect("a test's instant");
        Runtime::new(Box::new(move || now), Rng::seeded(1))
    }

    pub(crate) fn set_consent(
        &mut self,
        consent: impl FnMut(&ConsentRequest<'_>) -> bool + 'static,
    ) {
        self.consent = Box::new(consent);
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

    pub(crate) fn marks_on(&self, to: Address) -> Vec<Mark> {
        match to {
            Address::Instance(instance) => self.instances[&instance].marks.clone(),
            Address::Model(model) => {
                let entry = &self.models[&model];
                entry.marks.iter().chain(entry.key_marks.values().flatten()).cloned().collect()
            }
        }
    }
}

#[cfg(test)]
mod tests;
