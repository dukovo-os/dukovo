// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What becomes of the work that was asked for: the rows follow it, what it
//! made is chosen, and the bar at the bottom offers to undo it. And undo,
//! redo, and files that are dropped.

use std::time::Duration;

use dukui::drag::{DataKind, DropData, DropOffer, DropOperation};
use dukui::{Cx, Place, Text, t};
use file_kit::drag::{self, Held, Target};
use file_kit::names::Name;
use file_kit::order::Group;
use file_kit::places::Where;
use file_kit::work::{Step, Told, words};
use file_work::ask::{Doing, End, Saying};
use file_work::plan::{Act, Item as Planned};
use file_work::{join, split};

use super::files::Paste;
use crate::commands::AtlasCommand;
use crate::listed::{self, ListId};
use crate::pane::Naming;
use crate::paths;
use crate::questions::Question;
use crate::window::Atlas;
use crate::work_window::{WorkWindow, clashes};
use crate::working::{Asked, Then};

/// How long what was done is offered to be taken back, which Ctrl+Z does
/// for longer.
const UNDO: Duration = Duration::from_secs(8);

impl Atlas {
    /// Follows what docd tells of the work `asked`.
    pub(super) fn follow_work(&mut self, asked: Asked, told: Told<Step>, cx: &mut Cx<Atlas>) {
        let number = self.working.add(asked);
        self.mark_deleting();
        cx.stream(told, move |step| AtlasCommand::Work(number, step));
    }

    /// Dims the rows on the screen that are being deleted for good.
    pub(super) fn mark_deleting(&mut self) {
        self.working.mark(&mut self.tabs.shown_mut().holds);
    }

    /// docd told something of the work with the number `number`.
    pub(crate) fn worked(&mut self, number: u64, step: Step, cx: &mut Cx<Atlas>) {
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
                let docd = self.common.get().docd().clone();
                cx.open_window(clashes::window(self.common.clone(), docd, job, count));
                return;
            }
            Step::Ended(_) | Step::Refused(_) | Step::Lost => {}
        }
        let Some(asked) = self.working.ended(number) else { return };
        asked.unmark(&mut self.tabs.shown_mut().holds);
        match step {
            Step::Ended(end) => self.ended(asked, &end, cx),
            // Somebody who closed the prompt needs no word of it.
            Step::Refused(failure) if failure.is_canceled() => {}
            Step::Refused(failure) => {
                let why = words::refused(&failure, self.common.get().places());
                self.trouble = Some(why);
            }
            Step::Lost => self.trouble = Some(t!("atlas-work-lost")),
            Step::Job(_) | Step::GoesOn | Step::Names { .. } => {}
        }
    }

    fn ended(&mut self, asked: Asked, end: &End, cx: &mut Cx<Atlas>) {
        self.take_out(&asked, end, cx);
        // Files may be on their way into a folder that was made for them.
        let naming = match asked.then {
            Then::Rest => Naming::No,
            Then::Name => Naming::OrUndo(end.act),
            Then::Fill(_) => Naming::OrLeave,
        };
        let made: Vec<_> = end.made.iter().filter_map(|path| split(path)).collect();
        for pane in self.halves_mut().iter_mut() {
            let here = made.iter().filter(|(above, _)| Some(*above) == pane.path());
            let names: Vec<Name> = here.map(|(_, name)| Name::from(*name)).collect();
            if !names.is_empty() {
                pane.expect(names, naming, cx);
            }
        }
        if asked.needs_administrator(end) {
            let end = end.clone();
            cx.spawn_blocking(move || Question::administrator(asked, &end), AtlasCommand::Ask);
            return;
        }
        match asked.then {
            Then::Rest => self.offer_undo(&asked.doing, end, cx),
            Then::Name => {}
            Then::Fill(paths) => {
                if let Some(folder) = end.made.first() {
                    let into = |path: String| {
                        let to = join(folder, split(&path)?.1);
                        Some(Planned::going(path, to))
                    };
                    let items = paths.into_iter().filter_map(into).collect();
                    self.ask(&Act::Move, items, cx);
                }
            }
        }
    }

    /// Takes the rows out that went to the Trash or back out of it, all but
    /// those docd left where they were.
    fn take_out(&mut self, asked: &Asked, end: &End, cx: &mut Cx<Atlas>) {
        // The list of what was left out is not whole when it is long: then
        // the reader of the folder finds the rows that went.
        if asked.rows.is_empty() || end.ended.left > end.left.len() as u64 {
            return;
        }
        let folder = listed::path(&asked.place).unwrap_or("/");
        let stays = |key: &Name| end.left.iter().any(|left| left.path == join(folder, key));
        let gone: Vec<Name> = asked.rows.iter().filter(|key| !stays(key)).cloned().collect();
        for list in self.halves_mut().lists_of(&asked.place) {
            list.take_out(&gone, cx);
        }
    }

    /// Says at the bottom what was done, with Undo where it can be undone.
    fn offer_undo(&self, doing: &Doing, end: &End, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let said = match (&doing.act, &doing.to) {
            (Act::Rename, Some(to)) if doing.count == 1 => {
                // A new name is seen in its row. Only one that makes the
                // file another kind is worth a word.
                let Some(changed) = changed_ending(&doing.first, to) else { return };
                changed
            }
            _ => words::ended(doing, end, common.places()),
        };
        let note = cx.show_note(said);
        if let Some(act) = end.act {
            note.stays(UNDO).command(AtlasCommand::TakeBack(act));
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
            (Where::Trash, Place::On(_)) | (Where::Computer | Where::Administrator(_), _) => None,
            (Where::Trash, _) => Some(Where::Trash),
        }
    }

    /// Files were dropped on `target`.
    pub(crate) fn drop_on(&mut self, target: &Where, data: &DropData, cx: &mut Cx<Atlas>) {
        let files = data.files().unwrap_or_default();
        let paths: Vec<String> = files.iter().filter_map(paths::of).collect();
        match (target, data.operation()) {
            (Where::Trash, _) => {
                self.ask(&Act::Trash, paths.into_iter().map(Planned::new).collect(), cx);
            }
            (Where::Folder(into), operation) => {
                let act = match operation {
                    DropOperation::Copy => Act::Copy,
                    DropOperation::Move => Act::Move,
                    DropOperation::Link => Act::Link,
                };
                self.bring(&Paste { into: into.clone(), act, paths }, cx);
            }
            (Where::Administrator(_) | Where::Computer, _) => {}
        }
    }

    /// What a drop of what is being dragged would do on `target`, for the
    /// pointer.
    pub(crate) fn takes(&self, target: &Where, offer: &DropOffer) -> Option<DropOperation> {
        self.drop_does(target, offer)?.ok().map(drag::Does::operation)
    }

    /// What is said at the pointer of a drop on `target`: "Move to
    /// Receipts", or why it cannot be dropped there.
    pub(crate) fn drop_words(&self, target: &Where, offer: &DropOffer) -> Option<Text> {
        match self.drop_does(target, offer)? {
            Ok(does) => Some(drag::words(does, target_of(target)?, self.common.get().places())),
            Err(why) => why,
        }
    }

    fn drop_does(
        &self,
        target: &Where,
        offer: &DropOffer,
    ) -> Option<Result<drag::Does, Option<Text>>> {
        let common = self.common.get();
        let is_ours = offer.kinds().contains(&DataKind::own::<Vec<String>>());
        if !is_ours {
            // Of what another program drags only the kind is told until it
            // is dropped. It is copied, unless the person asks for a move.
            let does = match target_of(target)? {
                Target::Trash => drag::Does::Move,
                Target::Folder(_) if offer.modifiers().shift => drag::Does::Move,
                Target::Folder(_) => drag::Does::Copy,
            };
            return Some(Ok(does));
        }
        let held = Held {
            ctrl: offer.modifiers().control,
            shift: offer.modifiers().shift,
            other_button: false,
        };
        Some(drag::on_drop(&*common.dragged()?, target_of(target)?, held, common.places()))
    }
}

/// The place `at` as something that takes a drop.
fn target_of(at: &Where) -> Option<Target<'_>> {
    match at {
        Where::Folder(path) => Some(Target::Folder(path)),
        Where::Trash => Some(Target::Trash),
        Where::Administrator(_) | Where::Computer => None,
    }
}

/// What to say when a file called `from` is at `to` now, with another
/// ending.
fn changed_ending(from: &str, to: &str) -> Option<Text> {
    let ending = |path: &str| {
        let name = split(path).map_or(path, |(_, name)| name);
        let at = name.rfind('.').filter(|&at| at > 0)?;
        Some(name[at..].to_owned())
    };
    match (ending(from), ending(to)) {
        (Some(from), Some(to)) if from != to => {
            Some(t!("atlas-ending-changed", from = from, to = to))
        }
        (Some(from), None) => Some(t!("atlas-ending-gone", ending = from)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::changed_ending;
    use crate::scratch::said;

    #[test]
    fn another_ending_is_worth_a_word() {
        let says = |from, to| changed_ending(from, to).as_ref().map(said);
        assert_eq!(says("a.txt", "/x/b.txt"), None);
        assert_eq!(
            says("a.txt", "/x/a.jpg").as_deref(),
            Some("The ending changed from .txt to .jpg")
        );
        assert_eq!(says("a.txt", "/x.y/a").as_deref(), Some("The ending .txt is gone"));
        assert_eq!(says("a", "/x/a.txt"), None);
        assert_eq!(says(".a", "/x/.b"), None);
    }
}
