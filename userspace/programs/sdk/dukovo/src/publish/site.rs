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

use super::github::{BRANCH, GitHub, Release};
use super::note::Note;
use super::place::{Below, Beside, Change, Place};
use super::{FIRST, TEST, git::Git, is_a_job, page, tag_of};
use crate::Env;
use crate::cli::Given;
use crate::say::{Tone, shown_path};
use crate::{key, outside, times};

/// How long a feed is good for, in days: an old copy of it, which somebody
/// serves to keep an update from people, is refused after that.
const DAYS: i64 = 30;
/// How far ahead of this computer's clock the last feed may be before the
/// clock is in doubt, in seconds.
const AHEAD_MOST: i64 = 24 * 60 * 60;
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
    /// Whether the line says that the app has no feed yet, wherever that
    /// cannot be seen.
    is_first: bool,
    /// Why it cannot be seen, when the folder has no feed and its address
    /// did not say whether it serves one.
    unseen: Option<String>,
}

/// What a publish adds to the app's version and its feed.
pub struct New<'a> {
    /// The folder of the page's pictures.
    pub pictures: &'a Path,
    /// The version's tag and the commit it is made of; a test version has no
    /// tag.
    pub made_of: Option<(String, String)>,
}

impl Site {
    /// The app of `project` at the place `publish` names, below which
    /// `below` is. The line `given` may name the file of the key, and say
    /// that this is the app's first version.
    ///
    /// # Errors
    ///
    /// If the key is not here, or the feed there is not the newest or not
    /// signed by it.
    pub fn open(
        env: &Env,
        given: Option<&Given>,
        project: Project,
        publish: Publish,
        git: Option<&Git>,
        below: &'static str,
    ) -> Result<Site> {
        let public = PublicKey::decode(&publish.key).map_err(Error::new)?;
        let key = key::to_publish(env, given.and_then(|given| given.value("key")), &public)?;
        let is_first = given.is_some_and(|given| given.has(FIRST));
        let place = Place::of(&project, &publish, git)?;
        let (before, feed, unseen) = (None, None, None);
        let mut site = Site { project, publish, place, key, before, below, feed, is_first, unseen };
        site.look(env)?;
        Ok(site)
    }

    /// The same app's test versions.
    ///
    /// # Errors
    ///
    /// As for [`Self::open`].
    pub fn of_tests(self, env: &Env) -> Result<Site> {
        let mut site = Site { below: TEST, feed: None, before: None, unseen: None, ..self };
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
        let public = self.key.public();
        match (&self.place, &feed) {
            (Place::Folder(_), feed) => {
                self.unseen = self.compare_with_served(env, feed.as_ref(), &address)?;
            }
            (Place::GitHub(pages), Some(feed)) => {
                let mut keys = self.keys_before()?;
                keys.push(public);
                pages.check_is_newest(self.below, feed, |former| {
                    keys.iter().any(|key| former.was_signed_by(key))
                })?;
            }
            (Place::GitHub(_), None) => {}
        }
        if let Some(feed) = &feed
            && !feed.is_signed_by(&public)
        {
            self.before = Some(self.key_before(env, feed)?);
        }
        self.feed = feed;
        Ok(())
    }

    /// Checks that the address does not serve a newer feed than the folder
    /// has, as when another computer published last. Says why it could not be
    /// seen, if the folder has none.
    fn compare_with_served(
        &self,
        env: &Env,
        feed: Option<&Feed>,
        address: &str,
    ) -> Result<Option<String>> {
        let served = Address::new(address).and_then(|address| Feed::read(&address));
        let served = match served {
            Ok(served) => served,
            Err(why) => {
                if feed.is_none() {
                    return Ok(Some(why));
                }
                let text = format!("what is served now could not be compared: {why}");
                env.say.news(Tone::Notice, "note", &text, &[]);
                return Ok(None);
            }
        };
        let (Some(served), here) = (served, feed.map_or(0, Feed::version)) else { return Ok(None) };
        if served.version() <= here {
            return Ok(None);
        }
        Err(Error::new(format!("{address} serves a newer feed than {} has", self.shown()))
            .hint("Somebody published from elsewhere. Fetch the files that are served first."))
    }

    /// Checks that a feed may begin here, or goes on. One that is begun anew
    /// for an app that people have says nothing of the versions and the
    /// withdrawals there were. That of the test versions may begin whenever
    /// it is asked for.
    ///
    /// # Errors
    ///
    /// If it would begin, and nobody says that no version was out before.
    pub fn check_begins(&self, env: &Env) -> Result<()> {
        if self.feed.is_some() || self.is_first {
            return Ok(());
        }
        let shown = self.shown();
        let error = if let Some(why) = &self.unseen {
            let address = self.address();
            format!(
                "{shown} has no feed, and whether {address} serves one could not be seen: {why}"
            )
        } else if self.below.is_empty() && self.was_released()? {
            format!(
                "{shown} have no feed, and the repository has versions of the app in its releases"
            )
        } else {
            return Ok(());
        };
        let error = Error::new(error);
        let question = format!(
            "{}.\nWas no version ever published there, so that this is the first?",
            error.message
        );
        match env.say.insist(&question) {
            Some(true) => Ok(()),
            Some(false) => Err(Error::new("the feed that was published last is not here").hint(
                match &self.place {
                    Place::Folder(_) => {
                        format!("Fetch the files it is made of into {shown} first.")
                    }
                    Place::GitHub(_) => {
                        format!("Put the last commit of the branch {BRANCH} back first.")
                    }
                },
            )),
            None => Err(error.hint(format!(
                "If no version was ever published there, say so: `dukovo publish --{FIRST}`"
            ))),
        }
    }

    /// The keys the app had before its key, which the links beside
    /// `bundle.toml` say.
    fn keys_before(&self) -> Result<Vec<PublicKey>> {
        let public = self.key.public();
        let path = self.project.folder.join(rollover::FILE);
        let text = outside::read_if_there(&path, rollover::FILE_MAX)?.unwrap_or_default();
        let links = if text.is_empty() { Ok(Vec::new()) } else { rollover::read(&text) }
            .map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
        let id = &self.project.bundle.id;
        let from = links.iter().map(|link| link.from);
        Ok(from.filter(|from| rollover::chain(&links, id, from, &public, None).is_ok()).collect())
    }

    /// The key that signed `feed` before the app moved to its key.
    fn key_before(&self, env: &Env, feed: &Feed) -> Result<SecretKey> {
        let from = self.keys_before()?.into_iter().find(|from| feed.is_signed_by(from));
        let from = from.ok_or_else(|| {
            Error::new("the feed is signed with another key than the one bundle.toml names").hint(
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

    /// The file of `version` as it is at the place, if it is there and the one
    /// the feed lists.
    fn file_there(&self, version: &Version) -> Result<Option<Vec<u8>>> {
        let path = format!("{}{}", self.below, Feed::file_of(version));
        let bytes = self.place.read(&path, version.length)?;
        Ok(bytes.filter(|bytes| is_file_of(version, bytes)))
    }

    /// The file of `version` from its release.
    fn file_released(&self, version: &Version) -> Result<Vec<u8>> {
        let gone = format!("the file of {} is no longer at {}", version.version, self.address());
        let Place::GitHub(pages) = &self.place else { return Err(Error::new(gone)) };
        let bytes =
            outside::read_bytes(&self.fetch_released(pages, &version.version)?, version.length)?;
        if !is_file_of(version, &bytes) {
            return Err(Error::new(format!("{gone}, and its release has another one")));
        }
        Ok(bytes)
    }

    /// Fetches the file of `version` in its release, and gives where it is.
    fn fetch_released(&self, pages: &GitHub, version: &str) -> Result<PathBuf> {
        let folder = self.work()?.join("released");
        let name = crate::pack::file_name(&self.project, version);
        std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        pages.fetch_released(&tag_of(version), &name, &folder)?;
        Ok(folder.join(name))
    }

    /// The folder of what is made for a publish, below the project's own
    /// build, where nobody else writes.
    fn work(&self) -> Result<PathBuf> {
        let folder = self.project.folder.join("target").join("dukovo");
        std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        Ok(folder)
    }

    /// The manifest of the version people get, if one is out and its file is
    /// still somewhere.
    ///
    /// # Errors
    ///
    /// If its file does not read.
    pub fn newest_manifest(&self, env: &Env) -> Result<Option<String>> {
        let Some(newest) = self.newest() else { return Ok(None) };
        let bytes = match self.file_there(&newest)? {
            Some(bytes) => bytes,
            None => match self.file_released(&newest) {
                Ok(bytes) => bytes,
                Err(why) => {
                    let text = format!("nothing to compare this version with: {}", why.message);
                    env.say.news(Tone::Notice, "note", &text, &[]);
                    return Ok(None);
                }
            },
        };
        let read = dkv::zip::Archive::read(bytes.as_slice()).and_then(|archive| {
            let entry = archive.file(dkv::MANIFEST).ok_or("it has no manifest")?;
            let text = archive.read_small(entry, dkv::signed::MANIFEST_MAX)?;
            String::from_utf8(text).map_err(|why| why.to_string())
        });
        read.map(Some).map_err(|why| Error::new(format!("{}: {why}", newest.path)))
    }

    /// The page at the place, if it is one that somebody else wrote, which is
    /// theirs to keep.
    ///
    /// # Errors
    ///
    /// If it cannot be read.
    pub fn check_page(&self) -> Result<()> {
        if !self.publish.page || self.page()?.is_none_or(|page| page::is_ours(&page)) {
            return Ok(());
        }
        Err(Error::new(format!("{} has a page that `dukovo` did not write", self.shown())).hint(
            "`page = false` below [publish] in bundle.toml keeps it. Or give the app a folder of \
             its own, at the end of `address`.",
        ))
    }

    /// The page there is.
    fn page(&self) -> Result<Option<String>> {
        let page = self.place.read(&format!("{}{}", self.below, page::FILE), page::MOST)?;
        Ok(page.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// The time the next feed counts from: this computer's, or that of the
    /// last feed when it is a little later, as a feed that ends before the
    /// last one keeps updates from people.
    fn time(&self, env: &Env) -> Result<i64> {
        let now = i64::try_from(times::now()).unwrap_or(i64::MAX);
        let last = self.feed.as_ref().map_or(0, Feed::version);
        let last = i64::try_from(last).unwrap_or(i64::MAX);
        if last <= now.saturating_add(AHEAD_MOST) {
            return Ok(now.max(last));
        }
        // The clock of a job is GitHub's, which is right.
        if is_a_job() {
            return Ok(now);
        }
        let [today, then] = [now, last].map(|time| times::date(time.unsigned_abs()));
        let error = Error::new(format!(
            "this computer's clock says {today}, and the feed was last signed on {then}"
        ));
        let right = env.say.insist(&format!("{}. Is it {today}?", error.message));
        if right == Some(true) {
            return Ok(now);
        }
        Err(error.hint("Set the clock. A feed that is signed too early ends too early."))
    }

    /// Signs the feed with `changes` and puts it out with all that is beside
    /// it. `new` is what a new version brings; without it the page keeps the
    /// pictures it has. Gives the version people get from now on.
    ///
    /// # Errors
    ///
    /// If the feed cannot be made or put there, or somebody else signed it
    /// since it was read.
    pub fn put(
        &mut self,
        env: &Env,
        changes: Changes,
        new: Option<New<'_>>,
        why: &str,
    ) -> Result<Option<String>> {
        let keys = Keys::new(&self.key, self.before.as_ref()).map_err(Error::new)?;
        let term = Term { now: self.time(env)?, days: DAYS, kept: KEPT };
        // Until the note is written, this is the only one here that signs.
        let _turn = Note::turn(&env.home, &self.project.bundle.id, &self.address())?;
        self.check_is_unchanged()?;
        let is_renewal = changes.add.is_empty() && changes.withdraw.is_empty();
        let made =
            bundle_feed::make(self.feed.as_ref(), changes, &keys, term).map_err(Error::new)?;
        // From here on the versions are those of the new feed.
        let old = self.feed.replace(made.feed.clone());
        let (pictures, made_of) = new.map(|new| (new.pictures, new.made_of)).unzip();
        let beside = if is_renewal {
            Ok((Beside::default(), self.newest().map(|newest| newest.version)))
        } else {
            self.beside(env, &made, pictures)
        };
        let (beside, gets) = match beside {
            Ok(beside) => beside,
            Err(error) => {
                self.feed = old;
                return Err(error);
            }
        };
        let (why, made_of) = (why.to_string(), made_of.flatten());
        let change = Change { below: self.below, made: &made, beside, why, made_of };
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
        note.keep(&env.home)?;
        Ok(gets)
    }

    /// Checks that a folder still has the feed that was read. The branch of
    /// GitHub's pages is held to it as it is written.
    fn check_is_unchanged(&self) -> Result<()> {
        if matches!(self.place, Place::GitHub(_)) {
            return Ok(());
        }
        let there = Feed::read(&Below(&self.place, self.below)).map_err(Error::new)?;
        if there.as_ref().map(Feed::version) == self.feed.as_ref().map(Feed::version) {
            return Ok(());
        }
        Err(Error::new(format!("the feed in {} changed since this began", self.shown()))
            .hint("Somebody published at the same time. Nothing was changed: run it again."))
    }

    /// The files beside the feed that `made` holds, and those that go: the
    /// newest version under the app's own name, and the page. With them goes
    /// the version that people get. It is none when the file of the one they
    /// would get is gone: whatever is withdrawn is, all the same.
    fn beside(
        &self,
        env: &Env,
        made: &bundle_feed::Made,
        pictures: Option<&Path>,
    ) -> Result<(Beside, Option<String>)> {
        let name = format!("{}.{}", self.project.program(), dkv::EXTENSION);
        let mut beside = Beside::default();
        let mut newest = self.newest();
        let mut bytes = None;
        if let Some(newest) = &newest {
            let path = Feed::file_of(newest);
            let new = made.put.iter().find(|(put, _)| *put == path);
            bytes = match new {
                Some((_, bytes)) => Some(bytes.clone()),
                None => self.file_there(newest)?,
            };
            if bytes.is_none() {
                match self.file_released(newest) {
                    // Computers fetch it at its old path again.
                    Ok(released) => {
                        beside.files.push((path, released.clone()));
                        bytes = Some(released);
                    }
                    Err(why) => {
                        env.say.news(Tone::Notice, "note", &why.message, &[]);
                    }
                }
            }
        }
        newest = newest.filter(|_| bytes.is_some());
        let old = self.page()?;
        let is_theirs = old.as_deref().is_some_and(|old| !page::is_ours(old));
        if is_theirs && self.publish.page {
            let text = "the page there is not one that `dukovo` wrote, and stays as it is";
            env.say.news(Tone::Notice, "note", text, &[]);
        } else if self.publish.page {
            let page = page::Page {
                project: &self.project,
                address: &self.address(),
                key: &self.key.public(),
                newest: newest.as_ref().zip(bytes.as_deref()),
                versions: &self.versions(),
                is_test: self.below == TEST,
            };
            let html = page.html(pictures, old.as_deref())?;
            beside.files.push((page::FILE.to_string(), html.into_bytes()));
        } else if !is_theirs {
            beside.gone.push(page::FILE.to_string());
        }
        match bytes {
            Some(bytes) => beside.files.push((name, bytes)),
            None => beside.gone.push(name),
        }
        Ok((beside, newest.map(|newest| newest.version)))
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

    /// Whether the version's file, which has `length` bytes and the SHA-256
    /// `sha256`, is in the release of `version` on GitHub.
    ///
    /// # Errors
    ///
    /// If the release has another file of that name, or GitHub cannot be
    /// asked.
    pub fn is_released(&self, version: &str, length: u64, sha256: &str) -> Result<bool> {
        let Place::GitHub(pages) = &self.place else { return Ok(false) };
        let (tag, name) = (tag_of(version), crate::pack::file_name(&self.project, version));
        if !pages.has_release(&tag, &name)? {
            return Ok(false);
        }
        let file = self.fetch_released(pages, version)?;
        // One that is longer is another too.
        let released = outside::read_bytes(&file, length);
        if released.is_ok_and(|bytes| crate::hash::hex(&dkv::sums::sha256(&bytes)) == sha256) {
            return Ok(true);
        }
        let hint = if self.listed(version).is_some() {
            "Take the file out of the release and run the command again, which puts the version's \
             own there."
        } else {
            "The version was out before. Give the app a higher version."
        };
        Err(Error::new(format!("the release {tag} has another {name}")).hint(hint))
    }

    /// Makes the release of `version`, which is out, if it has none yet, and
    /// says whether it did.
    ///
    /// # Errors
    ///
    /// If GitHub cannot be asked, or refuses, or the release has another file
    /// than the feed lists.
    pub fn repair(&self, version: &str, commit: &str) -> Result<bool> {
        let (Place::GitHub(pages), Some(listed)) = (&self.place, self.listed(version)) else {
            return Ok(false);
        };
        if self.is_released(version, listed.length, &listed.sha256)? {
            return Ok(false);
        }
        let Some(bytes) = self.file_there(&listed)? else { return Ok(false) };
        let file = self.work()?.join(crate::pack::file_name(&self.project, version));
        outside::replace(&file, &bytes)?;
        // More may have been committed since.
        let made_of = pages.commit_of(&tag_of(version))?;
        let commit = made_of.as_deref().unwrap_or(commit);
        self.release(version, commit, listed.notes.as_deref(), &file)?;
        Ok(true)
    }

    /// Whether the address serves the feed as it is now.
    #[must_use]
    pub fn is_served(&self) -> bool {
        let served = Address::new(&self.address()).and_then(|address| Feed::read(&address));
        let (Some(feed), Ok(Some(served))) = (&self.feed, served) else { return false };
        served.version() >= feed.version() && served.was_signed_by(&self.key.public())
    }

    /// Whether the repository has a release of the app: it was published,
    /// whatever its pages have now.
    ///
    /// # Errors
    ///
    /// If GitHub cannot be asked.
    pub fn was_released(&self) -> Result<bool> {
        match &self.place {
            Place::GitHub(pages) => pages.has_released(self.project.program()),
            Place::Folder(_) => Ok(false),
        }
    }

    /// Sees to it that the address serves what was put there, and says
    /// whether it does by now.
    ///
    /// # Errors
    ///
    /// If GitHub cannot be asked.
    pub fn serve(&self, env: &Env) -> Result<bool> {
        let address = self.address();
        let Place::GitHub(pages) = &self.place else {
            let is_served = self.is_served();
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
            if self.is_served() {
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

/// Whether `bytes` are the file of `version`, as the feed lists it.
fn is_file_of(version: &Version, bytes: &[u8]) -> bool {
    crate::hash::hex(&dkv::sums::sha256(bytes)) == version.sha256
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
