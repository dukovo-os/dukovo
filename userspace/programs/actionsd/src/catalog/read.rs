// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading an app from its folder.
//!
//! The folder of a person's own app is in their home, where any program of
//! theirs can put another folder in its place. So nothing of it is taken on
//! trust: the list of its files must be signed by the key bundled(8) gave,
//! the manifest and each translation must be the files the list names, and
//! the manifest must be of the ID and version bundled gave. An app of the
//! sealed image has the same list without a signature: the image's own seal
//! is for all that is in it.

use std::io;

use dkv::develop::{FromFolder, id_of};
use dkv::signed::{self, LIST_MAX, MANIFEST_MAX, SIGNATURE_MAX};
use dkv::sums::{self, Entry};
use manifest::bundle::Manifest;
use manifest::bundle::actions::Actions;

use super::label::{self, Messages, Texts};
use super::{App, From, Installed, Source};
use crate::who::AppKey;

/// Reads at most `most` bytes of the file at `path` in `folder`, failing
/// when it holds more.
pub type ReadFile<'a> = dyn Fn(&str, &str, u64) -> io::Result<Vec<u8>> + 'a;

/// The largest list of files read: room for some 300,000 of them, far more
/// than an app holds.
const LIST_MOST: u64 = 32 << 20;
const _: () = assert!(LIST_MOST <= LIST_MAX);

/// Where the sealed image has the folders of its apps, each called as its ID.
const SEALED: &str = "/system/resources/actions/apps";

/// The most translation files of one app that are read, and the most bytes
/// of them all: room for a hundred languages and more.
const TRANSLATIONS_MOST: usize = 256;
const TRANSLATION_BYTES_MOST: u64 = 4 << 20;

/// Reads the file at `path`, a relative one, beneath `folder`, through no
/// link, and only if it is a plain file of at most `most` bytes: a named
/// pipe put in an app's place would otherwise hold the service.
///
/// # Errors
///
/// What opening or reading it gives.
pub fn read_file(folder: &str, path: &str, most: u64) -> io::Result<Vec<u8>> {
    let mut dir = sysapi::dir::Dir::open(folder)?;
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return dir.read(part, most).map(|(bytes, _)| bytes);
        }
        dir = dir.dir_at(part)?;
    }
    Err(io::ErrorKind::NotFound.into())
}

/// An app that offers something, and the words of its languages.
pub(super) type Offered = Box<(App, Texts)>;

/// What reading each app needs.
pub(super) struct Reader<'a> {
    languages: Vec<label::Language>,
    open: &'a ReadFile<'a>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(languages: &[String], open: &'a ReadFile<'a>) -> Reader<'a> {
        Reader { languages: label::languages(languages), open }
    }

    fn file(&self, folder: &str, path: &str, most: u64) -> Result<Vec<u8>, String> {
        (self.open)(folder, path, most).map_err(|e| format!("{path}: {e}"))
    }

    /// The app of `source`, and what it offers, if anything: for one that
    /// offers nothing none of its translation files is read. A translation
    /// left out is said in `problems`.
    pub(super) fn app(
        &self,
        source: &Source,
        problems: &mut Vec<String>,
    ) -> Result<(Installed, Option<Offered>), String> {
        let (manifest, listed) = self.manifest(source)?;
        let id = source.id.split_once('@').map_or(source.id.as_str(), |(id, _)| id);
        // One that runs from its developer's folder has the ID of its
        // release in the manifest there, and a word behind its name
        // everywhere (ADR 1244).
        let from_folder = FromFolder::of(id);
        let named = match from_folder {
            Some(what) => id_of(&manifest.id.0, what),
            None => manifest.id.0.clone(),
        };
        let marked = |name: String| name + from_folder.map_or("", FromFolder::mark);
        if named != id || manifest.version.0 != source.version {
            return Err("its manifest is of another app or version than the one installed".into());
        }
        let offers = |actions: &Actions| !actions.list.is_empty() || !actions.skills.is_empty();
        let clients = manifest.actions.iter().flat_map(|actions| &actions.client);
        let clients = clients.filter_map(|name| manifest.programs.get(name));
        let mut installed = Installed {
            name: String::new(),
            version: source.version.clone(),
            folder: source.folder.clone().into(),
            // For every kind of machine: only this one's are ever run here.
            clients: clients.flat_map(|one| one.path.iter()).map(|(_, at)| at.0.clone()).collect(),
        };
        let Some(actions) = manifest.actions.clone().filter(offers) else {
            installed.name = marked(label::plain_name(&manifest, &self.languages));
            return Ok((installed, None));
        };
        let short = manifest.short_name().ok_or("it has no short name")?.to_owned();
        let files = self.translations(source, &listed, problems);
        let messages = Messages::new(&self.languages, &files);
        let (name, texts) = label::texts(&manifest, &short, &self.languages, &files, &messages);
        let name = marked(name);
        let app = App {
            key: AppKey { id: source.id.clone(), key: source.key.clone() },
            name: name.clone(),
            version: source.version.clone(),
            short,
            from: source.from,
            folder: installed.folder.clone(),
            actions,
        };
        installed.name = name;
        Ok((installed, Some(Box::new((app, texts)))))
    }

    /// The checked manifest, and the list it is in, which is signed but for
    /// the sealed image's apps.
    fn manifest(&self, source: &Source) -> Result<(Manifest, Vec<Entry>), String> {
        let folder = source.folder.as_str();
        if source.from == From::Sealed {
            if folder != format!("{SEALED}/{}", source.id) {
                return Err("it is said to be of the sealed image, and is not in it".into());
            }
            let list = self.file(folder, sums::LIST, LIST_MOST)?;
            let list = str::from_utf8(&list).map_err(|_| format!("{}: not text", sums::LIST))?;
            return self.listed_manifest(folder, sums::read(list)?);
        }
        let signature = self.file(folder, sums::SIGNATURE, SIGNATURE_MAX)?;
        let list = self.file(folder, sums::LIST, LIST_MOST)?;
        let (key, _, listed) = signed::check_list(&list, &signature)?;
        if key.encoded() != source.key {
            return Err("its folder is signed by another key than the one installed".into());
        }
        self.listed_manifest(folder, listed)
    }

    /// The manifest as `listed` has it, with that list.
    fn listed_manifest(
        &self,
        folder: &str,
        listed: Vec<Entry>,
    ) -> Result<(Manifest, Vec<Entry>), String> {
        let bytes = self.file(folder, dkv::MANIFEST, MANIFEST_MAX)?;
        let manifest = signed::manifest_of(&bytes, &listed)?;
        Ok((manifest, listed))
    }

    /// The app's own translations, `i18n/LANGUAGE/*.ftl`, as the list names
    /// them.
    fn translations(
        &self,
        source: &Source,
        listed: &[Entry],
        problems: &mut Vec<String>,
    ) -> Vec<(label::Language, String)> {
        let mut files = Vec::new();
        let mut room = TRANSLATION_BYTES_MOST;
        let named = listed.iter().filter_map(|entry| {
            let (language, file) = entry.path.strip_prefix("i18n/")?.split_once('/')?;
            let is_ftl = !file.contains('/') && file.strip_suffix(".ftl").is_some();
            let language = language.parse::<label::Language>().ok().filter(|_| is_ftl)?;
            Some((language, entry))
        });
        for (language, entry) in named.take(TRANSLATIONS_MOST) {
            let read = self.file(&source.folder, &entry.path, room).and_then(|bytes| {
                if sums::sha256(&bytes) != entry.sha256 {
                    return Err(format!("{}: changed since it was signed", entry.path));
                }
                room -= bytes.len() as u64;
                label::check(bytes).map_err(|why| format!("{}: {why}", entry.path))
            });
            match read {
                Ok(text) => files.push((language, text)),
                Err(why) => problems.push(why),
            }
        }
        files
    }
}
