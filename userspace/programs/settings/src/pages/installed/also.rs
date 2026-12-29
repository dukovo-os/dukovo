// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Also" on the page of an app: what else its signed manifest adds to the
//! system (ADR 1291), as far as the person has a say in it. Nothing of it
//! holds until they give it, and what they said is kept with the settings of
//! the desktop, by the app's ID and its maker ([`Adds::said_id`]): it is there
//! still for the next version, and for the app that is installed again, and not
//! for another maker's app that has the ID then.

use dukui::prelude::*;
use launchers::Launcher;
use launchers::adds::Adds;
use notifications::{Group as Sender, Show};

use super::{Installed, InstalledCommand, app_id, languages, launcher_of};
use crate::pages::notifications::{Notices, kinds, show_word};
use crate::pages::power::heading;
use crate::pages::{shortcuts, startup};
use crate::rows::{COMBO, TARGET, labeled};
use crate::store::Store;

/// Keys that an app asks to have everywhere, for a command of its.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::pages) struct KeyOf {
    /// The command's ID.
    pub(in crate::pages) command: String,
    /// The keys that the manifest asks for, and those that show: what the
    /// person gave it, if they did.
    pub(in crate::pages) asks: String,
    pub(in crate::pages) shows: String,
    /// What the command does, in the app's words.
    pub(in crate::pages) does: String,
}

/// The keys that the app of `adds` asks to have everywhere, each with whether
/// the person gave it keys for that.
pub(in crate::pages) fn keys_asked(store: &Store, adds: &Adds) -> Vec<(KeyOf, bool)> {
    let (languages, id) = (languages(), &adds.said_id());
    let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
    let key = |its: &manifest::bundle::adds::Shortcut| {
        let has = shortcuts::keys_of(store, id, &its.command.0);
        let entry = format!("shortcuts.{}", its.command.0);
        let is_given = has.is_some();
        let key = KeyOf {
            command: its.command.0.clone(),
            asks: its.keys.0.clone(),
            // The person may have given it others than it asks for.
            shows: has.unwrap_or_else(|| its.keys.0.clone()),
            does: adds.called(&entry, &its.name.0, &languages).to_owned(),
        };
        (key, is_given)
    };
    adds.entries.shortcuts.iter().map(key).collect()
}

/// The launcher that the app of `adds` starts with by itself, by the name that
/// the settings have for it ([`Launcher::said_id`]), if the app can start so.
pub(crate) fn starter(store: &Store, adds: &Adds) -> Option<String> {
    let its = adds.entries.start.as_ref()?.launcher.as_ref();
    let its = its.or_else(|| adds.entries.launchers.first().map(|first| &first.id));
    // One that names none has the launcher that bundled made for it.
    let made = || launcher_of(store, &adds.id).map(Launcher::said_id);
    its.map(|its| format!("{}/{}", adds.said_id(), its.0)).or_else(made)
}

/// The launcher whose start at sign-in is the person's to say on the page of
/// the app of `adds`: the one that it asks for, or else one of its that they
/// have start already.
fn starts(store: &Store, adds: &Adds) -> Option<String> {
    let listed = || {
        let its = store.bundles().iter().filter(|launcher| app_id(launcher) == adds.id);
        its.map(Launcher::said_id).find(|id| startup::is_listed(store, id))
    };
    starter(store, adds).or_else(listed)
}

impl Installed {
    /// What the app of `adds` adds, a row each. Any app may send
    /// notifications.
    pub(super) fn also(&self, adds: &Adds) -> Element<InstalledCommand> {
        let store = self.store.get();
        let start = starts(&store, adds).map(|id| {
            let on = startup::starts(&store, &id);
            let tick = toggle(on, move |on| InstalledCommand::Starts(id.clone(), on))
                .wrapped()
                .description(t!("installed-starts"))
                .min_height(TARGET);
            labeled(Some(&t!("installed-starts")), tick.into_element()).key("start")
        });
        let keys = keys_asked(&store, adds).into_iter().enumerate().map(|(at, (key, given))| {
            let name = key.command.clone();
            let tick = toggle(given, move |on| InstalledCommand::Key(key.clone(), on))
                .wrapped()
                .description(t!("installed-keys"))
                .min_height(TARGET);
            let label = (at == 0).then(|| t!("installed-keys"));
            labeled(label.as_ref(), tick.into_element()).key(name)
        });
        let rows = self.notices(adds).into_iter().chain(start).chain(keys);
        let rows = dukui::col(rows).spacing(8.0);
        col![heading(t!("installed-also"), false), rows].spacing(8.0)
    }

    /// How the app's notifications show, and a tick for each kind that its
    /// manifest names. What notifyd says is not known at once.
    fn notices(&self, adds: &Adds) -> Vec<Element<InstalledCommand>> {
        let settings = self.notices.as_ref().and_then(|heard| heard.as_ref().ok());
        let chosen = settings.and_then(|its| its.apps.get(&Sender::App(adds.said_id())));
        let chosen = chosen.cloned().unwrap_or_default();
        let show = chosen.show.unwrap_or(Show::Banner);
        let ways = dukui::choice(show_word(show).to_owned(), InstalledCommand::Show)
            .of(["banner", "center", "off"].map(str::to_owned))
            .label(|word: &String| match word.as_str() {
                "center" => t!("installed-notices-quiet"),
                "off" => t!("installed-notices-off"),
                _ => t!("installed-notices-banner"),
            })
            .combo()
            .accessible_name(t!("notifications"))
            .width(Length::Fixed(COMBO));
        let ways = labeled(Some(&t!("notifications")), ways.into_element()).key("notices");
        // Of one that is off no kind comes.
        let kinds = kinds(adds).into_iter().filter(|_| show != Show::Off).map(|kind: Notices| {
            let (on, key) = (!chosen.kinds_off.contains(&kind.id), format!("notices.{}", kind.id));
            let tick = toggle(on, move |on| InstalledCommand::Kind(kind.clone(), on));
            let tick = tick.wrapped().description(t!("notifications")).min_height(TARGET);
            labeled(None, tick.into_element()).key(key)
        });
        [ways].into_iter().chain(kinds).collect()
    }
}
