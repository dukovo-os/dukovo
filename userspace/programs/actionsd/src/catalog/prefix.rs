// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tools of one client's apps are called (design 43.2, "Tool
//! names").
//!
//! An app's names start with its short name and `_`. Where an app of the
//! sealed image has that short name, or an app granted to the client before
//! has it, the short name gets the fewest characters of a code made from
//! the app's ID that set it apart: the SHA-256 of the ID in base32
//! (RFC 4648), lowercase, so letters and digits alone. Only the sealed
//! image and the client's own apps count, so a suffix tells a client
//! nothing of what else is installed.

use std::collections::{BTreeMap, BTreeSet};

use manifest::bundle::actions::{Action, ActionId, NameClash, OWN_TOOLS, name_clashes};
use sha2::{Digest, Sha256};

use super::{App, Catalog};
use crate::who::AppKey;

/// The longest name a client is given, since it puts a prefix of its own
/// before it and many providers stop at 64.
pub const NAME_MOST: usize = 48;

/// The code of the app `id` that suffixes are taken from.
fn code(id: &str) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut code = String::new();
    let (mut bits, mut held) = (0_u32, 0_u32);
    for byte in Sha256::digest(id.as_bytes()) {
        held = (held << 8 | u32::from(byte)) & 0xfff;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            code.push(char::from(ALPHABET[(held >> bits & 31) as usize]));
        }
    }
    code
}

/// The actions of `app` that a client may be offered.
pub(super) fn offered(app: &App) -> impl Iterator<Item = &Action> {
    app.actions.list.iter().filter(|action| action.scriptable)
}

/// Whether every name of `app` behind `prefix` reads one way only.
fn reads_one_way(app: &App, prefix: &str) -> bool {
    let names: Vec<&str> = app.actions.list.iter().map(|action| action.name.0.as_str()).collect();
    let two_ways =
        name_clashes(prefix, &names).iter().any(|clash| matches!(clash, NameClash::TwoWays(..)));
    let own = names.iter().any(|name| OWN_TOOLS.contains(&format!("{prefix}_{name}").as_str()));
    !two_ways && !own
}

/// The prefix of `app`, none of `taken`.
fn prefix_of(app: &App, taken: &BTreeSet<String>, sealed: &BTreeSet<&str>) -> Option<String> {
    let system = app.from == super::From::Sealed;
    let plain = app.short.clone();
    if !taken.contains(&plain)
        && (system || !sealed.contains(plain.as_str()))
        && reads_one_way(app, &plain)
    {
        return Some(plain);
    }
    let code = code(&app.key.id);
    (1..=code.len()).map(|length| format!("{}{}", app.short, &code[..length])).find(|prefix| {
        !taken.contains(prefix) && !sealed.contains(prefix.as_str()) && reads_one_way(app, prefix)
    })
}

/// The names of one client's granted apps.
#[derive(Debug, Default)]
pub struct Prefixes {
    prefixes: BTreeMap<AppKey, String>,
    /// Each offered action by the name a client has for it.
    names: BTreeMap<String, (AppKey, ActionId)>,
}

impl Prefixes {
    /// The names of the apps `granted`, in the order they were granted,
    /// those that are in `catalog`.
    #[must_use]
    pub fn of(catalog: &Catalog, granted: &[AppKey]) -> Prefixes {
        let sealed: BTreeSet<&str> =
            catalog.system().iter().map(|app| app.short.as_str()).collect();
        let mut taken = BTreeSet::new();
        let mut prefixes = Prefixes::default();
        for app in granted.iter().filter_map(|key| catalog.app(key)) {
            if prefixes.prefixes.contains_key(&app.key) {
                continue;
            }
            let Some(prefix) = prefix_of(app, &taken, &sealed) else {
                continue;
            };
            for action in offered(app) {
                let name = format!("{prefix}_{}", action.name);
                if name.len() <= NAME_MOST {
                    prefixes.names.insert(name, (app.key.clone(), action.id.clone()));
                }
            }
            taken.insert(prefix.clone());
            prefixes.prefixes.insert(app.key.clone(), prefix);
        }
        prefixes
    }

    /// The prefix of the app `app`, one of those granted.
    #[must_use]
    pub fn prefix(&self, app: &AppKey) -> Option<&str> {
        self.prefixes.get(app).map(String::as_str)
    }

    /// The app whose prefix is `prefix`.
    #[must_use]
    pub fn app(&self, prefix: &str) -> Option<&AppKey> {
        self.prefixes.iter().find(|(_, own)| *own == prefix).map(|(app, _)| app)
    }

    /// The name of the tool or prompt of `action`, empty when the client
    /// has none: an app not granted, an action not offered, or a name that
    /// would be longer than [`NAME_MOST`].
    #[must_use]
    pub fn tool(&self, app: &AppKey, action: &Action) -> String {
        let Some(prefix) = self.prefix(app) else {
            return String::new();
        };
        let name = format!("{prefix}_{}", action.name);
        let known = self.names.get(&name);
        if known.is_some_and(|(of, id)| of == app && *id == action.id) {
            name
        } else {
            String::new()
        }
    }

    /// The action whose tool or prompt is named `tool`.
    #[must_use]
    pub fn by_tool(&self, tool: &str) -> Option<(&AppKey, &ActionId)> {
        self.names.get(tool).map(|(app, action)| (app, action))
    }

    /// The action of the app with `prefix` that `action` names: its tool's
    /// whole name, which wins, its ID, or its tool's name without the
    /// prefix.
    #[must_use]
    pub fn by_name(&self, prefix: &str, action: &str) -> Option<(&AppKey, &ActionId)> {
        let app = self.app(prefix)?;
        let own = |found: &(&AppKey, &ActionId)| found.0 == app;
        let by_id = || {
            let found = self.names.values().find(|(of, id)| of == app && id.0 == action);
            found.map(|(of, id)| (of, id))
        };
        self.by_tool(action)
            .filter(own)
            .or_else(by_id)
            .or_else(|| self.by_tool(&format!("{prefix}_{action}")).filter(own))
    }
}
