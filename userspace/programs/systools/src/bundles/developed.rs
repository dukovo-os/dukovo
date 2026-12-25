// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps that run from their developers' folders (ADR 1244), and the
//! keys of a person's other computers that may sign such a folder (ADR
//! 1252): what bundled(8) keeps of them, in two files of its state.
//!
//! - [`APPS`] has a line for each app a person runs from a folder: its ID,
//!   which ends in `.dev`, the folder, the key and the list of files it was
//!   last checked with, its version and when it last ran.
//! - [`KEYS`] has a line for each key a person added, with the name of the
//!   computer it came from. The person's own developer key is not one of
//!   them: the registry has that ([`super::registry::DEVELOPER_KEYS`]), and
//!   it installs, which no key of this list does.
//!
//! They are apart from the registry's files, so that nothing that installs,
//! updates, holds or removes a bundle ever meets an app or a key that is not
//! installed or trusted as those are: what is joined is joined by name, in
//! bundled's `develop`. Each is read strictly, as the registry's are, and
//! holds no more than [`APPS_MAX`] apps and [`KEYS_MAX`] keys of a person's.
//!
//! [`folder`] is the check of such a folder, which bundled and an app's
//! runner both make, and [`opened`] what the runner opens. [`asks`] is what
//! their developer asks of such an app, and nobody of another.

pub mod asks;
pub mod folder;
pub mod opened;

use super::minisign::PublicKey;
use super::registry::{Installed, Place, checked_full_id, checked_hex, fields, lines, number};

/// The apps that run from folders.
pub const APPS: &str = "developed";
/// The keys people added.
pub const KEYS: &str = "develop-keys";

/// The most apps one person runs from folders: more than anybody works on
/// at once, and few enough that a list of them stays short.
pub const APPS_MAX: usize = 64;
/// The most keys one person adds: one for each computer they develop on,
/// which are fewer.
pub const KEYS_MAX: usize = 16;
/// The most characters of the name of a computer a key came from: a host's
/// name has at most 63.
pub const FROM_MAX: usize = 64;
/// What is said of a key that came with no name.
pub const FROM_UNNAMED: &str = "another computer";

/// Checks the name of the computer a key came from, which a notification
/// and a list show: a line of 1 to [`FROM_MAX`] characters with no control
/// character, and none that changes how the text around it is laid out.
///
/// # Errors
///
/// When `name` is none.
pub fn check_from(name: &str) -> Result<(), String> {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
            || matches!(c, '\u{2060}'..='\u{206f}' | '\u{61c}' | '\u{feff}')
    };
    let fits = (1..=FROM_MAX).contains(&name.chars().count());
    if !fits || name.trim() != name || name.chars().any(hidden) {
        return Err(format!(
            "{name:?} is not the name of a computer: 1 to {FROM_MAX} characters on one line"
        ));
    }
    Ok(())
}

/// An app a person runs from a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Developed {
    /// The app as an installed one has it, so that what finds a person's app
    /// finds this one: it is in that person's place, its ID ends in `.dev`,
    /// and its list is the one last checked, `when` it last ran.
    pub app: Installed,
    /// The folder.
    pub path: String,
}

impl Developed {
    /// The account it runs for.
    pub fn uid(&self) -> u32 {
        match self.app.place {
            Place::User(uid) => uid,
            // No line of the file says so.
            Place::Everyone => 0,
        }
    }
}

/// A key that may sign the folder of an app a person runs, and nothing
/// that installs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedKey {
    /// Whose folders.
    pub uid: u32,
    pub key: PublicKey,
    /// The name of the computer it came from.
    pub from: String,
    /// When, in seconds since 1970.
    pub when: u64,
}

/// What bundled keeps of the apps that run from folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Developing {
    pub apps: Vec<Developed>,
    pub keys: Vec<AddedKey>,
}

/// Fails if a person has more than `max` of `all`, or one of them twice.
fn check_each<T, K: Ord>(
    name: &str,
    all: &[T],
    max: usize,
    of: impl Fn(&T) -> (u32, K),
) -> Result<(), String> {
    let mut kept = std::collections::BTreeMap::<u32, std::collections::BTreeSet<K>>::new();
    for one in all {
        let (uid, key) = of(one);
        let theirs = kept.entry(uid).or_default();
        if !theirs.insert(key) {
            return Err(format!("{name}: one is there twice for user {uid}"));
        }
        if theirs.len() > max {
            return Err(format!("{name}: user {uid} has more than {max}"));
        }
    }
    Ok(())
}

impl Developing {
    /// The apps the text of [`APPS`] lists.
    ///
    /// # Errors
    ///
    /// For a line that does not read, an app that is there twice, and more
    /// of a person's than [`APPS_MAX`].
    pub fn read_apps(text: &str) -> Result<Vec<Developed>, String> {
        let apps = lines(APPS, text, |line| {
            let [uid, id, version, key, list, when, path] = fields(line)?;
            folder::check_path(path)?;
            Ok(Developed {
                app: Installed {
                    place: Place::User(number(uid)?),
                    id: checked_full_id(id)?,
                    version: version.into(),
                    key: PublicKey::decode(key)?,
                    list: checked_hex(list)?,
                    when: number(when)?,
                },
                path: path.into(),
            })
        })?;
        check_each(APPS, &apps, APPS_MAX, |one| (one.uid(), one.app.id.clone()))?;
        Ok(apps)
    }

    /// The keys the text of [`KEYS`] lists.
    ///
    /// # Errors
    ///
    /// As [`Developing::read_apps`], with [`KEYS_MAX`].
    pub fn read_keys(text: &str) -> Result<Vec<AddedKey>, String> {
        let keys = lines(KEYS, text, |line| {
            let [uid, key, when, from] = fields(line)?;
            check_from(from)?;
            Ok(AddedKey {
                uid: number(uid)?,
                key: PublicKey::decode(key)?,
                from: from.into(),
                when: number(when)?,
            })
        })?;
        check_each(KEYS, &keys, KEYS_MAX, |one| (one.uid, one.key.encoded()))?;
        Ok(keys)
    }

    /// The text of [`APPS`], sorted.
    pub fn apps_text(&self) -> String {
        let line = |one: &Developed| {
            let Installed { id, version, key, list, when, .. } = &one.app;
            let (uid, key) = (one.uid(), key.encoded());
            format!("{uid}\t{id}\t{version}\t{key}\t{list}\t{when}\t{}\n", one.path)
        };
        let mut all: Vec<String> = self.apps.iter().map(line).collect();
        all.sort();
        all.concat()
    }

    /// The text of [`KEYS`], sorted.
    pub fn keys_text(&self) -> String {
        let line = |one: &AddedKey| {
            format!("{}\t{}\t{}\t{}\n", one.uid, one.key.encoded(), one.when, one.from)
        };
        let mut all: Vec<String> = self.keys.iter().map(line).collect();
        all.sort();
        all.concat()
    }

    /// The app `id` that `uid` runs from a folder.
    pub fn app(&self, uid: u32, id: &str) -> Option<&Developed> {
        self.apps_of(uid).find(|one| one.app.id == id)
    }

    /// The apps `uid` runs from folders.
    pub fn apps_of(&self, uid: u32) -> impl Iterator<Item = &Developed> {
        self.apps.iter().filter(move |one| one.uid() == uid)
    }

    /// The keys `uid` added.
    pub fn keys_of(&self, uid: u32) -> impl Iterator<Item = &AddedKey> {
        self.keys.iter().filter(move |one| one.uid == uid)
    }

    /// Keeps `developed` in place of what was kept of the same app.
    ///
    /// # Errors
    ///
    /// When its person has [`APPS_MAX`] others.
    pub fn record(&mut self, developed: Developed) -> Result<(), String> {
        let (uid, id) = (developed.uid(), developed.app.id.clone());
        if self.app(uid, &id).is_none() && self.apps_of(uid).count() >= APPS_MAX {
            return Err(format!(
                "you run {APPS_MAX} apps from folders, the most there may be: `bundle list` shows \
                 them, and `bundle remove ID` removes one and leaves its folder"
            ));
        }
        self.forget(uid, &id);
        self.apps.push(developed);
        Ok(())
    }

    /// Forgets the app `id` of `uid`'s: it, if there was one.
    pub fn forget(&mut self, uid: u32, id: &str) -> Option<Developed> {
        let at = self.apps.iter().position(|one| one.uid() == uid && one.app.id == id)?;
        Some(self.apps.remove(at))
    }

    /// Keeps `key`, under its new name if it was kept already. Whether it is
    /// a new one.
    ///
    /// # Errors
    ///
    /// When its person has [`KEYS_MAX`] others.
    pub fn add_key(&mut self, key: AddedKey) -> Result<bool, String> {
        let theirs = |one: &AddedKey| one.uid == key.uid && one.key == key.key;
        if let Some(kept) = self.keys.iter_mut().find(|one| theirs(one)) {
            kept.from = key.from;
            return Ok(false);
        }
        if self.keys_of(key.uid).count() >= KEYS_MAX {
            return Err(format!(
                "you added {KEYS_MAX} keys, the most there may be: `bundle develop --keys` shows \
                 them, and `bundle develop --remove-key KEY` removes one"
            ));
        }
        self.keys.push(key);
        Ok(true)
    }

    /// Forgets `key` of `uid`'s: it, if there was one.
    pub fn remove_key(&mut self, uid: u32, key: &PublicKey) -> Option<AddedKey> {
        let at = self.keys.iter().position(|one| one.uid == uid && one.key == *key)?;
        Some(self.keys.remove(at))
    }

    /// Forgets the apps and keys of the account `uid`, which goes. Whether
    /// there were any.
    pub fn forget_person(&mut self, uid: u32) -> bool {
        let before = (self.apps.len(), self.keys.len());
        self.apps.retain(|one| one.uid() != uid);
        self.keys.retain(|one| one.uid != uid);
        before != (self.apps.len(), self.keys.len())
    }
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests {
    use super::testing::key;
    use super::*;

    fn developed(uid: u32, id: &str) -> Developed {
        Developed {
            app: Installed {
                place: Place::User(uid),
                id: id.into(),
                version: "1.2.0".into(),
                key: key(1).public(),
                list: "ab".repeat(32),
                when: 7,
            },
            path: "/users/alex/a folder/notes".into(),
        }
    }

    fn added(uid: u32, seed: u8, from: &str) -> AddedKey {
        AddedKey { uid, key: key(seed).public(), from: from.into(), when: 9 }
    }

    #[test]
    fn what_is_kept_reads_back_and_a_file_that_is_not_there_is_empty() {
        let mut kept = Developing::default();
        kept.record(developed(1000, "org.example.notes.dev")).unwrap();
        kept.record(developed(1001, "org.example.notes.dev")).unwrap();
        kept.record(developed(1000, "org.example.lang.dev@3")).unwrap();
        assert!(kept.add_key(added(1000, 2, "Alex's laptop")).unwrap());
        let read = Developing {
            apps: Developing::read_apps(&kept.apps_text()).unwrap(),
            keys: Developing::read_keys(&kept.keys_text()).unwrap(),
        };
        assert_eq!(read.apps_text(), kept.apps_text());
        assert_eq!(read.keys, kept.keys);
        assert_eq!(read.app(1000, "org.example.lang.dev@3").unwrap().path, kept.apps[0].path);
        assert!(Developing::read_apps("").unwrap().is_empty());
        assert!(Developing::read_keys("").unwrap().is_empty());
    }

    #[test]
    fn an_app_that_runs_again_is_kept_once() {
        let mut kept = Developing::default();
        kept.record(developed(1000, "org.example.notes.dev")).unwrap();
        let mut again = developed(1000, "org.example.notes.dev");
        (again.path, again.app.when) = ("/users/alex/notes".into(), 8);
        kept.record(again.clone()).unwrap();
        assert_eq!(kept.apps, [again]);
        assert!(kept.forget(1001, "org.example.notes.dev").is_none(), "another person's");
        assert!(kept.forget(1000, "org.example.notes.dev").is_some());
        assert!(kept.apps.is_empty());
    }

    #[test]
    fn a_person_has_so_many_apps_and_keys_and_no_more() {
        let mut kept = Developing::default();
        for number in 0..APPS_MAX {
            kept.record(developed(1000, &format!("org.example.app{number}.dev"))).unwrap();
        }
        let refused = kept.record(developed(1000, "org.example.more.dev")).unwrap_err();
        assert!(refused.contains("bundle remove"), "{refused}");
        kept.record(developed(1000, "org.example.app0.dev")).unwrap();
        kept.record(developed(1001, "org.example.more.dev")).unwrap();
        for seed in 0..KEYS_MAX {
            kept.add_key(added(1000, 1 + seed as u8, "a computer")).unwrap();
        }
        let refused = kept.add_key(added(1000, 200, "one more")).unwrap_err();
        assert!(refused.contains("--remove-key"), "{refused}");
        kept.add_key(added(1001, 200, "one more")).unwrap();

        // Nor does a file that says otherwise read.
        let more = |text: String, line: String| text + &line;
        let apps = Developing { apps: vec![developed(1000, "org.example.more.dev")], keys: vec![] };
        let why = Developing::read_apps(&more(kept.apps_text(), apps.apps_text())).unwrap_err();
        assert!(why.contains("more than 64"), "{why}");
        let keys = Developing { apps: vec![], keys: vec![added(1000, 200, "one more")] };
        let why = Developing::read_keys(&more(kept.keys_text(), keys.keys_text())).unwrap_err();
        assert!(why.contains("more than 16"), "{why}");
    }

    #[test]
    fn a_key_added_again_keeps_its_time_and_takes_the_new_name() {
        let mut kept = Developing::default();
        assert!(kept.add_key(added(1000, 2, "laptop")).unwrap());
        assert!(!kept.add_key(AddedKey { when: 50, ..added(1000, 2, "desk") }).unwrap());
        assert_eq!(kept.keys, [added(1000, 2, "desk")]);
        assert!(kept.remove_key(1001, &key(2).public()).is_none(), "another person's");
        assert!(kept.remove_key(1000, &key(2).public()).is_some());
        assert!(kept.keys.is_empty());
    }

    #[test]
    fn a_damaged_file_does_not_read() {
        let whole = Developing {
            apps: vec![developed(1000, "org.example.notes.dev")],
            keys: vec![added(1000, 2, "laptop")],
        };
        let (apps, keys) = (whole.apps_text(), whole.keys_text());
        for bad in [
            apps.trim_end().to_string(),
            apps.replace("1000", "one"),
            apps.replace("org.example.notes.dev", "no ID"),
            apps.replace("/users/alex/a folder/notes", "/users/alex/../root"),
            apps.replace("/users/alex/a folder/notes", "notes"),
            apps.replace("abab", "xxxx"),
            format!("{apps}{apps}"),
            "\0\0\0\n".into(),
        ] {
            assert!(Developing::read_apps(&bad).is_err(), "{bad:?}");
        }
        for bad in [
            keys.trim_end().to_string(),
            keys.replace("RW", "XX"),
            keys.replace("laptop", " "),
            keys.replace("laptop", "lap\u{202e}top"),
            format!("{keys}{keys}"),
        ] {
            assert!(Developing::read_keys(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_computer_s_name_is_a_short_line_that_shows_as_it_is() {
        for name in ["laptop", "Alex's laptop", "büro-2", &"n".repeat(FROM_MAX)] {
            assert_eq!(check_from(name), Ok(()), "{name}");
        }
        let long = "n".repeat(FROM_MAX + 1);
        for name in ["", " ", "a\tb", "a\nb", "a\u{1b}[2J", "a\u{202e}b", " a", &long] {
            assert!(check_from(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn what_goes_with_a_person_is_theirs_alone() {
        let mut kept = Developing::default();
        kept.record(developed(1000, "org.example.notes.dev")).unwrap();
        kept.record(developed(1001, "org.example.notes.dev")).unwrap();
        kept.add_key(added(1000, 2, "laptop")).unwrap();
        assert!(kept.forget_person(1000));
        assert!(!kept.forget_person(1000));
        assert_eq!((kept.apps.len(), kept.keys.len()), (1, 0));
    }
}
