// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a new release makes of the settings an older one left (ADR 1362).
//! Spark asks [`settle`] of each default setting at the first start of a
//! release, before any service starts: a file that nobody edited takes
//! the release's own text; an edited service file is merged with it, key
//! by key; any other edited file stays, with the release's beside it.
//!
//! A merge goes by three texts: the one the edited file began as, which
//! an earlier release shipped, the file, and the new release's. What the
//! administrator changed stays, a right they took away included, and
//! every other key says what the new release says. So a right in the
//! outcome is always one the new release ships for the service or one
//! the administrator's own file had: a merge adds none of its own. The
//! outcome is the new release's text, comments and all, with the
//! administrator's values set in it, and is read back and compared key by
//! key before it is taken.

use alloc::borrow::ToOwned;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Reverse;
use core::ops::Range;

use toml::Spanned;
use toml::de::{DeTable, DeValue};
use toml::{Table, Value};

use crate::service::{self, Override};

/// Where the system ships its default settings, beneath the root, as every
/// path here is.
pub const DEFAULTS: &str = "system/resources/default-settings";

/// What tells this release's default settings from another's.
pub const DEFAULTS_SUM: &str = "system/resources/default-settings.sum";

/// What earlier releases shipped as [`DEFAULTS`], by version.
pub const EARLIER: &str = "system/resources/earlier-settings";

/// Where the settings are.
pub const SETTINGS: &str = "system/settings";

/// The record of what the release that last brought the settings up to
/// date shipped: a copy of each default. It is among the settings so that
/// it goes back with them (ADR 0454).
pub const SHIPPED: &str = "system/settings/spark/shipped/files";

/// That release's [`DEFAULTS_SUM`], which says that the settings are up to
/// date with it: written last.
pub const SHIPPED_SUM: &str = "system/settings/spark/shipped/sum";

/// The [`DEFAULTS_SUM`] whose settings are all in place, but for the
/// record, which is written after it.
const BROUGHT: &str = "system/settings/spark/shipped/brought";

/// What the administrator is to be told of an update: a line for each
/// file of theirs it met. The health check tells it and removes it.
pub const TOLD: &str = "system/settings/spark/shipped/told";

/// The service files, among the settings.
const SERVICES: &str = "spark/services";

/// How deep the default settings' folders may nest.
const DEPTH: usize = 8;

/// The files, as [`bring_up_to_date`] needs them: Spark's root, or a test's.
pub trait Files {
    /// What the file at `path` holds; None if there is none, or a link.
    ///
    /// # Errors
    ///
    /// Why it cannot be read.
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String>;

    /// The names in the folder at `path`, each with whether it is a folder,
    /// links left out; none if it is not there.
    ///
    /// # Errors
    ///
    /// Why it cannot be listed.
    fn names(&self, path: &str) -> Result<Vec<(String, bool)>, String>;

    /// Has the file at `path` hold `bytes`: all of them or, if the power
    /// goes, what it held. A file that is there keeps its owner and mode,
    /// one that is not gets `like`'s, and folders on the way are made.
    ///
    /// # Errors
    ///
    /// Why it cannot be written.
    fn write(&mut self, path: &str, bytes: &[u8], like: &str) -> Result<(), String>;

    /// Has the file at `path` hold `bytes`, as [`Files::write`] does, but
    /// only [`Files::sync`] makes sure of it: until then a power cut can
    /// leave anything there.
    ///
    /// # Errors
    ///
    /// Why it cannot be written.
    fn write_soon(&mut self, path: &str, bytes: &[u8], like: &str) -> Result<(), String>;

    /// Removes the file at `path`, if there is one.
    ///
    /// # Errors
    ///
    /// Why it cannot be removed.
    fn remove(&mut self, path: &str) -> Result<(), String>;

    /// Waits until the disk holds all that was written.
    ///
    /// # Errors
    ///
    /// Why it does not.
    fn sync(&mut self) -> Result<(), String>;
}

/// What [`bring_up_to_date`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// How many files now say what this release ships, or were merged with
    /// it.
    pub updated: usize,
    /// What the administrator is told: a line for each file of theirs.
    pub told: Vec<String>,
    /// What went wrong, a line for each file left as it was. With any, the
    /// next start tries again.
    pub failed: Vec<String>,
}

/// Brings the settings an older release left up to date with this one's:
/// each default setting as [`settle`] says and each service file as
/// [`settle_service`] does. None when this release did so before.
///
/// The power can go at any point. Each setting is written whole, by the
/// record of the release before, and a start that finds some of them done
/// does it all again, which changes nothing that is done. Only once
/// [`BROUGHT`] says that all are does the new record take the old one's
/// place, and [`SHIPPED_SUM`] says when that is whole.
///
/// # Errors
///
/// Why this release's default settings cannot be read. One file that
/// cannot be is in [`Done::failed`].
pub fn bring_up_to_date(files: &mut dyn Files) -> Result<Option<Done>, String> {
    let Some(sum) = files.read(DEFAULTS_SUM)? else { return Ok(None) };
    if files.read(SHIPPED_SUM)?.as_ref() == Some(&sum) {
        return Ok(None);
    }
    let mut versions: Vec<String> =
        files.names(EARLIER)?.into_iter().filter(|(_, folder)| *folder).map(|(v, _)| v).collect();
    versions.sort();
    let mut paths = Vec::new();
    list(files, DEFAULTS, "", DEPTH, &mut paths)?;
    let mut done = Done::default();
    // What a start before this one, which the power cut short, was to tell.
    if let Some(told) = files.read(TOLD)? {
        done.told = String::from_utf8_lossy(&told).lines().map(ToOwned::to_owned).collect();
    }
    if files.read(BROUGHT)?.as_ref() != Some(&sum) {
        for path in &paths {
            if let Err(why) = bring(files, path, &versions, &mut done) {
                done.failed.push(format!("{path}: {why}"));
            }
        }
        // With one left as it was, the next start needs the old record.
        if !done.failed.is_empty() {
            return Ok(Some(done));
        }
        files.write(BROUGHT, &sum, DEFAULTS_SUM)?;
    }
    for path in &paths {
        if let Err(why) = record(files, path) {
            done.failed.push(format!("{path}: {why}"));
        }
    }
    if done.failed.is_empty() {
        files.sync()?;
        files.write(SHIPPED_SUM, &sum, DEFAULTS_SUM)?;
    }
    Ok(Some(done))
}

/// What going back to a release that does not know of [`bring_up_to_date`]
/// goes by.
#[derive(Clone, Copy, Debug)]
pub struct Older<'a> {
    /// The default settings that release ships.
    pub defaults: &'a str,
    /// The settings from before the update from it, if they are kept.
    pub before: Option<&'a str>,
}

/// Takes [`bring_up_to_date`] back before a restart into `older`, a release
/// that would read this one's files as they are: 1.0.0-alpha.1 and before.
/// A file nobody has touched since the update is what it was before it; one
/// that was edited since is merged with the older release's own, as an
/// update merges it with a newer one's. What this release added and
/// nobody touched goes. What went wrong, a line for each file left as it
/// is.
///
/// The record goes first: should this release start again after all, it
/// brings the settings up to date again.
///
/// # Errors
///
/// Why the settings cannot be listed or the record cannot be removed: then
/// nothing has changed.
pub fn take_back(files: &mut dyn Files, older: Older<'_>) -> Result<Vec<String>, String> {
    let mut versions = Vec::new();
    for (version, folder) in files.names(EARLIER)? {
        if folder {
            versions.push(version);
        }
    }
    let mut paths = Vec::new();
    list(files, DEFAULTS, "", DEPTH, &mut paths)?;
    files.remove(SHIPPED_SUM)?;
    files.remove(BROUGHT)?;
    files.sync()?;
    let mut failed = Vec::new();
    for path in paths {
        if let Err(why) = take_one_back(files, &path, &versions, older) {
            failed.push(format!("{path}: {why}"));
        }
    }
    files.remove(TOLD)?;
    files.sync()?;
    Ok(failed)
}

/// [`take_back`] for the setting `path`.
fn take_one_back(
    files: &mut dyn Files,
    path: &str,
    versions: &[String],
    older: Older<'_>,
) -> Result<(), String> {
    let at = format!("{SETTINGS}/{path}");
    files.remove(&format!("{SHIPPED}/{path}"))?;
    let ours = files.read(&format!("{DEFAULTS}/{path}"))?.ok_or("the default setting is gone")?;
    let Some(now) = files.read(&at)? else { return Ok(()) };
    let theirs = files.read(&format!("{}/{path}", older.defaults))?;
    let was = match older.before {
        Some(before) => files.read(&format!("{before}/{path}"))?,
        None => None,
    };
    let text = |bytes: &Vec<u8>| String::from_utf8(bytes.clone()).ok();
    let name = service_name(path);
    let over_path = name.map(override_path);
    let over = match &over_path {
        Some(over) => files.read(&format!("{SETTINGS}/{over}"))?,
        None => None,
    };
    let over_was = match (&over_path, older.before) {
        (Some(over), Some(before)) => files.read(&format!("{before}/{over}"))?,
        _ => None,
    };
    // What the update made of the file as it was, to tell whether anyone
    // has touched it since.
    if let Some(was) = &was {
        let mut bases = Vec::new();
        for version in versions {
            bases.extend(files.read(&format!("{EARLIER}/{version}/{path}"))?);
        }
        let made = made_of(name, was, over_was.as_deref(), &ours, &bases);
        if made.0 == now && made.1 == over {
            if now != *was {
                files.write(&at, was, &at)?;
            }
            if let (Some(over_path), Some(over_was)) = (&over_path, &over_was)
                && over.as_ref() != Some(over_was)
            {
                let over_at = format!("{SETTINGS}/{over_path}");
                files.write(&over_at, over_was, &over_at)?;
            }
            return Ok(());
        }
    }
    let Some(theirs) = theirs else {
        if now == ours {
            files.remove(&at)?;
        }
        return Ok(());
    };
    let (Some(now_text), Some(theirs_text), Some(ours_text)) =
        (text(&now), text(&theirs), text(&ours))
    else {
        if now == ours {
            files.write(&at, &theirs, &at)?;
        }
        return Ok(());
    };
    let over_text = over.as_ref().and_then(text);
    let settled = match name {
        Some(name) => {
            settle_service(name, &now_text, over_text.as_deref(), &theirs_text, &ours_text)
        }
        None => ServiceSettled { file: settle(&now_text, &theirs_text, &[&ours_text]), over: None },
    };
    if let (Some(over), Some(over_path)) = (&settled.over, &over_path) {
        let over_at = format!("{SETTINGS}/{over_path}");
        files.write(&over_at, over.as_bytes(), &over_at)?;
    }
    if let Some(text) = &settled.file.write {
        files.write(&at, text.as_bytes(), &at)?;
    }
    Ok(())
}

/// What the update made of a file that said `was`, with `over_was` over it,
/// and of that override, in the release that ships `ours`.
fn made_of(
    service: Option<&str>,
    was: &[u8],
    over_was: Option<&[u8]>,
    ours: &[u8],
    bases: &[Vec<u8>],
) -> (Vec<u8>, Option<Vec<u8>>) {
    let same = || (was.to_vec(), over_was.map(<[u8]>::to_vec));
    let text = |bytes| core::str::from_utf8(bytes).ok();
    let texts: Option<Vec<&str>> = bases.iter().map(|base| text(base)).collect();
    let (Some(was_text), Some(ours_text), Some(bases)) = (text(was), text(ours), texts) else {
        return if bases.iter().any(|base| base == was) {
            (ours.to_vec(), over_was.map(<[u8]>::to_vec))
        } else {
            same()
        };
    };
    if was == ours {
        return same();
    }
    let settled = match service {
        Some(name) => {
            let base = nearest(was_text, ours_text, &bases);
            settle_service(name, was_text, over_was.and_then(text), ours_text, base)
        }
        None => ServiceSettled { file: settle(was_text, ours_text, &bases), over: None },
    };
    let file = settled.file.write.map_or_else(|| was.to_vec(), String::into_bytes);
    (file, settled.over.map(String::into_bytes).or_else(|| over_was.map(<[u8]>::to_vec)))
}

/// The service whose file the setting `path` is.
fn service_name(path: &str) -> Option<&str> {
    path.strip_prefix(SERVICES)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|file| file.strip_suffix(".toml"))
        .filter(|name| service::check_name(name).is_ok())
}

/// The setting that is service `name`'s override.
fn override_path(name: &str) -> String {
    format!("{SERVICES}/{}/{name}.toml", service::OVERRIDES)
}

/// Adds the files in the folder `at` beneath `top`, and in those in it to
/// `depth` levels, to `out`.
fn list(
    files: &dyn Files,
    top: &str,
    at: &str,
    depth: usize,
    out: &mut Vec<String>,
) -> Result<(), String> {
    for (name, folder) in files.names(&format!("{top}/{at}"))? {
        if !folder {
            out.push(format!("{at}{name}"));
        } else if depth > 1 {
            list(files, top, &format!("{at}{name}/"), depth - 1, out)?;
        }
    }
    Ok(())
}

/// Keeps what this release ships of the setting `path` for the next.
fn record(files: &mut dyn Files, path: &str) -> Result<(), String> {
    let (default, shipped) = (format!("{DEFAULTS}/{path}"), format!("{SHIPPED}/{path}"));
    let new = files.read(&default)?.ok_or("the default setting is gone")?;
    if files.read(&shipped)?.as_ref() != Some(&new) {
        files.write_soon(&shipped, &new, &default)?;
    }
    Ok(())
}

/// Brings the setting `path` up to date.
fn bring(
    files: &mut dyn Files,
    path: &str,
    versions: &[String],
    done: &mut Done,
) -> Result<(), String> {
    let (default, at) = (format!("{DEFAULTS}/{path}"), format!("{SETTINGS}/{path}"));
    let shipped = format!("{SHIPPED}/{path}");
    let new = files.read(&default)?.ok_or("the default setting is gone")?;
    let was = files.read(&shipped)?;
    // The record says what the file began as. Only without one do the
    // earlier releases' texts have to tell: beside a record they could
    // pass a right that was taken away since for one never there.
    let mut bases: Vec<Vec<u8>> = was.iter().cloned().collect();
    if bases.is_empty() {
        for version in versions {
            bases.extend(files.read(&format!("{EARLIER}/{version}/{path}"))?);
        }
    }
    match files.read(&at)? {
        Some(mine) if mine != new => {
            bring_text(files, path, &mine, &new, &bases, was.is_some(), done)?;
        }
        Some(_) => {}
        // Spark has added what was missing, so a link stands there.
        None if bases.iter().any(|base| *base != new) => {
            tell(files, done, format!("/{at}: it is a link, so what it leads to stays as it is"))?;
        }
        None => {}
    }
    Ok(())
}

/// Has the administrator told `line`, once.
fn tell(files: &mut dyn Files, done: &mut Done, line: String) -> Result<(), String> {
    if !done.told.contains(&line) {
        done.told.push(line);
        files.write(TOLD, (done.told.join("\n") + "\n").as_bytes(), DEFAULTS_SUM)?;
    }
    Ok(())
}

/// The part of [`bring`] for a setting that says something else than this
/// release's. `recorded` says that `bases` is what it began as.
fn bring_text(
    files: &mut dyn Files,
    path: &str,
    mine: &[u8],
    new: &[u8],
    bases: &[Vec<u8>],
    recorded: bool,
    done: &mut Done,
) -> Result<(), String> {
    let at = format!("{SETTINGS}/{path}");
    let text = |bytes| core::str::from_utf8(bytes).ok();
    let texts: Option<Vec<&str>> = bases.iter().map(|base| text(base)).collect();
    let (Some(mine), Some(new), Some(bases)) = (text(mine), text(new), texts) else {
        // Not text: one an earlier release shipped is replaced.
        if bases.iter().any(|base| base == mine) {
            files.write(&at, new, &at)?;
            done.updated += 1;
        }
        return Ok(());
    };
    let service = service_name(path);
    let over_at = service.map(|name| format!("{SETTINGS}/{}", override_path(name)));
    let settled = match (service, &over_at) {
        (Some(name), Some(over_at)) => {
            // One that is not text is Spark's to complain of.
            let over = files.read(over_at)?.and_then(|over| String::from_utf8(over).ok());
            let base = match bases.as_slice() {
                [base] if recorded => base,
                bases => nearest(mine, new, bases),
            };
            settle_service(name, mine, over.as_deref(), new, base)
        }
        _ => ServiceSettled { file: settle(mine, new, &bases), over: None },
    };
    let (before, default) = (format!("{at}.before"), format!("{at}.default"));
    if let Some(told) = &settled.file.told {
        tell(files, done, format!("/{at}: {told}"))?;
    }
    if let (Some(over), Some(over_at)) = (&settled.over, &over_at) {
        if let Some(old) = files.read(over_at)? {
            files.write(&format!("{over_at}.before"), &old, over_at)?;
        }
        files.write(over_at, over.as_bytes(), over_at)?;
    }
    if settled.file.edited {
        if settled.file.told.is_some() {
            files.write(&default, new.as_bytes(), &at)?;
        }
    } else {
        files.remove(&default)?;
    }
    if let Some(text) = &settled.file.write {
        if settled.file.edited {
            files.write(&before, mine.as_bytes(), &at)?;
        }
        files.write(&at, text.as_bytes(), &at)?;
        done.updated += 1;
    }
    Ok(())
}

/// A key's path from the top of a file: `permissions`, `files`, `read`.
type Path = Vec<String>;

/// The values of a file, by their paths: every key but the tables that
/// only hold others.
type Leaves = BTreeMap<Path, Value>;

/// The lists outside `permissions` whose order says nothing, so that what
/// the administrator and the release each added goes in side by side.
const SETS: [&str; 4] = ["requires", "wants", "after", "groups"];

/// The keys that say what runs, and as whom. A service whose file names
/// another program or account than the release's is the administrator's
/// own, and the rights the release gives its program are not for it.
const IDENTITY: [&str; 3] = ["program", "account", "container"];

/// The longest line a list is written on.
const WIDTH: usize = 80;

/// What becomes of a setting that is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// The file's new text, when it changes.
    pub write: Option<String>,
    /// Whether the administrator edited it. Its text from before an update
    /// that changes it is then kept beside it as `NAME.before`, and the
    /// new release's as `NAME.default`.
    pub edited: bool,
    /// What the administrator is told, when the update met their changes.
    pub told: Option<String>,
}

/// What becomes of a service's file and of its override.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceSettled {
    /// The file.
    pub file: Settled,
    /// The override's new text, when it changes.
    pub over: Option<String>,
}

/// What becomes of the setting `mine`, which is no service file, in a
/// release that ships `new`; earlier releases shipped `bases`.
pub fn settle(mine: &str, new: &str, bases: &[&str]) -> Settled {
    if mine == new {
        return Settled::default();
    }
    if bases.contains(&mine) {
        return Settled { write: Some(new.to_owned()), ..Settled::default() };
    }
    // With no text to tell by, or with one that is still the release's,
    // there is nothing new to tell of.
    if bases.is_empty() || bases.contains(&new) {
        return Settled { edited: true, ..Settled::default() };
    }
    Settled { write: None, edited: true, told: Some("it was edited, so it stays as it is".into()) }
}

/// What becomes of service `name`'s file `mine` and its override `over`
/// in a release that ships `new`, where the file began as `base`.
pub fn settle_service(
    name: &str,
    mine: &str,
    over: Option<&str>,
    new: &str,
    base: &str,
) -> ServiceSettled {
    let mut out = ServiceSettled::default();
    if base == new || same_but_enabled(mine, new) {
        // The file is of this release already, edited or not.
        out.file.edited = !same_but_enabled(mine, new);
        return out;
    }
    let edited = !same_but_enabled(mine, base);
    out.file.edited = edited;
    let merged = merge(base, mine, new);
    let new_over = over.map(|over| merge_override(base, mine, over, new));
    let reads = |file: &str, over: Option<&str>| read(name, file, over);
    let after = new_over.as_ref().and_then(|o| o.as_ref().ok()).and_then(Option::as_deref);
    match merged {
        Ok(merged) => match reads(&merged.text, after.or(over)) {
            Ok(()) => {
                out.over = after.map(ToOwned::to_owned);
                out.file.told = edited.then(|| merged.said());
                out.file.write = Some(merged.text).filter(|text| text != mine);
            }
            // The override alone is in the way: it is the administrator's
            // to mend, and Spark says what is wrong with it.
            Err(why) if reads(&merged.text, None).is_ok() => {
                let over = format!("this release cannot read its override: {why}");
                out.file.told =
                    Some(if edited { format!("{}; {over}", merged.said()) } else { over });
                out.file.write = Some(merged.text).filter(|text| text != mine);
            }
            // The release's own file is the one known to work.
            Err(why) => {
                out.file.write = Some(as_on_as(mine, new));
                out.file.told = Some(format!(
                    "it was edited, and with the edits this release cannot read it ({why}): the \
                     release's own file takes its place"
                ));
            }
        },
        Err(why) if reads(mine, over).is_ok() => {
            out.file.told = Some(format!("it was edited, so it stays as it is: {why}"));
        }
        Err(why) => {
            out.file.write = Some(as_on_as(mine, new));
            out.file.told = Some(format!(
                "it was edited and this release cannot read it ({why}): the release's own file \
                 takes its place"
            ));
        }
    }
    if out.over.is_some() {
        let more = "lists in its override took in what the release changed in them";
        out.file.told = Some(match out.file.told.take() {
            Some(told) => format!("{told}; {more}"),
            None => more.into(),
        });
    }
    out
}

/// Whether service `name`'s file `text` with `over` over it is one Spark
/// would run, or why not.
fn read(name: &str, text: &str, over: Option<&str>) -> Result<(), String> {
    let over = over.map(Override::from_toml).transpose().map_err(|err| err.to_string())?;
    let file = service::from_toml_over(text, over.as_ref()).map_err(|err| err.to_string())?;
    file.check_links(name)?;
    file.check_certificates(name)?;
    file.check_people(name)?;
    file.check_container_places(name)
}

/// Whether the service files `a` and `b` are the same but for whether the
/// service is on, which `service enable` and the installer set.
fn same_but_enabled(a: &str, b: &str) -> bool {
    a == b || service::with_enabled(a, false) == service::with_enabled(b, false)
}

/// The release's file `new`, on or off as the administrator had it in
/// `mine`, which need not read.
fn as_on_as(mine: &str, new: &str) -> String {
    let on = match leaves(mine) {
        Ok(leaves) => leaves.get(&Path::from(["enabled".to_owned()])).and_then(Value::as_bool),
        Err(_) => mine
            .lines()
            .take_while(|line| !line.trim_start().starts_with('['))
            .filter_map(|line| line.split_once('='))
            .find(|(key, _)| key.trim() == "enabled")
            .map(|(_, value)| value.trim_start().starts_with("true")),
    };
    on.map_or_else(|| new.to_owned(), |on| service::with_enabled(new, on))
}

/// The text among `bases` and `new` that `mine` most likely began as: the
/// one it is, or else the one with the fewest lines between them. The
/// whole text tells more than its keys: a right taken out of one release's
/// file can leave another's keys, but not its comments. Between two as near,
/// it is the one that more keys differ from, so that what may be an edit
/// counts as one.
fn nearest<'a>(mine: &str, new: &'a str, bases: &[&'a str]) -> &'a str {
    let all = || bases.iter().copied().chain([new]);
    if let Some(same) = all().find(|text| same_but_enabled(mine, text)) {
        return same;
    }
    let keys = |text: &str| {
        service::changed_keys(mine, text).map_or(usize::MAX, |keys: Vec<String>| keys.len())
    };
    all().min_by_key(|text| (lines_apart(mine, text), Reverse(keys(text)))).unwrap_or(new)
}

/// How many lines only one of `a` and `b` has, wherever they stand.
fn lines_apart(a: &str, b: &str) -> usize {
    let mut count: BTreeMap<&str, isize> = BTreeMap::new();
    for line in a.lines() {
        *count.entry(line.trim_end()).or_default() += 1;
    }
    for line in b.lines() {
        *count.entry(line.trim_end()).or_default() -= 1;
    }
    count.values().map(|left| left.unsigned_abs()).sum()
}

/// A merged file.
struct Merged {
    text: String,
    /// The keys that say something else than the release's file.
    kept: Vec<String>,
}

impl Merged {
    /// What the administrator is told of it.
    fn said(&self) -> String {
        if self.kept.is_empty() {
            return "it was edited, but no setting in it: the release's own file takes its place"
                .into();
        }
        format!(
            "it was edited, so these settings stay as they were set: {}; the rest is the \
             release's",
            self.kept.join(", ")
        )
    }
}

/// `new` with what `mine` changed of `base`. A merge of the outcome gives
/// the same again, so one that was cut short can run anew.
fn merge(base: &str, mine: &str, new: &str) -> Result<Merged, String> {
    let (b, m, n) = (leaves(base)?, leaves(mine)?, leaves(new)?);
    let changed = |path: &Path| m.get(path) != b.get(path);
    if let Some(path) = m.keys().chain(b.keys()).find(|path| {
        IDENTITY.contains(&path[0].as_str()) && changed(path) && m.get(*path) != n.get(*path)
    }) {
        return Err(format!("it names another {} than the release's", path[0]));
    }
    let mut want = n.clone();
    let paths: BTreeSet<&Path> = b.keys().chain(m.keys()).collect();
    for path in paths {
        if changed(path) {
            match merged_value(path, b.get(path), m.get(path), n.get(path)) {
                Some(value) => want.insert(path.clone(), value),
                None => want.remove(path),
            };
        }
    }
    let mut text = new.to_owned();
    let mut kept = Vec::new();
    let paths: BTreeSet<&Path> = n.keys().chain(want.keys()).collect();
    for path in paths {
        let value = want.get(path);
        if value == n.get(path) {
            continue;
        }
        text = with_value(&text, path, value)?;
        kept.push(path.join("."));
    }
    Ok(Merged { text, kept })
}

/// `over`, an override, with the lists it sets brought up to the
/// release's: an override sets a list whole, so what the release added to
/// it since would be missing. None when nothing in it changes. `mine` is
/// the file it is set over.
fn merge_override(base: &str, mine: &str, over: &str, new: &str) -> Result<Option<String>, String> {
    let (b, m, o, n) = (leaves(base)?, leaves(mine)?, leaves(over)?, leaves(new)?);
    let own = |path: &&Path| {
        IDENTITY.contains(&path[0].as_str())
            && (o.get(*path).is_some_and(|value| b.get(*path) != Some(value))
                || m.get(*path) != b.get(*path))
    };
    if o.keys().chain(m.keys()).chain(b.keys()).any(|path| own(&path)) {
        return Ok(None);
    }
    let mut text = over.to_owned();
    for (path, value) in &o {
        if !is_set(path) || b.get(path) == n.get(path) {
            continue;
        }
        let merged = merged_value(path, b.get(path), Some(value), n.get(path));
        if let Some(merged) = merged.filter(|merged| merged != value) {
            text = with_value(&text, path, Some(&merged))?;
        }
    }
    Ok(Some(text).filter(|text| text != over))
}

/// Whether the list at `path` is one whose order says nothing.
fn is_set(path: &Path) -> bool {
    path[0] == "permissions" || (path.len() == 1 && SETS.contains(&path[0].as_str()))
}

/// The value at `path` where the administrator's, `mine`, is not the one
/// they began with, `base`: theirs, or for a list of permissions the
/// release's, `new`, without what they took out and with what they put in.
fn merged_value(
    path: &Path,
    base: Option<&Value>,
    mine: Option<&Value>,
    new: Option<&Value>,
) -> Option<Value> {
    fn list(value: Option<&Value>) -> Option<&[Value]> {
        value.map_or(Some(&[]), |value| value.as_array().map(Vec::as_slice))
    }
    let (Some(b), Some(m), Some(n)) = (list(base), list(mine), list(new)) else {
        return mine.cloned();
    };
    if !is_set(path) || mine.is_none() {
        return mine.cloned();
    }
    let stays = |value: &&Value| m.contains(value) || !b.contains(value);
    let mut out: Vec<Value> = n.iter().filter(stays).cloned().collect();
    for value in m.iter().filter(|value| !b.contains(value)) {
        if !out.contains(value) {
            out.push(value.clone());
        }
    }
    Some(Value::Array(out))
}

/// The values of the file `text`.
fn leaves(text: &str) -> Result<Leaves, String> {
    fn walk(table: &Table, at: &mut Path, out: &mut Leaves) {
        for (key, value) in table {
            at.push(key.clone());
            match value {
                Value::Table(inner) => walk(inner, at, out),
                value => {
                    out.insert(at.clone(), value.clone());
                }
            }
            at.pop();
        }
    }
    let table: Table = toml::from_str(text).map_err(|err| err.message().to_string())?;
    let mut out = Leaves::new();
    walk(&table, &mut Path::new(), &mut out);
    Ok(out)
}

/// `text` with `value` at `path`, or with nothing there: the lines of a
/// key that goes stay as a comment. The outcome is read again, and is
/// taken only if that key alone changed.
fn with_value(text: &str, path: &Path, value: Option<&Value>) -> Result<String, String> {
    if let ([only], Some(Value::Boolean(on))) = (path.as_slice(), value)
        && only == "enabled"
    {
        return Ok(service::with_enabled(text, *on));
    }
    let cannot = || format!("{} cannot be set in the release's file", path.join("."));
    let mut want = leaves(text)?;
    let written = match value {
        Some(value) => {
            want.insert(path.clone(), value.clone());
            Some(written(value).ok_or_else(cannot)?)
        }
        None => {
            want.remove(path);
            None
        }
    };
    let document = DeTable::parse(text).map_err(|err| err.message().to_string())?;
    let table = document.get_ref();
    let mut tries = Vec::new();
    match (find(table, path), written) {
        (Some((_, value)), Some(written)) => tries.push(replaced(text, value, &written)),
        (Some((key, value)), None) => tries.push(commented_out(text, key.start..value.end)),
        (None, Some(written)) => {
            for depth in (0..path.len()).rev() {
                let Some((key, value)) = last_beside(text, table, &path[..depth]) else { continue };
                let line = line_start(text, key.start);
                let line =
                    format!("{}{} = {written}\n", &text[line..key.start], dotted(&path[depth..]));
                let at = line_end(text, value.end);
                tries.push(replaced(text, at..at, &line));
            }
            if let Some((key, tables)) = path.split_last().filter(|(_, tables)| !tables.is_empty())
            {
                let key = dotted(core::slice::from_ref(key));
                tries.push(format!("{text}\n[{}]\n{key} = {written}\n", dotted(tables)));
            }
        }
        (None, None) => return Ok(text.to_owned()),
    }
    let fits = |text: &String| leaves(text).is_ok_and(|leaves| leaves == want);
    tries.into_iter().find(fits).ok_or_else(cannot)
}

/// Where the key at `path` and its value are in the text of `table`.
fn find(table: &DeTable<'_>, path: &[String]) -> Option<(Range<usize>, Range<usize>)> {
    let (first, rest) = path.split_first()?;
    let (key, value) = table.get_key_value(first.as_str())?;
    match value.get_ref() {
        DeValue::Table(inner) => find(inner, rest),
        _ => rest.is_empty().then(|| (key.span(), value.span())),
    }
}

/// Where the last key and value that stand on lines of their own right in
/// the table at `path` are.
fn last_beside(
    text: &str,
    table: &DeTable<'_>,
    path: &[String],
) -> Option<(Range<usize>, Range<usize>)> {
    let mut at = table;
    for name in path {
        let DeValue::Table(inner) = at.get(name.as_str()).map(Spanned::get_ref)? else {
            return None;
        };
        at = inner;
    }
    at.iter()
        .filter(|(_, value)| !matches!(value.get_ref(), DeValue::Table(_)))
        .map(|(key, value)| (key.span(), value.span()))
        .filter(|(key, _)| !text[line_start(text, key.start)..key.start].contains(['{', ',', '=']))
        .max_by_key(|(_, value)| value.end)
}

/// Where the line that `at` is on starts.
fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |end| end + 1)
}

/// Where the line after the one `at` is on starts, or the text ends.
fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |end| at + end + 1)
}

/// `text` with `with` in place of `range`.
fn replaced(text: &str, range: Range<usize>, with: &str) -> String {
    let (before, after) = (&text[..range.start], &text[range.end..]);
    let end = if before.is_empty() || before.ends_with('\n') || !with.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{before}{end}{with}{after}")
}

/// `text` with the lines `range` is on made a comment that says why.
fn commented_out(text: &str, range: Range<usize>) -> String {
    let (start, end) = (line_start(text, range.start), line_end(text, range.end));
    let mut lines = String::from("# Taken out by an edit of this file:\n");
    for line in text[start..end].lines() {
        lines.push_str("# ");
        lines.push_str(line);
        lines.push('\n');
    }
    replaced(text, start..end, &lines)
}

/// `path` as a file writes it, a part with other characters than a bare
/// key's in quotation marks.
fn dotted(path: &[String]) -> String {
    let bare = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let parts: Vec<String> =
        path.iter().map(|part| if bare(part) { part.clone() } else { quoted(part) }).collect();
    parts.join(".")
}

/// `text` as a TOML string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `value` as a file writes it; None for one no key of a service file
/// takes, a date or a list of tables.
fn written(value: &Value) -> Option<String> {
    Some(match value {
        Value::String(text) => quoted(text),
        Value::Integer(number) => number.to_string(),
        Value::Boolean(on) => on.to_string(),
        Value::Float(number) if number.is_finite() => format!("{number:?}"),
        Value::Array(values) => {
            let values = values.iter().map(written).collect::<Option<Vec<String>>>()?;
            let line = format!("[{}]", values.join(", "));
            if line.len() <= WIDTH {
                return Some(line);
            }
            format!("[\n    {},\n]", values.join(",\n    "))
        }
        Value::Float(_) | Value::Datetime(_) | Value::Table(_) => return None,
    })
}

#[cfg(test)]
mod tests;
