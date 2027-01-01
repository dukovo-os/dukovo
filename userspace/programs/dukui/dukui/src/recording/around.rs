// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app reads of the system around it, as a recording keeps it: the
//! person's language, time and units, their accessibility settings, the
//! power, the network, the kinds on the clipboard and where the permissions
//! stand. A command or a view reads these as it runs, so they are looked at
//! as each batch begins, and what differs from the batch before is written
//! down.

use dukui_platform::KeyPrints;
use serde_json::{Map, Value as Json};
use unic_langid::LanguageIdentifier;

use super::kept::Own;
use crate::network::Network;
use crate::permission::{PermissionKind, PermissionState};
use crate::power::Power;
use crate::system::Accessibility;
use crate::time::TimeSettings;
use crate::widget::{hold_key_prints, key_prints};
use crate::{clipboard, i18n, network, permission, power, system, time};

/// The values there are now, on the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Around {
    language: LanguageIdentifier,
    time: TimeSettings,
    accessibility: Accessibility,
    power: Power,
    network: Network,
    clipboard: Vec<String>,
    permissions: Vec<PermissionState>,
    /// What the keys print on the keyboard.
    keys: KeyPrints,
}

/// What of [`Around`] a recording says is another, by name.
pub(crate) type Changes = Map<String, Json>;

impl Around {
    /// As it is now.
    pub(crate) fn now() -> Around {
        Around {
            language: i18n::locale(),
            time: crate::system::time_settings(),
            accessibility: system::accessibility(),
            power: power::current(),
            network: network::current(),
            clipboard: clipboard::held(),
            permissions: PermissionKind::ALL.map(permission::current).to_vec(),
            keys: key_prints(),
        }
    }

    /// What differs from `before`, or all of it for the first look.
    pub(crate) fn since(&self, before: Option<&Around>) -> Changes {
        let mut changes = Changes::new();
        let mut put = |name: &str, same: bool, form: &dyn Fn() -> Option<Json>| {
            if !same && let Some(form) = form() {
                changes.insert(name.to_owned(), form);
            }
        };
        let same = |is: fn(&Around, &Around) -> bool| before.is_some_and(|old| is(self, old));
        put("language", same(|a, b| a.language == b.language), &|| {
            Some(self.language.to_string().into())
        });
        put("time", same(|a, b| a.time == b.time), &|| self.time.keep().ok());
        put("accessibility", same(|a, b| a.accessibility == b.accessibility), &|| {
            self.accessibility.keep().ok()
        });
        put("power", same(|a, b| a.power == b.power), &|| self.power.keep().ok());
        put("network", same(|a, b| a.network == b.network), &|| self.network.keep().ok());
        put("clipboard", same(|a, b| a.clipboard == b.clipboard), &|| {
            Some(self.clipboard.clone().into())
        });
        put("permissions", same(|a, b| a.permissions == b.permissions), &|| {
            let kinds = PermissionKind::ALL.iter().zip(&self.permissions);
            let form = |(kind, state): (&PermissionKind, &PermissionState)| {
                Some((kind.keep().ok()?.as_str()?.to_owned(), state.keep().ok()?))
            };
            kinds.map(form).collect::<Option<Map<_, _>>>().map(Json::Object)
        });
        put("keys", same(|a, b| a.keys == b.keys), &|| {
            let form = |(code, print): (&u32, &char)| (code.to_string(), print.to_string().into());
            Some(Json::Object(self.keys.iter().map(form).collect()))
        });
        changes
    }

    /// What it is after `changes`. A value this version does not know stays
    /// as it was.
    #[must_use]
    pub(crate) fn after(mut self, changes: &Changes) -> Around {
        fn read<T: Own>(changes: &Changes, name: &str, into: &mut T) {
            if let Some(value) = changes.get(name).and_then(T::back) {
                *into = value;
            }
        }
        if let Some(language) = changes.get("language").and_then(Json::as_str)
            && let Ok(language) = language.parse()
        {
            self.language = language;
        }
        read(changes, "time", &mut self.time);
        read(changes, "accessibility", &mut self.accessibility);
        read(changes, "power", &mut self.power);
        read(changes, "network", &mut self.network);
        read(changes, "clipboard", &mut self.clipboard);
        if let Some(keys) = changes.get("keys").and_then(Json::as_object) {
            let read = |(code, print): (&String, &Json)| {
                Some((code.parse().ok()?, print.as_str()?.chars().next()?))
            };
            self.keys = keys.iter().filter_map(read).collect();
        }
        if let Some(states) = changes.get("permissions").and_then(Json::as_object) {
            for (kind, state) in PermissionKind::ALL.iter().zip(&mut self.permissions) {
                let name = kind.keep().ok();
                let name = name.as_ref().and_then(Json::as_str);
                if let Some(now) = name.and_then(|name| PermissionState::back(states.get(name)?)) {
                    *state = now;
                }
            }
        }
        self
    }

    /// Has the app read these from now on.
    pub(crate) fn hold(&self) {
        i18n::set_person(std::slice::from_ref(&self.language));
        time::settings::give(Some(self.time));
        system::hold_accessibility(self.accessibility);
        power::hold(self.power);
        network::hold(self.network);
        clipboard::hold(self.clipboard.clone());
        hold_key_prints(&self.keys);
        for (kind, state) in PermissionKind::ALL.into_iter().zip(&self.permissions) {
            permission::hold(kind, *state);
        }
    }
}
