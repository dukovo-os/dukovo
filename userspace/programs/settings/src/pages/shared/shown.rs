// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two lists, as they show for what is known.

use dukui::format::list;
use dukui::prelude::*;
use file_kit::places::Places;
use file_kit::sharing::FromHere;
use file_work::network::{Kept, Kind};
use file_work::plan::{May, Whom};
use file_work::split;

use super::super::folders::{Folder, listed, section};
use super::{SharedCommand, Shares};

/// The room between what belongs to one list.
const WITHIN: f64 = 12.0;

/// How many things the rows can do at the most.
const ACTS: u32 = 2;

/// All that the page draws itself.
pub(super) fn page(shares: &Shares) -> Element<SharedCommand> {
    let trouble = shares.trouble.clone().map(|why| {
        info_bar(InfoKind::Error, why).command(SharedCommand::Dismiss).into_element().key("trouble")
    });
    let me = shares.household.people.login(sysapi::process::uid());
    let asking = shares.asking.as_ref().map(|asking| asking.dialog(&me));
    let here = col![
        section(t!("shared-here")),
        here(shares),
        wrap![button(SharedCommand::Share), button(SharedCommand::Password)]
            .spacing(Space::Related),
        text(t!("shared-password-line", name = me)).caption(),
    ];
    let away = col![
        section(t!("shared-places")),
        away(shares),
        row![button(SharedCommand::Connect)],
        text(t!("shared-forget-line")).caption(),
    ];
    col![trouble, here.spacing(WITHIN), away.spacing(WITHIN)]
        .spacing(Space::Unrelated)
        .dialog(asking)
}

/// What stands where a list has nothing.
fn nothing(why: Text) -> Element<SharedCommand> {
    text(why).caption().into_element()
}

/// The folders of this computer that others can come to.
fn here(shares: &Shares) -> Element<SharedCommand> {
    let Some(all) = shares.here.as_deref() else { return nothing(t!("shared-reading")) };
    if all.is_empty() {
        return nothing(t!("shared-nothing"));
    }
    let places = shares.known_places();
    let folders = all.iter().map(|one| Folder {
        key: one.path.clone(),
        icon: places.icon(&one.path),
        name: called(&places, all, &one.path),
        said: who(shares, one),
        acts: vec![
            (t!("shared-change"), SharedCommand::Change(one.path.clone())),
            (t!("shared-end"), SharedCommand::End(one.path.clone())),
        ],
        why: shares.goes(&one.path),
    });
    listed(folders.collect(), ACTS)
}

/// What the folder `path` of `all` is called: with the folder it is in, if
/// another one has the same name.
fn called(places: &Places, all: &[FromHere], path: &str) -> Text {
    let is_same = |other: &FromHere| {
        let last = |path: &str| split(path).map(|(_, name)| name.to_owned());
        other.path != path && last(&other.path) == last(path)
    };
    match split(path) {
        Some((folder, _)) if all.iter().any(is_same) => {
            t!("index-folder-in", name = places.words(path), folder = places.words(folder))
        }
        _ => places.words(path),
    }
}

/// Who can do what with `folder`, a line for each of the two.
fn who(shares: &Shares, folder: &FromHere) -> Vec<Text> {
    let level = |change: bool, who: Text| {
        if change { t!("shared-can-change", who = who) } else { t!("shared-look", who = who) }
    };
    let network = folder.share.as_ref();
    let network = network.map(|share| level(!share.read_only, t!("shared-network")));
    let people = &shares.household.people;
    let named = [false, true].into_iter().filter_map(|change| {
        let names = folder.people.iter().filter(|(_, may)| (*may == May::Change) == change);
        let names: Vec<String> = names
            .filter_map(|(whom, _)| match *whom {
                Whom::Person(uid) => Some(people.person(uid)),
                Whom::People(gid) => Some(people.group_name(gid)),
                Whom::Owner | Whom::Group | Whom::Others => None,
            })
            .collect();
        (!names.is_empty()).then(|| level(change, list(names)))
    });
    network.into_iter().chain(named).collect()
}

/// The places on other computers.
fn away(shares: &Shares) -> Element<SharedCommand> {
    let Some(kept) = &shares.places else { return nothing(t!("shared-reading")) };
    let places = shares.known_places();
    let rows = kept.places.iter().filter_map(|kept| {
        let path = kept.address.path()?;
        let name = kept.name.as_deref();
        Some(Folder {
            icon: places.icon(&path),
            name: name
                .map_or_else(|| places.words(&path), |name| Text::data(&format::file_name(name))),
            said: vec![as_whom(kept)],
            acts: vec![(t!("shared-forget"), SharedCommand::Forget(path.clone()))],
            why: shares.goes(&path),
            key: path,
        })
    });
    let rows: Vec<_> = rows.collect();
    if rows.is_empty() { nothing(t!("shared-no-places")) } else { listed(rows, ACTS) }
}

/// How the person signs in to the place `kept`.
fn as_whom(kept: &Kept) -> Text {
    let user = kept.address.user.as_deref().map(|name| format::file_name(name).into_owned());
    match (kept.has_password, user) {
        _ if kept.is_guest => t!("shared-place-guest"),
        (Some(true), Some(name)) => t!("shared-place-kept", name = name),
        (Some(false), Some(name)) => t!("shared-place-asks", name = name),
        _ if kept.address.kind == Kind::Nfs => t!("shared-place-nobody"),
        (_, Some(name)) if kept.address.kind == Kind::Sftp => t!("shared-place-key", name = name),
        _ if kept.address.kind == Kind::Sftp => t!("shared-place-own-key"),
        _ => t!("shared-place-asks-who"),
    }
}
