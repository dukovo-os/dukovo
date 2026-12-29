// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What bundle(1) says of the apps and their permissions.

use std::path::Path;

use dukui::format;
use dukui::prelude::*;
use manifest::bundle::permissions::{Permission, Tier};
use serde_json::Value;

use crate::computer;

/// The most apps that are asked about, and the most letters of a name.
const APPS_MOST: usize = 200;
const NAME_MOST: usize = 100;

/// Where an app stands with a permission that it asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Stands {
    /// It has it from being installed, with no word of the person's.
    Given,
    /// The person allowed it, on this day.
    Allowed(Option<Date>),
    /// The person did not allow it, or took it back.
    Never,
    /// It was not asked for yet.
    NotAsked,
}

impl Stands {
    /// Whether the app may, so that there is something to take back.
    pub(super) fn has(self) -> bool {
        matches!(self, Stands::Given | Stands::Allowed(_))
    }

    pub(super) fn words(self) -> Text {
        match self {
            Stands::Given => t!("permissions-given"),
            Stands::Allowed(Some(day)) => {
                t!("permissions-allowed-since", day = format::date(day, DateStyle::Medium))
            }
            Stands::Allowed(None) => t!("permissions-allowed"),
            Stands::Never => t!("permissions-never"),
            Stands::NotAsked => t!("permissions-not-asked"),
        }
    }
}

/// An installed app, and what it asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct App {
    pub(super) id: String,
    pub(super) name: String,
    /// The names of the permissions that its manifest asks for.
    asks: Vec<String>,
    /// What the person said: the permission, whether yes, and since when.
    said: Vec<(String, bool, Option<Date>)>,
}

impl App {
    /// Where it stands with `kind`, if it asks for it. What only an
    /// administrator gives, no app has yet, and what is reserved none asks
    /// for.
    pub(super) fn stands(&self, kind: &Permission) -> Option<Stands> {
        if kind.tier == Tier::Admin
            || kind.reserved_until.is_some()
            || !self.asks.iter().any(|asks| asks == kind.name)
        {
            return None;
        }
        let said = self.said.iter().find(|(permission, ..)| permission == kind.name);
        Some(match said {
            Some((_, true, since)) => Stands::Allowed(*since),
            Some((_, false, _)) => Stands::Never,
            None if matches!(kind.tier, Tier::AtInstall | Tier::Always) => Stands::Given,
            None => Stands::NotAsked,
        })
    }
}

/// `value` as a name that shows on one line.
fn name_of(value: &Value) -> Option<String> {
    dukui::text::safe_name(value.as_str()?, NAME_MOST)
}

/// The app `id`, of what `bundle info --json` says of it.
fn app_of(id: &str, info: &Value) -> App {
    let list = |member: &str| info[member].as_array().into_iter().flatten();
    let asks = list("permissions").filter_map(|asked| name_of(&asked["name"])).collect();
    let said = list("grants").filter_map(|grant| {
        let since = grant["since"].as_str().and_then(|time| time.parse::<DateTime>().ok());
        let permission = name_of(&grant["permission"])?;
        Some((permission, grant["said"] == "allow", since.map(DateTime::date)))
    });
    let name = name_of(&info["name"]).unwrap_or_else(|| id.to_owned());
    App { id: id.to_owned(), name, asks, said: said.collect() }
}

fn json(bundle: &Path, words: &[&str]) -> Result<Value, Text> {
    let said = computer::ask(bundle, words)?;
    serde_json::from_str(&said).map_err(|why| t!("computer-silent", why = why.to_string()))
}

/// Every installed app, by its name.
pub(super) fn read(bundle: &Path) -> Result<Vec<App>, Text> {
    let list = json(bundle, &["list", "--json"])?;
    let ids = list["bundles"].as_array().into_iter().flatten();
    let ids = ids.filter_map(|row| row["id"].as_str()).take(APPS_MOST);
    let mut apps = Vec::new();
    for id in ids {
        // One that was removed meanwhile is left out.
        if let Ok(info) = json(bundle, &["info", id, "--json"]) {
            apps.push(app_of(id, &info));
        }
    }
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    Ok(apps)
}
