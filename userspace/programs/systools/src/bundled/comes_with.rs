// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bundles that come with the system (comes-with.toml(5), ADR 1407).
//!
//! The signed system lists them. Each is installed for everyone once: from
//! the file the installer left in [`ARRIVED`], as bundled starts, or from its
//! catalog on a computer that was updated to a release that lists it. What
//! was installed so is kept in [`DONE`], so that no start and no update brings
//! back what an administrator removed. From then on such a bundle is as any
//! other of its catalog's, but that everyone has given it the permissions the
//! list names until they say otherwise, and that one the system needs is not
//! removed.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use manifest::bundle::permissions::{self, Tier};
use manifest::comes_with::{self, Bundle};

use super::{How, Place, Shared, fetch_newest, install, state, write_whole};
use crate::bundles::grants::{self, Grant, Said};
use crate::bundles::minisign::PublicKey;
use crate::bundles::registry::Installed;
use crate::servicefiles;

/// Where the installer leaves the files.
const ARRIVED: &str = "/system/state/bundled/arriving";

/// The IDs that were installed, or were there already, a line each, in
/// bundled's state.
const DONE: &str = "came-with";

/// The service that makes a computer one with the desktop.
const DESKTOP: &str = "sessiond";

/// A bundle of the list, its key read.
struct Listed {
    bundle: Bundle,
    key: PublicKey,
}

/// The list of the running system.
#[derive(Default)]
pub(super) struct List(Vec<Listed>);

impl List {
    /// Reads the running system's. A list that does not read is said and is
    /// as none.
    pub(super) fn read() -> List {
        let path = Path::new("/system").join(comes_with::FILE);
        let found = match fs::read_to_string(&path) {
            Ok(text) => List::of(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(List::default()),
            Err(e) => Err(e.to_string()),
        };
        found.unwrap_or_else(|why| {
            eprintln!("bundled: what comes with the system: {}: {why}", path.display());
            List::default()
        })
    }

    /// The list that `text` says.
    pub(super) fn of(text: &str) -> Result<List, String> {
        let mut listed = Vec::new();
        for bundle in comes_with::from_toml(text).map_err(|e| e.to_string())?.bundles {
            let id = &bundle.id;
            let key = PublicKey::decode(&bundle.key).map_err(|why| format!("{id}: key: {why}"))?;
            for (name, words) in &bundle.allows {
                let wrong = |why: String| format!("{id}: allows: {name}: {why}");
                let found = permissions::find(name).ok_or_else(|| wrong("no permission".into()))?;
                // What a warning is given with is each person's to say.
                if found.tier != Tier::FirstUse {
                    return Err(wrong(format!("it is given {}", found.tier.words())));
                }
                grants::givable(found).map_err(wrong)?;
                for word in words {
                    grants::check_word(found, word).map_err(wrong)?;
                }
            }
            listed.push(Listed { bundle, key });
        }
        Ok(List(listed))
    }

    /// The bundle `id` that `key` signs, if the system comes with it.
    fn find(&self, id: &str, key: &PublicKey) -> Option<&Bundle> {
        self.0.iter().find(|l| l.bundle.id == id && l.key == *key).map(|l| &l.bundle)
    }

    /// The catalog of the bundle `id` that `key` signs, if the system comes
    /// with it.
    pub(super) fn catalog(&self, id: &str, key: &PublicKey) -> Option<&str> {
        self.find(id, key).map(|bundle| bundle.catalog.as_str())
    }

    /// Whether the bundle `id` that `key` signs is a part of the system.
    pub(super) fn stays(&self, id: &str, key: &PublicKey) -> bool {
        self.find(id, key).is_some_and(|bundle| bundle.stays)
    }

    /// Adds to `said`, what a person said of `app`'s permissions, what the
    /// list gives it that they said nothing of.
    pub(super) fn add_to(&self, said: &mut Vec<Grant>, app: &Installed) {
        let Some(bundle) = self.find(&app.id, &app.key) else { return };
        for (permission, words) in &bundle.allows {
            if !said.iter().any(|grant| grant.permission == *permission) {
                said.push(Grant {
                    permission: permission.clone(),
                    said: Said::Allow,
                    since: app.when,
                    given: words.clone(),
                    asked: words.clone(),
                });
            }
        }
    }

    /// The bundles that this computer is still to get, `done` being those it
    /// got.
    fn due(&self, desktop: bool, done: &BTreeSet<String>) -> Vec<&Bundle> {
        let due = self.0.iter().map(|listed| &listed.bundle);
        due.filter(|bundle| bundle.with.has(desktop) && !done.contains(&bundle.id)).collect()
    }
}

/// The IDs that `text`, [`DONE`]'s, says.
fn read_done(text: &str) -> BTreeSet<String> {
    text.lines().map(String::from).collect()
}

/// Notes that `id` was installed.
fn note_done(id: &str) {
    let kept = super::read_state(DONE).and_then(|text| {
        let mut done = read_done(&text);
        done.insert(id.into());
        let text: String = done.iter().flat_map(|id| [id.as_str(), "\n"]).collect();
        write_whole(&state(DONE), &text, 0o600).map_err(std::io::Error::other)
    });
    if let Err(why) = kept {
        eprintln!("bundled: that {id} was installed is not kept: {why}");
    }
}

/// Installs what is due, for everyone: each from the file that came with the
/// installation, or, if `online`, from its catalog. Whether any is still due.
pub(super) fn install_due(shared: &Shared, online: bool) -> bool {
    if shared.comes_with.0.is_empty() {
        return false;
    }
    let done = match super::read_state(DONE) {
        Ok(text) => read_done(&text),
        // Installing again what may have been removed would be worse.
        Err(why) => {
            eprintln!("bundled: {}: {why}", state(DONE));
            return false;
        }
    };
    let desktop = servicefiles::at_boot().get(DESKTOP).copied().unwrap_or(false);
    let mut left = false;
    for bundle in shared.comes_with.due(desktop, &done) {
        let id = &bundle.id;
        let there = shared.lock().installed(Place::Everyone, id).is_some();
        let file = Path::new(ARRIVED).join(bundle.file());
        let result = if there {
            Ok(None)
        } else if file.exists() {
            from_file(shared, &file).map(Some)
        } else if online {
            from_catalog(shared, bundle).map(Some)
        } else {
            left = true;
            continue;
        };
        // Installed, or of no use: then its catalog has it.
        let _ = fs::remove_file(&file);
        match result {
            Ok(said) => {
                if let Some(said) = said {
                    eprintln!("bundled: comes with the system: {said}");
                }
                note_done(id);
            }
            Err(why) => {
                eprintln!("bundled: {id}, which comes with the system: {why}");
                left = true;
            }
        }
    }
    // Empty now, unless a file is of no bundle that this computer gets.
    let _ = fs::remove_dir(ARRIVED);
    left
}

fn from_file(shared: &Shared, file: &Path) -> Result<String, String> {
    let archive = File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    install(shared, None, 0, &archive, true, how(None))
}

fn from_catalog(shared: &Shared, bundle: &Bundle) -> Result<String, String> {
    let fetched = fetch_newest(shared, 0, &bundle.id, Some(&bundle.catalog), true, None)?;
    let file: PathBuf = fetched.file;
    let result = File::open(&file)
        .map_err(|e| format!("{}: {e}", file.display()))
        .and_then(|archive| install(shared, None, 0, &archive, true, how(Some(&fetched.catalog))));
    let _ = fs::remove_file(&file);
    result
}

fn how(from: Option<&str>) -> How<'_> {
    How { yes: true, automatic: true, comes_with: true, from, ..How::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundles::minisign::SecretKey;

    fn key(n: u8) -> PublicKey {
        let mut random = [n; 40];
        random[0] = n.wrapping_add(1);
        SecretKey::generate(&random).unwrap().public()
    }

    fn list(allows: &str) -> Result<List, String> {
        let key = key(1).encoded();
        List::of(&format!(
            "comes_with_version = 1\n\
             [[bundle]]\nid = \"org.example.browser\"\nkey = \"{key}\"\ncatalog = \"dukovo\"\n\
             with = \"desktop\"\nallows = {{ {allows} }}\n\
             [[bundle]]\nid = \"org.example.engine\"\nkey = \"{key}\"\ncatalog = \"dukovo\"\n\
             with = \"every\"\nstays = true\n"
        ))
    }

    fn installed(id: &str, n: u8) -> Installed {
        Installed {
            place: Place::Everyone,
            id: id.into(),
            version: "1.0.0".into(),
            key: key(n),
            list: "ab".repeat(32),
            when: 1_793_000_000,
        }
    }

    #[test]
    fn each_computer_gets_its_bundles_once() {
        let list = list("").unwrap();
        let due = |desktop, done: &str| -> Vec<String> {
            list.due(desktop, &read_done(done)).iter().map(|b| b.id.clone()).collect()
        };
        assert_eq!(due(true, ""), ["org.example.browser", "org.example.engine"]);
        assert_eq!(due(false, ""), ["org.example.engine"]);
        assert_eq!(due(true, "org.example.browser\n"), ["org.example.engine"]);
    }

    #[test]
    fn only_the_listed_key_makes_a_bundle_one_of_the_systems() {
        let list = list("").unwrap();
        assert_eq!(list.catalog("org.example.browser", &key(1)), Some("dukovo"));
        assert_eq!(list.catalog("org.example.browser", &key(2)), None);
        assert_eq!(list.catalog("org.example.notes", &key(1)), None);
        assert!(list.stays("org.example.engine", &key(1)));
        assert!(!list.stays("org.example.engine", &key(2)));
        assert!(!list.stays("org.example.browser", &key(1)));
    }

    #[test]
    fn what_the_list_gives_holds_until_the_person_says_otherwise() {
        let list = list("\"files.folder\" = [\"downloads=read-write\"], \"network.local\" = []");
        let list = list.unwrap();
        let app = installed("org.example.browser", 1);
        let mut said = Vec::new();
        list.add_to(&mut said, &app);
        let given: Vec<_> = said.iter().map(|g| (g.permission.as_str(), g.said, g.since)).collect();
        let since = 1_793_000_000;
        assert_eq!(
            given,
            [("files.folder", Said::Allow, since), ("network.local", Said::Allow, since)]
        );
        assert_eq!(said[0].given, ["downloads=read-write"]);
        let never = Grant { said: Said::Never, given: Vec::new(), ..said[0].clone() };
        let mut said = vec![never.clone()];
        list.add_to(&mut said, &app);
        assert_eq!((said.len(), &said[0]), (2, &never));
        // Another publisher's app of that ID is given nothing.
        let mut said = Vec::new();
        list.add_to(&mut said, &installed("org.example.browser", 2));
        assert!(said.is_empty());
    }

    #[test]
    fn the_list_gives_nothing_that_each_person_is_to_be_warned_of() {
        for (allows, why) in [
            ("\"files.home\" = []", "files.home"),
            ("\"files.everything\" = []", "no permission"),
            ("\"files.folder\" = [\"downloads\"]", "downloads"),
        ] {
            let said = list(allows).err().unwrap();
            assert!(said.contains(why), "{said}");
        }
    }
}
