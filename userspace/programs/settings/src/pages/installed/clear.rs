// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Clear…" beside what an app keeps: the question before it, the box for what
//! the app keeps in the person's keyring, and the deleting.
//!
//! bundled(8) closes the app and deletes its files, and takes that from the
//! person's own press alone. The entries in the keyring are the person's, whom
//! any program of theirs can ask for them, so Settings has authd(8) delete those
//! itself, and after the files: an app that still ran could keep them again.
//! While it goes on the button is dimmed, and what the page shows of the files
//! is what bundled counts afterwards.

use std::path::Path;

use accounts::request::{Request, keyring_of_app};
use dukui::format;
use dukui::icon::decorative;
use dukui::prelude::*;
use launchers::clear::Clear;

use super::asks::Keeps;
use super::{Installed, InstalledCommand, called};
use crate::pages::power::heading;
use crate::start;

/// How large the app's picture is in the question.
const LARGE: f64 = 32.0;

/// What is asked, or done, about the files of an app.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Clearing {
    /// The question shows, and its box for the keyring is ticked or not.
    Asks { keyring: bool },
    /// The files are being deleted.
    Goes,
}

/// What stays that the person wanted deleted, and why.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Stays {
    /// Some of the files, if not all, and what is in the keyring.
    Files(String),
    /// What is in the keyring; the files are gone.
    Keyring(String),
}

impl Stays {
    fn text(&self) -> Text {
        match self {
            Stays::Files(why) => t!("installed-not-cleared", why = Text::data(why)),
            Stays::Keyring(why) => t!("installed-keyring-stays", why = Text::data(why)),
        }
    }
}

/// Deletes what the app `id` keeps in the keyring of the person, by the authd at
/// `authd`.
fn forget_secrets(authd: &Path, id: &str) -> Result<(), String> {
    let its = keyring_of_app(id);
    let names = start::says(authd, &Request::KeyringList)?;
    for name in names.split('\t').filter(|name| name.starts_with(&its)) {
        start::says(authd, &Request::KeyringRemove { name: name.to_owned() })?;
    }
    Ok(())
}

/// The room that `keeps` takes. What is not all counted is more than this.
fn room(keeps: Keeps) -> Text {
    let size = format::file_size(keeps.bytes);
    if keeps.complete { size } else { t!("installed-at-least", size = size) }
}

impl Installed {
    /// The files that the app keeps for itself, the room they take, and the
    /// button that deletes them where they are the person's own.
    pub(super) fn files(&self, keeps: Keeps) -> Element<InstalledCommand> {
        let count = match self.clearing {
            Some(Clearing::Goes) => t!("installed-clearing"),
            _ => t!("installed-files-count", count = keeps.files),
        };
        let words = col![text(t!("installed-own-files")), text(count).caption()];
        let clear = keeps.is_own.then(|| button(InstalledCommand::Clear));
        let end = row![text(room(keeps)), clear].spacing(10.0).align(Align::Center);
        let line = box_line(words.spacing(2.0)).icon(decorative("folder")).at_end(end);
        col![heading(t!("installed-keeps"), false), line_box([line])].spacing(8.0)
    }

    /// The question before what the app keeps is deleted, while it shows.
    pub(super) fn question(&self) -> Option<Dialog<InstalledCommand>> {
        let Some(Clearing::Asks { keyring }) = self.clearing else { return None };
        let (id, keeps) = (self.open()?, self.facts.keeps?);
        let name = called(&self.store.get(), id);
        let says = t!(
            "installed-clear-says",
            app = Text::data(&name),
            count = keeps.files,
            size = room(keeps)
        );
        let asked = task_dialog(t!("installed-clear-asks", app = Text::data(&name)))
            .picture(self.picture(id, LARGE))
            .content(says)
            .verification(keyring, InstalledCommand::KeyringToo)
            .button(InstalledCommand::ClearSo)
            .destructive();
        Some(asked.on_cancel(InstalledCommand::NotClear))
    }

    /// Whether "Clear…" can be pressed.
    pub(super) fn clear_state(&self) -> CommandState {
        match self.facts.keeps {
            _ if self.clearing == Some(Clearing::Goes) => {
                CommandState::unavailable(t!("installed-clearing"))
            }
            Some(Keeps { files: 0, .. }) if !self.secrets_stay => {
                CommandState::unavailable(t!("installed-keeps-nothing"))
            }
            _ => CommandState::available(),
        }
    }

    /// Has what the app keeps deleted, by the press with `serial`.
    pub(super) fn clear(&mut self, serial: Option<u32>, cx: &mut Cx<Installed>) {
        let Some(Clearing::Asks { keyring }) = self.clearing.take() else { return };
        let Some((id, serial)) = self.open().map(str::to_owned).zip(serial) else { return };
        self.clearing = Some(Clearing::Goes);
        let (asked, of) = (self.asked.clone(), id.clone());
        let authd = self.store.get().computer().authd.clone();
        let clears = move || {
            asked.clear(&Clear { id: id.clone(), serial }).map_err(Stays::Files)?;
            if keyring { forget_secrets(&authd, &id).map_err(Stays::Keyring) } else { Ok(()) }
        };
        cx.spawn_blocking(clears, move |done| InstalledCommand::Cleared(of, done));
    }

    /// What the app `id` keeps was deleted, or not all of it.
    pub(super) fn cleared(&mut self, id: &str, done: &Result<(), Stays>, cx: &mut Cx<Installed>) {
        let name = called(&self.store.get(), id);
        let said = match done {
            Ok(()) => t!("installed-cleared", app = Text::data(&name)),
            Err(stays) => stays.text(),
        };
        cx.announce(said.clone());
        if self.open() != Some(id) {
            return;
        }
        self.clearing = None;
        self.secrets_stay = matches!(done, Err(Stays::Keyring(_)));
        self.why = done.is_err().then_some(said);
        self.ask_facts(cx);
    }
}
