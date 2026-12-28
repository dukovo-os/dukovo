// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the computer says of a person who develops: their key, the other
//! computers whose apps run here as theirs, and the apps that run from
//! their folders. Three documents of bundle(1) say it, and bundled(8) has
//! the icons.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use dukui::prelude::*;
use serde_json::Value;

use crate::computer::{self, Computer};
use crate::store::{icon, listed};

/// The bundle that has the SDK's command.
pub(super) const SDK: &str = "org.dukovo.sdk";

/// The permission that lets an app use the network.
const NETWORK: &str = "network.outbound";

/// The most apps and the most computers that show, which a person has in
/// view: bundle(1) lists the rest.
const SHOWN_MOST: usize = 64;

/// The most characters of a name or a folder.
const WORDS_MOST: usize = 256;

/// Where the page's answers come from.
#[derive(Clone, Debug)]
pub(super) struct Sources {
    /// bundle(1).
    pub bundle: PathBuf,
    /// bundled's socket.
    pub bundled: PathBuf,
    pub home: PathBuf,
}

impl Sources {
    pub fn of(computer: &Computer, bundled: &Path, home: &Path) -> Sources {
        Sources {
            bundle: computer.bundle.clone(),
            bundled: bundled.to_owned(),
            home: home.to_owned(),
        }
    }
}

/// The person's own developer key.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Key {
    /// Its public half.
    pub public: String,
    /// The day it came to this computer.
    pub since: Option<Date>,
    /// Whether a copy of it was written.
    pub copied: bool,
}

/// Another computer whose developer's key signs apps here.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Machine {
    pub key: String,
    pub name: String,
    pub added: Option<Date>,
}

/// An app that runs from its folder.
#[derive(Clone, Debug)]
pub(super) struct Developed {
    pub id: String,
    pub name: String,
    /// Its folder, from the person's home.
    pub folder: String,
    /// The whole path of that, as Atlas is started in it.
    pub path: PathBuf,
    /// Whether the folder is there.
    pub there: bool,
    /// How much its own data is, once that is measured.
    pub data: Option<u64>,
    /// Whether it may use the network.
    pub network: bool,
    pub icon: Option<Image>,
}

/// The other computers, and whether apps run from folders on this one.
#[derive(Clone, Debug)]
pub(super) struct Machines {
    pub others: Vec<Machine>,
    pub allowed: bool,
}

/// The apps in the making, and the version of the SDK that is installed.
#[derive(Clone, Debug)]
pub(super) struct Apps {
    pub developed: Vec<Developed>,
    pub sdk: Option<String>,
}

/// What the computer said, each part by itself: a key that does not read
/// hides no app.
#[derive(Clone, Debug)]
pub(super) struct Said {
    pub key: Result<Option<Key>, Text>,
    pub machines: Result<Machines, Text>,
    pub apps: Result<Apps, Text>,
}

/// The words of `value`, cut and without control characters.
fn words(value: &Value) -> String {
    let words = value.as_str().unwrap_or_default();
    words.chars().filter(|c| !c.is_control()).take(WORDS_MOST).collect()
}

/// The day of a time in a document.
fn day(value: &Value) -> Option<Date> {
    Some(value.as_str()?.parse::<DateTime>().ok()?.date())
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// The key that `bundle key --json` says, if there is one.
fn key_of(said: &Value) -> Option<Key> {
    let public = Some(words(&said["key"])).filter(|key| !key.is_empty())?;
    Some(Key { public, since: day(&said["since"]), copied: !said["copied"].is_null() })
}

/// The other computers of `bundle develop --keys --json`.
fn machines_of(said: &Value) -> Vec<Machine> {
    let others = list(&said["keys"]).filter(|key| !key["from"].is_null());
    let machine = |key: &Value| Machine {
        key: words(&key["key"]),
        name: words(&key["from"]),
        added: day(&key["added"]),
    };
    others.map(machine).take(SHOWN_MOST).collect()
}

/// The apps in the making of `bundle list --json`, with what that document
/// says of them, for a person at home in `home`.
fn apps_of(said: &Value, home: &Path) -> Vec<Developed> {
    let app = |row: &Value| {
        let from = row["developed"].as_object()?;
        let id = words(&row["id"]);
        let name = words(&row["name"]);
        // Of an app whose folder is gone only the ID is known.
        let name = if name.is_empty() || name == "?" { id.clone() } else { name };
        let folder = from.get("folder")?;
        let path = PathBuf::from(folder.as_str()?);
        let folder = launchers::from_home(&words(folder), home);
        let there = from.get("there").and_then(Value::as_bool).unwrap_or(true);
        Some(Developed { id, name, folder, path, there, data: None, network: false, icon: None })
    };
    list(&said["bundles"]).filter_map(app).take(SHOWN_MOST).collect()
}

/// Takes in what `bundle info --json` says of `app`. The network is given
/// to an app that asks for it, with no word of the person's, until they take
/// it away.
fn learns(app: &mut Developed, said: &Value) {
    app.data = said["data_size"]["bytes"].as_u64();
    let asks = list(&said["permissions"]).any(|asked| asked["name"] == NETWORK);
    let mut answers = list(&said["grants"]).filter(|grant| grant["permission"] == NETWORK);
    app.network = asks && answers.all(|grant| grant["said"] == "allow");
}

/// The icons of the apps in the making, by the ID of their bundle.
fn icons(sources: &Sources) -> HashMap<String, Image> {
    let launchers = listed(&sources.bundled, &sources.home).unwrap_or_default();
    let ours = launchers.into_iter().filter(|launcher| launcher.developed.is_some());
    let of = |launcher: launchers::Launcher| {
        let icon = icon(&sources.bundled, &launcher.id, &launcher.icon)?;
        Some((launcher.id.split('/').next()?.to_owned(), icon))
    };
    ours.take(SHOWN_MOST).filter_map(of).collect()
}

/// Asks the computer. It waits for each program, so it is not for the
/// thread that draws.
pub(super) fn hear(sources: &Sources) -> Said {
    let machines = ask(sources, &["develop", "--keys", "--json"]).map(|said| Machines {
        others: machines_of(&said),
        allowed: said["allowed"].as_bool().unwrap_or(false),
    });
    Said {
        key: ask(sources, &["key", "--json"]).map(|said| key_of(&said)),
        machines,
        apps: ask(sources, &["list", "--json"]).map(|said| apps(sources, &said)),
    }
}

/// The document that bundle(1) answers `words` with.
fn ask(sources: &Sources, words: &[&str]) -> Result<Value, Text> {
    let text = computer::ask(&sources.bundle, words)?;
    serde_json::from_str(&text).map_err(|_| t!("computer-unread"))
}

/// The apps of the list `said`, each with its icon and what else bundle(1)
/// says of it.
fn apps(sources: &Sources, said: &Value) -> Apps {
    let mut developed = apps_of(said, &sources.home);
    let mut icons = if developed.is_empty() { HashMap::new() } else { icons(sources) };
    for app in &mut developed {
        app.icon = icons.remove(&app.id);
        // An app of which no more is known shows with what the list says.
        if let Ok(said) = ask(sources, &["info", &app.id, "--json"]) {
            learns(app, &said);
        }
    }
    let sdk = list(&said["bundles"]).find(|row| row["id"] == SDK);
    Apps { developed, sdk: sdk.map(|row| words(&row["version"])) }
}

/// The short form of a public key: its first `groups` groups of four
/// characters.
pub(super) fn short(key: &str, groups: usize) -> String {
    let letters: Vec<char> = key.chars().take(groups * 4).collect();
    let groups: Vec<String> = letters.chunks(4).map(|four| four.iter().collect()).collect();
    groups.join(" ")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The documents that bundle(1) is held to, as its own tests keep them.
    const LIST: &str = include_str!("../../../../systools/tests/json/bundle-list.json");
    const INFO: &str = include_str!("../../../../systools/tests/json/bundle-info.json");
    const KEY: &str = include_str!("../../../../systools/tests/json/bundle-key.json");
    const KEYS: &str = include_str!("../../../../systools/tests/json/bundle-develop-keys.json");

    #[test]
    fn the_page_reads_the_documents_as_bundle_writes_them() {
        let read = |document: &str| serde_json::from_str::<Value>(document).unwrap();
        let key = key_of(&read(KEY)).unwrap();
        assert_eq!((key.public.as_str(), key.copied), ("RWQAAAA", false));
        assert!(key.since.is_some());
        let machines = machines_of(&read(KEYS));
        assert_eq!(machines.len(), 1);
        assert_eq!(machines[0].name, "Alex's laptop");
        assert!(machines[0].added.is_some());
        assert_eq!(read(KEYS)["allowed"], true);
        let mut apps = apps_of(&read(LIST), Path::new("/users/alex"));
        assert_eq!(apps.len(), 1);
        let app = &mut apps[0];
        assert_eq!((app.id.as_str(), app.name.as_str()), ("org.example.notes.dev", "notes"));
        assert_eq!((app.folder.as_str(), app.there), ("~/notes", true));
        learns(app, &read(INFO));
        assert_eq!((app.data, app.network), (Some(1_234_567_890), true));
    }

    #[test]
    fn a_key_shows_by_its_first_letters_in_fours() {
        assert_eq!(short("RWS4kT9e2FqaLm08xyzw", 4), "RWS4 kT9e 2Fqa Lm08");
        assert_eq!(short("RWS4kT9e2FqaLm08xyzw", 3), "RWS4 kT9e 2Fqa");
        assert_eq!(short("RWS4k", 4), "RWS4 k");
    }

    #[test]
    fn a_person_with_no_key_has_none_and_a_copy_is_told_of() {
        let none = json!({"key": null, "path": null, "since": null, "copied": null});
        assert_eq!(key_of(&none), None);
        let key = json!({"key": "RWS4", "since": "2026-11-02T12:00:00Z", "copied": null});
        let key = key_of(&key).unwrap();
        assert!(key.since.is_some() && !key.copied);
        let copied = json!({"key": "RWS4", "since": "?", "copied": "2026-11-02T12:00:00Z"});
        assert!(key_of(&copied).is_some_and(|key| key.since.is_none() && key.copied));
    }

    #[test]
    fn this_computers_own_key_is_no_other_computer() {
        let keys = json!({"keys": [
            {"key": "RWS4", "from": null, "added": null},
            {"key": "RWQ5", "from": "lap\ntop", "added": "2026-12-20T12:00:00Z"}]});
        let machines = machines_of(&keys);
        assert_eq!(machines.len(), 1);
        assert_eq!((machines[0].name.as_str(), machines[0].key.as_str()), ("laptop", "RWQ5"));
    }

    #[test]
    fn only_apps_from_folders_show_and_one_whose_folder_is_gone_by_its_id() {
        let said = json!({"bundles": [
            {"id": "org.example.notes", "name": "Notes", "developed": null},
            {"id": "org.example.notes.dev", "name": "Notes",
             "developed": {"folder": "/users/dana/notes", "there": true}},
            {"id": "org.example.loan.dev", "name": "?",
             "developed": {"folder": "/srv/loan", "there": false}}]});
        let apps = apps_of(&said, Path::new("/users/dana"));
        let show = |app: &Developed| (app.name.clone(), app.folder.clone(), app.there);
        assert_eq!(show(&apps[0]), ("Notes".into(), "~/notes".into(), true));
        assert_eq!(show(&apps[1]), ("org.example.loan.dev".into(), "/srv/loan".into(), false));
        assert_eq!(apps[0].path, Path::new("/users/dana/notes"));
        assert_eq!(apps.len(), 2);
    }

    #[test]
    fn an_app_may_use_the_network_when_it_asks_until_that_is_taken_away() {
        let list = json!({"bundles": [
            {"id": "org.example.notes.dev", "developed": {"folder": "/n"}}]});
        let mut app = apps_of(&list, Path::new("/users/dana")).remove(0);
        let mut may = |asks: Value, grants: Value| {
            let bytes = json!({"bytes": 212_000});
            learns(&mut app, &json!({"data_size": bytes, "permissions": asks, "grants": grants}));
            assert_eq!(app.data, Some(212_000));
            app.network
        };
        let (asks, other) = (json!([{"name": NETWORK}]), json!([{"name": "network.listen"}]));
        assert!(may(asks.clone(), json!([])), "it is given with no word of the person's");
        assert!(may(asks.clone(), json!([{"permission": NETWORK, "said": "allow"}])));
        assert!(!may(asks, json!([{"permission": NETWORK, "said": "never"}])));
        assert!(!may(other, json!([{"permission": "network.listen", "said": "allow"}])));
    }
}
