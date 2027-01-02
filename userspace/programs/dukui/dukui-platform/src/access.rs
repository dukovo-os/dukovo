// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window holds, for the desktop's screen reader
//! (dukovo-accessibility(7), ADRs 0880 and 1020).
//!
//! DukUI's adapter gives a window's tree as AccessKit's updates. A
//! [`Listener`] keeps the whole tree they make while a reader listens,
//! writes each update as version 2 of the reader's format
//! (`reading::tree::Update`), and reads what the reader asks back as
//! AccessKit's requests. AccessKit's text runs are no nodes of version 2:
//! the runs of a text become its `lines`, the runs a `next_on_line`
//! joins making one row, and a selection in them its `caret` and
//! `selection`. Words that no widget holds, as what an app announces, come
//! as a live node whose ID version 2 cannot write, and become its `say`. Both platforms use it: the Wayland one sends what it
//! writes in pieces ([`pieces`]), and the one with no screen keeps it as
//! the reader would.
//!
//! When the reader says a control wrongly, read the window's tree as the
//! reader keeps it (`Headless::tree` in a test) against the AccessKit
//! nodes the app's adapter gave, role by role with the tables below.

mod graft;

use std::collections::{HashMap, HashSet};

use accesskit::{
    Action as Asks, ActionData, ActionRequest, Live as Heard, NodeId, Role as Kit, TextPosition,
    TextSelection, Toggled, TreeId, TreeUpdate,
};
use reading::tree::{
    Action, Command, LINES_MOST, Live, Node, Range, Relations, Role, Say, State, Tree, Update,
};
use window_protocols::accessibility::{self, ARGUMENT_MOST, PIECES_MOST, UPDATE_MOST};

pub use graft::grafted;

/// The most bytes one piece of an update holds, and one whole update to
/// a window server of version 1, which takes no pieces.
pub const PIECE_MOST: usize = UPDATE_MOST as usize;

/// The most bytes an update holds in all its pieces: 16 MiB.
pub const WHOLE_MOST: usize = PIECE_MOST * PIECES_MOST as usize;

/// A window's tree as AccessKit's updates made it: every node the root
/// reaches, and the focus last told.
#[derive(Debug, Default)]
struct Described {
    nodes: HashMap<NodeId, accesskit::Node>,
    root: Option<NodeId>,
    focus: Option<NodeId>,
}

/// The rows of a text, from its runs, and where each run starts in them.
#[derive(Default)]
struct Rows {
    lines: Vec<String>,
    /// Each run's row, and how many characters of the row come before it.
    places: HashMap<NodeId, (u32, u32)>,
}

/// The number version 2 names the node `id` by, which is the same: an ID
/// that does not fit one is no widget's, and such a node is not sent.
fn number(id: NodeId) -> Option<u32> {
    u32::try_from(id.0).ok()
}

/// The words to say that the changed node `id` holds, when it is a live node
/// that is no widget's: version 2 has a place of its own for them.
fn announced(id: NodeId, node: &accesskit::Node) -> Option<Say> {
    let now = match node.live()? {
        Heard::Off => return None,
        Heard::Polite => false,
        Heard::Assertive => true,
    };
    let text = node.label().filter(|text| !text.is_empty() && number(id).is_none())?;
    Some(Say { text: text.to_owned(), now })
}

/// A count as version 2 writes it, which no tree a reader keeps reaches
/// the end of.
fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// `line` without the line break a run of AccessKit ends a hard line
/// with: a row of version 2 has none.
fn without_break(mut line: String) -> String {
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    line
}

impl Described {
    /// Takes `update` in, and gives what of it the reader is sent: every
    /// node the root reaches for an update that holds the tree's
    /// information, which the first after a reader begins to listen does,
    /// or else the nodes that changed, and a text whose runs changed.
    fn apply(&mut self, update: TreeUpdate) -> Update {
        let whole = update.tree.is_some();
        if let Some(tree) = &update.tree {
            self.root = Some(tree.root);
        }
        let changed: HashSet<NodeId> = update.nodes.iter().map(|(id, _)| *id).collect();
        let say = update.nodes.iter().filter_map(|(id, node)| announced(*id, node)).collect();
        self.nodes.extend(update.nodes);
        let order = self.prune();
        let owners: HashSet<NodeId> = order
            .iter()
            .filter(|(id, _)| changed.contains(id) && self.is_run(*id))
            .filter_map(|(_, parent)| *parent)
            .collect();
        let nodes = order
            .iter()
            .filter(|(id, _)| whole || changed.contains(id) || owners.contains(id))
            .filter_map(|(id, _)| self.written(*id))
            .collect();
        let moved = whole || self.focus != Some(update.focus);
        self.focus = Some(update.focus);
        Update {
            root: self.root.filter(|_| whole).and_then(number),
            focus: moved.then_some(update.focus).and_then(number),
            nodes,
            say,
        }
    }

    /// Lets go of the nodes the root no longer reaches, and gives those it
    /// does, each with the node it is within: a node before the nodes
    /// within it, which come in their order.
    fn prune(&mut self) -> Vec<(NodeId, Option<NodeId>)> {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut seen = HashSet::with_capacity(self.nodes.len());
        let mut next: Vec<(NodeId, Option<NodeId>)> =
            self.root.into_iter().map(|root| (root, None)).collect();
        while let Some((id, parent)) = next.pop() {
            let Some(node) = self.nodes.get(&id) else { continue };
            // A node two parents name is read once, where it comes first.
            if !seen.insert(id) {
                continue;
            }
            order.push((id, parent));
            next.extend(node.children().iter().rev().map(|child| (*child, Some(id))));
        }
        self.nodes.retain(|id, _| seen.contains(id));
        order
    }

    fn is_run(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|node| node.role() == Kit::TextRun)
    }

    /// The node `id` as version 2 writes it; none for a text run, which is
    /// its text's rows, and for a node whose ID version 2 cannot write.
    fn written(&self, id: NodeId) -> Option<Node> {
        let node = self.nodes.get(&id).filter(|node| node.role() != Kit::TextRun)?;
        let (role, implied) = role_of(node);
        let rows = self.rows(node);
        let selection = node.text_selection().and_then(|selection| {
            let at = |position: &TextPosition| {
                let (row, before) = rows.places.get(&position.node)?;
                Some([*row, before.saturating_add(count(position.character_index))])
            };
            Some((at(&selection.anchor)?, at(&selection.focus)?))
        });
        Some(Node {
            id: number(id)?,
            role,
            name: node.label().unwrap_or_default().to_owned(),
            value: node.value().unwrap_or_default().to_owned(),
            hint: node.keyboard_shortcut().unwrap_or_default().to_owned(),
            states: states_of(node, role, implied),
            at: node.bounds().map(at_of),
            children: node
                .children()
                .iter()
                .filter(|child| !self.is_run(**child))
                .filter_map(|child| number(*child))
                .collect(),
            lines: rows.lines,
            caret: selection.map(|(_, focus)| focus),
            description: node.description().unwrap_or_default().to_owned(),
            placeholder: node.placeholder().unwrap_or_default().to_owned(),
            reason: node.state_description().unwrap_or_default().to_owned(),
            level: node.level().map(count),
            range: range_of(node),
            set: node
                .position_in_set()
                .zip(node.size_of_set())
                .map(|(at, of)| [count(at), count(of)]),
            count: node.row_count().map(count),
            columns: node.column_count().map(count),
            cell: node.row_index().zip(node.column_index()).map(|(row, column)| {
                [count(row).saturating_add(1), count(column).saturating_add(1)]
            }),
            actions: actions_of(node),
            commands: node
                .custom_actions()
                .iter()
                .map(|action| Command {
                    id: action.id.to_string(),
                    name: action.description.clone(),
                })
                .collect(),
            relations: relations_of(node),
            live: node.live().and_then(|live| match live {
                Heard::Off => None,
                Heard::Polite => Some(Live::Polite),
                Heard::Assertive => Some(Live::Assertive),
            }),
            language: node.language().unwrap_or_default().to_owned(),
            selection: selection
                .filter(|(anchor, focus)| anchor != focus)
                .map(|([row, at], [end_row, end])| [row, at, end_row, end]),
            ..Node::default()
        })
    }

    /// The rows of `node`'s text, from the text runs within it, at most
    /// [`LINES_MOST`]: the runs one `next_on_line` leads through make one.
    fn rows(&self, node: &accesskit::Node) -> Rows {
        let mut rows = Rows::default();
        let mut line = String::new();
        let mut before = 0_u32;
        for child in node.children() {
            let Some(run) = self.nodes.get(child).filter(|run| run.role() == Kit::TextRun) else {
                continue;
            };
            if rows.lines.len() >= LINES_MOST {
                break;
            }
            rows.places.insert(*child, (count(rows.lines.len()), before));
            line.push_str(run.value().unwrap_or_default());
            before = before.saturating_add(count(run.character_lengths().len()));
            if run.next_on_line().is_none() {
                rows.lines.push(without_break(std::mem::take(&mut line)));
                before = 0;
            }
        }
        // A last run that names a next one which is not there ends a row
        // all the same.
        if !line.is_empty() && rows.lines.len() < LINES_MOST {
            rows.lines.push(without_break(line));
        }
        rows
    }

    /// The request the reader's `action` of the node `node`, with
    /// `argument`, is: none for a node the tree does not hold, and for an
    /// argument the action does not take, which a program checks as it
    /// checks what a person types.
    fn request(
        &self,
        node: u32,
        action: accessibility::Action,
        argument: &str,
    ) -> Option<ActionRequest> {
        use accessibility::Action as Reader;
        let target = NodeId(node.into());
        let held = self.nodes.get(&target).filter(|held| held.role() != Kit::TextRun)?;
        if argument.len() > ARGUMENT_MOST {
            return None;
        }
        let (action, data) = match action {
            Reader::Focus => (Asks::Focus, None),
            Reader::Press => (Asks::Click, None),
            Reader::Show => (Asks::ScrollIntoView, None),
            Reader::SetValue => (Asks::SetValue, Some(value_of(argument))),
            Reader::Increment => (Asks::Increment, None),
            Reader::Decrement => (Asks::Decrement, None),
            Reader::Expand => (Asks::Expand, None),
            Reader::Collapse => (Asks::Collapse, None),
            Reader::SetSelection => {
                let selection = self.selection(held, argument)?;
                (Asks::SetTextSelection, Some(ActionData::SetTextSelection(selection)))
            }
            Reader::ShowMenu => (Asks::ShowContextMenu, None),
            Reader::Run => {
                let id: i32 = argument.parse().ok()?;
                held.custom_actions().iter().find(|offered| offered.id == id)?;
                (Asks::CustomAction, Some(ActionData::CustomAction(id)))
            }
        };
        Some(ActionRequest { action, target_tree: TreeId::ROOT, target_node: target, data })
    }

    /// The selection the four numbers of `argument` name in `node`'s
    /// rows: the row and the character of its anchor, then of its end.
    fn selection(&self, node: &accesskit::Node, argument: &str) -> Option<TextSelection> {
        let numbers: Vec<u32> =
            argument.split(' ').map(str::parse).collect::<Result<_, _>>().ok()?;
        let &[row, at, end_row, end] = numbers.as_slice() else { return None };
        let rows = self.rows(node);
        let position = |row: u32, at: u32| {
            // The runs of the row in their order: the character goes to
            // the first that reaches it, and its end to the row's last.
            let mut runs: Vec<(NodeId, u32)> = rows
                .places
                .iter()
                .filter(|(_, place)| place.0 == row)
                .map(|(run, place)| (*run, place.1))
                .collect();
            runs.sort_by_key(|(_, before)| *before);
            runs.iter().find_map(|(run, before)| {
                let length = count(self.nodes.get(run)?.character_lengths().len());
                let index = at.checked_sub(*before).filter(|index| *index <= length)?;
                Some(TextPosition { node: *run, character_index: index as usize })
            })
        };
        Some(TextSelection { anchor: position(row, at)?, focus: position(end_row, end)? })
    }
}

/// The value the reader's argument of `set_value` gives: a number where it
/// is one, as a slider's, or else text, as a field's. Not a number nor
/// infinite is text: no control's range holds one.
fn value_of(argument: &str) -> ActionData {
    match argument.trim().parse::<f64>() {
        Ok(value) if value.is_finite() => ActionData::NumericValue(value),
        _ => ActionData::Value(argument.into()),
    }
}

/// Where `bounds` is, as version 2 writes it: whole points of the
/// window. A cast of a float to an integer saturates, and takes what is
/// not a number to 0, so an absurd bound stays within the window's
/// numbers.
fn at_of(bounds: accesskit::Rect) -> [i32; 4] {
    let point = |value: f64| value.round() as i32;
    [point(bounds.x0), point(bounds.y0), point(bounds.x1 - bounds.x0), point(bounds.y1 - bounds.y0)]
}

/// The range of a node with a value and its bounds. JSON has no number for
/// what is not one, and a reader drops an update that holds one, so a
/// bound or a value that is not finite is left out.
fn range_of(node: &accesskit::Node) -> Option<Range> {
    let finite = |value: Option<f64>| value.filter(|value| value.is_finite());
    let min = finite(node.min_numeric_value())?;
    let max = finite(node.max_numeric_value())?;
    Some(Range {
        min,
        max,
        step: finite(node.numeric_value_step()).filter(|step| *step > 0.0),
        now: finite(node.numeric_value()),
    })
}

/// What version 2 reads `node` as, and a state its AccessKit role says:
/// AccessKit marks a toggle button and a popup button on a button, and a
/// field of several lines by a role of its own.
fn role_of(node: &accesskit::Node) -> (Role, Option<State>) {
    let role = match node.role() {
        Kit::Button | Kit::DefaultButton if node.toggled().is_some() => Role::ToggleButton,
        Kit::Button | Kit::DefaultButton if node.has_popup().is_some() => Role::PopupButton,
        Kit::Button | Kit::DefaultButton => Role::Button,
        Kit::MultilineTextInput => return (Role::Field, Some(State::Multiline)),
        Kit::PasswordInput => return (Role::PasswordField, Some(State::Protected)),
        role => role_of_kind(role),
    };
    (role, None)
}

/// The role of version 2 for each of AccessKit's that DukUI gives, and
/// for those near them; any other is read by its node's name alone.
fn role_of_kind(role: Kit) -> Role {
    match role {
        Kit::Window => Role::Window,
        Kit::Pane => Role::Pane,
        Kit::Group => Role::Group,
        Kit::Label => Role::Label,
        Kit::CheckBox => Role::Check,
        Kit::RadioButton => Role::Radio,
        Kit::TextInput
        | Kit::NumberInput
        | Kit::EmailInput
        | Kit::PhoneNumberInput
        | Kit::UrlInput => Role::Field,
        Kit::Paragraph => Role::Text,
        Kit::Terminal => Role::Terminal,
        Kit::List | Kit::ListBox => Role::List,
        Kit::ListItem | Kit::ListBoxOption => Role::Item,
        Kit::Menu | Kit::MenuListPopup => Role::Menu,
        Kit::MenuItem | Kit::MenuListOption => Role::MenuItem,
        Kit::TabList => Role::Tabs,
        Kit::Tab => Role::Tab,
        Kit::Dialog => Role::Dialog,
        Kit::Alert => Role::Alert,
        Kit::Status => Role::Status,
        Kit::Image => Role::Image,
        Kit::Link => Role::Link,
        Kit::ProgressIndicator => Role::Progress,
        Kit::Slider => Role::Slider,
        Kit::AlertDialog => Role::AlertDialog,
        Kit::Toolbar => Role::Toolbar,
        Kit::MenuBar => Role::MenuBar,
        // AccessKit has no status bar; DukUI's is the landmark at the
        // window's foot.
        Kit::ContentInfo => Role::StatusBar,
        Kit::Navigation => Role::Navigation,
        Kit::MenuItemCheckBox => Role::CheckMenuItem,
        Kit::MenuItemRadio => Role::RadioMenuItem,
        Kit::Heading => Role::Heading,
        Kit::Switch => Role::Switch,
        Kit::RadioGroup => Role::RadioGroup,
        Kit::ComboBox | Kit::EditableComboBox => Role::ComboBox,
        Kit::SpinButton => Role::SpinButton,
        Kit::Meter => Role::Meter,
        Kit::SearchInput => Role::SearchField,
        Kit::DateInput | Kit::DateTimeInput | Kit::MonthInput | Kit::WeekInput => Role::DateField,
        Kit::TimeInput => Role::TimeField,
        Kit::Document => Role::Document,
        Kit::Grid => Role::Grid,
        Kit::GridCell => Role::GridCell,
        Kit::Table => Role::Table,
        Kit::Row => Role::Row,
        Kit::Cell => Role::Cell,
        Kit::ColumnHeader => Role::ColumnHeader,
        Kit::RowHeader => Role::RowHeader,
        Kit::Tree | Kit::TreeGrid => Role::Tree,
        Kit::TreeItem => Role::TreeItem,
        Kit::TabPanel => Role::TabPanel,
        // AccessKit has no chart; ARIA's graphics module calls one a
        // graphics document.
        Kit::GraphicsDocument => Role::Chart,
        Kit::Video => Role::Video,
        Kit::WebView => Role::WebView,
        Kit::Tooltip => Role::Tooltip,
        Kit::Canvas => Role::Canvas,
        // AccessKit has no view the graphics card draws; it is an object
        // embedded in the window.
        Kit::EmbeddedObject => Role::GpuView,
        Kit::Splitter => Role::Separator,
        _ => Role::Unknown,
    }
}

/// How `node` is, in version 2's words, with `implied`, a state its role
/// says.
fn states_of(node: &accesskit::Node, role: Role, implied: Option<State>) -> Vec<State> {
    let toggled = match node.toggled() {
        Some(Toggled::True) if role == Role::ToggleButton => Some(State::Pressed),
        Some(Toggled::True) => Some(State::Checked),
        Some(Toggled::Mixed) => Some(State::Mixed),
        Some(Toggled::False) | None => None,
    };
    let flags = [
        (node.is_disabled(), State::Disabled),
        (node.is_selected() == Some(true), State::Selected),
        (node.is_expanded() == Some(true), State::Expanded),
        (node.is_expanded() == Some(false), State::Collapsed),
        (node.is_busy(), State::Busy),
        (node.invalid().is_some(), State::Invalid),
        (node.is_required(), State::Required),
        (node.is_read_only(), State::ReadOnly),
        (node.is_modal(), State::Modal),
        (node.is_visited(), State::Visited),
        (node.has_popup().is_some(), State::HasPopup),
        (node.is_multiselectable(), State::Multiselectable),
    ];
    let mut states: Vec<State> = toggled.into_iter().chain(implied).collect();
    states.extend(flags.into_iter().filter(|(is, _)| *is).map(|(_, state)| state));
    states
}

/// What `node` takes beside the focus and being scrolled into sight, in
/// version 2's words.
fn actions_of(node: &accesskit::Node) -> Vec<Action> {
    [
        (Asks::Click, Action::Press),
        (Asks::SetValue, Action::SetValue),
        (Asks::Increment, Action::Increment),
        (Asks::Decrement, Action::Decrement),
        (Asks::Expand, Action::Expand),
        (Asks::Collapse, Action::Collapse),
        (Asks::SetTextSelection, Action::SetSelection),
        (Asks::ShowContextMenu, Action::ShowMenu),
    ]
    .into_iter()
    .filter(|(asks, _)| node.supports_action(*asks))
    .map(|(_, action)| action)
    .collect()
}

/// The nodes `node` has to do with, by the numbers version 2 writes.
fn relations_of(node: &accesskit::Node) -> Relations {
    let numbers = |ids: &[NodeId]| ids.iter().filter_map(|id| number(*id)).collect();
    Relations {
        labeled_by: numbers(node.labelled_by()),
        described_by: numbers(node.described_by()),
        controls: numbers(node.controls()),
        details: numbers(node.details()),
        error_message: node.error_message().and_then(number).into_iter().collect(),
        flows_to: numbers(node.flow_to()),
    }
}

/// `update` as JSON of at most `most` bytes, and the numbers of the nodes
/// left out of it. Where the whole is larger, the nodes past those that
/// fit are left out: the nodes come before the nodes within them, so the
/// reader keeps the top of the tree, and reads what is left out as not
/// there yet.
fn fitted(mut update: Update, most: usize) -> (Vec<u8>, Vec<u32>) {
    let written = update.written();
    if written.len() <= most {
        return (written, Vec::new());
    }
    let nodes = std::mem::take(&mut update.nodes);
    // The most nodes that fit, found by halving: what one node takes is
    // known only once it is written with the others.
    let (mut fits, mut over) = (0, nodes.len());
    while over - fits > 1 {
        let middle = fits + (over - fits) / 2;
        update.nodes = nodes[..middle].to_vec();
        if update.written().len() <= most {
            fits = middle;
        } else {
            over = middle;
        }
    }
    update.nodes = nodes[..fits].to_vec();
    (update.written(), nodes[fits..].iter().map(|node| node.id).collect())
}

/// `bytes` cut into the pieces an update is sent in, each at most
/// [`PIECE_MOST`] bytes: those `update_part` sends, then the last, which
/// `update` sends. [`Listener::take`] keeps an update to [`WHOLE_MOST`]
/// bytes, which is 64 pieces.
#[cfg(any(target_os = "radix", feature = "wayland", test))]
pub(crate) fn pieces(bytes: &[u8]) -> (Vec<&[u8]>, &[u8]) {
    let last = bytes.len().saturating_sub(1) / PIECE_MOST * PIECE_MOST;
    let (before, last) = bytes.split_at(last);
    (before.chunks(PIECE_MOST).collect(), last)
}

/// Whether a screen reader listens to a window's tree, and the tree as it
/// was sent.
#[derive(Debug, Default)]
pub(crate) struct Listener {
    wanted: bool,
    /// A reader began to listen and was sent no whole tree since: what the
    /// app sends until its whole tree comes would build on a tree the
    /// reader never had.
    owed: bool,
    described: Described,
}

impl Listener {
    /// Takes whether a reader listens, as the window server says it, and
    /// whether one `began` to since this was last called. Says whether the
    /// app is to be told: that a reader began or stopped. The window server
    /// stops a program whose 64 updates wait by saying nobody listens, and
    /// a reader that listens again is sent the whole tree, also where it
    /// stopped and began between two calls.
    pub(crate) fn listen(&mut self, wanted: bool, began: bool) -> bool {
        if wanted == self.wanted && !(wanted && began) {
            return false;
        }
        self.wanted = wanted;
        self.owed = wanted;
        self.described = Described::default();
        true
    }

    /// What the reader is sent of `update`, as JSON of at most `most`
    /// bytes: nothing while nobody listens, nor before the whole tree
    /// comes, nor for an update with nothing the reader reads.
    pub(crate) fn take(&mut self, update: TreeUpdate, most: usize) -> Option<Vec<u8>> {
        if !self.wanted || (self.owed && update.tree.is_none()) {
            return None;
        }
        self.owed = false;
        let update = self.described.apply(update);
        let silent = update.nodes.is_empty() && update.say.is_empty();
        if update.root.is_none() && update.focus.is_none() && silent {
            return None;
        }
        let (bytes, left_out) = fitted(update, most);
        // The reader never had what was left out, so it is not kept as
        // sent: the reader's asks of such a node are refused, and the
        // node's next change sends it whole.
        for id in left_out {
            self.described.nodes.remove(&NodeId(id.into()));
        }
        Some(bytes)
    }

    /// The request the reader's `action` of the node `node`, with
    /// `argument`, is, while a reader listens and the tree holds the node.
    pub(crate) fn request(
        &self,
        node: u32,
        action: accessibility::Action,
        argument: &str,
    ) -> Option<ActionRequest> {
        self.described.request(node, action, argument).filter(|_| self.wanted)
    }
}

/// The tree a screen reader keeps of a window, for a program that shows it.
#[derive(Debug)]
pub struct AsRead {
    listener: Listener,
    tree: Tree,
}

impl Default for AsRead {
    fn default() -> AsRead {
        let mut listener = Listener::default();
        listener.listen(true, true);
        AsRead { listener, tree: Tree::default() }
    }
}

impl AsRead {
    /// Takes `update` in, the first of which is to be the whole tree: those
    /// before it change nothing.
    pub fn apply(&mut self, update: TreeUpdate) {
        let sent = self.listener.take(update, WHOLE_MOST);
        if let Some(update) = sent.and_then(|bytes| Update::read(&bytes)) {
            self.tree.apply(update);
        }
    }

    /// The tree as it is now.
    #[must_use]
    pub fn tree(&self) -> &Tree {
        &self.tree
    }
}

/// The tree a screen reader makes of `update`, a window's whole tree, for
/// an app that shows its own: empty for an update that is not whole.
#[must_use]
pub fn as_read(update: TreeUpdate) -> Tree {
    let mut read = AsRead::default();
    read.apply(update);
    read.tree
}

#[cfg(test)]
mod tests;
