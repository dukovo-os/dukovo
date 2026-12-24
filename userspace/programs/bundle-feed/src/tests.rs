// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Feeds made, served from a folder and read as bundled(8) reads them, with
//! the client itself.

use std::path::PathBuf;

use super::*;

const DAY: i64 = 86_400;
const ID: &str = "org.example.notes";

/// A bundle whose manifest holds `extra` after its name.
pub(crate) fn bundle(id: &str, version: &str, extra: &str, content: &[u8]) -> Vec<u8> {
    let manifest = format!(r#"{{"id": "{id}", "version": "{version}", "name": "Test"{extra}}}"#);
    let mut zip = dkv::zip::Writer::new(Vec::new());
    for (path, data) in [(dkv::MANIFEST, manifest.as_bytes()), ("bin/tool", content)] {
        zip.add(&dkv::zip::Input { path, executable: false, data }).unwrap();
    }
    zip.finish().unwrap()
}

fn key(seed: u8) -> SecretKey {
    SecretKey::generate(&[seed; 40]).unwrap()
}

fn keys(now: u8, before: Option<u8>) -> Keys {
    Keys::new(&key(now), before.map(key).as_ref()).unwrap()
}

fn term(now: i64) -> Term {
    Term { now, days: 30, kept: 3 }
}

fn adding(version: &str) -> Changes {
    let bytes = bundle(ID, version, "", version.as_bytes());
    Changes { add: vec![Parcel { bytes, ..Parcel::default() }], ..Changes::default() }
}

fn withdrawing(version: &str) -> Changes {
    let withdrawal = Withdrawal {
        id: ID.into(),
        version: version.into(),
        kind: "broken".into(),
        reason: "it loses notes".into(),
    };
    Changes { withdraw: vec![withdrawal], ..Changes::default() }
}

/// A folder that serves a feed, and a client's own beside it.
struct Site(PathBuf);

impl Site {
    fn new(what: &str) -> Site {
        let dir = std::env::temp_dir().join(format!("bundle-feed-{}-{what}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("site")).unwrap();
        Site(dir)
    }

    fn served(&self) -> PathBuf {
        self.0.join("site")
    }

    fn feed(&self) -> Feed {
        Feed::read(&Folder(&self.served())).unwrap().unwrap()
    }

    /// Puts what was made in its place, and gives the feed it is.
    fn put(&self, made: Made) -> Feed {
        Folder(&self.served()).take(&made).unwrap();
        made.feed
    }

    fn files(&self) -> BTreeSet<String> {
        let mut files = BTreeSet::new();
        for folder in ["metadata", "targets/bundles"] {
            for file in std::fs::read_dir(self.served().join(folder)).into_iter().flatten() {
                let name = file.unwrap().file_name().into_string().unwrap();
                files.insert(format!("{folder}/{name}"));
            }
        }
        files
    }

    fn bundles(&self) -> Vec<String> {
        let files = self.files();
        let names = files.iter().filter_map(|f| f.strip_prefix("targets/bundles/"));
        let mut names: Vec<String> =
            names.map(|name| name.split_once('.').unwrap().1.to_string()).collect();
        names.sort();
        names
    }

    /// Reads the feed as the client `name`, which starts from `key` the
    /// first time, and fetches the newest version it lists.
    fn client(&self, name: &str, key: &PublicKey) -> Result<Vec<u8>, String> {
        let (served, client) = (self.served(), self.0.join(name));
        let address = Address::new(&format!("file://{}", served.display())).unwrap();
        if !client.join("root.json").exists() {
            tuf::init(&client, &start(&address, key)?).map_err(|e| e.to_string())?;
        }
        let at = |folder: &str| address.url().resolve(folder).unwrap();
        let mut updater = tuf::Updater::new(&client, &at("metadata/"), Some(&at("targets/")))
            .map_err(|e| e.to_string())?;
        updater.refresh().map_err(|e| e.to_string())?;
        let feed = Feed::read(&address)?.ok_or("no feed")?;
        let newest = feed.versions().into_iter().find(|v| v.withdrawn.is_none()).ok_or("none")?;
        let target = updater.target(&newest.path).map_err(|e| e.to_string())?.ok_or("unlisted")?;
        let file = client.join("bundle");
        updater.download_target(&newest.path, &target, &file).map_err(|e| e.to_string())?;
        std::fs::read(file).map_err(|e| e.to_string())
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_feed_goes_on_from_what_is_served() {
    let (site, now) = (Site::new("goes-on"), tuf::time::now());
    assert!(Feed::read(&Folder(&site.served())).unwrap().is_none());
    let made = make(None, adding("1.0"), &keys(1, None), term(now)).unwrap();
    // A client that reads in between finds what the timestamp names.
    let paths: Vec<&str> = made.put.iter().map(|(path, _)| path.as_str()).collect();
    assert!(paths[0].starts_with("targets/bundles/"), "{paths:?}");
    assert_eq!(paths.last(), Some(&TIMESTAMP));
    let first = site.put(made);
    assert!(first.is_signed_by(&key(1).public()) && !first.is_signed_by(&key(2).public()));
    assert_eq!(site.client("client", &key(1).public()).unwrap(), bundle(ID, "1.0", "", b"1.0"));

    let changes = Changes {
        add: vec![Parcel {
            bytes: bundle(ID, "1.10", "", b"1.10"),
            notes: Some("\nReminders.\n\nA note can remind you.\n".into()),
            rebuild: None,
        }],
        ..Changes::default()
    };
    // Signed in the same second, it is newer all the same.
    let second = site.put(make(Some(&site.feed()), changes, &keys(1, None), term(now)).unwrap());
    assert!(second.version() > first.version());
    assert_eq!(second.expires(), now + 30 * DAY);
    let versions = second.versions();
    let named: Vec<&str> = versions.iter().map(|v| v.version.as_str()).collect();
    assert_eq!(named, ["1.10", "1.0"]);
    assert_eq!(versions[0].notes.as_deref(), Some("Reminders.\n\nA note can remind you."));
    assert_eq!((versions[0].published, versions[1].notes.as_ref()), (Some(now), None));
    assert_eq!(site.client("client", &key(1).public()).unwrap(), bundle(ID, "1.10", "", b"1.10"));
}

#[test]
fn a_version_that_is_published_never_changes() {
    let (site, now) = (Site::new("never-changes"), tuf::time::now());
    let first = site.put(make(None, adding("1.0"), &keys(1, None), term(now)).unwrap());
    let other = Parcel { bytes: bundle(ID, "1.0", "", b"other"), ..Parcel::default() };
    let changes = Changes { add: vec![other], ..Changes::default() };
    let why = make(Some(&first), changes, &keys(1, None), term(now)).err().unwrap();
    assert!(why.starts_with("org.example.notes 1.0 is in the feed already"), "{why}");
    // The same file again, as after a publish that was cut short, is put
    // again and listed as it was.
    let made = make(Some(&first), adding("1.0"), &keys(1, None), term(now + DAY)).unwrap();
    assert!(made.put[0].0.starts_with("targets/bundles/"));
    assert_eq!(made.feed.versions(), first.versions());
}

#[test]
fn a_feed_past_its_time_is_signed_again() {
    let (site, now) = (Site::new("past"), tuf::time::now());
    site.put(make(None, adding("1.0"), &keys(1, None), term(now - 40 * DAY)).unwrap());
    let why = site.client("client", &key(1).public()).unwrap_err();
    assert!(why.contains("expired"), "{why}");
    let old = site.feed();
    assert!(old.expires() < now);
    let feed = site.put(make(Some(&old), Changes::default(), &keys(1, None), term(now)).unwrap());
    assert_eq!((feed.expires(), feed.versions()), (now + 30 * DAY, old.versions()));
    site.client("client", &key(1).public()).unwrap();
    // The root was good for longer, and is not signed anew each time.
    assert!(!site.files().contains("metadata/2.root.json"));
    // It is before it ends, and a client goes on from the one it has.
    let late = make(Some(&feed), Changes::default(), &keys(1, None), term(now + 300 * DAY));
    assert!(late.unwrap().put.iter().any(|(path, _)| path == "metadata/2.root.json"));
}

#[test]
fn only_the_newest_files_stay_served() {
    let (site, now) = (Site::new("kept"), tuf::time::now());
    let few = |now| Term { kept: 2, ..term(now) };
    let mut feed = None;
    for (n, version) in (0..).zip(["1.0", "1.1", "1.2", "1.3"]) {
        let made = make(feed.as_ref(), adding(version), &keys(1, None), few(now + n)).unwrap();
        feed = Some(site.put(made));
    }
    assert_eq!(site.bundles(), ["org.example.notes-1.2.dkv", "org.example.notes-1.3.dkv"]);
    assert_eq!(feed.as_ref().unwrap().versions().len(), 4);
    // The last snapshot and targets are for who read the timestamp before.
    let count = |kind: &str| site.files().iter().filter(|f| f.ends_with(kind)).count();
    assert_eq!((count(".snapshot.json"), count(".targets.json")), (2, 2));
    assert!(!site.files().iter().any(|f| f.ends_with(".partial")));
    let made = make(feed.as_ref(), withdrawing("1.3"), &keys(1, None), few(now + 9)).unwrap();
    let feed = site.put(made);
    // What is withdrawn is nobody's to fetch; 1.1 was taken away before.
    assert_eq!(site.bundles(), ["org.example.notes-1.2.dkv"]);
    assert_eq!(feed.versions()[0].withdrawn.as_deref(), Some("it loses notes"));
    assert_eq!(site.client("client", &key(1).public()).unwrap(), bundle(ID, "1.2", "", b"1.2"));
    let again = make(Some(&feed), withdrawing("1.3"), &keys(1, None), few(now)).err().unwrap();
    assert!(again.contains("withdrawn already"), "{again}");
    let none = make(Some(&feed), withdrawing("7.0"), &keys(1, None), few(now)).err().unwrap();
    assert_eq!(none, "no target lists org.example.notes 7.0");
}

#[test]
fn a_publisher_moves_the_feed_to_a_new_key() {
    let (site, now) = (Site::new("moves"), tuf::time::now());
    let (old, new) = (key(1).public(), key(2).public());
    let first = site.put(make(None, adding("1.0"), &keys(1, None), term(now)).unwrap());
    site.client("early", &old).unwrap();
    // Neither a stranger nor the new key alone may take the feed.
    for alone in [keys(2, None), keys(2, Some(3))] {
        let why = make(Some(&first), adding("1.1"), &alone, term(now)).err().unwrap();
        assert_eq!(why, "this feed is signed by another key: sign with that one");
    }
    let moved = site.put(make(Some(&first), adding("1.1"), &keys(2, Some(1)), term(now)).unwrap());
    assert!(moved.is_signed_by(&new) && !moved.is_signed_by(&old));
    // Who had the feed goes on, and who comes now starts from the new key.
    let newest = bundle(ID, "1.1", "", b"1.1");
    assert_eq!(site.client("early", &old).unwrap(), newest);
    assert_eq!(site.client("late", &new).unwrap(), newest);
    let root = start(&Folder(&site.served()), &new).unwrap();
    assert_eq!(Signed::<Root>::parse(&root).unwrap().version, 2);
    let why = start(&Folder(&site.served()), &key(3).public()).unwrap_err();
    assert!(why.starts_with("none of its roots is rooted in the key"), "{why}");
    // From then on the old key signs nothing.
    assert!(make(Some(&moved), adding("1.2"), &keys(1, None), term(now)).is_err());
    let after = make(Some(&moved), adding("1.2"), &keys(2, None), term(now)).unwrap();
    assert!(!after.put.iter().any(|(path, _)| path.ends_with("root.json")));
}

#[test]
fn a_feed_that_was_lost_and_begun_again_is_newer() {
    let (site, now) = (Site::new("lost"), tuf::time::now());
    site.put(make(None, adding("1.0"), &keys(1, None), term(now - 5)).unwrap());
    site.client("client", &key(1).public()).unwrap();
    std::fs::remove_dir_all(site.served()).unwrap();
    site.put(make(None, adding("1.1"), &keys(1, None), term(now)).unwrap());
    assert_eq!(site.client("client", &key(1).public()).unwrap(), bundle(ID, "1.1", "", b"1.1"));
}

#[test]
fn what_is_served_is_checked_before_the_feed_goes_on() {
    let (site, now) = (Site::new("checked"), tuf::time::now());
    let old = site.put(make(None, adding("1.0"), &keys(1, None), term(now)).unwrap());
    let read = |site: &Site| Feed::read(&Folder(&site.served())).unwrap_err();
    let targets = targets_path(old.targets.version);
    let file = site.served().join(&targets);
    let signed = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, signed.replace("\"1.0\"", "\"9.0\"")).unwrap();
    assert!(read(&site).starts_with(&format!("{targets}: ")), "{}", read(&site));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(read(&site), format!("{targets} is not there"));
    std::fs::write(&file, signed).unwrap();
    // Another publisher's timestamp over this one's feed.
    let theirs = make(None, adding("1.0"), &keys(2, None), term(now)).unwrap();
    std::fs::write(site.served().join(TIMESTAMP), &theirs.put.last().unwrap().1).unwrap();
    assert!(read(&site).starts_with(TIMESTAMP), "{}", read(&site));
}

#[test]
fn the_words_on_what_is_new_are_text_of_a_size() {
    let now = tuf::time::now();
    let with = |notes: &str| {
        let parcel =
            Parcel { bytes: bundle(ID, "1.0", "", b"x"), notes: Some(notes.into()), rebuild: None };
        let changes = Changes { add: vec![parcel], ..Changes::default() };
        make(None, changes, &keys(1, None), term(now)).map(|made| made.feed.versions()[0].clone())
    };
    assert_eq!(with(" \n ").unwrap().notes, None);
    assert!(with(&"x".repeat(NOTES_MAX)).unwrap().notes.is_some());
    assert!(with(&"x".repeat(NOTES_MAX + 1)).unwrap_err().contains("at most 4096"));
    assert!(with("\x1b[31mred").unwrap_err().contains("control characters"));
}
