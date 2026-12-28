// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What becomes of the work that was asked for: the rows follow it, what it
//! made is chosen, and the bar at the bottom offers to undo it. And undo,
//! redo, and files that are dropped.

use dukui::drag::{DataKind, DropData, DropOffer, DropOperation};
use dukui::{Cx, Place, Text, t};
use file_kit::asking::Asking;
use file_kit::drag::{self, Target};
use file_kit::earlier;
use file_kit::names::Name;
use file_kit::order::Group;
use file_kit::paste::{self, Paste};
use file_kit::places::Where;
use file_kit::work::{Asked, Step, Then, Told, UNDO_FOR, words};
use file_work::ask::{Doing, End, Saying};
use file_work::plan::{Act, Item as Planned};
use file_work::said::Why;
use file_work::{join, split};

use crate::commands::{AtlasCommand, MenuOf};
use crate::common::CommonCommand;
use crate::listed::ListId;
use crate::pane::{Front, Naming, Pane};
use crate::questions::Question;
use crate::window::Atlas;
use crate::work_window::{WorkWindow, clashes, locked};
use crate::working;

impl Atlas {
    /// Follows what docd tells of the work `asked`.
    pub(super) fn follow_work(&mut self, asked: Asked, told: Told<Step>, cx: &mut Cx<Atlas>) {
        let number = self.working.add(asked);
        self.mark_deleting();
        cx.stream(told, move |step| AtlasCommand::Work(number, step));
    }

    /// Dims the rows on the screen that are being deleted for good.
    pub(super) fn mark_deleting(&mut self) {
        working::mark(&self.working, &mut self.tabs.shown_mut().holds);
    }

    /// docd told something of the work with the number `number`.
    pub(crate) fn worked(&mut self, number: u64, step: Step, cx: &mut Cx<Atlas>) {
        if matches!(step, Step::Job(_) | Step::Ended(_)) && self.working.takes_cut(number) {
            paste::leave(cx);
            cx.send(&self.common, CommonCommand::Cut(Vec::new()));
        }
        match step {
            Step::Job(job) => {
                self.working.began(number, job);
                self.mark_deleting();
                return;
            }
            Step::GoesOn => {
                let job = self.working.opens_window_for(number, self.common.get().jobs());
                if let Some(job) = job {
                    cx.open_window(WorkWindow::window(self.common.clone(), job));
                }
                return;
            }
            Step::Names { job, count } => {
                if self.working.makes_room(number) {
                    let docd = self.common.get().docd().clone();
                    cx.spawn(earlier::make_room(docd, job), move |is_answered| {
                        AtlasCommand::AskNames { job, count, is_answered }
                    });
                } else {
                    self.ask_names(job, count, cx);
                }
                return;
            }
            Step::Locked { job } => {
                let docd = self.common.get().docd().clone();
                cx.open_window(locked::window(self.common.clone(), docd, job));
                return;
            }
            Step::Ended(_) | Step::Refused(_) | Step::Lost => {}
        }
        let Some(asked) = self.working.ended(number) else { return };
        working::unmark(&asked, &mut self.tabs.shown_mut().holds);
        self.photos_came(&asked.place, cx);
        match step {
            Step::Ended(end) => self.ended(number, asked, &end, cx),
            // Somebody who closed the prompt needs no word of it.
            Step::Refused(failure) if failure.is_canceled() => {}
            Step::Refused(failure) => {
                let why = words::refused(&failure, self.common.get().places());
                self.trouble = Some(why);
            }
            Step::Lost => self.trouble = Some(words::lost()),
            Step::Job(_) | Step::GoesOn | Step::Names { .. } | Step::Locked { .. } => {}
        }
    }

    /// Asks what becomes of `count` names that the work `job` of docd's
    /// needs and that are taken.
    pub(crate) fn ask_names(&self, job: u64, count: u64, cx: &mut Cx<Atlas>) {
        let docd = self.common.get().docd().clone();
        cx.open_window(clashes::window(self.common.clone(), docd, job, count));
    }

    /// What is open in front of the files.
    pub(crate) fn front(&self) -> Front {
        let asks = self.asks_for_file
            || self.question.is_some()
            || self.sheet.is_some()
            || self.asking.is_some();
        if asks {
            Front::Asks
        } else if self.is_covered {
            Front::Menu
        } else {
            Front::Nothing
        }
    }

    fn ended(&mut self, number: u64, asked: Asked, end: &End, cx: &mut Cx<Atlas>) {
        self.take_out(&asked, end, cx);
        // What was done may be in a folder that shows as it was.
        self.halves_mut().iter_mut().for_each(Pane::moments_are_old);
        // Files may be on their way into a folder that was made for them.
        let naming = match asked.then {
            Then::Rest => Naming::No,
            Then::Name => Naming::OrUndo(end.act),
            Then::Fill(_) => Naming::OrLeave,
        };
        let front = self.front();
        let made: Vec<_> = end.made.iter().filter_map(|path| split(path)).collect();
        for pane in self.halves_mut().iter_mut() {
            let here = made.iter().filter(|(above, _)| Some(*above) == pane.path());
            let names: Vec<Name> = here.map(|(_, name)| Name::from(*name)).collect();
            if !names.is_empty() {
                pane.expect(names, number, naming, front, cx);
            }
        }
        if asked.needs_administrator(end) {
            let end = end.clone();
            cx.spawn_blocking(move || Question::administrator(asked, &end), AtlasCommand::Ask);
            return;
        }
        if let Some(items) = self.left_of_the_trash(&asked, end) {
            self.asks(Question::NoTrash(items));
            return;
        }
        if let Some(question) = Question::left_outside(end) {
            self.asks(question);
            return;
        }
        match asked.then {
            Then::Rest => self.offer_undo(&asked.doing, end, cx),
            Then::Name => {}
            Then::Fill(these) => {
                if let Some(folder) = end.made.first() {
                    let into = |item: Planned| {
                        let to = join(folder, split(&item.path)?.1);
                        Some(Planned { to: Some(to), ..item })
                    };
                    let items = these.into_iter().filter_map(into).collect();
                    self.ask(&Act::Move, items, cx);
                }
            }
        }
    }

    /// What `asked` was to put into the Trash and `end` says has none where
    /// it lies, each as its row shows it.
    fn left_of_the_trash(&mut self, asked: &Asked, end: &End) -> Option<Vec<Planned>> {
        if asked.doing.act != Act::Trash {
            return None;
        }
        let folder = asked.place.path().unwrap_or("/");
        let row_of = |path: &str| {
            let (_, name) = split(path).filter(|(above, _)| *above == folder)?;
            let panes = self.halves().iter().filter(|pane| pane.place() == &asked.place);
            panes.filter_map(|pane| pane.get(name)).next().cloned()
        };
        let left = end.left.iter().filter(|left| left.why == Why::NoTrash);
        let items: Vec<Planned> = left
            .map(|left| match row_of(&left.path) {
                Some(row) => row.planned(folder, None),
                None => Planned::new(left.path.clone()),
            })
            .collect();
        (!items.is_empty()).then_some(items)
    }

    /// Takes the rows out that went to the Trash or back out of it, all but
    /// those docd left where they were.
    fn take_out(&mut self, asked: &Asked, end: &End, cx: &mut Cx<Atlas>) {
        // The list of what was left out is not whole when it is long: then
        // the reader of the folder finds the rows that went.
        if asked.rows.is_empty() || end.ended.left > end.left.len() as u64 {
            return;
        }
        let folder = asked.place.path().unwrap_or("/");
        let stays = |key: &Name| end.left.iter().any(|left| left.path == join(folder, key));
        let gone: Vec<Name> = asked.rows.iter().filter(|key| !stays(key)).cloned().collect();
        for list in self.halves_mut().lists_of(&asked.place) {
            list.take_out(&gone, cx);
        }
    }

    /// Says at the bottom what was done, with Undo where it can be undone.
    fn offer_undo(&self, doing: &Doing, end: &End, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let Some(said) = words::ended_here(doing, end, common.places()) else { return };
        let note = cx.show_note(said);
        if let Some(act) = end.act {
            note.stays(UNDO_FOR).command(AtlasCommand::TakeBack(act));
        }
    }

    /// Stops the work with the number `job` in docd's list. What is whole by
    /// then stays, and can be undone.
    pub(crate) fn stop_work(&self, job: u64, cx: &mut Cx<Atlas>) {
        let docd = self.common.get().docd().clone();
        cx.spawn(async move { docd.say(job, Saying::Stop).await }, AtlasCommand::Told);
    }

    /// Asks for `asked` once more, as an administrator, who is asked on the
    /// trusted prompt.
    pub(crate) fn ask_as_administrator(&mut self, asked: Asked, cx: &mut Cx<Atlas>) {
        let Some(job) = asked.job else { return };
        let told = self.common.get().docd().again(job, true);
        self.follow_work(asked.by_administrator(), told, cx);
    }

    /// The person has read what the work with the number `job` left out:
    /// docd's list needs it no more.
    pub(crate) fn seen_work(&self, job: u64, cx: &mut Cx<Atlas>) {
        let docd = self.common.get().docd().clone();
        cx.spawn(async move { docd.say(job, Saying::Seen).await }, AtlasCommand::Told);
    }

    /// The row `key` keeps the name it has. If it was only just made, for
    /// the person to name it, it goes again.
    pub(crate) fn kept_name(&mut self, key: &Name, cx: &mut Cx<Atlas>) {
        if let Some(act) = self.halves_mut().used_mut().just_made(key) {
            self.take_back(act, cx);
        }
    }

    /// Undoes what was done last.
    pub(super) fn undo(&mut self, cx: &mut Cx<Atlas>) {
        let last = self.common.get().back().undo.as_ref().map(|doing| doing.id);
        if let Some(act) = last {
            self.take_back(act, cx);
        }
    }

    /// Undoes the act with the number `act`.
    pub(crate) fn take_back(&mut self, act: u64, cx: &mut Cx<Atlas>) {
        let told = self.common.get().docd().undo(act);
        self.follow_work(Asked::undoing(self.used().place().clone()), told, cx);
    }

    /// Does again what was undone last.
    pub(super) fn redo(&mut self, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let Some(doing) = common.back().redo.clone() else { return };
        let told = common.docd().redo(doing.id);
        drop(common);
        let place = self.used().place().clone();
        self.follow_work(Asked::again(doing, place), told, cx);
    }

    /// Files were dropped in the list `list`, on a row or beside them all.
    pub(crate) fn dropped(&mut self, list: ListId, data: &DropData, cx: &mut Cx<Atlas>) {
        if let Some(target) = self.drop_target(list, &data.place()) {
            self.drop_on(&target, data, cx);
        }
    }

    /// Where a drop at `place` in the list `list` goes: into a folder on its
    /// row, else, beside the rows, into the folder shown. A row that is no
    /// folder takes none, which leaves it to the list as a whole.
    pub(crate) fn drop_target(&self, list: ListId, place: &Place<Name, Group>) -> Option<Where> {
        let listed = self.listed(list)?;
        match (listed.place(), place) {
            (Where::Folder(path), Place::On(key)) => {
                let folder = listed.get(key).filter(|item| item.is_folder())?;
                Some(Where::Folder(folder.path(path)))
            }
            (Where::Folder(path), _) => Some(Where::Folder(path.clone())),
            (Where::Search(_) | Where::Recent | Where::Shared, Place::On(key)) => {
                let folder = listed.get(key).filter(|item| item.is_folder())?;
                Some(Where::Folder(folder.key.to_string()))
            }
            (Where::Trash, Place::On(_))
            | (
                Where::Computer
                | Where::Administrator(_)
                | Where::Recent
                | Where::Shared
                | Where::Network
                | Where::Search(_)
                | Where::Earlier(_)
                | Where::Photos(_),
                _,
            ) => None,
            (Where::Trash, _) => Some(Where::Trash),
        }
    }

    /// Files were dropped on `target`: with the other button, the person is
    /// asked what becomes of them there.
    pub(crate) fn drop_on(&mut self, target: &Where, data: &DropData, cx: &mut Cx<Atlas>) {
        if self.is_led_by(data.kinds()) {
            return self.go_to_files(&paste::paths_of(data), cx);
        }
        match target {
            Where::Trash => {
                let items: Vec<_> = paste::paths_of(data).into_iter().map(Planned::new).collect();
                if self.common.get().files().ask_trash && !items.is_empty() {
                    self.asks(Question::Dropped(items));
                } else {
                    self.ask(&Act::Trash, items, cx);
                }
            }
            Where::Folder(into) if data.asks() => {
                let paste = Paste::dropped(into.clone(), data);
                let last = self.common.get().dragged().as_deref().cloned();
                self.asking = Some(Asking::of(paste, last.as_ref()));
                cx.show_drop_menu(MenuOf::Dropped, data);
            }
            Where::Folder(into) => self.bring(&Paste::dropped(into.clone(), data), cx),
            Where::Administrator(_)
            | Where::Computer
            | Where::Recent
            | Where::Shared
            | Where::Network
            | Where::Search(_)
            | Where::Earlier(_)
            | Where::Photos(_) => {}
        }
    }

    /// Whether a drop of these `kinds` leads to the files, wherever it is: in
    /// a chooser the files of another program are what the person means to
    /// choose, and none is moved.
    fn is_led_by(&self, kinds: &[DataKind]) -> bool {
        self.chooser.is_some() && !kinds.contains(&DataKind::own::<Vec<String>>())
    }

    /// What a drop of what is being dragged would do on `target`, for the
    /// pointer.
    pub(crate) fn takes(&self, target: &Where, offer: &DropOffer) -> Option<DropOperation> {
        if self.is_led_by(offer.kinds()) {
            return Some(DropOperation::Copy);
        }
        self.drop_does(target, offer)?.ok().map(drag::Does::operation)
    }

    /// What is said at the pointer of a drop on `target`: "Move to
    /// Receipts", or why it cannot be dropped there.
    pub(crate) fn drop_words(&self, target: &Where, offer: &DropOffer) -> Option<Text> {
        if self.is_led_by(offer.kinds()) {
            return Some(t!("atlas-chooser-goes-to"));
        }
        match self.drop_does(target, offer)? {
            Ok(does) => Some(drag::words(does, Target::of(target)?, self.common.get().places())),
            Err(why) => why,
        }
    }

    fn drop_does(
        &self,
        target: &Where,
        offer: &DropOffer,
    ) -> Option<Result<drag::Does, Option<Text>>> {
        let common = self.common.get();
        let own = offer.kinds().contains(&DataKind::own::<Vec<String>>());
        // A drag of this program whose files are not known takes nothing.
        let dragged = common.dragged().filter(|_| own);
        if own && dragged.is_none() {
            return None;
        }
        Some(drag::offered(offer, dragged.as_deref(), Target::of(target)?, common.places()))
    }
}
