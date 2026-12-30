// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dukovo's own settings files (design section 8): the sealed table
//! `/system/resources/text/known.toml`, one entry for a file or a pattern,
//! says for each which schema holds it, which manual page explains it and
//! which sentence follows a save.
//!
//! The table is `userspace/text/known.toml` in the source, the schemas are
//! `userspace/schemas`, and each schema is held to the program that reads
//! its file by a test in that program's crate (`testing`). When a
//! file is not found in the table, start with its `path` there.

use std::fmt;

use crate::Kind;
use crate::lines::Lines;
use crate::stop::Stop;
use crate::tree::{NodeId, Tree, Value};

/// Where the table is on the computer.
pub const KNOWN_PATH: &str = "/system/resources/text/known.toml";

/// Where the schemas the table names are on the computer.
pub const SCHEMAS_DIR: &str = "/system/resources/schemas";

/// The most bytes of the table. It has a few dozen entries of some lines.
const TABLE_BYTES_MAX: usize = 64 * 1024;

/// The keys an entry may have.
const ENTRY_KEYS: [&str; 6] = ["path", "kind", "schema", "check", "manual", "after"];

/// The table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    files: Vec<KnownFile>,
}

/// What the table says of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownFile {
    /// The file: a whole path, a path in the person's home that starts
    /// with `~/`, or a name alone for a file of that name in any folder.
    /// A `*` stands for any characters of one name.
    pub path: String,
    /// What the file is, whatever its name says.
    pub kind: Kind,
    /// The name of its schema in [`SCHEMAS_DIR`], without `.json`.
    pub schema: Option<String>,
    /// The program that says what is wrong in it.
    pub check: Option<ProgramCheck>,
    /// Its manual page, as `service.toml(5)`.
    pub manual: String,
    /// What is said once it is saved.
    pub after: After,
}

/// A check by the program that reads the file, built into the editor: the
/// table names one, never a command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramCheck {
    /// `service check`.
    Service,
    /// `sshd -t`.
    Sshd,
}

/// Declares [`After`]: each variant with the word the table has for it, the
/// message that says what follows a save and the command to copy, in which
/// `{}` stands for the file's name without its ending.
macro_rules! after {
    ($($(#[$doc:meta])* $variant:ident = $word:literal, $message:literal, $command:expr;)+) => {
        /// What follows a save, as the program takes in its settings.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum After {
            $($(#[$doc])* $variant,)+
        }

        impl After {
            /// Every one there is.
            pub const ALL: &'static [After] = &[$(After::$variant,)+];

            /// Every message a save is followed by.
            pub const IDS: &'static [&'static str] = &[$($message,)+];

            fn word(self) -> &'static str {
                match self {
                    $(After::$variant => $word,)+
                }
            }

            /// The Fluent message of `text-checks.ftl` that says it.
            #[must_use]
            pub fn id(self) -> &'static str {
                match self {
                    $(After::$variant => $message,)+
                }
            }

            fn command_form(self) -> Option<&'static str> {
                match self {
                    $(After::$variant => $command,)+
                }
            }
        }
    };
}

after! {
    /// Spark reads a service's file when it starts the service.
    Service = "service", "after-service", Some("elevate service {} restart");
    /// updated(8) reads updates.toml before each round of checks.
    Updates = "updates", "after-updates", None;
    /// smbd(8) and nfsd(8) read shares.toml again when it changes.
    Shares = "shares", "after-shares", None;
    /// sessiond(8) reads session.toml when it starts, and starting it
    /// again locks every session.
    Session = "session", "after-session", Some("elevate service sessiond restart");
    /// The desktop watches both files named windowd.json.
    Windowd = "windowd", "after-windowd", None;
    /// backup(8) reads each destination at every hourly round.
    Backup = "backup", "after-backup", None;
    /// authd(8) reads jobs.toml for each job.
    Jobs = "jobs", "after-jobs", None;
    /// admind(8) reads admin.toml every 30 seconds, but its port and certificate at its start.
    Admin = "admin", "after-admin", Some("elevate service admind restart");
    /// alertd(8) reads alerts.toml at its start and when it is reloaded.
    Alerts = "alerts", "after-alerts", Some("elevate service alertd reload");
    /// authd(8) reads blocking.toml again when it changes.
    Blocking = "blocking", "after-blocking", None;
    /// logforward(8) reads logforward.toml at its start and when it is reloaded.
    Logforward = "logforward", "after-logforward", Some("elevate service logforward reload");
    /// metricsd(8) reads metrics.toml at its start and when it is reloaded.
    Metrics = "metrics", "after-metrics", Some("elevate service metricsd reload");
    /// reportd(8) reads report.toml when it starts.
    Report = "report", "after-report", Some("elevate service reportd restart");
    /// The snap service reads snap.toml at each hourly round.
    Snap = "snap", "after-snap", None;
    /// tune(8) applies tune.toml when its service starts.
    Tune = "tune", "after-tune", Some("elevate service tune restart");
    /// nukesh(1) reads settings.toml when it starts as an interactive shell.
    Shell = "shell", "after-shell", None;
    /// Each program that goes by desktop.json follows it while it runs.
    Desktop = "desktop", "after-desktop", None;
    /// Each program that goes by files.json follows it while it runs.
    Files = "files", "after-files", None;
    /// dukovo pack reads bundle.toml each time it builds the app.
    Bundle = "bundle", "after-bundle", None;
    /// sshd(8) reads sshd_config when it starts and when it is reloaded.
    Sshd = "sshd", "after-sshd", Some("elevate service sshd reload");
}

/// Why the table cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownError {
    /// The line of the table, from 1.
    pub line: usize,
    /// What is wrong there.
    pub why: String,
}

impl fmt::Display for KnownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{KNOWN_PATH}:{}: {}", self.line, self.why)
    }
}

impl std::error::Error for KnownError {}

impl Known {
    /// Reads the table's text.
    ///
    /// # Errors
    ///
    /// [`KnownError`] says what is wrong and where.
    pub fn from_toml(text: &str) -> Result<Known, KnownError> {
        let lines = Lines::new(text);
        let refused = |at: usize, why: String| KnownError { line: lines.of(at), why };
        if text.len() > TABLE_BYTES_MAX {
            return Err(refused(0, format!("it is over {TABLE_BYTES_MAX} bytes")));
        }
        let stop = Stop::new(&|| false);
        let mut report = crate::finding::Report::default();
        let read = crate::toml::check(text, &lines, &stop, &mut report);
        if let Some(wrong) = report.found().first() {
            return Err(refused(wrong.range.start, format!("not TOML: {}", wrong.what.id())));
        }
        let tree = read.tree;
        let root = tree.root.map_or_else(Default::default, |root| tree.members(root));
        let mut files: Vec<KnownFile> = Vec::new();
        for member in root {
            let entries = match &tree.nodes[member.value].value {
                Value::Array(entries) if member.key == "file" => entries,
                _ => {
                    let why = format!("`{}` is not `[[file]]`", member.key);
                    return Err(refused(member.key_range.start, why));
                }
            };
            for &entry in entries {
                let at = tree.nodes[entry].range.start;
                let file = entry_of(&tree, entry).map_err(|why| refused(at, why))?;
                if files.iter().any(|known| known.path == file.path) {
                    return Err(refused(at, format!("{} has two entries", file.path)));
                }
                files.push(file);
            }
        }
        Ok(Known { files })
    }

    /// Every entry, in the table's order.
    #[must_use]
    pub fn files(&self) -> &[KnownFile] {
        &self.files
    }

    /// The entry of the file at `path`, a whole path, for a person whose
    /// home is `home`. An entry of a whole path counts before one of a name
    /// alone.
    #[must_use]
    pub fn find(&self, path: &str, home: Option<&str>) -> Option<&KnownFile> {
        let name = path.rsplit('/').next()?;
        let whole = self.files.iter().find(|file| match file.path.strip_prefix("~/") {
            Some(within) => home
                .and_then(|home| path.strip_prefix(home.trim_end_matches('/')))
                .and_then(|path| path.strip_prefix('/'))
                .is_some_and(|path| path_matches(within, path)),
            None => file.path.starts_with('/') && path_matches(&file.path, path),
        });
        whole.or_else(|| {
            let mut alone = self.files.iter().filter(|file| !file.path.contains('/'));
            alone.find(|file| name_matches(&file.path, name))
        })
    }
}

impl KnownFile {
    /// Where its schema is on the computer.
    #[must_use]
    pub fn schema_path(&self) -> Option<String> {
        self.schema.as_ref().map(|name| format!("{SCHEMAS_DIR}/{name}.json"))
    }

    /// The command to copy once the file at `path` is saved, if one is
    /// needed for the save to count. None too where the file's name would
    /// not stand in a command as it is.
    #[must_use]
    pub fn command(&self, path: &str) -> Option<String> {
        let form = self.after.command_form()?;
        if !form.contains("{}") {
            return Some(form.to_string());
        }
        let name = path.rsplit('/').next()?;
        let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        // The person pastes it into a shell, and the name is the file's.
        let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        (plain && !name.is_empty() && !name.starts_with('-')).then(|| form.replace("{}", name))
    }
}

/// Whether `path` is one that `pattern` names, name by name.
fn path_matches(pattern: &str, path: &str) -> bool {
    let mut names = path.split('/');
    pattern.split('/').all(|one| names.next().is_some_and(|name| name_matches(one, name)))
        && names.next().is_none()
}

/// Whether `name` is one that `pattern` names: `*` stands for any
/// characters, but not for the dot that starts a hidden name.
fn name_matches(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((start, end)) => {
            (!start.is_empty() || !name.starts_with('.'))
                && name.len() >= start.len() + end.len()
                && name.starts_with(start)
                && name.ends_with(end)
        }
    }
}

fn entry_of(tree: &Tree, entry: NodeId) -> Result<KnownFile, String> {
    let members = tree.members(entry);
    if let Some(odd) = members.iter().find(|member| !ENTRY_KEYS.contains(&member.key.as_str())) {
        return Err(format!("an entry has no key `{}`", odd.key));
    }
    let text = |key: &str| {
        let Some(member) = members.iter().find(|member| member.key == key) else {
            return Ok(None);
        };
        match &tree.nodes[member.value].value {
            Value::String(text) => Ok(Some(text.as_str())),
            _ => Err(format!("`{key}` is not text")),
        }
    };
    let needed = |key: &str| text(key)?.ok_or_else(|| format!("an entry lacks `{key}`"));
    let path = needed("path")?;
    check_path(path)?;
    let kind = match needed("kind")? {
        "toml" => Kind::Toml,
        "json" => Kind::Json,
        "text" => Kind::Text,
        other => return Err(format!("`{other}` is no kind of a settings file")),
    };
    let schema = text("schema")?;
    let named = |name: &str| {
        !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_lowercase() || b"0123456789-".contains(&b))
    };
    if let Some(schema) = schema
        && !named(schema)
    {
        return Err(format!("`{schema}` is not a schema's name"));
    }
    let check = match text("check")? {
        None => None,
        Some("service") => Some(ProgramCheck::Service),
        Some("sshd") => Some(ProgramCheck::Sshd),
        Some(other) => return Err(format!("there is no check `{other}` built in")),
    };
    let manual = needed("manual")?;
    let section = manual.strip_suffix(')').and_then(|manual| manual.split_once('('));
    if !section.is_some_and(|(page, number)| !page.is_empty() && number.parse::<u8>().is_ok()) {
        return Err(format!("`{manual}` is not a manual page, as name(5)"));
    }
    let after = needed("after")?;
    let after = After::ALL
        .iter()
        .find(|known| known.word() == after)
        .copied()
        .ok_or_else(|| format!("`{after}` is nothing that follows a save"))?;
    Ok(KnownFile {
        path: path.to_string(),
        kind,
        schema: schema.map(str::to_string),
        check,
        manual: manual.to_string(),
        after,
    })
}

fn check_path(path: &str) -> Result<(), String> {
    let within = path.strip_prefix("~/").or_else(|| path.strip_prefix('/'));
    let names = within.unwrap_or(path);
    let plain = !names.is_empty()
        && names.split('/').all(|name| {
            !name.is_empty() && name != "." && name != ".." && name.matches('*').count() <= 1
        })
        && (within.is_some() || !path.contains('/'));
    if plain && path != "*" {
        Ok(())
    } else {
        Err(format!("`{path}` is not a whole path, a path from ~/ or a name"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = r#"
[[file]]
path = "/system/settings/spark/services/*.toml"
kind = "toml"
schema = "service"
check = "service"
manual = "service.toml(5)"
after = "service"

[[file]]
path = "~/.config/web.toml"
kind = "toml"
manual = "web(5)"
after = "service"

[[file]]
path = "bundle.toml"
kind = "toml"
manual = "bundle.toml(5)"
after = "service"
"#;

    fn manual_of<'a>(known: &'a Known, path: &str) -> Option<&'a str> {
        known.find(path, Some("/users/ada")).map(|file| file.manual.as_str())
    }

    #[test]
    fn a_file_is_found_by_its_path_or_its_name() {
        let known = Known::from_toml(TABLE).expect("a table");
        let service = Some("service.toml(5)");
        assert_eq!(manual_of(&known, "/system/settings/spark/services/web.toml"), service);
        assert_eq!(manual_of(&known, "/system/settings/spark/services/.web.toml"), None);
        assert_eq!(manual_of(&known, "/system/settings/spark/services/a/web.toml"), None);
        assert_eq!(manual_of(&known, "/system/settings/spark/web.toml"), None);
        assert_eq!(manual_of(&known, "/users/ada/.config/web.toml"), Some("web(5)"));
        assert_eq!(manual_of(&known, "/users/adam/.config/web.toml"), None);
        assert_eq!(known.find("/users/ada/.config/web.toml", None), None);
        assert_eq!(manual_of(&known, "/users/ada/app/bundle.toml"), Some("bundle.toml(5)"));
    }

    #[test]
    fn the_command_takes_the_files_name_only_where_it_is_plain() {
        let known = Known::from_toml(TABLE).expect("a table");
        let file = &known.files()[0];
        assert_eq!(
            file.command("/system/settings/spark/services/web.toml").as_deref(),
            Some("elevate service web restart")
        );
        for name in ["a b.toml", "$(x).toml", "-h.toml", ".toml"] {
            assert_eq!(file.command(name), None, "{name}");
        }
        assert_eq!(file.schema_path().as_deref(), Some("/system/resources/schemas/service.json"));
    }

    #[test]
    fn a_wrong_table_is_refused_with_the_line_and_the_reason() {
        let entry = "[[file]]\npath = \"/a\"\nkind = \"toml\"\nmanual = \"a(5)\"\n";
        let after = "after = \"service\"\n";
        for (text, line, why) in [
            ("file = = 1\n".to_string(), 1, "not TOML"),
            ("files = 1\n".to_string(), 1, "is not `[[file]]`"),
            (entry.to_string(), 1, "lacks `after`"),
            (format!("{entry}{after}run = \"rm\"\n"), 1, "no key `run`"),
            (format!("{entry}after = \"nothing\"\n"), 1, "follows a save"),
            (format!("{entry}{after}check = \"sh -c x\"\n"), 1, "no check"),
            (format!("{entry}{after}schema = \"../x\"\n"), 1, "not a schema's name"),
            (format!("{entry}{after}\n{entry}{after}"), 7, "two entries"),
            (entry.replace("/a", "a/b") + after, 1, "not a whole path"),
            (entry.replace("/a", "/a/../b") + after, 1, "not a whole path"),
            (entry.replace("toml\"", "exe\"") + after, 1, "no kind"),
            (entry.replace("a(5)", "a") + after, 1, "not a manual page"),
            (entry.replace("\"/a\"", "3") + after, 1, "`path` is not text"),
            ("#".repeat(TABLE_BYTES_MAX + 1), 1, "over"),
        ] {
            let refused = Known::from_toml(&text).expect_err(why);
            assert!(refused.why.contains(why), "{why}: {refused}");
            assert_eq!(refused.line, line, "{why}");
        }
    }
}
