// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What assistive services do with a window, as a test reads it (sections
//! 17.4 and 17.7 of the design): [`TestApp::announcements`] lists what the
//! screen reader was given to say, [`TestApp::scan_order`] what a switch
//! scan visits, and [`TestApp::say`] runs what voice control would run for
//! some words.
//!
//! Voice control matches the words against the names and values the
//! screen reader reads and against the labels and keywords of the commands
//! the window holds, then runs the one command it finds as any sender's
//! command runs: through `command_state`. When a scan or a spoken name
//! leads somewhere unexpected, compare it with the tree `check_accessibility`
//! reads.

use reading::tree::Role as Reader;

use super::TestApp;
use super::found::{ROLES, as_read};
use crate::Origin;
use crate::access::{Politeness, Role};
use crate::element::{Act, Kind, Node};

/// Holds one thing the screen reader was given to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announcement {
    /// The words, as a person reads them.
    pub text: String,
    /// Whether the reader waits for what it is saying, or interrupts it.
    pub politeness: Politeness,
}

/// Describes one stop of a switch scan: a group the highlight passes over, or a
/// control it can choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanStop {
    /// What the group or the control is.
    pub role: Role,
    /// Its name, as a person reads it: empty for a group with none.
    pub name: String,
    /// Whether this is a group, which the scan visits before the controls
    /// in it.
    pub group: bool,
}

/// The roles a scan visits as groups: the containers a person tells apart
/// by name.
const GROUPS: [Reader; 14] = [
    Reader::Group,
    Reader::Toolbar,
    Reader::Pane,
    Reader::Navigation,
    Reader::MenuBar,
    Reader::Menu,
    Reader::StatusBar,
    Reader::Dialog,
    Reader::AlertDialog,
    Reader::RadioGroup,
    Reader::Tabs,
    Reader::List,
    Reader::Table,
    Reader::Tree,
];

/// The words voice control ignores before a name: "click Save".
const VERBS: [&str; 4] = ["click ", "press ", "choose ", "tap "];

/// A command the window holds that voice control can name.
struct Spoken {
    path: Vec<usize>,
    act: Act,
    /// The words that name it, lower case: its label, the name and value
    /// the screen reader reads for its control, and its keywords.
    exact: Vec<String>,
    /// The name the screen reader reads, lower case: a name that holds
    /// more words than are said still matches.
    name: String,
}

impl TestApp {
    /// What the screen reader was given to say, in order: each reason a
    /// key's command could not run and each `cx.announce`, with how soon
    /// the reader says it (section 17.4).
    pub fn announcements(&mut self) -> Vec<Announcement> {
        self.start();
        self.show();
        self.engine()
            .host
            .shown()
            .tree()
            .said()
            .iter()
            .map(|(text, politeness)| Announcement { text: as_read(text), politeness: *politeness })
            .collect()
    }

    /// What the reader heard of them in the window the person is in, as it
    /// came to the reader.
    pub(crate) fn heard(&self) -> Vec<&str> {
        let heard = self.engine().host.platform().heard(self.reader_window());
        heard.iter().map(|say| say.text.as_str()).collect()
    }

    /// The stops a switch scan visits, in order: each group that holds a
    /// control, then the controls in it, in the focus order (section
    /// 17.7).
    pub fn scan_order(&mut self) -> Vec<ScanStop> {
        let reachable = self.reachable_numbers();
        let tree = self.reader();
        let mut stops = Vec::new();
        if let Some(root) = tree.root() {
            for child in &root.children {
                scan(tree, *child, &reachable, &mut stops);
            }
        }
        stops
    }

    /// Runs what voice control runs for `words`: the command whose label,
    /// keyword, name or value they are, as any sender's command is run,
    /// through `command_state`. "Click" or "press" before the name is
    /// left out.
    ///
    /// # Panics
    ///
    /// When no command or several match, naming them, and when
    /// `command_state` refuses the command, with its reason.
    pub fn say(&mut self, words: &str) {
        self.start();
        self.show();
        let said = spoken_words(words);
        let found = self.matching(&said);
        let [one] = found.as_slice() else {
            let names: Vec<&str> = found.iter().map(|spoken| spoken.act.command.id()).collect();
            if names.is_empty() {
                panic!("voice control finds nothing named {words:?} in the window");
            }
            panic!(
                "voice control finds {} things named {words:?}: {}",
                names.len(),
                names.join(", ")
            );
        };
        let engine = self.engine_mut();
        let root = engine.host.shown().root();
        let view = engine.host.shown().view().expect("the window shows a view").clone();
        let state = engine.host.runtime_mut().act_state(root, &view, &one.path, &one.act);
        if !state.is_available() {
            let reason = state.reason().map(|reason| engine.host.shown().tree().env().text(reason));
            panic!(
                "{} is refused by command_state, so voice control does not run it: {}",
                one.act.command.id(),
                reason.as_deref().unwrap_or("it gave no reason")
            );
        }
        engine.host.runtime_mut().send_act(root, &view, &one.path, &one.act, Origin::Person);
        self.show();
    }

    /// The numbers of the nodes the keyboard reaches.
    pub(super) fn reachable_numbers(&mut self) -> Vec<u32> {
        self.start();
        self.show();
        self.engine().host.shown().tree().focusable_numbers()
    }

    /// The commands of the window that `said` names: those it names
    /// exactly, or else those whose reader name holds it.
    fn matching(&mut self, said: &str) -> Vec<Spoken> {
        let all = self.spoken();
        let (exact, holds): (Vec<_>, Vec<_>) =
            all.into_iter().partition(|spoken| spoken.exact.iter().any(|words| words == said));
        if exact.is_empty() {
            return holds.into_iter().filter(|spoken| spoken.name.contains(said)).collect();
        }
        exact
    }

    /// Every command the window holds, each once for the element that
    /// holds it, with the words that name it.
    fn spoken(&mut self) -> Vec<Spoken> {
        let engine = self.engine();
        let (host, tree) = (&engine.host, self.tree());
        let Some(view) = host.shown().view() else { return Vec::new() };
        let mut held = Vec::new();
        held_by(view, &mut Vec::new(), &mut held);
        let env = host.shown().tree().env();
        let mut spoken: Vec<Spoken> = Vec::new();
        for (path, act) in held {
            if spoken
                .iter()
                .any(|known| known.path == path && known.act.command.same(&*act.command))
            {
                continue;
            }
            let label = env.label(&*act.command);
            let keywords = env.command_attribute(&*act.command, "keywords").unwrap_or_default();
            let mut exact: Vec<String> = vec![spoken_words(&label)];
            exact.extend(keywords.split(',').map(spoken_words).filter(|words| !words.is_empty()));
            let read = host
                .shown()
                .tree()
                .node(&path)
                .and_then(|node| node.access_id)
                .and_then(|id| tree.node(id));
            let mut name = String::new();
            if let Some(read) = read {
                name = spoken_words(&read.name);
                exact.push(name.clone());
                exact.push(spoken_words(&read.value));
            }
            spoken.push(Spoken { path, act, exact, name });
        }
        spoken
    }

    /// The last frame's display list as text, which differs between two
    /// frames that draw differently.
    #[cfg(test)]
    pub(crate) fn drawn(&mut self) -> String {
        format!("{:?}", self.scene().0)
    }

    /// Holds the Alt key down, or lets it go: the keys a window shows
    /// access keys for.
    #[cfg(test)]
    pub(crate) fn hold_alt(&mut self, held: bool) {
        self.hold_alt_with(held, dukui_platform::Modifiers::default());
    }

    /// As [`TestApp::hold_alt`], while the keys of `others` are held.
    #[cfg(test)]
    pub(crate) fn hold_alt_with(&mut self, held: bool, others: dukui_platform::Modifiers) {
        use dukui_platform::{Event, Key, KeyEvent, Modifiers, Named};

        self.start();
        let time = self.input_time();
        let engine = self.engine_mut();
        let window = engine.window();
        let modifiers = Modifiers { alt: held, ..others };
        let key = KeyEvent {
            window,
            key: Key::Named(Named::Alt),
            code: 56,
            text: None,
            latin: None,
            pressed: held,
            repeat: false,
            modifiers,
            time,
        };
        engine.host.platform_mut().push(Event::Key(key));
        self.show();
    }
}

#[cfg(test)]
mod tests;

/// `words` as voice control compares them: as a person reads them, in
/// lower case, with the spaces between them single and the verb before a
/// name left out.
fn spoken_words(words: &str) -> String {
    let words = as_read(words).to_lowercase();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    for verb in VERBS {
        if let Some(rest) = words.strip_prefix(verb) {
            return rest.to_owned();
        }
    }
    words
}

/// The commands `node`, at `path`, and the nodes below it hold: a
/// control's own, then those it offers.
pub(super) fn held_by(node: &Node, path: &mut Vec<usize>, into: &mut Vec<(Vec<usize>, Act)>) {
    let own = match &node.kind {
        Kind::Widget(kind) => kind.command(),
        Kind::Empty | Kind::Part(_) => None,
    };
    for act in own.into_iter().chain(&node.offers) {
        into.push((path.clone(), act.clone()));
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        held_by(child, path, into);
        path.pop();
    }
}

/// Adds to `stops` the stops of the node `id` and the nodes below it: a
/// group before the controls in it, when it holds one.
fn scan(tree: &reading::tree::Tree, id: u32, reachable: &[u32], stops: &mut Vec<ScanStop>) {
    let Some(node) = tree.node(id) else { return };
    let role = ROLES.iter().find(|(_, read)| *read == node.role).map(|(ours, _)| *ours);
    let before = stops.len();
    let group = GROUPS.contains(&node.role);
    if group {
        if let Some(role) = role {
            stops.push(ScanStop { role, name: as_read(&node.name), group: true });
        }
    } else if reachable.contains(&id)
        && let Some(role) = role
    {
        stops.push(ScanStop { role, name: as_read(&node.name), group: false });
    }
    let held = stops.len();
    for child in &node.children {
        scan(tree, *child, reachable, stops);
    }
    if group && stops.len() == held && held > before {
        // A group that holds no control is not a stop of the scan.
        stops.truncate(before);
    }
}
