// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command palette and the shortcuts window (sections 9.9 and 20.5).
//!
//! Both are one popup of the window's, drawn from `layer`'s pieces: the
//! host shows the overlay as a surface of its own, placed under the
//! window's top (`host::surfaces`), so the app's widgets and their paths
//! stay as they were. The entries are the commands
//! `reachable()` lists, the nearest first, each reached by `reach()`, so
//! choosing one runs exactly what its key would, and one that cannot run
//! says why instead. The palette keeps its own query: while it is open it
//! takes every key first (`palette_key`) and every press of the pointer
//! (`palette_pointer`), and the focus, which it moves to its search field,
//! goes back to where it was when it closes.
//!
//! The palette lists the most recently run entry first, then the rest as
//! `reachable()` has them. The shortcuts window lists the commands that
//! have a key or a controller binding, grouped as the menus group them:
//! the standard groups, then the app's by the prefix of the command's ID.
//! When an entry is missing, compare the query with the entry's words and
//! keywords in the person's language and in English (`Entry::haystack`).

mod asked;
pub(in crate::host) mod layer;

use std::rc::Rc;

use dukui_platform::{Key, KeyEvent as PlatformKey, Named, Platform, PointerEvent, PointerKind};

use self::layer::Piece;
use super::keys::{Own, Reachable, Reached, node_at};
use super::surfaces::Overlay;
use super::{Common, WindowHost};
use crate::command::{AnyCommand, label_message};
use crate::element::{Act, Kind, Node};
use crate::i18n::Translations;
use crate::inspector::record::Via;
use crate::keymap;
use crate::layout::{Point, Rect, Size};
use crate::log;
use crate::widget::{Edge, SurfaceKind};
use crate::window_tree::NodeRef;
use crate::{CommandState, Standard, StandardGroup, Text};

/// How many lines of the list show at once.
const LINES: usize = 8;

/// Where the overlay is in the paths `overlay_hits` gives: its sheet is the
/// first, and the dialog the sheet's first child.
pub(super) const OVERLAY: usize = 1;

/// The standard groups in the order the menus list them.
const GROUPS: [StandardGroup; 10] = [
    StandardGroup::App,
    StandardGroup::File,
    StandardGroup::Edit,
    StandardGroup::View,
    StandardGroup::Navigate,
    StandardGroup::Object,
    StandardGroup::Window,
    StandardGroup::Format,
    StandardGroup::Code,
    StandardGroup::Media,
];

/// Which of the two the overlay is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The palette, whose Enter runs the choice.
    Commands,
    /// The shortcuts window, which only reads.
    Shortcuts,
}

impl Mode {
    /// The messages' prefix.
    fn prefix(self) -> &'static str {
        match self {
            Mode::Commands => "dukui-palette",
            Mode::Shortcuts => "dukui-shortcuts",
        }
    }
}

/// Where the menus put a command.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Group {
    /// One of the standard groups.
    Standard(StandardGroup),
    /// The app's, by the prefix of the command's ID.
    App(String),
}

/// A command the overlay lists.
struct Entry {
    /// The command's ID.
    id: &'static str,
    label: String,
    /// What the query is looked for in, lowercase: the label and the
    /// keywords in the person's language and in English.
    haystack: String,
    /// The sequences that reach it, as people write them.
    keys: Vec<String>,
    /// The controller buttons that reach it.
    gamepad: Vec<&'static str>,
    available: bool,
    /// Whether it is one of the values that a control offers.
    is_value: bool,
    /// Whether it shows only once the person searches: one of so many
    /// values that they would hide the commands.
    waits: bool,
    /// Why it cannot run.
    reason: Option<String>,
    group: Group,
    /// Whether a query of its owner listed it, and no control holds it.
    asked: bool,
    /// What `reach()` runs; none once it was taken.
    reached: Option<Reached>,
}

/// One line of the list.
#[derive(Clone, Copy)]
enum Line {
    /// The title of the group of the entry at this place in `shown`.
    Group(usize),
    /// The entry at this place in `shown`.
    Entry(usize),
}

/// The overlay while it is open.
struct Open {
    mode: Mode,
    query: String,
    entries: Vec<Entry>,
    /// The entries the query keeps, in the order the list shows them.
    shown: Vec<usize>,
    /// The choice, as a place in `shown`.
    chosen: usize,
    /// The first line of the list that shows.
    top: usize,
    /// The lines that show: the list's children.
    visible: Vec<Line>,
    /// The widget that had the focus.
    restore: Option<NodeRef>,
    /// The queries of choices that have not answered.
    waiting: Vec<asked::Waiting>,
}

/// What a window keeps of its palette.
#[derive(Default)]
pub(super) struct Palette {
    /// The commands the palette ran, each by ID and label, the latest
    /// first.
    recent: Vec<(&'static str, String)>,
    open: Option<Open>,
}

impl Open {
    /// Keeps the entries the query matches and puts the choice on the
    /// first. In the palette the most recently run come first; of the others
    /// those whose label begins with the query, then those that have a word
    /// that does, and of these the commands before the values of controls.
    fn filter(&mut self, recent: &[(&'static str, String)]) {
        let query = self.query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let entries = &self.entries;
        self.shown = (0..entries.len())
            .filter(|&index| words.iter().all(|word| entries[index].haystack.contains(word)))
            .filter(|&index| !words.is_empty() || !entries[index].waits)
            .collect();
        if self.mode == Mode::Commands {
            let rank = |index: &usize| {
                let entry = &entries[*index];
                let ran = recent
                    .iter()
                    .position(|(id, label)| *id == entry.id && *label == entry.label)
                    .unwrap_or(usize::MAX);
                (ran, how_far(&entry.haystack, &query), entry.is_value && !words.is_empty())
            };
            self.shown.sort_by_cached_key(rank);
        }
        self.chosen = 0;
        self.top = 0;
        self.arrange();
    }

    /// Moves the choice by `by` places, stopping at either end.
    fn step(&mut self, by: isize) {
        let last = self.shown.len().saturating_sub(1);
        self.chosen = self.chosen.saturating_add_signed(by).min(last);
        self.arrange();
    }

    /// Makes the lines of the list and scrolls them so the choice shows.
    fn arrange(&mut self) {
        let mut lines = Vec::new();
        let mut at_choice = 0;
        let mut previous: Option<&Group> = None;
        for (place, &index) in self.shown.iter().enumerate() {
            let group = &self.entries[index].group;
            if self.mode == Mode::Shortcuts && previous != Some(group) {
                lines.push(Line::Group(place));
            }
            previous = Some(group);
            if place == self.chosen {
                at_choice = lines.len();
            }
            lines.push(Line::Entry(place));
        }
        // A group's title stays with the first entry that shows under it.
        let mut least = at_choice;
        if at_choice > 0 && matches!(lines[at_choice - 1], Line::Group(_)) {
            least -= 1;
        }
        if least < self.top {
            self.top = least;
        } else if at_choice >= self.top + LINES {
            self.top = at_choice + 1 - LINES;
        }
        self.top = self.top.min(lines.len().saturating_sub(LINES));
        self.visible = lines.into_iter().skip(self.top).take(LINES).collect();
    }
}

/// Where the menus put the command `id`.
fn group_of(id: &str) -> Group {
    match Standard::from_id(id) {
        Some(standard) => Group::Standard(standard.group()),
        None => Group::App(id.split('.').next().unwrap_or_default().to_owned()),
    }
}

/// How far `haystack`, which begins with the label, is from what the person
/// typed: 0 where it begins with that, 1 where a word in it does, else 2.
fn how_far(haystack: &str, query: &str) -> u8 {
    let query = query.trim();
    let begins = |(at, _): (usize, &str)| {
        haystack[..at].chars().next_back().is_none_or(|before| !before.is_alphanumeric())
    };
    if haystack.starts_with(query) {
        0
    } else if haystack.match_indices(query).any(begins) {
        1
    } else {
        2
    }
}

/// The most values of one control that the palette lists before the person
/// searches, and the most it lists at all: a list of thousands is searched
/// in the control itself, which has a search made for it.
const FEW_VALUES: usize = 8;
const MOST_VALUES: usize = 1_000;

/// One of the values that a control offers, as the palette lists it.
struct Offered {
    words: Text,
    /// Whether it shows only once the person searches.
    waits: bool,
}

impl WindowHost {
    /// Opens the command palette over the window.
    pub(super) fn open_palette<P: Platform>(&mut self, app: &mut Common<P>) {
        self.open_overlay(app, Mode::Commands);
    }

    /// Opens the window that lists the shortcuts.
    pub(super) fn show_shortcuts<P: Platform>(&mut self, app: &mut Common<P>) {
        self.open_overlay(app, Mode::Shortcuts);
    }

    /// Whether the palette or the shortcuts window is open.
    pub(super) fn palette_open(&self) -> bool {
        self.palette.open.is_some()
    }

    /// The app's own view, which the stack holds first.
    pub(super) fn app_view(&self) -> Option<Rc<Node>> {
        self.view.as_ref()?.children.first().cloned()
    }

    /// Whether an overlay is open, which then takes the focus asks of the
    /// app's components for the place the focus returns to.
    pub(super) fn overlay_restores_focus(&mut self, path: &[usize]) -> bool {
        match &mut self.palette.open {
            Some(open) => {
                open.restore = self.tree.node_ref(path);
                true
            }
            None => self.emoji_restores_focus(path),
        }
    }

    fn open_overlay<P: Platform>(&mut self, app: &mut Common<P>, mode: Mode) {
        if self.palette.open.is_some() || self.emoji_is_open() {
            return;
        }
        let Some(view) = self.view.clone() else { return };
        let restore = self.tree.focused_ref();
        let mut entries = self.overlay_entries(app, &view, mode);
        let waiting = self.ask_choices(app, &view, mode, &mut entries);
        let mut open = Open {
            mode,
            query: String::new(),
            entries,
            shown: Vec::new(),
            chosen: 0,
            top: 0,
            visible: Vec::new(),
            restore,
            waiting,
        };
        open.filter(&self.palette.recent);
        self.palette.open = Some(open);
        self.reshow(app);
        self.lay_out(app);
        self.tree.show_ring(true);
    }

    /// Shows the overlay as it is now: its surface's content is made again.
    pub(super) fn reshow<P: Platform>(&mut self, app: &mut Common<P>) {
        let overlay = match &self.palette.open {
            Some(open) => Some(self.palette_surface(open)),
            None => self.emoji_surface(),
        };
        self.surfaces.overlay = overlay;
        self.surfaces.overlay_version += 1;
        self.show_stack(app);
    }

    /// Shows the stack again, with the layers as they are now.
    pub(super) fn show_stack<P: Platform>(&mut self, app: &mut Common<P>) {
        let Some(shown) = self.app_view() else { return };
        let view = self.stacked(app, &shown, false);
        self.show_whole(app, view);
    }

    /// The window's size in logical pixels.
    pub(super) fn window_size(&self) -> Size {
        let text_size = self.tree.env().text_size;
        Size::new(f64::from(self.size.width) / text_size, f64::from(self.size.height) / text_size)
    }

    /// The palette's surface: under the window's top edge, in the middle,
    /// or under a dialog's, over the dialog the focus was in, whose
    /// commands it lists.
    fn palette_surface(&self, open: &Open) -> Overlay {
        // The widget may be gone with its surface, whose place this one then
        // has: a palette in whose stead the shortcuts window opens, over a
        // window with nothing to give the focus back to.
        let before = open.restore.as_ref().and_then(|before| self.tree.find(before));
        let within = self.surface_of(before.as_deref());
        let over = within
            .and_then(|root| self.surface_area(root))
            .unwrap_or_else(|| Rect::new(Point::default(), self.window_size()));
        Overlay {
            content: self.overlay_node(open),
            anchor: over,
            within,
            kind: SurfaceKind::Popup {
                anchor: None,
                anchor_edge: Edge::Top,
                gravity: Edge::Bottom,
                offset: (0.0, layer::top(over.size.height)),
                grab: true,
                pointer: true,
            },
        }
    }

    /// Takes the overlay's surface away, as its widget dismissed it: the
    /// palette or the picker closes as Escape closes it.
    pub(super) fn close_overlay_surface<P: Platform>(&mut self, app: &mut Common<P>) {
        if self.palette.open.is_some() {
            self.close_overlay(app);
        } else {
            self.finish_emoji(app, None);
        }
    }

    /// Closes the overlay and gives the focus back to where it was.
    fn close_overlay<P: Platform>(&mut self, app: &mut Common<P>) {
        let Some(open) = self.palette.open.take() else { return };
        // Nobody would read what their queries answer.
        for waiting in &open.waiting {
            app.runtime.give_up_call(&waiting.chain);
        }
        self.overlay_closed(app, open.restore.as_ref());
    }

    /// Takes the surface of the overlay that closed away, and gives the
    /// focus back to `restore`, the widget that had it when the overlay
    /// opened, or else to the window's first stop. A modal dialog that
    /// opened over the overlay keeps the focus, and gives it back there
    /// when it closes.
    pub(super) fn overlay_closed<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        restore: Option<&NodeRef>,
    ) {
        let layer = self.overlay_layer();
        let kept = layer.is_some_and(|layer| self.surfaces.blocked(&[layer]));
        if let Some(layer) = layer {
            self.surfaces.hand_on(layer, restore);
        }
        self.reshow(app);
        self.lay_out(app);
        if kept {
            return;
        }
        match restore {
            Some(before) => self.tree.return_focus(before),
            None => self.tree.focus_first(),
        };
    }

    /// Takes `key` while an overlay is open. Returns whether it was taken.
    pub(super) fn palette_key<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        key: &PlatformKey,
    ) -> bool {
        if self.palette.open.is_none() {
            return false;
        }
        if !key.pressed {
            return true;
        }
        let held = key.modifiers;
        let commands = held.control || held.alt || held.logo;
        let toggles = commands
            && self
                .tree
                .env()
                .keymap
                .style_keys(keymap::PALETTE)
                .iter()
                .any(|keys| matches!(keys.as_slice(), [only] if keymap::matches(only, key)));
        match &key.key {
            _ if toggles => self.close_overlay(app),
            Key::Named(Named::Escape) => self.close_overlay(app),
            Key::Named(Named::Enter) => self.run_chosen(app),
            _ => self.edit_query(key, commands),
        }
        if self.palette.open.is_some() {
            self.reshow(app);
        }
        true
    }

    /// Moves the choice or changes the query as `key` says.
    fn edit_query(&mut self, key: &PlatformKey, commands: bool) {
        let Palette { recent, open: Some(open) } = &mut self.palette else { return };
        match &key.key {
            Key::Named(Named::Up) => open.step(-1),
            Key::Named(Named::Down) => open.step(1),
            Key::Named(Named::Backspace) => {
                if open.query.pop().is_some() {
                    open.filter(recent);
                }
            }
            _ => {
                let typed = key.text.as_deref().filter(|_| !commands).unwrap_or_default();
                let before = open.query.len();
                open.query.extend(typed.chars().filter(|typed| !typed.is_control()));
                if open.query.len() != before {
                    open.filter(recent);
                }
            }
        }
    }

    /// Takes the pointer's `event` while an overlay is open: a press on an
    /// entry chooses it, and in the palette runs it; one outside the
    /// dialog closes it. Returns whether the event was taken.
    pub(super) fn palette_pointer<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        event: &PointerEvent,
    ) -> bool {
        if self.palette.open.is_none() {
            return false;
        }
        let PointerKind::Button { pressed: true, .. } = event.kind else { return true };
        self.lay_out(app);
        let text_size = self.tree.env().text_size;
        let chain = self.overlay_hits(Point::new(event.x / text_size, event.y / text_size));
        let line = chain.iter().find(|path| path.len() == 4 && path[..3] == [OVERLAY, 0, 1]);
        let Some(open) = &mut self.palette.open else { return true };
        let Some(Line::Entry(place)) = line.and_then(|path| open.visible.get(path[3]).copied())
        else {
            return true;
        };
        open.chosen = place;
        open.arrange();
        if open.mode == Mode::Commands {
            self.run_chosen(app);
        }
        if self.palette.open.is_some() {
            self.reshow(app);
        }
        true
    }

    /// Runs the entry the choice is on, as its control would, once the
    /// palette is closed and the focus is back.
    fn run_chosen<P: Platform>(&mut self, app: &mut Common<P>) {
        let Some(open) = &mut self.palette.open else { return };
        if open.mode != Mode::Commands {
            return;
        }
        let Some(&index) = open.shown.get(open.chosen) else { return };
        let entry = &mut open.entries[index];
        let (id, label) = (entry.id, entry.label.clone());
        let asked = entry.asked;
        let reached = entry.reached.take();
        self.palette.recent.retain(|(kept, words)| !(*kept == id && *words == label));
        self.palette.recent.insert(0, (id, label));
        self.close_overlay(app);
        let (Some(reached), Some(view)) = (reached, self.view.clone()) else { return };
        // The view may have changed while the palette was open: the entry
        // runs as the view offers its command now, or not at all.
        let now = if asked {
            self.asked_again(app, &view, reached)
        } else {
            self.reached_again(app, &view, &reached)
        };
        match now {
            Some(now) => {
                app.runtime.arrives_by(Via::Palette);
                self.reach(app, &view, now);
            }
            None => log::debug(format_args!("{id} is no longer offered; it is not run")),
        }
    }

    /// Where `was`, reached when the palette opened, is reached in `view`
    /// now: at the same place if it is still offered there, or else at the
    /// nearest place that offers the same command.
    fn reached_again<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        was: &Reached,
    ) -> Option<Reached> {
        let same = |now: &Reached| match (was, now) {
            (Reached::Act(_, then), Reached::Act(_, act)) => then.command.same(&*act.command),
            (Reached::Keyed(at, then), Reached::Keyed(to, command)) => {
                at == to && then.same(&**command)
            }
            (Reached::Own(then), Reached::Own(own)) => then == own,
            (Reached::Standard(then, _), Reached::Standard(standard, _)) => then == standard,
            _ => false,
        };
        let offered: Vec<Reached> = self
            .listed_reachable(app, view, Mode::Commands)
            .into_iter()
            .map(|(reachable, _)| reachable.reached)
            .filter(|now| same(now))
            .collect();
        let here = |now: &&Reached| matches!((was, now), (Reached::Act(then, _), Reached::Act(path, _)) if then == path);
        let at = offered.iter().position(|now| here(&now)).unwrap_or(0);
        offered.into_iter().nth(at)
    }

    /// The overlay's elements for what `open` holds.
    fn overlay_node(&self, open: &Open) -> Rc<Node> {
        let env = self.tree.env();
        let prefix = open.mode.prefix();
        let message = |name: &str| env.text(&Text::message(format!("{prefix}-{name}")));
        let field = Piece::Field {
            name: message("search"),
            query: open.query.clone(),
            placeholder: message("placeholder"),
        };
        let mut rows: Vec<Piece> = open
            .visible
            .iter()
            .map(|line| match *line {
                Line::Group(place) => {
                    Piece::Group(self.group_title(&open.entries[open.shown[place]].group))
                }
                Line::Entry(place) => {
                    let entry = &open.entries[open.shown[place]];
                    Piece::Entry(self.listed(open.mode, entry, place == open.chosen))
                }
            })
            .collect();
        if rows.is_empty() {
            rows.push(Piece::Empty(message("none")));
        }
        layer::overlay(self.window_size().width, message("title"), field, rows)
    }

    /// How `entry` reads in the list.
    fn listed(&self, mode: Mode, entry: &Entry, chosen: bool) -> layer::Entry {
        let env = self.tree.env();
        let (keys, description) = match mode {
            Mode::Commands => {
                (entry.keys.first().cloned().unwrap_or_default(), entry.reason.clone())
            }
            Mode::Shortcuts => {
                let buttons = entry.gamepad.join(", ");
                let controller = (!buttons.is_empty()).then(|| {
                    env.text(&Text::message("dukui-shortcuts-gamepad").arg("buttons", buttons))
                });
                (entry.keys.join(", "), entry.reason.clone().or(controller))
            }
        };
        layer::Entry {
            label: entry.label.clone(),
            keys,
            description,
            chosen,
            available: entry.available,
        }
    }

    /// The title of `group`.
    fn group_title(&self, group: &Group) -> String {
        match group {
            Group::Standard(standard) => {
                let name = format!("{standard:?}").to_lowercase();
                self.tree.env().text(&Text::message(format!("dukui-shortcuts-group-{name}")))
            }
            Group::App(prefix) => {
                let mut letters = prefix.chars();
                letters
                    .next()
                    .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
            }
        }
    }

    /// What a key reaches, and where `mode` is the palette, a command that
    /// a control holds with a value once for each value the control offers.
    fn listed_reachable<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        mode: Mode,
    ) -> Vec<(Reachable, Option<Offered>)> {
        let mut reachable: Vec<(Reachable, Option<Offered>)> = Vec::new();
        for entry in self.reachable(app, view) {
            let values = match (&entry.reached, mode) {
                (Reached::Act(path, act), Mode::Commands) => node_at(view, path)
                    .map_or_else(Vec::new, |node| values_of(node, act.command.id())),
                _ => Vec::new(),
            };
            let Reached::Act(path, held) = &entry.reached else {
                reachable.push((entry, None));
                continue;
            };
            if values.is_empty() || values.len() > MOST_VALUES {
                reachable.push((entry, None));
                continue;
            }
            let are_many = values.len() > FEW_VALUES;
            for (act, words) in values {
                let same = held.command.same(&*act.command);
                let keys = if same { entry.keys.clone() } else { Vec::new() };
                let reached = Reached::Act(path.clone(), act);
                let offered = Offered { words, waits: are_many && !same };
                reachable.push((Reachable { keys, given: false, reached }, Some(offered)));
            }
        }
        reachable
    }

    /// What the query is looked for in, lowercase: the label and the
    /// keywords in the person's language and in English.
    fn haystack(
        &self,
        english: &Translations,
        command: &dyn AnyCommand,
        label: &str,
        english_choice: Option<String>,
    ) -> String {
        let env = self.tree.env();
        let message = label_message(command);
        let keywords = |translations: &Translations| {
            command.message().and_then(|text| translations.attribute(&text, "keywords"))
        };
        [
            Some(label.to_owned()),
            keywords(&env.translations),
            Some(english.format(&message)),
            keywords(english),
            english_choice,
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        // The marks that keep a value's direction apart are not typed.
        .replace(['\u{2068}', '\u{2069}'], "")
    }

    /// Why a command in `state` cannot run, in the person's words.
    fn reason_of(&self, state: &CommandState) -> Option<String> {
        (!state.is_available()).then(|| {
            let why = state.reason().cloned();
            let why = why.unwrap_or_else(|| Text::message("dukui-palette-unavailable"));
            self.tree.env().text(&why)
        })
    }

    /// The commands the overlay lists, from what a key may reach now.
    fn overlay_entries<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        mode: Mode,
    ) -> Vec<Entry> {
        let english = Translations::new(&["en-US"], &app.shared.catalog);
        let mut seen: Vec<Box<dyn AnyCommand>> = Vec::new();
        let mut entries = Vec::new();
        for (Reachable { keys, reached, .. }, value) in self.listed_reachable(app, view, mode) {
            let own = match &reached {
                Reached::Own(own) => Some(*own),
                Reached::Standard(..) | Reached::Act(..) | Reached::Keyed(..) => None,
            };
            let standard = own.and_then(|own| Standard::from_id(own.id()));
            let command: &dyn AnyCommand = match (&reached, &standard) {
                (Reached::Standard(edit, _), _) => edit,
                (Reached::Act(_, act), _) => &*act.command,
                (Reached::Keyed(_, command), _) => &**command,
                (Reached::Own(_), Some(standard)) => standard,
                (Reached::Own(_), None) => continue,
            };
            if command.attributes().internal || command.message().is_none() {
                continue;
            }
            // What is typed in its field is sent from there alone.
            if mode == Mode::Commands && command.attributes().secret {
                continue;
            }
            if seen.iter().any(|kept| kept.same(command)) {
                continue;
            }
            seen.push(command.clone_command());
            let keys: Vec<String> = keys.iter().map(|keys| keymap::spelled(keys)).collect();
            let gamepad = command.attributes().gamepad.to_vec();
            if mode == Mode::Shortcuts && keys.is_empty() && gamepad.is_empty() {
                continue;
            }
            let state = match &reached {
                Reached::Standard(_, state) => state.clone(),
                Reached::Act(path, act) => app.runtime.act_state(self.root, view, path, act),
                Reached::Keyed(to, command) if !command.attributes().internal => {
                    app.runtime.state_at(*to, &**command).unwrap_or_else(CommandState::available)
                }
                Reached::Own(Own::Undo) => app.runtime.undo_state(Some(self.root), false),
                Reached::Own(Own::Redo) => app.runtime.undo_state(Some(self.root), true),
                Reached::Own(own) => self.tabs.state_of(*own),
                Reached::Keyed(..) => CommandState::available(),
            };
            // Undo and Redo read as the step they would undo or redo.
            let step = match own {
                Some(Own::Undo) => self.undo_names(app, false).into_iter().next(),
                Some(Own::Redo) => self.undo_names(app, true).into_iter().next(),
                _ => None,
            };
            let env = self.tree.env();
            // One choice of a command reads with that choice, or the
            // entries for its other choices would read the same.
            let (is_value, waits) = (value.is_some(), value.as_ref().is_some_and(|v| v.waits));
            let choice = value.map(|value| value.words).or_else(|| command.choice());
            let label = step.unwrap_or_else(|| match &choice {
                Some(choice) => {
                    let name = env
                        .command_attribute(command, "title")
                        .unwrap_or_else(|| env.label(command));
                    let words = Text::message("dukui-palette-choice")
                        .arg("name", name)
                        .arg("choice", env.text(choice));
                    env.text(&words)
                }
                None => env.label(command),
            });
            let english_choice = choice.as_ref().map(|choice| english.format(choice));
            let haystack = self.haystack(&english, command, &label, english_choice);
            let reason = self.reason_of(&state);
            let group = group_of(command.id());
            entries.push(Entry {
                id: command.id(),
                label,
                haystack,
                keys,
                gamepad,
                available: state.is_available(),
                is_value,
                waits,
                reason,
                group,
                asked: false,
                reached: Some(reached),
            });
        }
        if mode == Mode::Shortcuts {
            let mut apps: Vec<Group> = Vec::new();
            for entry in &entries {
                if matches!(entry.group, Group::App(_)) && !apps.contains(&entry.group) {
                    apps.push(entry.group.clone());
                }
            }
            let rank = |group: &Group| match group {
                Group::Standard(standard) => {
                    GROUPS.iter().position(|kept| kept == standard).unwrap_or(0)
                }
                Group::App(_) => {
                    GROUPS.len() + apps.iter().position(|kept| kept == group).unwrap_or(0)
                }
            };
            entries.sort_by_key(|entry| rank(&entry.group));
        }
        entries
    }
}

#[cfg(all(test, feature = "testing"))]
mod asked_tests;
#[cfg(all(test, feature = "testing"))]
mod tests;
/// The values the element `node` offers for the command `id`: its own, or
/// else those of the controls it is made of, as a row of radio buttons is.
fn values_of(node: &Node, id: &str) -> Vec<(Act, Text)> {
    let kind = match &node.kind {
        Kind::Widget(kind) => kind,
        Kind::Empty | Kind::Part(_) => return Vec::new(),
    };
    if kind.command().is_some_and(|act| act.command.id() != id) {
        return Vec::new();
    }
    let mut values = kind.values();
    if values.is_empty() && kind.command().is_some() {
        values = node.children.iter().flat_map(|child| values_of(child, id)).collect();
    }
    values.retain(|(act, _)| act.command.id() == id);
    values
}
