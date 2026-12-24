// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app where it is published: its feed, checked against what this
//! computer remembers and what its address serves, and the key that signs
//! what comes next.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app_build::bundle::Publish;
use app_build::project::Project;
use app_build::{Context, Error, Result};
use bundle_feed::{Address, Changes, Feed, Keys, Term, Version};
use dkv::minisign::{PublicKey, SecretKey};
use dkv::rollover;

use super::github::Release;
use super::note::Note;
use super::place::{Below, Beside, Change, Place};
use super::{TEST, git::Git, is_a_job, page, tag_of};
use crate::Env;
use crate::say::{Tone, shown_path};
use crate::{key, outside, times};

/// How long a feed is good for, in days: an old copy of it, which somebody
/// serves to keep an update from people, is refused after that.
const DAYS: i64 = 30;
/// How many versions stay at the address. Computers fetch the newest, and
/// the next ones are there for when it is withdrawn.
const KEPT: usize = 3;
/// How long a publish waits for GitHub to serve what it was given, and how
/// often it looks.
const SERVED_WITHIN: Duration = Duration::from_mins(5);
const LOOKED_EVERY: Duration = Duration::from_secs(5);

/// An app at the place it is published.
pub struct Site {
    /// The project, as `bundle.toml` has it, or as a test version of it.
    pub project: Project,
    publish: Publish,
    /// Where its files go.
    pub place: Place,
    /// The key that signs it.
    pub key: SecretKey,
    /// The key that signed its feed until now, for an app whose key moved.
    before: Option<SecretKey>,
    /// Below the address: nothing, or [`TEST`].
    below: &'static str,
    /// Its feed, if there is one yet.
    pub feed: Option<Feed>,
}

impl Site {
    /// The app of `project` at the place `publish` names, below which
    /// `below` is. `given` is the file of the key, if the line names one.
    ///
    /// # Errors
    ///
    /// If the key is not here, or the feed there is not the newest or not
    /// signed by it.
    pub fn open(
        env: &Env,
        given: Option<&str>,
        project: Project,
        publish: Publish,
        git: Option<&Git>,
        below: &'static str,
    ) -> Result<Site> {
        let public = PublicKey::decode(&publish.key).map_err(Error::new)?;
        let key = key::to_publish(env, given, &public)?;
        let place = Place::of(&project, &publish, git)?;
        let mut site = Site { project, publish, place, key, before: None, below, feed: None };
        site.look(env)?;
        Ok(site)
    }

    /// The same app's test versions.
    ///
    /// # Errors
    ///
    /// As for [`Self::open`].
    pub fn of_tests(self, env: &Env) -> Result<Site> {
        let mut site = Site { below: TEST, feed: None, before: None, ..self };
        site.look(env)?;
        Ok(site)
    }

    /// Reads the feed and checks that it is the newest and the key's.
    fn look(&mut self, env: &Env) -> Result<()> {
        let id = &self.project.bundle.id;
        let address = self.address();
        let shown = self.shown();
        let feed = Feed::read(&Below(&self.place, self.below))
            .map_err(|why| Error::new(format!("the feed in {shown}: {why}")))?;
        if let Some(note) = Note::read(&env.home, id, &address)? {
            note.check(&env.home, feed.as_ref(), &shown)?;
        }
        if matches!(self.place, Place::Folder(_)) {
            self.compare_with_served(env, feed.as_ref(), &address)?;
        }
        let public = self.key.public();
        if let Some(feed) = &feed
            && !feed.is_signed_by(&public)
        {
            self.before = Some(self.key_before(env, feed)?);
        }
        self.feed = feed;
        Ok(())
    }

    /// Checks that the address does not serve a newer feed than the folder
    /// has, as when another computer published last.
    fn compare_with_served(&self, env: &Env, feed: Option<&Feed>, address: &str) -> Result<()> {
        let served = Address::new(address).and_then(|address| Feed::read(&address));
        let served = match served {
            Ok(served) => served,
            Err(why) => {
                if feed.is_some() {
                    let text = format!("what is served now could not be compared: {why}");
                    env.say.news(Tone::Notice, "note", &text, &[]);
                }
                return Ok(());
            }
        };
        let (Some(served), here) = (served, feed.map_or(0, Feed::version)) else { return Ok(()) };
        if served.version() <= here {
            return Ok(());
        }
        Err(Error::new(format!("{address} serves a newer feed than {} has", self.shown()))
            .hint("Somebody published from elsewhere. Fetch the files that are served first."))
    }

    /// The key that signed `feed` before the app moved to its key, which the
    /// links beside `bundle.toml` say.
    fn key_before(&self, env: &Env, feed: &Feed) -> Result<SecretKey> {
        let other = "the feed is signed with another key than the one bundle.toml names";
        let public = self.key.public();
        let path = self.project.folder.join(rollover::FILE);
        let text = outside::read_if_there(&path, rollover::FILE_MAX)?.unwrap_or_default();
        let links = if text.is_empty() { Ok(Vec::new()) } else { rollover::read(&text) }
            .map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
        let id = &self.project.bundle.id;
        let from = links.iter().map(|link| link.from).find(|from| {
            feed.is_signed_by(from) && rollover::chain(&links, id, from, &public, None).is_ok()
        });
        let from = from.ok_or_else(|| {
            Error::new(other).hint(
                "Computers that have the app would refuse the next update.\n\
                 `dukovo key move` moves an app to another key.",
            )
        })?;
        key::find(env, |public| *public == from)?.ok_or_else(|| {
            Error::new(format!(
                "the feed is still signed with {}, which is not here",
                from.encoded()
            ))
            .hint("Run `dukovo publish --renew` once on the computer that has both keys.")
        })
    }

    /// The place's name for a person.
    fn shown(&self) -> String {
        match &self.place {
            Place::Folder(folder) => {
                shown_path(&folder.join(self.below), std::env::home_dir().as_deref())
            }
            Place::GitHub(pages) => format!("the pages of {}", pages.repository),
        }
    }

    /// The address people come to, which ends with `/`.
    #[must_use]
    pub fn address(&self) -> String {
        format!("{}/{}", self.publish.address.trim_end_matches('/'), self.below)
    }

    /// The version that comes next.
    ///
    /// # Errors
    ///
    /// None for a project that was read.
    pub fn version(&self) -> Result<&str> {
        self.project.version()
    }

    /// Makes the project the next test version of the one it is.
    ///
    /// # Errors
    ///
    /// None for a project that was read.
    pub fn take_next_test(&mut self) -> Result<()> {
        let version = next_test(self.version()?, &self.versions());
        match &mut self.project.cargo {
            Some(cargo) => cargo.version = version,
            None => self.project.bundle.version = Some(version),
        }
        // Who has a test version gets the next one, and not the release.
        if let Some(publish) = &mut self.project.bundle.publish {
            publish.address = format!("{}/{TEST}", publish.address.trim_end_matches('/'));
        }
        Ok(())
    }

    /// Every version of the app, the newest first.
    #[must_use]
    pub fn versions(&self) -> Vec<Version> {
        let id = &self.project.bundle.id;
        let all = self.feed.as_ref().map_or_default(Feed::versions);
        all.into_iter().filter(|version| version.id == *id).collect()
    }

    /// The version `version`, if it is out or was.
    #[must_use]
    pub fn listed(&self, version: &str) -> Option<Version> {
        self.versions().into_iter().find(|listed| listed.version == version)
    }

    /// The highest version there was.
    #[must_use]
    pub fn highest(&self) -> Option<Version> {
        self.versions().into_iter().next()
    }

    /// The version people get.
    #[must_use]
    pub fn newest(&self) -> Option<Version> {
        self.versions().into_iter().find(|version| version.withdrawn.is_none())
    }

    /// The file of `version`, from the place, or else from its release.
    fn file_of(&self, version: &Version) -> Result<Vec<u8>> {
        let path = format!("{}{}", self.below, Feed::file_of(version));
        if let Some(bytes) = self.place.read(&path, version.length)? {
            return Ok(bytes);
        }
        let gone = format!("{} {} is no longer at {}", version.id, version.version, self.address());
        let Place::GitHub(pages) = &self.place else {
            return Err(Error::new(gone).hint("Publish a higher version first."));
        };
        let folder = app_build::beside(&std::env::temp_dir().join("dukovo-release"));
        std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        let name = crate::pack::file_name(&self.project, &version.version);
        let bytes =
            pages.fetch_released(&tag_of(&version.version), &name, &folder).and_then(|()| {
                let file = folder.join(&name);
                std::fs::read(&file).context(|| format!("reading {}", file.display()))
            });
        // What stays is in the folder of what is temporary.
        let _ = std::fs::remove_dir_all(&folder);
        let bytes = bytes?;
        if crate::hash::hex(&dkv::sums::sha256(&bytes)) != version.sha256 {
            return Err(Error::new(format!("{gone}, and its release has another file")));
        }
        Ok(bytes)
    }

    /// The manifest of the version people get, if one is out.
    ///
    /// # Errors
    ///
    /// If its file cannot be read.
    pub fn newest_manifest(&self) -> Result<Option<String>> {
        let Some(newest) = self.newest() else { return Ok(None) };
        let bytes = self.file_of(&newest)?;
        let read = dkv::zip::Archive::read(bytes.as_slice()).and_then(|archive| {
            let entry = archive.file(dkv::MANIFEST).ok_or("it has no manifest")?;
            let text = archive.read_small(entry, dkv::signed::MANIFEST_MAX)?;
            String::from_utf8(text).map_err(|why| why.to_string())
        });
        read.map(Some).map_err(|why| Error::new(format!("{}: {why}", newest.path)))
    }

    /// Signs the feed with `changes` and puts it out with all that is beside
    /// it. `pictures` is the folder of those for the page; without it the
    /// page keeps the ones it has.
    ///
    /// # Errors
    ///
    /// If the feed cannot be made or put there.
    pub fn put(
        &mut self,
        env: &Env,
        changes: Changes,
        pictures: Option<&Path>,
        why: &str,
    ) -> Result<()> {
        let keys = Keys::new(&self.key, self.before.as_ref()).map_err(Error::new)?;
        let now = i64::try_from(times::now()).unwrap_or(i64::MAX);
        let term = Term { now, days: DAYS, kept: KEPT };
        let is_renewal = changes.add.is_empty() && changes.withdraw.is_empty();
        let made =
            bundle_feed::make(self.feed.as_ref(), changes, &keys, term).map_err(Error::new)?;
        // From here on the versions are those of the new feed.
        let old = self.feed.replace(made.feed.clone());
        let beside = if is_renewal { Beside::default() } else { self.beside(&made, pictures)? };
        let change = Change { below: self.below, made: &made, beside, why: why.to_string() };
        if let Err(error) = self.place.put(&change) {
            self.feed = old;
            return Err(error);
        }
        self.before = None;
        let note = Note {
            id: self.project.bundle.id.clone(),
            name: self.project.bundle.name.clone(),
            project: self.project.folder.clone(),
            address: self.address(),
            key: self.key.public().encoded(),
            version: made.feed.version(),
            expires: made.feed.expires(),
        };
        note.keep(&env.home)
    }

    /// The files beside the feed that `made` holds, and those that go: the
    /// newest version under the app's own name, and the page.
    fn beside(&self, made: &bundle_feed::Made, pictures: Option<&Path>) -> Result<Beside> {
        let name = format!("{}.{}", self.project.program(), dkv::EXTENSION);
        let mut beside = Beside::default();
        let newest = self.newest();
        let bytes = match &newest {
            None => None,
            Some(newest) => {
                let path = Feed::file_of(newest);
                let new = made.put.iter().find(|(put, _)| *put == path);
                Some(match new {
                    Some((_, bytes)) => bytes.clone(),
                    None => self.file_of(newest)?,
                })
            }
        };
        if self.publish.page {
            let old = self.place.read(&format!("{}{}", self.below, page::FILE), page::MOST)?;
            let old = old.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
            let page = page::Page {
                project: &self.project,
                address: &self.address(),
                key: &self.key.public(),
                newest: newest.as_ref().zip(bytes.as_deref()),
                versions: &self.versions(),
                is_test: self.below == TEST,
            };
            beside
                .files
                .push((page::FILE.to_string(), page.html(pictures, old.as_deref())?.into_bytes()));
        } else {
            beside.gone.push(page::FILE.to_string());
        }
        match bytes {
            Some(bytes) => beside.files.push((name, bytes)),
            None => beside.gone.push(name),
        }
        Ok(beside)
    }

    /// Makes the release of `version` on GitHub, where the place is there.
    ///
    /// # Errors
    ///
    /// If GitHub refuses.
    pub fn release(
        &self,
        version: &str,
        commit: &str,
        notes: Option<&str>,
        file: &Path,
    ) -> Result<()> {
        let Place::GitHub(pages) = &self.place else { return Ok(()) };
        let release = Release {
            tag: &tag_of(version),
            commit,
            title: &format!("{} {version}", self.project.bundle.name),
            notes: notes.unwrap_or_default(),
            file,
        };
        pages.release(&release).map_err(|error| {
            error.hint("The version is out. Run the command again, and it makes the release alone.")
        })
    }

    /// Makes the release of `version`, which is out, if it has none yet, and
    /// says whether it did.
    ///
    /// # Errors
    ///
    /// If GitHub cannot be asked, or refuses.
    pub fn repair(&self, version: &str, commit: &str) -> Result<bool> {
        let (Place::GitHub(pages), Some(listed)) = (&self.place, self.listed(version)) else {
            return Ok(false);
        };
        let name = crate::pack::file_name(&self.project, version);
        if pages.has_release(&tag_of(version), &name)? {
            return Ok(false);
        }
        let path = format!("{}{}", self.below, Feed::file_of(&listed));
        let Some(bytes) = self.place.read(&path, listed.length)? else { return Ok(false) };
        let folder: PathBuf = self.project.folder.join("target").join("dukovo");
        std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        let file = folder.join(name);
        outside::replace(&file, &bytes)?;
        self.release(version, commit, listed.notes.as_deref(), &file)?;
        Ok(true)
    }

    /// Sees to it that the address serves what was put there, and says
    /// whether it does by now.
    ///
    /// # Errors
    ///
    /// If GitHub cannot be asked.
    pub fn serve(&self, env: &Env) -> Result<bool> {
        let address = self.address();
        let is_served = || {
            let served = Address::new(&address).and_then(|address| Feed::read(&address));
            let version = self.feed.as_ref().map(Feed::version);
            served.is_ok_and(|served| served.map(|served| served.version()) >= version)
        };
        let Place::GitHub(pages) = &self.place else {
            let is_served = is_served();
            if !is_served {
                let text = format!("{} holds all of it: have {address} serve it", self.shown());
                env.say.news(Tone::Notice, "written", &text, &[]);
            }
            return Ok(is_served);
        };
        if is_a_job() {
            // The push of a job is no reason for GitHub to look by itself.
            pages.build_pages()?;
        } else if !pages.has_pages()? {
            let question = format!("{} has no pages yet. Turn them on?", pages.repository);
            if !env.say.agree(&question)? {
                return Ok(false);
            }
            pages.turn_on_pages()?;
        }
        let began = Instant::now();
        let mut is_told = false;
        loop {
            if is_served() {
                return Ok(true);
            }
            if began.elapsed() > SERVED_WITHIN {
                let text =
                    format!("GitHub does not serve {address} yet; it may take a while longer");
                env.say.news(Tone::Notice, "note", &text, &[]);
                return Ok(false);
            }
            if !is_told {
                env.say.done("waiting", "for GitHub to serve it, which takes a minute");
                is_told = true;
            }
            std::thread::sleep(LOOKED_EVERY);
        }
    }
}

/// The next test version of `version`, after those of `listed`: of `1.3.0`
/// it is `1.3.0-test.1`, and of `1.3.0-beta.2` it is `1.3.0-beta.2.test.1`.
fn next_test(version: &str, listed: &[Version]) -> String {
    let version = version.split('+').next().unwrap_or(version);
    let joint = if version.contains('-') { '.' } else { '-' };
    let begins = format!("{version}{joint}test.");
    let last = listed
        .iter()
        .filter_map(|listed| listed.version.strip_prefix(&begins)?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("{begins}{}", last + 1)
}

#[cfg(test)]
mod tests {
    use manifest::bundle::compare_versions;

    use super::*;

    #[test]
    fn test_versions_count_on_and_come_before_the_release() {
        let listed = |versions: &[&str]| -> Vec<Version> {
            versions
                .iter()
                .map(|version| Version {
                    path: String::new(),
                    id: String::new(),
                    version: (*version).to_string(),
                    length: 0,
                    sha256: String::new(),
                    published: None,
                    notes: None,
                    withdrawn: None,
                })
                .collect()
        };
        assert_eq!(next_test("1.3.0", &[]), "1.3.0-test.1");
        let some = listed(&["1.3.0-test.9", "1.3.0-test.10", "1.2.0-test.30", "1.3.0-test.x"]);
        assert_eq!(next_test("1.3.0", &some), "1.3.0-test.11");
        assert_eq!(next_test("1.3.0-beta.2", &some), "1.3.0-beta.2.test.1");
        assert_eq!(next_test("1.3.0+linux", &[]), "1.3.0-test.1");
        for (older, newer) in [
            ("1.3.0-test.9", "1.3.0-test.10"),
            ("1.3.0-test.10", "1.3.0"),
            ("1.2.9", "1.3.0-test.1"),
            ("1.3.0-beta.2", "1.3.0-beta.2.test.1"),
        ] {
            assert!(compare_versions(older, newer).is_lt(), "{older} before {newer}");
        }
    }
}
