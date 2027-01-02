// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd writes down of the files in the hands of apps, so that an app
//! that comes back finds them: a file for each app in `handed`, one in
//! `drafts` for what it never saved, and `recent.json`, in docd's folder in
//! the person's home.
//!
//! Only programs outside a sandbox can write there, and those have the
//! person's files anyway: no folder that is handed to an app shows it
//! (`documents`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use file_work::apps::Recent;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::desk::Conn;
use crate::drafts::{self, Drafts};
use crate::hands::{Hands, Has};
use crate::recent::Recents;
use crate::report::report;
use crate::who::AppKey;

/// The longest name of a file here: some drives take no longer ones.
const NAME_MAX: usize = 250;

/// What is to be written down again.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Changed {
    /// The list of this app.
    Hands(AppKey),
    /// The drafts of this app.
    Drafts(AppKey),
    /// The files used lately.
    Recent,
    /// Nothing: files were taken back from the app with this ID, and this
    /// request is told once that is written down.
    TakenBack {
        /// The ID.
        app: String,
        /// The request.
        asker: Asker,
    },
    /// Nothing more: docd ends.
    End,
}

/// A request, by its connection and its number there.
pub type Asker = (Conn, u32);

/// What is told of what was written down.
#[derive(Debug)]
pub enum Wrote {
    /// The files used lately are others.
    Recent,
    /// What was taken back from an app is out of its list on the disk too, or
    /// why it is not.
    TakenBack {
        /// The request to tell.
        asker: Asker,
        /// What came of it.
        done: io::Result<()>,
    },
}

/// The file of an app.
#[derive(Debug, Serialize, Deserialize)]
struct Down<T> {
    app: String,
    key: String,
    has: T,
}

/// Docd's folder.
#[derive(Clone, Debug)]
pub struct Kept(PathBuf);

impl Kept {
    /// What is kept in `folder`, which need not be there.
    #[must_use]
    pub fn at(folder: PathBuf) -> Kept {
        Kept(folder)
    }

    fn handed(&self) -> PathBuf {
        self.0.join("handed")
    }

    fn drafts_of_apps(&self) -> PathBuf {
        self.0.join("drafts")
    }

    fn recent_file(&self) -> PathBuf {
        self.0.join("recent.json")
    }

    /// What the apps have. A file that makes no sense counts for nothing.
    #[must_use]
    pub fn hands(&self) -> BTreeMap<AppKey, Has> {
        of_apps(&self.handed())
    }

    /// What the apps never saved, likewise.
    #[must_use]
    pub fn drafts(&self) -> BTreeMap<AppKey, drafts::Has> {
        of_apps(&self.drafts_of_apps())
    }

    /// The files used lately.
    #[must_use]
    pub fn recent(&self) -> Vec<Recent> {
        let text = fs::read(self.recent_file()).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    /// Writes down what `changed` says, until it says that docd ends, and has
    /// `tells` say what is to be told of it.
    pub fn write_down(
        &self,
        hands: &Hands,
        drafts: &Drafts,
        recents: &Recents,
        changed: &Receiver<Changed>,
        tells: impl Fn(Wrote),
    ) {
        // The apps whose lists on the disk are not as they are here.
        let mut unwritten = BTreeSet::new();
        while let Ok(first) = changed.recv() {
            // What changed ten times since is written once.
            let all: BTreeSet<Changed> = std::iter::once(first).chain(changed.try_iter()).collect();
            for what in all {
                let written = match what {
                    Changed::Hands(key) => {
                        let written = self.write_hands(&key, hands);
                        if written.is_ok() {
                            unwritten.remove(&key);
                        } else {
                            unwritten.insert(key);
                        }
                        written
                    }
                    Changed::TakenBack { app, asker } => {
                        let its = unwritten.extract_if(.., |key: &AppKey| key.id == app);
                        let mut done = Ok(());
                        for key in its.collect::<Vec<_>>() {
                            if let Err(why) = self.write_hands(&key, hands) {
                                unwritten.insert(key);
                                done = Err(why);
                            }
                        }
                        tells(Wrote::TakenBack { asker, done });
                        Ok(())
                    }
                    Changed::Drafts(key) => self.write_drafts(&key, drafts),
                    Changed::Recent => {
                        tells(Wrote::Recent);
                        make(&self.0).and_then(|()| write(&self.recent_file(), &recents.to_write()))
                    }
                    Changed::End => return,
                };
                if let Err(why) = written {
                    report(&format!("the lists of what apps have: {why}"));
                }
            }
        }
    }

    fn write_hands(&self, key: &AppKey, hands: &Hands) -> io::Result<()> {
        hands.to_write(key).map_or(Ok(()), |has| write_of_app(&self.handed(), key, has))
    }

    fn write_drafts(&self, key: &AppKey, drafts: &Drafts) -> io::Result<()> {
        if let Some(has) = drafts.to_write(key) {
            return write_of_app(&self.drafts_of_apps(), key, has);
        }
        match fs::remove_file(self.drafts_of_apps().join(file_name(key)?)) {
            Err(why) if why.kind() != io::ErrorKind::NotFound => Err(why),
            _ => Ok(()),
        }
    }
}

/// What the files in `folder` say, one of each app.
fn of_apps<T: DeserializeOwned>(folder: &Path) -> BTreeMap<AppKey, T> {
    let mut apps = BTreeMap::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.path().extension().is_none_or(|ending| ending != "json") {
            continue;
        }
        let down = fs::read(entry.path())
            .and_then(|text| serde_json::from_slice(&text).map_err(io::Error::from));
        match down {
            Ok(Down { app, key, has }) => {
                apps.insert(AppKey { id: app, key }, has);
            }
            Err(why) => report(&format!("{}: {why}", entry.path().display())),
        }
    }
    apps
}

fn write_of_app<T: Serialize>(folder: &Path, key: &AppKey, has: T) -> io::Result<()> {
    make(folder)?;
    let down = Down { app: key.id.clone(), key: key.key.clone(), has };
    write(&folder.join(file_name(key)?), &down)
}

fn make(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// The name of an app's file: its ID and its publisher's key, with each
/// character that a name may not have, or that parts the two, as its number.
fn file_name(key: &AppKey) -> io::Result<String> {
    let plain = |text: &str| -> String {
        let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-');
        text.bytes()
            .map(
                |byte| {
                    if is_plain(byte) { char::from(byte).into() } else { format!("%{byte:02x}") }
                },
            )
            .collect()
    };
    // The key first, so that no ID can make a hidden file.
    let name = format!("{}_{}.json", plain(&key.key), plain(&key.id));
    if name.len() > NAME_MAX {
        return Err(io::Error::other(format!("{}: its ID is too long", key.id)));
    }
    Ok(name)
}

/// Writes `what` to the file at `path` in one step: after a power cut it is as
/// it was or as it is now.
///
/// # Errors
///
/// What writing it fails with. Then the file is as it was.
pub fn write(path: &Path, what: &impl Serialize) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut file = OpenOptions::new();
    let mut file = file.write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    file.write_all(&serde_json::to_vec(what)?)?;
    file.sync_all()?;
    fs::rename(&new, path)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::mpsc::channel;

    use file_work::plan::Moment;
    use file_work::versions::Draft;

    use super::{Changed, Kept, file_name};
    use crate::drafts::Drafts;
    use crate::hands::{Entry, Hands};
    use crate::recent::Recents;
    use crate::who::{App, AppKey};

    /// A folder that goes with the test.
    pub(crate) struct Folder(pub(crate) PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Folder {
            let folder = std::env::temp_dir().join(format!("docd-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_app_that_comes_back_finds_its_files() {
        let folder = Folder::new("kept");
        let kept = Kept::at(folder.0.join("files"));
        assert!(kept.hands().is_empty() && kept.recent().is_empty());
        let (changed, hears) = channel();
        let hands = Hands::new(BTreeMap::new(), changed.clone());
        let none = folder.0.join("none");
        let recents = Recents::new(Vec::new(), (none.clone(), none), changed.clone());
        let key = |id: &str| AppKey { id: id.into(), key: "0a1b".into() };
        let used = Moment(5, 0);
        let entry = |place: &str, copy| Entry {
            along: Vec::new(),
            place: place.into(),
            folder: false,
            change: true,
            used,
            copy,
            in_place: false,
            goes: false,
        };
        for id in ["org.one", "org.two"] {
            let app =
                App { key: key(id), run: 1, network: false, git_settings: false, in_place: false };
            let entries = vec![entry("/home/a.txt", false), entry("/store/copy", true)];
            assert_eq!(hands.hand(&app.key, None, entries), Some(vec![1, 2]));
        }
        recents.used(&["/home/a.txt".into()], None, used);
        let drafts = Drafts::new(BTreeMap::new(), changed.clone());
        let draft =
            Draft { id: "7".into(), title: "One".into(), detail: String::new(), changed: used };
        for id in ["org.one", "org.two"] {
            assert!(drafts.set(&key(id), vec![draft.clone()]).is_empty());
        }
        changed.send(Changed::End).unwrap();
        let told = Cell::new(0);
        kept.write_down(&hands, &drafts, &recents, &hears, |_| told.set(told.get() + 1));
        assert_eq!(told.get(), 1);
        assert_eq!(kept.drafts().keys().collect::<Vec<_>>(), [&key("org.one"), &key("org.two")]);
        // An app that has none any more has no file.
        assert!(drafts.set(&key("org.two"), Vec::new()).is_empty());
        changed.send(Changed::End).unwrap();
        kept.write_down(&hands, &drafts, &recents, &hears, |_| {});
        assert_eq!(kept.drafts().get(&key("org.one")), drafts.to_write(&key("org.one")).as_ref());
        assert_eq!(kept.drafts().len(), 1);

        fs::write(kept.handed().join("bad.json"), "{").unwrap();
        let (changed, _hears) = channel();
        let again = Hands::new(kept.hands(), changed);
        assert_eq!(again.entry(&key("org.one"), 1), Some(entry("/home/a.txt", false)));
        // An app that runs still has its copy open. That of one that ended
        // meanwhile goes, and its number is not given again.
        let copy = Some(entry("/store/copy", true));
        assert_eq!(again.entry(&key("org.one"), 2), copy);
        again.begins(&App {
            key: key("org.two"),
            run: 1,
            network: false,
            git_settings: false,
            in_place: false,
        });
        assert_eq!(again.let_go_of_old(), ["/store/copy"]);
        assert_eq!(again.entry(&key("org.one"), 2), None);
        assert_eq!(again.entry(&key("org.two"), 2), copy);
        assert_eq!(again.let_go_of_old(), [""; 0]);
        let app = App {
            key: key("org.one"),
            run: 2,
            network: false,
            git_settings: false,
            in_place: false,
        };
        assert_eq!(again.hand(&app.key, None, vec![entry("/home/b.txt", false)]), Some(vec![3]));
        assert_eq!(kept.recent(), recents.to_write());
    }

    #[test]
    fn no_app_has_the_file_of_another() {
        let name = |id: &str, key: &str| file_name(&AppKey { id: id.into(), key: key.into() });
        assert_eq!(name("org.one", "0a").unwrap(), "0a_org.one.json");
        assert_eq!(name("../x_y", "/").unwrap(), "%2f_..%2fx%5fy.json");
        assert!(name(&"a".repeat(300), "0a").is_err());
    }
}
