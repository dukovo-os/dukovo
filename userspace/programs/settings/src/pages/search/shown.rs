// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How far the index is and the two lists of folders, as they show for what
//! is known.

use dukui::format::number;
use dukui::prelude::*;
use file_kit::index::{Does, Status, waits_for};
use file_kit::names::{self, Units};
use file_kit::places::{Place, Places};
use file_work::split;

use super::super::folders::{Folder, listed, section};
use super::{ADD, BUILT, FILES, INSIDE, Index, IndexCommand, SKIP, list};
use crate::rows::labeled;
use crate::store::Store;

/// The bar that shows how many files are read.
const BAR: Size = Size { width: 300.0, height: 11.0 };

/// All that the page draws itself.
pub(super) fn page(index: &Index) -> Element<IndexCommand> {
    let store = index.store.get();
    let places = index.places();
    let is_on = store.is_on(FILES);
    let far = how_far(index.status.as_ref(), &store).read_as_one().id("search.how-far");
    let far = labeled(Some(&t!("index-ready")), far);
    let takes = index.status.as_ref().filter(|status| is_on && status.bytes > 0).map(|status| {
        let size = names::size(status.bytes, units(&store));
        text(t!("index-takes", size = size, drive = places.drive_words(places.home()))).caption()
    });
    let looks =
        col![section(t!("index-in")), in_it(&store, &places), row![button(IndexCommand::Add)],];
    let leaves = col![
        section(t!("index-out")),
        out_of_it(&store, &places),
        wrap![button(IndexCommand::LeaveOut), button(IndexCommand::Again), takes]
            .spacing(Space::Related)
            .align(Align::Center),
    ];
    col![far, looks.spacing(12.0), leaves.spacing(12.0)].spacing(Space::Unrelated)
}

fn units(store: &Store) -> Units {
    if store.files().in_1024s { Units::Binary } else { Units::Thousand }
}

/// How many files are known by name and from the inside, and what is done
/// about the rest.
fn how_far(status: Option<&Status>, store: &Store) -> Element<IndexCommand> {
    if !store.is_on(FILES) {
        return text(t!("index-off")).into_element();
    }
    let Some(status) = status else {
        return text(t!("index-unknown")).into_element();
    };
    let count = number(status.names);
    let names = match status.does {
        Does::Nothing => return text(t!("index-nothing")).into_element(),
        Does::Names => t!("index-names-some", count = count),
        _ => t!("index-names-all", count = count),
    };
    let all = status.read + status.unread;
    let is_read = store.is_on(INSIDE) && status.does != Does::Names;
    let inside = is_read.then(|| {
        text(if status.unread == 0 {
            t!("index-inside-all", count = number(all))
        } else {
            t!("index-inside-some", read = number(status.read), all = number(all))
        })
    });
    #[expect(clippy::cast_precision_loss, reason = "a bar is no wider than a screen")]
    let part = (is_read && status.unread > 0).then(|| status.read as f64 / all as f64);
    let bar = part.map(|part| {
        let bar = meter(part, 0.0..=1.0).into_element().accessible_name(t!("index-inside"));
        bar.width(Length::Fixed(BAR.width)).height(Length::Fixed(BAR.height))
    });
    let [goes_on, broken, unwatched] = notes(status).map(|note| note.map(|it| text(it).caption()));
    col![text(names), inside, bar, goes_on, broken, unwatched].spacing(Space::Tight)
}

/// What there is to know about the rest, and that nobody else hears of it.
fn notes(status: &Status) -> [Option<Text>; 3] {
    let goes_on = match status.does {
        Does::Waits(why) => Some(waits_for(why)),
        Does::Names | Does::Inside => Some(t!("index-goes-on")),
        Does::Nothing | Does::Keeps => None,
    };
    let stays_here = t!("index-stays-here");
    let first = match goes_on {
        Some(goes_on) => t!("index-notes", first = goes_on, then = stays_here),
        None => stays_here,
    };
    let broken = status.broken.map(|_| t!("index-broken"));
    let unwatched = (status.unwatched > 0).then(|| t!("index-unwatched", count = status.unwatched));
    [Some(first), broken, unwatched]
}

/// What the folder `path` is called where it is not known where it is: with
/// the folder it is in, unless that is the home.
fn name(places: &Places, path: &str) -> Text {
    match split(path) {
        Some((folder, _)) if folder != places.home() && folder != "/" => {
            t!("index-folder-in", name = places.words(path), folder = places.words(folder))
        }
        _ => places.words(path),
    }
}

/// The icon of the folder `path`: people for one that several of them share.
fn icon(places: &Places, path: &str) -> &'static str {
    let is_shared = |folder| places.place(folder) == Some(Place::Shared);
    match split(path) {
        Some((folder, _)) if is_shared(folder) => Place::Users.icon(),
        _ => places.icon(path),
    }
}

/// The folders that programs fill.
fn built(said: Text, there: bool, why: Option<Text>) -> Folder<IndexCommand> {
    let words = if there { t!("startup-remove") } else { t!("index-put-in") };
    Folder {
        key: "built".into(),
        icon: Place::Development.icon(),
        name: t!("index-built", folder = Place::Development.words()),
        said: vec![said],
        acts: vec![(words, IndexCommand::Built(!there))],
        why,
    }
}

/// Why the list of `key` cannot be changed.
fn fixed(store: &Store, key: super::Key) -> Option<Text> {
    store.is_fixed(key).then(|| t!("fixed"))
}

/// The folders that are in search.
fn in_it(store: &Store, places: &Places) -> Element<IndexCommand> {
    let what = if store.is_on(INSIDE) { t!("index-names-inside") } else { t!("index-names-only") };
    let why = fixed(store, ADD);
    let home = places.home();
    let home = Folder {
        key: home.into(),
        icon: places.icon(home),
        name: places.words(home),
        said: vec![t!("index-all-but")],
        acts: Vec::new(),
        why: None,
    };
    let built = store.is_on(BUILT).then(|| built(what.clone(), true, why.clone()));
    let added = list(store, ADD).into_iter().map(|path| Folder {
        key: path.clone(),
        icon: icon(places, &path),
        name: name(places, &path),
        said: vec![what.clone()],
        acts: vec![(t!("startup-remove"), IndexCommand::TakeOut(path))],
        why: why.clone(),
    });
    listed([home].into_iter().chain(built).chain(added).collect(), 1)
}

/// The folders that are not.
fn out_of_it(store: &Store, places: &Places) -> Element<IndexCommand> {
    let why = fixed(store, SKIP);
    let built = (!store.is_on(BUILT)).then(|| built(t!("index-made-again"), false, why.clone()));
    let away = Folder {
        key: "away".into(),
        icon: Place::Volumes.icon(),
        name: t!("index-away"),
        said: vec![t!("index-when-asked")],
        acts: Vec::new(),
        why: None,
    };
    let left_out = list(store, SKIP).into_iter().map(|path| Folder {
        key: path.clone(),
        icon: icon(places, &path),
        name: name(places, &path),
        said: vec![t!("index-you-left")],
        acts: vec![(t!("startup-remove"), IndexCommand::PutIn(path))],
        why: why.clone(),
    });
    listed(built.into_iter().chain([away]).chain(left_out).collect(), 1)
}
