// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet that shares a folder: with people of this computer, and with
//! computers on the network. What is chosen in it is a wish until Share is
//! pressed. Then an administrator is asked for what the network needs, and
//! docd changes the rights that people here need, which is one work and is
//! undone as one.
//!
//! The administrator comes first: whoever closes that prompt has changed
//! nothing, and finds the sheet as it was.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui::clipboard::ClipboardData;
use dukui::format;
use dukui::prelude::*;
use file_kit::menus::Does;
use file_work::plan::{May, Whom};

use crate::commands::AtlasCommand;
use crate::properties::{PropertiesLevel, PropertiesWhom};
use crate::window::{Atlas, Sheet};

mod view;

use file_kit::sharing::{self, BadName, Found, Wanted};

/// The page of the settings with all that is shared, where people also set
/// the password that they sign in with from other computers.
pub(crate) const PAGE: &str = "shared-folders";

/// Where the sheet reads what is shared on the network, and what it asks an
/// administrator with.
#[derive(Clone, Debug)]
pub struct Ways {
    /// The number of the person.
    pub me: u32,
    /// The name of this computer.
    pub computer: String,
    /// shares.toml(5).
    pub shares: PathBuf,
    /// share(1).
    pub share: PathBuf,
    /// elevate(1).
    pub elevate: PathBuf,
}

impl Ways {
    /// Those of this computer, which is called `computer`, for the person with
    /// the number `uid`.
    #[must_use]
    pub fn of(uid: u32, computer: &str) -> Ways {
        Ways {
            me: uid,
            computer: computer.to_owned(),
            shares: manifest::shares::PATH.into(),
            share: "/system/commands/share".into(),
            elevate: uninstall::ELEVATE.into(),
        }
    }
}

/// What people on the network can do with a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum NetworkLevel {
    /// Only look into it.
    Look,
    /// Change it too.
    Change,
}

/// What is said in the sheet, or to it.
#[derive(Clone, Debug, PartialEq)]
pub enum OnSharing {
    /// What the folder that was looked at is, or none if it cannot be shared;
    /// and whether the network was asked for.
    Found(Option<Box<Found>>, bool),
    /// What somebody of the list may do.
    Level(PropertiesWhom, PropertiesLevel),
    /// Somebody comes into the list, whose name this is.
    Add(PropertiesWhom, Text),
    /// Whether these are let through the folders above.
    Through(bool),
    /// Whether it is shared on the network.
    On(bool),
    /// Whether one that is shared is opened on this network too.
    Here(bool),
    /// Its name there.
    Name(String),
    /// What can be done with it from there.
    Can(NetworkLevel),
    /// Whether it is for Windows and Mac computers.
    Smb(bool),
    /// Whether it is for Linux and Unix computers.
    Nfs(bool),
    /// Copies this address.
    CopyAddress(String),
    /// Opens the page where the person sets their sharing password.
    Password,
    /// Makes it so.
    Go {
        /// Whether that asks an administrator.
        asks: bool,
        /// Whether it is shared with nobody any more.
        ends: bool,
    },
    /// Leaves all as it was.
    Leave,
    /// share(1), which the sheet with this number asked for, did it or not.
    Ended(u64, Result<(), Text>),
}

fn says(said: OnSharing) -> AtlasCommand {
    AtlasCommand::Sharing(said)
}

impl OnSharing {
    /// The words of its button.
    #[must_use]
    pub fn words(&self) -> Option<Text> {
        Some(match self {
            OnSharing::Add(_, name) => name.clone(),
            OnSharing::Through(_) => t!("atlas-share-through"),
            OnSharing::On(_) => t!("atlas-share-on"),
            OnSharing::Here(_) => t!("atlas-share-here"),
            OnSharing::Smb(_) => t!("atlas-share-smb"),
            OnSharing::Nfs(_) => t!("atlas-share-nfs"),
            OnSharing::CopyAddress(_) => t!("atlas-share-copy"),
            // Its label stands beside it.
            OnSharing::Level(..) | OnSharing::Can(_) => t!("atlas-share-level"),
            OnSharing::Password => t!("atlas-share-password"),
            OnSharing::Go { ends: false, .. } => t!("atlas-share-go"),
            OnSharing::Go { ends: true, .. } => t!("atlas-share-end"),
            OnSharing::Leave => t!("atlas-reply-cancel"),
            _ => return None,
        })
    }

    /// Whether an administrator is asked, which its button shows.
    #[must_use]
    pub fn asks_administrator(&self) -> bool {
        matches!(self, OnSharing::Go { asks: true, .. })
    }
}

/// The sheet while it is open.
#[derive(Clone, Debug)]
pub struct Sharing {
    number: u64,
    found: Found,
    wanted: Wanted,
    /// Whether the person's managers keep them from sharing with others.
    managed: bool,
    /// Whether the folder is on a drive that keeps no rights of its own.
    without_rights: bool,
    /// The name of this computer.
    computer: String,
    /// Whether an administrator is asked now.
    asks: bool,
    /// Why it was not shared on the network.
    trouble: Option<Text>,
}

impl Sharing {
    /// Whether it can be shared with other people here.
    fn is_for_people(&self) -> bool {
        self.found.is_mine() && !self.managed && !self.without_rights
    }

    /// Who can still come into the list.
    fn to_add(&self) -> Vec<Whom> {
        let listed: Vec<Whom> = self.wanted.people.iter().map(|&(whom, _)| whom).collect();
        let mut to_add = self.found.people.to_add(&listed);
        to_add.retain(|whom| *whom != Whom::Person(self.found.me));
        to_add
    }

    /// What `whom` is called.
    fn name_of(&self, whom: Whom) -> Text {
        match whom {
            Whom::Person(uid) => Text::data(&self.found.people.person(uid)),
            Whom::People(gid) => Text::data(&self.found.people.group_name(gid)),
            Whom::Owner | Whom::Group | Whom::Others => crate::words::none(),
        }
    }

    /// What Share does now.
    fn go(&self) -> OnSharing {
        let was = self.found.as_it_is();
        let shares = |wanted: &Wanted| wanted.on || !wanted.people.is_empty();
        OnSharing::Go {
            asks: self.found.command(&self.wanted).is_some(),
            ends: shares(&was) && !shares(&self.wanted),
        }
    }

    /// Whether `said` can be said now, and why not.
    #[must_use]
    pub fn state(&self, said: &OnSharing) -> CommandState {
        let refusal = match said {
            _ if self.asks => Some(t!("atlas-share-asks")),
            OnSharing::Smb(_) if !self.wanted.network.nfs => Some(t!("atlas-share-for-none")),
            OnSharing::Nfs(_) if !self.wanted.network.smb => Some(t!("atlas-share-for-none")),
            OnSharing::Go { .. } => self.cannot_go(),
            _ => None,
        };
        refusal.map_or_else(CommandState::available, CommandState::unavailable)
    }

    /// Why Share does nothing now.
    fn cannot_go(&self) -> Option<Text> {
        if self.wanted.on
            && let Some(trouble) = self.found.trouble(&self.wanted.network.name)
        {
            return Some(bad_name(trouble));
        }
        let is_so =
            self.found.work(&self.wanted).is_none() && self.found.command(&self.wanted).is_none();
        let is_shared = self.wanted.on || !self.wanted.people.is_empty();
        is_so.then(
            || {
                if is_shared { t!("atlas-share-is-so") } else { t!("atlas-share-with-nobody") }
            },
        )
    }

    /// Something was chosen or typed. While an administrator is asked about
    /// it, it stays as it is.
    fn fill(&mut self, said: OnSharing) {
        if self.asks {
            return;
        }
        let Wanted { people, through, on, network, here } = &mut self.wanted;
        // Whatever is changed of it on the network opens it on this one.
        *here |= matches!(
            said,
            OnSharing::Name(_) | OnSharing::Can(_) | OnSharing::Smb(_) | OnSharing::Nfs(_)
        );
        match said {
            OnSharing::Level(whom, level) => {
                let Some(at) = people.iter().position(|(of, _)| PropertiesWhom::from(*of) == whom)
                else {
                    return;
                };
                match level.may() {
                    Some(may @ (May::Read | May::Change)) => people[at].1 = may,
                    _ => drop(people.remove(at)),
                }
            }
            OnSharing::Add(whom, _) => {
                let mut to_add = self.to_add().into_iter();
                let whom = to_add.find(|&of| PropertiesWhom::from(of) == whom);
                self.wanted.people.extend(whom.map(|whom| (whom, May::Read)));
            }
            OnSharing::Through(value) => *through = value,
            OnSharing::On(value) => (*on, self.trouble) = (value, None),
            OnSharing::Here(true) => *here = true,
            OnSharing::Here(false) => (*here, *network) = (false, self.found.as_it_is().network),
            OnSharing::Name(name) => network.name = name,
            OnSharing::Can(level) => network.read_only = level == NetworkLevel::Look,
            OnSharing::Smb(value) => network.smb = value,
            OnSharing::Nfs(value) => network.nfs = value,
            _ => {}
        }
    }
}

/// What is said of a name that a folder cannot have on the network.
fn bad_name(trouble: BadName) -> Text {
    match trouble {
        BadName::Unfit => t!("atlas-share-name-unfit"),
        BadName::Taken => t!("atlas-share-name-taken"),
    }
}

/// Has share(1) do what `words` say, as an administrator, whom `elevate`
/// asks for.
fn share(elevate: &Path, words: &[String]) -> Result<(), Text> {
    let mut command = Command::new(elevate);
    command.arg("share").args(words);
    uninstall::as_administrator(command)
}

impl Atlas {
    /// The folder that a line of the menu Share is about: the one chosen, or
    /// the one in front.
    fn to_share(&self) -> Option<String> {
        match &self.chosen_paths()[..] {
            [] => self.used().path().map(str::to_owned),
            [one] => Some(one.clone()),
            _ => None,
        }
    }

    /// Opens the sheet that shares a folder, once it was looked at; as `does`
    /// says, for people here or for the network.
    pub(crate) fn share(&mut self, does: &Does, cx: &mut Cx<Atlas>) {
        let Some(path) = self.to_share() else { return };
        let common = self.common.get();
        let (ways, household) = (common.ways().clone(), common.household().clone());
        drop(common);
        let on_network = *does == Does::ShareOnNetwork;
        let look = move || {
            let mut found = Found::look(&path, ways.me, &household, &ways.shares)?;
            if !found.shares.shares.is_empty() {
                found.open_here = sharing::open_here(&ways.share);
            }
            Some(found)
        };
        cx.spawn_blocking(look, move |found: Option<Found>| {
            says(OnSharing::Found(found.map(Box::new), on_network))
        })
        .replacing("sharing.look");
    }

    /// Something was said in the sheet that shares a folder, or to it.
    pub(crate) fn sharing(&mut self, said: OnSharing, cx: &mut Cx<Atlas>) {
        match said {
            OnSharing::Found(Some(found), on_network) => self.offer_to_share(*found, on_network),
            OnSharing::Found(None, _) => drop(cx.show_note(t!("atlas-share-no-folder"))),
            OnSharing::CopyAddress(address) => cx.copy(ClipboardData::text(address)),
            OnSharing::Password => self.open_settings_at(PAGE),
            OnSharing::Go { .. } => self.share_it(cx),
            OnSharing::Leave => {
                let Some(Sheet::Share(sheet)) = &self.sheet else { return };
                if !sheet.asks {
                    self.sheet = None;
                }
            }
            OnSharing::Ended(number, done) => {
                let Some(Sheet::Share(sheet)) = &mut self.sheet else { return };
                if number != sheet.number {
                    return;
                }
                sheet.asks = false;
                match done {
                    Ok(()) => self.share_with_people(cx),
                    Err(why) => sheet.trouble = Some(why),
                }
            }
            said => {
                if let Some(Sheet::Share(sheet)) = &mut self.sheet {
                    sheet.fill(said);
                }
            }
        }
    }

    fn offer_to_share(&mut self, found: Found, on_network: bool) {
        static NUMBERS: AtomicU64 = AtomicU64::new(1);
        let common = self.common.get();
        let mut wanted = found.as_it_is();
        wanted.on |= on_network;
        let sheet = Sharing {
            number: NUMBERS.fetch_add(1, Ordering::Relaxed),
            managed: common.household().is_off(file_work::shared::Off::Sharing),
            without_rights: common.names_at(&found.folder.path) == file_work::names::Names::Windows,
            computer: common.ways().computer.clone(),
            found,
            wanted,
            asks: false,
            trouble: None,
        };
        drop(common);
        self.sheet = Some(Sheet::Share(sheet));
    }

    /// Asks for all that the sheet has.
    fn share_it(&mut self, cx: &mut Cx<Atlas>) {
        let elevate = self.common.get().ways().elevate.clone();
        let Some(Sheet::Share(sheet)) = &mut self.sheet else { return };
        if sheet.asks || sheet.cannot_go().is_some() {
            return;
        }
        let Some(command) = sheet.found.command(&sheet.wanted) else {
            return self.share_with_people(cx);
        };
        (sheet.asks, sheet.trouble) = (true, None);
        let number = sheet.number;
        // The prompt is open whatever becomes of the window.
        cx.spawn_blocking(
            move || share(&elevate, &command),
            move |done| says(OnSharing::Ended(number, done)),
        )
        .latest(("share", number));
        cx.announce(t!("atlas-share-asks"));
    }

    /// Closes the sheet and has docd do what is left: the rights of people
    /// here.
    fn share_with_people(&mut self, cx: &mut Cx<Atlas>) {
        let Some(Sheet::Share(sheet)) = self.sheet.take() else { return };
        let Sharing { found, wanted, .. } = sheet;
        let work = found.work(&wanted);
        if work.is_none() {
            let folder = format::file_name(&wanted.network.name).into_owned();
            cx.show_note(if wanted.on {
                t!("atlas-share-done", folder = folder)
            } else {
                t!("atlas-share-ended", folder = folder)
            });
        }
        if let Some((act, items)) = work {
            self.ask(&act, items, cx);
        }
    }
}

#[cfg(test)]
mod tests;
