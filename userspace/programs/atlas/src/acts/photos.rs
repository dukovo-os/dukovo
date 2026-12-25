// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window does for a page that brings in photos: it reads what came
//! in before, follows the phone, makes the folders, and asks docd for the
//! work.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use dukui::prelude::*;
use dukui::subscription::Subscription;
use file_kit::paste::path_of;
use file_kit::photos::{self, Before, Folders};
use file_kit::places::{Where, phone_of};
use file_kit::work::{Asked, words};
use file_work::said::Why;

use crate::bring_in::{self, BringIn, Habits, PhotosCommand};
use crate::commands::{About, AtlasCommand};
use crate::history::Along;
use crate::kept::KeptCommand;
use crate::pane::{Left, Pane, PaneId};
use crate::window::Atlas;

impl Atlas {
    /// The folder of the phone that `about` is about: the one that was
    /// pressed or is chosen, or the one that the folder shown is on.
    pub(super) fn phone_of(&self, about: &About) -> Option<String> {
        match about {
            About::Place(Where::Folder(path) | Where::Photos(path)) => {
                phone_of(path).map(str::to_owned)
            }
            About::Chosen => Some(self.common.get().phone_at(self.used())?.path.clone()),
            _ => None,
        }
    }

    /// Goes to the page that brings in the photos of a phone.
    pub(super) fn photos_of_phone(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        if let Some(phone) = self.phone_of(about) {
            self.use_goes(Where::Photos(phone), Left::default(), cx);
        }
    }

    /// Has a phone let go of, so that it can be unplugged.
    pub(super) fn disconnect(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        let Some(phone) = self.phone_of(about) else { return };
        let (phones, path) = (self.common.get().phones().clone(), phone.clone());
        let ask = async move { phones.disconnect(&path).await };
        cx.spawn(ask, move |done| AtlasCommand::Disconnected(phone, done));
    }

    /// The phone whose folder is `phone` was let go of, or was not.
    pub(crate) fn disconnected(
        &mut self,
        phone: String,
        done: Result<(), Why>,
        cx: &mut Cx<Atlas>,
    ) {
        let name = self.common.get().places().words(&phone);
        match done {
            Ok(()) => self.leave(&[phone], &Where::Computer, cx),
            // It was unplugged meanwhile.
            Err(Why::Missing) => {}
            Err(Why::InUse) => self.trouble = Some(t!("atlas-phone-in-use", name = name)),
            Err(why) => {
                let why = words::why(&why);
                self.trouble = Some(t!("atlas-phone-not-let-go", name = name, why = why));
            }
        }
    }

    /// The panes of all tabs: a page that brings in photos goes on in a tab
    /// behind the others.
    fn all_panes(&self) -> impl Iterator<Item = &Pane> {
        self.tabs.iter().flat_map(|tab| tab.holds.iter())
    }

    /// The page of the pane `id` that brings in photos, if it is at one.
    pub(crate) fn photos(&self, id: PaneId) -> Option<&BringIn> {
        self.all_panes().find(|pane| pane.id() == id)?.photos.as_ref()
    }

    /// All such pages, by their panes.
    fn all_photos(&mut self) -> impl Iterator<Item = (PaneId, &mut BringIn)> {
        let panes = self.tabs.iter_mut().flat_map(|tab| tab.holds.iter_mut());
        panes.filter_map(|pane| Some((pane.id(), pane.photos.as_mut()?)))
    }

    /// The looks for photos that go on.
    pub(crate) fn photo_looks(&self) -> impl Iterator<Item = Subscription<AtlasCommand>> {
        let common = self.common.get();
        let phones = common.phones().clone();
        self.all_panes().filter_map(move |pane| pane.photos.as_ref()?.looks(pane.id(), &phones))
    }

    /// Each pane on the screen that is to bring in photos has the page for
    /// it, and no other has.
    pub(crate) fn lay_photos(&mut self, cx: &mut Cx<Atlas>) {
        let common = self.common.clone();
        let common = common.get();
        let panes = self.halves_mut().iter_mut();
        let new: Vec<_> =
            panes.filter_map(|pane| pane.lay_photos(&common).then(|| pane.id())).collect();
        for id in new {
            self.read_ledger(id, cx);
        }
    }

    /// The phones changed, or something else that all windows share.
    pub(crate) fn follow_phones(&mut self) {
        let common = self.common.clone();
        self.all_photos().for_each(|(_, page)| page.follow(&common.get()));
    }

    /// Reads what came in before for the page of the pane `id`, or what came
    /// since.
    pub(crate) fn read_ledger(&self, id: PaneId, cx: &mut Cx<Atlas>) {
        let home = self.common.get().places().home().to_owned();
        let read = move || Arc::new(Before::read(home.as_ref()));
        let said = move |before| AtlasCommand::Photos(id, PhotosCommand::Before(before));
        cx.spawn_blocking(read, said).replacing(("atlas.ledger", id));
    }

    /// Something was done on the page of the pane `id`, or was told it.
    pub(crate) fn on_photos(&mut self, id: PaneId, said: PhotosCommand, cx: &mut Cx<Atlas>) {
        if said.is_persons() {
            self.halves_mut().turn_to(id);
        }
        match said {
            PhotosCommand::Cancel => return self.leave_photos(id, cx),
            PhotosCommand::Open(folder) => {
                return self.go(id, Where::Folder(folder), Left::default(), cx);
            }
            PhotosCommand::Sized(size) => return self.keep_photos(|kept| kept.size = size, cx),
            PhotosCommand::Zoomed(steps) => {
                return self.keep_photos(|kept| kept.size = kept.size.zoomed(steps), cx);
            }
            PhotosCommand::InFolders(folders, is_on) => {
                let folders = if is_on { folders } else { Folders::None };
                return self.keep_photos(|kept| kept.folders = folders, cx);
            }
            PhotosCommand::To(Some(folder)) | PhotosCommand::Folder(Some(folder)) => {
                return self.keep_photos(|kept| kept.folder = Some(folder), cx);
            }
            PhotosCommand::To(None) => return ask_for_folder(id, cx),
            PhotosCommand::Folder(None) => return,
            PhotosCommand::BringIn(_) => return self.make_folders(id, cx),
            PhotosCommand::Ready(Ok(brings)) => return self.bring_in(id, &brings, cx),
            _ => {}
        }
        let Some((_, page)) = self.all_photos().find(|(other, _)| *other == id) else { return };
        match said {
            PhotosCommand::ChooseAll(all) => page.photos_mut().choose_all(all),
            PhotosCommand::Select(change) => page.photos_mut().select(change),
            PhotosCommand::ShowAll(all) => page.photos_mut().show_all(all),
            PhotosCommand::Seen(seen) => page.sees(seen),
            PhotosCommand::DeleteAfter(delete) => page.delete_after(delete),
            PhotosCommand::LookAgain => page.look_again(),
            PhotosCommand::Ready(Err(why)) => page.failed(&why),
            PhotosCommand::Before(before) => page.came(before),
            PhotosCommand::Look(look) => page.looked(look),
            _ => {}
        }
    }

    /// Changes what is remembered of how photos are brought in.
    fn keep_photos(&self, change: impl FnOnce(&mut Habits), cx: &mut Cx<Atlas>) {
        let mut habits = self.kept.get().photos.clone();
        change(&mut habits);
        cx.send(&self.kept, KeptCommand::Photos(habits));
    }

    /// Goes back to where the person came from, or to the phone's files if
    /// they came from outside.
    fn leave_photos(&mut self, id: PaneId, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane(id) else { return };
        if pane.history().list(Along::Back).next().is_some() {
            self.on_pane(id, |pane, with| pane.walk(Along::Back, 1, with, cx));
        } else if let Where::Photos(phone) = pane.place() {
            self.go(id, Where::Folder(phone.clone()), Left::default(), cx);
        }
    }

    /// Makes the folders for what is chosen. docd is asked for the work after
    /// that.
    fn make_folders(&mut self, id: PaneId, cx: &mut Cx<Atlas>) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let now = now.as_secs().cast_signed();
        let (common, kept) = (self.common.clone(), self.kept.clone());
        let page = self.all_photos().find(|(other, _)| *other == id);
        let brings = page.and_then(|(_, page)| page.begin(&kept.get().photos, &common.get(), now));
        let Some(brings) = brings else { return };
        let make = move || match bring_in::make(&brings) {
            Ok(()) => Ok(Arc::new(brings)),
            Err(error) => Err(error.to_string()),
        };
        cx.spawn_blocking(make, move |made| AtlasCommand::Photos(id, PhotosCommand::Ready(made)));
    }

    fn bring_in(&mut self, id: PaneId, brings: &photos::BringIn, cx: &mut Cx<Atlas>) {
        let place = self.all_panes().find(|pane| pane.id() == id).map(Pane::place);
        // The person asked for it, wherever the pane is by now.
        let place = place.cloned().unwrap_or(Where::Computer);
        let work = &brings.work;
        let mut asked = Asked::new(&work.act, &work.items.items, place);
        // The first one's folder may be that of its month.
        asked.doing.to = Some(brings.folder.clone());
        let told = self.common.get().docd().work(work.clone());
        self.follow_work(asked, told, cx);
    }

    /// The work that was asked for in `place` ended: a page that brings in
    /// photos there looks at what came.
    pub(super) fn photos_came(&mut self, place: &Where, cx: &mut Cx<Atlas>) {
        let Where::Photos(phone) = place else { return };
        let mut there = Vec::new();
        for (id, page) in self.all_photos().filter(|(_, page)| page.path() == phone) {
            page.ended();
            there.push(id);
        }
        for id in there {
            self.read_ledger(id, cx);
        }
    }
}

fn ask_for_folder(id: PaneId, cx: &mut Cx<Atlas>) {
    let request = FolderRequest::new().title(t!("atlas-photos-choose-folder"));
    cx.choose_folder(request, move |folder| {
        let folder = folder.as_ref().and_then(path_of);
        AtlasCommand::Photos(id, PhotosCommand::Folder(folder))
    });
}
