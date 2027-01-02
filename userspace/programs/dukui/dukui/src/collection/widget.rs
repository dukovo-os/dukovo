// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list's widget: where it is scrolled to, the heights of its rows, the
//! row the keyboard is on, and the folds of its sections (section 13.1).
//!
//! Its element's children are the rows the window host described for it:
//! those in view and a screen above and below, and the header pinned at
//! the top. Each layout measures them, keeps the row at the top where it
//! is while heights above it come to light, places them, and works out
//! which rows the next view of the list needs; when those are not the ones
//! it has, it asks the host for them ([`ListWidget::wanted`]).

use std::any::Any;
use std::cell::Cell;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use dukui_tokens::Resolved;

use crate::access;
use crate::element::{Act, ElementKind};
use crate::keep::{Kept, RowPlace};
use crate::key::ElementKey;
#[cfg(feature = "preview")]
use crate::layout::PageTurn;
use crate::layout::{
    Bar, Coasting, Edge, Point, Rect, ScrollOptions, ScrollPosition, Size, TRACK, Told, Vector,
    edge_speed,
};
use crate::render::Painter;
use crate::standard::Standard;
use crate::widget::{
    AccessCx, AnyWidget, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::{CommandState, Text};

use super::arranging::Look;
use super::by_position::Needs;
use super::described::Described;
use super::entries::{Entries, Entry};
use super::find::Find;
use super::frame::Frame;
use super::grid::{Across, Sideways};
use super::index::Index;
use super::list::ListKind;
use super::marks::Marks;
use super::news::News;
use super::press::Rest;
use super::rename::{Renaming, SlowClick};
use super::reveal::Revealing;
use super::row::RowKind;
use super::source::{Folds, Gesture, ListSource, Snapshot};
use super::state::Apart;
use super::steady::Still;
use super::ticks::{TickAsk, TickDrag, Ticked};
use super::visible::Reports;
use super::wide::Wide;

/// How tall a row is taken to be before one is measured.
pub(super) const FIRST_ESTIMATE: f64 = 24.0;

/// How tall the view is taken to be before the first layout, for the rows
/// the first fill describes.
pub(super) const FIRST_SCREEN: f64 = 1_000.0;

/// How far a length may pass another before it counts as larger.
pub(super) const SLACK: f64 = 1e-6;

/// How many screens from the end `.on_near_end` sends its command.
const NEAR_END_SCREENS: f64 = 2.0;

/// A gesture that waits for the button to lift, and the key of the item
/// pressed, which may move meanwhile.
type Deferred = (fn(usize) -> Gesture, ElementKey);

/// How many items a list has, and the last one's key.
type ItemsEnd = (usize, Option<ElementKey>);

/// How many of the rows there were are looked through, at most, for one
/// near the keyboard's that is still there once its own has left.
const NEAR_ROWS: usize = 10_000;

/// What has the keyboard, to be found again among other items.
struct Keyboard {
    was: Entry,
    /// Its key: a grid's is its item's, not its row's.
    key: EntryKey,
    /// The item at it, or the one after a header.
    item: Option<usize>,
}

/// A list's widget.
pub(crate) struct ListWidget {
    pub(super) source: Rc<dyn ListSource>,
    pub(super) scrolling: ScrollOptions,
    pub(super) look: Look,
    /// The room around the rows, as the last layout measured it.
    pub(super) inset: f64,
    /// The cells of a grid's rows, as the last layout set them. Those of a
    /// row come from `across`, for its section may have its own.
    pub(super) whole: Across,
    /// Whether a grid's rows stand side by side as columns, and how.
    pub(super) sideways: Sideways,
    /// Where rows wider than the view are across.
    pub(super) wide: Wide,
    /// Where the pointer is in the list, while it is over it.
    pub(super) pointer: Option<Point>,
    /// The entry under the pointer, and the cell of a grid's row.
    pub(super) hovered: Option<(Entry, usize)>,
    /// The item the pointer rests on, where one press opens (`press.rs`).
    pub(super) rest: Option<Rest>,
    /// The key of the item that opens when the button lifts, there.
    pub(super) opening: Option<ElementKey>,
    /// The part of a step that the wheel has turned with Ctrl held since the
    /// last whole one (`sizing.rs`).
    pub(super) turned: f64,
    /// Whether a finger has touched the list, for its check boxes.
    pub(super) fingers: bool,
    /// The frame being drawn, or that the last press may draw.
    pub(super) frame: Option<Frame>,
    pub(super) snapshot: Option<Snapshot>,
    pub(super) entries: Entries,
    /// Whether a row was measured, so the estimate is a row's height.
    pub(super) measured: bool,
    /// The entry each child shows, in order.
    pub(super) shown: Vec<Entry>,
    /// How far the content is scrolled, in logical pixels; past an end
    /// while it stretches.
    pub(super) offset: f64,
    /// The farthest it scrolls.
    pub(super) limit: f64,
    /// The view's size in the list's own space (`space.rs`), as every other
    /// place it keeps.
    pub(super) viewport: Size,
    /// The width the mouse's scroll bar takes beside the rows.
    pub(super) track: f64,
    pub(super) touchpad: bool,
    pub(super) coasting: Coasting,
    /// The child that shows the header pinned at the top, if one is.
    pub(super) pinned: Option<usize>,
    /// Which rows its children show, of those wanted (`described.rs`).
    pub(super) described: Described,
    /// Whether what the reader hears of the rows it shows changed, so the
    /// host fills it again.
    pub(super) restate: bool,
    /// The entry the keyboard is on.
    pub(super) cursor: Option<Entry>,
    /// Which cell of its row the keyboard is on, in a list whose rows hold
    /// several (`ListSource::grid`).
    pub(super) cell: usize,
    /// The cells of the grid's row that the keyboard left for the header of
    /// a section, while it is there.
    pub(super) left: Option<Across>,
    /// The row `cx.reveal` asked for, which the next layout scrolls into
    /// sight once it knows how tall the view is.
    pub(super) revealing: Option<Revealing>,
    /// The edge `cx.scroll_to` asked for, which the next layout moves to
    /// once it knows how far the rows scroll.
    pub(super) moving_to: Option<Edge>,
    /// The sections the person folded, when the widget keeps the folds.
    pub(super) folded: Vec<ElementKey>,
    pub(crate) find: Find,
    reports: Reports,
    /// How the items end that `.on_near_end` was last sent for, until more
    /// have arrived.
    near_end_at: Option<ItemsEnd>,
    /// When `.on_scroll` tells the app where the list is next.
    position_told: Told,
    /// When the primary button last went down on an item, and its key,
    /// for a double-click.
    pub(super) last_press: Option<(u64, ElementKey)>,
    /// The commands it sends once the host next asks.
    pub(super) outbox: Vec<Act>,
    /// What the app says of the tick boxes (`ticks.rs`).
    pub(super) ticked: Rc<Ticked>,
    /// Why it takes no ticks, for the window to say after a press.
    pub(super) tick_said: Option<Text>,
    pub(super) tick_asks: Vec<TickAsk>,
    /// The row whose box was pressed last, which Shift extends from.
    pub(super) tick_anchor: Option<EntryKey>,
    pub(super) tick_drag: Option<TickDrag>,
    /// Where `.empty_menu` reads whether a press was on no item.
    pub(super) on_nothing: Option<Rc<Cell<bool>>>,
    /// What a drag opened as it rested here, until it leaves.
    pub(super) sprung: super::drag::Sprung,
    /// Whether a tree's own state changed, so the host reads its items
    /// again with the component.
    pub(super) reread: bool,
    /// The marks on its scroll bar.
    pub(super) marks: Marks,
    /// Its index of the sections, and whether it is zoomed out to them.
    pub(super) index: Index,
    /// The commands `.on_activate` made, with the component, for the items
    /// shown.
    pub(super) activations: Vec<(usize, Act)>,
    /// The items something is being done to (`RowState::busy`), among those
    /// the host described and those chosen when a drag began.
    pub(super) busy: HashSet<usize>,
    /// Where the first text of each child's row is, from the child down,
    /// in a list that renames its rows.
    pub(super) texts: Vec<Vec<Option<Vec<usize>>>>,
    /// The row being renamed in place (`.edit_row`).
    pub(super) renaming: Option<Renaming>,
    /// The press on a selected row's text that renames it, once the time
    /// of a double-click passes with no second press.
    pub(super) slow_click: Option<SlowClick>,
    /// Whether the host describes the rows anew at its next fill, rather
    /// than keeping those it described, as a row's field opening or
    /// closing needs.
    pub(super) redescribe: bool,
    /// Which way the list's region reads, as its last layout found it,
    /// which a drop's place and a drag's rows follow.
    pub(super) direction: Direction,
    /// What a press on a selected row does to the selection when the
    /// button lifts, unless a drag of the selection began meanwhile.
    pub(super) narrows_to: Option<Deferred>,
    /// Where the window's last run left the list, until a layout has
    /// measured that row (`kept.rs`).
    pub(super) returning: Option<RowPlace>,
    /// What keeps the rows in their places, and those on their way to
    /// others (`steady.rs`).
    pub(super) still: Still,
    /// What came at the end the list follows.
    pub(super) news: News,
    /// What a list by position has asked the app to read.
    needs: Needs,
}

impl ListWidget {
    pub(crate) fn new(kind: &ListKind) -> ListWidget {
        let mut widget = ListWidget {
            source: Rc::clone(&kind.source),
            scrolling: kind.scrolling.clone(),
            look: kind.look,
            inset: 0.0,
            whole: Across::one(0.0),
            sideways: Sideways::default(),
            wide: Wide::default(),
            pointer: None,
            hovered: None,
            rest: None,
            opening: None,
            turned: 0.0,
            fingers: false,
            frame: None,
            snapshot: None,
            entries: Entries::new(0, FIRST_ESTIMATE),
            measured: false,
            shown: Vec::new(),
            offset: 0.0,
            limit: 0.0,
            viewport: Size::default(),
            track: 0.0,
            touchpad: false,
            coasting: Coasting::default(),
            pinned: None,
            described: Described::default(),
            restate: false,
            cursor: None,
            cell: 0,
            left: None,
            revealing: None,
            moving_to: None,
            folded: Vec::new(),
            find: Find::default(),
            reports: Reports::default(),
            near_end_at: None,
            position_told: Told::default(),
            last_press: None,
            outbox: Vec::new(),
            ticked: Rc::default(),
            tick_said: None,
            tick_asks: Vec::new(),
            tick_anchor: None,
            tick_drag: None,
            on_nothing: None,
            sprung: super::drag::Sprung::default(),
            reread: false,
            marks: Marks::default(),
            index: Index::default(),
            activations: Vec::new(),
            busy: HashSet::new(),
            texts: Vec::new(),
            renaming: None,
            slow_click: None,
            redescribe: false,
            direction: Direction::LeftToRight,
            narrows_to: None,
            returning: None,
            still: Still::default(),
            news: News::default(),
            needs: Needs::default(),
        };
        widget.take(kind);
        widget.restate = widget.has_aids();
        widget
    }

    /// Takes a view's list, `kind`, and the items `snapshot` holds, before
    /// the host fills the view's element with rows.
    pub(crate) fn prepare(&mut self, kind: &ListKind, snapshot: &Snapshot) {
        self.restate = false;
        self.reread = false;
        let started = self.source.selection_start();
        if !std::ptr::addr_eq(Rc::as_ptr(&self.source), Rc::as_ptr(&kind.source)) {
            // A view made this source, and describes its cells with it.
            self.cells_described();
        }
        self.source = Rc::clone(&kind.source);
        self.scrolling = kind.scrolling.clone();
        self.look = kind.look;
        self.on_nothing.clone_from(&kind.on_nothing);
        self.note_checks();
        let fresh =
            self.snapshot.as_ref().is_none_or(|last| !Rc::ptr_eq(&last.held, &snapshot.held));
        if fresh {
            self.read(snapshot.clone());
        }
        self.follow_selection(started.as_ref());
    }

    /// The item the keyboard's cell names in the row `row`.
    pub(super) fn item_at(&self, row: usize) -> usize {
        match &self.snapshot {
            Some(snapshot) => self.source.item_of(snapshot, row, self.cell),
            None => row,
        }
    }

    /// What the screen reader hears of `entry`'s place, and what it may
    /// do to the row: `activated` holds the items whose commands
    /// `.on_activate` made with the component for the rows described.
    pub(crate) fn row_kind(&self, entry: Entry, activated: &HashSet<usize>) -> RowKind {
        let Some(snapshot) = &self.snapshot else {
            return RowKind::Item {
                role: self.source.item_role(),
                position: 0,
                count: 0,
                selected: false,
                level: None,
                expanded: None,
                activates: false,
                checks: false,
                tick: None,
                apart: Apart::No,
            };
        };
        let checks = self.check_room() > 0.0;
        let tick = self.has_ticks().then(|| self.tick_state(entry));
        match entry {
            Entry::Item(index) => {
                let role = self.source.item_role();
                let selected = self.source.selected(snapshot, index);
                let activates = !self.busy.contains(&index)
                    && (activated.contains(&index)
                        || self.source.activate(snapshot, index).is_some());
                match self.source.tree().and_then(|tree| tree.place(snapshot, index)) {
                    Some(place) => RowKind::Item {
                        role,
                        position: place.position,
                        count: place.siblings,
                        selected,
                        level: Some(place.level),
                        expanded: place.expanded,
                        activates,
                        checks,
                        tick,
                        apart: Apart::No,
                    },
                    None => RowKind::Item {
                        role,
                        position: index + 1,
                        count: snapshot.len,
                        selected,
                        level: None,
                        expanded: None,
                        activates,
                        checks,
                        tick,
                        apart: Apart::No,
                    },
                }
            }
            Entry::Header(section) => RowKind::Header {
                tick,
                items: self.entries.section_items(section).len(),
                folded: (!matches!(self.source.folds(), Folds::Never))
                    .then(|| self.entries.folded(section)),
            },
        }
    }

    /// Takes which of the items the host is to describe are `busy`.
    pub(crate) fn set_busy(&mut self, busy: HashSet<usize>) {
        self.busy = busy;
    }

    /// Notes that the items `busy` are too, wherever they are.
    pub(crate) fn note_busy(&mut self, busy: HashSet<usize>) {
        self.busy.extend(busy);
    }

    /// The items a drag could take: the selected ones.
    pub(crate) fn chosen(&self) -> Vec<usize> {
        self.snapshot.as_ref().map_or_else(Vec::new, |shown| self.source.selected_indices(shown))
    }

    /// Takes what a view's element holds: its source, and the rows the
    /// host filled it with.
    fn take(&mut self, kind: &ListKind) {
        let started = self.source.selection_start();
        self.source = Rc::clone(&kind.source);
        self.scrolling = kind.scrolling.clone();
        self.look = kind.look;
        self.on_nothing.clone_from(&kind.on_nothing);
        let Some(filled) = &kind.filled else {
            // An element the host did not fill has no rows.
            self.shown.clear();
            self.described.shown();
            return;
        };
        let fresh = self
            .snapshot
            .as_ref()
            .is_none_or(|last| !Rc::ptr_eq(&last.held, &filled.snapshot.held));
        if fresh {
            self.read(filled.snapshot.clone());
        }
        self.follow_selection(started.as_ref());
        self.shown.clone_from(&filled.entries);
        self.described.shown();
        if let Some(aids) = &filled.aids {
            self.take_aids(aids);
        }
        self.activations.clone_from(&filled.activations);
        self.busy.clone_from(&filled.busy);
        self.still.pictures = Rc::clone(&filled.pictures);
        self.texts.clone_from(&filled.texts);
        self.ticked = Rc::clone(&filled.ticked);
    }

    /// Makes the row where the selection starts the keyboard's while none
    /// is, or where the app has selected others since it started at
    /// `started`: the ring and the reader show it, and the keys act on it.
    /// What the person selects starts at the keyboard's row, and a
    /// selection that starts elsewhere because its first item went is not
    /// the app's.
    fn follow_selection(&mut self, started: Option<&ElementKey>) {
        let Some(snapshot) = &self.snapshot else { return };
        let the_app_s = |row| {
            let start = self.source.selection_start();
            let item = self.item_at(row);
            start.is_some()
                && start.as_ref() != started
                && start.as_ref() != Some(&self.source.item_key(snapshot, item))
                && !self.source.item_selected(snapshot, item)
                && started.is_none_or(|key| self.source.item_position(snapshot, key).is_some())
        };
        let follows = match self.cursor {
            None => true,
            Some(Entry::Item(row)) => the_app_s(row),
            Some(Entry::Header(_)) => false,
        };
        if follows && let Some(item) = self.selection_starts_at() {
            self.put_cursor(item);
        }
    }

    /// The item that the selection starts at: its anchor, or else the first
    /// of it, as after the app restored or set it.
    fn selection_starts_at(&self) -> Option<usize> {
        let snapshot = self.snapshot.as_ref()?;
        self.source
            .anchor(snapshot)
            .or_else(|| self.source.selected_indices(snapshot).first().copied())
    }

    /// Whether the list goes on showing its first rows, whatever they are:
    /// it is anchored there, and the person has not scrolled away.
    fn stays_at_start(&self) -> bool {
        matches!(self.scrolling.anchor, Some(Edge::Top | Edge::Start)) && self.offset < 0.5
    }

    /// Takes the items `snapshot` holds, keeping the row at the top and
    /// the keyboard's row with their items wherever they moved.
    pub(crate) fn read(&mut self, snapshot: Snapshot) {
        let top = self
            .top_entry()
            .filter(|_| !self.stays_at_start())
            .and_then(|(entry, within)| Some((entry, self.entry_key(entry)?, within)));
        let keyboard = self.keyboard();
        let first = self.snapshot.is_none();
        let at_end = self.is_at_followed_end();
        if !snapshot.waits && self.snapshot.as_ref().is_some_and(|last| last.waits) {
            self.begin_glide();
        }
        let resized = self.snapshot.as_ref().is_none_or(|last| last.len != snapshot.len);
        // Changed items forget every measured height, but for the rows at
        // positions that a `Sorted` says kept their items.
        if snapshot.changed || resized {
            self.keep_described();
            match &snapshot.changes {
                Some(places) => self.entries.reset_places(snapshot.len, places),
                None => self.entries.reset(snapshot.len),
            }
        }
        let last = self.snapshot.replace(snapshot);
        if let (Some(last), Some(now)) = (&last, &self.snapshot)
            && (now.len < last.len || !self.source.goes_on(last, now))
        {
            self.forget_width();
        }
        self.count_news(last.as_ref(), at_end);
        self.turn();
        self.find_marked(true);
        self.read_sections(first);
        self.settle_zoom();
        if let Some((was, key, within)) = top
            && let Some(entry) = self.find_since(&key, was)
            && let Some(at) = self.entries.index_of(entry)
        {
            let before = self.offset;
            self.move_to(self.entries.top(at) + within);
            // Until the rows are measured the end counts as far below the
            // view as it was, so items added or dropped above neither take
            // a list to its end nor away from it.
            self.limit = (self.limit + self.offset - before).max(0.0);
        }
        self.cursor = None;
        if let Some(keyboard) = keyboard {
            self.keep_keyboard(&keyboard, last.as_ref());
        }
        self.keep_renaming();
        self.near_end_at =
            self.near_end_at.take().and_then(|told| self.told_end(told, last.as_ref()));
        let Some(snapshot) = &self.snapshot else { return };
        // A selected key the items lost leaves the selection before the
        // frame shows (section 13.1).
        if let Some(pruned) = self.source.pruned(snapshot) {
            self.outbox.push(pruned);
        }
        if let Some(tree) = self.source.tree() {
            self.outbox.extend(tree.sends(snapshot));
        }
    }

    /// What has the keyboard, before other items are read.
    fn keyboard(&self) -> Option<Keyboard> {
        let (was, snapshot) = (self.cursor?, self.snapshot.as_ref()?);
        Some(match was {
            Entry::Item(row) => {
                let item = self.item_at(row);
                let key = EntryKey::Item(self.source.item_key(snapshot, item));
                Keyboard { was, key, item: Some(item) }
            }
            Entry::Header(_) => {
                let below = self.entries.index_of(was).and_then(|at| self.item_near(at));
                let item = below.and_then(|entry| match entry {
                    Entry::Item(row) => Some(self.source.item_of(snapshot, row, 0)),
                    Entry::Header(_) => None,
                });
                Keyboard { was, key: self.entry_key(was)?, item }
            }
        })
    }

    /// Gives the keyboard to the row of what had it, or, where that left,
    /// to the first of the rows below it in `last`, the items there were,
    /// that is still there, or else of those above it. A row that takes the
    /// keyboard so, as after Delete, is not selected, and the next arrow
    /// goes on from there, as in a file manager. Where nothing is left of
    /// the items there were, no row has the keyboard.
    fn keep_keyboard(&mut self, keyboard: &Keyboard, last: Option<&Snapshot>) {
        let Some(snapshot) = &self.snapshot else { return };
        let source = &self.source;
        let now = |key: &ElementKey, was: usize| match source.grid() {
            None => source.position_since(snapshot, key, was),
            Some(_) => source.item_position(snapshot, key),
        };
        let kept = match (&keyboard.key, keyboard.was) {
            (EntryKey::Item(key), Entry::Item(row)) => now(key, row),
            (EntryKey::Item(key), Entry::Header(_)) => source.item_position(snapshot, key),
            (EntryKey::Header(_), _) => {
                self.cursor = self.find_key(&keyboard.key);
                None
            }
        };
        if self.cursor.is_some() {
            return;
        }
        let near = || {
            let (last, from) = (last?, keyboard.item?);
            let count = source.items(last);
            (from..count)
                .chain((0..from.min(count)).rev())
                .take(NEAR_ROWS)
                .filter_map(|at| now(&source.item_key(last, at), at))
                .find(|item| {
                    let row = source.row_of(snapshot, *item).map(Entry::Item);
                    row.is_some_and(|row| self.entries.index_of(row).is_some())
                })
        };
        let Some(item) = kept.or_else(near) else { return };
        self.put_cursor(item);
    }

    /// Puts the keyboard on the item `item`, in its cell of a grid.
    /// Returns the entry that is the item's row.
    pub(super) fn put_cursor(&mut self, item: usize) -> Option<Entry> {
        let snapshot = self.snapshot.as_ref()?;
        let row = self.source.row_of(snapshot, item)?;
        self.cell = self.source.grid().map_or(0, |grid| grid.cell_of(snapshot, item));
        self.cursor = Some(Entry::Item(row));
        self.cursor
    }

    /// Reads a grid's items in as many cells to a row as there is room for
    /// in rows `room` wide. Where that is another number than they are in,
    /// the host describes every row anew, in this frame.
    fn split_to_fit(&mut self, room: f64, tokens: &Resolved) {
        let Some(grid) = self.source.grid() else { return };
        self.whole = grid.shape().across(room, tokens);
        self.split_rows();
    }

    /// Reads a grid's items in rows of as many cells as `whole` says,
    /// unless they are.
    pub(super) fn split_rows(&mut self) {
        let (Some(grid), Some(snapshot)) = (self.source.grid(), &self.snapshot) else { return };
        if let Some(split) = grid.split(snapshot, &self.whole) {
            self.read(split);
            self.describe_all_anew();
        }
    }

    /// The end that `.on_near_end` was sent for, once other items were read
    /// than `last`: none where more have arrived since, or others stand at
    /// the end. Items that only went leave it told.
    fn told_end(&self, (count, end): ItemsEnd, last: Option<&Snapshot>) -> Option<ItemsEnd> {
        let now = self.items_end(self.snapshot.as_ref()?);
        let stood = |key: &ElementKey| {
            now.1 == end || last.is_some_and(|last| self.source.item_position(last, key).is_some())
        };
        (now.0 <= count && now.1.as_ref().is_none_or(stood)).then_some(now)
    }

    fn items_end(&self, snapshot: &Snapshot) -> ItemsEnd {
        let items = self.source.items(snapshot);
        let last = items.checked_sub(1).map(|at| self.source.item_key(snapshot, at));
        (items, last)
    }

    /// Sets the sections the snapshot names, each folded or not.
    fn read_sections(&mut self, first: bool) {
        let Some(snapshot) = &self.snapshot else { return };
        let Some(counts) = snapshot.sections.clone() else {
            self.entries.clear_sections();
            return;
        };
        let keys: Vec<Option<ElementKey>> =
            (0..counts.len()).map(|at| self.source.section_key(snapshot, at)).collect();
        let folds = self.source.folds();
        if first && let Folds::Widget(initially) = &folds {
            self.folded.clone_from(initially);
        }
        let folded: Vec<bool> = keys
            .iter()
            .map(|key| {
                key.as_ref().is_some_and(|key| match &folds {
                    Folds::Never => false,
                    Folds::Widget(_) => self.folded.contains(key),
                    Folds::App(folded) => folded.contains(key),
                })
            })
            .collect();
        self.entries.set_sections(&counts, &folded, self.entries.estimate());
    }

    /// The entry at the view's top, and how far into it the view starts.
    pub(super) fn top_entry(&self) -> Option<(Entry, f64)> {
        if self.entries.len() == 0 {
            return None;
        }
        let at = self.entries.at(self.offset.max(0.0));
        Some((self.entries.entry(at), self.offset - self.entries.top(at)))
    }

    /// Forgets how tall the rows are, and takes each to be `estimate` tall
    /// until one is measured.
    pub(super) fn forget_heights(&mut self, estimate: f64) {
        self.entries.set_estimates(estimate, None);
        self.measured = false;
    }

    /// What keeps `entry` across snapshots: its item's key, or its
    /// section's.
    pub(crate) fn entry_key(&self, entry: Entry) -> Option<EntryKey> {
        let snapshot = self.snapshot.as_ref()?;
        Some(match entry {
            Entry::Item(index) if index < snapshot.len => {
                EntryKey::Item(self.source.key(snapshot, index))
            }
            Entry::Item(_) => return None,
            Entry::Header(section) => EntryKey::Header(self.source.section_key(snapshot, section)?),
        })
    }

    /// The entry `key` names in the snapshot, which the last snapshot had
    /// as `was`: an item is found from what changed, in time in
    /// proportion to the change, where the source can.
    fn find_since(&self, key: &EntryKey, was: Entry) -> Option<Entry> {
        let snapshot = self.snapshot.as_ref()?;
        match (key, was) {
            (EntryKey::Item(key), Entry::Item(was)) => {
                self.source.position_since(snapshot, key, was).map(Entry::Item)
            }
            _ => self.find_key(key),
        }
    }

    /// The item at the position `at` among the entries, or the first one
    /// past it, or the last one before it.
    fn item_near(&self, at: usize) -> Option<Entry> {
        let count = self.entries.len();
        let at = at.min(count);
        (at..count)
            .chain((0..at).rev())
            .map(|at| self.entries.entry(at))
            .find(|entry| matches!(entry, Entry::Item(_)))
    }

    /// The entry `key` names in the snapshot.
    pub(super) fn find_key(&self, key: &EntryKey) -> Option<Entry> {
        let snapshot = self.snapshot.as_ref()?;
        match key {
            EntryKey::Item(key) => self.source.position(snapshot, key).map(Entry::Item),
            EntryKey::Header(key) => (0..self.entries.sections())
                .find(|at| self.source.section_key(snapshot, *at).as_ref() == Some(key))
                .map(Entry::Header),
        }
    }

    /// Whether the host reads the items again with the component before it
    /// describes rows, as a tree's expansion asks.
    pub(crate) fn rereads(&self) -> bool {
        self.reread
    }

    /// Follows the coast or the spring the render thread runs, to where it
    /// is at `now`, so the rows around it are described and hit-testing
    /// finds them. Returns whether the list moves on its own.
    pub(crate) fn follow(&mut self, now: u64) -> bool {
        let Some(offset) = self.coasting.follow(now) else { return false };
        self.offset = offset;
        true
    }

    /// Whether each frame says where it is from now on
    /// ([`Coasting::go_by_frames`]). Returns whether it moves on its own.
    pub(crate) fn go_by_frames(&mut self, by_frames: bool) -> bool {
        self.coasting.go_by_frames(by_frames, self.offset);
        self.coasting.moving()
    }

    /// The render thread that moved the list is gone: the list stays where
    /// it is, which the next is told.
    pub(crate) fn unmoved(&mut self) {
        self.coasting.unmoved();
    }

    /// The render thread's motion of the scroll arrived at `value`, in
    /// device pixels: the list is where it stopped.
    pub(crate) fn settled(&mut self, value: f64) {
        if let Some(rest) = self.coasting.settled(self.offset, value) {
            self.offset = rest;
        }
    }

    pub(crate) fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    pub(crate) fn source(&self) -> &Rc<dyn ListSource> {
        &self.source
    }

    /// The commands the list sends at `now`, in nanoseconds: a pruned
    /// selection, what is in view, the end coming near, where it scrolled.
    pub(crate) fn take_sends(&mut self, now: u64) -> Vec<Act> {
        let mut sends = std::mem::take(&mut self.outbox);
        let Some(snapshot) = &self.snapshot else { return sends };
        let moving = self.coasting.active();
        if let Some((shown, ahead)) = self.in_view()
            && self.reports.due(
                (shown.start, shown.end),
                moving,
                snapshot.changed.then_some(&snapshot.held),
                now,
            )
            && let Some(act) = self.source.visible(snapshot, shown, ahead)
        {
            sends.push(act);
        }
        let near = self.limit - self.offset <= NEAR_END_SCREENS * self.viewport.height;
        if near && self.near_end_at.is_none() && self.viewport.height > 0.0 {
            self.near_end_at = Some(self.items_end(snapshot));
            sends.extend(self.source.near_end());
        }
        if let Some(make) = &self.scrolling.on_scroll
            && self.position_told.due(self.scrolled_to(), moving, now)
        {
            let mut all = Size::new(self.viewport.width, self.content_length());
            if self.look.wide {
                all.width += self.across_now().1 - self.rows_width();
            }
            let content = self.unmirrored(Rect::new(Point::default(), all)).size;
            let offset = self.scrolled_to();
            sends.push(make(ScrollPosition::new(offset, content, self.outer(), moving)));
        }
        sends
    }

    /// The items in view, and those in the screen past each side of it.
    fn in_view(&self) -> Option<(Range<usize>, Range<usize>)> {
        let count = self.entries.len();
        if count == 0 || self.viewport.height <= 0.0 {
            return None;
        }
        let items = |from: f64, to: f64| {
            let first = self.entries.at(from.max(0.0));
            let last = self.entries.at((to - SLACK).max(0.0));
            let item = |at: usize| match self.entries.entry(at) {
                Entry::Item(item) => Some(item),
                Entry::Header(_) => None,
            };
            let start = (first..=last).find_map(item)?;
            let end = (first..=last).rev().find_map(item)?;
            Some(start..end + 1)
        };
        let height = self.viewport.height;
        let shown = items(self.offset, self.offset + height)?;
        let ahead =
            items(self.offset - height, self.offset + 2.0 * height).unwrap_or(shown.clone());
        Some((shown, ahead))
    }

    /// Scrolls so `area`, in the content's logical pixels, shows, moving
    /// as little as it takes. Returns whether it moved.
    pub(super) fn scroll_to_area(&mut self, top: f64, height: f64) -> bool {
        let view = self.viewport.height;
        let wanted = if top < self.offset {
            top
        } else if top + height > self.offset + view {
            (top + height - view).min(top)
        } else {
            return false;
        };
        let wanted = wanted.clamp(0.0, self.limit);
        if (wanted - self.offset).abs() < SLACK {
            return false;
        }
        self.coasting.rested();
        self.move_to(wanted);
        true
    }

    /// Moves the scroll to `offset`, or the rows under it so that they show
    /// there, by other means than the fingers, which go on from there, as a
    /// coast does.
    fn move_to(&mut self, offset: f64) {
        self.coasting.shifted(offset - self.offset);
        self.offset = offset;
    }

    /// Scrolls so `entry` shows. Returns whether it moved.
    pub(crate) fn reveal(&mut self, entry: Entry) -> bool {
        let Some(at) = self.entries.index_of(entry) else { return false };
        let (top, height) = (self.entries.top(at), self.entries.height(at));
        // A header pinned over the view's top would hide an item scrolled
        // to just under it. The room around the rows shows beside it too.
        let before = self.pinned_height(entry).max(self.inset);
        self.scroll_to_area(top - before, before + height - self.sideways.after + self.inset)
    }

    /// Scrolls so `entry` is the first that shows, or as near to that as the
    /// list's end allows.
    pub(super) fn put_at_top(&mut self, entry: Entry) {
        let Some(at) = self.entries.index_of(entry) else { return };
        let before = self.pinned_height(entry).max(self.inset);
        let wanted = self.entries.top(at) - before;
        self.coasting.rested();
        self.move_to(wanted.clamp(0.0, self.limit));
    }

    /// Has the next layout move the list to `edge`, as `cx.scroll_to` asks.
    /// Returns whether the list scrolls along it.
    pub(crate) fn scroll_to(&mut self, edge: Edge) -> bool {
        let across = matches!(edge, Edge::Start | Edge::End);
        if across && self.look.wide {
            self.ask_across(edge);
            return true;
        }
        let along = across == self.sideways.on;
        if along {
            self.moving_to = Some(edge);
        }
        along
    }

    /// How much of its rows its height leaves out, in logical pixels.
    #[cfg(feature = "preview")]
    pub(crate) fn left_out(&self) -> f64 {
        self.limit
    }

    /// Shows other rows. Returns whether they are others.
    #[cfg(feature = "preview")]
    pub(crate) fn turn_page(&mut self, turn: PageTurn) -> bool {
        let to = turn.from(self.offset, self.limit, self.viewport.height);
        if let Some(to) = to {
            self.coasting.rested();
            self.move_to(to);
        }
        to.is_some()
    }

    /// The child that is the header at the top, over the rows that scroll
    /// under it, if one is.
    #[cfg(feature = "preview")]
    pub(crate) fn header_at_top(&self) -> Option<usize> {
        self.pinned
    }

    /// The height of the header pinned above `entry`, which hides what is
    /// under it.
    fn pinned_height(&self, entry: Entry) -> f64 {
        let Entry::Item(item) = entry else { return 0.0 };
        self.entries
            .section_of(item)
            .and_then(|section| self.entries.index_of(Entry::Header(section)))
            .map_or(0.0, |at| self.entries.height(at))
    }

    /// The child that shows `entry`, if one does.
    pub(super) fn child_of(&self, entry: Entry) -> Option<usize> {
        self.shown.iter().position(|shown| *shown == entry)
    }

    /// The entry at `y` down the widget, if a row is there.
    pub(super) fn entry_at(&self, y: f64) -> Option<Entry> {
        if self.glides() {
            return self.gliding_at(y);
        }
        let content = y + self.offset;
        let rows = self.inset..self.entries.bottom();
        if self.entries.len() == 0 || !rows.contains(&content) {
            return None;
        }
        if let Some(child) = self.pinned
            && let Some(entry) = self.shown.get(child)
            && let Some(at) = self.entries.index_of(*entry)
            && y < self.pinned_top(at) + self.entries.height(at)
        {
            return Some(*entry);
        }
        Some(self.entries.entry(self.entries.at(content)))
    }

    /// Where the pinned header `at` sits down the widget: at the top, or
    /// pushed up by the next section's header.
    pub(super) fn pinned_top(&self, at: usize) -> f64 {
        let next = self.entries.next_header_top(at).unwrap_or(self.entries.bottom());
        (next - self.offset - self.entries.height(at)).min(0.0)
    }

    /// The width the rows take of a list `width` wide, which a scroll bar
    /// `track` wide, the index and the room around the rows leave.
    pub(super) fn rows_in(&self, width: f64, track: f64) -> f64 {
        (width - track - self.index_room() - 2.0 * self.inset).max(0.0)
    }

    /// Measures the children with `width` and notes their heights, keeping
    /// the entry at the view's top where it is. Returns the room the bar
    /// takes.
    fn measure_rows(&mut self, cx: &mut LayoutCx<'_>, width: f64, view: f64) -> f64 {
        let at_end = self.scrolling.anchor == Some(Edge::Bottom) && self.offset >= self.limit - 0.5;
        let top = self.top_entry();
        let mut track = 0.0;
        let even = self.source.even();
        if even {
            track = self.measure_even(cx, width, view);
        }
        for _ in 0..if even { 0 } else { 2 } {
            track = if !self.touchpad && self.entries.total() > view + SLACK { TRACK } else { 0.0 };
            let rows = self.rows_in(width, track);
            let heights = self.measure_children(cx, rows);
            let heights: Vec<(Entry, f64)> = self.shown.iter().copied().zip(heights).collect();
            if let Some(height) = self.changed_height(&heights) {
                self.entries.set_estimates(height, None);
            }
            if !self.measured
                && let Some((_, first)) =
                    heights.iter().find(|(entry, _)| matches!(entry, Entry::Item(_)))
            {
                let header = heights
                    .iter()
                    .find(|(entry, _)| matches!(entry, Entry::Header(_)))
                    .map(|(_, height)| *height);
                self.entries.set_estimates(*first, header);
                self.measured = true;
            }
            for (entry, height) in heights {
                if let Some(at) = self.entries.index_of(entry) {
                    self.entries.measure(at, height);
                }
            }
            let wants_track = !self.touchpad && self.entries.total() > view + SLACK;
            if (wants_track && track > 0.0) || (!wants_track && track == 0.0) {
                break;
            }
        }
        let limit = (self.entries.total() - view).max(0.0);
        let grown = limit - self.limit;
        self.limit = limit;
        if at_end {
            // A stretch past the end stays as far past it.
            let past = if self.coasting.active() { self.offset + grown } else { limit };
            self.move_to(past);
        } else if let Some((entry, within)) = top
            && let Some(at) = self.entries.index_of(entry)
        {
            self.move_to(self.entries.top(at) + within);
        }
        self.coasting.held_to(self.limit);
        if !self.coasting.active() {
            self.offset = self.offset.clamp(0.0, self.limit);
        }
        track
    }

    /// Gives every row the height of the tallest described, but for what
    /// stands in the place of one that is not here, unless none is. Returns
    /// how wide the bar's track is.
    fn measure_even(&mut self, cx: &mut LayoutCx<'_>, width: f64, view: f64) -> f64 {
        let children = self.shown.len().min(cx.len());
        let mut track = 0.0;
        for _ in 0..2 {
            track = if !self.touchpad && self.entries.total() > view + SLACK { TRACK } else { 0.0 };
            let rows = self.rows_in(width, track);
            let heights = self.measure_children(cx, rows);
            let heights: Vec<(bool, f64)> =
                self.shown.iter().map(|entry| self.is_here(*entry)).zip(heights).collect();
            let tallest = |here: bool| {
                let of_kind = heights.iter().filter(|(is_here, _)| *is_here == here);
                of_kind.map(|(_, height)| *height).max_by(f64::total_cmp)
            };
            if let Some(height) = tallest(true) {
                self.entries.set_estimates(height, None);
                self.measured = true;
            } else if let Some(height) = tallest(false).filter(|_| !self.measured) {
                self.entries.set_estimates(height, None);
            }
            // A row as tall as that already is not laid out a second time: a
            // long line would be shaped anew at each step of the scroll.
            let others = heights.iter().map(|(_, height)| *height != self.entries.estimate());
            for (child, _) in others.enumerate().filter(|(_, other)| *other).take(children) {
                let mut room = self.room_for(self.shown[child], rows);
                (room.min.height, room.max.height) =
                    (self.entries.estimate(), self.entries.estimate());
                cx.measure(child, room);
            }
            if (track > 0.0) == (!self.touchpad && self.entries.total() > view + SLACK) {
                break;
            }
        }
        track
    }

    /// Whether the row of `entry` is here, and nothing stands in its place.
    fn is_here(&self, entry: Entry) -> bool {
        let (Entry::Item(item), Some(snapshot)) = (entry, &self.snapshot) else { return true };
        !self.source.stands_in(snapshot, item)
    }

    /// Asks the app for the rows the view lacks, where it is time to.
    /// Returns whether there is something to send.
    fn ask_for_rows(&mut self, now: Duration) -> bool {
        if !self.needs.looks(now, self.marks.is_held()) {
            return false;
        }
        let (Some(snapshot), Some((shown, ahead))) = (&self.snapshot, self.in_view()) else {
            return false;
        };
        let asks = self.source.needs(snapshot, shown, ahead, &mut self.needs, now);
        let any = !asks.is_empty();
        self.outbox.extend(asks);
        any
    }

    /// The height that every row of a list whose rows were all alike has
    /// now, by the `heights` measured, where that is another, as when the
    /// app shows larger icons: the rows out of sight changed too.
    fn changed_height(&self, heights: &[(Entry, f64)]) -> Option<f64> {
        let mut items = heights
            .iter()
            .filter(|(entry, _)| matches!(entry, Entry::Item(_)))
            .map(|(_, height)| *height);
        let first = items.next()?;
        let changed = self.measured
            && (first - self.entries.estimate()).abs() > SLACK
            && self.entries.uniform();
        (changed && items.all(|height| height == first)).then_some(first)
    }

    /// Places the children, the pinned header at the top, and notes
    /// whether the next fill must describe other rows.
    fn place_rows(&mut self, cx: &mut LayoutCx<'_>) {
        self.pinned = None;
        let top = self.entries.at(self.offset.max(0.0));
        let pinned_section = match self.entries.entry(top) {
            Entry::Item(item) => self.entries.section_of(item),
            Entry::Header(section) => Some(section),
        };
        for child in 0..self.shown.len().min(cx.len()) {
            let entry = self.shown[child];
            let Some(at) = self.entries.index_of(entry) else { continue };
            let mut area = self.entry_area(at);
            area.origin.y += self.glides_by(entry, area.top());
            let heads_top =
                matches!(entry, Entry::Header(section) if Some(section) == pinned_section);
            if heads_top && area.top() < 0.0 {
                area.origin.y = self.pinned_top(at);
                self.pinned = Some(child);
            }
            if let (true, Entry::Item(_)) = (self.look.wide, entry) {
                self.moved_place(child, &mut area);
            }
            if let (true, Entry::Item(row)) = (self.sideways.on, entry) {
                // A column is as tall as its cells, and no taller.
                area.size.width = self.whole.step * self.held_by(row) as f64;
            }
            let place = self.unmirrored(area);
            cx.place(child, place.origin, place.size);
        }
        self.note_described();
    }

    /// The bar down the end edge, or under columns side by side, while the
    /// rows are longer than the view.
    pub(super) fn bar(&self) -> Option<Bar> {
        (self.limit > 0.0).then(|| Bar {
            length: self.viewport.height,
            content: self.content_length(),
            offset: self.offset,
            limit: self.limit,
            touchpad: self.touchpad,
            down: !self.sideways.on,
            across_track: 0.0,
        })
    }

    /// Measures the rows of a list that runs down, in `room`, and notes how
    /// far they scroll. Returns the widget's size.
    fn lay_rows(&mut self, cx: &mut LayoutCx<'_>, room: Constraints, width: f64) -> Size {
        self.split_to_fit(self.rows_in(width, self.track), cx.inherited.tokens);
        self.take_jump();
        let view = if room.max.height.is_finite() { room.max.height } else { FIRST_SCREEN };
        let mut track = self.measure_rows(cx, width, view - self.wide.track);
        if self.look.wide {
            // The bar under the rows takes some of the height they show in,
            // and with that may have them need the one beside them.
            if self.hold_across(cx, self.rows_in(width, track)) {
                track = self.measure_rows(cx, width, view - self.wide.track);
                self.hold_across(cx, self.rows_in(width, track));
            }
            self.answered_across();
        }
        if track != self.track {
            self.track = track;
            self.split_to_fit(self.rows_in(width, track), cx.inherited.tokens);
        }
        let height = if room.max.height.is_finite() {
            room.max.height
        } else {
            (self.entries.total() + self.wide.track).max(room.min.height)
        };
        self.viewport = Size::new(width, height - self.wide.track);
        self.outer()
    }

    /// Lays out what shows while there are no items, in the room the items
    /// would have: a drop and a press go there too.
    fn layout_empty(&mut self, cx: &mut LayoutCx<'_>, room: Constraints, width: f64) -> Size {
        let within = Constraints::loose(Size::new(width, room.max.height));
        let shown = (cx.len() > 0).then(|| cx.measure(0, within));
        let wants = shown.map_or(0.0, |shown| shown.height);
        let height = if room.max.height.is_finite() { room.max.height } else { wants };
        let size = room.fit(Size::new(width, height));
        if let Some(shown) = shown {
            let origin = Point::new((size.width - shown.width) / 2.0, 0.0);
            cx.place(0, origin, shown);
        }
        self.viewport = self.area_from_start(Rect::new(Point::default(), size)).size;
        self.limit = 0.0;
        self.offset = 0.0;
        self.end_across(width);
        self.described.nothing();
        size
    }
}

/// What keeps an entry across snapshots.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EntryKey {
    Item(ElementKey),
    Header(ElementKey),
}

impl AnyWidget for ListWidget {
    fn inspect(&self) -> Vec<(&'static str, String)> {
        let mut told = vec![
            ("scrolled", format!("{:.0} of {:.0}", self.offset, self.limit)),
            ("rows", format!("{}, of which {} are built", self.entries.len(), self.shown.len())),
        ];
        told.extend(self.cursor.map(|entry| ("cursor", format!("{entry:?}"))));
        if self.look.wide {
            let (across, wide) = self.across_now();
            told.push(("across", format!("{across:.0} of {:.0}", wide - self.rows_width())));
        }
        told
    }

    fn kept(&self) -> Option<Kept> {
        self.kept_row().map(|rows| Kept { rows: Some(rows), ..Kept::default() })
    }

    fn take_kept(&mut self, kept: &Kept) {
        self.returning = kept.rows;
    }

    fn drop_place(&self, point: Point) -> Option<crate::drag::DropPlace> {
        self.drop_place_at(point)
    }

    fn drag_keys(&self, part: &[usize]) -> Option<Rc<dyn Any>> {
        self.dragged_keys(part)
    }

    fn drag_part(&self, point: Point) -> Option<Vec<usize>> {
        self.dragged_part(point)
    }

    fn spring_open(&mut self, item: &ElementKey, sent: bool) -> bool {
        self.open_rested(item, sent)
    }

    fn spring_end(&mut self, dropped: bool) -> bool {
        self.close_rested(dropped)
    }

    fn reorder_place(&self, point: Point, keys: &dyn Any) -> Option<crate::drag::OwnDrop> {
        self.own_drop(point, keys)
    }

    fn reorder_dropped(&mut self, point: Point, keys: &dyn Any) -> bool {
        self.dropped_own(point, keys)
    }

    fn drag_scrolls(&self, point: Point) -> Option<Vector> {
        let at = self.read_from_start(point).y;
        let speed = edge_speed(at, self.viewport.height, (self.offset, self.limit))?;
        Some(self.scroll_vector(speed))
    }

    fn drag_scroll(&mut self, by: Vector) {
        self.coasting.rested();
        self.offset = (self.offset + self.along(by)).clamp(0.0, self.limit);
    }

    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<ListKind>() {
            self.take(kind);
        }
        cx.relayout();
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.direction = cx.inherited.direction;
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        if self.index.zoom.out {
            return self.layout_zoomed(cx, room);
        }
        if self.entries.len() == 0 {
            return self.layout_empty(cx, room, width);
        }
        self.inset = self.look.inset.map_or(0.0, |inset| inset.px(cx.inherited.tokens));
        self.entries.set_pad(self.inset);
        let size = if self.sideways.on {
            self.lay_columns(cx, room, width)
        } else {
            self.lay_rows(cx, room, width)
        };
        self.return_to_row(self.viewport.height);
        if let Some(edge) = self.moving_to.take() {
            self.coasting.rested();
            let start = matches!(edge, Edge::Top | Edge::Start);
            self.move_to(if start { 0.0 } else { self.limit });
        }
        self.reveal_asked();
        self.note_end();
        if cx.reduces_motion() {
            self.end_glide();
        }
        self.place_rows(cx);
        self.place_parts(cx);
        if self.source.even()
            && let (Some(snapshot), Some((shown, _))) = (&self.snapshot, self.in_view())
        {
            self.needs.shows(&snapshot.held, shown);
        }
        self.find_hovered();
        if let Some(act) = self.follow_frame() {
            self.outbox.push(act);
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.index.zoom.out {
            return self.paint_zoomed(cx, painter);
        }
        if self.entries.len() == 0 || self.sideways.on {
            // The render thread moves only what scrolls down.
            return self.paint_flat(cx, painter);
        }
        cx.scrolling(
            painter,
            |cx, painter, layers| self.paint_layered(cx, painter, layers),
            |cx, painter| self.paint_flat(cx, painter),
        );
    }

    fn focus(&self) -> Focus {
        if self.entries.len() > 0 { Focus::Stop } else { Focus::None }
    }

    fn awaits_focus(&self) -> bool {
        true
    }

    fn seeks(&self, event: &Event) -> Option<Vec<usize>> {
        self.pressed_name(event)
    }

    fn seeks_fold(&self, event: &Event, below: &[usize]) -> Option<Vec<usize>> {
        self.row_to_fold(event, below)
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        self.handle(cx, event)
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn shows_at(&self, child: usize, at: Point) -> bool {
        self.shows_row_at(child, at)
    }

    fn take_said(&mut self) -> Vec<crate::Text> {
        self.take_news().into_iter().chain(self.tick_said.take()).collect()
    }

    fn due(&self) -> Option<Duration> {
        let due = [
            self.frame_due(),
            self.rest_due(),
            self.find.shown_until(),
            self.still_due(),
            self.news_due(),
            self.needs.due(),
        ];
        due.into_iter().flatten().min()
    }

    fn tick(&mut self, now: Duration) -> bool {
        let scrolled = self.scroll_for_frame(now);
        let hidden = self.find.hide(now);
        // The host leaves the word out of the parts it builds.
        self.restate |= hidden;
        let moved = self.still_tick(now);
        let told = self.tell_news(now) | self.ask_for_rows(now);
        self.select_rested(now) || scrolled || hidden || moved || told
    }

    #[cfg(feature = "testing")]
    fn settle(&mut self) -> bool {
        self.end_glide()
    }

    fn focused_path(&self) -> Vec<usize> {
        if self.index.zoom.out {
            return self.zoomed_focus();
        }
        let Some(row) = self.keyboard_entry().and_then(|entry| self.child_of(entry)) else {
            return Vec::new();
        };
        // A row's wrapper holds the row the source described, which holds
        // a grid's cells.
        std::iter::once(row)
            .chain(self.focused_cell().into_iter().flat_map(|cell| [0, cell]))
            .collect()
    }

    fn reveal(&mut self, area: Rect) -> bool {
        let area = self.area_from_start(area);
        let across = self.bring_across(area.left() - self.inset, area.width());
        self.scroll_to_area(area.top() + self.offset, area.height()) || across
    }

    /// Each section's header and the items of it that show, as a group.
    fn access_groups(&self) -> Vec<Range<usize>> {
        let mut groups: Vec<Range<usize>> = Vec::new();
        for (child, entry) in self.shown.iter().enumerate() {
            match entry {
                Entry::Header(_) => groups.push(child..child + 1),
                Entry::Item(_) => {
                    if let Some(group) = groups.last_mut() {
                        group.end = child + 1;
                    }
                }
            }
        }
        groups
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if let Some(role) = self.source.list_role() {
            node.set_role(role);
        }
    }

    /// Rename, for the keyboard's row of a list that renames its rows, and
    /// Zoom Out, for a list that zooms out to its sections.
    fn standards(&self) -> Vec<(Standard, CommandState)> {
        let mut offered = Vec::new();
        if self.renames_cursor() {
            offered.push((Standard::Rename, CommandState::available()));
        }
        if self.zooms_out() {
            offered.push((Standard::ZoomOut, CommandState::available()));
        }
        offered
    }
}
