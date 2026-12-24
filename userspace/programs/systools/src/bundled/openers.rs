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

use std::collections::{BTreeMap, HashMap};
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
use crate::bundles::openers::{App, Apps, Choices, Declared};
use crate::bundles::protocol::RunOf;
use crate::bundles::registry::{Installed, Place};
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

/// The most kinds a question names, and says of the others how many.
const KINDS_SHOWN: usize = 3;

/// What bundled keeps of who opens what.
#[derive(Default)]
pub(super) struct Kept {
    people: Mutex<BTreeMap<u32, Choices>>,
    /// The text of [`EVERYONES`] as it was read last, and what it says.
    everyones: Mutex<Everyones>,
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
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(FOLDER)
            .and_then(|()| fs::set_permissions(FOLDER, fs::Permissions::from_mode(0o700)))
            .map_err(|e| util::failed(&FOLDER, e))?;
        let mut people = BTreeMap::new();
        for entry in fs::read_dir(FOLDER).map_err(|e| util::failed(&FOLDER, e))?.flatten() {
            let name = entry.file_name();
            let Some(uid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let path = format!("{FOLDER}/{uid}");
            let read = fs::read_to_string(&path).map_err(|e| e.to_string());
            match read.and_then(|text| Choices::read(&text)) {
                Ok(choices) => {
                    people.insert(uid, choices);
                }
                Err(why) => {
                    eprintln!("bundled: {path}: {why}; set aside as {uid}.bad");
                    let _ = fs::rename(&path, format!("{FOLDER}/{uid}.bad"));
                }
            }
        }
        Ok(Kept { people: Mutex::new(people), ..Kept::default() })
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
        let text = match fs::read_to_string(EVERYONES) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            text => text.map_err(|e| format!("{EVERYONES}: {e}"))?,
        };
        let mut kept = locked(&self.everyones);
        if kept.text != text {
            let says = Choices::read(&text).map_err(|why| format!("{EVERYONES}: {why}"));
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
    /// changed something.
    ///
    /// # Errors
    ///
    /// When a file cannot be written: its choices stay as they were.
    pub(super) fn change(
        &self,
        whose: impl Fn(u32) -> bool,
        everyone: bool,
        change: impl Fn(&mut Choices) -> bool,
    ) -> Result<(), String> {
        if everyone {
            let mut choices = self.read_everyones()?;
            if change(&mut choices) {
                save_everyones(&choices)?;
            }
        }
        let mut people = locked(&self.people);
        for (uid, kept) in people.iter_mut().filter(|(uid, _)| whose(**uid)) {
            let mut choices = kept.clone();
            if change(&mut choices) {
                save(*uid, &choices)?;
                *kept = choices;
            }
        }
        Ok(())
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
        save(uid, &choices)?;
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
        save(uid, &Choices::default())
    }
}

/// Writes what the account `uid` chose, whole or not at all. A person who
/// chose nothing has no file.
fn save(uid: u32, choices: &Choices) -> Result<(), String> {
    save_at(&format!("{FOLDER}/{uid}"), choices, 0o600)
}

fn save_everyones(choices: &Choices) -> Result<(), String> {
    save_at(EVERYONES, choices, 0o644)
}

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

/// What the bundles that the account `uid` can run declare, or with none
/// those of everyone's alone, the first installed first.
fn bundles(shared: &Shared, uid: Option<u32>) -> Vec<Arc<Declared>> {
    let places = uid.map(Place::User).into_iter().chain([Place::Everyone]);
    let registry = shared.lock();
    let mut installed: Vec<(u64, Installed)> = Vec::new();
    for place in places {
        for i in registry.installed.iter().filter(|i| i.place == place) {
            // Their own of an ID before everyone's, as `run` chooses.
            if !installed.iter().any(|(_, own)| own.id == i.id)
                && registry.stopped(place, &i.id).is_none()
            {
                installed.push((registry.first_installed(i), i.clone()));
            }
        }
    }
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

/// `choose` and `unchoose`: has the app `launcher` open `kind` by itself, or
/// with none takes back what was chosen, for `asker` or for `everyone`.
///
/// Taking back needs no question: what opens the kind then is what would
/// have without the choice.
///
/// # Errors
///
/// What the person is told: the app does not open the kind, they said no, or
/// nobody can ask them.
pub(super) fn choose(
    shared: &Shared,
    stream: &UnixStream,
    asker: u32,
    (kind, launcher): (&str, Option<&str>),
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
        // The app that brought the kind may be gone.
        let (kind, words) = apps.named(kind).unwrap_or_else(|_| (kind.to_owned(), kind.to_owned()));
        let taken = |choices: &mut Choices| choices.take_back(&kind).is_some();
        shared.openers.change(|uid| !everyone && uid == asker, everyone, taken)?;
        audit!("nothing is chosen for {whom} to open {kind}");
        return Ok(format!("no app is chosen for {words}"));
    };
    let (kind, words, app) = apps.choice(kind, launcher)?;
    if !everyone && asker != 0 && !is_trusted(stream, asker) {
        let at = asked_at(stream, asker);
        yes(at.as_ref(), asker, &question(app, std::slice::from_ref(&words)))?;
    }
    let choose = |choices: &mut Choices| choices.choose(&kind, app, now());
    if everyone {
        let mut choices = shared.openers.read_everyones()?;
        choose(&mut choices)?;
        save_everyones(&choices)?;
    } else {
        shared.openers.change_mine(asker, choose)?;
    }
    audit!("{launcher} is chosen for {whom} to open {kind}");
    Ok(format!("{} opens {words}", app.name))
}

/// What the person is asked: whether `app` is to open what `words` say.
fn question(app: &App, words: &[String]) -> String {
    let name = sheet::shown(&app.name, NAME_SHOWN);
    let named = match app.launcher.split_once('/') {
        Some((id, _)) => format!("{name} ({id})"),
        None => name,
    };
    let shown: Vec<String> =
        words.iter().take(KINDS_SHOWN).map(|words| sheet::shown(words, NAME_SHOWN)).collect();
    let more = match words.len().saturating_sub(KINDS_SHOWN) {
        0 => String::new(),
        1 => " and 1 more kind".into(),
        more => format!(" and {more} more kinds"),
    };
    format!("Always open with {named}: {}{more}", shown.join(", "))
}

/// Asks `uid`, at `at`, the question `text`.
///
/// # Errors
///
/// When they did not say yes, or cannot be asked.
fn yes(at: Option<&(String, u64)>, uid: u32, text: &str) -> Result<(), String> {
    let elsewhere = "it is asked on a console or the secure screen, where no program can answer \
                     for you, and this was run from neither";
    let at = at.ok_or(elsewhere)?;
    let word = ask_person(at, &account(uid)?.name, Question::Opener, text)?;
    match Choice::from_word(&word) {
        Some(Choice::Always) => Ok(()),
        Some(_) => Err("not chosen: you said no".into()),
        None if word == CANCELLED => Err("not chosen: you closed the question".into()),
        None => Err(elsewhere.into()),
    }
}

/// What an app would open by itself, for the person to be asked about.
pub(super) struct Wish {
    uid: u32,
    id: String,
    /// The terminal and the login they are asked at.
    at: (String, u64),
    /// Each kind's name and words, and the app of the bundle's that opens it.
    kinds: Vec<(String, String, App)>,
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
    if wishes.is_empty() {
        return Ok(None);
    }
    let at = asked_of_process(process, uid)
        .ok_or_else(|| format!("{id} runs where nobody can be asked"))?;
    // Noted before the question, so that two runs of it do not ask twice.
    shared.openers.change_mine(uid, |choices| {
        if choices.has_asked(id, &run.key) {
            return Err(format!("{id} asked before: the person chooses it if they want it"));
        }
        choices.note_asked(id, run.key, now())
    })?;
    let kinds = wishes.into_iter().map(|(kind, words, app)| (kind, words, app.clone())).collect();
    Ok(Some(Wish { uid, id: id.clone(), at, kinds }))
}

impl Wish {
    /// Asks the person, waits for what they say, and keeps a yes. An app
    /// that was removed meanwhile has nothing: a choice counts for an app
    /// that is there.
    pub(super) fn ask(self, shared: &Shared) {
        let Wish { uid, id, at, kinds } = self;
        let Some((_, _, app)) = kinds.first() else { return };
        let words: Vec<String> = kinds.iter().map(|(_, words, _)| words.clone()).collect();
        let whom = super::whom(Place::User(uid));
        let kept = yes(Some(&at), uid, &question(app, &words)).and_then(|()| {
            shared.openers.change_mine(uid, |choices| {
                kinds.iter().try_for_each(|(kind, _, app)| choices.choose(kind, app, now()))
            })
        });
        match kept {
            Ok(()) => {
                audit!("{id} is chosen for {whom} to open {} kinds, as it asked", kinds.len());
            }
            Err(why) => audit!("{id} asked to open {} kinds for {whom}: {why}", kinds.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use sysapi::lineage::Process;

    use super::*;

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

    #[test]
    fn a_question_names_the_app_and_a_few_kinds() {
        let app = |launcher: &str, name: &str| {
            App::new((launcher.into(), name.into(), false), None, [], file_types::system())
        };
        let words = |n: usize| (1..=n).map(|n| format!("Kind {n}")).collect::<Vec<_>>();
        let notes = app("org.example.notes/main", "Notes\u{1b}");
        assert_eq!(
            question(&notes, &words(1)),
            "Always open with Notes  (org.example.notes): Kind 1"
        );
        assert_eq!(
            question(&notes, &words(4)),
            "Always open with Notes  (org.example.notes): Kind 1, Kind 2, Kind 3 and 1 more kind"
        );
        assert_eq!(
            question(&app("nano", "nano"), &words(9)),
            "Always open with nano: Kind 1, Kind 2, Kind 3 and 6 more kinds"
        );
    }
}
