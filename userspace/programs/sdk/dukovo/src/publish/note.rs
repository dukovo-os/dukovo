// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What this computer remembers of each app it published: a small file for
//! each feed in the folder of the developer's own choices.
//!
//! The place an app is published to says all of what was. The note says how
//! new that was when this computer last signed it, so that an old copy of
//! the place, put back by a mistake or by somebody else, is not taken for
//! the newest and signed again. `dukovo doctor` reads from it which feeds
//! end soon.

use std::fs::File;
use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result};
use bundle_feed::{Address, Feed};
use dkv::minisign::PublicKey;
use serde::{Deserialize, Serialize};

use crate::home::Home;
use crate::outside;

/// The folder of the notes, below [`Home::config`].
const FOLDER: &str = "published";
/// Far more than a note takes.
const NOTE_MOST: u64 = 16 << 10;
/// The most notes that are looked at.
const NOTES_MOST: usize = 1000;
/// How long before a feed ends the developer is told of it, in seconds.
pub const TOLD_BEFORE: i64 = 7 * 24 * 60 * 60;

/// What is remembered of one feed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// The app's ID.
    pub id: String,
    /// What people call it.
    pub name: String,
    /// The folder of its project.
    pub project: PathBuf,
    /// The feed's address.
    pub address: String,
    /// The public half of the key that signed it.
    pub key: String,
    /// The feed's version.
    pub version: u64,
    /// When the feed ends, in seconds since 1970.
    pub expires: i64,
}

impl Note {
    /// The file of the note of the feed at `address` of the app `id`.
    fn path(home: &Home, id: &str, address: &str) -> PathBuf {
        let of_address = crate::hash::hex(&dkv::sums::sha256(address.as_bytes()));
        home.config().join(FOLDER).join(format!("{id}-{}.json", &of_address[..8]))
    }

    /// The note of the feed at `address` of the app `id`, if there is one.
    ///
    /// # Errors
    ///
    /// If it is there and does not read: what it held may matter.
    pub fn read(home: &Home, id: &str, address: &str) -> Result<Option<Note>> {
        let path = Note::path(home, id, address);
        let Some(text) = outside::read_if_there(&path, NOTE_MOST)? else { return Ok(None) };
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|why| Error::new(format!("{}: {why}", path.display())))
    }

    /// Waits until no other `dukovo` of this computer signs the feed at
    /// `address` of the app `id`. None does then until what this gives is
    /// dropped.
    ///
    /// # Errors
    ///
    /// If the file that says whose turn it is cannot be made or locked.
    pub fn turn(home: &Home, id: &str, address: &str) -> Result<File> {
        let path = Note::path(home, id, address).with_extension("lock");
        let folder = home.config().join(FOLDER);
        std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        let turn = File::create(&path).context(|| format!("making {}", path.display()))?;
        turn.lock().context(|| format!("locking {}", path.display()))?;
        Ok(turn)
    }

    /// Keeps the note, in place of the last one of the same feed.
    ///
    /// # Errors
    ///
    /// If it cannot be written.
    pub fn keep(&self, home: &Home) -> Result<()> {
        let path = Note::path(home, &self.id, &self.address);
        let folder = home.config().join(FOLDER);
        std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        let text = serde_json::to_string_pretty(self).map_err(|why| Error::new(why.to_string()))?;
        outside::replace(&path, format!("{text}\n").as_bytes())
    }

    /// The notes of the feeds that end within a week of `now`, or did. One
    /// that somebody else signed again since, as a job of CI does, is not
    /// among them.
    #[must_use]
    pub fn ending(home: &Home, now: i64) -> Vec<Note> {
        let ends = |ends: i64| ends < now.saturating_add(TOLD_BEFORE);
        let mut notes = Note::all(home);
        notes.retain_mut(|note| {
            if !ends(note.expires) {
                return false;
            }
            let served = Address::new(&note.address).and_then(|address| Feed::read(&address));
            if let (Ok(Some(feed)), Ok(key)) = (served, PublicKey::decode(&note.key))
                && feed.version() > note.version
                && feed.was_signed_by(&key)
            {
                note.expires = feed.expires();
            }
            ends(note.expires)
        });
        notes
    }

    /// Every note of this computer that reads.
    fn all(home: &Home) -> Vec<Note> {
        let Ok(entries) = std::fs::read_dir(home.config().join(FOLDER)) else { return Vec::new() };
        let mut notes: Vec<Note> = entries
            .flatten()
            .take(NOTES_MOST)
            .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "json"))
            .filter_map(|entry| outside::read(&entry.path(), NOTE_MOST).ok())
            .filter_map(|text| serde_json::from_str(&text).ok())
            .collect();
        notes.sort_by(|a, b| (&a.id, &a.address).cmp(&(&b.id, &b.address)));
        notes
    }

    /// Checks that `feed`, found at `place`, is not older than the note.
    ///
    /// # Errors
    ///
    /// If it is, or there is none any more.
    pub fn check(&self, home: &Home, feed: Option<&Feed>, place: &str) -> Result<()> {
        let path = Note::path(home, &self.id, &self.address);
        let what = match feed {
            Some(feed) if feed.version() >= self.version => return Ok(()),
            Some(_) => "is older than the one this computer signed last",
            None => "is gone, which this computer signed before",
        };
        let forget = format!(
            "Put its newest files back. If nobody has them, remove {} and publish again: the \
             versions and withdrawals of the lost one are no longer known then.",
            shown(&path)
        );
        Err(Error::new(format!("the feed in {place} {what}")).hint(forget))
    }
}

fn shown(path: &Path) -> String {
    crate::say::shown_path(path, std::env::home_dir().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Scratch;

    #[test]
    fn a_note_is_of_one_feed_and_reads_back() {
        let scratch = Scratch::new("note");
        let home = Home::in_folder(&scratch.0);
        let note = |address: &str, version| Note {
            id: "org.example.notes".into(),
            name: "Notes".into(),
            project: "/home/alex/notes".into(),
            address: address.into(),
            key: "RW".into(),
            version,
            expires: 1_800_000_000,
        };
        let (one, test) = ("https://example.org/notes/", "https://example.org/notes/test/");
        assert_eq!(Note::read(&home, "org.example.notes", one).unwrap(), None);
        note(one, 1).keep(&home).unwrap();
        note(test, 7).keep(&home).unwrap();
        note(one, 2).keep(&home).unwrap();
        assert_eq!(Note::read(&home, "org.example.notes", one).unwrap(), Some(note(one, 2)));
        assert_eq!(Note::all(&home), [note(one, 2), note(test, 7)]);
        assert_eq!(Note::ending(&home, 1_800_000_000 - TOLD_BEFORE), []);

        let said = note(one, 2).check(&home, None, "../site").unwrap_err();
        assert!(said.message.contains("is gone"), "{said}");
        std::fs::write(Note::path(&home, "org.example.notes", one), "{").unwrap();
        assert!(Note::read(&home, "org.example.notes", one).is_err());
        assert_eq!(Note::all(&home).len(), 1);
    }

    #[test]
    fn a_feed_that_was_signed_again_elsewhere_does_not_end() {
        let scratch = Scratch::new("note-ends");
        let home = Home::in_folder(&scratch.0.join("home"));
        let key = dkv::minisign::SecretKey::generate(&[7; 40]).unwrap();
        let site = scratch.0.join("site");
        let sign = |old: Option<&Feed>, now| {
            let term = bundle_feed::Term { now, days: 30, kept: 1 };
            let keys = bundle_feed::Keys::new(&key, None).unwrap();
            let made = bundle_feed::make(old, bundle_feed::Changes::default(), &keys, term);
            let made = made.unwrap();
            std::fs::create_dir_all(&site).unwrap();
            bundle_feed::Folder(&site).take(&made).unwrap();
            made.feed
        };
        let now = 1_800_000_000;
        let first = sign(None, now - 29 * 24 * 60 * 60);
        let note = Note {
            id: "org.example.notes".into(),
            name: "Notes".into(),
            project: scratch.0.clone(),
            address: format!("file://{}", site.display()),
            key: key.public().encoded(),
            version: first.version(),
            expires: first.expires(),
        };
        note.keep(&home).unwrap();
        assert_eq!(Note::ending(&home, now), [note]);
        sign(Some(&first), now);
        assert_eq!(Note::ending(&home, now), []);
    }
}
