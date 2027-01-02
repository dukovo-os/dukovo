// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the screen reader reads (section 17 of the design): each widget's
//! [`Node`] of the accessibility tree, with its [`Role`], its name and
//! value, its [`State`]s and the [`Action`]s it offers.
//!
//! A widget fills its node in the pass that lays it out; DukUI adds what
//! the element's modifiers say (`.accessible_name`, `.description`,
//! `.heading_level`, `.read_as_one`) and the node's bounds on the screen,
//! after every transform. The adapter maps the tree to AccessKit, and the
//! Wayland platform maps AccessKit to version 2 of the reader's protocol.
//! When a reader reads a control wrongly, compare the node this module's
//! tests build with the tree `WindowTree::access_nodes` gives for the
//! window.

use std::ops::{Range, RangeInclusive};
use std::rc::Rc;

use dukui_text::Laid;

use crate::Text;
use crate::command::{AnyCommand, control_label};
use crate::layout::{Point, Rect, Size, Vector};
use crate::window_tree::env::Env;

/// What an element is to the screen reader (section 17.8). Tests name
/// roles to find elements; a role of a later version breaks no app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Role {
    /// A window.
    Window,
    /// A dialog or a popover.
    Dialog,
    /// A task dialog.
    AlertDialog,
    /// A split's pane, or a navigation pane's region.
    Pane,
    /// A command bar or a format bar.
    Toolbar,
    /// The menu bar.
    MenuBar,
    /// A status bar.
    StatusBar,
    /// A breadcrumb.
    Navigation,
    /// A menu or a context menu.
    Menu,
    /// An item of a menu.
    MenuItem,
    /// An item of a menu that is checked or not.
    CheckMenuItem,
    /// One item of a menu's group of choices.
    RadioMenuItem,
    /// The line between two panes, which moves, or between groups of a
    /// menu's items.
    Separator,
    /// A section, a form row, a button row, a page, a group read as one,
    /// several choices.
    Group,
    /// A heading.
    Heading,
    /// Text that is not a heading.
    Label,
    /// A link.
    Link,
    /// A picture, an icon or a swatch with a description.
    Image,
    /// A button.
    Button,
    /// A toggle shown as a button.
    ToggleButton,
    /// A button that opens a popover or a menu.
    PopupButton,
    /// A toggle.
    CheckBox,
    /// A toggle shown as a switch.
    Switch,
    /// The choices of a radio group.
    RadioGroup,
    /// One choice of a radio group.
    RadioButton,
    /// A combo box.
    ComboBox,
    /// A slider.
    Slider,
    /// A stepper or a number field.
    SpinButton,
    /// A progress bar.
    ProgressBar,
    /// A meter.
    Meter,
    /// A field for text.
    TextField,
    /// A search field.
    SearchField,
    /// A password field.
    PasswordField,
    /// A date field.
    DateField,
    /// A time field.
    TimeField,
    /// Rich text, or a read-only editor.
    Document,
    /// A list.
    List,
    /// A row of a list.
    ListItem,
    /// A grid list or a calendar.
    Grid,
    /// A cell of a grid list or a calendar.
    GridCell,
    /// A table.
    Table,
    /// A row of a table.
    Row,
    /// A cell of a table.
    Cell,
    /// A column's header.
    ColumnHeader,
    /// A row's header.
    RowHeader,
    /// A tree.
    Tree,
    /// An item of a tree.
    TreeItem,
    /// The tabs of a tab view.
    TabList,
    /// One tab.
    Tab,
    /// A tab's page.
    TabPanel,
    /// A chart.
    Chart,
    /// A video.
    Video,
    /// A web view.
    WebView,
    /// An info bar for an error.
    Alert,
    /// An info bar, the undo bar or a live status text.
    Status,
    /// A tooltip or a hover card.
    Tooltip,
    /// A canvas that is a picture.
    Canvas,
    /// A GPU view that is a picture.
    GpuView,
}

/// How soon the screen reader says what it is given (section 17.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Politeness {
    /// After the reader finishes what it is saying.
    Polite,
    /// At once, over what it is saying: for errors.
    Assertive,
}

/// What the screen reader may ask an element to do (section 22.3).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Action {
    /// Its default action: a button's press.
    Default,
    /// One step up.
    Increment,
    /// One step down.
    Decrement,
    /// Take the focus.
    Focus,
    /// Scroll so that it shows.
    ScrollIntoView,
    /// Set its value.
    SetValue(f64),
    /// Put this text in the place of what it holds, as a field of a web page
    /// takes it.
    SetText(String),
    /// Select this range of its text, in bytes.
    SetSelection(Range<usize>),
    /// Open its context menu.
    ShowMenu,
    /// Open what it holds.
    Expand,
    /// Close what it holds.
    Collapse,
    /// Start playing what it shows, as an animated picture does.
    Play,
    /// Stop playing what it shows.
    Pause,
    /// Show its data as a table, as a chart does.
    ShowTable,
    /// Tick it, or take its tick away, where its default action does
    /// something else, as that of a list's row which opens does.
    Tick,
}

/// The named action that offers [`Action::Play`], which AccessKit has no
/// action for.
pub(crate) const PLAY_ID: &str = "dukui.image.play";

/// The named action that offers [`Action::Pause`].
pub(crate) const PAUSE_ID: &str = "dukui.image.pause";

/// The named action that offers [`Action::ShowTable`].
pub(crate) const TABLE_ID: &str = "dukui.chart.table";

/// The named action that offers [`Action::Tick`].
pub(crate) const TICK_ID: &str = "dukui.list.tick";

/// The named action of what zooms that offers [`Action::Increment`], which
/// a reader offers without saying what it does.
pub(crate) const CLOSER_ID: &str = "dukui.zoom.in";

/// The named action of what zooms that offers [`Action::Decrement`].
pub(crate) const FARTHER_ID: &str = "dukui.zoom.out";

/// A state an element is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum State {
    /// It has the keyboard's focus.
    Focused,
    /// It is selected.
    Selected,
    /// It is checked.
    Checked,
    /// It is partly checked: some of what it stands for is.
    Mixed,
    /// What it holds shows.
    Expanded,
    /// What it holds is hidden.
    Collapsed,
    /// It cannot be used now.
    Disabled,
    /// Its value is refused.
    Invalid,
    /// It is busy.
    Busy,
    /// What it holds can be read and selected, and not changed.
    ReadOnly,
}

/// One line of laid-out text, which the reader moves through by
/// character, word and line, as Parley gives no AccessKit text of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    /// The line's text.
    pub text: String,
    /// Where it is, in the window before any transform, in logical pixels.
    pub rect: Rect,
    /// The byte offset in `text` where each character ends.
    pub character_ends: Vec<usize>,
    /// The byte offset in `text` where each word starts.
    pub word_starts: Vec<usize>,
}

impl TextRun {
    /// The lines of `text` as `laid` lays it out with its top left at
    /// `origin`, a run each: a widget that draws text gives these with its
    /// node, `origin` being where it draws the text (`AccessCx::bounds`,
    /// or inside it). A line holds the bytes an ellipsis trimmed away too,
    /// so the reader reads the whole text.
    #[must_use]
    pub fn lines(text: &str, laid: &Laid, origin: Point) -> Vec<TextRun> {
        TextRun::lines_with_words(text, laid, origin, &laid.word_starts())
    }

    /// The lines of `text` as [`TextRun::lines`] gives them, with words
    /// starting at `starts`, byte offsets of `text` in order: a text
    /// control gives those its own Ctrl+arrows stop at.
    #[must_use]
    pub fn lines_with_words(
        text: &str,
        laid: &Laid,
        origin: Point,
        starts: &[usize],
    ) -> Vec<TextRun> {
        let ends = laid.character_ends();
        let moved = Vector::new(origin.x, origin.y);
        laid.lines()
            .iter()
            .filter_map(|line| {
                let range = line.range.clone();
                let words = text.get(range.clone())?;
                let drawn = laid
                    .range_rects(range.clone())
                    .into_iter()
                    .reduce(|all, rect| all.union(&rect));
                let rect = drawn.map_or(
                    Rect::new(Point::new(0.0, line.top), Size::new(0.0, line.height)),
                    |drawn| {
                        Rect::new(
                            Point::new(drawn.left(), line.top),
                            Size::new(drawn.width(), line.height),
                        )
                    },
                );
                Some(TextRun {
                    text: words.to_owned(),
                    rect: Rect::new(rect.origin + moved, rect.size),
                    // Found by halving: a text of 10,000 lines asks for each.
                    character_ends: within(&ends, range.start + 1..range.end + 1, range.start),
                    word_starts: within(starts, range.clone(), range.start),
                })
            })
            .collect()
    }
}

/// The places of `sorted` in `range`, counted from `start`.
fn within(sorted: &[usize], range: Range<usize>, start: usize) -> Vec<usize> {
    let first = sorted.partition_point(|place| *place < range.start);
    let places = sorted[first..].iter().take_while(|place| **place < range.end);
    places.map(|place| place - start).collect()
}

/// One node of the accessibility tree, which a widget fills.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    role: Option<Role>,
    name: Option<Text>,
    description: Option<Text>,
    undescribed: bool,
    value_text: Option<Text>,
    value: Option<(f64, RangeInclusive<f64>)>,
    states: Vec<State>,
    disabled_reason: Option<Text>,
    actions: Vec<Action>,
    commands: Vec<(String, Text)>,
    heading_level: Option<u8>,
    level: Option<usize>,
    shortcut: Option<String>,
    text_runs: Vec<TextRun>,
    /// For a group read as one with no name of its own: its parts' names,
    /// which the adapter joins in the person's language.
    parts: Vec<Text>,
    reads_content: bool,
    leaves_content_out: bool,
    /// Whether, reading its content, it is named by the first of its
    /// parts' names, its title, in place of the name it was given.
    named_by_title: bool,
    value_parts: Vec<Text>,
    /// Whether the node labels the one after it in its parent.
    labels_next: bool,
    /// Whether the widget draws its name.
    shows_name: bool,
    /// The number of the node whose text names this one.
    labelled_by: Option<u32>,
    /// The number of the node that describes this one: the tooltip that
    /// shows for it.
    described_by: Option<u32>,
    /// The selection in its text: its anchor and its head, in bytes.
    text_selection: Option<(usize, usize)>,
    /// Whether its text has several lines, as a text area's does.
    multiline: bool,
    /// Its place among its siblings, from 1, and how many there are.
    position: Option<(usize, usize)>,
    /// The words of the count a badge shows, which a row it is in reads
    /// at the end of its description.
    badge_words: Option<Text>,
    /// Whether it is a list's row, which, read as one, is named by its
    /// first text and described by the rest of what it shows.
    row: bool,
    /// Whether it opens and closes what the list's row it is in stands for.
    fold: Option<RowFold>,
    /// Whether it stands in a line of text, and is as tall as the line.
    in_line: bool,
    /// For a node with no description of its own: the words it is
    /// described by, which the adapter joins in the person's language.
    description_parts: Vec<Text>,
    /// What a node of another program's says, which stands for all that this
    /// one would say but its place, its text and its parts.
    grafted: Option<Rc<accesskit::Node>>,
    /// The nodes of the parts of what the widget draws, each read as a
    /// node of its own under this one.
    part_nodes: Vec<PartNode>,
    /// The children that are read among the parts, as
    /// [`Node::take_children_among`] gives them.
    children_among: Vec<(usize, usize)>,
}

/// What a part of a list's row that opens and closes what the row stands
/// for tells the row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RowFold {
    pub(crate) open: bool,
    /// Whether its command can run, and the reason where it cannot.
    pub(crate) usable: bool,
    pub(crate) reason: Option<Text>,
}

/// A node a widget writes for a part of what it draws, which has no widget
/// of its own: a bar of a chart, a day of a month (section 22.2).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PartNode {
    /// What names the part from view to view, so it keeps its number.
    pub(crate) key: u64,
    /// Where it is, in the window before any transform, in logical pixels.
    pub(crate) rect: Rect,
    pub(crate) node: Rc<Node>,
}

impl Node {
    /// Adds a node of its own for a part of what the widget draws, which
    /// the screen reader moves between as it moves between widgets: a bar
    /// of a chart, a square of a board, a day of a month (section 22.2).
    /// `rect` is where the part is, in the window's logical pixels as
    /// `AccessCx::bounds` gives the widget's own; `node` says the rest, its
    /// own parts included. `key` names the part from view to view, so the
    /// reader keeps its place on it while the widget draws it again. An
    /// action the reader asks of the part reaches the widget as
    /// `Event::Action`, with `key` in `EventCx::part`.
    pub fn add_part(&mut self, key: u64, rect: Rect, node: Node) {
        self.add_kept_part(key, rect, Rc::new(node));
    }

    /// Adds a part whose node the widget keeps: while it gives the same one,
    /// nothing is made of it again for the reader.
    pub(crate) fn add_kept_part(&mut self, key: u64, rect: Rect, node: Rc<Node>) {
        self.part_nodes.push(PartNode { key, rect, node });
    }

    /// Has the child `index` read after the parts added so far, and before
    /// those added later. Without it every child is read before the parts.
    pub(crate) fn add_child_here(&mut self, index: usize) {
        self.children_among.push((index, self.part_nodes.len()));
    }

    /// The children that are read among the parts, each with how many parts
    /// are before it.
    pub(crate) fn take_children_among(&mut self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.children_among)
    }

    /// The nodes of the widget's parts, which the window numbers and
    /// places under the widget's own.
    pub(crate) fn take_part_nodes(&mut self) -> Vec<PartNode> {
        std::mem::take(&mut self.part_nodes)
    }

    /// The nodes of the parts, as [`Node::take_part_nodes`] gives them.
    pub(crate) fn part_nodes(&self) -> &[PartNode] {
        &self.part_nodes
    }

    /// Has the reader told what `node`, which came from another program, says.
    pub(crate) fn graft(&mut self, node: accesskit::Node) {
        self.grafted = Some(Rc::new(node));
    }

    /// The node of another program's that it stands for.
    pub(crate) fn grafted(&self) -> Option<&Rc<accesskit::Node>> {
        self.grafted.as_ref()
    }

    /// Says what the element is.
    pub fn set_role(&mut self, role: Role) {
        self.role = Some(role);
    }

    /// What the element is; a node with none is not read by itself, and
    /// the reader reads its children in its place.
    #[must_use]
    pub fn role(&self) -> Option<Role> {
        self.role
    }

    /// Names the element: a control's command's label, or its text.
    pub fn set_name(&mut self, name: impl Into<Text>) {
        self.name = Some(name.into());
    }

    /// Names a control by the label of `command`, which it sends. A command
    /// without a label leaves it to the view to name the control, and a
    /// control nobody names fails the accessibility check.
    pub(crate) fn name_by_command(&mut self, command: &dyn AnyCommand) {
        self.name = control_label(command);
    }

    /// Says that the person sees the name, since the widget draws it: a
    /// name the view gives in its place must hold it (section 17.7).
    pub(crate) fn show_name(&mut self) {
        self.shows_name = true;
    }

    pub(crate) fn shows_name(&self) -> bool {
        self.shows_name
    }

    /// The element's name.
    #[must_use]
    pub fn name(&self) -> Option<&Text> {
        self.name.as_ref()
    }

    /// Says more than the name: what a row's other texts say, a badge.
    pub fn set_description(&mut self, description: impl Into<Text>) {
        self.description = Some(description.into());
    }

    /// Says that the node stands for a drawing that nothing describes,
    /// which the accessibility check reports.
    pub(crate) fn set_undescribed(&mut self) {
        self.undescribed = true;
    }

    pub(crate) fn undescribed(&self) -> bool {
        self.undescribed
    }

    /// Says what the count a badge shows means: "3 unread". A group read
    /// as one takes the words as the end of its description.
    pub(crate) fn set_badge_words(&mut self, words: impl Into<Text>) {
        self.badge_words = Some(words.into());
    }

    /// What the count a badge shows means.
    pub(crate) fn badge_words(&self) -> Option<&Text> {
        self.badge_words.as_ref()
    }

    /// Places it among a set, as a list's row: `position` of `count`,
    /// counted from 1, which the reader says as "3 of 41".
    pub fn set_position(&mut self, position: usize, count: usize) {
        self.position = Some((position, count));
    }

    /// Its place among a set, from 1, and how many there are.
    pub fn position(&self) -> Option<(usize, usize)> {
        self.position
    }

    /// The element's description.
    #[must_use]
    pub fn description(&self) -> Option<&Text> {
        self.description.as_ref()
    }

    /// Its value as words: a button's content, a field's text.
    pub fn set_value_text(&mut self, value: impl Into<Text>) {
        self.value_text = Some(value.into());
    }

    /// Its value as words.
    #[must_use]
    pub fn value_text(&self) -> Option<&Text> {
        self.value_text.as_ref()
    }

    /// Its value as a number, within `range`: a slider's, a progress bar's.
    pub fn set_value(&mut self, value: f64, range: RangeInclusive<f64>) {
        self.value = Some((value, range));
    }

    /// Its value as a number, with its range.
    #[must_use]
    pub fn value(&self) -> Option<(f64, RangeInclusive<f64>)> {
        self.value.clone()
    }

    /// Puts it in `state`.
    pub fn set_state(&mut self, state: State) {
        if !self.states.contains(&state) {
            self.states.push(state);
        }
    }

    /// Whether it is in `state`.
    #[must_use]
    pub fn has_state(&self, state: State) -> bool {
        self.states.contains(&state)
    }

    /// Disables it, saying why, which the reader reads with it.
    pub fn set_disabled(&mut self, reason: impl Into<Text>) {
        self.set_state(State::Disabled);
        self.disabled_reason = Some(reason.into());
    }

    /// Why it is disabled.
    #[must_use]
    pub fn disabled_reason(&self) -> Option<&Text> {
        self.disabled_reason.as_ref()
    }

    /// Offers `action` to the reader.
    pub fn add_action(&mut self, action: Action) {
        if !self.actions.contains(&action) {
            self.actions.push(action);
        }
    }

    /// The actions it offers.
    #[must_use]
    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    /// Takes the actions back that it offers, for an element that is only to
    /// be looked at.
    pub(crate) fn offer_nothing(&mut self) {
        self.actions.clear();
        self.commands.clear();
        if let Some(fold) = &mut self.fold {
            fold.usable = false;
        }
    }

    /// Offers the command `id`, labeled `label`, as a named action, once:
    /// a group read as one offers its parts' commands and controls so.
    pub(crate) fn add_command(&mut self, id: impl Into<String>, label: impl Into<Text>) {
        let id = id.into();
        if self.commands.iter().all(|(known, _)| *known != id) {
            self.commands.push((id, label.into()));
        }
    }

    /// The commands it offers by name, with their labels.
    pub(crate) fn commands(&self) -> &[(String, Text)] {
        &self.commands
    }

    /// Makes it a heading of `level`, from 1.
    pub fn set_heading_level(&mut self, level: u8) {
        self.role = Some(Role::Heading);
        self.heading_level = Some(level);
    }

    /// Its level as a heading.
    #[must_use]
    pub fn heading_level(&self) -> Option<u8> {
        self.heading_level
    }

    /// Puts it at `level` of the tree it is an item of, from 1 for the
    /// roots.
    pub fn set_level(&mut self, level: usize) {
        self.level = Some(level);
    }

    /// Its level in a tree.
    #[must_use]
    pub fn level(&self) -> Option<usize> {
        self.level
    }

    /// Gives the keys that run it, as the screen reader says them after
    /// its role (`Control+Up`): a custom widget's come from
    /// [`AccessCx::shortcut`](crate::widget::AccessCx::shortcut).
    pub fn set_shortcut(&mut self, keys: String) {
        self.shortcut = Some(keys);
    }

    /// The keys that run it, as [`Node::set_shortcut`] gave them.
    #[must_use]
    pub fn shortcut(&self) -> Option<&str> {
        self.shortcut.as_deref()
    }

    /// Adds a line of its text.
    pub fn add_text_run(&mut self, run: TextRun) {
        self.text_runs.push(run);
    }

    /// Says that the text field holds several lines, as a text area and a
    /// text editor do: the reader moves through it by line, and Enter
    /// breaks a line in it rather than submits it.
    pub fn set_multiline(&mut self) {
        self.multiline = true;
    }

    /// Whether the text field holds several lines.
    #[must_use]
    pub fn is_multiline(&self) -> bool {
        self.multiline
    }

    /// Its text, line by line.
    #[must_use]
    pub fn text_runs(&self) -> &[TextRun] {
        &self.text_runs
    }

    /// Its text's lines, for the window to move them where the node's
    /// transforms put them.
    pub(crate) fn text_runs_mut(&mut self) -> &mut [TextRun] {
        &mut self.text_runs
    }

    /// Says where the selection in its text is, as a text control's caret
    /// and selection: from `anchor` to `head`, where the caret is, in bytes
    /// of its text runs read one after another. The same two are the caret
    /// alone.
    pub(crate) fn set_text_selection(&mut self, anchor: usize, head: usize) {
        self.text_selection = Some((anchor, head));
    }

    /// Where the selection in its text is: its anchor and its head, in
    /// bytes of its text runs read one after another.
    pub(crate) fn text_selection(&self) -> Option<(usize, usize)> {
        self.text_selection
    }

    pub(crate) fn set_parts(&mut self, parts: Vec<Text>) {
        self.parts = parts;
    }

    /// The names of the parts of a group read as one, which its name is.
    pub(crate) fn parts(&self) -> &[Text] {
        &self.parts
    }

    /// The words it is known by, in the person's language: its name, or
    /// the names of its parts where it is a group read as one.
    pub(crate) fn words(&self, env: &Env) -> Option<String> {
        if let Some(name) = &self.name {
            return Some(env.text(name));
        }
        (!self.parts.is_empty()).then(|| joined(&self.parts, env))
    }

    /// Marks it as a list's row, which, read as one, is named by its first
    /// text, or the list's `.row_name`, and described by the rest of what
    /// it shows (section 13.1).
    pub(crate) fn set_row(&mut self) {
        self.row = true;
    }

    /// Says that it opens and closes what the list's row it is in stands
    /// for: a row that does neither itself takes it on, as the reader and
    /// the keyboard stop at the row.
    pub(crate) fn set_fold(&mut self, fold: RowFold) {
        self.fold = Some(fold);
    }

    pub(crate) fn fold(&self) -> Option<&RowFold> {
        self.fold.as_ref()
    }

    /// Takes `fold`, that of a part of this row, as the row's own, unless
    /// the row opens and closes by itself, as a tree's does.
    pub(crate) fn take_fold(&mut self, fold: &RowFold) {
        if self.has_state(State::Expanded) || self.has_state(State::Collapsed) {
            return;
        }
        self.set_state(if fold.open { State::Expanded } else { State::Collapsed });
        if fold.usable {
            self.add_action(if fold.open { Action::Collapse } else { Action::Expand });
        }
        // The row can be used for all else, so it is not disabled.
        self.add_to_description(fold.reason.clone());
    }

    /// Says that it stands in a line of text, as a sign beside a line of
    /// code: it is as tall as the line, however small that is for a finger,
    /// and a command does what it does.
    pub(crate) fn set_in_line(&mut self) {
        self.in_line = true;
    }

    /// Whether it stands in a line of text.
    pub(crate) fn is_in_line(&self) -> bool {
        self.in_line
    }

    /// Whether it is a list's row.
    pub(crate) fn is_row(&self) -> bool {
        self.row
    }

    /// Adds `words` after what the node already says of itself, so a
    /// tooltip or a hover card's text reads after the description a
    /// control has.
    pub(crate) fn add_to_description(&mut self, words: impl IntoIterator<Item = Text>) {
        let mut parts: Vec<Text> = match self.description.take() {
            Some(own) => vec![own],
            None => std::mem::take(&mut self.description_parts),
        };
        parts.extend(words);
        self.description_parts = parts;
    }

    pub(crate) fn set_description_parts(&mut self, parts: Vec<Text>) {
        self.description_parts = parts;
    }

    /// The words that describe it, in order, when it has no description of
    /// its own.
    pub(crate) fn description_parts(&self) -> &[Text] {
        &self.description_parts
    }

    /// Asks that the texts of the node's content be read as its value, in
    /// reading order, as a button's `.content(..)` is: the content's own
    /// nodes are then left out of the tree.
    pub(crate) fn read_content_as_value(&mut self) {
        self.reads_content = true;
    }

    pub(crate) fn reads_content(&self) -> bool {
        self.reads_content
    }

    /// Asks that the node's content not be read at all: it draws what the
    /// node's name says.
    pub(crate) fn leave_content_out(&mut self) {
        self.leaves_content_out = true;
    }

    pub(crate) fn leaves_content_out(&self) -> bool {
        self.leaves_content_out
    }

    /// Has a node that reads its content take the first of its parts'
    /// names, its title, as its name, and the rest as its value; the name
    /// it was given stays where it shows no text.
    pub(crate) fn name_by_title(&mut self) {
        self.named_by_title = true;
    }

    pub(crate) fn named_by_title(&self) -> bool {
        self.named_by_title
    }

    /// Says that the node is the label of the node after it, which the
    /// window tree links once it has numbered both.
    pub(crate) fn set_labels_next(&mut self) {
        self.labels_next = true;
    }

    pub(crate) fn labels_next(&self) -> bool {
        self.labels_next
    }

    pub(crate) fn set_labelled_by(&mut self, label: u32) {
        self.labelled_by = Some(label);
    }

    /// The number of the node whose text names this one.
    pub(crate) fn labelled_by(&self) -> Option<u32> {
        self.labelled_by
    }

    pub(crate) fn set_described_by(&mut self, tip: u32) {
        self.described_by = Some(tip);
    }

    /// The number of the node that describes this one.
    pub(crate) fn described_by(&self) -> Option<u32> {
        self.described_by
    }

    pub(crate) fn set_value_parts(&mut self, parts: Vec<Text>) {
        self.value_parts = parts;
    }

    /// The texts of the content that is read as the value; the adapter
    /// joins them with commas once they are formatted.
    pub(crate) fn value_parts(&self) -> &[Text] {
        &self.value_parts
    }
}

/// `parts` as one text for the reader, without those that say nothing, as
/// the empty preview of an empty note does.
pub(crate) fn joined(parts: &[Text], env: &Env) -> String {
    let parts = parts.iter().map(|part| env.text(part));
    parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::{Action, Node, Role, State};
    use crate::Text;

    #[test]
    fn a_slider_node_holds_what_the_rating_example_writes() {
        let mut node = Node::default();
        node.set_role(Role::Slider);
        node.set_name(Text::verbatim("Rating"));
        node.set_value(3.0, 0.0..=5.0);
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        node.add_action(Action::Increment);
        assert_eq!(node.role(), Some(Role::Slider));
        assert_eq!(node.name(), Some(&Text::verbatim("Rating")));
        assert_eq!(node.value(), Some((3.0, 0.0..=5.0)));
        assert_eq!(node.actions(), [Action::Increment, Action::Decrement]);
    }

    #[test]
    fn a_disabled_node_keeps_its_reason_and_a_heading_its_level() {
        let mut node = Node::default();
        node.set_disabled(Text::verbatim("Nothing is selected"));
        assert!(node.has_state(State::Disabled));
        assert_eq!(node.disabled_reason(), Some(&Text::verbatim("Nothing is selected")));
        node.set_heading_level(2);
        assert_eq!((node.role(), node.heading_level()), (Some(Role::Heading), Some(2)));
    }
}
