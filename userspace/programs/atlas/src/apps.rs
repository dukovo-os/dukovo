// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The installed apps, as the manifests in their folders say: what each is
//! called, its icon, and what opening it starts. In `/applications` and
//! `~/applications` a row shows this in place of the folder that it is.
//!
//! [`read`] looks into one folder. [`Apps`] keeps what is in both, which
//! [`Common`](crate::common::Common) reads again whenever a name in one of
//! them changes: bundled(8) puts a whole new folder in an app's place.

use std::collections::HashMap;
use std::fs;

use dukui::FileRef;
use dukui::format;
use file_work::{join, places, split};
use manifest::bundle::{Manifest, from_json, full_id};

/// The apps of everyone.
const EVERYONES: &str = "/applications";
/// The file of an app's folder that says what the app is.
const MANIFEST: &str = "manifest.json";
/// The longest manifest that is read.
const MANIFEST_MAX: u64 = 1 << 20;

/// An installed app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// Its bundle's ID, with its line, as bundle(1) takes it.
    pub id: String,
    /// What people call it.
    pub name: String,
    /// What the menus call the apps in its bundle, where they are others
    /// than itself.
    pub others: Vec<String>,
    /// Its icon.
    pub icon: Option<FileRef>,
    /// Its version.
    pub version: String,
    /// Who publishes it.
    pub publisher: String,
    /// Whether everyone here has it, and not the person alone.
    pub everyones: bool,
    /// What opening it starts.
    pub starts: Starts,
}

/// What opening an app starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Starts {
    /// The launcher with this ID, in a terminal or in windows of its own.
    Launcher {
        /// The launcher's ID.
        id: String,
        /// Whether it runs in a terminal.
        terminal: bool,
    },
    /// Nothing that has a window: it is there for this command.
    Command(String),
    /// Nothing at all, as for a service.
    Nothing,
}

/// The app in the folder at `folder`, if there is one.
#[must_use]
pub fn read(folder: &str) -> Option<Installed> {
    let path = join(folder, MANIFEST);
    if fs::metadata(&path).ok()?.len() > MANIFEST_MAX {
        return None;
    }
    let manifest = from_json(&fs::read_to_string(path).ok()?).ok()?;
    let everyones = split(folder)?.0 == EVERYONES;
    Some(Installed {
        id: full_id(&manifest.id.0, manifest.line.as_ref().map(|line| &*line.0)),
        name: format::file_name(&manifest.name.0).into_owned(),
        others: others(&manifest),
        icon: manifest.icon.as_ref().map(|icon| FileRef::at(join(folder, &icon.0))),
        version: manifest.version.0.clone(),
        publisher: format::file_name(&manifest.publisher.name.0).into_owned(),
        everyones,
        starts: starts(&manifest),
    })
}

/// The names of the apps that come with the one that `manifest` is of.
fn others(manifest: &Manifest) -> Vec<String> {
    let launchers = manifest.entries.as_ref().map_or(&[][..], |entries| &entries.launchers);
    if launchers.len() < 2 {
        return Vec::new();
    }
    let named = launchers.iter().filter_map(|launcher| launcher.name.as_ref());
    let others = named.map(|name| &*name.0).filter(|name| **name != *manifest.name.0);
    others.map(|name| format::file_name(name).into_owned()).collect()
}

fn starts(manifest: &Manifest) -> Starts {
    let launchers = manifest.entries.as_ref().map_or(&[][..], |entries| &entries.launchers);
    match (launchers, &manifest.commands[..]) {
        ([first, ..], _) => Starts::Launcher { id: first.id.0.clone(), terminal: first.terminal },
        ([], [first, ..]) => Starts::Command(first.name.0.clone()),
        ([], []) => Starts::Nothing,
    }
}

/// The apps of one folder, by the names of their own folders.
type Found = HashMap<String, Installed>;

/// The installed apps, everyone's and the person's.
#[derive(Debug)]
pub struct Apps {
    home: String,
    folders: [String; 2],
    found: [Found; 2],
}

/// What was read of the apps.
#[derive(Clone, Debug, PartialEq)]
pub struct News([Found; 2]);

impl Apps {
    /// The apps for the person whose home is at `home`, of which none is
    /// known yet.
    #[must_use]
    pub fn new(home: &str) -> Apps {
        let folders = [EVERYONES.to_owned(), join(home, "applications")];
        Apps { home: home.to_owned(), folders, found: Default::default() }
    }

    /// The folders that apps are in, to be watched.
    pub fn folders(&self) -> impl Iterator<Item = FileRef> {
        self.folders.iter().map(FileRef::at)
    }

    /// Reads what is there, on whatever thread the result is called on.
    pub fn look(&self) -> impl FnOnce() -> News + Send + use<> {
        let (folders, home) = (self.folders.clone(), self.home.clone());
        move || News(folders.map(|folder| all(&folder, &home)))
    }

    /// Takes what was read, and tells whether anything of it is new.
    pub fn hear(&mut self, news: News) -> bool {
        if self.found == news.0 {
            return false;
        }
        for (known, mut found) in self.found.iter_mut().zip(news.0) {
            for (name, app) in &mut found {
                // One that is as it was keeps its icon, or each app that is
                // installed would have all the pictures read again.
                if let Some(same) = known.remove(name).filter(|known| known == app) {
                    *app = same;
                }
            }
            *known = found;
        }
        true
    }

    /// The app with the bundle's ID `id`, the person's own before everyone's.
    #[must_use]
    pub fn by_id(&self, id: &str) -> Option<&Installed> {
        self.found.iter().rev().flat_map(HashMap::values).find(|app| app.id == id)
    }

    /// The app that the folder `name` in the one at `folder` is.
    #[must_use]
    pub fn get(&self, folder: &str, name: &str) -> Option<&Installed> {
        let at = self.folders.iter().position(|known| known == folder)?;
        self.found[at].get(name)
    }
}

/// The apps in the folder at `folder`.
fn all(folder: &str, home: &str) -> Found {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let app = |entry: fs::DirEntry| {
        let name = entry.file_name().into_string().ok()?;
        let path = join(folder, &name);
        let app = places::is_app(&path, home).then(|| read(&path)).flatten()?;
        Some((name, app))
    };
    entries.filter_map(app).collect()
}

#[cfg(test)]
mod tests {
    use super::{Apps, Starts, read};
    use crate::scratch::Scratch;

    fn manifest(id: &str, name: &str) -> String {
        manifest::bundle::template(id, name, "Example", "MIT")
    }

    /// The same with these launchers.
    fn with_launchers(manifest: &str, launchers: &str) -> String {
        let entries = format!(r#""entries": {{"launchers": [{launchers}]}}, "permissions""#);
        manifest.replacen(r#""permissions""#, &entries, 1)
    }

    #[test]
    fn an_app_is_what_its_manifest_says() {
        let scratch = Scratch::new();
        let one = r#"{"id": "main", "name": "Write", "program": "office"}"#;
        let two = r#"{"id": "sums", "name": "Sums", "program": "office", "terminal": true}"#;
        let plain = manifest("org.example.office", "Office");
        let read = |text: &str| {
            scratch.write("applications/office/manifest.json", text);
            read(&scratch.path("applications/office")).unwrap()
        };

        let app = read(&with_launchers(&plain, &format!("{one}, {two}")));
        assert_eq!((app.id.as_str(), app.name.as_str()), ("org.example.office", "Office"));
        assert_eq!((app.version.as_str(), app.publisher.as_str()), ("0.1.0", "Example"));
        assert_eq!(app.others, ["Write", "Sums"]);
        assert!(!app.everyones);
        assert_eq!(app.starts, Starts::Launcher { id: "main".into(), terminal: false });

        let app = read(&with_launchers(&plain, two));
        assert_eq!(app.others, [""; 0], "it is the app itself under another name");
        assert_eq!(app.starts, Starts::Launcher { id: "sums".into(), terminal: true });
        assert_eq!(read(&plain).starts, Starts::Command("office".into()));
    }

    #[test]
    fn what_is_no_app_is_not_among_them() {
        let scratch = Scratch::new();
        let text = manifest("org.example.notes", "Notes");
        for name in ["notes", ".previous-notes", "commands"] {
            scratch.write(&format!("applications/{name}/manifest.json"), &text);
        }
        scratch.write("applications/half/manifest.json", "{");
        let mut apps = Apps::new(&scratch.path(""));
        assert!(apps.hear(apps.look()()));
        assert!(!apps.hear(apps.look()()), "they are what they were");
        let own = scratch.path("applications");
        let named = |name| apps.get(&own, name).map(|app| app.name.as_str());
        assert_eq!(named("notes"), Some("Notes"));
        assert_eq!([".previous-notes", "commands", "half"].map(named), [None; 3]);
        assert_eq!(apps.get(&scratch.path(""), "notes"), None, "elsewhere it is a folder");
    }
}
