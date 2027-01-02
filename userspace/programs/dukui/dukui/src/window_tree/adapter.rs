// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The AccessKit adapter (section 17.1 of the design): a window's access
//! nodes, as `access::describe` gives them, made AccessKit's tree, whose
//! updates the platform writes for the screen reader (section 17.6).
//!
//! The window's own node is the root, named by its title; each widget's
//! node keeps the number its widget took while the widget lives, and a
//! text's lines are text runs within it, numbered from it ([`run_id`]),
//! at most 255 characters each, as AccessKit counts a run's words in
//! bytes, and a text control's selection runs between two places in
//! those runs. The first update after a reader begins to listen holds
//! the whole tree; each later one the nodes that differ from those sent,
//! and there is none when nothing does. A part whose widget gave the same
//! node as last time is not made again ([`Parts`]), so on a board of a
//! thousand tiles only the one that changed is. A command an element offers
//! is a custom action, numbered in the window's own list of command IDs.
//!
//! The reader's requests come back by the numbers this gave: the window
//! tree finds a node's widget by the number it keeps, and
//! [`Adapter::takes`] says whether the node offers an action,
//! [`Adapter::command`] a custom action's command, and
//! [`Adapter::selection`] the bytes of a text a selection covers. When a
//! reader reads a control wrongly, compare a test's [`AccessNode`]s with
//! the nodes [`Adapter::update`] gives for them.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use accesskit::{
    Action as Asks, CustomAction, HasPopup, Invalid, NodeId, Role as Kit, TextPosition,
    TextSelection, Toggled, TreeId, TreeInfo, TreeUpdate,
};

use dukui_text::edit::is_break;

use super::access::{AccessNode, Numbers};
use super::env::Env;
use crate::access::{Action, Politeness, Role, State, TextRun, joined};
use crate::i18n::Translations;
use crate::layout::{Point, Rect, Size};

#[cfg(test)]
mod tests;

/// The most characters a text run holds: AccessKit counts the word starts
/// of a run in bytes.
const RUN_CHARACTERS_MOST: usize = 255;

/// The ID of the window's own node.
pub(crate) const WINDOW: NodeId = NodeId(Numbers::WINDOW as u64);

/// The ID of the `index`th text run of the node numbered `owner`: above
/// every widget's number, so no widget's node takes it.
fn run_id(owner: u32, index: usize) -> NodeId {
    let index = u64::try_from(index).unwrap_or(u64::MAX >> 32);
    NodeId(((index + 1) << 32) | u64::from(owner))
}

/// A text run that was sent: whose it is, where in its widget's text it
/// starts, and how many bytes each of its characters has.
struct Run {
    owner: NodeId,
    start: usize,
    lengths: Vec<u8>,
}

/// The parts of widgets as they were made last, by their nodes' IDs.
#[derive(Default)]
struct Parts {
    /// What each was made of: its widget's node and its bounds.
    made: HashMap<NodeId, (Rc<crate::access::Node>, Rect)>,
    /// Those that the update being made leaves out, as they are as before.
    left_out: Vec<NodeId>,
    /// The words the nodes were made with.
    translations: Option<Rc<Translations>>,
    /// How many nodes the last update made.
    #[cfg(test)]
    count: usize,
}

impl Parts {
    /// Readies them for an update in `env`: words in another language are
    /// made again.
    fn begin(&mut self, env: &Env) {
        self.left_out.clear();
        let same = |had: &Rc<Translations>| Rc::ptr_eq(had, &env.translations);
        if !self.translations.as_ref().is_some_and(same) {
            self.made.clear();
            self.translations = Some(Rc::clone(&env.translations));
        }
        #[cfg(test)]
        {
            self.count = 0;
        }
    }

    /// Whether `node`, numbered `id`, is a part made of the same before. It
    /// is what the next one is compared with.
    fn is_made(&mut self, id: NodeId, node: &AccessNode) -> bool {
        // The runs of a text are gathered at each update.
        if node.part.is_none() || !node.node.text_runs().is_empty() {
            return false;
        }
        let last = self.made.insert(id, (Rc::clone(&node.node), node.bounds));
        let same = last.is_some_and(|(had, at)| Rc::ptr_eq(&had, &node.node) && at == node.bounds);
        if same {
            self.left_out.push(id);
        }
        same
    }
}

/// One window's adapter: what its reader was sent, and how to find what
/// the reader names.
pub(crate) struct Adapter {
    /// The nodes as they were last sent, each by its ID.
    sent: HashMap<NodeId, accesskit::Node>,
    /// The IDs of the widgets' nodes in the last update.
    widgets: HashSet<NodeId>,
    runs: HashMap<NodeId, Run>,
    parts: Parts,
    /// The IDs of the commands offered, each custom action's by its place.
    commands: Vec<String>,
    focus: NodeId,
    /// The ID of the tree's root: the window's own node, or a dialog's.
    root: NodeId,
    /// The next update holds the whole tree.
    whole: bool,
    /// What the reader is to say with the next update, in order.
    said: Vec<(String, Politeness)>,
}

impl Adapter {
    /// The adapter of a window whose reader was sent nothing yet.
    pub(crate) fn new() -> Adapter {
        Adapter {
            said: Vec::new(),
            sent: HashMap::new(),
            widgets: HashSet::new(),
            runs: HashMap::new(),
            parts: Parts::default(),
            commands: Vec::new(),
            focus: WINDOW,
            root: WINDOW,
            whole: true,
        }
    }

    /// A reader begins to listen: the next update holds the whole tree,
    /// and what was said while nobody listened is not said late.
    pub(crate) fn listened_to(&mut self) {
        self.said.clear();
        self.restart();
    }

    /// The widgets were numbered anew: the next update holds the whole
    /// tree.
    pub(crate) fn restart(&mut self) {
        self.sent.clear();
        self.parts.made.clear();
        self.whole = true;
    }

    /// The update of the tree that `nodes` make in a window titled
    /// `title`, `size` large, whose focus is on the node `focus`, or on the window's
    /// own: the whole tree after [`Adapter::restart`], or else what
    /// differs from what was sent, if anything does.
    pub(crate) fn update(
        &mut self,
        nodes: &[AccessNode],
        (title, size): (&str, Size),
        focus: Option<u32>,
        env: &Env,
    ) -> Option<TreeUpdate> {
        let mut window = accesskit::Node::new(Kit::Window);
        window.set_label(title);
        window.set_bounds(kit_rect(Rect::new(Point::new(0.0, 0.0), size)));
        window.set_children(nodes.iter().map(|node| NodeId(node.id.into())).collect::<Vec<_>>());
        let said = self.take_said();
        for (id, _) in &said {
            window.push_child(*id);
        }
        let mut built: Vec<_> = [(WINDOW, window)].into_iter().chain(said).collect();
        self.widgets.clear();
        self.runs.clear();
        self.parts.begin(env);
        for node in nodes {
            self.build(node, env, &mut built);
        }
        self.finish(built, WINDOW, focus.map(|focus| part_worked_on(nodes, focus)))
    }

    /// The update of the tree of a dialog of the window, which `nodes`
    /// make, whose focus is on the node `focus`, or on the dialog: as
    /// [`Adapter::update`] gives a window's. The dialog's root is its
    /// content's frame, where its content is one dialog's node, or else a
    /// dialog's node of its own around what it holds ([`dialog_root`]); it
    /// is named by its main instruction, or else its first text, or else
    /// `title`, its window's, and read as modal when it is `modal`.
    pub(crate) fn update_dialog(
        &mut self,
        nodes: &[AccessNode],
        popups: &[AccessNode],
        (title, modal): (&str, bool),
        focus: Option<u32>,
        env: &Env,
    ) -> Option<TreeUpdate> {
        let mut built = Vec::new();
        self.widgets.clear();
        self.runs.clear();
        self.parts.begin(env);
        for node in nodes.iter().chain(popups) {
            self.build(node, env, &mut built);
        }
        let framed =
            |node: &AccessNode| matches!(node.node.role(), Some(Role::Dialog | Role::AlertDialog));
        let top = match nodes {
            [only] if framed(only) => NodeId(only.id.into()),
            _ => {
                let mut around = accesskit::Node::new(Kit::Dialog);
                let tops: Vec<NodeId> = nodes.iter().map(|node| NodeId(node.id.into())).collect();
                around.set_children(tops);
                built.insert(0, (dialog_root(), around));
                dialog_root()
            }
        };
        let said = self.take_said();
        if let Some((_, kit)) = built.iter_mut().find(|(id, _)| *id == top) {
            if kit.label().is_none() {
                match first_text(nodes) {
                    Some(first) => kit.set_label(env.text(first)),
                    None => kit.set_label(title),
                }
            }
            if modal {
                kit.set_modal();
            }
            for popup in popups {
                kit.push_child(NodeId(popup.id.into()));
            }
            for (id, _) in &said {
                kit.push_child(*id);
            }
        }
        built.extend(said);
        self.finish(built, top, focus.map(|focus| part_worked_on(nodes, focus)))
    }

    /// The update of what `built` holds, a tree whose root is `root`:
    /// the whole tree after [`Adapter::restart`] or a new root, or else
    /// the nodes that differ from those sent, with the focus on the node
    /// `focus` or on the root.
    fn finish(
        &mut self,
        mut built: Vec<(NodeId, accesskit::Node)>,
        root: NodeId,
        focus: Option<u32>,
    ) -> Option<TreeUpdate> {
        let focus = focus.map(|id| NodeId(id.into())).filter(|id| self.widgets.contains(id));
        let focus = focus.unwrap_or(root);
        // A dialog whose content changed its one node has a new root,
        // which only a whole tree names.
        if root != self.root {
            self.root = root;
            let left_out = std::mem::take(&mut self.parts.left_out);
            built.extend(left_out.into_iter().filter_map(|id| self.sent.remove_entry(&id)));
            self.restart();
        }
        let whole = std::mem::take(&mut self.whole);
        let changed: Vec<(NodeId, accesskit::Node)> = built
            .into_iter()
            .filter(|(id, node)| {
                let same = self.sent.get(id) == Some(node);
                if !same {
                    self.sent.insert(*id, node.clone());
                }
                whole || !same
            })
            .collect();
        let kept: HashSet<NodeId> =
            self.widgets.iter().chain(self.runs.keys()).copied().chain([root]).collect();
        self.sent.retain(|id, _| kept.contains(id));
        self.parts.made.retain(|id, _| kept.contains(id));
        if !whole && changed.is_empty() && focus == self.focus {
            return None;
        }
        self.focus = focus;
        Some(TreeUpdate {
            nodes: changed,
            tree: whole.then(|| TreeInfo::new(root)),
            tree_id: TreeId::ROOT,
            focus,
        })
    }

    /// How many of the widgets' nodes the last update made, sent or not.
    #[cfg(test)]
    pub(crate) fn made(&self) -> usize {
        self.parts.count
    }

    /// Whether the node `node` was sent in this adapter's tree, so a
    /// request that names it is this tree's.
    pub(crate) fn holds(&self, node: NodeId) -> bool {
        self.sent.contains_key(&node)
    }

    /// Has the reader say `words`, after what it is saying or over it, as
    /// `politeness` says.
    pub(crate) fn say(&mut self, words: String, politeness: Politeness) {
        self.said.push((words, politeness));
    }

    /// The nodes of what the reader is to say, which are in one update
    /// alone: words are heard once. Their IDs are those of the text runs
    /// that the root, a window's node or a dialog's, never has.
    fn take_said(&mut self) -> Vec<(NodeId, accesskit::Node)> {
        let said = std::mem::take(&mut self.said).into_iter().enumerate();
        said.map(|(index, (words, politeness))| {
            let mut node = accesskit::Node::new(Kit::Status);
            node.set_live(match politeness {
                Politeness::Polite => accesskit::Live::Polite,
                Politeness::Assertive => accesskit::Live::Assertive,
            });
            node.set_label(words);
            (run_id(Numbers::WINDOW, index), node)
        })
        .collect()
    }

    /// Makes AccessKit's nodes of `node`, its text's runs and the nodes
    /// within it, onto `built`, but for the parts that are as they were
    /// sent.
    fn build(&mut self, node: &AccessNode, env: &Env, built: &mut Vec<(NodeId, accesskit::Node)>) {
        let id = NodeId(node.id.into());
        self.widgets.insert(id);
        if self.parts.is_made(id, node) {
            // The parts within it are of the same node.
            for child in &node.children {
                self.build(child, env, built);
            }
            return;
        }
        #[cfg(test)]
        {
            self.parts.count += 1;
        }
        let mut kit = self.kit_node(node, env);
        let mut start = 0;
        let mut index = 0;
        let mut sent_runs = Vec::new();
        for run in node.node.text_runs() {
            let mut pieces = run_pieces(run);
            // A run of no characters after others is the last line of a
            // text that ends with a line break: one piece with none gives
            // the caret a place on it. A wholly empty text has no lines.
            if pieces.is_empty() && start > 0 {
                pieces.push(Piece { start: 0, end: 0, lengths: Vec::new() });
            }
            let count = pieces.len();
            for (at, piece) in pieces.into_iter().enumerate() {
                let run_node = run_node(run, &piece, (index, at, count), node.id);
                let run_id = run_id(node.id, index);
                kit.push_child(run_id);
                let lengths = run_node.character_lengths().to_vec();
                let breaks = at + 1 == count && run.text.ends_with(is_break);
                sent_runs.push(Sent {
                    id: run_id,
                    start: start + piece.start,
                    lengths: lengths.clone(),
                    breaks,
                });
                self.runs.insert(run_id, Run { owner: id, start: start + piece.start, lengths });
                built.push((run_id, run_node));
                index += 1;
            }
            start += run.text.len();
        }
        if let Some((anchor, head)) = node.node.text_selection()
            && let (Some(anchor), Some(focus)) =
                (position(&sent_runs, anchor), position(&sent_runs, head))
        {
            kit.set_text_selection(TextSelection { anchor, focus });
        }
        for child in &node.children {
            kit.push_child(NodeId(child.id.into()));
        }
        built.push((id, kit));
        for child in &node.children {
            self.build(child, env, built);
        }
    }

    /// AccessKit's node for what `node`'s widget and modifiers wrote,
    /// without the nodes within it.
    fn kit_node(&mut self, node: &AccessNode, env: &Env) -> accesskit::Node {
        let written = &node.node;
        if let Some(grafted) = written.grafted() {
            let mut kit = accesskit::Node::clone(grafted);
            kit.set_bounds(kit_rect(node.bounds));
            return kit;
        }
        // `describe` gives only nodes with a role.
        let role = written.role().unwrap_or(Role::Group);
        let kind = match role {
            Role::TextField if written.is_multiline() => Kit::MultilineTextInput,
            role => kit_role(role),
        };
        let mut kit = accesskit::Node::new(kind);
        match role {
            Role::ToggleButton
            | Role::CheckBox
            | Role::Switch
            | Role::RadioButton
            | Role::CheckMenuItem
            | Role::RadioMenuItem => kit.set_toggled(Toggled::False),
            Role::PopupButton => kit.set_has_popup(HasPopup::Menu),
            _ => {}
        }
        if let Some(words) = written.words(env) {
            kit.set_label(words);
        } else if let Some(words) = written.badge_words() {
            kit.set_label(env.text(words));
        }
        if let Some(label) = written.labelled_by() {
            kit.set_labelled_by(vec![NodeId(label.into())]);
        }
        if let Some(tip) = written.described_by() {
            kit.set_described_by(vec![NodeId(tip.into())]);
        }
        if let Some(description) = written.description() {
            kit.set_description(env.text(description));
        } else if !written.description_parts().is_empty() {
            let description = joined(written.description_parts(), env);
            // The tooltip of a button without words is often its name, which
            // is not to be read twice.
            if kit.label() != Some(&description) {
                kit.set_description(description);
            }
        }
        if let Some(value) = written.value_text() {
            kit.set_value(env.text(value));
        } else if !written.value_parts().is_empty() {
            kit.set_value(joined(written.value_parts(), env));
        }
        if let Some((value, range)) = written.value() {
            kit.set_numeric_value(value);
            kit.set_min_numeric_value(*range.start());
            kit.set_max_numeric_value(*range.end());
        }
        if let Some(level) = written.heading_level() {
            kit.set_level(level.into());
        }
        if let Some(level) = written.level() {
            kit.set_level(level);
        }
        if let Some((position, count)) = written.position() {
            kit.set_position_in_set(position);
            kit.set_size_of_set(count);
        }
        if let Some(keys) = written.shortcut() {
            kit.set_keyboard_shortcut(keys);
        }
        if let Some(reason) = written.disabled_reason() {
            kit.set_state_description(env.text(reason));
        }
        set_states(&mut kit, written);
        for action in written.actions() {
            kit.add_action(kit_action(action));
        }
        let mut commands: Vec<(String, String)> =
            written.commands().iter().map(|(id, label)| (id.clone(), env.text(label))).collect();
        for offer in &node.offers {
            let id = offer.command.id();
            if commands.iter().all(|(known, _)| known != id) {
                commands.push((id.to_owned(), env.label(&*offer.command)));
            }
        }
        let actions: Vec<CustomAction> = commands
            .into_iter()
            .map(|(id, description)| CustomAction { id: self.command_number(id), description })
            .collect();
        if !actions.is_empty() {
            kit.add_action(Asks::CustomAction);
            kit.set_custom_actions(actions);
        }
        kit.set_bounds(kit_rect(node.bounds));
        kit
    }

    /// The number of the command `id` among the window's custom actions,
    /// which stays its number while the window lasts.
    fn command_number(&mut self, id: String) -> i32 {
        let at = match self.commands.iter().position(|known| *known == id) {
            Some(at) => at,
            None => {
                self.commands.push(id);
                self.commands.len() - 1
            }
        };
        // An app has far fewer commands than an `i32` counts.
        i32::try_from(at).unwrap_or(i32::MAX)
    }

    /// Whether the node `node` offers `action`, as it was sent: every node
    /// takes the focus. No scroll area moves to show a node yet, so being
    /// scrolled into sight is taken only where a node offers it.
    pub(crate) fn takes(&self, node: NodeId, action: &Action) -> bool {
        matches!(action, Action::Focus)
            || self.sent.get(&node).is_some_and(|sent| sent.supports_action(kit_action(action)))
    }

    /// Whether the node `node` holds a number, by which it is set.
    pub(crate) fn is_numeric(&self, node: NodeId) -> bool {
        self.sent.get(&node).is_some_and(|sent| sent.numeric_value().is_some())
    }

    /// The ID of the command the custom action `number` of the node `node`
    /// runs, if the node offers it.
    pub(crate) fn command(&self, node: NodeId, number: i32) -> Option<&str> {
        let sent = self.sent.get(&node)?;
        sent.custom_actions().iter().find(|action| action.id == number)?;
        self.commands.get(usize::try_from(number).ok()?).map(String::as_str)
    }

    /// The bytes of the text of the node `node` that `selection` covers,
    /// if both its ends are in the node's runs.
    pub(crate) fn selection(
        &self,
        node: NodeId,
        selection: &TextSelection,
    ) -> Option<Range<usize>> {
        let byte = |position: &accesskit::TextPosition| {
            let run = self.runs.get(&position.node).filter(|run| run.owner == node)?;
            let before = run.lengths.get(..position.character_index)?;
            Some(run.start + before.iter().map(|length| usize::from(*length)).sum::<usize>())
        };
        let (anchor, focus) = (byte(&selection.anchor)?, byte(&selection.focus)?);
        Some(anchor.min(focus)..anchor.max(focus))
    }
}

/// The states `written` has, on `kit`, which its role made already.
fn set_states(kit: &mut accesskit::Node, written: &crate::access::Node) {
    if written.has_state(State::Checked) {
        kit.set_toggled(Toggled::True);
    }
    if written.has_state(State::Mixed) {
        kit.set_toggled(Toggled::Mixed);
    }
    if written.has_state(State::Selected) {
        kit.set_selected(true);
    }
    if written.has_state(State::Expanded) {
        kit.set_expanded(true);
    } else if written.has_state(State::Collapsed) {
        kit.set_expanded(false);
    }
    if written.has_state(State::Disabled) {
        kit.set_disabled();
    }
    if written.has_state(State::Invalid) {
        kit.set_invalid(Invalid::True);
    }
    if written.has_state(State::Busy) {
        kit.set_busy();
    }
    if written.has_state(State::ReadOnly) {
        kit.set_read_only();
    }
}

/// The node the reader's focus is on while the widget of the node `focus`
/// has the keyboard: the part of what it draws that says the keyboard works
/// on it, as the square of a board does, or else the widget's own.
fn part_worked_on(nodes: &[AccessNode], focus: u32) -> u32 {
    fn find<'a>(
        nodes: &'a [AccessNode],
        is: &impl Fn(&AccessNode) -> bool,
    ) -> Option<&'a AccessNode> {
        nodes.iter().find_map(|node| if is(node) { Some(node) } else { find(&node.children, is) })
    }
    let widget = find(nodes, &|node| node.id == focus && node.part.is_none());
    let worked_on = widget.and_then(|widget| {
        find(&widget.children, &|node| {
            node.part.is_some() && node.path == widget.path && node.node.has_state(State::Focused)
        })
    });
    worked_on.map_or(focus, |part| part.id)
}

/// The ID of the root made for a dialog's tree where its content is not
/// one dialog's node: the number of a group the window's own node would
/// head, which it never does. Each dialog's tree is its own, so every
/// dialog's root may take it.
fn dialog_root() -> NodeId {
    NodeId(Numbers::group(Numbers::WINDOW).into())
}

/// The name of the first text among `nodes` and the nodes below them, in
/// reading order.
fn first_text(nodes: &[AccessNode]) -> Option<&crate::Text> {
    nodes.iter().find_map(|node| match node.node.role() {
        Some(Role::Label | Role::Heading) if node.node.name().is_some() => node.node.name(),
        _ => first_text(&node.children),
    })
}

/// A piece of a text run: its bytes, and how many each of its characters
/// has.
struct Piece {
    start: usize,
    end: usize,
    lengths: Vec<u8>,
}

/// A run as sent: its ID, where it starts in the node's text, how many
/// bytes each of its characters has, and whether it ends with a line
/// break.
struct Sent {
    id: NodeId,
    start: usize,
    lengths: Vec<u8>,
    breaks: bool,
}

/// Where the byte `offset` of a node's text is among `runs`, its runs as
/// sent: in the first run that holds it, its end included, so a caret at
/// the end of a line a paragraph wraps to stays on that line; but past a
/// line break, in the line after it, which an empty paragraph's line may
/// be. None past the text's end or inside a character.
fn position(runs: &[Sent], offset: usize) -> Option<TextPosition> {
    runs.iter().find_map(|run| {
        let mut at = run.start;
        for (character_index, length) in run.lengths.iter().enumerate() {
            if at == offset {
                return Some(TextPosition { node: run.id, character_index });
            }
            at += usize::from(*length);
        }
        (at == offset && !run.breaks)
            .then_some(TextPosition { node: run.id, character_index: run.lengths.len() })
    })
}

/// `run` cut into pieces of at most [`RUN_CHARACTERS_MOST`] characters.
/// A character of more than 255 bytes, a cluster of many marks, is cut
/// between its code points, as AccessKit counts each one's bytes in one.
fn run_pieces(run: &TextRun) -> Vec<Piece> {
    let mut lengths = Vec::new();
    let mut start = 0;
    for &end in &run.character_ends {
        let Some(character) = run.text.get(start..end) else { break };
        let mut length = 0_usize;
        for code_point in character.chars() {
            if length + code_point.len_utf8() > usize::from(u8::MAX) {
                lengths.push(length);
                length = 0;
            }
            length += code_point.len_utf8();
        }
        lengths.push(length);
        start = end;
    }
    let mut pieces = Vec::new();
    let mut at = 0;
    for chunk in lengths.chunks(RUN_CHARACTERS_MOST) {
        // Each length was kept to 255 above.
        let lengths: Vec<u8> =
            chunk.iter().map(|length| u8::try_from(*length).unwrap_or(u8::MAX)).collect();
        let end = at + chunk.iter().sum::<usize>();
        pieces.push(Piece { start: at, end, lengths });
        at = end;
    }
    pieces
}

/// AccessKit's node of `piece` of `run`, which is the `at`th of the
/// run's `count` pieces and the `index`th run of the node numbered
/// `owner`: the pieces of one line lead from one to the next.
fn run_node(
    run: &TextRun,
    piece: &Piece,
    (index, at, count): (usize, usize, usize),
    owner: u32,
) -> accesskit::Node {
    let mut node = accesskit::Node::new(Kit::TextRun);
    node.set_value(&run.text[piece.start..piece.end]);
    let mut offset = piece.start;
    let mut starts = Vec::new();
    for (character, length) in piece.lengths.iter().enumerate() {
        if run.word_starts.contains(&offset) {
            // At most 255 characters a piece, so the index fits.
            starts.push(u8::try_from(character).unwrap_or(u8::MAX));
        }
        offset += usize::from(*length);
    }
    node.set_character_lengths(piece.lengths.clone());
    node.set_word_starts(starts);
    node.set_bounds(kit_rect(run.rect));
    if at > 0 {
        node.set_previous_on_line(run_id(owner, index - 1));
    }
    if at + 1 < count {
        node.set_next_on_line(run_id(owner, index + 1));
    }
    node
}

fn kit_rect(rect: Rect) -> accesskit::Rect {
    accesskit::Rect { x0: rect.left(), y0: rect.top(), x1: rect.right(), y1: rect.bottom() }
}

/// AccessKit's role for each of DukUI's (section 17.8). AccessKit marks a
/// toggle button and a popup button on a button, and has no status bar,
/// chart or view the graphics card draws, which go as the landmark at a
/// window's foot, ARIA's graphics document and an embedded object.
pub(crate) fn kit_role(role: Role) -> Kit {
    match role {
        Role::Window => Kit::Window,
        Role::Dialog => Kit::Dialog,
        Role::AlertDialog => Kit::AlertDialog,
        Role::Pane => Kit::Pane,
        Role::Toolbar => Kit::Toolbar,
        Role::MenuBar => Kit::MenuBar,
        Role::StatusBar => Kit::ContentInfo,
        Role::Navigation => Kit::Navigation,
        Role::Menu => Kit::Menu,
        Role::MenuItem => Kit::MenuItem,
        Role::CheckMenuItem => Kit::MenuItemCheckBox,
        Role::RadioMenuItem => Kit::MenuItemRadio,
        Role::Separator => Kit::Splitter,
        Role::Group => Kit::Group,
        Role::Heading => Kit::Heading,
        Role::Label => Kit::Label,
        Role::Link => Kit::Link,
        Role::Image => Kit::Image,
        Role::Button | Role::ToggleButton | Role::PopupButton => Kit::Button,
        Role::CheckBox => Kit::CheckBox,
        Role::Switch => Kit::Switch,
        Role::RadioGroup => Kit::RadioGroup,
        Role::RadioButton => Kit::RadioButton,
        Role::ComboBox => Kit::ComboBox,
        Role::Slider => Kit::Slider,
        Role::SpinButton => Kit::SpinButton,
        Role::ProgressBar => Kit::ProgressIndicator,
        Role::Meter => Kit::Meter,
        Role::TextField => Kit::TextInput,
        Role::SearchField => Kit::SearchInput,
        Role::PasswordField => Kit::PasswordInput,
        Role::DateField => Kit::DateInput,
        Role::TimeField => Kit::TimeInput,
        Role::Document => Kit::Document,
        Role::List => Kit::List,
        Role::ListItem => Kit::ListItem,
        Role::Grid => Kit::Grid,
        Role::GridCell => Kit::GridCell,
        Role::Table => Kit::Table,
        Role::Row => Kit::Row,
        Role::Cell => Kit::Cell,
        Role::ColumnHeader => Kit::ColumnHeader,
        Role::RowHeader => Kit::RowHeader,
        Role::Tree => Kit::Tree,
        Role::TreeItem => Kit::TreeItem,
        Role::TabList => Kit::TabList,
        Role::Tab => Kit::Tab,
        Role::TabPanel => Kit::TabPanel,
        Role::Chart => Kit::GraphicsDocument,
        Role::Video => Kit::Video,
        Role::WebView => Kit::WebView,
        Role::Alert => Kit::Alert,
        Role::Status => Kit::Status,
        Role::Tooltip => Kit::Tooltip,
        Role::Canvas => Kit::Canvas,
        Role::GpuView => Kit::EmbeddedObject,
    }
}

/// AccessKit's action for each of DukUI's: the default one is a click.
fn kit_action(action: &Action) -> Asks {
    match action {
        Action::Default => Asks::Click,
        Action::Increment => Asks::Increment,
        Action::Decrement => Asks::Decrement,
        Action::Focus => Asks::Focus,
        Action::ScrollIntoView => Asks::ScrollIntoView,
        Action::SetValue(_) | Action::SetText(_) => Asks::SetValue,
        Action::SetSelection(_) => Asks::SetTextSelection,
        Action::ShowMenu => Asks::ShowContextMenu,
        Action::Expand => Asks::Expand,
        Action::Collapse => Asks::Collapse,
        // Offered as named actions, as a command is.
        Action::Play | Action::Pause | Action::ShowTable | Action::Tick => Asks::CustomAction,
    }
}
