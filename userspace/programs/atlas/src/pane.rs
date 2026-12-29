// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One view of a place, with a history of its own. A tab holds one, or two
//! side by side.
//!
//! A pane that is on the screen is awake: it has the rows of its place,
//! which follow the disk. One in a tab behind another rests: it knows where
//! it is and how it was left, and holds no rows, so twenty tabs cost what
//! one does. Waking it is like coming back with Back.
//!
//! In Columns the folders beside its own show too ([`columns`]).

mod columns;
mod earlier;
mod gone;
mod looking;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui::layout::Edge;
use dukui::{Cx, DateTime, Keys, Selection};
use file_kit::list::{Folder, Item, News, Only, Phase};
use file_kit::names::Name;
use file_kit::order::{Column, Groups, Order};
use file_kit::places::Where;
use file_kit::search::Search;
use file_kit::views::View;
use settings_file::files::Look;

use self::earlier::Known;
use self::gone::Gone;
use self::looking::Looking;
use crate::address::beneath::Beneath;
use crate::address::field::Field;
use crate::bring_in::BringIn;
use crate::choosing::Chooser;
use crate::common::Common;
use crate::history::{Along, History};
use crate::listed::{ListId, Listed};
use crate::look::Folded;
use crate::window::Atlas;

pub use self::earlier::Moments;

/// What is open in front of the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Front {
    /// Nothing.
    Nothing,
    /// A menu, which goes by itself.
    Menu,
    /// Something that asks the person about what is chosen.
    Asks,
}

/// Which pane, in all windows: it keeps its number when its tab goes to
/// another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PaneId(pub u64);

/// How a place was left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// What was chosen.
    pub chosen: Vec<Name>,
    /// Which row is to be in sight; none is where the list stays as it is.
    pub sight: Option<Sight>,
}

/// A row that is to be in sight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sight {
    /// At the top, as the first that was on the screen: the others are where
    /// they were.
    AtTop(Name),
    /// Wherever it takes the least to bring it there.
    Anywhere(Name),
}

impl Sight {
    fn key(&self) -> &Name {
        match self {
            Sight::AtTop(key) | Sight::Anywhere(key) => key,
        }
    }
}

impl Left {
    /// As if `name` were chosen and in sight.
    #[must_use]
    pub fn on(name: Name) -> Left {
        Left { chosen: vec![Arc::clone(&name)], sight: Some(Sight::Anywhere(name)) }
    }
}

/// How the rows of a window are to be, beside what each view says.
#[derive(Clone, Copy)]
pub struct With<'a> {
    /// What all windows share.
    pub common: &'a Common,
    /// Whether hidden files show in this window.
    pub hidden: bool,
    /// The instant that dates are said beside.
    pub now: DateTime,
    /// The chooser that the window is, if it is one: it says which files
    /// show, and how.
    pub chooser: Option<&'a Chooser>,
}

/// Whether the person gives something that was made its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Naming {
    /// It has its name.
    No,
    /// They do, and Escape leaves it with the name it has.
    OrLeave,
    /// They do, and Escape undoes the act with this number, which made it.
    OrUndo(Option<u64>),
}

/// Which view a pane has of the place it is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Visit {
    /// The place's own.
    Own,
    /// The largest first, since that was asked for.
    BySize,
    /// Columns, since it came there from one of them.
    Along,
}

/// A view of a place.
pub struct Pane {
    id: PaneId,
    history: History<Left>,
    /// The place it is at, with its rows while it is awake.
    own: Listed,
    /// In Columns, the folders on the way to the place, from the first, and
    /// then the folder in it that is chosen, if one is.
    beside: Vec<Listed>,
    view: View,
    /// Until it goes elsewhere.
    visit: Visit,
    /// The address as a field, while it is one.
    pub field: Option<Field>,
    /// The folders that the arrow behind the step with this number lists.
    pub beneath: Option<(usize, Vec<Beneath>)>,
    /// How many steps of the address its row has no room for.
    pub folded: Folded,
    /// The row that was made here which the person gives a name now, and
    /// the act that Escape undoes there.
    naming: Option<(Name, Option<u64>)>,
    /// What arrived while a menu was open, for when it is gone.
    held: Option<Vec<Name>>,
    /// The number of the work whose files are expected.
    expected_of: u64,
    /// The number of the work that had been asked for last when the person
    /// last chose rows here.
    chosen_after: u64,
    /// How the place is to be once its rows are there.
    coming: Option<Left>,
    looking: Option<Looking>,
    gone: Option<Gone>,
    earlier: Known,
    /// What is typed that the rows are to fit, where they are sifted.
    sifted: String,
    /// The page that brings in photos, while it is at one. It stays while
    /// the pane rests, with what is chosen on it.
    pub photos: Option<BringIn>,
}

impl Pane {
    /// A pane at `place`, which rests, and is as `coming` says once it is
    /// awake.
    #[must_use]
    pub fn at(place: Where, coming: Left, common: &Common) -> Pane {
        let view = common.view(&place);
        Pane::with(History::at(place), view, coming)
    }

    /// A pane at the last of `places`, which was at those before it, the
    /// oldest first; one at the top of the disk for none. It rests.
    #[must_use]
    pub fn along(places: Vec<Where>, common: &Common) -> Pane {
        let mut places = places.into_iter();
        let first = places.next().unwrap_or_else(|| Where::Folder("/".into()));
        let mut history = History::at(first);
        for place in places {
            history.go(place, Left::default());
        }
        let view = common.view(history.now());
        Pane::with(history, view, Left::default())
    }

    /// This pane, which rests yet, with the largest first until it goes
    /// elsewhere.
    #[must_use]
    pub fn by_size(self) -> Pane {
        Pane { visit: Visit::BySize, ..self }
    }

    fn with(history: History<Left>, view: View, coming: Left) -> Pane {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Pane {
            id: PaneId(NEXT.fetch_add(1, Ordering::Relaxed)),
            earlier: Known::default().at(history.now()),
            own: Listed::unread(history.now().clone()),
            history,
            beside: Vec::new(),
            view,
            visit: Visit::Own,
            field: None,
            beneath: None,
            folded: Folded::default(),
            naming: None,
            held: None,
            expected_of: 0,
            chosen_after: 0,
            coming: Some(coming),
            looking: None,
            gone: None,
            sifted: String::new(),
            photos: None,
        }
    }

    /// Another pane at the same place, with the same history.
    #[must_use]
    pub fn twin(&self) -> Pane {
        Pane::with(self.history.clone(), self.view.clone(), self.left())
    }

    /// Which it is.
    #[must_use]
    pub fn id(&self) -> PaneId {
        self.id
    }

    /// The name of its list.
    #[must_use]
    pub fn list(&self) -> ListId {
        self.own.id()
    }

    /// Where it is.
    #[must_use]
    pub fn place(&self) -> &Where {
        self.history.now()
    }

    /// The path of the folder it shows, whoever looks at it.
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        self.place().path()
    }

    /// The places it was at.
    #[must_use]
    pub fn history(&self) -> &History<Left> {
        &self.history
    }

    /// The list of the place it is at.
    #[must_use]
    pub fn own(&self) -> &Listed {
        &self.own
    }

    /// Its rows, while it is awake and the place has some.
    #[must_use]
    pub fn rows(&self) -> Option<&Folder> {
        self.own.rows()
    }

    /// Its rows, to be changed.
    pub fn rows_mut(&mut self) -> Option<&mut Folder> {
        self.own.rows_mut()
    }

    /// What is chosen, by the keys of the rows.
    #[must_use]
    pub fn chosen(&self) -> &Selection<Name> {
        &self.own.chosen
    }

    /// Whether rows are still to be chosen that the place was opened for.
    #[must_use]
    pub fn waits_for_rows(&self) -> bool {
        self.coming.is_some()
    }

    /// The same, to be changed.
    pub fn chosen_mut(&mut self) -> &mut Selection<Name> {
        &mut self.own.chosen
    }

    /// Whether it shows what uses the space in the folder.
    #[must_use]
    pub fn is_by_size(&self) -> bool {
        self.visit == Visit::BySize
    }

    /// How much of all that is in the folder the row `item` takes, from 0 to
    /// 1, while the folder is sorted by size to show that.
    #[must_use]
    pub fn part_of_whole(&self, item: &Item) -> Option<f64> {
        let rows = self.rows().filter(|_| self.is_by_size())?;
        let all = rows.count().bytes;
        (all > 0).then(|| item.size().unwrap_or(0) as f64 / all as f64)
    }

    /// How it shows them.
    #[must_use]
    pub fn view(&self) -> &View {
        &self.view
    }

    /// The keys of the rows, in order.
    #[must_use]
    pub fn keys(&self) -> Keys<Name> {
        self.own.keys()
    }

    /// The row with the key `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Arc<Item>> {
        self.own.get(key)
    }

    /// What is chosen, in the order in which it was.
    #[must_use]
    pub fn chosen_items(&self) -> Vec<Arc<Item>> {
        self.own.chosen_items()
    }

    /// Reads the place it is at and follows it from now on, unless it does.
    pub fn wake(&mut self, with: With<'_>) {
        if self.rows().is_none() {
            self.view = self.view_here(with);
            self.own.read(&self.view, true, with);
            self.lay_columns(with);
        }
    }

    /// Has the page that brings in photos while it is at one, and lets go of
    /// it elsewhere. True for one that is new.
    pub fn lay_photos(&mut self, common: &Common) -> bool {
        let path = match self.place() {
            Where::Photos(path) => Some(path),
            _ => None,
        };
        if path.map(String::as_str) == self.photos.as_ref().map(BringIn::path) {
            return false;
        }
        self.photos = path.map(|path| BringIn::new(path, common));
        self.photos.is_some()
    }

    /// The view that it is to have of the place it is at.
    fn view_here(&self, with: With<'_>) -> View {
        let view = match with.chooser {
            Some(chooser) => chooser.view(self.place()).clone(),
            None => with.common.view(self.place()),
        };
        match self.visit {
            Visit::Own => view,
            Visit::BySize => largest_first(view),
            Visit::Along => view.looking(Look::Columns),
        }
    }

    /// Lets go of the rows, for a tab that is no longer on the screen.
    pub fn rest(&mut self) {
        if self.rows().is_some() {
            self.coming = Some(self.left());
            self.own = Listed::unread(self.place().clone());
            self.beside.clear();
        }
    }

    /// How it would be left now.
    fn left(&self) -> Left {
        // What is still to come counts, for a place that is left before its
        // rows were there.
        self.coming.clone().unwrap_or_else(|| Left {
            chosen: self.chosen().keys().to_vec(),
            sight: self.own.first_seen().cloned().map(Sight::AtTop),
        })
    }

    /// Goes to `to`, which is to be as `coming` says once it is read.
    pub fn go(&mut self, to: Where, coming: Left, with: With<'_>, cx: &mut Cx<Atlas>) {
        if self.history.go(to, self.left()) {
            self.arrive(coming, with, cx);
            cx.focus(self.list());
        } else {
            // It is there already, and stays as it is where nothing more is
            // said of it.
            self.field = None;
            if coming != Left::default() {
                self.coming = Some(coming);
                self.come(cx);
            }
            cx.focus(self.list());
        }
    }

    /// Goes to `to`, of a pane that rests.
    pub fn step_out(&mut self, to: &Where) {
        self.history.go(to.clone(), self.left());
        self.own = Listed::unread(to.clone());
        self.coming = Some(Left::default());
    }

    /// Goes `steps` places `along` its history.
    pub fn walk(&mut self, along: Along, steps: usize, with: With<'_>, cx: &mut Cx<Atlas>) {
        self.step(along, steps, with, cx);
        cx.focus(self.list());
    }

    /// The same, and leaves the keyboard where it is.
    pub(crate) fn step(&mut self, along: Along, steps: usize, with: With<'_>, cx: &mut Cx<Atlas>) {
        if let Some(coming) = self.history.step(along, steps, self.left()) {
            self.arrive(coming, with, cx);
        }
    }

    /// Goes to `to` and leaves the keyboard where it is.
    pub(crate) fn come_to(&mut self, to: Where, with: With<'_>, cx: &mut Cx<Atlas>) {
        if self.history.go(to, self.left()) {
            self.arrive(Left::default(), with, cx);
        }
    }

    /// Looks for `search` from now on, and leaves the keyboard where it is.
    /// If it looks for something already, that is the same place still.
    pub fn look_for(&mut self, search: Arc<Search>, with: With<'_>, cx: &mut Cx<Atlas>) {
        let to = Where::Search(Arc::clone(&search));
        if self.search().is_none() {
            return self.come_to(to, with, cx);
        }
        if self.history.instead(to) {
            self.own.look_for(search, cx);
        }
    }

    /// Shows what `typed` fits, where the pane [is sifted](Self::is_sifted).
    pub fn sift(&mut self, typed: String, cx: &mut Cx<Atlas>) {
        if self.is_sifted() && self.sifted != typed {
            self.own.show_only(Only::fitting(&typed), cx);
            self.sifted = typed;
        }
    }

    /// Whether what is typed in the field for a search picks among the rows
    /// that are there: they lie in many folders, and all are known.
    #[must_use]
    pub fn is_sifted(&self) -> bool {
        matches!(self.place(), Where::Trash | Where::Recent | Where::Shared | Where::Network)
    }

    /// What is typed that the rows of such a place are to fit.
    #[must_use]
    pub fn sifted(&self) -> &str {
        &self.sifted
    }

    fn arrive(&mut self, coming: Left, with: With<'_>, cx: &mut Cx<Atlas>) {
        self.sifted.clear();
        self.field = None;
        self.beneath = None;
        self.naming = None;
        self.coming = Some(coming);
        self.looks_elsewhere();
        self.gone = None;
        self.earlier = std::mem::take(&mut self.earlier).at(self.history.now());
        let along = self.turn_column();
        self.visit = if along { Visit::Along } else { Visit::Own };
        self.view = self.view_here(with);
        self.own.read(&self.view, true, with);
        // The rows of a column are there already.
        self.come(cx);
        self.lay_columns(with);
    }

    /// Takes in what the reader of the list `list` found. True once the place
    /// it lists is read.
    ///
    /// What arrives is chosen as `front` allows.
    pub fn hear(&mut self, list: ListId, news: News, front: Front, cx: &mut Cx<Atlas>) -> bool {
        if list != self.list() {
            return self.hear_beside(list, news, cx);
        }
        let (heard, is_read) = self.own.hear(news, cx);
        if let Some(arrived) = heard.arrived {
            self.arrived(arrived, front, cx);
        }
        self.come(cx);
        if is_read {
            self.moments_are_old();
        }
        is_read
    }

    /// Makes the place as it is to be, as soon as the rows for that are
    /// there, or it is clear that they are not.
    fn come(&mut self, cx: &mut Cx<Atlas>) {
        let (Some(rows), Some(coming)) = (self.own.rows(), &self.coming) else { return };
        let mut wanted = coming.chosen.iter().chain(coming.sight.as_ref().map(Sight::key));
        if *rows.phase() == Phase::Reading && !wanted.all(|key| rows.get(key).is_some()) {
            return;
        }
        let Left { mut chosen, sight } = self.coming.take().unwrap_or_default();
        let sight = sight.filter(|row| rows.get(row.key()).is_some());
        chosen.retain(|key| rows.get(key).is_some());
        self.own.chosen.select_keys(chosen);
        if let Some(row) = sight {
            self.bring(row, cx);
        }
    }

    /// Brings `row` in sight.
    fn bring(&self, row: Sight, cx: &mut Cx<Atlas>) {
        match row {
            Sight::AtTop(key) => cx.scroll_to_row(self.list(), key),
            Sight::Anywhere(key) => cx.reveal(self.list(), key),
        }
    }

    /// Chooses `names` alone and brings the first of them in sight.
    pub fn point_to(&mut self, names: Vec<Name>, cx: &mut Cx<Atlas>) {
        if let Some(first) = names.first() {
            cx.reveal(self.list(), Arc::clone(first));
        }
        self.own.chosen.select_keys(names);
    }

    /// The person chose rows here, when the work with the number `after` was
    /// the last that had been asked for.
    pub fn chose(&mut self, after: u64) {
        self.chosen_after = after;
    }

    /// No work is known here: the numbers of what was are of another window.
    pub fn has_no_work(&mut self) {
        (self.chosen_after, self.expected_of) = (0, 0);
        self.naming = None;
    }

    /// These names were made by the work with the number `of`: they are
    /// chosen and brought in sight once they are there, unless the person
    /// chose others since they asked for it, or what is in `front` is about
    /// the files. Under a menu they wait until it is gone. The person then
    /// gives the first of them its name, if `then` says so.
    pub fn expect(
        &mut self,
        names: Vec<Name>,
        of: u64,
        then: Naming,
        front: Front,
        cx: &mut Cx<Atlas>,
    ) {
        self.expected_of = of;
        let Some(rows) = self.own.rows_mut() else { return };
        let first = names.first().cloned();
        self.naming = match then {
            Naming::No => None,
            Naming::OrLeave => first.map(|name| (name, None)),
            Naming::OrUndo(act) => first.map(|name| (name, act)),
        };
        if let Some(arrived) = rows.expect(names).arrived {
            self.arrived(arrived, front, cx);
        }
    }

    /// The menu in front of the files is gone: what arrived under it is taken
    /// in, as `front` is then.
    pub fn uncovered(&mut self, front: Front, cx: &mut Cx<Atlas>) {
        if let Some(names) = self.held.take() {
            self.arrived(names, front, cx);
        }
    }

    fn arrived(&mut self, names: Vec<Name>, front: Front, cx: &mut Cx<Atlas>) {
        if front == Front::Asks || self.chosen_after >= self.expected_of {
            self.naming = None;
            return;
        }
        if front == Front::Menu {
            self.held = Some(names);
            return;
        }
        let named = self.naming.as_ref().map(|(name, _)| name).filter(|name| names.contains(name));
        if let Some(name) = named {
            cx.edit_row(self.list(), Arc::clone(name));
        }
        self.point_to(names, cx);
    }

    /// The person gives a name to a row that has one already.
    pub fn names_another(&mut self) {
        self.naming = None;
    }

    /// The act to undo if the row `key` was made for the person to name it
    /// and they did not. They are asked once.
    pub fn just_made(&mut self, key: &Name) -> Option<u64> {
        self.naming.take().filter(|(name, _)| name == key).and_then(|(_, act)| act)
    }

    /// Shows its rows as `view` says.
    pub fn show_as(&mut self, view: View, cx: &mut Cx<Atlas>) {
        let looks_other = view.look != self.view.look || view.points != self.view.points;
        self.visit = Visit::Own;
        self.view = view;
        let across = self.view.look == Look::List;
        let start = if across { Edge::Start } else { Edge::Top };
        let is_another_order = self.own.sort(self.view.order, start, cx);
        if looks_other && !is_another_order {
            // The same rows stay in sight, in a list of another kind.
            let chosen = self.own.chosen_in_sight().cloned().map(Sight::Anywhere);
            let row = chosen.or_else(|| self.own.first_seen().cloned().map(Sight::AtTop));
            row.into_iter().for_each(|row| self.bring(row, cx));
        }
    }

    /// Shows its rows with the largest first until it goes elsewhere.
    pub fn show_by_size(&mut self, cx: &mut Cx<Atlas>) {
        self.show_as(largest_first(self.view.clone()), cx);
        self.visit = Visit::BySize;
    }

    /// The settings or the views changed, here or in another window.
    pub fn follow(&mut self, with: With<'_>, cx: &mut Cx<Atlas>) {
        let (view, visit) = (self.view_here(with), self.visit);
        if visit != Visit::BySize && view != self.view {
            self.show_as(view, cx);
            self.visit = visit;
        }
        for beside in &mut self.beside {
            beside.sort(with.common.view(beside.place()).order, Edge::Top, cx);
        }
        self.show_hidden(with.hidden, cx);
    }

    /// Shows hidden files, or does not.
    pub fn show_hidden(&mut self, show: bool, cx: &mut Cx<Atlas>) {
        self.lists_mut().for_each(|list| list.show_hidden(show, cx));
    }

    /// Shows `only` these files, and folders.
    pub fn show_only(&mut self, only: &Only, cx: &mut Cx<Atlas>) {
        self.lists_mut().for_each(|list| list.show_only(only.clone(), cx));
    }

    /// It is the day of `now`.
    pub fn new_day(&mut self, now: DateTime, cx: &mut Cx<Atlas>) {
        for rows in self.lists_mut().filter_map(Listed::rows_mut) {
            rows.new_day(now, cx);
        }
    }
}

/// `view` as details, the largest first, where each shows its part of the
/// whole.
fn largest_first(view: View) -> View {
    let order = Order { down: true, groups: Groups::No, ..view.order.sorted_by(Column::Size) };
    View { order, ..view.looking(Look::Details) }
}
