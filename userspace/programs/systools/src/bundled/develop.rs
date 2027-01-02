// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps people run from their developers' folders, as bundled answers
//! for them (ADR 1244), and the keys that may sign such a folder (ADR 1252).
//!
//! `develop` is asked with the path of a folder and the folder itself, open.
//! bundled opens the path as well and goes on only when both are one folder,
//! so that a program names no folder it cannot open itself. It then holds
//! the folder to what an install holds an archive to, and to what
//! [`folder`] checks, and keeps a record of it ([`developed`]). The app is
//! run by its ID from then on, as any other of the person's.
//!
//! Each start checks the folder anew ([`again`]), as whoever may change it
//! did so without a word to bundled. What a start is given is the key and
//! the hash of the list found then, and the app's runner checks the folder it
//! opens against both.
//!
//! What such an app is given is kept apart by its ID, which ends in `.dev`
//! and which no bundle that installs has: its data, its `/tmp`, its keyring,
//! what the person said of its permissions, its place on the desktop. An
//! administrator turns all of this off with `develop = false` in
//! [`SETTINGS`], and nothing here needs an administrator.
//!
//! No folder of a person's is opened while the registry is locked: it may be
//! on a file system that answers late, or never, and everyone waits for that
//! lock.
//!
//! [`developed`]: crate::bundles::developed

use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;

use dkv::develop::{FromFolder, check_id, id_of, is_developed};
use manifest::bundle::Manifest;
use manifest::unseen::hides_characters;
use system_release::list::TEST_MACHINE;

use super::{
    About, Connection, Shared, Wanted, account, add_history, asks_more, check_services,
    commands_in_reach, managed_check, needs_newer, now, remove_add_ons, runs, save, save_grants,
    socket_uses, state, whom, write_whole,
};
use crate::bundles::developed::folder::{self, Signed};
use crate::bundles::developed::{APPS, AddedKey, Developed, Developing, KEYS, check_from};
use crate::bundles::folder::{Dir, fd_stat, same};
use crate::bundles::history::{Event, What};
use crate::bundles::minisign::PublicKey;
use crate::bundles::protocol::{
    Answer, AppFrom, DevelopKey, DevelopedIn, Develops, Flags, Listed, Offering,
};
use crate::bundles::registry::{Installed, Place, Registry, Trust, base_id};
use crate::bundles::{run, services, sheet};
use crate::util::strip_os_error;
use crate::{notifyd, proc, signin, sys};

/// bundled's settings, which an administrator writes.
pub(super) const SETTINGS: &str = "/system/settings/bundled.toml";

/// How far up from a program its ancestors are looked at: far more than a
/// person's programs are nested.
const ANCESTORS_MAX: usize = 256;

/// The permissions that watch or stand in for the person, which an app that
/// runs from a folder is asked for anew after each sign-in: any program of
/// the person's can change such a folder, so a lasting yes to one build
/// would be one to whatever is put in its place.
const ASKED_ANEW: [&str; 5] =
    ["devices.camera", "devices.microphone", "location", "screen.capture", "input.control"];

/// Whether what the person said of `permission` of the app `id` is kept for
/// the runs to come. What is not kept is said for the run that asked.
pub(super) fn is_kept(id: &str, permission: &str) -> bool {
    !is_developed(id) || !ASKED_ANEW.contains(&permission)
}

/// The most characters of a folder's path in a question, of which the
/// middle goes first: the app's name and its folder's are at the two ends.
const FOLDER_SHOWN: usize = 72;

/// The folder at `path`, of the person at home in `home`, in a question. It
/// is quoted, as its name is the developer's to choose and must not read as
/// words of the question. One that would not show as it is named is not
/// named.
fn folder_shown(path: &str, home: &str) -> String {
    let path = launchers::from_home(path, Path::new(home));
    if path.contains('"') || hides_characters(&path) {
        return "a folder of yours".into();
    }
    let long = path.chars().count();
    if long <= FOLDER_SHOWN {
        return format!("\"{path}\"");
    }
    let start = FOLDER_SHOWN / 3;
    let end = FOLDER_SHOWN - start - 3;
    let (first, last) = (path.chars().take(start), path.chars().skip(long - end));
    format!("\"{}...{}\"", first.collect::<String>(), last.collect::<String>())
}

/// `question`, which asks `user` for `permission` of the app `id`, with what
/// tells an app that runs from a folder from an installed one: where it is,
/// who signed it and how long an answer holds. A question that has no room
/// for all of that stays as it is, as a part would mislead.
pub(super) fn with_folder(
    registry: &Registry,
    user: &accounts::User,
    id: &str,
    permission: &str,
    question: String,
) -> String {
    // On a test machine one may run under the ID of its release, whose
    // answers do not go with it.
    let Some(one) = registry.developed(user.uid, id).filter(|_| is_developed(id)) else {
        return question;
    };
    let is_package = FromFolder::of(id) == Some(FromFolder::Package);
    let mut added = registry.developing.keys_of(user.uid);
    let signed = match added.find(|added| added.key == one.app.key) {
        // The key is that of who tries it, not of who made it.
        _ if is_package => "is a package that somebody else made".to_string(),
        Some(added) => format!("is signed with your key of {}", added.from),
        None => "is signed by you".into(),
    };
    let folder = folder_shown(&one.path, &user.home);
    let holds = match is_kept(id, permission) {
        true if is_package => "holds until you try another",
        true => "holds until you remove it",
        false => "is for this run",
    };
    let whole = format!("{question}. It runs from {folder} and {signed}. The answer {holds}.");
    let fits = whole.chars().count() <= accounts::request::PROMPT_SHOWN_MAX;
    if fits { whole } else { question }
}

/// The settings of bundled(8).
#[derive(Debug, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// Whether people run apps from folders of theirs.
    develop: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { develop: true }
    }
}

/// Checks that people may run apps from folders here, by what reading
/// [`SETTINGS`] gave. Settings that do not read may be the ones that say no,
/// so they say it.
fn allowed(settings: io::Result<String>) -> Result<(), String> {
    let text = match settings {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        text => text.map_err(|e| format!("{SETTINGS}: {}", strip_os_error(&e)))?,
    };
    let settings: Settings = toml::from_str(&text).map_err(|e| {
        let why = e.message();
        format!("{SETTINGS} does not read, so no app runs from a folder here: {why}")
    })?;
    if !settings.develop {
        return Err(format!(
            "this computer runs no apps from folders: an administrator turned that off, with \
             `develop = false` in {SETTINGS}"
        ));
    }
    Ok(())
}

/// Whether people run apps from their folders on this computer.
pub(crate) fn is_allowed() -> bool {
    allowed(fs::read_to_string(SETTINGS)).is_ok()
}

/// `develop-allow`: whether people run apps from their folders here, which
/// is an administrator's to say. What runs goes on until it ends.
pub(super) fn allow(shared: &Shared, asker: u32, on: bool) -> Result<String, String> {
    if asker != 0 {
        return Err("whether apps run from folders here is an administrator's to say: run \
                    elevate bundle develop --allow on|off"
            .into());
    }
    let text = match fs::read_to_string(SETTINGS) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        text => text.map_err(|e| format!("{SETTINGS}: {}", strip_os_error(&e)))?,
    };
    write_whole(SETTINGS, &with_develop(&text, on), 0o644)?;
    // The menus have what can start.
    runs::changed(shared, Place::Everyone);
    let (now, word) = if on { ("run", "on") } else { ("no longer start", "off") };
    audit!("an administrator turned running apps from folders {word}");
    Ok(format!("apps {now} from folders on this computer"))
}

/// The settings `text` with `develop` as `on`, and the rest as it is. Of a
/// text that does not read, which is as if it said no, nothing stays.
fn with_develop(text: &str, on: bool) -> String {
    let line = format!("develop = {on}\n");
    let is_it = |line: &&str| line.split('=').next().is_some_and(|key| key.trim() == "develop");
    let mut made: String = text
        .split_inclusive('\n')
        .map(|its| if is_it(&its) { line.as_str() } else { its })
        .collect();
    if !text.lines().any(|its| is_it(&its)) {
        if !made.is_empty() && !made.ends_with('\n') {
            made.push('\n');
        }
        made += &line;
    }
    let reads = toml::from_str(&made).is_ok_and(|its: Settings| its.develop == on);
    if reads { made } else { line }
}

/// Checks that an app may run from its folder under the ID of its release,
/// where the installed app's data and answers would be its own: on a test
/// machine alone, which holds the file at `mark`.
fn on_a_test_machine(mark: &Path) -> Result<(), String> {
    if fs::symlink_metadata(mark).is_ok_and(|meta| meta.is_file()) {
        return Ok(());
    }
    Err("an app runs from its folder under the ID of its release on a test machine alone: \
         elsewhere it would have the data of the app that is installed"
        .into())
}

/// Checks that the program at the other end of `stream` is outside every
/// app's sandbox. None in one finds bundled's socket, which its view lacks;
/// this is the second look, at whether an app that bundled follows started
/// it.
fn outside_apps(shared: &Shared, stream: &UnixStream) -> Result<(), String> {
    let slot = sys::slot_of(stream.as_raw_fd());
    let state = radix_abi::file::socket_state(&sys::SYS, slot)
        .map_err(|_| "bundled cannot tell which program asks".to_string())?;
    let parent = |number| proc::process(number).ok().map(|process| process.parent);
    refuse_beneath(&runs::app_processes(shared), state.peer, parent)
}

/// Refuses the process `number` when it is one of `apps` or one of them is
/// above it, as `parent` says.
fn refuse_beneath(
    apps: &[u64],
    number: u64,
    parent: impl Fn(u64) -> Option<u64>,
) -> Result<(), String> {
    let mut at = Some(number);
    for _ in 0..ANCESTORS_MAX {
        match at {
            Some(number) if apps.contains(&number) => break,
            Some(number) if number != 0 => at = parent(number),
            _ => return Ok(()),
        }
    }
    Err("an app cannot ask this: a program outside every app's sandbox does".into())
}

/// Opens the folder at `path`, which is to be the folder `sent`, if the
/// program that asks sent one. One answer for all that stops it, so that
/// nobody learns by it what is at a path they cannot open.
fn open(path: &str, sent: Option<&File>) -> Result<Dir, String> {
    let found = folder::open(path).ok().filter(|folder| {
        let is_sent =
            |sent: &File| fd_stat(sent).is_ok_and(|a| folder.stat().is_ok_and(|b| same(&a, &b)));
        sent.is_none_or(is_sent)
    });
    found.ok_or_else(|| {
        format!(
            "{path} is no folder that bundled finds too: a link leads there, or it is gone, or it \
             is in /tmp, which every session has for itself"
        )
    })
}

/// Whether `key` may sign the folders `uid` runs apps from: it is their
/// developer key or one they added.
fn check_key(registry: &Registry, uid: u32, key: &PublicKey) -> Result<(), String> {
    let added = registry.developing.keys_of(uid).any(|added| added.key == *key);
    if added || registry.developer_key(uid) == Some(*key) {
        return Ok(());
    }
    Err(format!(
        "it is signed by key {}, which is not yours: `bundle sign` signs it with your developer \
         key, and `bundle develop --add-key` adds the key of another computer of yours",
        key.encoded()
    ))
}

/// An app in a folder that may run for a person: its list is signed by a key
/// of theirs, and its manifest is the one the list names.
struct App {
    folder: Dir,
    path: String,
    /// What the list says, with the ID it runs under in the manifest.
    signed: Signed,
    /// The full ID in its manifest as it is written.
    released: String,
}

impl App {
    /// Reads the app in the folder at `path` ([`open`]) for the account
    /// `uid`, to run as `what`, or with none under its release's ID. Its
    /// files are not looked at: [`App::check`] does that.
    fn read(
        shared: &Shared,
        uid: u32,
        (path, what): (&str, Option<FromFolder>),
        sent: Option<&File>,
    ) -> Result<App, String> {
        allowed(fs::read_to_string(SETTINGS))?;
        if what.is_none() {
            on_a_test_machine(&Path::new("/system").join(TEST_MACHINE))?;
        }
        let folder = open(path, sent)?;
        let mut signed = folder::read_signed(&folder, uid)?;
        check_key(&shared.lock(), uid, &signed.key)?;
        let released = signed.manifest.full_id();
        check_id(&released)?;
        if let Some(what) = what {
            let id = id_of(&signed.manifest.id.0, what);
            manifest::bundle::check_id(&id).map_err(|_| {
                let (id, ending) = (&signed.manifest.id, what.ending());
                format!("its ID, {id}, is too long to have {ending} behind it")
            })?;
            signed.manifest.id.0 = id;
        }
        Ok(App { folder, path: path.into(), signed, released })
    }

    fn id(&self) -> String {
        self.signed.manifest.full_id()
    }

    /// Checks every file of it, and that it asks nothing for which an
    /// install is refused.
    fn check(&self, shared: &Shared, uid: u32) -> Result<(), String> {
        let Signed { manifest, listed, key, .. } = &self.signed;
        folder::check_files(&self.folder, uid, manifest, listed)?;
        if let Some(why) = needs_newer(manifest.requires_os, &crate::util::uname().1) {
            return Err(why);
        }
        self.check_commands(shared, uid)?;
        self.check_services()?;
        let open = |path: &str| folder::open_file(&self.folder, path).map(File::from);
        if let Some(why) = crate::bundles::foreign_programs(manifest, open).into_iter().next() {
            return Err(why);
        }
        let wanted = socket_uses(&shared.lock(), manifest, key);
        services::refusal(&wanted).map_or(Ok(()), Err)?;
        self.check_other_data()
    }

    /// Checks that no command of it is the system's or another bundle's:
    /// that of its own release is the same app's.
    fn check_commands(&self, shared: &Shared, uid: u32) -> Result<(), String> {
        let others = commands_in_reach(&shared.lock(), Place::User(uid), &self.released);
        for command in &self.signed.manifest.commands {
            let name = command.name.to_string();
            if Path::new(super::SYSTEM_COMMANDS).join(&name).exists() {
                return Err(format!("its command {name} is one of the system's"));
            }
            if let Some((_, whose)) = others.iter().find(|(other, _)| *other == name) {
                return Err(format!("its command {name} is one {whose} already adds"));
            }
        }
        Ok(())
    }

    /// Checks the names of its services as an install for everyone does.
    /// They run in the terminal here, as its other programs do, for the
    /// person alone, and Spark hears nothing of them.
    fn check_services(&self) -> Result<(), String> {
        let mut manifest = self.signed.manifest.clone();
        manifest.id.0 = base_id(&self.released).into();
        check_services(&manifest, Place::Everyone)
    }

    /// Checks that it does not ask for the data of its own release, which
    /// an app that runs from a folder never sees: under its release's ID
    /// that is its own, and no permission says so.
    fn check_other_data(&self) -> Result<(), String> {
        let own = base_id(&self.released);
        let request = self.signed.manifest.permissions.get("files.app-data");
        let other = request.and_then(|asked| asked.apps.iter().find(|app| base_id(&app.0) == own));
        other.map_or(Ok(()), |other| {
            Err(format!(
                "it asks for the data of {}, which is the installed app's: one that runs from a \
                 folder has its own, so leave it out of files.app-data",
                other.0
            ))
        })
    }

    /// It as bundled keeps it, for the account `uid`, from `when`.
    fn developed(&self, uid: u32, when: u64) -> Developed {
        Developed {
            app: Installed {
                place: Place::User(uid),
                id: self.id(),
                version: self.signed.manifest.version.0.clone(),
                key: self.signed.key,
                list: self.signed.list.clone(),
                when,
            },
            path: self.path.clone(),
        }
    }
}

/// Writes the apps that run from folders, or the keys that may sign one,
/// whole or not at all.
fn save_apps(developing: &Developing) -> Result<(), String> {
    write_whole(&state(APPS), &developing.apps_text(), 0o600)
}

fn save_keys(developing: &Developing) -> Result<(), String> {
    write_whole(&state(KEYS), &developing.keys_text(), 0o600)
}

/// Makes `change` to what is kept, once `save` wrote it: what cannot be
/// written is not so, or a key would work that nobody was told of.
fn keep<T>(
    registry: &mut Registry,
    change: impl FnOnce(&mut Developing) -> Result<T, String>,
    save: fn(&Developing) -> Result<(), String>,
) -> Result<T, String> {
    let mut next = registry.developing.clone();
    let done = change(&mut next)?;
    save(&next)?;
    registry.developing = next;
    Ok(done)
}

/// Reads what bundled keeps of the apps that run from folders. A file that
/// does not read is set aside, as `NAME.bad`: its apps are run by their
/// folders again, and its keys are added again.
pub(super) fn read_kept() -> Developing {
    fn kept<T>(name: &str, read: impl Fn(&str) -> Result<Vec<T>, String>) -> Vec<T> {
        let text = super::read_state(name).map_err(|e| e.to_string());
        text.and_then(|text| read(&text)).unwrap_or_else(|why| {
            eprintln!("bundled: {why}; set aside as {name}.bad, and empty from now on");
            let _ = fs::rename(state(name), state(&format!("{name}.bad")));
            Vec::new()
        })
    }
    Developing { apps: kept(APPS, Developing::read_apps), keys: kept(KEYS, Developing::read_keys) }
}

/// What `develop` asks for.
pub(super) struct Ask<'a> {
    pub(super) path: &'a str,
    /// What the app is; none for one that runs under its release's ID.
    pub(super) what: Option<FromFolder>,
    pub(super) fresh: bool,
}

/// `develop`: has the app in the folder `sent`, which is at `ask.path`, run
/// from there for `asker` from now on, and says its ID. Only a program of a
/// person's outside every app's sandbox asks it.
pub(super) fn develop(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    ask: &Ask<'_>,
    sent: &File,
) -> Result<String, String> {
    outside_apps(shared, &connection.stream)?;
    if !run::started_by_authd(asker) {
        return Err("only a person's account runs apps from folders: sign in as the one who \
                    develops it"
            .into());
    }
    let done = run_from(shared, &account(asker)?, ask, sent, managed_check)?;
    connection.send(&Answer::Developed(done.clone())).map_err(|e| format!("{e}"))?;
    Ok(format!("{} {} runs from {}", done.id, done.version, ask.path))
}

/// Has the app in the folder `sent` run from there for `user`, once it is
/// checked and `managed` says that nobody who manages the account minds.
fn run_from(
    shared: &Shared,
    user: &accounts::User,
    ask: &Ask<'_>,
    sent: &File,
    managed: impl FnOnce(u32, &Wanted<'_>) -> Result<(), String>,
) -> Result<Develops, String> {
    if ask.fresh && ask.what.is_none() {
        return Err("under the ID of its release, its data is the installed app's, which only \
                    `bundle remove --purge` removes"
            .into());
    }
    let asker = user.uid;
    let app = App::read(shared, asker, (ask.path, ask.what), Some(sent))?;
    app.check(shared, asker)?;
    let Signed { manifest, key, .. } = &app.signed;
    // Each time, and not for the first build alone: what a manager allows is
    // the ID and the key, and may be taken back.
    let asks_for = asks_more(None, manifest);
    managed(asker, &Wanted { manifest, key, update: false, asks_for, from_folder: true })?;
    let one = app.developed(asker, now());
    let id = one.app.id.clone();
    let is_package = ask.what == Some(FromFolder::Package);
    let another = if is_package { make_way(shared, user, &id)? } else { None };
    let (before, name) = keep_new(shared, &one)?;
    tell_history(&one, another.or(before).as_ref());
    // Of the same build too: while it was made, its folder may have been
    // found with nothing that may run, and the menus have left it out.
    runs::changed(shared, Place::User(asker));
    if !is_package {
        // Once nothing refuses this build, and before the data goes from under
        // the one that runs. An app that has one window would hand what opens
        // it to that one.
        runs::end_from_folder(shared, asker, &id, "its next build starts")?;
        if ask.fresh {
            shared.data.purge(user, (&id, &name))?;
        }
    }
    Ok(Develops { id, version: one.app.version, name: sheet::shown(&manifest.name.0, 60) })
}

/// Ends the package that `user` tried before under the ID `id`, and removes
/// all that it kept and was allowed: a package starts with nothing that
/// another left. bundled forgets that one first, so that none is started under
/// the ID until nothing is left, however this ends. Gives what it kept of it.
fn make_way(shared: &Shared, user: &accounts::User, id: &str) -> Result<Option<Developed>, String> {
    let uid = user.uid;
    let (another, name) = {
        let mut registry = shared.lock();
        let another = keep(&mut registry, |kept| Ok(kept.forget(uid, id)), save_apps)?;
        (another, name_folders(&mut registry, id)?)
    };
    if another.is_some() {
        runs::changed(shared, Place::User(uid));
    }
    runs::end_from_folder(shared, uid, id, "its next build starts")?;
    forget_kept(shared, user, (id, &name))?;
    remove_its_add_ons(uid, (id, &name))?;
    Ok(another)
}

/// The name of the folders of the app `id`, which it is given if it has none.
fn name_folders(registry: &mut Registry, id: &str) -> Result<String, String> {
    let named = registry.names.len();
    registry.name(base_id(id), now())?;
    if registry.names.len() != named {
        save(registry)?;
    }
    Ok(registry.folder_of(id))
}

/// Keeps `one`, and gives its ID a name for its folders: what was kept of
/// that app before, and its folder name.
fn keep_new(shared: &Shared, one: &Developed) -> Result<(Option<Developed>, String), String> {
    let (uid, id) = (one.uid(), &one.app.id);
    let mut registry = shared.lock();
    if is_developed(id) {
        let taken = [Place::User(uid), Place::Everyone];
        if taken.iter().any(|place| registry.installed(*place, id).is_some()) {
            return Err(format!("a bundle with the ID {id} is installed: remove it first"));
        }
    }
    let before = registry.developed(uid, id).cloned();
    let mut next = registry.developing.clone();
    next.record(one.clone())?;
    let named = name_folders(&mut registry, id);
    match named.and_then(|name| save_apps(&next).map(|()| name)) {
        Ok(name) => {
            registry.developing = next;
            Ok((before, name))
        }
        Err(why) => {
            registry.release_developed_name(base_id(id));
            Err(why)
        }
    }
}

/// Says in the log and the history that `one` runs from its folder, where
/// `before` was kept of it: the history has an app's first build and each
/// new version, not every build.
fn tell_history(one: &Developed, before: Option<&Developed>) {
    let Developed { app, path } = one;
    audit!(
        "{} runs {} {} from {path}, signed by key {}",
        whom(app.place),
        app.id,
        app.version,
        app.key.encoded()
    );
    if before.is_some_and(|before| before.app.version == app.version) {
        return;
    }
    add_history(&Event {
        when: app.when,
        place: app.place,
        id: app.id.clone(),
        what: if before.is_some() { What::Updated } else { What::Installed },
        from: before.map(|before| before.app.version.clone()),
        to: Some(app.version.clone()),
        by: Some(one.uid()),
        note: format!("it runs from {path}"),
    });
}

/// How much of a folder a check looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Files {
    /// What the signed list says it holds: enough to say what app it is.
    Listed,
    /// Every file too, as an app that starts needs.
    Read,
}

/// The app `id` that `uid` runs from a folder, as that folder is now, and
/// its manifest; none when they run no such app from one.
///
/// # Errors
///
/// When the folder is not one it may run from, or holds another app.
pub(super) fn again(
    shared: &Shared,
    uid: u32,
    id: &str,
    files: Files,
) -> Result<Option<(Developed, Manifest)>, String> {
    let read = read_again(shared, uid, id)?;
    let Some(app) = read else { return Ok(None) };
    if files == Files::Read {
        app.check(shared, uid).map_err(|why| not_from(id, &app.path, &why))?;
    }
    Ok(Some((app.developed(uid, now()), app.signed.manifest)))
}

/// What is said of the app `id`, which does not run from the folder at
/// `path`.
fn not_from(id: &str, path: &str, why: &str) -> String {
    format!("{id} does not run from {path}: {why}")
}

/// Reads the folder that `uid` runs the app `id` from again. A build may have
/// changed since it was registered. A package may not: what is in its folder
/// then is another, which `bundle develop --package` empties the place for.
fn read_again(shared: &Shared, uid: u32, id: &str) -> Result<Option<App>, String> {
    let Some(kept) = shared.lock().developed(uid, id).cloned() else { return Ok(None) };
    let path = kept.path.as_str();
    let app = App::read(shared, uid, (path, FromFolder::of(id)), None)
        .map_err(|why| not_from(id, path, &why))?;
    if app.id() != id {
        let why = format!("it holds {}, which `bundle develop` runs", app.id());
        return Err(not_from(id, path, &why));
    }
    if !may_follow(&kept, &app.signed.list) {
        let why = "it holds another package, which `bundle develop --package` runs";
        return Err(not_from(id, path, why));
    }
    Ok(Some(app))
}

/// Whether what has the signed list `list` runs in the place of `kept`, with
/// what that was allowed and kept: any build of the same folder does, and of a
/// package that very one alone.
fn may_follow(kept: &Developed, list: &str) -> bool {
    FromFolder::of(&kept.app.id) != Some(FromFolder::Package) || kept.app.list == list
}

/// The app `id` that `uid` runs from a folder, as it is when they are asked
/// or say something of its permissions, and its manifest; none when they run
/// no such app from one.
///
/// # Errors
///
/// As [`again`].
pub(super) fn with_manifest(
    shared: &Shared,
    uid: u32,
    id: &str,
) -> Result<Option<(Installed, Manifest)>, String> {
    let app = read_again(shared, uid, id)?;
    Ok(app.map(|app| (app.developed(uid, now()).app, app.signed.manifest)))
}

/// The apps `uid` runs from folders, each with its manifest, as their
/// folders are now. One whose folder is gone or holds nothing that may run,
/// as while it is being built, is left out: its next build is told of.
pub(super) fn with_manifests(shared: &Shared, uid: u32) -> Vec<(Developed, Manifest)> {
    let ids: Vec<String> = {
        let registry = shared.lock();
        registry.developing.apps_of(uid).map(|one| one.app.id.clone()).collect()
    };
    let one = |id: String| {
        let app = read_again(shared, uid, &id).ok()??;
        Some((app.developed(uid, 0), app.signed.manifest))
    };
    ids.into_iter().filter_map(one).collect()
}

/// The folder that `uid` runs the app `id` from, open, and the manifest in
/// it; none when they run no such app from one.
///
/// # Errors
///
/// As [`again`].
pub(super) fn opened(
    shared: &Shared,
    uid: u32,
    id: &str,
) -> Result<Option<(Dir, Manifest)>, String> {
    Ok(read_again(shared, uid, id)?.map(|app| (app.folder, app.signed.manifest)))
}

/// Keeps that `one` starts, whose folder was just checked. Whether it is
/// another build than the last.
///
/// # Errors
///
/// When the app or its key was taken away as it started.
pub(super) fn starts(registry: &mut Registry, one: &Developed) -> Result<bool, String> {
    let (uid, id) = (one.uid(), &one.app.id);
    let kept = registry.developed(uid, id).filter(|kept| kept.path == one.path);
    let kept = kept.filter(|_| check_key(registry, uid, &one.app.key).is_ok());
    let Some(kept) = kept.filter(|kept| may_follow(kept, &one.app.list)) else {
        return Err(format!("{id} or its key was removed as it started"));
    };
    let is_another = kept.app.list != one.app.list;
    registry.developing.record(one.clone())?;
    if let Err(why) = save_apps(&registry.developing) {
        // The app starts all the same: only when it last ran is lost.
        eprintln!("bundled: {why}");
    }
    Ok(is_another)
}

/// The apps `uid` runs from folders, as `list` says them.
pub(super) fn listed(shared: &Shared, uid: u32) -> Vec<Listed> {
    let kept: Vec<(Developed, String)> = {
        let registry = shared.lock();
        let named = |one: &Developed| (one.clone(), registry.folder_of(&one.app.id));
        registry.developing.apps_of(uid).map(named).collect()
    };
    let one = |(one, folder): (Developed, String)| {
        let (app, path) = (one.app, one.path);
        let opened = folder::open(&path).ok();
        let signed = opened.as_ref().and_then(|folder| folder::read_signed(folder, uid).ok());
        let signed = signed.filter(|signed| released_as(&signed.manifest, &app.id));
        let name = signed.map_or_else(|| "?".into(), |signed| signed.manifest.name.0);
        Listed {
            place: app.place,
            id: app.id,
            folder,
            version: app.version,
            key: app.key,
            when: app.when,
            name: sheet::shown(&name, 60),
            flags: Flags::Unknown,
            catalog: None,
            held: false,
            held_since: None,
            held_by: None,
            held_reason: None,
            update: None,
            tonight: None,
            withdrawn: None,
            developed: Some(DevelopedIn { path, there: opened.is_some() }),
        }
    };
    kept.into_iter().map(one).collect()
}

/// Whether the app of `manifest` runs from a folder as `id`.
fn released_as(manifest: &Manifest, id: &str) -> bool {
    let released = manifest.full_id();
    match FromFolder::of(id) {
        Some(what) => id_of(&released, what) == id,
        None => released == id,
    }
}

/// The apps `uid` runs from folders, as `apps` says them: those that may be
/// started, which one whose folder is gone, or is being built, may not.
pub(super) fn offered(shared: &Shared, uid: u32) -> Vec<Offering> {
    let one = |(one, _): (Developed, Manifest)| {
        let Developed { app, path } = one;
        let from = AppFrom::Other(app.key);
        Offering { id: app.id, version: app.version, from, folder: path }
    };
    with_manifests(shared, uid).into_iter().map(one).collect()
}

/// What `info` says of the app `id` that `uid` runs from a folder; none
/// when they run no such app from one.
///
/// # Errors
///
/// When the folder does not even say which app it holds.
pub(super) fn about(shared: &Shared, uid: u32, id: &str) -> Result<Option<About>, String> {
    let Some(app) = read_again(shared, uid, id)? else { return Ok(None) };
    let (when, added) = {
        let registry = shared.lock();
        let when = registry.developed(uid, id).map_or_else(now, |kept| kept.app.when);
        let mut keys = registry.developing.keys_of(uid);
        (when, keys.find(|added| added.key == app.signed.key).cloned())
    };
    let trust = added
        .map_or(Trust::Developer, |added| Trust::Added { from: added.from, since: added.when });
    let refused = app.check(shared, uid).err();
    let Developed { app: installed, path: folder } = app.developed(uid, when);
    let Signed { manifest, listed, .. } = app.signed;
    let size = |path: &str| {
        let file = folder::open_file(&app.folder, path).and_then(fd_stat);
        file.map_or(0, |st| u64::try_from(st.st_size).unwrap_or(0))
    };
    let bytes = listed.iter().map(|entry| size(&entry.path)).sum();
    let files = listed.len();
    Ok(Some(About { installed, trust, folder, manifest, files, bytes, refused }))
}

/// Removes the app `id` that `uid` runs from a folder: what runs of it ends,
/// bundled runs it no more, and its data and what they said of it go. The
/// folder stays, as it is the developer's own. None when they run no such app
/// from one.
pub(super) fn remove(shared: &Shared, uid: u32, id: &str) -> Result<Option<String>, String> {
    if shared.lock().developed(uid, id).is_none() {
        return Ok(None);
    }
    remove_of(shared, &account(uid)?, id)
}

/// Removes the app `id` that `user` runs from a folder.
fn remove_of(shared: &Shared, user: &accounts::User, id: &str) -> Result<Option<String>, String> {
    let uid = user.uid;
    let Some((one, name)) = ({
        let registry = shared.lock();
        registry.developed(uid, id).map(|one| (one.clone(), registry.folder_of(id)))
    }) else {
        return Ok(None);
    };
    runs::end_from_folder(shared, uid, id, "you removed it")?;
    let mut gone = Vec::new();
    let mut add_ons = String::new();
    // Under the ID of its release, all that is the installed app's.
    if is_developed(id) {
        gone = forget_kept(shared, user, (id, &name))?;
        add_ons = match remove_its_add_ons(uid, (id, &name)) {
            Ok(Some(folder)) => format!(", and its add-ons in {folder}"),
            Ok(None) => String::new(),
            Err(why) => format!("; its add-ons stay: {why}"),
        };
    }
    {
        let mut registry = shared.lock();
        let forget = |kept: &mut Developing| Ok(kept.forget(uid, id));
        keep(&mut registry, forget, save_apps)?;
        registry.release_developed_name(base_id(id));
        save(&registry)?;
    }
    runs::changed(shared, Place::User(uid));
    let Developed { app, path } = one;
    let data = if gone.is_empty() { String::new() } else { format!(", {}", gone.join(" and ")) };
    audit!("{} removed {id} {}, which ran from {path}{data}", whom(app.place), app.version);
    add_history(&Event {
        when: now(),
        place: app.place,
        id: id.into(),
        what: What::Removed,
        from: Some(app.version.clone()),
        to: None,
        by: Some(uid),
        note: format!("{path} stays"),
    });
    let and = if is_developed(id) { ", and its data" } else { "" };
    Ok(Some(format!("removed {id} {}{and}{add_ons}; {path} stays", app.version)))
}

/// Removes the data and the `/tmp` of `user`'s app `id`, whose folders are
/// called `name`, and forgets what they said of its permissions: the paths of
/// the data that was there.
fn forget_kept(
    shared: &Shared,
    user: &accounts::User,
    (id, name): (&str, &str),
) -> Result<Vec<String>, String> {
    let uid = user.uid;
    let gone = shared.data.purge(user, (id, name))?;
    // Before the first app of a session there is no such folder.
    let of_apps = format!("{}/{uid}", signin::APPS_TMP);
    if let Ok(tmps) = Dir::open(&of_apps) {
        tmps.remove_tree(name, 0).map_err(|e| format!("{of_apps}/{name}: {e}"))?;
    }
    let mut grants = shared.grants();
    if grants.forget(uid, id) {
        save_grants(&grants, uid)?;
    }
    drop(grants);
    shared.added.forget_app(Some(uid), id)?;
    Ok(gone)
}

/// Removes what `uid` added to the app `id`, whose folders are called `name`:
/// where it was. Only a line has add-ons, which are data of it too (ADR 0388).
fn remove_its_add_ons(uid: u32, (id, name): (&str, &str)) -> Result<Option<String>, String> {
    if !id.contains('@') {
        return Ok(None);
    }
    remove_add_ons(Place::User(uid), (id, name))
}

/// `develop-keys`: the keys that may sign the folders `asker` runs apps
/// from, this computer's own first.
pub(super) fn keys(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
) -> Result<String, String> {
    let keys = keys_of(&shared.lock(), asker);
    for key in &keys {
        connection.send(&Answer::DevelopKey(key.clone())).map_err(|e| format!("{e}"))?;
    }
    Ok(format!("{} keys", keys.len()))
}

fn keys_of(registry: &Registry, uid: u32) -> Vec<DevelopKey> {
    let own = registry.developer_key(uid).map(|key| DevelopKey { key, added: None });
    let added = registry
        .developing
        .keys_of(uid)
        .map(|one| DevelopKey { key: one.key, added: Some((one.from.clone(), one.when)) });
    own.into_iter().chain(added).collect()
}

/// `develop-key-add`: lets `key`, of the computer `from`, sign the folders
/// that `asker` runs apps from, and nothing that installs, and tells them.
pub(super) fn add_key(
    shared: &Shared,
    connection: &Connection,
    asker: u32,
    key: PublicKey,
    from: &str,
) -> Result<String, String> {
    outside_apps(shared, &connection.stream)?;
    allowed(fs::read_to_string(SETTINGS))?;
    if !run::started_by_authd(asker) {
        return Err("only a person's account adds a key".into());
    }
    if take_key(shared, asker, key, from)? {
        let (title, body) = notice(from, &key.encoded());
        let sent = notifyd::send_to("bundled", &title, &body, notifyd::Urgency::Normal, &[asker]);
        if let Err(why) = sent {
            eprintln!("bundled: user {asker} was not told of an added key: {}", why.message);
        }
    }
    Ok(format!("apps signed on {from} run here as yours, and install nothing"))
}

/// Keeps `key` of the computer `from` among those `asker` added. Whether it
/// is a new one, which they are told of.
fn take_key(shared: &Shared, asker: u32, key: PublicKey, from: &str) -> Result<bool, String> {
    check_from(from)?;
    let new = {
        let mut registry = shared.lock();
        if registry.developer_key(asker) == Some(key) {
            return Err("this is your developer key on this computer, which signs your apps here \
                        already"
                .into());
        }
        let one = AddedKey { uid: asker, key, from: from.into(), when: now() };
        keep(&mut registry, |kept| kept.add_key(one), save_keys)?
    };
    if new {
        let encoded = key.encoded();
        audit!("{} added key {encoded} of {from}, for apps in folders", whom(Place::User(asker)));
    }
    Ok(new)
}

/// The title and the words of the notification about the key `encoded`,
/// which came from the computer `from`.
fn notice(from: &str, encoded: &str) -> (String, String) {
    (
        format!("{from} may now run apps here as yours"),
        format!(
            "Its key was added for apps that run from their folders. If you did not add it, \
             `bundle develop --remove-key {encoded}` in a terminal removes it, and \
             `bundle develop --keys` lists such keys."
        ),
    )
}

/// `develop-key-remove`: forgets `key` of `asker`'s, and ends what runs from
/// a folder it signed.
pub(super) fn remove_key(shared: &Shared, asker: u32, key: &PublicKey) -> Result<String, String> {
    let removed = {
        let mut registry = shared.lock();
        if registry.developer_key(asker) == Some(*key) {
            return Err("this is your developer key on this computer, not one you added".into());
        }
        let none = "no such key was added: `bundle develop --keys` lists those that were";
        let remove = |kept: &mut Developing| kept.remove_key(asker, key).ok_or(none.into());
        keep(&mut registry, remove, save_keys)?
    };
    let (from, encoded) = (removed.from, key.encoded());
    let ended = runs::end_signed_by(shared, asker, key, &format!("you removed the key of {from}"));
    audit!("{} removed key {encoded} of {from}", whom(Place::User(asker)));
    runs::changed(shared, Place::User(asker));
    let running = if ended > 0 { format!("; {ended} running ended") } else { String::new() };
    Ok(format!("removed the key of {from}: no app it signs runs here{running}"))
}

/// Forgets the apps and the keys of the account `uid`, which goes.
pub(super) fn forget_person(shared: &Shared, uid: u32) -> Result<(), String> {
    let mut registry = shared.lock();
    let ids: Vec<String> =
        registry.developing.apps_of(uid).map(|one| base_id(&one.app.id).to_string()).collect();
    let mut next = registry.developing.clone();
    if !next.forget_person(uid) {
        return Ok(());
    }
    save_apps(&next)?;
    save_keys(&next)?;
    registry.developing = next;
    for id in &ids {
        registry.release_developed_name(id);
    }
    save(&registry)
}

#[cfg(test)]
pub(super) mod tests;
