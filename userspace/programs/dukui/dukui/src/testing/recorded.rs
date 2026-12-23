// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests saw of an app's chains, for the build of its bundle
//! (sections 9.1 and 43.2 of the design).
//!
//! Each kind of chain a test runs leaves a file in `commands/.tests`,
//! beside the app's commands folder: its commands, and what each one's own
//! work used. The build reads those files, and refuses a command that
//! leaves out of its `uses` what a test saw it use. A record names the
//! commands folder it was made with by its digest, so one that an earlier
//! state of the commands left says nothing of the commands as they are.
//!
//! A record is an aid of the build and no part of the test, so a folder
//! that cannot be written fails nothing. Tests run in several processes and
//! threads at once: a file is named by what it holds and appears whole.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::{fs, io};

use manifest::bundle::tested::{RECORD_FORMAT, RECORDS, feed_digest};
use serde::{Deserialize, Serialize};

use crate::chain::Chain;
use crate::folder::Environment;
use crate::stored::disk::digest;

/// The app's commands folder, beside its `Cargo.toml`.
const COMMANDS: &str = "commands";

/// One kind of chain: every chain that did the same leaves the same record.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
struct Record {
    format: u32,
    /// The digest of the commands folder the test ran with.
    folder: String,
    first: &'static str,
    /// The commands it ran in order from the first, each once, and then the
    /// stricter ones that a chain it set going apart reached, which a
    /// client's call is refused as if it had run them.
    ran: Vec<&'static str>,
    /// What the whole chain used.
    uses: Vec<&'static str>,
    /// The commands whose own work used something.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    own: Vec<Own>,
    /// The commands of `ran` for which `acts_on` named nothing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    bare: Vec<&'static str>,
}

/// What the own work of one command used, its tasks among it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
struct Own {
    command: &'static str,
    uses: Vec<&'static str>,
}

impl Record {
    /// The record of `chain`, for a folder not named yet; none when it ran
    /// no command.
    fn of(chain: &Chain) -> Option<Record> {
        let seen = chain.seen();
        let mut ran = Vec::new();
        for &command in &seen.commands {
            if !ran.contains(&command) {
                ran.push(command);
            }
        }
        if ran.is_empty() {
            return None;
        }
        for &command in &seen.apart {
            if !ran.contains(&command) {
                ran.push(command);
            }
        }
        let mut uses = seen.used.clone();
        uses.sort_unstable();
        let own = seen
            .own
            .iter()
            .map(|(&command, uses)| Own { command, uses: uses.iter().copied().collect() });
        let (folder, own) = (String::new(), own.collect());
        let bare = ran.iter().copied().filter(|command| seen.bare.contains(command)).collect();
        Some(Record { format: RECORD_FORMAT, folder, first: chain.first(), ran, uses, own, bare })
    }
}

/// Which commands folder a record found was made with.
#[derive(Deserialize)]
struct Found {
    folder: String,
}

/// The records one process leaves in one commands folder.
#[derive(Debug)]
struct Records {
    commands: PathBuf,
    left: Mutex<Left>,
}

#[derive(Debug, Default)]
struct Left {
    /// The records left so far, their folder not named.
    records: HashSet<Record>,
    /// The digest of the commands folder that every other record was last
    /// held to.
    swept: Option<String>,
}

impl Records {
    /// The records of an app whose `Cargo.toml` is in `manifest_dir`: none
    /// under `ci`, whose bundles come from a clean tree, unless `asked` for.
    fn of(manifest_dir: &Path, ci: bool, asked: bool) -> Option<Records> {
        let commands = manifest_dir.join(COMMANDS);
        (asked || !ci).then(|| Records { commands, left: Mutex::default() })
    }

    /// Leaves the record of `chain`, unless one the same is left.
    fn leave(&self, chain: &Chain) {
        let Some(record) = Record::of(chain) else { return };
        let mut left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        if left.records.insert(record.clone()) {
            // What cannot be written now is not tried again.
            let _ = self.write(record, &mut left.swept);
        }
    }

    fn write(&self, mut record: Record, swept: &mut Option<String>) -> io::Result<()> {
        let files = folder_files(&self.commands)?;
        // A chain of another crate's commands alone says nothing of these.
        let of_app = |id: &str| {
            files.iter().any(|(name, _)| {
                let group = name.strip_suffix(".toml").unwrap_or(name);
                id.strip_prefix(group).is_some_and(|rest| rest.starts_with('.'))
            })
        };
        if !record.ran.iter().any(|command| of_app(command)) {
            return Ok(());
        }
        record.folder = folder_digest(&files);
        let text = toml::to_string(&record).map_err(io::Error::other)?;
        let records = self.commands.join(RECORDS);
        fs::create_dir_all(&records)?;
        if swept.as_ref() != Some(&record.folder) {
            sweep(&records, &record.folder)?;
            *swept = Some(record.folder);
        }
        let name = &digest(text.as_bytes())[..16];
        let path = records.join(format!("{name}.toml"));
        if path.exists() {
            return Ok(());
        }
        let whole = records.join(format!(".{name}-{}", std::process::id()));
        fs::write(&whole, text)?;
        fs::rename(&whole, path).inspect_err(|_| {
            let _ = fs::remove_file(&whole);
        })
    }
}

/// The name and the bytes of each `*.toml` file in `folder`. A group's
/// file is named by its prefix, so a name that is no text is not one.
fn folder_files(folder: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut files = Vec::new();
    for path in toml_files(folder)? {
        if let Some(name) = path.file_name().and_then(OsStr::to_str) {
            files.push((name.to_owned(), fs::read(&path)?));
        }
    }
    Ok(files)
}

fn toml_files(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let paths = fs::read_dir(folder)?.map(|entry| entry.map(|entry| entry.path()));
    let mut paths = paths.collect::<io::Result<Vec<PathBuf>>>()?;
    paths.retain(|path| path.extension() == Some(OsStr::new("toml")) && path.is_file());
    Ok(paths)
}

/// The digest that names a commands folder of `files`.
fn folder_digest(files: &[(String, Vec<u8>)]) -> String {
    let files: Vec<_> =
        files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
    let mut whole = Vec::new();
    feed_digest(&files, |part| whole.extend_from_slice(part));
    digest(&whole)
}

/// Removes the records in `records` of any commands folder but `folder`.
fn sweep(records: &Path, folder: &str) -> io::Result<()> {
    for path in toml_files(records)? {
        let found = fs::read_to_string(&path).ok();
        let found = found.and_then(|text| toml::from_str::<Found>(&text).ok());
        if found.is_none_or(|found| found.folder != folder) {
            // Another process may have removed it first.
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

/// Leaves a record of each of `chains` for the build of the bundle of the
/// crate under test, whose folder Cargo names to the test it runs. It never
/// panics, for a test that is failing leaves its records too: what its
/// commands left undeclared is what the build is to refuse.
pub(super) fn leave_records<'a>(chains: impl IntoIterator<Item = &'a Arc<Chain>>) {
    static OF_PROCESS: LazyLock<Option<Records>> = LazyLock::new(|| {
        let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")?;
        let asked = std::env::var_os("DUKUI_RECORD").is_some_and(|value| value == "1");
        Records::of(Path::new(&manifest_dir), Environment::of_process().ci, asked)
    });
    for chain in chains {
        #[cfg(test)]
        if Record::of(chain).is_some() {
            ASKED.with_borrow_mut(|asked| asked.push(chain.first()));
        }
        if let Some(records) = &*OF_PROCESS {
            records.leave(chain);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The first command of each chain that this thread asked to leave a
    /// record and that ran something.
    static ASKED: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The chains recorded since the last call, by their first commands.
#[cfg(test)]
pub(super) fn take_asked() -> Vec<&'static str> {
    ASKED.with_borrow_mut(std::mem::take)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::path::Path;
    use std::rc::Rc;

    use super::{COMMANDS, RECORDS, Records, folder_digest, folder_files};
    use crate::chain::{Chain, Terms, WorkOf};
    use crate::command::uses;
    use crate::testing::TestFolder;
    use crate::{Attributes, Commands, DateTime, Origin};

    const SENDS: Attributes = Attributes::new().uses(&[uses::NETWORK_OUTBOUND]);

    /// A command of an ID and attributes.
    #[derive(Clone, Debug, PartialEq)]
    struct Do(&'static str, Attributes);

    impl Commands for Do {
        fn id(&self) -> &'static str {
            self.0
        }

        fn attributes(&self) -> Attributes {
            self.1
        }
    }

    /// A person's Send, whose mail the internal `draft.sent` sends.
    fn chain() -> Chain {
        let chain = Chain::new(Origin::Person, "mail.send", &SENDS);
        chain.note_command("mail.send");
        chain.note_command("draft.sent");
        chain.note_command("mail.send");
        chain.note_use(WorkOf::command("draft.sent", &SENDS), uses::NETWORK_OUTBOUND);
        chain
    }

    fn folder() -> TestFolder {
        TestFolder::new(Rc::new(Cell::new(DateTime::UNIX_EPOCH)))
    }

    /// An app with the commands folder both sides' tests hold the format
    /// to.
    fn app() -> TestFolder {
        let app = folder();
        let commands = app.path().join(COMMANDS);
        fs::create_dir(&commands).unwrap();
        fs::write(commands.join("mail.toml"), "format = 1\nprefix = \"mail\"\n").unwrap();
        fs::write(commands.join("draft.toml"), "format = 1\nprefix = \"draft\"\n").unwrap();
        fs::write(commands.join("notes.md"), "Not a command.").unwrap();
        app
    }

    /// The name and the text of each file in the records' folder.
    fn left(app: &Path) -> Vec<(String, String)> {
        let Ok(files) = fs::read_dir(app.join(COMMANDS).join(RECORDS)) else { return Vec::new() };
        let files = files.map(|file| file.unwrap());
        let mut left: Vec<_> = files
            .map(|file| {
                let name = file.file_name().into_string().unwrap();
                (name, fs::read_to_string(file.path()).unwrap())
            })
            .collect();
        left.sort();
        left
    }

    /// The digest of the folder [`app`] makes, which the bundle's build
    /// works out for the same files.
    const DIGEST: &str = "0a26068dbe10f9ac45155d9932752ea4849e62867d0ad59ef65b66cdb461ac52";

    #[test]
    fn a_folder_s_digest_is_that_of_its_commands() {
        let app = app();
        let folder = app.path().join(COMMANDS);
        assert_eq!(folder_digest(&folder_files(&folder).unwrap()), DIGEST);
        // A record beside them, and a file of another kind, change nothing.
        fs::create_dir(folder.join(RECORDS)).unwrap();
        fs::write(folder.join(RECORDS).join("0.toml"), "").unwrap();
        fs::write(folder.join("notes.md"), "Changed.").unwrap();
        assert_eq!(folder_digest(&folder_files(&folder).unwrap()), DIGEST);
        fs::write(folder.join("note.toml"), "").unwrap();
        assert_ne!(folder_digest(&folder_files(&folder).unwrap()), DIGEST);
    }

    #[test]
    fn a_chain_leaves_one_record_of_its_kind() {
        let app = app();
        let records = Records::of(app.path(), false, false).unwrap();
        records.leave(&chain());
        records.leave(&chain());
        // Another process's test of the same.
        Records::of(app.path(), false, false).unwrap().leave(&chain());
        let left = left(app.path());
        assert_eq!(left.len(), 1);
        let (name, text) = &left[0];
        let hash = name.strip_suffix(".toml").expect("a TOML file");
        assert_eq!(hash.len(), 16);
        assert!(hash.bytes().all(|digit| digit.is_ascii_hexdigit()), "{name}");
        assert_eq!(
            text,
            &format!(
                r#"format = 1
folder = "{DIGEST}"
first = "mail.send"
ran = ["mail.send", "draft.sent"]
uses = ["network.outbound"]

[[own]]
command = "draft.sent"
uses = ["network.outbound"]
"#
            )
        );
    }

    #[test]
    fn a_record_has_the_stricter_command_of_a_chain_set_going_apart() {
        let app = app();
        let records = Records::of(app.path(), false, false).unwrap();
        let asked = Chain::new(Origin::Person, "mail.send", &Attributes::new());
        asked.note_command("mail.send");
        for (id, attributes) in
            [("draft.sent", Attributes::new()), ("draft.clear", Attributes::new().destructive())]
        {
            let then = Do(id, attributes);
            let apart = asked.apart(&then, "mail.send", DateTime::UNIX_EPOCH);
            apart.note_reached(id, &Terms::of(&then));
        }
        records.leave(&asked);
        let left = left(app.path());
        assert_eq!(left.len(), 1);
        assert!(left[0].1.contains("ran = [\"mail.send\", \"draft.clear\"]"), "{}", left[0].1);
    }

    #[test]
    fn a_record_of_another_folder_goes_as_one_of_this_comes() {
        let app = app();
        let records = Records::of(app.path(), false, false).unwrap();
        records.leave(&chain());
        let old = left(app.path());
        let commands = app.path().join(COMMANDS);
        fs::write(commands.join("draft.toml"), "format = 1\nprefix = \"draft\"\n\n").unwrap();
        fs::write(commands.join(RECORDS).join("none.toml"), "no record").unwrap();
        let other = Chain::new(Origin::Person, "mail.open", &Attributes::new());
        other.note_command("mail.open");
        records.leave(&other);
        let left = left(app.path());
        assert_eq!(left.len(), 1);
        assert_ne!(left, old);
        assert!(left[0].1.contains("first = \"mail.open\""));
    }

    #[test]
    fn nothing_is_left_where_no_build_would_read_it() {
        let app = app();
        let leave = |records: Option<Records>, chain: &Chain| {
            records.expect("the test asks for records").leave(chain);
            left(app.path()).len()
        };
        // A chain that ran nothing, and one of another crate's commands.
        let records = || Records::of(app.path(), false, false);
        assert_eq!(leave(records(), &Chain::of_app("start")), 0);
        let other = Chain::new(Origin::Person, "mailbox.open", &Attributes::new());
        other.note_command("mailbox.open");
        assert_eq!(leave(records(), &other), 0);
        assert!(Records::of(app.path(), true, false).is_none(), "in CI");
        assert_eq!(leave(Records::of(app.path(), true, true), &chain()), 1, "asked for in CI");

        let bare = folder();
        Records::of(bare.path(), false, false).unwrap().leave(&chain());
        assert!(!bare.path().join(COMMANDS).exists(), "an app with no commands folder");
        // Nor does a folder that cannot be written fail the test.
        let app = self::app();
        fs::write(app.path().join(COMMANDS).join(RECORDS), "in the way").unwrap();
        Records::of(app.path(), false, false).unwrap().leave(&chain());
    }
}
