// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Grants (ADR 0224): what each person said about each app's permissions,
//! and what the runner gives a program from it.
//!
//! A permission given at install, or always, is given unless the person
//! took it away. One asked on first use, or with a warning, is given once
//! they allowed it: asked through the trusted prompt the first time the
//! app runs, or given ahead with `bundle grant`. A permission that takes
//! more, folders or apps, is said in words: `NAME=read` or
//! `NAME=read-write` for a folder, an ID for an app. A grant keeps the
//! words it gives and the words the app asked for when it was said, so a
//! later version that asks for more is asked again, and one that asks for
//! the same or less is not.
//!
//! One that is asked while the app runs, such as its screen (ADR 1270), is
//! kept here as the others are, and is nothing to the runner:
//! `bundled::at_use` holds the app to it.
//!
//! bundled(8) keeps the grants in [`FOLDER`], a file for each person by
//! user number, with the publisher's key of the app each was said of: a
//! bundle signed by another key gets none of them. Only bundled writes
//! them, and only after the prompt, so a program cannot give itself
//! anything by writing a file or running a command.

use std::collections::BTreeMap;

use manifest::bundle::permissions::{self, Permission, Takes, Tier};
pub use manifest::bundle::permissions::{YOUR_ACCESS, phrase, words};
use manifest::bundle::{Need, Request as Asked};

use super::minisign::PublicKey;
use super::registry::base_id;

/// Where bundled keeps the grants: a file for each person, named by their
/// user number.
pub const FOLDER: &str = "/system/state/grants";

/// Permissions manifest version 1 defines that this Dukovo cannot give
/// yet: debugging other programs waits for a debugger's capability.
pub const NOT_YET: &[&str] = &["processes.debug"];

/// The most grants bundled keeps for one person.
pub const GRANTS_MAX: usize = 4096;

/// What a person said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Allow it.
    Allow,
    /// Don't allow it, and don't ask again.
    Never,
}

impl Said {
    pub fn word(self) -> &'static str {
        match self {
            Said::Allow => "allow",
            Said::Never => "never",
        }
    }

    pub fn from_word(word: &str) -> Option<Said> {
        [Said::Allow, Said::Never].into_iter().find(|s| s.word() == word)
    }
}

/// What a person said about one permission of one app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    /// The permission, by its name in the list.
    pub permission: String,
    pub said: Said,
    /// When, in seconds since 1970.
    pub since: u64,
    /// What it gives, in words; none for a permission that takes nothing
    /// more, or for one not allowed.
    pub given: Vec<String>,
    /// What the app asked for when it was said, in words.
    pub asked: Vec<String>,
}

/// A grant as bundled keeps it: of which app, signed by which key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub key: PublicKey,
    pub grant: Grant,
}

/// Whether `have` covers each word of `want`: a folder to read and change
/// covers the same folder to read.
pub fn covers(have: &[String], want: &[String]) -> bool {
    want.iter().all(|w| {
        have.contains(w)
            || w.strip_suffix("=read")
                .is_some_and(|name| have.contains(&format!("{name}=read-write")))
    })
}

/// What of `asked` `given` gives: each word given, or a folder to read
/// where only reading it was given.
pub fn within(given: &[String], asked: &[String]) -> Vec<String> {
    asked
        .iter()
        .filter_map(|w| {
            if covers(given, std::slice::from_ref(w)) {
                return Some(w.clone());
            }
            let read = format!("{}=read", w.strip_suffix("=read-write")?);
            given.contains(&read).then_some(read)
        })
        .collect()
}

/// A folder's name as words take it: 1 to 64 letters, digits, `.`, `_`,
/// `+` and `-`, starting with a letter or a digit, as manifests do.
fn folder_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        && name.as_bytes()[0].is_ascii_alphanumeric()
}

/// Checks that `word` is one `permission` takes.
pub fn check_word(permission: &Permission, word: &str) -> Result<(), String> {
    let folder = |personal: bool| {
        let (name, access) = word.split_once('=').unwrap_or((word, ""));
        let named = if personal {
            permissions::PERSONAL_FOLDERS.contains(&name)
        } else {
            folder_name(name)
        };
        named && matches!(access, "read" | "read-write")
    };
    let fits = match permission.takes {
        Takes::PersonalFolders => folder(true),
        Takes::SharedFolders => folder(false),
        Takes::Apps => manifest::bundle::check_id(word).is_ok(),
        Takes::Nothing | Takes::Ports => false,
    };
    if fits {
        return Ok(());
    }
    Err(match permission.takes {
        Takes::PersonalFolders => format!(
            "{word:?} is not FOLDER=read or FOLDER=read-write, FOLDER one of {}",
            permissions::PERSONAL_FOLDERS.join(", ")
        ),
        Takes::SharedFolders => format!("{word:?} is not NAME=read or NAME=read-write"),
        Takes::Apps => format!("{word:?} is not an app's ID"),
        Takes::Nothing | Takes::Ports => format!("{} takes nothing more", permission.name),
    })
}

/// What the runner does about one permission its program keeps.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Gives it, with these words.
    Give(Vec<String>),
    /// Asks the person, through bundled and the trusted prompt.
    Ask,
    /// Runs without it, as it is optional.
    Without,
    /// Nothing as the program starts, whether it requires it or not: the
    /// person is asked while it runs, and what holds it to the answer is
    /// not its sandbox (ADR 1270).
    AtUse,
}

/// Why this Dukovo gives a permission to no app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    /// What would give it is not made yet.
    NotYet,
    /// It is an administrator's to give, for which there is no way yet.
    Administrators,
}

impl Fixed {
    /// Why, for the error of a program, which names the permission before it.
    fn after_the_name(self) -> &'static str {
        match self {
            Fixed::NotYet => "which this version of Dukovo cannot give yet",
            Fixed::Administrators => "which only an administrator gives, and not yet to apps",
        }
    }

    /// Why, as a sentence for the person. It stands under what the permission
    /// lets an app do, so it has no name of a permission.
    #[must_use]
    pub fn said(self) -> &'static str {
        match self {
            Fixed::NotYet => "This version of Dukovo cannot allow this yet.",
            Fixed::Administrators => {
                "Only an administrator can allow this, and there is no way to do it for an app yet."
            }
        }
    }
}

/// Why this Dukovo gives `permission` to no app, where that is so.
#[must_use]
pub fn fixed(permission: &Permission) -> Option<Fixed> {
    if permission.reserved_until.is_some() || NOT_YET.contains(&permission.name) {
        return Some(Fixed::NotYet);
    }
    (permission.tier == Tier::Admin).then_some(Fixed::Administrators)
}

/// Whether a permission can be given by this Dukovo at all, and why not.
pub fn givable(permission: &Permission) -> Result<(), String> {
    fixed(permission).map_or(Ok(()), |why| Err(why.after_the_name().into()))
}

/// How a person allows app `id`, shown as `app`, `permission` after it was
/// refused them. The web console asks only for what an app's first run
/// would, so for any other permission the command is the one way.
pub fn how_to_allow(app: &str, id: &str, permission: &str) -> String {
    let screen = format!("type this at the machine's own screen: bundle grant {id} {permission}");
    let asked = permissions::find(permission)
        .is_some_and(|p| matches!(p.tier, Tier::FirstUse | Tier::Warning));
    if !asked {
        return format!("To allow it, {screen}");
    }
    format!(
        "To allow it, open this machine's web console, then Apps, {app}, Allow. If the web \
         console is off, an administrator can turn it on. Or {screen}"
    )
}

/// What to do about the permission `name` that app `id` asks for with
/// `request`, from what the person said of it (`grant`); why the program
/// cannot run, for one it requires and does not get.
pub fn step(id: &str, name: &str, request: &Asked, grant: Option<&Grant>) -> Result<Step, String> {
    let required = request.need == Need::Required;
    let Some(permission) = permissions::find(name) else { return Ok(Step::Without) };
    let stop = |why: String| {
        if required {
            Err(format!("{id} needs \"{}\" ({name}), {why}", permission.lets))
        } else {
            Ok(Step::Without)
        }
    };
    if let Err(why) = givable(permission) {
        return stop(why);
    }
    if permission.tier == Tier::AtUse {
        return Ok(Step::AtUse);
    }
    let asked = words(request);
    let said = grant.filter(|g| covers(&g.asked, &asked));
    match said {
        Some(g) if g.said == Said::Never => {
            stop(format!("which you did not allow. {}", how_to_allow(id, id, name)))
        }
        _ if matches!(permission.tier, Tier::AtInstall | Tier::Always) => Ok(Step::Give(asked)),
        Some(g) => Ok(Step::Give(within(&g.given, &asked))),
        None => Ok(Step::Ask),
    }
}

/// What the person's answer at the prompt, `word`, makes of the
/// permission `name` that app `id` asks for with `request`: once and
/// always give it as asked; don't allow, closing the question, or no
/// console to ask on leave it out, or stop a program that requires it.
pub fn answered(id: &str, name: &str, request: &Asked, word: &str) -> Result<Step, String> {
    let why = match word {
        "once" | "always" => return Ok(Step::Give(words(request))),
        "never" | "cancelled" => "which you did not allow".to_string(),
        "elsewhere" => {
            format!("and it cannot ask you here. {}", how_to_allow(id, id, name))
        }
        _ => return Err(format!("bundled answered {word:?}")),
    };
    if request.need == Need::Required {
        let lets = permissions::find(name).map_or(name, |p| p.lets);
        Err(format!("{id} needs \"{lets}\" ({name}), {why}"))
    } else {
        Ok(Step::Without)
    }
}

/// Every person's grants, as bundled keeps them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants(pub BTreeMap<u32, Vec<Record>>);

fn word_list(words: &[String]) -> String {
    if words.is_empty() { "-".into() } else { words.join(",") }
}

fn read_words(field: &str) -> Vec<String> {
    if field == "-" { Vec::new() } else { field.split(',').map(String::from).collect() }
}

impl Grants {
    /// One person's records from the text of their file: a line for each,
    /// `ID KEY PERMISSION SAID SINCE GIVEN ASKED`, tab-separated, the
    /// words separated by commas, `-` for none.
    pub fn read(text: &str) -> Result<Vec<Record>, String> {
        let mut records: Vec<Record> = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let bad = |why: &str| format!("line {}: {why}", n + 1);
            let fields: Vec<&str> = line.split('\t').collect();
            let [id, key, permission, said, since, given, asked] = fields.as_slice() else {
                return Err(bad("not seven fields"));
            };
            manifest::bundle::check_full_id(id).map_err(|why| bad(&why))?;
            let key = PublicKey::decode(key).map_err(|why| bad(&why))?;
            let found = permissions::find(permission).ok_or_else(|| bad("no such permission"))?;
            let said = Said::from_word(said).ok_or_else(|| bad("neither allow nor never"))?;
            let since = since.parse().map_err(|_| bad("not a time"))?;
            let (given, asked) = (read_words(given), read_words(asked));
            for word in given.iter().chain(&asked) {
                check_word(found, word).map_err(|why| bad(&why))?;
            }
            let grant = Grant { permission: found.name.into(), said, since, given, asked };
            if records.iter().any(|r| r.id == *id && r.grant.permission == grant.permission) {
                return Err(bad("a permission said twice"));
            }
            records.push(Record { id: (*id).into(), key, grant });
        }
        Ok(records)
    }

    /// The text of a person's file.
    pub fn text(records: &[Record]) -> String {
        let mut lines: Vec<String> = records
            .iter()
            .map(|r| {
                let g = &r.grant;
                format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    r.id,
                    r.key.encoded(),
                    g.permission,
                    g.said.word(),
                    g.since,
                    word_list(&g.given),
                    word_list(&g.asked)
                )
            })
            .collect();
        lines.sort();
        lines.concat()
    }

    /// What `uid` said of app `id` signed by `key`.
    pub fn of(&self, uid: u32, id: &str, key: &PublicKey) -> Vec<Grant> {
        self.0
            .get(&uid)
            .into_iter()
            .flatten()
            .filter(|r| r.id == id && r.key == *key)
            .map(|r| r.grant.clone())
            .collect()
    }

    /// Keeps what `uid` said of app `id`, in place of what they said of
    /// the same permission before.
    pub fn set(&mut self, uid: u32, id: &str, key: PublicKey, grant: Grant) -> Result<(), String> {
        let records = self.0.entry(uid).or_default();
        records.retain(|r| !(r.id == id && r.grant.permission == grant.permission));
        if records.len() >= GRANTS_MAX {
            return Err(format!("you have {GRANTS_MAX} grants already"));
        }
        records.push(Record { id: id.into(), key, grant });
        Ok(())
    }

    /// Moves what was said of app `id`, any line of it, signed by `from`,
    /// to `to`, the key its publisher moved it to (ADR 0592): by `uid`, or
    /// by everyone if `None`. A person has one record of a permission of
    /// an app, whatever its key, so no two come of it. The people whose
    /// grants changed.
    pub fn move_key(
        &mut self,
        uid: Option<u32>,
        id: &str,
        from: &PublicKey,
        to: &PublicKey,
    ) -> Vec<u32> {
        let mut changed = Vec::new();
        for (who, records) in &mut self.0 {
            if uid.is_some_and(|uid| uid != *who) {
                continue;
            }
            let mut moved = false;
            for r in records.iter_mut() {
                if base_id(&r.id) == base_id(id) && r.key == *from {
                    r.key = *to;
                    moved = true;
                }
            }
            if moved {
                changed.push(*who);
            }
        }
        changed
    }

    /// Forgets what was said of app `id`, any line of it, signed by `key`,
    /// an ID a catalog took from that key (ADR 0592): by `uid`, or by
    /// everyone if `None`. The people whose grants changed.
    pub fn forget_key(&mut self, uid: Option<u32>, id: &str, key: &PublicKey) -> Vec<u32> {
        let mut changed = Vec::new();
        for (who, records) in &mut self.0 {
            let before = records.len();
            if uid.is_none_or(|uid| uid == *who) {
                records.retain(|r| !(base_id(&r.id) == base_id(id) && r.key == *key));
            }
            if records.len() != before {
                changed.push(*who);
            }
        }
        changed
    }

    /// Gives what `uid` said of app `from` to app `to`, the line that takes
    /// its place (ADR 0917), with the key and the words each was said with.
    /// A person has one record of a permission of an app, so what they said
    /// of `to` already stays, and what they said of the same permission of
    /// `from` goes. Whether they had said anything of `from`.
    pub fn move_app(&mut self, uid: u32, from: &str, to: &str) -> bool {
        let Some(records) = self.0.get_mut(&uid) else { return false };
        let said: Vec<String> =
            records.iter().filter(|r| r.id == to).map(|r| r.grant.permission.clone()).collect();
        let had = records.iter().any(|r| r.id == from);
        records.retain(|r| r.id != from || !said.contains(&r.grant.permission));
        for record in records.iter_mut().filter(|r| r.id == from) {
            record.id = to.into();
        }
        had
    }

    /// Forgets what `uid` said of app `id`; whether there was anything.
    pub fn forget(&mut self, uid: u32, id: &str) -> bool {
        let Some(records) = self.0.get_mut(&uid) else { return false };
        let before = records.len();
        records.retain(|r| r.id != id);
        before != records.len()
    }
}

#[cfg(test)]
mod tests {
    use manifest::bundle::Access;

    use super::*;

    fn asked(need: Need, folders: &[(&str, Access)]) -> Asked {
        Asked {
            need,
            why: None,
            folders: folders.iter().map(|(n, a)| ((*n).into(), *a)).collect(),
            ports: Vec::new(),
            apps: Vec::new(),
        }
    }

    fn grant(permission: &str, said: Said, given: &[&str], asked: &[&str]) -> Grant {
        let words = |w: &[&str]| w.iter().map(|w| (*w).to_string()).collect();
        Grant {
            permission: permission.into(),
            said,
            since: 1,
            given: words(given),
            asked: words(asked),
        }
    }

    #[test]
    fn grants_move_with_their_app_to_a_new_key_or_are_forgotten() {
        let key = |n: u8| crate::bundles::minisign::SecretKey::generate(&[n; 40]).unwrap().public();
        let allow = |permission: &str| Grant {
            permission: permission.into(),
            said: Said::Allow,
            since: 1,
            given: Vec::new(),
            asked: Vec::new(),
        };
        let mut grants = Grants::default();
        grants.set(1000, "org.example.notes", key(1), allow("network.outbound")).unwrap();
        grants.set(1000, "org.example.notes@2", key(1), allow("network.outbound")).unwrap();
        grants.set(1001, "org.example.notes", key(1), allow("network.outbound")).unwrap();
        grants.set(1001, "org.example.tea", key(1), allow("network.outbound")).unwrap();
        // One person's, every line of the app, and nothing else.
        assert_eq!(grants.move_key(Some(1000), "org.example.notes", &key(1), &key(2)), [1000]);
        assert_eq!(grants.of(1000, "org.example.notes", &key(2)).len(), 1);
        assert_eq!(grants.of(1000, "org.example.notes@2", &key(2)).len(), 1);
        assert_eq!(grants.of(1001, "org.example.notes", &key(1)).len(), 1);
        // Everyone's; then forgotten, the other app's kept.
        assert_eq!(grants.move_key(None, "org.example.notes", &key(1), &key(2)), [1001]);
        assert!(grants.move_key(None, "org.example.notes", &key(1), &key(2)).is_empty());
        assert_eq!(grants.forget_key(None, "org.example.notes", &key(2)), [1000, 1001]);
        assert!(grants.of(1000, "org.example.notes", &key(2)).is_empty());
        assert_eq!(grants.of(1001, "org.example.tea", &key(1)).len(), 1);
        // And they read back.
        let text = Grants::text(&grants.0[&1001]);
        assert_eq!(Grants::read(&text).unwrap().len(), 1);
    }

    #[test]
    fn what_was_said_of_an_app_goes_with_it_to_its_line() {
        let key = |n: u8| crate::bundles::minisign::SecretKey::generate(&[n; 40]).unwrap().public();
        let (old, new) = ("org.python.python", "org.python.python@3.15");
        let mut grants = Grants::default();
        let files =
            grant("files.folder", Said::Allow, &["documents=read"], &["documents=read-write"]);
        let never = grant("network.outbound", Said::Never, &[], &[]);
        grants.set(1000, old, key(1), files.clone()).unwrap();
        grants.set(1000, old, key(1), never.clone()).unwrap();
        grants.set(1000, "org.example.tea", key(1), files.clone()).unwrap();
        grants.set(1001, old, key(1), files.clone()).unwrap();
        // Each permission, with the words and the key it was said with, is
        // theirs for the line, and nothing of the old ID is left.
        assert!(grants.move_app(1000, old, new));
        assert_eq!(grants.of(1000, new, &key(1)), [files.clone(), never]);
        assert!(grants.of(1000, old, &key(1)).is_empty());
        // Another app of theirs, and another person's, are as they were.
        assert_eq!(grants.of(1000, "org.example.tea", &key(1)), std::slice::from_ref(&files));
        assert_eq!(grants.of(1001, old, &key(1)), std::slice::from_ref(&files));
        // Nothing said, nothing moved; and a person with no file.
        assert!(!grants.move_app(1000, old, new));
        assert!(!grants.move_app(1002, old, new));
        // What was said of the line already stays, and what was said of
        // the same permission of the old ID goes, so that a permission is
        // said once.
        let later = grant("files.folder", Said::Never, &[], &["documents=read-write"]);
        grants.set(1001, new, key(1), later.clone()).unwrap();
        assert!(grants.move_app(1001, old, new));
        assert_eq!(grants.of(1001, new, &key(1)), [later]);
        assert!(grants.of(1001, old, &key(1)).is_empty());
        assert!(Grants::read(&Grants::text(&grants.0[&1001])).is_ok());
    }

    #[test]
    fn words_say_the_folders_and_cover_less() {
        let a = asked(Need::Required, &[("music", Access::Read), ("documents", Access::ReadWrite)]);
        assert_eq!(words(&a), ["documents=read-write", "music=read"]);
        let have = words(&a);
        assert!(covers(&have, &["documents=read".into()]));
        assert!(covers(&have, &["music=read".into()]));
        assert!(!covers(&have, &["music=read-write".into()]));
        assert!(!covers(&have, &["videos=read".into()]));
        assert_eq!(
            within(&["documents=read".into()], &have),
            ["documents=read"],
            "a folder given to read is read, whatever was asked"
        );
    }

    #[test]
    fn why_nobody_can_give_a_permission_is_a_sentence_without_its_name() {
        let kept: Vec<_> =
            permissions::LIST.iter().filter_map(|its| Some((its, fixed(its)?))).collect();
        assert!(kept.iter().any(|(_, why)| *why == Fixed::NotYet));
        assert!(kept.iter().any(|(_, why)| *why == Fixed::Administrators));
        for (permission, why) in kept {
            let said = why.said();
            assert!(!said.contains(permission.name) && said.ends_with('.'), "{said}");
            assert!(givable(permission).is_err(), "{}", permission.name);
        }
    }

    #[test]
    fn the_steps_follow_what_was_said() {
        let docs = asked(Need::Required, &[("documents", Access::ReadWrite)]);
        let id = "org.example.notes";
        assert_eq!(step(id, "files.folder", &docs, None).unwrap(), Step::Ask);
        let always = grant(
            "files.folder",
            Said::Allow,
            &["documents=read-write"],
            &["documents=read-write"],
        );
        assert_eq!(
            step(id, "files.folder", &docs, Some(&always)).unwrap(),
            Step::Give(vec!["documents=read-write".into()])
        );
        // Given to read only: it reads, and is not asked again.
        let read =
            grant("files.folder", Said::Allow, &["documents=read"], &["documents=read-write"]);
        assert_eq!(
            step(id, "files.folder", &docs, Some(&read)).unwrap(),
            Step::Give(vec!["documents=read".into()])
        );
        // A version that asks for more is asked again.
        let more =
            asked(Need::Required, &[("documents", Access::ReadWrite), ("music", Access::Read)]);
        assert_eq!(step(id, "files.folder", &more, Some(&always)).unwrap(), Step::Ask);
        // Not allowed: required, it stops; optional, it runs without.
        let never = grant("files.folder", Said::Never, &[], &["documents=read-write"]);
        let why = step(id, "files.folder", &docs, Some(&never)).unwrap_err();
        assert!(why.ends_with(": bundle grant org.example.notes files.folder"), "{why}");
        let optional = asked(Need::Optional, &[("documents", Access::ReadWrite)]);
        assert_eq!(step(id, "files.folder", &optional, Some(&never)).unwrap(), Step::Without);
        // Given at install unless taken away.
        let net = asked(Need::Required, &[]);
        assert_eq!(step(id, "network.outbound", &net, None).unwrap(), Step::Give(vec![]));
        let off = grant("network.outbound", Said::Never, &[], &[]);
        assert!(step(id, "network.outbound", &net, Some(&off)).is_err());
        // Not yet, or an administrator's.
        assert!(step(id, "processes.debug", &net, None).unwrap_err().contains("cannot give yet"));
        assert!(step(id, "admin.logs", &net, None).unwrap_err().contains("administrator"));
        let optional = asked(Need::Optional, &[]);
        assert_eq!(step(id, "admin.logs", &optional, None).unwrap(), Step::Without);
    }

    #[test]
    fn what_is_asked_at_use_neither_asks_nor_stops_a_program_as_it_starts() {
        let never = grant("screen.capture", Said::Never, &[], &[]);
        for need in [Need::Required, Need::Optional] {
            for said in [None, Some(&never)] {
                let step = step("org.lantern.meeting", "screen.capture", &asked(need, &[]), said);
                assert_eq!(step, Ok(Step::AtUse), "{need:?} {said:?}");
            }
        }
    }

    #[test]
    fn answers_give_or_stop() {
        let docs = asked(Need::Required, &[("documents", Access::ReadWrite)]);
        let id = "org.example.notes";
        for word in ["once", "always"] {
            assert_eq!(
                answered(id, "files.folder", &docs, word).unwrap(),
                Step::Give(vec!["documents=read-write".into()])
            );
        }
        for word in ["never", "cancelled"] {
            let why = answered(id, "files.folder", &docs, word).unwrap_err();
            assert!(why.contains("you did not allow"), "{why}");
        }
        let why = answered(id, "files.folder", &docs, "elsewhere").unwrap_err();
        assert!(why.contains("web console, then Apps, org.example.notes, Allow."), "{why}");
        assert!(why.ends_with(": bundle grant org.example.notes files.folder"), "{why}");
        let optional = asked(Need::Optional, &[("documents", Access::Read)]);
        assert_eq!(answered(id, "files.folder", &optional, "never").unwrap(), Step::Without);
        assert!(answered(id, "files.folder", &optional, "maybe").is_err());
    }

    #[test]
    fn the_web_console_is_named_only_for_what_it_asks() {
        let asked = how_to_allow("Podman", "io.podman.podman", YOUR_ACCESS);
        assert_eq!(
            asked,
            "To allow it, open this machine's web console, then Apps, Podman, Allow. If the web \
             console is off, an administrator can turn it on. Or type this at the machine's own \
             screen: bundle grant io.podman.podman runs-with-your-access"
        );
        let given_at_install = how_to_allow("Notes", "org.example.notes", "network.outbound");
        assert_eq!(
            given_at_install,
            "To allow it, type this at the machine's own screen: bundle grant org.example.notes \
             network.outbound"
        );
    }

    #[test]
    fn grants_read_what_they_write() {
        let key =
            PublicKey::decode("RWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaE").unwrap();
        let mut grants = Grants::default();
        let g = grant("files.folder", Said::Allow, &["documents=read"], &["documents=read-write"]);
        grants.set(1000, "org.example.notes", key, g.clone()).unwrap();
        let off = grant("network.outbound", Said::Never, &[], &[]);
        grants.set(1000, "org.example.notes", key, off.clone()).unwrap();
        let text = Grants::text(&grants.0[&1000]);
        let again = Grants::read(&text).unwrap();
        assert_eq!(Grants::text(&again), text);
        assert_eq!(grants.of(1000, "org.example.notes", &key), [g.clone(), off]);
        assert!(grants.of(1001, "org.example.notes", &key).is_empty());
        // Said again, it replaces what was said.
        let never = grant("files.folder", Said::Never, &[], &["documents=read-write"]);
        grants.set(1000, "org.example.notes", key, never).unwrap();
        assert_eq!(grants.0[&1000].len(), 2);
        assert!(grants.forget(1000, "org.example.notes"));
        assert!(grants.of(1000, "org.example.notes", &key).is_empty());
        for bad in [
            "org.example.notes\tnokey\tfiles.folder\tallow\t1\t-\t-",
            &text.replace("allow", "maybe"),
            &text.replace("documents=read\t", "secrets=read\t"),
            &format!("{text}{text}"),
        ] {
            assert!(Grants::read(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_prompts_say_it_in_the_systems_words() {
        let folder = permissions::find("files.folder").unwrap();
        assert_eq!(
            phrase(folder, None, &["documents=read-write".into()]),
            "use your documents folder, to read and change it"
        );
        assert_eq!(
            phrase(folder, None, &["documents=read-write".into(), "music=read".into()]),
            "use your documents folder, to read and change it, and your music folder, to read it"
        );
        let home = permissions::find("files.home").unwrap();
        assert_eq!(
            phrase(home, None, &[]),
            "use all of your files, and can change what starts with your terminal"
        );
        let serial = permissions::find("devices.serial").unwrap();
        assert_eq!(phrase(serial, None, &[]), "use a serial port or USB serial device");
        assert!(check_word(folder, "documents=read").is_ok());
        assert!(check_word(folder, "secrets=read").is_err());
        assert!(check_word(folder, "documents=write").is_err());
        assert!(check_word(serial, "x").is_err());
        let shared = permissions::find("files.shared").unwrap();
        assert!(check_word(shared, "team=read-write").is_ok());
        assert!(check_word(shared, "../etc=read").is_err());
    }
}
