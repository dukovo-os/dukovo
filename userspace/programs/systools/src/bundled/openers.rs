// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which app opens a kind of files or links, as bundled answers it, and who
//! may choose that (ADR 0760). The order is [`bundles::openers`]'s.
//!
//! What a person chose is kept in [`FOLDER`], root's, and what an
//! administrator chose for everyone in [`EVERYONES`]. **No program chooses
//! for a person.** bundled takes a choice from Atlas and from Settings,
//! where the person made it, and only from one that authd(8) started: who
//! starts a program may have it do anything, so an Atlas that a script
//! starts says no more than the script. For anyone else it asks the person
//! at the trusted prompt or the secure screen.
//!
//! An app can ask to open its kinds by itself ([`wish`]), once: whatever the
//! person says, it is not asked again.
//!
//! What was chosen is in the audit log. A kind that opens in an unexpected
//! app is explained by `open --explain`, which says the step that chose it.
//!
//! [`bundles::openers`]: crate::bundles::openers

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use accounts::request::{CANCELLED, Choice, Question};
use launchers::openers::{At, write};
use sysapi::lineage::{self, FileId, Lineage};

use super::{
    NAME_SHOWN, Shared, account, ask_person, asked_at, asked_of_process, installed_manifest, now,
    write_whole,
};
use crate::bundles::openers::{App, Apps, Choices, Declared, ToOpen};
use crate::bundles::protocol::RunOf;
use crate::bundles::registry::{Installed, Place, Registry};
use crate::bundles::sheet;
use crate::util::{self, Fail};

/// Where each person's choices are, a file named by their number.
pub(super) const FOLDER: &str = "/system/state/defaults";

/// The choices of an administrator for everyone.
const EVERYONES: &str = "/system/settings/defaults";

/// The programs in which a person chooses, whose word is theirs when
/// [`STARTER`] started them.
const PERSONS: [&str; 2] = ["/system/commands/atlas", "/system/commands/settings"];

/// authd(8), which starts what a person starts on their desktop.
const STARTER: &str = "/system/commands/authd";

/// The most kinds, and the most apps, that a question names. It says how
/// many others there are.
const NAMES_SHOWN: usize = 3;

/// What bundled keeps of who opens what.
pub(super) struct Kept {
    /// [`FOLDER`], and [`EVERYONES`].
    at: (String, String),
    people: Mutex<BTreeMap<u32, Choices>>,
    /// The text of [`EVERYONES`] as it was read last, and what it says.
    everyones: Mutex<Everyones>,
    /// Held while [`EVERYONES`] is read, changed and written.
    changing: Mutex<()>,
    /// What each bundle declares, with the version it was read of: a
    /// manifest is sealed with its bundle.
    declared: Mutex<HashMap<(Place, String), OfVersion>>,
}

/// What a bundle declares in the version that is installed.
type OfVersion = (Installed, Arc<Declared>);

struct Everyones {
    text: String,
    says: Result<Choices, String>,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            at: (FOLDER.to_owned(), EVERYONES.to_owned()),
            people: Mutex::default(),
            everyones: Mutex::default(),
            changing: Mutex::default(),
            declared: Mutex::default(),
        }
    }
}

impl Default for Everyones {
    fn default() -> Everyones {
        Everyones { text: String::new(), says: Ok(Choices::default()) }
    }
}

fn locked<T>(kept: &Mutex<T>) -> MutexGuard<'_, T> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Kept {
    /// Reads every person's choices. A file that does not read is set aside
    /// as `UID.bad`, and its person has chosen nothing.
    ///
    /// # Errors
    ///
    /// When the folder cannot be made or read.
    pub(super) fn read() -> Result<Kept, Fail> {
        Kept::default().read_people()
    }

    fn read_people(self) -> Result<Kept, Fail> {
        let folder = &self.at.0;
        let failed = |e| util::failed(folder, e);
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .and_then(|()| fs::set_permissions(folder, fs::Permissions::from_mode(0o700)))
            .map_err(failed)?;
        let mut people = BTreeMap::new();
        for entry in fs::read_dir(folder).map_err(failed)?.flatten() {
            let name = entry.file_name();
            let Some(uid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let path = format!("{folder}/{uid}");
            let read = fs::read_to_string(&path).map_err(|e| e.to_string());
            match read.and_then(|text| Choices::read(&text)) {
                Ok(choices) => {
                    people.insert(uid, choices);
                }
                Err(why) => {
                    eprintln!("bundled: {path}: {why}; set aside as {uid}.bad");
                    let _ = fs::rename(&path, format!("{path}.bad"));
                }
            }
        }
        Ok(Kept { people: Mutex::new(people), ..self })
    }

    /// What the account `uid` chose.
    fn mine(&self, uid: u32) -> Choices {
        locked(&self.people).get(&uid).cloned().unwrap_or_default()
    }

    /// What an administrator chose for everyone. The file may be written by
    /// hand, so it is looked at each time, and what is wrong with it is said
    /// in the log once.
    ///
    /// # Errors
    ///
    /// When the file does not read.
    fn read_everyones(&self) -> Result<Choices, String> {
        let path = &self.at.1;
        let text = match fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            text => text.map_err(|e| format!("{path}: {e}"))?,
        };
        let mut kept = locked(&self.everyones);
        if kept.text != text {
            let says = Choices::read(&text).map_err(|why| format!("{path}: {why}"));
            if let Err(why) = &says {
                eprintln!("bundled: {why}; nothing is chosen for everyone");
            }
            *kept = Everyones { text, says };
        }
        kept.says.clone()
    }

    /// [`Kept::read_everyones`], where a file that does not read chooses
    /// nothing.
    fn everyones(&self) -> Choices {
        self.read_everyones().unwrap_or_default()
    }

    /// Changes what is kept of the people that `whose` says, and of an
    /// administrator's choices for `everyone`, where `change` says that it
    /// changed something. A file of the administrator's that does not read
    /// chooses nothing, and is left as it is.
    ///
    /// # Errors
    ///
    /// When a file cannot be written: its choices stay as they were, and the
    /// others are changed.
    pub(super) fn change(
        &self,
        whose: impl Fn(u32) -> bool,
        everyone: bool,
        change: impl Fn(&mut Choices) -> bool,
    ) -> Result<(), String> {
        let mut done = Ok(());
        if everyone && self.read_everyones().is_ok() {
            done = self.change_everyones(|choices| Ok(change(choices)));
        }
        let mut people = locked(&self.people);
        for (uid, kept) in people.iter_mut().filter(|(uid, _)| whose(**uid)) {
            let mut choices = kept.clone();
            if change(&mut choices) {
                match self.save(*uid, &choices) {
                    Ok(()) => *kept = choices,
                    failed => done = done.and(failed),
                }
            }
        }
        done
    }

    /// Changes what an administrator chose for everyone, where `change` says
    /// that it changed something.
    ///
    /// # Errors
    ///
    /// When the file does not read or cannot be written, or as `change`
    /// says.
    fn change_everyones(
        &self,
        change: impl FnOnce(&mut Choices) -> Result<bool, String>,
    ) -> Result<(), String> {
        let _alone = locked(&self.changing);
        let mut choices = self.read_everyones()?;
        if change(&mut choices)? { save_at(&self.at.1, &choices, 0o644) } else { Ok(()) }
    }

    /// Changes what the account `uid` chose, as [`Kept::change`] does.
    fn change_mine(
        &self,
        uid: u32,
        change: impl FnOnce(&mut Choices) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut people = locked(&self.people);
        let mut choices = people.get(&uid).cloned().unwrap_or_default();
        change(&mut choices)?;
        self.save(uid, &choices)?;
        people.insert(uid, choices);
        Ok(())
    }

    /// Forgets all that the account `uid` chose.
    ///
    /// # Errors
    ///
    /// When its file cannot be removed.
    pub(super) fn forget_person(&self, uid: u32) -> Result<(), String> {
        locked(&self.people).remove(&uid);
        self.save(uid, &Choices::default())
    }

    /// Writes what the account `uid` chose, whole or not at all.
    fn save(&self, uid: u32, choices: &Choices) -> Result<(), String> {
        save_at(&format!("{}/{uid}", self.at.0), choices, 0o600)
    }
}

/// Writes `choices` at `path`, where there is no file when nothing was
/// chosen.
fn save_at(path: &str, choices: &Choices, mode: u32) -> Result<(), String> {
    if !choices.is_empty() {
        return write_whole(path, &choices.text(), mode);
    }
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("{path}: {e}")),
        _ => Ok(()),
    }
}

/// What the system's own programs open, from the sealed image.
fn system() -> &'static [App] {
    static SYSTEM: OnceLock<Vec<App>> = OnceLock::new();
    SYSTEM.get_or_init(|| {
        let (all, passed) = launchers::system_openers(Path::new(launchers::DIR));
        for why in passed {
            eprintln!("bundled: a launcher is passed over: {why}");
        }
        let opens = all.into_iter().filter(|(_, opens)| !opens.is_empty());
        let app = |(system, opens): (launchers::System, Vec<_>)| {
            let l = system.launcher;
            App::new((l.id, l.name, l.terminal), None, &opens, file_types::system())
        };
        opens.map(app).collect()
    })
}

/// The bundles in `places` that may run, and since when each is there. One in
/// an earlier place hides those of its ID in later ones, as for `run`, also
/// when it was stopped itself.
fn first_of_each(
    registry: &Registry,
    places: impl Iterator<Item = Place>,
) -> Vec<(u64, Installed)> {
    let mut each: BTreeMap<&str, (u64, &Installed)> = BTreeMap::new();
    for place in places {
        for i in registry.installed.iter().filter(|i| i.place == place) {
            let since = registry.first_installed(i);
            each.entry(&i.id)
                // The same app was there for them before they had their own.
                .and_modify(|(first, own)| {
                    if own.key == i.key {
                        *first = since.min(*first);
                    }
                })
                .or_insert((since, i));
        }
    }
    let runs = |(_, i): &(u64, &Installed)| registry.stopped(i.place, &i.id).is_none();
    each.into_values().filter(runs).map(|(since, i)| (since, i.clone())).collect()
}

/// What the bundles that the account `uid` can run declare, or with none
/// those of everyone's alone, the first installed first.
fn bundles(shared: &Shared, uid: Option<u32>) -> Vec<Arc<Declared>> {
    let places = uid.map(Place::User).into_iter().chain([Place::Everyone]);
    let registry = shared.lock();
    let mut installed = first_of_each(&registry, places);
    installed.sort_by(|(first, a), (then, b)| (first, &a.id).cmp(&(then, &b.id)));
    let mut kept = locked(&shared.openers.declared);
    kept.retain(|(place, id), _| registry.installed(*place, id).is_some());
    let declared = installed.into_iter().filter_map(|(_, i)| {
        let at = (i.place, i.id.clone());
        if let Some((_, declared)) = kept.get(&at).filter(|(of, _)| *of == i) {
            return Some(Arc::clone(declared));
        }
        let manifest = installed_manifest(&registry, i.place, &i.id)
            .inspect_err(|why| eprintln!("bundled: what {} opens: {why}", i.id))
            .ok()?;
        let declared = Arc::new(Declared::of(&i.id, i.key, &manifest, file_types::system()));
        kept.insert(at, (i, Arc::clone(&declared)));
        Some(declared)
    });
    declared.filter(|declared| !declared.is_empty()).collect()
}

/// `openers`: the lines that say which apps of the account `uid` open `of`,
/// a kind and the file's name if that is known, or with none every kind.
///
/// # Errors
///
/// When there is no such kind.
pub(super) fn list(
    shared: &Shared,
    uid: u32,
    of: Option<&(String, Option<String>)>,
    at: At,
) -> Result<Vec<u8>, String> {
    let bundles = bundles(shared, Some(uid));
    let apps = Apps::new(file_types::system(), system(), &bundles);
    let (mine, everyones) = (shared.openers.mine(uid), shared.openers.everyones());
    Ok(match of {
        Some((kind, name)) => {
            write(&[apps.openers((kind, name.as_deref()), at, &mine, &everyones)?])
        }
        None => write(&apps.all(at, &mine, &everyones)),
    })
}

/// Which program the numbers of a mount and a file on it are of.
fn file(path: &str) -> Option<FileId> {
    fs::metadata(path).ok().map(|metadata| FileId::of(&metadata))
}

/// Whether the process whose `lineage` this is speaks for the person `uid`
/// themselves: it is one of `persons`, as `starter` started it.
fn is_the_persons(
    lineage: &Lineage,
    uid: u32,
    persons: &[Option<FileId>],
    starter: Option<FileId>,
) -> bool {
    let [program, parent, ..] = lineage.processes.as_slice() else { return false };
    program.user == uid
        && program.programs == 1
        && program.file.is_some()
        && persons.contains(&program.file)
        && parent.user == 0
        && parent.file.is_some()
        && parent.file == starter
}

/// Whether the program at the other end of `stream` needs no question to
/// choose for `uid`.
fn is_trusted(stream: &UnixStream, uid: u32) -> bool {
    lineage::of(stream).is_ok_and(|of| is_the_persons(&of, uid, &PERSONS.map(file), file(STARTER)))
}

/// `choose` and `unchoose`: has the app `launcher` open `kinds` by itself, or
/// with none takes back what was chosen, for `asker` or for `everyone`. All
/// of them are kept, or none.
///
/// Taking back needs no question: what opens a kind then is what would have
/// without the choice.
///
/// # Errors
///
/// What the person is told: the app does not open one of the kinds, they
/// said no, or nobody can ask them.
pub(super) fn choose(
    shared: &Shared,
    stream: &UnixStream,
    asker: u32,
    (kinds, launcher): (&[String], Option<&str>),
    everyone: bool,
) -> Result<String, String> {
    if everyone && asker != 0 {
        return Err("what opens files for everyone is an administrator's choice: run elevate \
                    open --default --for-everyone"
            .into());
    }
    let whom = super::whom(if everyone { Place::Everyone } else { Place::User(asker) });
    let bundles = bundles(shared, (!everyone).then_some(asker));
    let apps = Apps::new(file_types::system(), system(), &bundles);
    let Some(launcher) = launcher else {
        // The app that brought a kind may be gone.
        let named =
            |kind: &String| apps.named(kind).unwrap_or_else(|_| (kind.clone(), kind.clone()));
        let (kinds, words): (Vec<String>, Vec<String>) = kinds.iter().map(named).unzip();
        let taken = |choices: &mut Choices| {
            // Each is taken back, so nothing stops at the first.
            kinds.iter().filter(|kind| choices.take_back(kind).is_some()).count() > 0
        };
        if everyone {
            shared.openers.change_everyones(|choices| Ok(taken(choices)))?;
        } else {
            shared.openers.change(|uid| uid == asker, false, taken)?;
        }
        audit!("nothing is chosen for {whom} to open {}", kinds.join(", "));
        return Ok(format!("no app is chosen for {}", some_of(&words, "kind")));
    };
    let (mine, everyones) = (shared.openers.mine(asker), shared.openers.everyones());
    let to_open = kinds.iter().map(|kind| apps.choice((kind, launcher), &mine, &everyones));
    let to_open: Vec<ToOpen<'_>> = to_open.collect::<Result<_, _>>()?;
    let app = to_open.first().ok_or("there is no kind to choose it for")?.app;
    if !everyone && asker != 0 && !is_trusted(stream, asker) {
        let at = asked_at(stream, asker);
        let text = question(app, &to_open);
        yes(at.as_ref(), asker, &text)?;
    }
    let choose = |choices: &mut Choices| {
        to_open.iter().try_for_each(|to_open| choices.choose(&to_open.kind, app, now()))
    };
    if everyone {
        shared.openers.change_everyones(|choices| choose(choices).map(|()| true))?;
    } else {
        shared.openers.change_mine(asker, choose)?;
    }
    let names: Vec<&str> = to_open.iter().map(|to_open| to_open.kind.as_str()).collect();
    audit!("{launcher} is chosen for {whom} to open {}", names.join(", "));
    let words: Vec<&str> = to_open.iter().map(|to_open| to_open.words.as_str()).collect();
    Ok(format!("{} opens {}", app.name, some_of(&words, "kind")))
}

/// What the person is asked: whether `app` is to open what `all` say. The
/// kinds come first, as a console cuts what does not fit on its line.
fn question(app: &App, all: &[ToOpen<'_>]) -> String {
    let name = sheet::shown(&app.name, NAME_SHOWN);
    let named = match app.launcher.split_once('/') {
        Some((id, _)) => format!("{name} ({id})"),
        None => name,
    };
    let kinds: Vec<&str> = all.iter().map(|to_open| to_open.words.as_str()).collect();
    let before: BTreeSet<&str> =
        all.iter().filter_map(|to_open| to_open.in_place_of.as_deref()).collect();
    let before: Vec<&str> = before.into_iter().collect();
    let in_place_of = if before.is_empty() {
        String::new()
    } else {
        format!(", in place of {}", some_of(&before, "app"))
    };
    format!("{}: always open with {named}{in_place_of}", some_of(&kinds, "kind"))
}

/// The first few of `names`, and how many more there are of what `one` is
/// called: "A, B, C and 2 more kinds".
fn some_of(names: &[impl AsRef<str>], one: &str) -> String {
    let shown = names.iter().take(NAMES_SHOWN);
    let shown: Vec<String> = shown.map(|name| sheet::shown(name.as_ref(), NAME_SHOWN)).collect();
    let more = match names.len().saturating_sub(NAMES_SHOWN) {
        0 => String::new(),
        1 => format!(" and 1 more {one}"),
        more => format!(" and {more} more {one}s"),
    };
    shown.join(", ") + &more
}

/// Why the person did not say yes.
#[derive(Debug, PartialEq, Eq)]
enum Not {
    /// There is nowhere to ask them.
    Asked,
    /// They said no or nothing, or what they said was lost.
    Chosen(String),
}

impl From<Not> for String {
    fn from(not: Not) -> String {
        match not {
            Not::Asked => "it is asked on a console or the secure screen, where no program can \
                           answer for you, and this was run from neither"
                .into(),
            Not::Chosen(why) => why,
        }
    }
}

/// Asks `uid`, at `at`, the question `text`.
///
/// # Errors
///
/// When they did not say yes, or cannot be asked.
fn yes(at: Option<&(String, u64)>, uid: u32, text: &str) -> Result<(), Not> {
    let at = at.ok_or(Not::Asked)?;
    let name = account(uid).map_err(Not::Chosen)?.name;
    let word = ask_person(at, &name, Question::Opener, text).map_err(Not::Chosen)?;
    match Choice::from_word(&word) {
        Some(Choice::Always) => Ok(()),
        Some(_) => Err(Not::Chosen("not chosen: you said no".into())),
        None if word == CANCELLED => Err(Not::Chosen("not chosen: you closed the question".into())),
        None => Err(Not::Asked),
    }
}

/// What an app would open by itself, for the person to be asked about.
pub(super) struct Wish {
    uid: u32,
    id: String,
    /// The terminal and the login they are asked at.
    at: (String, u64),
    /// What they are asked.
    text: String,
    /// Each kind's name, and the app of the bundle's that opens it.
    kinds: Vec<(String, App)>,
}

/// `wish`: the app that `run` is, whose first process is `process`, would
/// open its kinds by itself. None if it does already.
///
/// The person `uid` is asked once for each app, whatever they say and
/// whichever version of it asks.
///
/// # Errors
///
/// When it asked before, or the person cannot be asked.
pub(super) fn wish(
    shared: &Shared,
    uid: u32,
    process: u64,
    run: &RunOf,
) -> Result<Option<Wish>, String> {
    let id = &run.id;
    let bundles = bundles(shared, Some(uid));
    let apps = Apps::new(file_types::system(), system(), &bundles);
    let (mine, everyones) = (shared.openers.mine(uid), shared.openers.everyones());
    let wishes = apps.wishes((id, &run.key), &mine, &everyones);
    let Some(first) = wishes.first() else { return Ok(None) };
    let text = question(first.app, &wishes);
    let at = asked_of_process(process, uid)
        .ok_or_else(|| format!("{id} runs where nobody can be asked"))?;
    // Noted before the question, so that two runs of it do not ask twice.
    shared.openers.change_mine(uid, |choices| {
        if choices.has_asked(id, &run.key) {
            return Err(format!("{id} asked before: the person chooses it if they want it"));
        }
        choices.note_asked(id, run.key, now())
    })?;
    let kinds = wishes.into_iter().map(|wish| (wish.kind, wish.app.clone())).collect();
    Ok(Some(Wish { uid, id: id.clone(), at, text, kinds }))
}

impl Wish {
    /// Asks the person, waits for what they say, and keeps a yes. An app
    /// that was removed meanwhile has nothing: a choice counts for an app
    /// that is there. One that could not be asked about may ask again.
    pub(super) fn ask(self, shared: &Shared) {
        let Wish { uid, id, at, text, kinds } = self;
        let whom = super::whom(Place::User(uid));
        let kept = yes(Some(&at), uid, &text).and_then(|()| {
            let choose = |choices: &mut Choices| {
                kinds.iter().try_for_each(|(kind, app)| choices.choose(kind, app, now()))
            };
            shared.openers.change_mine(uid, choose).map_err(Not::Chosen)
        });
        let Err(not) = kept else {
            audit!("{id} is chosen for {whom} to open {} kinds, as it asked", kinds.len());
            return;
        };
        let was_asked = not != Not::Asked;
        audit!("{id} asked to open {} kinds for {whom}: {}", kinds.len(), String::from(not));
        if !was_asked {
            let again = |choices: &mut Choices| {
                choices.take_back_asked(&id);
                Ok(())
            };
            if let Err(why) = shared.openers.change_mine(uid, again) {
                eprintln!("bundled: {id} cannot ask again: {why}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use sysapi::lineage::Process;

    use super::*;
    use crate::bundles::catalogs::Kind;
    use crate::bundles::minisign::SecretKey;
    use crate::bundles::registry::{Source, Withdrawn};

    fn id(file: u64) -> Option<FileId> {
        Some(FileId { mount: 2, file })
    }

    /// A process of `user` that runs `file`, the `programs`th since it was
    /// made.
    fn process(user: u32, file: Option<FileId>, programs: u32) -> Process {
        Process {
            number: 71,
            user,
            login: 640,
            login_kind: None,
            terminal: None,
            foreground: false,
            file,
            programs,
            path: "/system/commands/atlas".into(),
            path_cut: false,
        }
    }

    #[test]
    fn a_choice_is_the_persons_own_only_from_a_program_that_authd_started() {
        const ATLAS: u64 = 10;
        const AUTHD: u64 = 11;
        const SHELL: u64 = 12;
        let trusts = |processes: &[Process]| {
            let lineage = Lineage { processes: processes.to_vec(), cut: false };
            is_the_persons(&lineage, 1000, &[id(ATLAS), None], id(AUTHD))
        };
        let atlas = process(1000, id(ATLAS), 1);
        let authd = process(0, id(AUTHD), 1);
        assert!(trusts(&[atlas.clone(), authd.clone(), process(0, id(1), 1)]));
        for wrong in [
            vec![],
            vec![atlas.clone()],
            // A script that starts Atlas, and one that becomes it.
            vec![atlas.clone(), process(1000, id(SHELL), 1), authd.clone()],
            vec![process(1000, id(ATLAS), 2), authd.clone()],
            // Another program, one that no file is known of, another person.
            vec![process(1000, id(SHELL), 1), authd.clone()],
            vec![process(1000, None, 1), authd.clone()],
            vec![process(1001, id(ATLAS), 1), authd.clone()],
            // What is not authd, or a person's authd.
            vec![atlas.clone(), process(0, id(SHELL), 1)],
            vec![atlas.clone(), process(0, None, 1)],
            vec![atlas.clone(), process(1000, id(AUTHD), 1)],
        ] {
            assert!(!trusts(&wrong), "{wrong:?}");
        }
        // Without its files there is nobody to trust.
        let lineage = Lineage { processes: vec![atlas, process(0, None, 1)], cut: false };
        assert!(!is_the_persons(&lineage, 1000, &[id(ATLAS)], None));
    }

    /// What is kept in a folder of its own, which goes with this.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let folder = format!("bundled-openers-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            fs::create_dir_all(&folder).unwrap();
            Scratch(folder)
        }

        fn path(&self, name: &str) -> String {
            self.0.join(name).to_str().unwrap().to_owned()
        }

        fn read(&self) -> Kept {
            let at = (self.path("people"), self.path("everyone"));
            Kept { at, ..Kept::default() }.read_people().unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn nano() -> App {
        App::new(("nano".into(), "nano".into(), true), None, [], file_types::system())
    }

    #[test]
    fn what_was_chosen_is_there_after_bundled_starts_again() {
        let scratch = Scratch::new("again");
        let kept = scratch.read();
        kept.change_mine(1000, |choices| choices.choose("text/plain", &nano(), 5)).unwrap();
        kept.change_mine(1001, |choices| choices.choose("text/html", &nano(), 6)).unwrap();
        kept.change_everyones(|choices| choices.choose("text/css", &nano(), 7).map(|()| true))
            .unwrap();
        let mode = |path: String| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(scratch.path("people/1000")), 0o600);
        assert_eq!(mode(scratch.path("everyone")), 0o644);

        let again = scratch.read();
        assert_eq!(again.mine(1000), kept.mine(1000));
        assert_eq!(again.mine(1000).text(), "text/plain\tnano\t-\t5\n");
        assert_eq!(again.everyones().text(), "text/css\tnano\t-\t7\n");
        // One person's go, and the others' stay.
        again.forget_person(1000).unwrap();
        assert!(again.mine(1000).is_empty() && !again.mine(1001).is_empty());
        assert!(!Path::new(&scratch.path("people/1000")).exists());
        // Nothing of a change that failed is kept.
        let refused = again.change_mine(1001, |choices| {
            choices.take_back("text/html");
            Err("no".into())
        });
        assert!(refused.is_err());
        assert!(!again.mine(1001).is_empty());
    }

    #[test]
    fn a_persons_file_that_does_not_read_is_set_aside() {
        let scratch = Scratch::new("aside");
        drop(scratch.read());
        fs::write(scratch.path("people/1000"), "nonsense\n").unwrap();
        fs::write(scratch.path("people/1001"), "text/plain\tnano\t-\t5\n").unwrap();
        let kept = scratch.read();
        assert!(kept.mine(1000).is_empty() && !kept.mine(1001).is_empty());
        assert_eq!(fs::read_to_string(scratch.path("people/1000.bad")).unwrap(), "nonsense\n");
    }

    #[test]
    fn an_administrators_file_that_does_not_read_holds_nothing_else_up() {
        let scratch = Scratch::new("everyone");
        let kept = scratch.read();
        kept.change_mine(1000, |choices| choices.choose("text/plain", &nano(), 5)).unwrap();
        let by_hand = "text/plain\tnano\t-\t5\n\n";
        fs::write(scratch.path("everyone"), by_hand).unwrap();
        assert!(kept.everyones().is_empty());
        let take_back = |choices: &mut Choices| choices.take_back("text/plain").is_some();
        kept.change(|_| true, true, take_back).unwrap();
        assert!(kept.mine(1000).is_empty());
        // Nobody writes over it but whoever mends it, who hears what is wrong.
        let why = kept.change_everyones(|choices| Ok(take_back(choices))).unwrap_err();
        assert!(why.contains("line 2"), "{why}");
        assert_eq!(fs::read_to_string(scratch.path("everyone")).unwrap(), by_hand);
        fs::write(scratch.path("everyone"), by_hand.trim_end()).unwrap();
        kept.change(|_| true, true, take_back).unwrap();
        assert!(!Path::new(&scratch.path("everyone")).exists());
    }

    #[test]
    fn a_persons_own_copy_hides_everyones_and_is_as_old_as_the_same_publishers() {
        let key = |n: u8| SecretKey::generate(&[n; 40]).unwrap().public();
        let bundle = |place, id: &str, n: u8, when| Installed {
            place,
            id: id.into(),
            version: "1.0.0".into(),
            key: key(n),
            list: "ab".repeat(32),
            when,
        };
        let me = Place::User(1000);
        let mut registry = Registry::default();
        for one in [
            bundle(Place::Everyone, "org.example.a", 1, 10),
            bundle(Place::Everyone, "org.example.b", 1, 20),
            bundle(Place::Everyone, "org.example.c", 1, 30),
            bundle(me, "org.example.a", 1, 40),
            bundle(me, "org.example.b", 2, 50),
            bundle(me, "org.example.c", 1, 60),
        ] {
            registry.record(one, None);
        }
        assert!(registry.withdraw(Withdrawn {
            source: Source::Feed(me),
            id: "org.example.c".into(),
            version: "1.0.0".into(),
            sha256: "cd".repeat(32),
            kind: Kind::Malicious,
            since: 70,
            reason: "it steals".into(),
        }));
        let of = |places: &[Place]| -> Vec<(u64, Place, String)> {
            let each = first_of_each(&registry, places.iter().copied());
            each.into_iter().map(|(since, i)| (since, i.place, i.id)).collect()
        };
        assert_eq!(
            of(&[me, Place::Everyone]),
            [(10, me, "org.example.a".into()), (50, me, "org.example.b".into())]
        );
        assert_eq!(of(&[Place::Everyone]).len(), 3);
    }

    #[test]
    fn a_question_names_the_app_and_a_few_kinds() {
        let app = |launcher: &str, name: &str| {
            App::new((launcher.into(), name.into(), false), None, [], file_types::system())
        };
        let (notes, nano) = (app("org.example.notes/main", "Notes\u{1b}"), nano());
        let asked = |app: &App, before: &[Option<&str>]| {
            let to_open = |(n, before): (usize, &Option<&str>)| ToOpen {
                kind: String::new(),
                words: format!("Kind {}", n + 1),
                app,
                in_place_of: before.map(str::to_owned),
            };
            question(app, &before.iter().enumerate().map(to_open).collect::<Vec<_>>())
        };
        assert_eq!(asked(&notes, &[None]), "Kind 1: always open with Notes  (org.example.notes)");
        assert_eq!(
            asked(&notes, &[None; 4]),
            "Kind 1, Kind 2, Kind 3 and 1 more kind: always open with Notes  (org.example.notes)"
        );
        // Who loses a kind is named, also for one that is not.
        let before = [Some("Mosaic"), None, Some("Mosaic"), None, Some("Paper")];
        assert_eq!(
            asked(&nano, &before),
            "Kind 1, Kind 2, Kind 3 and 2 more kinds: always open with nano, in place of Mosaic, \
             Paper"
        );
    }
}
