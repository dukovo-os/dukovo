// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of the Desktop folder on one screen: the folder's rows, the
//! work on them that was asked for here, and what comes of it.
//!
//! docd(8) does the work. What it needs a person for opens in windows of
//! Atlas: a desktop lies under every window, and a question there would be
//! read by nobody.

use std::collections::HashSet;
use std::slice;
use std::sync::Arc;

use dukui::layout::Point;
use dukui::prelude::*;
use file_kit::content::Draft;
use file_kit::list::{Folder, Item, News, Phase};
use file_kit::menus::Does;
use file_kit::names::Name;
use file_kit::paste;
use file_kit::pictures::Wanted;
use file_kit::places::Where;
use file_kit::work::{Asked, Step, Then, Told, UNDO_FOR, words};
use file_work::ask::End;
use file_work::plan::{Act, Item as Planned};
use file_work::said::Why;
use file_work::{join, split};
use settings_file::desktop::Sort;

use super::shown::{files_of, is_sorted, shows_files};
use super::{Desktop, DesktopCommand};
use crate::desk::DeskCommand;
use crate::desktop_files::{DesktopFilesCommand, Shower};
use crate::desktop_icons::edit::Change;
use crate::desktop_icons::grid::{Placed, place_at};
use crate::desktop_icons::kept::Seen;
use crate::desktop_icons::{Icon, Id};
use crate::files::Opens;
use crate::menus::Action;
use crate::panels::acts;

/// Files that were dropped at a point of the desktop and are not there yet.
#[derive(Clone, Debug)]
pub(super) struct Landing {
    /// The number of the work that brings them.
    pub work: u64,
    /// The point.
    pub at: Point,
    /// Those that have their places already. The others get other names, as
    /// theirs are taken, which docd finds.
    pub placed: Vec<Name>,
}

/// A file that was only just made, for the person to give it a name.
#[derive(Clone, Debug)]
pub(super) struct Made {
    name: Name,
    /// What undoes that, for a person who gives it none.
    act: Option<u64>,
    /// Whether it is there and its name is being typed.
    shows: bool,
}

impl Desktop {
    /// Reads the Desktop folder as the settings have it, for as long as its
    /// files show here.
    pub(super) fn follow_files(&mut self, cx: &mut Cx<Desktop>) {
        let (desk, files) = (self.desk.get(), self.files.get());
        let sort = desk.icon_settings().sort;
        // An order that is chosen in Settings takes the files' places from
        // them, as "Sort by" does here.
        if self.sort.replace(sort).is_some_and(|before| before != sort) && sort != Sort::None {
            cx.send(&self.files, DesktopFilesCommand::Changed(Change::Order(Vec::new())));
        }
        if !shows_files(&desk, self.screen) {
            self.folder = None;
        } else if let Some(folder) = &mut self.folder {
            if folder.order() != files.order(sort) {
                folder.set_order(files.order(sort), cx);
            }
            if folder.shows_hidden() != files.shows_hidden() {
                folder.show_hidden(files.shows_hidden(), cx);
            }
            folder.count_folders(files.counts_folders(sort));
        } else {
            self.folder = Some(Folder::new(files.folder(), files.setup(sort, cx.now())));
        }
    }

    /// Something was found about the folder.
    pub(super) fn heard(&mut self, news: News, cx: &mut Cx<Desktop>) {
        let Some(folder) = &mut self.folder else { return };
        let arrived = folder.hear(news, cx).arrived;
        self.take_new_name(cx);
        if let Some(names) = arrived {
            self.arrived(names, cx);
        }
        self.look(cx);
    }

    /// The file that was given a new name here stays where it is, and chosen,
    /// from the moment that it has the name.
    fn take_new_name(&mut self, cx: &mut Cx<Desktop>) {
        let has_it = |(from, to): &(Name, Name)| {
            let folder = self.folder.as_ref();
            folder.is_some_and(|folder| folder.get(from).is_none() && folder.get(to).is_some())
        };
        let Some((from, to)) = self.named.take_if(|named| has_it(named)) else { return };
        let (old, new) = (Id::File(Arc::clone(&from)), Id::File(Arc::clone(&to)));
        if self.files.get().at(&old).is_some() {
            cx.send(&self.files, DesktopFilesCommand::Renamed(from, to));
        }
        let had_keyboard = self.surface.focus() == Some(&old);
        self.surface.renamed(&old, &new);
        if had_keyboard {
            self.focus(Some(&new), cx);
        }
    }

    /// Files that work brought are there: they are chosen, and the name of one
    /// that the person made is typed.
    pub(super) fn arrived(&mut self, names: Vec<Name>, cx: &mut Cx<Desktop>) {
        // A file that is given a new name stays chosen as it is.
        if self.named_early().is_some_and(|early| names == slice::from_ref(early)) {
            return;
        }
        // What the person does next is about what they chose, if they chose
        // something since they asked for the work.
        if self.chosen_after >= self.expected_of {
            self.made = None;
            return;
        }
        // An open menu is about what is chosen, so these wait until it is
        // gone.
        if self.is_covered {
            self.held = Some(names);
            return;
        }
        let made = self.made.as_mut().filter(|made| names.contains(&made.name));
        if let Some(made) = made {
            made.shows = true;
            let name = Arc::clone(&made.name);
            self.start_name(&Id::File(name), cx);
        } else {
            self.surface.choose(names.into_iter().map(Id::File));
        }
    }

    /// Goes by what shows now: the facts of these files come first, each
    /// icon that is new here keeps its place from now on, and what is gone is
    /// no longer chosen.
    pub(super) fn look(&mut self, cx: &mut Cx<Desktop>) {
        let icons = self.icons(&self.desk.get());
        let names = files_of(&icons);
        if let Some(folder) = &self.folder
            && names != self.asked_for
        {
            folder.show_rows(names.clone());
            self.asked_for = names;
        }
        self.show_pictures(&icons, cx);
        self.keep_places(&icons, cx);
        self.surface.keep(&icons);
    }

    /// Has the small pictures made of the files among `icons`.
    fn show_pictures(&mut self, icons: &[Icon], cx: &mut Cx<Desktop>) {
        let folder = self.files.get().folder();
        let points = f64::from(self.desk.get().icon_settings().size);
        let items = icons.iter().filter_map(|icon| self.item(icon.id().file()?));
        let files: Vec<Wanted> =
            items.filter_map(|item| Wanted::of(item, &folder, points, false)).collect();
        if files != self.pictured {
            self.pictured.clone_from(&files);
            let shower = Shower::Desktop(self.screen);
            cx.send(&self.files, DesktopFilesCommand::Shows(shower, files));
        }
    }

    /// Whether each icon stands where it is to stay: the folder is read and in
    /// its order, and there is a place for every file.
    fn is_settled(&self, icons: &[Icon]) -> bool {
        let (desk, files) = (self.desk.get(), self.files.get());
        if Desktop::rules(&desk).arrange || self.moving.is_some() {
            return false;
        }
        let Some(folder) = &self.folder else { return !shows_files(&desk, self.screen) };
        let is_read = matches!(folder.phase(), Phase::Ready | Phase::Gone);
        is_read
            && folder.order() == files.order(desk.icon_settings().sort)
            && is_sorted(folder, &self.asked_for)
            && !icons.iter().any(|icon| *icon.id() == Id::More)
    }

    /// Has each icon stay where it is, so that none moves as others come and
    /// go.
    fn keep_places(&self, icons: &[Icon], cx: &mut Cx<Desktop>) {
        let is_settled = self.is_settled(icons);
        let files = self.files.get();
        let of_files = icons.iter().filter(|icon| !matches!(icon.id(), Id::App(_) | Id::More));
        let seen = of_files.map(|icon| {
            let item = icon.id().file().and_then(|name| self.item(name));
            let facts = item.and_then(|item| item.facts.as_ref());
            let number = facts.and_then(|facts| facts.seen).map(|seen| (seen.dev, seen.ino));
            // One that is not known yet may be a file with a new name, which
            // has a place.
            let is_known = item.is_none() || number.is_some();
            let at = (is_settled && is_known).then_some(icon.placed.at);
            Seen { id: icon.id().clone(), number, at }
        });
        let seen: Vec<Seen> = seen.filter(|seen| files.is_news(seen)).collect();
        if !seen.is_empty() {
            let placed = files.placed_files().filter(|name| self.item(name).is_some());
            let there: HashSet<Name> = placed.cloned().collect();
            cx.send(&self.files, DesktopFilesCommand::Seen(seen, there));
        }
    }

    /// The files that are chosen, or none if something else is among them.
    pub(super) fn chosen_files(&self) -> Vec<Arc<Item>> {
        let chosen = self.surface.chosen(&self.icons(&self.desk.get())).into_iter();
        let files = chosen.map(|id| id.file().and_then(|name| self.item(name)).cloned());
        files.collect::<Option<_>>().unwrap_or_default()
    }

    /// The items of a plan for `files` of the Desktop folder, with where each
    /// goes.
    pub(super) fn planned(
        &self,
        files: &[Arc<Item>],
        to: impl Fn(&Item) -> Option<String>,
    ) -> Vec<Planned> {
        let folder = self.files.get().folder();
        files.iter().map(|item| item.planned(&folder, to(item))).collect()
    }

    /// Asks docd for `act` with `items`, and for what `then` says after it.
    /// Gives the number of the work.
    pub(super) fn ask(
        &mut self,
        act: &Act,
        items: Vec<Planned>,
        then: Then,
        cx: &mut Cx<Desktop>,
    ) -> Option<u64> {
        if items.is_empty() {
            return None;
        }
        let files = self.files.get();
        let place = Where::Folder(files.folder());
        drop(files);
        Some(self.ask_for(act, Asked::new(act, &items, place).followed_by(then), items, cx))
    }

    /// Asks docd for `act` with `items`, which is known here as `asked`.
    /// Gives the number of the work.
    pub(super) fn ask_for(
        &mut self,
        act: &Act,
        asked: Asked,
        items: Vec<Planned>,
        cx: &mut Cx<Desktop>,
    ) -> u64 {
        let told = self.files.get().docd().act(act.clone(), items);
        self.follow_work(asked, told, cx)
    }

    /// Makes the file `name` of `draft` in the folder `into`. The person
    /// gives it a name of their own where they see it.
    pub(super) fn make_of(&mut self, into: &str, name: &Text, draft: Draft, cx: &mut Cx<Desktop>) {
        let folder = self.files.get().folder();
        let then = if folder == into { Then::Name } else { Then::Rest };
        let to = join(into, &cx.words(name));
        let items = vec![Planned { free: true, ..Planned::going(draft.path(), to) }];
        let asked = Asked::new(&Act::MakeFile, &items, Where::Folder(folder));
        self.ask_for(&Act::MakeFile, asked.followed_by(then).drafted(draft), items, cx);
    }

    /// Asks docd for `act` with these files, which are gone from here once it
    /// is done.
    pub(super) fn ask_about(&mut self, act: &Act, files: &[Arc<Item>], cx: &mut Cx<Desktop>) {
        let items = self.planned(files, |_| None);
        if items.is_empty() {
            return;
        }
        let shared = self.files.get();
        let rows = files.iter().map(|item| Arc::clone(&item.key)).collect();
        let asked = Asked::new(act, &items, Where::Folder(shared.folder())).of_rows(rows);
        let told = shared.docd().act(act.clone(), items);
        drop(shared);
        self.follow_work(asked, told, cx);
    }

    fn follow_work(&mut self, asked: Asked, told: Told<Step>, cx: &mut Cx<Desktop>) -> u64 {
        let number = self.working.add(asked);
        cx.stream(told, move |step| DesktopCommand::Work(number, step));
        number
    }

    /// Undoes the act with the number `act`.
    pub(super) fn take_back(&mut self, act: u64, cx: &mut Cx<Desktop>) {
        let files = self.files.get();
        let told = files.docd().undo(act);
        let asked = Asked::undoing(Where::Folder(files.folder()));
        drop(files);
        self.follow_work(asked, told, cx);
    }

    /// Undoes what was done with files last, wherever that was.
    pub(super) fn undo_work(&mut self, cx: &mut Cx<Desktop>) {
        let last = self.files.get().back().undo.as_ref().map(|doing| doing.id);
        if let Some(act) = last {
            self.take_back(act, cx);
        }
    }

    /// Does again what was undone last.
    pub(super) fn redo_work(&mut self, cx: &mut Cx<Desktop>) {
        let files = self.files.get();
        let Some(doing) = files.back().redo.clone() else { return };
        let told = files.docd().redo(doing.id);
        let asked = Asked::again(doing, Where::Folder(files.folder()));
        drop(files);
        self.follow_work(asked, told, cx);
    }

    /// docd told something of the work with the number `number`.
    pub(super) fn worked(&mut self, number: u64, step: Step, cx: &mut Cx<Desktop>) {
        if matches!(step, Step::Job(_) | Step::Ended(_)) && self.working.takes_cut(number) {
            paste::leave(cx);
            cx.send(&self.files, DesktopFilesCommand::Cut(Vec::new()));
        }
        match step {
            Step::Job(job) => {
                self.working.began(number, job);
                return;
            }
            Step::GoesOn => {
                let job = self.working.opens_window_for(number, self.desk.get().jobs());
                if let Some(job) = job {
                    self.open(Opens::Following(job), cx);
                }
                return;
            }
            Step::Names { job, count } => return self.open(Opens::Names(job, count), cx),
            Step::Locked { job } => return self.open(Opens::Password(job), cx),
            Step::Ended(_) | Step::Refused(_) | Step::Lost => {}
        }
        let Some(asked) = self.working.ended(number) else { return };
        let named = |(from, _): &(Name, Name)| asked.rows.contains(from);
        let renamed = self.named.as_ref().is_some_and(named);
        match step {
            Step::Ended(end) => self.ended(number, asked, &end, cx),
            // Somebody who closed the prompt needs no word of it.
            Step::Refused(failure) if failure.is_canceled() => {}
            Step::Refused(failure) => {
                let why = words::refused(&failure, self.files.get().places());
                self.refuse(why, cx);
            }
            Step::Lost => self.refuse(words::lost(), cx),
            Step::Job(_) | Step::GoesOn | Step::Names { .. } | Step::Locked { .. } => {}
        }
        // One that is still there got no new name.
        let is_there = |(from, _): &(Name, Name)| self.item(from).is_some();
        if renamed && self.named.as_ref().is_some_and(is_there) {
            self.named = None;
            self.look(cx);
        }
    }

    fn ended(&mut self, number: u64, asked: Asked, end: &End, cx: &mut Cx<Desktop>) {
        let folder = self.files.get().folder();
        self.take_out(&asked, end, cx);
        // What has no Trash where it lies can be deleted for good, which
        // Atlas asks about.
        if asked.doing.act == Act::Trash {
            let kept = end.left.iter().filter(|left| left.why == Why::NoTrash);
            let kept: Vec<String> = kept.map(|left| left.path.clone()).collect();
            self.have_atlas(&Does::DeleteForGood, &kept, cx);
        }
        let made = end.made.iter().filter_map(|path| split(path));
        let here = made.filter(|(above, _)| *above == folder).map(|(_, name)| Name::from(name));
        let here: Vec<Name> = here.collect();
        if let Some(landing) = self.landing.take_if(|landing| landing.work == number) {
            let others = here.iter().filter(|name| !landing.placed.contains(name));
            self.land(&others.cloned().collect::<Vec<_>>(), landing.at, cx);
        }
        if let [name] = &here[..]
            && asked.then != Then::Rest
        {
            // Files may be on their way into a folder that was made for them.
            let act = end.act.filter(|_| asked.then == Then::Name);
            self.made = Some(Made { name: Arc::clone(name), act, shows: false });
        }
        self.expected_of = number;
        if !here.is_empty()
            && let Some(folder) = &mut self.folder
            && let Some(names) = folder.expect(here).arrived
        {
            self.arrived(names, cx);
        }
        match asked.then {
            Then::Rest => {
                let said = words::ended_here(&asked.doing, end, self.files.get().places());
                let Some(said) = said else { return };
                let note = cx.show_note(said).stays(UNDO_FOR);
                if let Some(act) = end.act {
                    note.command(DesktopCommand::TakeBack(act));
                }
            }
            // Nothing from before is put back here.
            Then::Name => {}
            Then::Fill(these) => {
                let Some(folder) = end.made.first() else { return };
                let into = |item: Planned| {
                    let to = join(folder, split(&item.path)?.1);
                    Some(Planned { to: Some(to), ..item })
                };
                let items = these.into_iter().filter_map(into).collect();
                self.ask(&Act::Move, items, Then::Rest, cx);
            }
        }
    }

    /// Takes the icons out of the files that went, all but those that docd
    /// left where they were.
    fn take_out(&mut self, asked: &Asked, end: &End, cx: &mut Cx<Desktop>) {
        // The list of what was left out is not whole when it is long: then
        // the reader of the folder finds what went.
        if asked.rows.is_empty() || end.ended.left > end.left.len() as u64 {
            return;
        }
        let Some(folder) = &mut self.folder else { return };
        let path = folder.path().unwrap_or("/").to_owned();
        let stays = |key: &Name| end.left.iter().any(|left| left.path == join(&path, key));
        let gone: Vec<Name> = asked.rows.iter().filter(|key| !stays(key)).cloned().collect();
        folder.take_out(&gone, cx);
        self.take_new_name(cx);
        self.look(cx);
    }

    /// Has the files `names`, which are here or about to be, stand around the
    /// point `at`, but for those that have a place.
    pub(super) fn land(&self, names: &[Name], at: Point, cx: &mut Cx<Desktop>) {
        let desk = self.desk.get();
        let (grid, rules) = (self.grid(&desk), Desktop::rules(&desk));
        if rules.arrange {
            return;
        }
        let mut placed = self.placed(&desk);
        placed.retain(|icon| icon.id.file().is_none_or(|name| !names.contains(name)));
        let mut places = Vec::new();
        for name in names {
            let id = Id::File(Arc::clone(name));
            let at = place_at(&grid, rules, &placed, at);
            placed.push(Placed { id: id.clone(), at, drifts: false });
            places.push((id, at));
        }
        cx.send(&self.files, DesktopFilesCommand::Changed(Change::Place(places)));
    }

    /// The person leaves the name of `id` as it is. A file that was made only
    /// for them to name it goes again.
    pub(super) fn forget_made(&mut self, takes_back: bool, cx: &mut Cx<Desktop>) {
        let made = self.made.take_if(|made| made.shows);
        if takes_back && let Some(act) = made.and_then(|made| made.act) {
            self.take_back(act, cx);
        }
    }

    /// Says why something was not done.
    pub(super) fn refuse(&self, why: Text, cx: &mut Cx<Desktop>) {
        cx.send(&self.desk, DeskCommand::Done(Err(why)));
    }

    /// Opens a window of Atlas.
    pub(super) fn open(&self, what: Opens, cx: &mut Cx<Desktop>) {
        acts::act(Action::from(what), self.screen, &self.desk, cx);
    }
}
