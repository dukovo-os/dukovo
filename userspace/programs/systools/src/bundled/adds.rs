// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's apps add to the system, as Settings asks for it, and an
//! app's settings that Settings changes and buttons that are pressed there
//! (ADRs 1273 and 1291).
//!
//! What an app adds is in its signed manifest, and what its settings are in
//! its stored files, `MODEL.toml` in its data folder, which no program of the
//! person's finds (ADR 1099). So Settings gets both from here and asks here
//! for a change.
//!
//! **Who may.** What an app keeps is its own, so only Settings reads and
//! writes it, as authd(8) started it where nothing else of the person's can
//! signal it ([`is_settings`]). It says which app, model, key and value, and
//! none of that is believed: the page and its row come from the manifest of
//! the version that is installed, looked at again under the lock that a
//! removal takes too, and the value is held to the row. A key is one that a
//! row has, so none leads elsewhere in the file.
//!
//! **What is written.** The app has every right to its folder and may have
//! put a link, a pipe or a folder in the way of the file. Every step goes
//! beneath the folder's descriptor and through no link, what is read is a
//! file of the person's, and the new file takes the old one's name whole. A
//! file of another form than the manifest's is the app's to bring forward
//! first: it is not touched.
//!
//! The app may write the same file at the same time. Both hold the lock of
//! `.dukui/stored.lock` from reading to the new file's name, so that neither
//! writes over what it did not read. An app that keeps the lock is waited for
//! a moment, and then nothing is written.
//!
//! **A button** has the app run a command. bundled says no more of it than that
//! Settings asks, and that the button is one of the version that is installed
//! now, with the command that it had as the person saw it. Whether the person
//! pressed it is for windowd(8) to say, which hears of the button on its link
//! and tells the app or has it started ([`super::at_use::Links::press`]).
//!
//! When a change does not reach the app, look at `log bundled`, which names
//! the app and why. [`follow`] has the page in Settings hear of what changes.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write as _};
use std::os::fd::AsRawFd;
use std::os::unix::fs::fchown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use launchers::adds::{self, Pressed, Values};
use manifest::bundle::Manifest;
use manifest::bundle::settings::value::SettingValue;
use manifest::bundle::settings::{SettingsPage, SettingsRow};
use sysapi::watch::Watch;
use toml::Table;

use super::app_data::Place;
use super::menus::{self, Following, Follows, Stirs};
use super::{
    Connection, Shared, account, bundle_folder, data_name, develop, installed_for, with_manifest,
};
use crate::admind::store::versions::sha256;
use crate::bundles::folder::{Dir, fd_stat};
use crate::bundles::protocol::Answer;
use crate::bundles::{MANIFEST, names, signed};
use crate::started_by::{self, Is};
use crate::{proc, util};

/// The program that shows the pages, whose word for a change is the person's.
const SETTINGS: &str = "/system/commands/settings";

/// The domains of the programs that authd starts where nothing else of the
/// person's can signal them (ADR 1272).
const APART: &str = "people/=system-";

/// The largest stored file that is read: settings have some kilobytes, and
/// what an app put there is not to take bundled's memory.
const FILE_MAX: u64 = 1 << 20;

/// The folder of what DukUI keeps for itself in an app's data, and the lock
/// in it that whoever writes a stored file holds.
const OWN: &str = ".dukui";
const LOCK: &str = "stored.lock";

/// How long an app that writes is waited for. A write takes milliseconds; one
/// that holds the lock for longer is stuck, or means to.
const LOCK_WAIT: Duration = Duration::from_secs(2);
const LOCK_AGAIN: Duration = Duration::from_millis(10);

/// The attribute with a stored file's digest, by which DukUI tells what the
/// app or the system wrote from what another program did.
const DIGEST: &str = "user.dukui.digest";

/// The attribute with the keys that Settings set since the app wrote the file,
/// a space between two: DukUI has a change of these be the person's. It is no
/// longer than a filesystem surely takes; beyond that the app hears a change
/// that nobody it knows of made.
const SET: &str = "user.dukui.set";
const SET_MAX: usize = 2048;

/// The keys of a stored file that are no settings: the version of its form,
/// and the marks of AI clients and pages on its values.
const VERSION: &str = "stored-version";
const MARKS: &str = "dukui-marks";

/// The name of the new file until it is whole.
const COMING: &str = ".setting.coming";

/// Whether the program at the other end of `stream` is the Settings of the
/// person `uid`, which they started from their desktop, and which runs where
/// no other program of theirs can have it do anything: in the domain that
/// authd keeps for such programs, and in a POSIX session of its own.
pub(super) fn is_settings(stream: &UnixStream, uid: u32) -> bool {
    settings_process(stream, uid).is_some()
}

/// The process of the Settings at the other end of `stream`, if
/// [`is_settings`].
pub(super) fn settings_process(stream: &UnixStream, uid: u32) -> Option<u64> {
    let theirs = started_by::who(stream, uid, SETTINGS, &[]).is_ok_and(|is| is == Is::Theirs);
    let slot = crate::sys::slot_of(stream.as_raw_fd());
    let state = radix_abi::file::socket_state(&crate::sys::SYS, slot).ok()?;
    let process = proc::process(state.peer).ok()?;
    (theirs && is_apart(&process)).then_some(process.number)
}

/// Whether nothing else of its person's can signal `process`. authd alone
/// makes domains beside the people's, and starts in one only what its person
/// may; one below it is what a program made there.
fn is_apart(process: &proc::Process) -> bool {
    process.domain_path.strip_prefix(APART).is_some_and(|name| !name.contains('/'))
        && process.session == process.number
}

/// Whether `manifest` adds anything that Settings shows.
fn adds_something(manifest: &Manifest) -> bool {
    manifest.entries.as_ref().is_some_and(|entries| {
        !entries.settings.is_empty()
            || !entries.notices.is_empty()
            || !entries.shortcuts.is_empty()
            || entries.start.is_some()
    })
}

/// `settings`: a document for each app that `asker` can run and that adds
/// something Settings shows. With an app's ID that app alone, with what its
/// settings are, for Settings itself.
pub(super) fn list(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    only: Option<&str>,
) -> Result<String, String> {
    if let Some(id) = only {
        if !is_settings(&connection.stream, asker) {
            return Err(not_settings("reads"));
        }
        let (text, manifest) = manifest_text(shared, asker, id)?;
        let document = of_one(shared, asker, id, (&text, &manifest))?;
        connection.send(&Answer::Document(document)).map_err(|e| e.to_string())?;
        return Ok("what it adds".into());
    }
    let mut ids: Vec<String> = {
        let registry = shared.lock();
        let theirs = registry.installed.iter().map(|installed| installed.id.clone());
        theirs.filter(|id| registry.runs(asker, id).is_some()).collect()
    };
    ids.sort();
    ids.dedup();
    let (mut sent, mut bytes) = (0, 0);
    for id in ids {
        let document = match manifest_text(shared, asker, &id) {
            Ok((_, manifest)) if !adds_something(&manifest) => continue,
            Ok((text, _)) => {
                let maker = shared.lock().maker_for(asker, &id);
                adds::document(&text, (&id, maker), &Values::new(), None)
            }
            Err(why) => Err(why),
        };
        let fits = |text: &String| {
            text.len() <= adds::DOCUMENT_MAX
                && bytes + text.len() <= adds::LIST_BYTES_MAX
                && sent < adds::APPS_MAX
        };
        match document {
            Ok(text) if fits(&text) => {
                bytes += text.len();
                sent += 1;
                connection.send(&Answer::Document(text)).map_err(|e| e.to_string())?;
            }
            Ok(_) => eprintln!("bundled: {id}: Settings has no room for what it adds"),
            Err(why) => eprintln!("bundled: {id}: Settings does not show what it adds: {why}"),
        }
    }
    Ok(format!("{sent} apps"))
}

/// The document of the app `id` with what its settings are, for its page. Its
/// manifest is given as text and as read.
fn of_one(
    shared: &Shared,
    asker: u32,
    id: &str,
    (text, manifest): (&[u8], &Manifest),
) -> Result<String, String> {
    let (values, fixed) = match values_of(shared, asker, id, manifest) {
        Ok(values) => (values, None),
        Err(why) => (Values::new(), Some(why)),
    };
    let maker = shared.lock().maker_for(asker, id);
    adds::document(text, (id, maker), &values, fixed.as_deref())
}

/// A page of an app in Settings that hears of what the app is.
pub(super) struct Page {
    following: Following,
    uid: u32,
    id: String,
}

/// `settings ID follow`: keeps the connection `stream` for the page of the app
/// `id`, to be run once it no longer holds a request's place.
///
/// # Errors
///
/// When `asker` is not the person's Settings, and when too many follow already.
pub(super) fn follow(
    shared: &Shared,
    stream: &UnixStream,
    asker: u32,
    id: String,
) -> Result<Page, String> {
    if !is_settings(stream, asker) {
        return Err(not_settings("reads"));
    }
    let following = menus::follows(shared, asker, Follows::Page, stream)?;
    Ok(Page { following, uid: asker, id })
}

impl Page {
    /// Sends what the app is, and again each time that it is another, until
    /// Settings closes its side: after an update or a removal, and after a
    /// change that Settings or the app made in its files.
    pub(super) fn run(self, shared: &Arc<Shared>) {
        let Page { following, uid, id } = self;
        following.run_with(shared, || {
            let read = manifest_text(shared, uid, &id);
            // The files are watched before they are read, so that a change
            // between the two is told.
            let manifest = read.as_ref().ok().map(|(_, manifest)| manifest);
            let stirs = manifest.and_then(|its| stirs(shared, uid, &id, its).ok().flatten());
            let document = read.and_then(|(text, its)| of_one(shared, uid, &id, (&text, &its)));
            (document.map_or_else(Answer::Error, Answer::Document).bytes(), stirs)
        });
    }
}

/// A watch on the stored files of the app `id` that its pages show, or on the
/// making of its folder where it has none yet; none where the person has no
/// folder for the data of apps. The folder may be another between the look at it
/// and the watch, if a program of the person's changes it: Settings is told to
/// look then for nothing, and reads no other file for it.
fn stirs(
    shared: &Shared,
    uid: u32,
    id: &str,
    manifest: &Manifest,
) -> Result<Option<Stirs>, String> {
    let user = account(uid)?;
    let name = data_name(shared, &shared.lock(), uid, id);
    shared.data.with(&user, (id, &name), |place| {
        let failed = |e: io::Error| util::strip_os_error(&e);
        let entry = names::entry(&place.dir, id, &name).map_err(failed)?;
        let watch = Watch::new().map_err(failed)?;
        let folder = Path::new(&place.path);
        let is_there = Kept::open(place, &entry, (user.uid, user.gid), false)?.is_some();
        let names = if is_there {
            watch.folder_and_written_files(&folder.join(&entry)).map_err(failed)?;
            pages(manifest).iter().map(|page| format!("{}.toml", page.model.0)).collect()
        } else {
            watch.folder(folder).map_err(failed)?;
            vec![entry]
        };
        Ok(Stirs { watch, names })
    })
}

/// Why a program that is not Settings is refused what it asks.
fn not_settings(does: &str) -> String {
    format!("only Settings, opened from the desktop, {does} what an app stores")
}

/// The manifest of the app `id` that `asker` runs, as text and as read.
fn manifest_text(shared: &Shared, asker: u32, id: &str) -> Result<(Vec<u8>, Manifest), String> {
    let failed = |e: &io::Error| format!("{id}: {MANIFEST}: {}", util::strip_os_error(e));
    // One that runs from its developer's folder was checked as that is now.
    if let Some((folder, checked)) = develop::opened(shared, asker, id)? {
        let (text, _) = folder.read(MANIFEST, signed::MANIFEST_MAX).map_err(|e| failed(&e))?;
        let manifest = signed::parse_manifest(&text)?;
        if manifest != checked {
            return Err(format!("{id} was built again as it was read"));
        }
        return Ok((text, manifest));
    }
    let installed = installed_for(shared, asker, id)?;
    let (path, entry) = bundle_folder(&shared.lock(), installed.place, id)?;
    let text = fs::read(format!("{path}/{entry}/{MANIFEST}")).map_err(|e| failed(&e))?;
    let manifest = signed::parse_manifest(&text)?;
    Ok((text, manifest))
}

/// What the settings of the app `id` are, for its pages.
fn values_of(shared: &Shared, uid: u32, id: &str, manifest: &Manifest) -> Result<Values, String> {
    let user = account(uid)?;
    let name = data_name(shared, &shared.lock(), uid, id);
    let read = shared.data.with(&user, (id, &name), |place| {
        let entry = names::entry(&place.dir, id, &name).map_err(|e| util::strip_os_error(&e))?;
        match Kept::open(place, &entry, (user.uid, user.gid), false)? {
            Some(kept) => Ok(kept.values(id, pages(manifest))),
            None => Ok(Values::new()),
        }
    })?;
    // One that never ran has the defaults.
    Ok(read.unwrap_or_default())
}

fn pages(manifest: &Manifest) -> &[SettingsPage] {
    manifest.entries.as_ref().map_or(&[], |entries| &entries.settings)
}

/// `set-setting`: writes the setting `key` of `model`, of the app `id`, for
/// Settings.
pub(super) fn set(
    shared: &Shared,
    stream: &UnixStream,
    asker: u32,
    (id, model, key, line): (&str, &str, &str, &str),
) -> Result<String, String> {
    if !is_settings(stream, asker) {
        return Err(not_settings("changes"));
    }
    let written = set_checked(shared, asker, (id, model, key, line));
    if let Err(why) = &written {
        eprintln!("bundled: {id}: a change that Settings made is not written: {why}");
    }
    written
}

/// [`set`], for a program that is Settings.
fn set_checked(
    shared: &Shared,
    asker: u32,
    (id, model, key, line): (&str, &str, &str, &str),
) -> Result<String, String> {
    let user = account(asker)?;
    let name = data_name(shared, &shared.lock(), asker, id);
    // A removal waits for what is done here, and what comes after one finds
    // no manifest.
    let written = shared.data.with(&user, (id, &name), |place| {
        let (_, manifest) = with_manifest(shared, asker, id)?;
        let (page, row) = row_of(pages(&manifest), model, key)?;
        let value = row.value_of_line(line)?;
        let entry = names::entry(&place.dir, id, &name).map_err(|e| util::strip_os_error(&e))?;
        let kept = Kept::open(place, &entry, (user.uid, user.gid), true)?;
        kept.ok_or("open the app once first: it has no folder for its data yet")?
            .write(page, row, &value)
    })?;
    written.ok_or("the person has no folder for the data of apps yet")?;
    Ok(format!("{id}: {model}.{key} is written"))
}

/// `press-button`: has the app run the command of the button that `pressed`
/// names, for Settings.
pub(super) fn press(
    shared: &Shared,
    stream: &UnixStream,
    asker: u32,
    pressed: &Pressed,
) -> Result<String, String> {
    let settings = settings_process(stream, asker)
        .ok_or("only Settings, opened from the desktop, has an app run a command")?;
    let done = (|| {
        let (_, manifest) = manifest_text(shared, asker, &pressed.id)?;
        has_button(pages(&manifest), pressed)?;
        shared.links.press(asker, settings, pressed)
    })();
    match done {
        Ok(()) => Ok(format!("{} runs {}", pressed.id, pressed.command)),
        Err(why) => {
            let Pressed { id, command, .. } = pressed;
            eprintln!("bundled: {id}: a press in Settings does not run {command}: {why}");
            Err(why)
        }
    }
}

/// Whether `pages` have the button that `pressed` names, with the command
/// that it had as the person saw it.
fn has_button(pages: &[SettingsPage], pressed: &Pressed) -> Result<(), String> {
    let page = pages.iter().filter(|page| page.id == *pressed.page);
    let mut rows = page.flat_map(|page| &page.rows).filter(|row| *row.id() == *pressed.row);
    match rows.next() {
        Some(SettingsRow::Button { command, .. }) if command.0 == pressed.command => Ok(()),
        _ => Err("its page has no such button any more: look at it again".into()),
    }
}

/// The page and the row of `pages` that show the setting `key` of `model`.
fn row_of<'a>(
    pages: &'a [SettingsPage],
    model: &str,
    key: &str,
) -> Result<(&'a SettingsPage, &'a SettingsRow), String> {
    let of_model = pages.iter().filter(|page| page.model == *model);
    of_model
        .flat_map(|page| page.rows.iter().map(move |row| (page, row)))
        .find(|(_, row)| row.is_stored() && *row.id() == *key)
        .ok_or_else(|| format!("no page of its settings has {key} of {model}"))
}

/// An app's data folder, with the stored files in it.
struct Kept {
    folder: Dir,
    /// Whose the folder is, and what is in it: the person's number, and their
    /// group's.
    owner: (u32, u32),
}

impl Kept {
    /// The folder `entry` in `place`, if it is there, or with `make` a new one
    /// for an app that never ran.
    fn open(
        place: &Place,
        entry: &str,
        owner: (u32, u32),
        make: bool,
    ) -> Result<Option<Kept>, String> {
        let failed = |e: &io::Error| format!("{}/{entry}: {}", place.path, util::strip_os_error(e));
        // In a home the app makes its folder itself, as the person: what is
        // made there as root may be another folder a moment later.
        if make && place.owner == super::app_data::root() {
            match place.dir.make(entry, 0o700) {
                Ok(()) => {
                    place.dir.set_owner_at(entry, owner.0, owner.1).map_err(|e| failed(&e))?;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed(&e)),
            }
        }
        let folder = match place.dir.dir_at(entry) {
            Ok(folder) => folder,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(failed(&e)),
        };
        if folder.stat().map_err(|e| failed(&e))?.st_uid != owner.0 {
            return Err(format!("{}/{entry} is not a folder of theirs", place.path));
        }
        Ok(Some(Kept { folder, owner }))
    }

    /// The stored file of `model`, as a table and its mode; none where there
    /// is no file.
    fn read(&self, model: &str) -> Result<Option<(Table, libc::mode_t)>, String> {
        let name = format!("{model}.toml");
        let failed = |why: &str| format!("{name}: {why}");
        let (bytes, st) = match self.folder.read(&name, FILE_MAX) {
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(failed(&util::strip_os_error(&e))),
        };
        // A file of another's by that name, which the app cannot have made.
        if st.st_uid != self.owner.0 {
            return Err(failed("it is not a file of theirs"));
        }
        let text = String::from_utf8(bytes).map_err(|_| failed("it is not text"))?;
        let table = text.parse::<Table>().map_err(|e| failed(e.message()))?;
        Ok(Some((table, st.st_mode & 0o777)))
    }

    /// What the rows of `pages` are, by the files. A setting that the file
    /// does not have is not named, and neither is one that its row does not
    /// take, as after an update that takes less: it is the default then, for
    /// the app as well, and the log says so.
    fn values(&self, id: &str, pages: &[SettingsPage]) -> Values {
        let mut values = Values::new();
        for page in pages {
            let model = &page.model.0;
            let table = match self.read(model) {
                Ok(Some((table, _))) => table,
                Ok(None) => continue,
                Err(why) => {
                    eprintln!("bundled: {id}: its settings show as their defaults: {why}");
                    continue;
                }
            };
            for row in page.rows.iter().filter(|row| row.is_stored()) {
                let key = &row.id().0;
                let Some(stored) = table.get(key) else { continue };
                match row.value_of_stored(stored) {
                    Ok(value) => {
                        values.entry(model.clone()).or_default().insert(key.clone(), value);
                    }
                    Err(why) => {
                        eprintln!("bundled: {id}: {model}.toml: {key} is its default: {why}");
                    }
                }
            }
        }
        values
    }

    /// Writes `value` as the setting of `row`, which `page` shows, into the
    /// app's file, whole or not at all.
    fn write(
        &self,
        page: &SettingsPage,
        row: &SettingsRow,
        value: &SettingValue,
    ) -> Result<(), String> {
        let (model, key) = (&page.model.0, &row.id().0);
        let _held = self.lock().map_err(|why| format!("{model}.toml: {why}"))?;
        let form = i64::from(page.version);
        let (mut table, mode) = self.read(model)?.unwrap_or_else(|| {
            (Table::from_iter([(VERSION.to_owned(), toml::Value::Integer(form))]), 0o600)
        });
        // A file without the key is of the first form.
        let has = table.get(VERSION).map_or(Some(1), toml::Value::as_integer);
        if has != Some(form) {
            return Err(format!(
                "{model}.toml is of another version of the app: open the app once, and it brings \
                 its settings along"
            ));
        }
        table.insert(key.clone(), row.stored_value(value));
        // The person says what it is now: no AI client's mark is on it.
        if let Some(toml::Value::Array(marks)) = table.get_mut(MARKS) {
            let on =
                |mark: &toml::Value| mark.get("key").and_then(toml::Value::as_str) == Some(key);
            marks.retain(|mark| !on(mark));
            if marks.is_empty() {
                table.remove(MARKS);
            }
        }
        let text = toml::to_string_pretty(&table).map_err(|e| format!("{model}.toml: {e}"))?;
        let set = self.set_before(model);
        let set = if set.split(' ').any(|its| its == key) { set } else { format!("{set} {key}") };
        let set = Some(set.trim_start()).filter(|set| set.len() <= SET_MAX);
        self.replace(&format!("{model}.toml"), (text.as_bytes(), set), mode)
            .map_err(|e| format!("{model}.toml: {}", util::strip_os_error(&e)))
    }

    /// The lock that whoever writes a stored file holds, made if it is not
    /// there. It is let go of as the file is closed.
    fn lock(&self) -> Result<File, String> {
        let failed = |e: &io::Error| format!("{OWN}/{LOCK}: {}", util::strip_os_error(e));
        let is_theirs = |st: &libc::stat| {
            st.st_uid == self.owner.0 && st.st_mode & libc::S_IFMT == libc::S_IFREG
        };
        let theirs = (Some(self.owner.0), Some(self.owner.1));
        let made = self.folder.make(OWN, 0o700).is_ok();
        let own = self.folder.dir_at(OWN).map_err(|e| failed(&e))?;
        if made {
            fchown(&own, theirs.0, theirs.1).map_err(|e| failed(&e))?;
        }
        match own.create_new(LOCK, 0o600) {
            Ok(made) => fchown(&made, theirs.0, theirs.1).map_err(|e| failed(&e))?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(failed(&e)),
        }
        let lock = own.open_at(LOCK, false).map_err(|e| failed(&e))?;
        if !fd_stat(&lock).is_ok_and(|st| is_theirs(&st)) {
            return Err(format!("{OWN}/{LOCK} is not a file of theirs"));
        }
        let lock = File::from(lock);
        let until = Instant::now() + LOCK_WAIT;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    thread::sleep(LOCK_AGAIN);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err("the app is writing it, and does not end".into());
                }
                Err(TryLockError::Error(e)) => return Err(failed(&e)),
            }
        }
    }

    /// The keys that Settings set in the file of `model` since the app wrote
    /// it, as [`SET`] has them. None of a file that another program wrote,
    /// whose changes are not the person's.
    fn set_before(&self, model: &str) -> String {
        let name = format!("{model}.toml");
        let digest = self.folder.read(&name, FILE_MAX).map(|(bytes, _)| sha256(&bytes));
        let is_whole = digest.is_ok_and(|digest| {
            self.folder.xattr_at(&name, DIGEST).is_ok_and(|its| its == digest.as_bytes())
        });
        let set = self.folder.xattr_at(&name, SET).ok().filter(|_| is_whole);
        set.and_then(|set| String::from_utf8(set).ok()).unwrap_or_default()
    }

    /// Puts a file of the person's with `bytes`, `mode` and the keys `set` in
    /// the place of `name`, whatever that is, once all of it is on the disk.
    fn replace(
        &self,
        name: &str,
        (bytes, set): (&[u8], Option<&str>),
        mode: libc::mode_t,
    ) -> io::Result<()> {
        // What a stop left: whoever is here holds the lock.
        match self.folder.unlink(COMING) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut new = File::from(self.folder.create_new(COMING, 0o600)?);
        let written = (|| {
            new.write_all(bytes)?;
            let digest = sha256(bytes);
            for (attribute, value) in [(DIGEST, Some(&*digest)), (SET, set)] {
                let Some(value) = value else { continue };
                match sysapi::fs::set_xattr_of(&new, attribute, Some(value.as_bytes())) {
                    // A disk that keeps none has the app take it as it is.
                    Err(e) if e.kind() != io::ErrorKind::Unsupported => return Err(e),
                    _ => {}
                }
            }
            sysapi::fs::set_mode(&new, mode)?;
            fchown(&new, Some(self.owner.0), Some(self.owner.1))?;
            new.sync_all()?;
            self.folder.rename(COMING, name)?;
            self.folder.sync()
        })();
        if written.is_err() {
            let _ = self.folder.unlink(COMING);
        }
        written
    }
}

#[cfg(test)]
mod tests;
