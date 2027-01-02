// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The launchers that apps add while they run (ADR 1408), such as a
//! browser's for each web app: kept here for each person, beside what the
//! app's manifest declares.
//!
//! No app asks bundled for one. It asks the window server, which puts it to
//! the person on a card and asks bundled as the person ([`add`]). A launcher
//! that was added says what it is called and how it looks, and never what it
//! runs: a start of it runs the program that `entries.added_launchers` of
//! the app's manifest names, in the app's own sandbox, with the launcher's
//! ID in its arguments.
//!
//! What a person's apps added is in `FOLDER/UID`: the file [`LIST`], a line
//! for each, and its picture, a PNG named by its hash. It goes with the
//! app's data: an app that is removed and comes back finds its launchers
//! again, unless its data was removed with it. When one is missing from the
//! menus, `log bundled` says why its list was set aside.
//!
//! One that the person removes is out of the menus at once, and stays in the
//! list as removed until the window server told the app ([`told`]), which
//! may run only days later: an app that had to guess from what is missing
//! would forget all it has after its person moved to a new computer.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use launchers::Launcher;
use launchers::added::{OF_APP_MAX, OF_PERSON_MAX, PICTURE_MAX};
use manifest::bundle::launchers::{SUMMARY_MAX, check_added_id, check_name as check_launcher_name};

use super::{Place, Shared, installed_for, menus, stopped_refusal, with_manifest, write_whole};
use crate::bundles::sums;
use crate::util::{self, Fail};

/// Where each person's are, in a folder named by their number.
const FOLDER: &str = "/system/state/bundled/added";

/// The file in a person's folder that lists them.
const LIST: &str = "list";

/// What the list has in place of a picture for one that was removed.
const REMOVED: &str = "removed";

/// How every PNG begins.
const PNG: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

/// A launcher that an app added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct One {
    /// The app's full ID.
    bundle: String,
    /// The launcher's ID in the app.
    id: String,
    name: String,
    /// What the app says it is, in one line.
    summary: String,
    /// The file of its picture; none for one that was removed, until the app
    /// was told.
    picture: Option<String>,
}

/// What bundled keeps of them.
pub(super) struct Added {
    folder: PathBuf,
    people: Mutex<BTreeMap<u32, Vec<One>>>,
}

impl Default for Added {
    fn default() -> Added {
        // Each test keeps what it writes apart from every other's, and from
        // the computer's.
        let folder = if cfg!(test) { super::state("added") } else { FOLDER.to_owned() };
        Added { folder: folder.into(), people: Mutex::default() }
    }
}

impl One {
    fn is(&self, bundle: &str, id: &str) -> bool {
        self.bundle == bundle && self.id == id
    }

    fn line(&self) -> String {
        let One { bundle, id, name, summary, picture } = self;
        let picture = picture.as_deref().unwrap_or(REMOVED);
        format!("{bundle}\t{id}\t{name}\t{summary}\t{picture}\n")
    }

    fn read(line: &str) -> Result<One, String> {
        let fields: Vec<&str> = line.split('\t').collect();
        let [bundle, id, name, summary, picture] = fields[..] else {
            return Err("a line with another number of fields".into());
        };
        manifest::bundle::check_full_id(bundle)?;
        check(id, name, summary)?;
        let hash = picture.strip_suffix(".png").filter(|hash| hash.len() == 64);
        let named = hash.is_some_and(|hash| hash.bytes().all(|b| b.is_ascii_hexdigit()));
        if !named && picture != REMOVED {
            return Err(format!("`{}` is no picture's name", picture.escape_debug()));
        }
        let picture = named.then(|| picture.to_owned());
        let [bundle, id, name, summary] = [bundle, id, name, summary].map(str::to_owned);
        Ok(One { bundle, id, name, summary, picture })
    }
}

/// Checks what an app says of a launcher.
fn check(id: &str, name: &str, summary: &str) -> Result<(), String> {
    check_added_id(id)?;
    check_launcher_name(name)?;
    if summary.chars().count() > SUMMARY_MAX || summary.chars().any(char::is_control) {
        return Err(format!("the words of an added launcher are a line of {SUMMARY_MAX} at most"));
    }
    Ok(())
}

impl Added {
    /// Reads what every person's apps added. A list that does not read is set
    /// aside as `list.bad`, and its person's apps have added none.
    ///
    /// # Errors
    ///
    /// When the folder is there and cannot be read.
    pub(super) fn read() -> Result<Added, Fail> {
        Added::default().read_people()
    }

    fn read_people(mut self) -> Result<Added, Fail> {
        let failed = |e| util::failed(&self.folder.display(), e);
        let entries = match fs::read_dir(&self.folder) {
            // The first launcher makes it.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(self),
            entries => entries.map_err(failed)?,
        };
        let mut people = BTreeMap::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(uid) = name.to_str().and_then(|name| name.parse::<u32>().ok()) else {
                continue;
            };
            let path = entry.path().join(LIST);
            let text = fs::read_to_string(&path).map_err(|e| e.to_string());
            match text.and_then(|text| text.lines().map(One::read).collect()) {
                Ok(all) => {
                    people.insert(uid, all);
                }
                Err(why) => {
                    eprintln!("bundled: {}: {why}; set aside as {LIST}.bad", path.display());
                    // A list that stays is read, and told of, again.
                    let _ = fs::rename(&path, path.with_extension("bad"));
                }
            }
        }
        self.people = Mutex::new(people);
        Ok(self)
    }

    fn people(&self) -> MutexGuard<'_, BTreeMap<u32, Vec<One>>> {
        self.people.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The launchers that the app `app` added for the account `uid`, as the
    /// menus show them: with what `of_app`, one that its manifest declares or
    /// would, says of the app itself.
    pub(super) fn launchers(&self, uid: u32, app: &str, of_app: &Launcher) -> Vec<Launcher> {
        let people = self.people();
        let all = people.get(&uid).map_or(&[][..], Vec::as_slice);
        let of_it = all.iter().filter(|one| one.bundle == app);
        let launcher = |one: &One| {
            Some(Launcher {
                id: format!("{app}/{}", one.id),
                name: one.name.clone(),
                summary: one.summary.clone(),
                icon: one.picture.clone()?,
                listed: true,
                // It is theirs, whoever installed the app.
                everyones: false,
                added: true,
                publisher: of_app.publisher.clone(),
                // The app's version says nothing of it.
                version: String::new(),
                developed: of_app.developed.clone(),
                ..Launcher::default()
            })
        };
        of_it.filter_map(launcher).collect()
    }

    /// The IDs of those of the app `app` that are gone for the account `uid`
    /// and that the app was not told of.
    pub(super) fn removed(&self, uid: u32, app: &str) -> Vec<String> {
        let people = self.people();
        let all = people.get(&uid).into_iter().flatten();
        let gone = all.filter(|one| one.bundle == app && one.picture.is_none());
        gone.map(|one| one.id.clone()).collect()
    }

    /// Keeps `one` for the account `uid`, with the picture `png`, in place of
    /// the one of its ID if there is one. Says whether anything changed.
    fn keep(&self, uid: u32, one: &One, png: &[u8]) -> Result<bool, String> {
        let mut people = self.people();
        let mut all = people.get(&uid).cloned().unwrap_or_default();
        if all.contains(one) {
            return Ok(false);
        }
        // One that was removed and is added again is no more to be told of.
        all.retain(|other| other.picture.is_some() || !other.is(&one.bundle, &one.id));
        if let Some(other) = all.iter_mut().find(|other| other.is(&one.bundle, &one.id)) {
            *other = one.clone();
        } else {
            let there = || all.iter().filter(|other| other.picture.is_some());
            let of_it = there().filter(|other| other.bundle == one.bundle).count();
            if of_it >= OF_APP_MAX || there().count() >= OF_PERSON_MAX {
                return Err(format!(
                    "{} adds no more launchers: an app has at most {OF_APP_MAX} of them, and all \
                     of a person's apps {OF_PERSON_MAX}",
                    one.bundle
                ));
            }
            all.push(one.clone());
        }
        let folder = self.folder.join(uid.to_string());
        let file = one.picture.as_ref().map(|picture| folder.join(picture));
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)
            .and_then(|()| file.map_or(Ok(()), |file| write_picture(&file, png)))
            .map_err(|e| format!("{}: {e}", folder.display()))?;
        self.write(uid, &all)?;
        people.insert(uid, all);
        Ok(true)
    }

    /// Takes the launcher `id` of `bundle` out of the menus of the account
    /// `uid`. Says whether it was there.
    ///
    /// # Errors
    ///
    /// When the list cannot be written: it stays.
    fn take_out(&self, uid: u32, bundle: &str, id: &str) -> Result<bool, String> {
        let mut people = self.people();
        let Some(all) = people.get_mut(&uid) else { return Ok(false) };
        let mut after = all.clone();
        let there = |one: &&mut One| one.is(bundle, id) && one.picture.is_some();
        let Some(one) = after.iter_mut().find(there) else { return Ok(false) };
        one.picture = None;
        self.write(uid, &after)?;
        *all = after;
        Ok(true)
    }

    /// Forgets those of the account `uid`, or of everyone with none, that
    /// `goes` says go. Says how many went.
    ///
    /// # Errors
    ///
    /// When a list cannot be written: its launchers stay.
    fn forget(&self, uid: Option<u32>, goes: impl Fn(&One) -> bool) -> Result<usize, String> {
        let mut people = self.people();
        let (mut went, mut done) = (0, Ok(()));
        for (who, all) in people.iter_mut().filter(|(who, _)| uid.is_none_or(|uid| uid == **who)) {
            let (gone, stays): (Vec<One>, Vec<One>) = all.iter().cloned().partition(&goes);
            if gone.is_empty() {
                continue;
            }
            match self.write(*who, &stays) {
                Ok(()) => {
                    *all = stays;
                    went += gone.len();
                }
                failed => done = done.and(failed),
            }
        }
        people.retain(|_, all| !all.is_empty());
        done.map(|()| went)
    }

    /// Forgets what the app `bundle` added for the account `uid`, or with
    /// none for everyone, as its data goes or another publisher has its ID.
    ///
    /// # Errors
    ///
    /// As [`Added::forget`].
    pub(super) fn forget_app(&self, uid: Option<u32>, bundle: &str) -> Result<(), String> {
        self.forget(uid, |one| one.bundle == bundle).map(|_| ())
    }

    /// Forgets all that the apps of the account `uid` added.
    ///
    /// # Errors
    ///
    /// When its folder cannot be removed.
    pub(super) fn forget_person(&self, uid: u32) -> Result<(), String> {
        self.people().remove(&uid);
        remove_folder(&self.folder.join(uid.to_string()))
    }

    /// Writes the list of the account `uid`, whole or not at all, and removes
    /// the pictures that none of `all` has. A person with none has no folder.
    fn write(&self, uid: u32, all: &[One]) -> Result<(), String> {
        let folder = self.folder.join(uid.to_string());
        if all.is_empty() {
            return remove_folder(&folder);
        }
        let text: String = all.iter().map(One::line).collect();
        write_whole(&folder.join(LIST).to_string_lossy(), &text, 0o600)?;
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let is_used = all.iter().flat_map(|one| &one.picture).any(|used| **used == *name);
            if !is_used && Path::new(&name).extension().is_some_and(|of| of == "png") {
                // One that stays takes room, and is tried again next time.
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }

    /// The picture `file` of the launcher `id` of `bundle`, which an app of
    /// the account `uid` added, open to read; none when there is no such one.
    ///
    /// # Errors
    ///
    /// When `file` is not its picture, or cannot be opened.
    pub(super) fn picture(
        &self,
        uid: u32,
        (bundle, id): (&str, &str),
        file: &str,
    ) -> Result<Option<OwnedFd>, String> {
        let people = self.people();
        let mut all = people.get(&uid).into_iter().flatten();
        let its = all.find(|one| one.is(bundle, id)).and_then(|one| one.picture.as_ref());
        let Some(picture) = its else { return Ok(None) };
        if picture != file {
            return Err(format!("{file} is not the icon of launcher {id}"));
        }
        let path = self.folder.join(uid.to_string()).join(file);
        let opened = File::open(path).map_err(|e| format!("{bundle}/{id}'s icon {file}: {e}"))?;
        Ok(Some(opened.into()))
    }
}

/// Writes the picture `png` at `path`, which its hash names: one that is
/// there is the same.
fn write_picture(path: &Path, png: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut file =
        fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    file.write_all(png)?;
    file.sync_all()?;
    fs::rename(&new, path)
}

fn remove_folder(folder: &Path) -> Result<(), String> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("{}: {e}", folder.display())),
        _ => Ok(()),
    }
}

/// The app and the launcher in the app that `id` names.
fn parts(id: &str) -> Result<(&str, &str), String> {
    id.split_once('/').ok_or_else(|| format!("{id} is no launcher of an app's"))
}

/// `launcher-add`: keeps the launcher `id`, called `name` and with the words
/// `summary`, for the account `asker`, with the PNG that `picture` is open
/// at. One that is there is changed.
///
/// # Errors
///
/// When the app is not there, may add none or declares one of that ID, when a
/// text or the picture is none, and when it or the person has as many as may
/// be.
pub(super) fn add(
    shared: &Shared,
    asker: u32,
    id: &str,
    (name, summary): (&str, &str),
    picture: &File,
) -> Result<String, String> {
    let (bundle, word) = parts(id)?;
    check(word, name, summary)?;
    let (installed, manifest) = with_manifest(shared, asker, bundle)?;
    if let Some(why) = stopped_refusal(&shared.lock(), &installed) {
        return Err(why);
    }
    if manifest.added_launchers().is_none() {
        return Err(format!("{bundle} adds no launchers: its manifest has no added_launchers"));
    }
    if manifest.launchers().iter().any(|launcher| launcher.id.0 == word) {
        return Err(format!("{id} is a launcher of {bundle}'s own"));
    }
    let mut png = Vec::new();
    picture.take(PICTURE_MAX + 1).read_to_end(&mut png).map_err(|e| format!("its picture: {e}"))?;
    if png.len() as u64 > PICTURE_MAX || !png.starts_with(&PNG) {
        return Err(format!("its picture is no PNG of at most {} KiB", PICTURE_MAX / 1024));
    }
    let one = One {
        bundle: bundle.into(),
        id: word.into(),
        name: name.into(),
        summary: summary.into(),
        picture: Some(format!("{}.png", sums::hex(&sums::sha256(&png)))),
    };
    if shared.added.keep(asker, &one, &png)? {
        menus::changed(shared, Place::User(asker));
    }
    Ok(format!("added the launcher {id}"))
}

/// `launcher-remove`: takes the launcher `id`, which an app of the account
/// `asker` added, out of their menus. The app hears of it from the window
/// server. One that is gone and that the app was not told of is so already.
///
/// # Errors
///
/// When no app added it, or the list cannot be written.
pub(super) fn remove(shared: &Shared, asker: u32, id: &str) -> Result<String, String> {
    let (bundle, word) = parts(id)?;
    if !shared.added.take_out(asker, bundle, word)? {
        if shared.added.removed(asker, bundle).iter().any(|gone| gone == word) {
            return Ok(format!("the launcher {id} is gone already"));
        }
        // A launcher of the manifest's goes with its app alone.
        return Err(match installed_for(shared, asker, bundle) {
            Ok(_) => format!("{bundle} added no launcher {word}"),
            Err(why) => why,
        });
    }
    menus::changed(shared, Place::User(asker));
    Ok(format!("removed the launcher {id}"))
}

/// `launcher-told`: the app knows that its launcher `id` is gone, and the
/// list says it no more. Of one that is not gone it changes nothing.
///
/// # Errors
///
/// When the list cannot be written.
pub(super) fn told(shared: &Shared, asker: u32, id: &str) -> Result<String, String> {
    let (bundle, word) = parts(id)?;
    let gone = |one: &One| one.is(bundle, word) && one.picture.is_none();
    if shared.added.forget(Some(asker), gone)? > 0 {
        menus::changed(shared, Place::User(asker));
    }
    Ok(format!("the app knows that {id} is gone"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test, which goes with it.
    struct Kept(Added);

    impl Kept {
        fn new(name: &str) -> Kept {
            let folder = std::env::temp_dir().join(format!("added-{}-{name}", std::process::id()));
            // One that an earlier run of the same number left.
            let _ = fs::remove_dir_all(&folder);
            Kept(Added { folder, people: Mutex::default() })
        }

        /// What is read of the folder again.
        fn again(&self) -> Added {
            let same = Added { folder: self.0.folder.clone(), people: Mutex::default() };
            same.read_people().unwrap_or_else(|_| panic!("the folder does not read"))
        }

        /// The names of the files of the account 1000.
        fn files(&self) -> Vec<String> {
            let entries = fs::read_dir(self.0.folder.join("1000")).into_iter().flatten();
            let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
            let mut names: Vec<String> = names.collect();
            names.sort();
            names
        }
    }

    impl Drop for Kept {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.folder);
        }
    }

    fn png(of: u8) -> Vec<u8> {
        [&PNG[..], &[of]].concat()
    }

    fn one(bundle: &str, id: &str, name: &str, picture: u8) -> One {
        One {
            bundle: bundle.into(),
            id: id.into(),
            name: name.into(),
            summary: format!("{id}.example.org"),
            picture: Some(format!("{}.png", sums::hex(&sums::sha256(&png(picture))))),
        }
    }

    const BROWSER: &str = "org.example.browser";

    /// The IDs of what the browser of the account `uid` added.
    fn ids(added: &Added, uid: u32) -> Vec<String> {
        let of_app = Launcher { publisher: "Example".into(), ..Launcher::default() };
        added.launchers(uid, BROWSER, &of_app).into_iter().map(|l| l.id).collect()
    }

    #[test]
    fn a_launcher_that_was_added_is_the_persons_and_is_there_after_a_new_start() {
        let kept = Kept::new("again");
        assert!(ids(&kept.again(), 1000).is_empty(), "no folder is no launcher");
        assert_eq!(kept.0.keep(1000, &one(BROWSER, "maps", "Maps", 1), &png(1)), Ok(true));
        for added in [&kept.0, &kept.again()] {
            let of_app = Launcher {
                publisher: "Example".into(),
                version: "2.0".into(),
                everyones: true,
                adds: true,
                ..Launcher::default()
            };
            let all = added.launchers(1000, BROWSER, &of_app);
            let [maps] = all.as_slice() else { panic!("{all:?}") };
            assert_eq!(maps.id, "org.example.browser/maps");
            assert_eq!((maps.name.as_str(), maps.summary.as_str()), ("Maps", "maps.example.org"));
            assert_eq!((maps.publisher.as_str(), maps.version.as_str()), ("Example", ""));
            assert!(maps.added && maps.listed && !maps.everyones && !maps.adds);
            let mut bytes = Vec::new();
            let opened = added.picture(1000, (BROWSER, "maps"), &maps.icon).unwrap().unwrap();
            File::from(opened).read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, png(1));
            // Another's are not given, nor another file of theirs.
            assert!(added.picture(1001, (BROWSER, "maps"), &maps.icon).unwrap().is_none());
            assert!(added.picture(1000, (BROWSER, "maps"), LIST).is_err());
            assert!(ids(added, 1001).is_empty());
        }
    }

    #[test]
    fn a_launcher_added_again_is_changed_and_its_old_picture_goes() {
        let kept = Kept::new("changed");
        let keep = |one: One, picture| kept.0.keep(1000, &one, &png(picture));
        assert_eq!(keep(one(BROWSER, "maps", "Maps", 1), 1), Ok(true));
        assert_eq!(keep(one(BROWSER, "maps", "Maps", 1), 1), Ok(false));
        assert_eq!(keep(one(BROWSER, "mail", "Mail", 1), 1), Ok(true));
        assert_eq!(kept.files().len(), 2, "two of one picture have one file");
        assert_eq!(keep(one(BROWSER, "maps", "New maps", 2), 2), Ok(true));
        assert_eq!(kept.files().len(), 3);
        assert_eq!(keep(one(BROWSER, "mail", "Mail", 2), 2), Ok(true));
        assert_eq!(kept.files().len(), 2);
        assert_eq!(ids(&kept.0, 1000), ["org.example.browser/maps", "org.example.browser/mail"]);
    }

    #[test]
    fn what_an_app_added_goes_alone_with_its_app_and_with_its_person() {
        let kept = Kept::new("goes");
        for uid in [1000, 1001] {
            for bundle in [BROWSER, "org.example.other"] {
                for id in ["maps", "mail"] {
                    kept.0.keep(uid, &one(bundle, id, "A", 1), &png(1)).unwrap();
                }
            }
        }
        assert_eq!(kept.0.forget(Some(1000), |one| one.is(BROWSER, "maps")), Ok(1));
        assert_eq!(kept.0.forget(Some(1000), |one| one.is(BROWSER, "maps")), Ok(0));
        assert_eq!(ids(&kept.again(), 1000), ["org.example.browser/mail"]);
        assert_eq!(ids(&kept.again(), 1001).len(), 2, "another person's stay");
        kept.0.forget_app(None, BROWSER).unwrap();
        assert!(ids(&kept.again(), 1000).is_empty() && ids(&kept.again(), 1001).is_empty());
        kept.0.forget_app(Some(1000), "org.example.other").unwrap();
        assert!(!kept.0.folder.join("1000").exists(), "nothing is left of one with none");
        kept.0.forget_person(1001).unwrap();
        assert!(!kept.0.folder.join("1001").exists() && kept.again().people().is_empty());
    }

    #[test]
    fn an_app_and_a_person_have_so_many_and_no_more() {
        let kept = Kept::new("many");
        let keep = |bundle: &str, n: usize| {
            kept.0.keep(1000, &one(bundle, &format!("a{n}"), "A", 1), &png(1))
        };
        for n in 0..OF_APP_MAX {
            assert_eq!(keep(BROWSER, n), Ok(true));
        }
        assert!(keep(BROWSER, OF_APP_MAX).is_err());
        let changed = || kept.0.keep(1000, &one(BROWSER, "a0", "B", 1), &png(1));
        assert_eq!(changed(), Ok(true), "one that is there may still change");
        for n in OF_APP_MAX..OF_PERSON_MAX {
            assert_eq!(keep("org.example.other", n), Ok(true));
        }
        assert!(keep("org.example.third", 0).is_err());
        // One that is gone takes no place.
        assert_eq!(kept.0.take_out(1000, BROWSER, "a0"), Ok(true));
        assert_eq!(keep("org.example.third", 0), Ok(true));
    }

    #[test]
    fn one_that_the_person_removed_is_said_to_be_gone_until_its_app_was_told() {
        let kept = Kept::new("gone");
        for id in ["maps", "mail"] {
            kept.0.keep(1000, &one(BROWSER, id, "A", 1), &png(1)).unwrap();
        }
        assert_eq!(kept.0.take_out(1000, BROWSER, "maps"), Ok(true));
        assert_eq!(kept.0.take_out(1000, BROWSER, "maps"), Ok(false), "it went once");
        assert_eq!(kept.0.take_out(1001, BROWSER, "maps"), Ok(false));
        for added in [&kept.0, &kept.again()] {
            assert_eq!(ids(added, 1000), ["org.example.browser/mail"]);
            assert_eq!(added.removed(1000, BROWSER), ["maps"]);
            assert!(added.removed(1000, "org.example.other").is_empty());
            let file = one(BROWSER, "maps", "A", 1).picture.unwrap();
            assert!(added.picture(1000, (BROWSER, "maps"), &file).unwrap().is_none());
        }
        // Added again, it is there, and nobody is told.
        assert_eq!(kept.0.keep(1000, &one(BROWSER, "maps", "A", 1), &png(1)), Ok(true));
        assert!(kept.0.removed(1000, BROWSER).is_empty() && ids(&kept.0, 1000).len() == 2);
        // The last one leaves its list for as long as the app is to be told.
        for id in ["maps", "mail"] {
            assert_eq!(kept.0.take_out(1000, BROWSER, id), Ok(true));
        }
        assert_eq!(kept.files(), [LIST]);
        assert_eq!(kept.0.forget(Some(1000), |one| one.picture.is_none()), Ok(2));
        assert!(!kept.0.folder.join("1000").exists());
    }

    #[test]
    fn one_that_is_gone_already_is_removed_and_one_that_was_never_there_is_not() {
        let kept = Kept::new("already");
        kept.0.keep(1000, &one(BROWSER, "maps", "Maps", 1), &png(1)).unwrap();
        let shared = Shared { added: kept.again(), ..Shared::empty() };
        let removed = |id: &str| remove(&shared, 1000, &format!("{BROWSER}/{id}"));
        // The person removes it as its app does.
        assert!(removed("maps").is_ok() && removed("maps").is_ok());
        assert!(removed("mail").is_err());
        // Once the app knows, it is as if it never was.
        told(&shared, 1000, &format!("{BROWSER}/maps")).unwrap();
        assert!(removed("maps").is_err());
    }

    #[test]
    fn a_list_that_does_not_read_is_set_aside_and_so_is_no_ones_else() {
        let kept = Kept::new("bad");
        for uid in [1000, 1001] {
            kept.0.keep(uid, &one(BROWSER, "maps", "Maps", 1), &png(1)).unwrap();
        }
        let hash = "a".repeat(64);
        for bad in [
            "org.example.browser\tmaps\tMaps\n".to_owned(),
            format!("org.example.browser\t../x\tMaps\t\t{hash}.png\n"),
            format!("org.example.browser\tmaps\t\t\t{hash}.png\n"),
            "org.example.browser\tmaps\tMaps\t\t../../shadow.png\n".to_owned(),
        ] {
            fs::write(kept.0.folder.join("1000").join(LIST), &bad).unwrap();
            let again = kept.again();
            assert!(ids(&again, 1000).is_empty() && ids(&again, 1001).len() == 1, "{bad}");
            assert!(kept.files().contains(&"list.bad".to_owned()));
        }
    }

    #[test]
    fn what_an_app_says_of_a_launcher_is_one_line_that_shows() {
        assert_eq!(check("maps", "Maps", "maps.example.org"), Ok(()));
        assert_eq!(check("maps", "Maps", ""), Ok(()));
        for (id, name, summary) in [
            ("Maps", "Maps", ""),
            ("maps", "", ""),
            ("maps", "Ma\tps", ""),
            ("maps", "Ma\u{200b}ps", ""),
            ("maps", &"m".repeat(41), ""),
            ("maps", "Maps", "a\nb"),
            ("maps", "Maps", "a\tb"),
            ("maps", "Maps", &"m".repeat(SUMMARY_MAX + 1)),
        ] {
            assert!(check(id, name, summary).is_err(), "{id:?} {name:?} {summary:?}");
        }
    }
}
