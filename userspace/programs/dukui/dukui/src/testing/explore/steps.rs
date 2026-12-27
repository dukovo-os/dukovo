// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What can be done in the app now, and doing it: the commands its view
//! holds, the actions the screen reader is offered, keys, typing and
//! gestures, and a client's commands.
//!
//! Every list is made in the order of the view or of the reader's tree,
//! and every map is ordered, so a seed gives the same steps on every
//! machine.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use reading::tree::{Action as Offered, Node, State};

use super::super::TestApp;
use super::super::service::Answer;
use super::Explore;
use super::checks::{Came, Failure};
use super::client::{self, Folder, Ids};
use crate::access::{Action, Role};
use crate::dynamic;
use crate::element::Act;
use crate::keymap::{PALETTE, spelled, style};
use crate::rng::Rng;
use crate::standard::Standard;
use crate::testing::found::{ROLES, as_read, reader_role};
use crate::testing::input::{Chord, chord};
use crate::testing::voice::held_by;
use crate::{Commands, Origin, PermissionState};

/// The client that sends a run's commands.
const CLIENT: &str = "Explore";

/// Words typed into fields and given as a client's text.
pub(super) const WORDS: [&str; 8] = ["", "a", "Plans", "two words", "Ünïcode ☂", "42", " ", "x\ty"];

/// Keys a person presses whatever the app's shortcuts are.
const KEYS: [&str; 10] = [
    "Enter",
    "Escape",
    "Tab",
    "Up",
    "Down",
    "Delete",
    "Ctrl+Z",
    "Ctrl+Shift+Z",
    "Ctrl+A",
    "Ctrl+N",
];

/// Names one thing a random run does.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Step {
    /// Sends the `nth` command with the ID `command` that the window's view
    /// holds, as its control, menu entry or offer does.
    Offer {
        /// The command's ID.
        command: String,
        /// Which of the commands with that ID, in the view's order.
        nth: usize,
    },
    /// Has the screen reader do `action` on the `nth` element of `role`
    /// named `name`.
    Perform {
        /// The element's role.
        role: Role,
        /// Its whole name.
        name: String,
        /// Which of the elements of that role and name, in reading order.
        nth: usize,
        /// What is asked of it.
        action: Action,
    },
    /// Clicks the only element of `role` named `name` twice.
    DoubleClick {
        /// The element's role.
        role: Role,
        /// Its whole name.
        name: String,
    },
    /// Holds a finger on the only element of `role` named `name`.
    LongPress {
        /// The element's role.
        role: Role,
        /// Its whole name.
        name: String,
    },
    /// Presses the chords, as [`TestApp::press`] does.
    Press(String),
    /// Types the text where the focus is.
    Type(String),
    /// Sends a command as a client does, by its ID and encoded arguments.
    Client {
        /// The command's ID.
        id: String,
        /// Its arguments in DukUI's encoding.
        args: Vec<u8>,
    },
    /// Asks a query as a client does, by its ID and arguments in JSON.
    Query {
        /// The query's ID.
        id: String,
        /// Its arguments, an object.
        args: String,
    },
    /// Answers the card that shows as the person could.
    Answer(Answer),
    /// Turns to the `n`th open window.
    Window(usize),
}

/// A command the window's view holds: its act, its place among those of
/// its ID, and the reader's number of the element that holds it.
pub(super) struct Held {
    pub(super) path: Vec<usize>,
    pub(super) act: Act,
    pub(super) nth: usize,
    node: Option<u32>,
}

/// Every command the window's view holds, in the view's order.
pub(super) fn held(app: &TestApp) -> Vec<Held> {
    let shown = app.engine().host.shown();
    let Some(view) = shown.view() else { return Vec::new() };
    let mut found = Vec::new();
    held_by(view, &mut Vec::new(), &mut found);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    found
        .into_iter()
        .map(|(path, act)| {
            let count = counts.entry(act.command.id()).or_default();
            let nth = *count;
            *count += 1;
            let node = shown.tree().node(&path).and_then(|node| node.access_id);
            Held { path, act, nth, node }
        })
        .collect()
}

fn open_windows(app: &TestApp) -> usize {
    app.engine().host.windows().len()
}

/// Whether a modal dialog stands over the window the run drives.
fn under_dialog(app: &TestApp) -> bool {
    app.reader_window() != app.engine().window()
}

/// The reader's nodes of the window the person is in, in reading order, as
/// the last step left it: each step settles, so no frame is due.
pub(super) fn nodes(app: &TestApp) -> Vec<(u32, usize, &Node)> {
    let tree = app.tree();
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut walk: Vec<(u32, usize)> = tree.root().into_iter().map(|root| (root.id, 0)).collect();
    while let Some((id, depth)) = walk.pop() {
        let Some(node) = tree.node(id).filter(|_| seen.insert(id)) else { continue };
        found.push((id, depth, node));
        walk.extend(node.children.iter().rev().map(|child| (*child, depth + 1)));
    }
    found
}

/// Does `step` in `app`, and says whether it could: a replayed step whose
/// element or command is gone does nothing.
pub(super) fn perform(app: &mut TestApp, step: &Step) -> Result<bool, Failure> {
    let done = match step {
        Step::Offer { command, nth } => offer(app, command, *nth),
        Step::Perform { role, name, nth, action } => act_on(app, *role, name, *nth, action),
        Step::DoubleClick { role, name } => only(app, *role, name)
            .then(|| {
                app.double_click(*role, name);
            })
            .is_some(),
        Step::LongPress { role, name } => only(app, *role, name)
            .then(|| {
                app.long_press(*role, name);
            })
            .is_some(),
        Step::Press(keys) => {
            app.press(keys);
            true
        }
        Step::Type(text) => {
            app.type_text(text);
            true
        }
        Step::Client { id, args } => send(app, &dynamic::Command::new(id.as_str(), args.clone()))?,
        Step::Query { id, args } => {
            // What the client is answered is not judged: a query may fail.
            app.mcp_call(id, serde_json::from_str(args).unwrap_or_default());
            true
        }
        Step::Answer(answer) => {
            app.card().is_some() && {
                app.answer_card(*answer);
                true
            }
        }
        Step::Window(n) => {
            *n < open_windows(app) && {
                app.window(*n);
                true
            }
        }
    };
    if done && app.is_running() {
        answer(app);
    }
    Ok(done)
}

/// Settles the app and answers what the step opened and only the person
/// closes.
fn answer(app: &mut TestApp) {
    app.settle();
    if app.permission_question().is_some() {
        app.answer_permission(PermissionState::Granted);
    }
    if matches!(
        app.open_dialog(),
        Some(crate::chain::DialogKind::FileChooser | crate::chain::DialogKind::FolderChooser)
    ) {
        app.cancel_file_chooser();
    }
    if app.open_dialog() == Some(crate::chain::DialogKind::Print) {
        app.answer_print(crate::print::PrintOutcome::Canceled);
    }
}

fn offer(app: &mut TestApp, command: &str, nth: usize) -> bool {
    let found =
        held(app).into_iter().find(|held| held.act.command.id() == command && held.nth == nth);
    let Some(held) = found else { return false };
    let engine = app.engine_mut();
    let root = engine.host.shown().root();
    let Some(view) = engine.host.shown().view().cloned() else { return false };
    let runtime = engine.host.runtime_mut();
    if !runtime.act_state(root, &view, &held.path, &held.act).is_available() {
        return false;
    }
    runtime.send_act(root, &view, &held.path, &held.act, Origin::Person);
    true
}

fn matching<'a>(app: &'a TestApp, role: Role, name: &str) -> Vec<(u32, &'a Node)> {
    let wanted = reader_role(role);
    nodes(app)
        .into_iter()
        .filter(|(_, _, node)| node.role == wanted && as_read(&node.name) == name)
        .map(|(id, _, node)| (id, node))
        .collect()
}

fn only(app: &TestApp, role: Role, name: &str) -> bool {
    matching(app, role, name).len() == 1
}

fn act_on(app: &mut TestApp, role: Role, name: &str, nth: usize, action: &Action) -> bool {
    let Some((id, node)) = matching(app, role, name).into_iter().nth(nth) else { return false };
    let needed = match action {
        Action::Default => Some(Offered::Press),
        Action::Increment => Some(Offered::Increment),
        Action::Decrement => Some(Offered::Decrement),
        Action::SetValue(_) => Some(Offered::SetValue),
        Action::Expand => Some(Offered::Expand),
        Action::Collapse => Some(Offered::Collapse),
        Action::ShowMenu => Some(Offered::ShowMenu),
        _ => None,
    };
    if node.is(State::Disabled) || needed.is_some_and(|needed| !node.actions.contains(&needed)) {
        return false;
    }
    app.ask(id, name, action.clone());
    true
}

/// Sends `command` as a client, and holds the app to what it said of it
/// before: an available command runs and an unavailable one is refused.
fn send(app: &mut TestApp, command: &dynamic::Command) -> Result<bool, Failure> {
    let Ok(state) = app.dynamic_state(command) else { return Ok(false) };
    let sent = app.send_dynamic(command, Origin::client(CLIENT));
    match (state.is_available(), sent) {
        (true, Err(dynamic::SendError::Refused(why))) => Err(Failure::new(
            "refused",
            format!("command_state said {} is available, and it was refused: {why}", command.id()),
        )),
        (false, Ok(())) => Err(Failure::new(
            "ran",
            format!("command_state said {} is unavailable, and it ran", command.id()),
        )),
        _ => Ok(true),
    }
}

/// Chooses a run's steps from its seed, among what can be done now.
pub(super) struct Chooser {
    rng: Rng,
    folder: Folder,
    /// The IDs seen in commands, which a client's arguments name.
    ids: Ids,
    /// The number of the last command heard from the runtime's record.
    heard: u64,
}

impl Chooser {
    pub(super) fn new(seed: u64) -> Chooser {
        Chooser { rng: Rng::seeded(seed), folder: Folder::read(), ids: Ids::default(), heard: 0 }
    }

    /// Fails for an ID in `skip` that no command of the app has.
    pub(super) fn check_skipped(&self, skip: &[String]) -> Result<(), Failure> {
        match skip
            .iter()
            .find(|id| !self.folder.has(id) && *id != PALETTE && Standard::from_id(id).is_none())
        {
            Some(id) => Err(Failure::new(
                "skip",
                format!("`.skip({id:?})` names no command in the app's commands folder"),
            )),
            None => Ok(()),
        }
    }

    /// Forgets how far the runtime's record was heard, as a restarted app
    /// begins a new one.
    pub(super) fn restarted(&mut self) {
        self.heard = 0;
    }

    /// Reads the commands that came since the last call, and notes the IDs
    /// they name.
    pub(super) fn hear(&mut self, app: &mut TestApp) -> Vec<Came> {
        let came = Came::since(app, &mut self.heard);
        for came in &came {
            self.ids.note(&came.written);
        }
        came
    }

    /// A number below `n`, which is not 0.
    fn below(&mut self, n: usize) -> usize {
        // A remainder below `n` fits in a `usize`.
        (self.rng.next_u64() % n as u64) as usize
    }

    fn pick<T>(&mut self, mut from: Vec<T>) -> Option<T> {
        if from.is_empty() {
            return None;
        }
        let at = self.below(from.len());
        Some(from.swap_remove(at))
    }

    /// The next step, or none when nothing can be done.
    pub(super) fn choose(&mut self, app: &mut TestApp, explore: &Explore) -> Option<Step> {
        // A card is answered before anything else, so none pile up.
        if app.card().is_some() {
            let allows = self.below(2) == 0;
            return Some(Step::Answer(if allows { Answer::Allow } else { Answer::Deny }));
        }
        let held = held(app);
        for held in &held {
            self.ids.note(&format!("{:?}", held.act.command));
        }
        self.hear(app);
        let client = self.below(100) < explore.client as usize;
        let step = if client { self.client_step(app, explore) } else { None };
        if step.is_some() {
            return step;
        }
        let windows = open_windows(app);
        if windows > 1 && self.below(10) == 0 {
            return Some(Step::Window(self.below(windows)));
        }
        let (skipped, offers) = if under_dialog(app) {
            (BTreeSet::new(), Vec::new())
        } else {
            Chooser::offers(app, held, explore)
        };
        let labels = self.standard_labels(app, &explore.skip);
        let (performs, gestures, typing) = self.elements(app, &skipped, &labels);
        let keys = self.keys(explore, windows);
        let mut kinds = [(offers, 35), (performs, 30), (keys, 15), (typing, 12), (gestures, 8)];
        let total: usize =
            kinds.iter().filter(|(steps, _)| !steps.is_empty()).map(|(_, weight)| weight).sum();
        if total == 0 {
            return None;
        }
        let mut at = self.below(total);
        for (steps, weight) in &mut kinds {
            if steps.is_empty() {
                continue;
            }
            if at < *weight {
                return self.pick(std::mem::take(steps));
            }
            at -= *weight;
        }
        None
    }

    /// The commands the view holds that can run now, and the reader's
    /// numbers of the elements that send a skipped one.
    fn offers(app: &mut TestApp, held: Vec<Held>, explore: &Explore) -> (BTreeSet<u32>, Vec<Step>) {
        let mut skipped = BTreeSet::new();
        let mut offers = Vec::new();
        let engine = app.engine_mut();
        let root = engine.host.shown().root();
        let Some(view) = engine.host.shown().view().cloned() else { return (skipped, offers) };
        for held in held {
            let command = held.act.command.id();
            if explore.skip.iter().any(|id| id == command) {
                skipped.extend(held.node);
                continue;
            }
            let runtime = engine.host.runtime_mut();
            if runtime.act_state(root, &view, &held.path, &held.act).is_available() {
                offers.push(Step::Offer { command: command.to_owned(), nth: held.nth });
            }
        }
        (skipped, offers)
    }

    /// The reader's actions and the gestures on the window's elements, and
    /// what can be typed where the focus is.
    fn elements(
        &mut self,
        app: &mut TestApp,
        skipped: &BTreeSet<u32>,
        labels: &[String],
    ) -> (Vec<Step>, Vec<Step>, Vec<Step>) {
        let focus = app.tree().focus().map(|node| node.id);
        let nodes = nodes(app);
        // An open menu covers the window, so a finger reaches nothing in it.
        let menu = reader_role(Role::Menu);
        let covered = nodes.iter().any(|(_, _, node)| node.role == menu);
        let mut seen: BTreeMap<(usize, String), usize> = BTreeMap::new();
        let mut performs = Vec::new();
        let mut gestures = Vec::new();
        let mut typing = Vec::new();
        for (id, _, node) in &nodes {
            let Some(at) = ROLES.iter().position(|(_, read)| *read == node.role) else { continue };
            let (role, name) = (ROLES[at].0, as_read(&node.name));
            let count = seen.entry((at, name.clone())).or_default();
            let nth = *count;
            *count += 1;
            if node.is(State::Disabled) {
                continue;
            }
            if focus == Some(*id) && node.actions.contains(&Offered::SetSelection) {
                typing.extend(
                    WORDS
                        .iter()
                        .filter(|word| !word.is_empty())
                        .map(|word| Step::Type((*word).to_owned())),
                );
            }
            if skipped.contains(id) || (role == Role::MenuItem && labels.contains(&name)) {
                continue;
            }
            let perform = |action| Step::Perform { role, name: name.clone(), nth, action };
            for offered in &node.actions {
                match offered {
                    Offered::Press => performs.push(perform(Action::Default)),
                    Offered::Increment => performs.push(perform(Action::Increment)),
                    Offered::Decrement => performs.push(perform(Action::Decrement)),
                    Offered::Expand => performs.push(perform(Action::Expand)),
                    Offered::Collapse => performs.push(perform(Action::Collapse)),
                    Offered::ShowMenu => gestures.push(perform(Action::ShowMenu)),
                    Offered::SetValue => {
                        if let Some(range) = node.range {
                            // A whole number of eighths of the range.
                            let part = self.below(9) as f64 / 8.0;
                            let value = range.min + (range.max - range.min) * part;
                            performs.push(perform(Action::SetValue(value)));
                        }
                    }
                    _ => {}
                }
            }
            let item = matches!(role, Role::ListItem | Role::TreeItem | Role::Row);
            if item && node.at.is_some() {
                gestures.push(Step::DoubleClick { role, name: name.clone() });
                gestures.push(Step::LongPress { role, name: name.clone() });
            }
        }
        // A gesture names an element, so only an element alone in its name
        // takes one.
        gestures.retain(|step| match step {
            Step::DoubleClick { .. } | Step::LongPress { .. } if covered => false,
            Step::DoubleClick { role, name } | Step::LongPress { role, name } => {
                let at = ROLES.iter().position(|(ours, _)| ours == role);
                at.and_then(|at| seen.get(&(at, name.clone()))) == Some(&1)
            }
            _ => true,
        });
        (performs, gestures, typing)
    }

    /// The keys to press: the usual ones and the app's shortcuts, without
    /// those of a skipped command.
    fn keys(&mut self, explore: &Explore, windows: usize) -> Vec<Step> {
        let mut keys: BTreeSet<&str> = KEYS.into_iter().collect();
        keys.extend(self.folder.shortcuts());
        if !explore.skip.iter().any(|id| id == PALETTE) {
            keys.insert("Ctrl+Shift+P");
        }
        if windows > 1 {
            keys.insert("Ctrl+W");
        }
        if windows < explore.windows {
            keys.insert("Ctrl+Shift+N");
        }
        let skipped = self.skipped_keys(&explore.skip);
        keys.into_iter()
            .filter(|key| chord(key).is_none_or(|chord| !skipped.contains(&chord)))
            .map(|key| Step::Press(key.to_owned()))
            .collect()
    }

    /// The standard command `id` names or its command handles.
    fn standard_for(&self, id: &str) -> Option<Standard> {
        let handled = self.folder.standard_of(id).and_then(|name| {
            Standard::all().iter().find(|standard| format!("{standard:?}") == name)
        });
        handled.copied().or_else(|| Standard::from_id(id))
    }

    /// What the menus call the standard commands of `skip`.
    fn standard_labels(&self, app: &TestApp, skip: &[String]) -> Vec<String> {
        let env = app.engine().host.shown().tree().env();
        let standards = skip.iter().filter_map(|id| self.standard_for(id));
        standards.map(|standard| as_read(&env.label(&standard))).collect()
    }

    /// The chords that reach a command of `skip`: its own, and those the
    /// desktop style gives the standard command it is or handles.
    fn skipped_keys(&self, skip: &[String]) -> Vec<Chord> {
        let mut keys = Vec::new();
        for id in skip {
            keys.extend(self.folder.keys_of(id).iter().filter_map(|key| chord(key)));
            let standard = self.standard_for(id);
            let styled = match standard {
                Some(standard) => style().get(standard.id()),
                None => style().get(id),
            };
            let styled = styled.into_iter().flatten();
            keys.extend(styled.filter_map(|sequence| chord(&spelled(sequence))));
        }
        keys
    }

    /// A command a client could send, mostly one the app says is available,
    /// and now and then one it says is not.
    fn client_step(&mut self, app: &mut TestApp, explore: &Explore) -> Option<Step> {
        if let Some((id, args)) = client::query(&self.folder, app, &mut self.rng, &explore.skip) {
            return Some(Step::Query { id, args });
        }
        self.ids.learn(&self.folder, app);
        let mut ids = self.folder.scriptable(app);
        ids.retain(|id| !explore.skip.contains(id));
        for _ in 0..4 {
            let id = self.pick(ids.clone())?;
            let args = client::arguments(&self.folder, &id, &self.ids, &mut self.rng)?;
            let command = dynamic::Command::new(id.as_str(), args.clone());
            let Ok(state) = app.dynamic_state(&command) else { continue };
            if state.is_available() || self.below(8) == 0 {
                return Some(Step::Client { id, args });
            }
        }
        None
    }
}
