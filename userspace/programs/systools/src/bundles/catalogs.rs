// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Catalogs (ADR 0383): TUF repositories of bundles that bundled(8)
//! reads, with the client of ADR 0380, and installs from.
//!
//! - Each catalog is a folder of `/system/settings/catalogs`: `url`, where
//!   its repository is, and `root.json`, the root that came with the
//!   system or that an administrator added it with. A file `off` there
//!   turns it off. Dukovo's own comes among the default settings.
//! - bundled keeps each one's client in `/system/state/bundled/catalogs`:
//!   its trusted metadata, and an index of the bundles its targets list,
//!   written each time they are read anew, which `bundle search` and the
//!   check of a file installed from a disk read.
//! - A catalog vouches for a bundle by the SHA-256 and length of its
//!   `.dkv` file, which the client checks when it fetches it, and which
//!   bundled checks a file from anywhere else against.
//! - Its list of known flaws (ADR 0389), which its update server signs
//!   each day, is fetched each time it is read, and kept beside the index
//!   while it is good: of a bundle it does not list, a catalog tells
//!   nothing.
//! - Its update server also signs, in the role `rollout`, which wave of
//!   machines may take the newest version of each bundle (ADR 0544). An
//!   update waits for this machine's wave, unless it ends a known flaw of
//!   the version that runs ([`waiting`]); a catalog that signs no
//!   rollouts has every update taken at once.
//! - A target may say, under the signature of the targets role, that its
//!   version is withdrawn, broken or malicious (ADR 0593): bundled keeps
//!   that for good, installs it nowhere, and leaves it ([`Withdrawal`]).
//!   An index offers no withdrawn version: [`Index::newest`],
//!   [`Index::lists`] and [`Index::search`] pass over it.
//! - A catalog may list Python packages too, in the role `python` its
//!   targets delegate (ADR 0916): bundled writes them as the index pip
//!   reads, in `/system/state/catalogs/NAME/python/simple/`, which everyone
//!   may read ([`python_index`]).

use std::path::{Path, PathBuf};

use dkv::flaws::{List, Severity};
use system_release::rollout::{self, Rollout};
use tuf::metadata::Targets;
use tuf::{Updater, Url};

use super::protocol::Flags;
use super::python_index::{self, Refreshed};
use super::registry::base_id;

/// How bundle versions order, by precedence and then build (ADR 0595).
pub use manifest::bundle::compare_versions;

/// Where the catalogs are set.
pub const SETTINGS: &str = "/system/settings/catalogs";
/// The catalogs the system comes with, which Spark copies into
/// [`SETTINGS`] (spark(8)).
pub const DEFAULTS: &str = "/system/resources/default-settings/catalogs";
/// Where bundled keeps each one's client.
pub const STATE: &str = "/system/state/bundled/catalogs";

/// A catalog's address, its root and whether it is off, in its folder.
pub const URL_FILE: &str = "url";
pub const ROOT_FILE: &str = "root.json";
pub const OFF_FILE: &str = "off";

/// In a catalog's state: the client's metadata, the root it started from,
/// the index, its commands, the list of flaws, the rollouts fetched, and files on their
/// way in.
const TUF_DIR: &str = "tuf";
const FIRST_ROOT: &str = "first-root.json";
const INDEX: &str = "index";
/// The commands of the bundles the index lists, in a file of its own so
/// that the index keeps the lines the release before reads (ADR 0454).
const COMMANDS: &str = "commands";
const FLAWS: &str = "flaws.json";
const ROLLOUTS: &str = "rollouts";
const DOWNLOADS: &str = "downloads";

/// The targets a catalog's bundles are, by path.
pub const BUNDLES: &str = "bundles/";

/// The most a root may take.
const ROOT_MAX: u64 = 512 * 1024;

/// A catalog, as its settings say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    pub name: String,
    /// Its repository: `metadata/` and `targets/` are under it.
    pub url: String,
    /// The root it was set with.
    pub root: Vec<u8>,
    /// Whether an administrator turned it off.
    pub off: bool,
    /// Whether the system comes with it.
    pub default: bool,
}

/// Checks a catalog's name: a lowercase letter, then at most 31
/// lowercase letters, digits and `-`.
pub fn check_name(name: &str) -> Result<(), String> {
    let mut bytes = name.bytes();
    let first = bytes.next().is_some_and(|b| b.is_ascii_lowercase());
    let rest = bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !first || !rest || name.len() > 32 {
        return Err(format!(
            "{name:?} is no catalog's name: a lowercase letter, then at most 31 lowercase \
             letters, digits and -"
        ));
    }
    Ok(())
}

/// Checks a catalog's address: https, http or file, ending in `/` once
/// made a folder's.
pub fn check_url(url: &str) -> Result<String, String> {
    let url = if url.ends_with('/') { url.to_string() } else { format!("{url}/") };
    let parsed = Url::parse(&url).map_err(|e| format!("{url}: {e}"))?;
    if !matches!(parsed.scheme(), "https" | "http" | "file") {
        return Err(format!("{url}: a catalog is at an https, http or file address"));
    }
    if url.chars().any(char::is_control) {
        return Err(format!("{url:?} holds a control character"));
    }
    Ok(url)
}

/// Checks that `root` is a root's metadata, signed by its own keys.
pub fn check_root(root: &[u8]) -> Result<(), String> {
    tuf::trusted::Trusted::new(root, tuf::time::now()).map(drop).map_err(|e| e.to_string())
}

/// Reads one catalog's folder, `dir`.
fn read_one(name: &str, dir: &Path, default: bool) -> Result<Catalog, String> {
    let read = |file: &str| {
        std::fs::read(dir.join(file)).map_err(|e| format!("{}: {e}", dir.join(file).display()))
    };
    let url = String::from_utf8(read(URL_FILE)?)
        .map_err(|_| format!("{}: not text", dir.join(URL_FILE).display()))?;
    let url =
        check_url(url.trim()).map_err(|e| format!("{}: {e}", dir.join(URL_FILE).display()))?;
    let root = read(ROOT_FILE)?;
    if root.len() as u64 > ROOT_MAX {
        return Err(format!("{}: larger than a root may be", dir.join(ROOT_FILE).display()));
    }
    Ok(Catalog { name: name.into(), url, root, off: dir.join(OFF_FILE).exists(), default })
}

/// The catalogs set in `settings`, those the system comes with in
/// `defaults` first, then the others, each by name; and why each folder
/// that is not one could not be read.
#[must_use]
pub fn read_all(settings: &Path, defaults: &Path) -> (Vec<Catalog>, Vec<String>) {
    let mut names: Vec<String> = std::fs::read_dir(settings)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut catalogs = Vec::new();
    let mut errors = Vec::new();
    for name in names {
        if let Err(why) = check_name(&name) {
            errors.push(format!("{}: {why}", settings.join(&name).display()));
            continue;
        }
        let default = defaults.join(&name).is_dir();
        match read_one(&name, &settings.join(&name), default) {
            Ok(catalog) => catalogs.push(catalog),
            Err(why) => errors.push(why),
        }
    }
    catalogs.sort_by_key(|c| !c.default);
    (catalogs, errors)
}

/// A bundle a catalog lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its target's path, `bundles/ID-VERSION.dkv`.
    pub path: String,
    /// Its `.dkv` file's SHA-256, in hex, and length.
    pub sha256: String,
    pub length: u64,
    pub id: String,
    pub version: String,
    /// Its name, as the catalog gives it.
    pub name: String,
    /// Whether the catalog vouches for the ID's publisher (its target's
    /// `custom.owner` is `verified`).
    pub owner: bool,
    /// Whether the catalog withdrew this version, and how.
    pub withdrawn: Option<Withdrawal>,
    /// Why the catalog built this version again, when it is a rebuild
    /// (its target's `custom.rebuild.reason`): one line, at most
    /// [`REASON_MAX`] bytes.
    pub rebuild_reason: Option<String>,
    /// What is new in it, in its publisher's words (its target's
    /// `custom.notes`): one line, at most [`NEWS_MAX`] characters.
    pub news: Option<String>,
    /// The names of its commands (its target's `custom.commands`), sorted,
    /// each once.
    pub commands: Vec<String>,
}

/// How bad a withdrawn version is (ADR 0593), the lesser first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// It does not work as it should: machines go back from it, or take
    /// the next good version at once.
    Broken,
    /// It harms: machines stop it at once, then go back as from a broken
    /// one.
    Malicious,
}

impl Kind {
    /// The word a target and bundled's files say it by.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Kind::Broken => "broken",
            Kind::Malicious => "malicious",
        }
    }

    /// The kind `word` says.
    ///
    /// # Errors
    ///
    /// If it is neither word.
    pub fn read(word: &str) -> Result<Kind, String> {
        match word {
            "broken" => Ok(Kind::Broken),
            "malicious" => Ok(Kind::Malicious),
            _ => Err(format!("{word:?} is neither broken nor malicious")),
        }
    }
}

/// A version's withdrawal: a target's `custom.withdrawn`, an object of
/// `kind`, `reason` and `since` (ADR 0593).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Withdrawal {
    pub kind: Kind,
    /// Why, as the catalog says it: one line, at most [`REASON_MAX`]
    /// bytes, never empty.
    pub reason: String,
    /// Since when, in seconds since 1970.
    pub since: u64,
}

/// The most bytes of a withdrawal's reason that are kept.
pub const REASON_MAX: usize = 200;
/// The most characters kept of what is new in a version: with the rest of a
/// row they fit in one line of bundled's answers.
const NEWS_MAX: usize = 300;

/// What is kept of a reason when a withdrawal gives none.
const NO_REASON: &str = "no reason was given";

impl Withdrawal {
    /// The withdrawal a target's `custom.withdrawn` says, read at `read`.
    /// One that does not read withdraws the version as broken, since
    /// `read`, saying why: an install of it is refused, and nothing is
    /// stopped on what nobody can read.
    #[must_use]
    pub fn of(value: &serde_json::Value, read: i64) -> Withdrawal {
        Withdrawal::read_value(value).unwrap_or_else(|why| Withdrawal {
            kind: Kind::Broken,
            reason: reason(&format!("its withdrawal does not read: {why}")),
            since: u64::try_from(read).unwrap_or_default(),
        })
    }

    fn read_value(value: &serde_json::Value) -> Result<Withdrawal, String> {
        let object = value.as_object().ok_or("it is not an object")?;
        let kind = object.get("kind").and_then(|k| k.as_str()).ok_or("it has no kind")?;
        let since = object.get("since").ok_or("it has no time")?;
        let since = since.as_u64().ok_or_else(|| format!("{since} is not a time"))?;
        let why = match object.get("reason") {
            None => NO_REASON,
            Some(text) => text.as_str().ok_or("its reason is not text")?,
        };
        Ok(Withdrawal { kind: Kind::read(kind)?, reason: reason(why), since })
    }
}

/// A reason as it is kept: control characters as spaces, the ends
/// trimmed, cut to [`REASON_MAX`] bytes at a character's end; or
/// [`NO_REASON`].
fn reason(text: &str) -> String {
    let text = field(text);
    let mut text = text.trim();
    while text.len() > REASON_MAX {
        let mut end = REASON_MAX;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text = text[..end].trim_end();
    }
    if text.is_empty() { NO_REASON.into() } else { text.into() }
}

/// The reason a target's `custom.rebuild` gives, when it is a usable
/// one: text of one line, not empty, at most [`REASON_MAX`] bytes. A
/// reason that is not is left out rather than cut, since the catalog's
/// signing tool never writes one and a client does not trust the length.
fn rebuild_reason(custom: &serde_json::Value) -> Option<String> {
    let why = custom.get("rebuild")?.get("reason")?.as_str()?;
    let usable = !why.is_empty() && why.len() <= REASON_MAX && !why.chars().any(char::is_control);
    usable.then(|| why.into())
}

/// The start of what a target's `custom.notes` says is new, in one line:
/// the lines and paragraphs of its text one after the other. All of it is on
/// the app's own page.
fn news_of(custom: &serde_json::Value) -> Option<String> {
    let notes = custom.get("notes")?.as_str()?;
    let line = field(&notes.split_whitespace().collect::<Vec<_>>().join(" "));
    let line = match line.char_indices().nth(NEWS_MAX) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    };
    (!line.is_empty()).then_some(line)
}

/// The commands a target's `custom.commands` names: the names that fit,
/// sorted, each once. Anything else in it is left out.
fn commands_of(custom: &serde_json::Value) -> Vec<String> {
    let Some(items) = custom.get("commands").and_then(|c| c.as_array()) else {
        return Vec::new();
    };
    let mut names: Vec<String> = items
        .iter()
        .filter_map(|item| item.as_str())
        .filter(|name| manifest::bundle::check_command_name(name).is_ok())
        .map(String::from)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// What bundled keeps of a catalog's targets, as it last read them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    /// When it was read, and when what it was read from expires, in
    /// seconds since 1970: after that, it vouches for nothing.
    pub read: i64,
    pub expires: i64,
    /// Targets' version.
    pub version: u64,
    pub entries: Vec<Entry>,
}

/// What an index offers in place of an installed bundle ([`Index::offer`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// A newer version of the bundle itself.
    Newer(Entry),
    /// The newest line of its ID, for a bundle installed with no line (ADR
    /// 0387): it moves there.
    Line(Entry),
}

/// A field of the index: printable, without tabs.
fn field(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

impl Index {
    /// The index of `targets`, version `version`, read at `read`, good
    /// until `expires`. A target that is not a bundle's, or whose
    /// `custom` does not say its ID and version, or says an ID that no
    /// bundle has, is left out; one whose `custom.withdrawn` is there is
    /// withdrawn ([`Withdrawal::of`]).
    #[must_use]
    pub fn of(targets: &Targets, version: u64, read: i64, expires: i64) -> Index {
        let mut entries: Vec<Entry> = targets
            .targets
            .iter()
            .filter(|(path, _)| path.starts_with(BUNDLES))
            .filter_map(|(path, target)| {
                let custom = target.custom.as_ref()?;
                let text = |key: &str| custom.get(key)?.as_str().map(String::from);
                let id = text("id")?;
                manifest::bundle::check_full_id(&id).ok()?;
                // An app that runs from its developer's folder has such an ID
                // (ADR 1244), and no bundle.
                dkv::develop::check_id(&id).ok()?;
                let version = text("version")?;
                let sha256 = target.hashes.0.iter().find(|(alg, _)| alg == "sha256")?.1.clone();
                let hex = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
                hex.then(|| Entry {
                    path: path.clone(),
                    sha256: sha256.to_ascii_lowercase(),
                    length: target.length,
                    name: field(&text("name").unwrap_or_else(|| id.clone())),
                    version: field(&version),
                    owner: text("owner").as_deref() == Some("verified"),
                    withdrawn: custom.get("withdrawn").map(|w| Withdrawal::of(w, read)),
                    rebuild_reason: rebuild_reason(custom),
                    news: news_of(custom),
                    commands: commands_of(custom),
                    id,
                })
            })
            .collect();
        entries
            .sort_by(|a, b| a.id.cmp(&b.id).then_with(|| compare_versions(&a.version, &b.version)));
        Index { read, expires, version, entries }
    }

    /// The index's file.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out =
            format!("read\t{}\texpires\t{}\tversion\t{}\n", self.read, self.expires, self.version);
        for e in &self.entries {
            out += &format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                e.sha256,
                e.length,
                e.id,
                e.version,
                e.path,
                e.name,
                if e.owner { "verified" } else { "-" }
            );
            if let Some(w) = &e.withdrawn {
                out += &format!("\t{}\t{}\t{}", w.kind.word(), w.since, w.reason);
            }
            if let Some(why) = &e.rebuild_reason {
                out += &format!("\trebuild\t{why}");
            }
            if let Some(news) = &e.news {
                out += &format!("\tnews\t{news}");
            }
            out.push('\n');
        }
        out
    }

    /// The file of the commands of the entries that have any: a line for
    /// each, its path and its commands, apart by tabs.
    #[must_use]
    pub fn commands_text(&self) -> String {
        let mut out = String::new();
        for e in self.entries.iter().filter(|e| !e.commands.is_empty()) {
            out += &format!("{}\t{}\n", e.path, e.commands.join("\t"));
        }
        out
    }

    /// Sets the commands of the entries from a commands file, by path. A
    /// line that does not read, or names no entry's path, is left out, and
    /// so is a name that does not fit.
    pub fn read_commands(&mut self, text: &str) {
        for line in text.lines() {
            let mut fields = line.split('\t');
            let Some(path) = fields.next() else { continue };
            let mut names: Vec<String> = fields
                .filter(|name| manifest::bundle::check_command_name(name).is_ok())
                .map(String::from)
                .collect();
            names.sort();
            names.dedup();
            if let Some(entry) = self.entries.iter_mut().find(|e| e.path == path) {
                entry.commands = names;
            }
        }
    }

    /// Reads an index's file.
    pub fn read(text: &str) -> Result<Index, String> {
        let mut lines = text.lines();
        let head: Vec<&str> = lines.next().unwrap_or_default().split('\t').collect();
        let number = |text: &str| text.parse::<i64>().map_err(|_| format!("{text:?} is no number"));
        let (read, expires, version) = match head.as_slice() {
            ["read", read, "expires", expires, "version", version] => (
                number(read)?,
                number(expires)?,
                version.parse().map_err(|_| format!("{version:?} is no version"))?,
            ),
            _ => return Err("its first line is not the index's".into()),
        };
        let entries = lines
            .map(|line| match line.split('\t').collect::<Vec<_>>().as_slice() {
                [sha256, length, id, version, path, name, rest @ ..] => {
                    // What is new is last. No other field before a last one
                    // reads `news`.
                    let (rest, news) = match rest {
                        [rest @ .., "news", news] => (rest, Some((*news).to_string())),
                        rest => (rest, None),
                    };
                    // An index written before owners were kept has six
                    // fields, and one written before withdrawals seven. The
                    // rebuild's two fields come last, after a withdrawal's
                    // three when there is one.
                    let (owner, withdrawn, rebuilt) = match rest {
                        [] => ("-", None, None),
                        [owner] => (*owner, None, None),
                        [owner, "rebuild", why] => (*owner, None, Some(*why)),
                        [owner, kind, since, reason] => (*owner, Some((kind, since, reason)), None),
                        [owner, kind, since, reason, "rebuild", why] => {
                            (*owner, Some((kind, since, reason)), Some(*why))
                        }
                        _ => return Err(format!("{line:?} is no line of an index")),
                    };
                    if rebuilt == Some("") {
                        return Err(format!("{line:?} is no line of an index"));
                    }
                    let withdrawn = match withdrawn {
                        None => None,
                        Some((kind, since, why)) if !why.is_empty() => Some(Withdrawal {
                            kind: Kind::read(kind)?,
                            since: since.parse().map_err(|_| format!("{since:?} is no time"))?,
                            reason: (*why).into(),
                        }),
                        Some(_) => return Err(format!("{line:?} is no line of an index")),
                    };
                    Ok(Entry {
                        sha256: (*sha256).into(),
                        length: length.parse().map_err(|_| format!("{length:?} is no length"))?,
                        id: (*id).into(),
                        version: (*version).into(),
                        path: (*path).into(),
                        name: (*name).into(),
                        owner: match owner {
                            "-" => false,
                            "verified" => true,
                            _ => return Err(format!("{line:?} is no line of an index")),
                        },
                        withdrawn,
                        rebuild_reason: rebuilt.map(String::from),
                        news,
                        commands: Vec::new(),
                    })
                }
                _ => Err(format!("{line:?} is no line of an index")),
            })
            .collect::<Result<_, _>>()?;
        Ok(Index { read, expires, version, entries })
    }

    /// Whether it still vouches for what it lists at `now`.
    #[must_use]
    pub fn current(&self, now: i64) -> bool {
        now < self.expires
    }

    /// The newest version it lists of `id`, and has not withdrawn; of an
    /// ID it lists only with lines, the newest of its newest line (ADR
    /// 0387).
    #[must_use]
    pub fn newest(&self, id: &str) -> Option<&Entry> {
        self.newest_of(id).or_else(|| self.newest_line(id))
    }

    /// The newest version it lists under the full ID `id` itself, and has
    /// not withdrawn.
    fn newest_of(&self, id: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .filter(|e| e.withdrawn.is_none() && e.id == id)
            .max_by(|a, b| compare_versions(&a.version, &b.version))
    }

    /// The newest version of the newest line it lists of the ID `id`,
    /// which it lists as `ID@LINE`, and has not withdrawn. A line is newer
    /// than another by its name as versions are: 3.15 is above 3.12, and
    /// 3.12 above 3.9.
    fn newest_line(&self, id: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .filter(|e| e.withdrawn.is_none())
            .filter_map(|e| {
                e.id.split_once('@').filter(|(base, _)| *base == id).map(|(_, l)| (l, e))
            })
            .max_by(|(a_line, a), (b_line, b)| {
                compare_versions(a_line, b_line)
                    .then_with(|| compare_versions(&a.version, &b.version))
            })
            .map(|(_, entry)| entry)
    }

    /// What it offers in place of the bundle `id` installed at `version`:
    /// a newer version listed under that very ID, or, for an installed
    /// bundle with no line, the newest line it lists of its ID when it
    /// lists no newer version with none and the line's newest version is
    /// not older than the one installed (ADR 0917). A bundle installed as a
    /// line is offered nothing of another line.
    #[must_use]
    pub fn offer(&self, id: &str, version: &str) -> Option<Offer> {
        let newer = self.newest_of(id).filter(|e| compare_versions(&e.version, version).is_gt());
        if let Some(entry) = newer {
            return Some(Offer::Newer(entry.clone()));
        }
        if id.contains('@') {
            return None;
        }
        let line = self.newest_line(id).filter(|e| compare_versions(&e.version, version).is_ge());
        line.map(|entry| Offer::Line(entry.clone()))
    }

    /// Whether it vouches for the publisher of `id`, a bundle it lists
    /// by that base ID or with lines (`ID@LINE`).
    #[must_use]
    pub fn owns(&self, id: &str) -> bool {
        let id = base_id(id);
        self.entries.iter().any(|e| e.owner && base_id(&e.id) == id)
    }

    /// Whether it lists a file of `id` with this SHA-256 and length, and
    /// has not withdrawn it.
    #[must_use]
    pub fn lists(&self, id: &str, sha256: &str, length: u64) -> bool {
        self.entries.iter().any(|e| {
            e.id == id && e.sha256 == sha256 && e.length == length && e.withdrawn.is_none()
        })
    }

    /// The newest version of each bundle, by ID, that `word` names, of
    /// those it has not withdrawn: its short name is `word`, or one of its
    /// commands is. The short name is the last label of the ID, before its
    /// line. A `word` of the form `NAME@LINE` names only that line's
    /// bundle, by its short name.
    #[must_use]
    pub fn matching(&self, word: &str) -> Vec<&Entry> {
        let (name, line) = match word.split_once('@') {
            Some((name, line)) => (name, Some(line)),
            None => (word, None),
        };
        let mut hits: Vec<&Entry> = Vec::new();
        for entry in self.entries.iter().filter(|e| e.withdrawn.is_none()) {
            let (base, entry_line) = match entry.id.split_once('@') {
                Some((base, entry_line)) => (base, Some(entry_line)),
                None => (entry.id.as_str(), None),
            };
            let short = base.rsplit('.').next().unwrap_or(base);
            let hit = match line {
                Some(line) => short == name && entry_line == Some(line),
                None => short == name || entry.commands.iter().any(|c| c == word),
            };
            if !hit {
                continue;
            }
            match hits.iter_mut().find(|h| h.id == entry.id) {
                Some(hit) if compare_versions(&hit.version, &entry.version).is_lt() => *hit = entry,
                Some(_) => {}
                None => hits.push(entry),
            }
        }
        hits.sort_by(|a, b| a.id.cmp(&b.id));
        hits
    }

    /// The newest version of each bundle whose ID or name holds every one
    /// of `words`, in any case, of those it has not withdrawn.
    #[must_use]
    pub fn search(&self, words: &[String]) -> Vec<&Entry> {
        let words: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
        let mut hits: Vec<&Entry> = Vec::new();
        for entry in self.entries.iter().filter(|e| e.withdrawn.is_none()) {
            let text = format!("{} {}", entry.id, entry.name).to_lowercase();
            if !words.iter().all(|w| text.contains(w.as_str())) {
                continue;
            }
            match hits.iter_mut().find(|h| h.id == entry.id) {
                Some(hit) if compare_versions(&hit.version, &entry.version).is_lt() => *hit = entry,
                Some(_) => {}
                None => hits.push(entry),
            }
        }
        hits
    }
}

/// Writes `data` to `path` whole: to a file beside it, then renamed.
fn write_whole(path: &Path, data: &[u8]) -> Result<(), String> {
    let partial = path.with_extension("partial");
    std::fs::write(&partial, data).map_err(|e| format!("{}: {e}", partial.display()))?;
    std::fs::rename(&partial, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A catalog's state folder, under `state`.
#[must_use]
pub fn state_dir(state: &Path, name: &str) -> PathBuf {
    state.join(name)
}

/// The index bundled last wrote for catalog `name`, if it can be read.
#[must_use]
pub fn read_index(state: &Path, name: &str) -> Option<Index> {
    let text = std::fs::read_to_string(state_dir(state, name).join(INDEX)).ok()?;
    let mut index = Index::read(&text).ok()?;
    if let Ok(commands) = std::fs::read_to_string(state_dir(state, name).join(COMMANDS)) {
        index.read_commands(&commands);
    }
    Some(index)
}

/// The list of flaws bundled last fetched from catalog `name`, if it
/// was good then, can be read, and was made less than
/// [`FLAWS_GOOD_DAYS`] ago (ADR 0389).
#[must_use]
pub fn read_flaws(state: &Path, name: &str) -> Option<List> {
    let data = std::fs::read(state_dir(state, name).join(FLAWS)).ok()?;
    let list = List::read(&data).ok()?;
    let made = tuf::time::parse(&list.made)?;
    (tuf::time::now() - made < FLAWS_GOOD_DAYS * 86_400).then_some(list)
}

/// How long a catalog's list of flaws tells of them, in days: the week
/// its update server signs it for, and a day more for clocks.
const FLAWS_GOOD_DAYS: i64 = 8;

/// What `list` says of version `version` of bundle `id`, in short.
#[must_use]
pub fn flags(list: Option<&List>, id: &str, version: &str) -> Flags {
    let Some(list) = list.filter(|l| l.checked(id, version)) else {
        return Flags::Unknown;
    };
    let mut count = 0;
    let mut worst = Severity::Unknown;
    for flaw in list.of(id, version) {
        count += 1;
        worst = worst.max(flaw.severity);
    }
    if count == 0 { Flags::None } else { Flags::Known { count, worst } }
}

/// Whether taking `to`, an ID and version, in place of `from` ends a high
/// or critical flaw that `list` knows in `from` and names no more in `to`
/// (ADR 0544). A version the list did not look at is not known to be
/// without the flaw, so it is no fix.
#[must_use]
pub fn fixes_a_flaw(list: Option<&List>, from: (&str, &str), to: (&str, &str)) -> bool {
    let Some(list) = list.filter(|l| l.checked(to.0, to.1)) else { return false };
    let names = |flaw: &dkv::flaws::Flaw| -> Vec<String> {
        std::iter::once(flaw.id.clone()).chain(flaw.aliases.iter().cloned()).collect()
    };
    list.of(from.0, from.1).filter(|flaw| flaw.severity >= Severity::High).any(|flaw| {
        let known = names(flaw);
        !list.of(to.0, to.1).any(|left| names(left).iter().any(|n| known.contains(n)))
    })
}

/// Why the update of bundle `id` to `version` waits for this machine's
/// wave, in the lines to show, or none when it is taken now (ADR 0544).
/// It is taken when the catalog signs no `rollout` of that version, when
/// the wave open in it reaches the machine numbered `number` or the
/// machine is a `canary`, and when it `fixes` a known flaw of the
/// version that runs, which a wave never holds back.
#[must_use]
pub fn waiting(
    id: &str,
    version: &str,
    rollout: Option<&Rollout>,
    number: u16,
    canary: bool,
    fixes: bool,
) -> Option<Vec<String>> {
    if fixes {
        return None;
    }
    let rollout = rollout?;
    if rollout::reaches(rollout, number, canary) {
        return None;
    }
    let day = rollout::day_for(number);
    let mut lines = vec![format!(
        "{id} {version} reaches machines in waves; this machine's opens on day {day}"
    )];
    lines.extend(rollout.held.as_ref().map(|why| format!("the waves are held: {why}")));
    lines.push(format!("`bundle update {id}` takes it now"));
    Some(lines)
}

/// A catalog's client, brought up to date.
pub struct Open {
    updater: Updater,
    dir: PathBuf,
    pub index: Index,
    /// What became of the index of its Python packages that pip reads, or
    /// why there is none (ADR 0916).
    pub python: Result<Refreshed, String>,
}

/// Reads `catalog` anew with the client kept in `state`: from the root
/// it was set with the first time, or again if that root changed, then
/// from what it trusts. Writes its index, and the index of its Python
/// packages in its folder of `public`, or takes that away when its
/// `python` role fails a check, which is said in the log.
///
/// # Errors
///
/// If its repository cannot be read, or what it says fails a check; the
/// index stays as it was, and so does the index of its Python packages
/// while the metadata it was written from is good.
pub fn open(catalog: &Catalog, state: &Path, public: &Path) -> Result<Open, String> {
    let dir = state_dir(state, &catalog.name);
    let pages = python_index::public_dir(public, &catalog.name);
    let first = dir.join(FIRST_ROOT);
    let same = std::fs::read(&first).ok().as_deref() == Some(catalog.root.as_slice());
    let root = (!same || !started(&dir)).then_some(catalog.root.as_slice());
    let mut open = match open_dir(&dir, &catalog.url, root) {
        Ok(open) => open,
        Err(why) => {
            let kept = python_index::kept_expiry(&dir.join(TUF_DIR));
            if kept.is_none_or(|expires| expires <= tuf::time::now()) {
                python_index::remove(&pages);
            }
            return Err(why);
        }
    };
    if root.is_some() {
        write_whole(&first, &catalog.root)?;
    }
    open.python = python_index::refresh(&mut open.updater, &catalog.url, &pages);
    if let Err(why) = &open.python {
        eprintln!(
            "bundled: catalog {}: pip is offered none of its Python packages: {why}",
            catalog.name
        );
    }
    Ok(open)
}

/// Whether the client in `dir` has started: it trusts a root.
#[must_use]
pub fn started(dir: &Path) -> bool {
    dir.join(TUF_DIR).join("root.json").exists()
}

/// The root the client in `dir` trusts now, if it has started.
#[must_use]
pub fn trusted_root(dir: &Path) -> Option<tuf::metadata::Root> {
    let bytes = std::fs::read(dir.join(TUF_DIR).join("root.json")).ok()?;
    tuf::metadata::Signed::<tuf::metadata::Root>::parse(&bytes).ok().map(|r| r.signed)
}

/// Reads the TUF repository at `url` anew with the client kept in `dir`:
/// from `root` when it is given, which starts the client over, else from
/// what it trusts. Writes its index (ADR 0383); a bundle's own feed is
/// read so too (ADR 0390).
///
/// # Errors
///
/// As [`open`].
pub fn open_dir(dir: &Path, url: &str, root: Option<&[u8]>) -> Result<Open, String> {
    let tuf_dir = dir.join(TUF_DIR);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if let Some(root) = root {
        let _ = std::fs::remove_dir_all(&tuf_dir);
        let _ = std::fs::remove_file(dir.join(INDEX));
        let _ = std::fs::remove_file(dir.join(COMMANDS));
        tuf::init(&tuf_dir, root).map_err(|e| e.to_string())?;
    }
    let base = Url::parse(url).map_err(|e| format!("{url}: {e}"))?;
    let metadata = base.resolve("metadata/").map_err(|e| e.to_string())?;
    let targets = base.resolve("targets/").map_err(|e| e.to_string())?;
    let mut updater =
        Updater::new(&tuf_dir, &metadata, Some(&targets)).map_err(|e| e.to_string())?;
    updater.refresh().map_err(|e| e.to_string())?;
    let trusted = updater.trusted();
    let top = trusted.targets("targets").ok_or("its targets were not read")?;
    let expires = [
        Some(trusted.root().expires),
        trusted.timestamp().map(|t| t.expires),
        trusted.snapshot().map(|s| s.expires),
        Some(top.expires),
    ]
    .into_iter()
    .flatten()
    .min()
    .unwrap_or_default();
    let index = Index::of(&top.signed, top.version, tuf::time::now(), expires);
    write_whole(&dir.join(INDEX), index.text().as_bytes())?;
    write_whole(&dir.join(COMMANDS), index.commands_text().as_bytes())?;
    // The list of flaws, while it is good; one that cannot be had is not
    // kept, so that nothing tells of flaws from an old one.
    let flaws = dir.join(FLAWS);
    if fetch_flaws(&mut updater, &flaws).is_err() {
        let _ = std::fs::remove_file(&flaws);
    }
    Ok(Open { updater, dir: dir.to_path_buf(), index, python: Ok(Refreshed::None) })
}

/// Fetches a catalog's list of flaws into `file`, if its snapshot lists
/// the role that signs it.
fn fetch_flaws(updater: &mut Updater, file: &Path) -> Result<(), String> {
    let listed = updater
        .trusted()
        .snapshot()
        .is_some_and(|s| s.signed.meta.contains_key(&format!("{}.json", dkv::flaws::ROLE)));
    if !listed {
        return Err("the catalog signs no list of flaws".into());
    }
    let target = updater
        .target(dkv::flaws::TARGET)
        .map_err(|e| e.to_string())?
        .ok_or("the catalog's flaws role lists no list")?;
    if !Updater::cached(file, &target) {
        updater.download_target(dkv::flaws::TARGET, &target, file).map_err(|e| e.to_string())?;
    }
    List::read(&std::fs::read(file).map_err(|e| e.to_string())?).map(drop)
}

impl Open {
    /// The rollout the catalog signs of `entry`, the newest version of a
    /// bundle: which waves of machines may take it (ADR 0544). None when
    /// the catalog signs none of it, as when its targets delegate none.
    ///
    /// # Errors
    ///
    /// If the rollout cannot be fetched, does not check, or is another
    /// version's.
    pub fn rollout(&mut self, entry: &Entry) -> Result<Option<Rollout>, String> {
        let listed = self
            .updater
            .trusted()
            .snapshot()
            .is_some_and(|s| s.signed.meta.contains_key(&format!("{}.json", rollout::ROLE)));
        if !listed {
            return Ok(None);
        }
        let release = format!("{}/{}", entry.id, entry.version);
        let path = rollout::target_path(&release);
        let Some(target) = self.updater.target(&path).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let file = Updater::target_path(&self.dir.join(ROLLOUTS), &path);
        if !Updater::cached(&file, &target) {
            self.updater.download_target(&path, &target, &file).map_err(|e| e.to_string())?;
        }
        let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let rollout: Rollout =
            serde_json::from_slice(&bytes).map_err(|e| format!("{path}: {e}"))?;
        if rollout.release != release || rollout.wave > rollout::LAST {
            return Err(format!("{path} is not a rollout of {} {}", entry.id, entry.version));
        }
        Ok(Some(rollout))
    }

    /// Fetches `entry` into this catalog's downloads, checked against its
    /// length and SHA-256 as its targets give them, and gives its path.
    ///
    /// # Errors
    ///
    /// If it is not among the targets, or cannot be fetched whole.
    pub fn fetch(&mut self, entry: &Entry) -> Result<PathBuf, String> {
        let target = self
            .updater
            .target(&entry.path)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{} is not among its targets", entry.path))?;
        let file = self.dir.join(DOWNLOADS).join(format!("{}.{}", entry.sha256, dkv::EXTENSION));
        if !Updater::cached(&file, &target) {
            self.updater.download_target(&entry.path, &target, &file).map_err(|e| e.to_string())?;
        }
        Ok(file)
    }
}

/// Forgets what bundled kept of catalog `name`, in `state`, and the index
/// of its Python packages in `public`.
pub fn forget(state: &Path, public: &Path, name: &str) {
    let _ = std::fs::remove_dir_all(state_dir(state, name));
    python_index::remove(&python_index::public_dir(public, name));
}

/// The catalogs whose folder in `public` holds an index of their Python
/// packages.
#[must_use]
pub fn indexed(public: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(public)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| python_index::written(&entry.path()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_unstable();
    names
}

/// Takes away the index of Python packages, in `public`, of each catalog
/// whose metadata kept in `state` has expired by `now`, or that bundled
/// keeps none of: pip is offered only what that metadata still vouches
/// for, though bundled has not read the catalog since (ADR 0916).
pub fn drop_expired(state: &Path, public: &Path, now: i64) {
    for entry in std::fs::read_dir(public).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let tuf = state_dir(state, &name.to_string_lossy()).join(TUF_DIR);
        if python_index::kept_expiry(&tuf).is_none_or(|expires| expires <= now) {
            python_index::remove(&entry.path());
        }
    }
}

/// Removes what is on its way in for every catalog: a download is kept
/// only while its install runs, or, for the one sheet bundled keeps, until
/// the next sheet is read; none outlasts bundled's start.
pub fn tidy(state: &Path) {
    for entry in std::fs::read_dir(state).into_iter().flatten().flatten() {
        let _ = std::fs::remove_dir_all(entry.path().join(DOWNLOADS));
    }
}

#[cfg(test)]
mod tests {
    use system_release::rollout::Plans;

    use super::*;

    #[test]
    fn names_and_addresses_are_checked() {
        assert!(check_name("dukovo").is_ok());
        assert!(check_name("my-feed2").is_ok());
        for bad in ["", "Dukovo", "2feed", "a b", "a/b", "..", &"a".repeat(33)] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            check_url("https://updates.dukovo.org/catalog").unwrap(),
            "https://updates.dukovo.org/catalog/"
        );
        assert!(check_url("file:///volumes/vdb/catalog/").is_ok());
        assert!(check_url("ftp://example.org/").is_err());
    }

    fn entry(id: &str, version: &str, sha: char) -> Entry {
        Entry {
            path: format!("bundles/{id}-{version}.dkv"),
            sha256: sha.to_string().repeat(64),
            length: 10,
            id: id.into(),
            version: version.into(),
            name: id.rsplit('.').next().unwrap().into(),
            owner: false,
            withdrawn: None,
            rebuild_reason: None,
            news: None,
            commands: Vec::new(),
        }
    }

    #[test]
    fn an_index_written_without_owners_still_reads() {
        let text = format!(
            "read\t1\texpires\t2\tversion\t3\n{}\t10\torg.example.app\t1.0.0\tbundles/a.dkv\tapp\n",
            "a".repeat(64)
        );
        let index = Index::read(&text).unwrap();
        assert_eq!(index.entries.len(), 1);
        assert!(!index.entries[0].owner);
        assert!(!index.owns("org.example.app"));
        // A name that is the word is a name; a seventh field is one of two.
        let named = text.replace("\tapp\n", "\tverified\n");
        assert!(!Index::read(&named).unwrap().entries[0].owner);
        assert!(Index::read(&text.replace("\tapp\n", "\tapp\tyes\n")).is_err());
    }

    #[test]
    fn the_owner_field_is_written_and_read_back() {
        let mut owned = entry("org.example.app", "1.0.0", 'a');
        owned.owner = true;
        let index = Index {
            read: 1,
            expires: 2,
            version: 3,
            entries: vec![owned, entry("org.example.other", "1.0.0", 'b')],
        };
        let text = index.text();
        assert!(text.lines().nth(1).unwrap().ends_with("\tverified"), "{text}");
        assert!(text.lines().nth(2).unwrap().ends_with("\t-"), "{text}");
        assert_eq!(Index::read(&text).unwrap(), index);
    }

    /// Targets listing `org.example.app` 1.0.0, 1.1.0 and 1.2.0, the
    /// `custom` of 1.1.0 holding `withdrawn` as `field` gives it.
    fn targets_withdrawing(field: &str) -> Targets {
        let target = |version: &str, sha: char, extra: &str| {
            format!(
                r#""bundles/org.example.app-{version}.dkv": {{"length": 10,
                    "hashes": {{"sha256": "{}"}},
                    "custom": {{"id": "org.example.app", "version": "{version}"{extra}}}}}"#,
                sha.to_string().repeat(64)
            )
        };
        let withdrawn = format!(r#", "withdrawn": {field}"#);
        let text = format!(
            r#"{{"targets": {{{}, {}, {}}}}}"#,
            target("1.0.0", 'a', ""),
            target("1.1.0", 'b', &withdrawn),
            target("1.2.0", 'c', "")
        );
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn a_withdrawn_version_is_read_and_offered_no_more() {
        let read = 1_795_000_000;
        let field = r#"{"kind": "malicious", "reason": "it sends\tthe keys away", "since": 1794}"#;
        let index = Index::of(&targets_withdrawing(field), 4, read, read + 10);
        let withdrawn: Vec<_> = index.entries.iter().map(|e| e.withdrawn.clone()).collect();
        let expected = Withdrawal {
            kind: Kind::Malicious,
            reason: "it sends the keys away".into(),
            since: 1794,
        };
        assert_eq!(withdrawn, [None, Some(expected), None]);
        assert_eq!(Index::read(&index.text()).unwrap(), index);
        // The newest it offers is the newest not withdrawn.
        assert_eq!(index.newest("org.example.app").unwrap().version, "1.2.0");
        assert!(!index.lists("org.example.app", &"b".repeat(64), 10));
        assert!(index.lists("org.example.app", &"c".repeat(64), 10));
        let mut only = index.clone();
        only.entries.retain(|e| e.version != "1.2.0");
        assert_eq!(only.newest("org.example.app").unwrap().version, "1.0.0");
        assert_eq!(only.search(&["example".into()])[0].version, "1.0.0");
        only.entries.retain(|e| e.version == "1.1.0");
        assert!(only.newest("org.example.app").is_none());
        assert!(only.search(&["example".into()]).is_empty());
        // Broken, with no reason.
        let index =
            Index::of(&targets_withdrawing(r#"{"kind": "broken", "since": 7}"#), 4, read, 9);
        let w = index.entries[1].withdrawn.clone().unwrap();
        assert_eq!((w.kind, w.reason.as_str(), w.since), (Kind::Broken, NO_REASON, 7));
    }

    #[test]
    fn an_id_of_an_app_that_runs_from_a_folder_is_left_out_of_an_index() {
        let text = serde_json::json!({ "targets": {
            "bundles/notes.dkv": { "length": 10, "hashes": { "sha256": "a".repeat(64) },
                "custom": { "id": "org.example.notes", "version": "1.0.0" } },
            "bundles/notes-dev.dkv": { "length": 10, "hashes": { "sha256": "b".repeat(64) },
                "custom": { "id": "org.example.notes.dev", "version": "1.0.0" } },
        } });
        let index = Index::of(&serde_json::from_value(text).unwrap(), 4, 5, 9);
        let ids: Vec<&str> = index.entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, ["org.example.notes"]);
    }

    #[test]
    fn a_withdrawal_that_does_not_read_withdraws_as_broken() {
        let read = 1_795_000_000;
        for field in [
            "true",
            "null",
            r#""malicious""#,
            r#"{"kind": "evil", "since": 1}"#,
            r#"{"kind": "malicious"}"#,
            r#"{"kind": "malicious", "since": -1}"#,
            r#"{"kind": "malicious", "since": "1"}"#,
            r#"{"kind": "malicious", "since": 1, "reason": 5}"#,
        ] {
            let index = Index::of(&targets_withdrawing(field), 4, read, read + 10);
            let w = index.entries[1].withdrawn.clone().expect(field);
            assert_eq!((w.kind, w.since), (Kind::Broken, 1_795_000_000), "{field}");
            assert!(w.reason.starts_with("its withdrawal does not read: "), "{}", w.reason);
            assert_eq!(Index::read(&index.text()).unwrap(), index, "{field}");
        }
    }

    #[test]
    fn a_reason_is_one_line_cut_to_its_most() {
        assert_eq!(reason("  two\nlines\t "), "two lines");
        assert_eq!(reason(" \n "), NO_REASON);
        let long = "é".repeat(150);
        let cut = reason(&long);
        assert_eq!(cut.len(), REASON_MAX);
        assert!(long.starts_with(&cut));
        let cut = reason(&format!("a{long}"));
        assert_eq!(cut.len(), REASON_MAX - 1);
    }

    #[test]
    fn an_index_line_with_a_withdrawal_is_read_strictly() {
        let head = "read\t1\texpires\t2\tversion\t3\n";
        let line = format!("{}\t10\torg.example.app\t1.0.0\tbundles/a.dkv\tapp", "a".repeat(64));
        let read = |rest: &str| Index::read(&format!("{head}{line}{rest}\n"));
        let w = read("\t-\tbroken\t5\tit crashes").unwrap().entries[0].withdrawn.clone();
        assert_eq!(
            w.map(|w| (w.kind, w.since, w.reason)),
            Some((Kind::Broken, 5, "it crashes".into()))
        );
        for bad in [
            "\t-\tbroken\t5",
            "\t-\tbroken\t5\t",
            "\t-\tbad\t5\twhy",
            "\t-\tbroken\t-5\twhy",
            "\t-\tbroken\t5\twhy\tmore",
            "\tyes\tbroken\t5\twhy",
        ] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_rebuild_reason_is_written_and_read_back_with_or_without_a_withdrawal() {
        let mut plain = entry("org.example.app", "1.0.0_2", 'a');
        plain.rebuild_reason = Some("Linked with the C library fix".into());
        let mut withdrawn = entry("org.example.app", "1.0.0_3", 'b');
        withdrawn.rebuild_reason = Some("Built with a newer compiler".into());
        withdrawn.withdrawn =
            Some(Withdrawal { kind: Kind::Broken, reason: "it crashes".into(), since: 5 });
        withdrawn.news = Some("Reminders".into());
        let index = Index {
            read: 1,
            expires: 2,
            version: 3,
            entries: vec![plain, withdrawn, entry("org.example.other", "1.0.0", 'c')],
        };
        let text = index.text();
        let lines: Vec<_> = text.lines().collect();
        assert!(lines[1].ends_with("\t-\trebuild\tLinked with the C library fix"), "{text}");
        assert!(lines[2].ends_with(
            "\tbroken\t5\tit crashes\trebuild\tBuilt with a newer compiler\tnews\tReminders"
        ));
        assert!(!lines[3].contains("rebuild"), "{text}");
        assert_eq!(Index::read(&text).unwrap(), index);
    }

    #[test]
    fn an_index_line_with_an_empty_rebuild_reason_is_refused() {
        let head = "read\t1\texpires\t2\tversion\t3\n";
        let line = format!("{}\t10\torg.example.app\t1.0.0\tbundles/a.dkv\tapp", "a".repeat(64));
        assert!(Index::read(&format!("{head}{line}\t-\trebuild\t\n")).is_err());
        assert!(Index::read(&format!("{head}{line}\t-\trebuild\twhy\n")).is_ok());
    }

    /// The index of one target, `org.example.app` 1.0.0_2, whose `custom`
    /// holds `extra` after its ID and version.
    fn index_with(extra: &str) -> Index {
        let text = format!(
            r#"{{"targets": {{"bundles/org.example.app-1.0.0_2.dkv": {{"length": 10,
                "hashes": {{"sha256": "{}"}},
                "custom": {{"id": "org.example.app", "version": "1.0.0_2"{extra}}}}}}}}}"#,
            "b".repeat(64)
        );
        Index::of(&serde_json::from_str(&text).unwrap(), 4, 5, 9)
    }

    #[test]
    fn a_rebuild_reason_is_read_from_the_target_when_it_is_usable() {
        let reason = |extra: &str| index_with(extra).entries[0].rebuild_reason.clone();
        let said = |why: &str| format!(r#", "rebuild": {{"reason": "{why}"}}"#);
        assert_eq!(
            reason(&said("Linked with the C library fix")).as_deref(),
            Some("Linked with the C library fix")
        );
        assert_eq!(reason(&said(&"a".repeat(REASON_MAX))), Some("a".repeat(REASON_MAX)));
        assert_eq!(reason(""), None);
        assert_eq!(reason(&said("")), None);
        assert_eq!(reason(&said(&"a".repeat(REASON_MAX + 1))), None);
        assert_eq!(reason(&said("two\\nlines")), None);
        assert_eq!(reason(r#", "rebuild": {"reason": 7}"#), None);
        assert_eq!(reason(r#", "rebuild": {}"#), None);
    }

    #[test]
    fn what_is_new_is_one_line_of_the_targets_notes() {
        let news = |notes: &str| {
            index_with(&format!(r#", "notes": {}"#, serde_json::json!(notes))).entries[0]
                .news
                .clone()
        };
        assert_eq!(
            news("- *Reminders*.\n\n- Finds\tfaster.\n").as_deref(),
            Some("- *Reminders*. - Finds faster.")
        );
        assert_eq!(news("a\u{1b}[2Jb").as_deref(), Some("a [2Jb"), "nothing that moves a cursor");
        assert_eq!(news(" \n "), None);
        assert_eq!(index_with(r#", "notes": 7"#).entries[0].news, None);
        let long = news(&"é".repeat(NEWS_MAX + 1)).unwrap();
        assert_eq!(long, format!("{}…", "é".repeat(NEWS_MAX)));
    }

    #[test]
    fn an_index_owns_an_id_by_its_base_id() {
        let mut lined = entry("org.example.app@2", "2.0.0", 'a');
        lined.owner = true;
        let index = Index {
            entries: vec![lined, entry("org.example.other", "1.0.0", 'b')],
            ..Index::default()
        };
        assert!(index.owns("org.example.app"));
        assert!(index.owns("org.example.app@2"));
        assert!(index.owns("org.example.app@3"));
        assert!(!index.owns("org.example.other"));
        assert!(!index.owns("org.example.missing"));
    }

    #[test]
    fn an_index_reads_back_and_finds_bundles() {
        let index = Index {
            read: 1_793_000_000,
            expires: 1_793_086_400,
            version: 3,
            entries: vec![
                entry("io.github.burntsushi.ripgrep", "14.1.0", 'a'),
                entry("io.github.burntsushi.ripgrep", "15.2.0", 'b'),
                entry("io.github.sharkdp.bat", "0.26.1", 'c'),
            ],
        };
        let read = Index::read(&index.text()).unwrap();
        assert_eq!(read, index);
        assert!(read.current(1_793_000_001));
        assert!(!read.current(1_793_086_400));
        assert_eq!(read.newest("io.github.burntsushi.ripgrep").unwrap().version, "15.2.0");
        assert!(read.lists("io.github.sharkdp.bat", &"c".repeat(64), 10));
        assert!(!read.lists("io.github.sharkdp.bat", &"c".repeat(64), 11));
        assert!(!read.lists("io.github.burntsushi.ripgrep", &"c".repeat(64), 10));
        let hits = read.search(&["RIP".into()]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].version, "15.2.0");
        assert_eq!(read.search(&["github".into()]).len(), 2);
        assert!(read.search(&["github".into(), "zzz".into()]).is_empty());
        assert!(Index::read("read\t1\n").is_err());
    }

    #[test]
    fn an_ids_lines_are_bundles_of_their_own() {
        let index = Index {
            read: 1,
            expires: 2,
            version: 1,
            entries: vec![
                entry("org.nodejs.node@20", "20.18.0", 'a'),
                entry("org.nodejs.node@22", "22.11.0", 'b'),
                entry("org.nodejs.node@22", "22.12.0", 'c'),
            ],
        };
        // An update stays in its line; an install by the ID takes the
        // newest line.
        assert_eq!(index.newest("org.nodejs.node@20").unwrap().version, "20.18.0");
        assert_eq!(index.newest("org.nodejs.node@22").unwrap().version, "22.12.0");
        assert_eq!(index.newest("org.nodejs.node").unwrap().id, "org.nodejs.node@22");
        assert!(index.newest("org.nodejs.node@24").is_none());
        assert!(index.newest("org.nodejs").is_none());
        assert_eq!(index.search(&["node".into()]).len(), 2);
        assert_eq!(Index::read(&index.text()).unwrap(), index);
    }

    #[test]
    fn commands_are_read_from_the_target_and_bad_ones_dropped() {
        let commands = |extra: &str| index_with(extra).entries[0].commands.clone();
        assert_eq!(
            commands(r#", "commands": ["rg", "a", "rg", "b.c"]"#),
            ["a", "b.c", "rg"].map(String::from)
        );
        assert_eq!(
            commands(r#", "commands": ["ok", 7, null, "", "-x", "a b", "a/b", "x@1"]"#),
            ["ok"].map(String::from)
        );
        assert!(commands("").is_empty());
        assert!(commands(r#", "commands": "rg""#).is_empty());
        assert!(commands(r#", "commands": {"rg": 1}"#).is_empty());
    }

    fn with_commands(id: &str, version: &str, sha: char, commands: &[&str]) -> Entry {
        Entry {
            commands: commands.iter().map(|c| (*c).into()).collect(),
            ..entry(id, version, sha)
        }
    }

    #[test]
    fn the_commands_file_round_trips_and_ignores_what_does_not_fit() {
        let mut index = index_of(vec![
            with_commands("io.github.burntsushi.ripgrep", "15.2.0", 'a', &["rg"]),
            entry("io.github.sharkdp.bat", "0.26.1", 'b'),
            with_commands("org.example.tools", "1.0.0", 'c', &["one", "two"]),
        ]);
        let text = index.commands_text();
        assert_eq!(
            text,
            "bundles/io.github.burntsushi.ripgrep-15.2.0.dkv\trg\n\
             bundles/org.example.tools-1.0.0.dkv\tone\ttwo\n"
        );
        let mut read = Index::read(&index.text()).unwrap();
        assert!(read.entries.iter().all(|e| e.commands.is_empty()));
        read.read_commands(&text);
        assert_eq!(read, index);
        // A path no entry has, a line with no commands, a name that does
        // not fit and a blank line change nothing else.
        let messy = format!(
            "bundles/gone-1.0.0.dkv\told\n\n{text}bundles/io.github.sharkdp.bat-0.26.1.dkv\t-x\t\n"
        );
        let mut read = Index::read(&index.text()).unwrap();
        read.read_commands(&messy);
        assert_eq!(read, index);
        index.entries[1].commands = vec!["bat".into()];
        read.read_commands("bundles/io.github.sharkdp.bat-0.26.1.dkv\tbat\tbat\n");
        assert_eq!(read, index);
    }

    #[test]
    fn read_index_adds_the_commands_file_when_it_is_there() {
        let dir = scratch("commands-file");
        let index = index_of(vec![with_commands("org.example.tools", "1.0.0", 'c', &["one"])]);
        let folder = state_dir(&dir, "dukovo");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(INDEX), index.text()).unwrap();
        // Without the file, or with one that cannot be read: none.
        let bare = read_index(&dir, "dukovo").unwrap();
        assert!(bare.entries[0].commands.is_empty());
        std::fs::create_dir(folder.join(COMMANDS)).unwrap();
        assert!(read_index(&dir, "dukovo").unwrap().entries[0].commands.is_empty());
        std::fs::remove_dir(folder.join(COMMANDS)).unwrap();
        std::fs::write(folder.join(COMMANDS), index.commands_text()).unwrap();
        assert_eq!(read_index(&dir, "dukovo").unwrap(), index);
        std::fs::write(folder.join(COMMANDS), [0xff, 0xfe]).unwrap();
        assert!(read_index(&dir, "dukovo").unwrap().entries[0].commands.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_word_names_bundles_by_short_name_line_or_command() {
        let mut withdrawn = with_commands("org.example.gone", "1.0.0", 'g', &["rg"]);
        withdrawn.withdrawn = Some(Withdrawal { kind: Kind::Broken, reason: "x".into(), since: 1 });
        let index = index_of(vec![
            with_commands("io.github.burntsushi.ripgrep", "14.1.0", 'a', &["rg"]),
            with_commands("io.github.burntsushi.ripgrep", "15.2.0", 'b', &["rg"]),
            entry("org.nodejs.node@20", "20.18.0", 'c'),
            entry("org.nodejs.node@22", "22.11.0", 'd'),
            entry("org.nodejs.node@22", "22.12.0", 'e'),
            with_commands("org.example.meander", "1.0.0", 'f', &["meander", "mn"]),
            with_commands("com.example.meander", "2.0.0", 'h', &[]),
            withdrawn,
        ]);
        let ids = |word: &str| -> Vec<(String, String)> {
            index.matching(word).iter().map(|e| (e.id.clone(), e.version.clone())).collect()
        };
        let pair = |id: &str, version: &str| (id.to_string(), version.to_string());
        // By command, the newest version.
        assert_eq!(ids("rg"), [pair("io.github.burntsushi.ripgrep", "15.2.0")]);
        // By short name.
        assert_eq!(ids("ripgrep"), [pair("io.github.burntsushi.ripgrep", "15.2.0")]);
        // By the short name of an ID with lines: each line's newest.
        assert_eq!(
            ids("node"),
            [pair("org.nodejs.node@20", "20.18.0"), pair("org.nodejs.node@22", "22.12.0")]
        );
        // By name and line.
        assert_eq!(ids("node@22"), [pair("org.nodejs.node@22", "22.12.0")]);
        assert!(ids("node@24").is_empty());
        assert!(ids("rg@22").is_empty());
        // Nothing, or only what is withdrawn.
        assert!(ids("zzz").is_empty());
        assert!(ids("org").is_empty());
        assert!(ids("gone").is_empty());
        // A word two IDs share is theirs both, in order of ID.
        assert_eq!(
            ids("meander"),
            [pair("com.example.meander", "2.0.0"), pair("org.example.meander", "1.0.0")]
        );
        assert_eq!(ids("mn"), [pair("org.example.meander", "1.0.0")]);
    }

    fn index_of(entries: Vec<Entry>) -> Index {
        Index { read: 1, expires: 2, version: 1, entries }
    }

    #[test]
    fn a_bundle_with_no_line_is_offered_the_newest_line_of_its_id() {
        let python = "org.python.python";
        // Listed out of order, and 3.9 is the lowest line though its name
        // is the highest as text.
        let index = index_of(vec![
            entry("org.python.python@3.9", "3.9.20", 'a'),
            entry("org.python.python@3.15", "3.15.1", 'b'),
            entry("org.python.python@3.15", "3.15.2", 'c'),
            entry("org.python.python@3.12", "3.12.16", 'd'),
        ]);
        let Some(Offer::Line(line)) = index.offer(python, "3.15.2") else {
            panic!("the bundle with no line moves");
        };
        assert_eq!((line.id.as_str(), line.version.as_str()), ("org.python.python@3.15", "3.15.2"));
        // A version older than the line's newest moves too, whatever its
        // number, and none of another ID does.
        assert!(matches!(index.offer(python, "3.12.1"), Some(Offer::Line(_))));
        assert_eq!(index.offer("org.python", "1.0.0"), None);
        assert_eq!(index.offer("org.pythons.python", "1.0.0"), None);
    }

    #[test]
    fn a_newer_version_with_no_line_is_a_plain_update_and_no_move() {
        let lines = [
            entry("org.python.python@3.15", "3.15.2", 'a'),
            entry("org.python.python@3.12", "3.12.16", 'b'),
        ];
        let with = |unlined: &[(&str, char)]| {
            let mut entries = lines.to_vec();
            entries.extend(unlined.iter().map(|(v, sha)| entry("org.python.python", v, *sha)));
            index_of(entries)
        };
        // The same version with no line listed too is no newer: it moves.
        let same = with(&[("3.15.1", 'c'), ("3.15.2", 'd')]);
        assert!(matches!(same.offer("org.python.python", "3.15.2"), Some(Offer::Line(_))));
        // A newer one is an update of the bundle itself, however many
        // lines are listed.
        let newer = with(&[("3.15.2", 'c'), ("3.16.0", 'd')]);
        let Some(Offer::Newer(update)) = newer.offer("org.python.python", "3.15.2") else {
            panic!("the newer version with no line is the update");
        };
        assert_eq!((update.id.as_str(), update.version.as_str()), ("org.python.python", "3.16.0"));
        // One the catalog withdrew is no newer version: the move stands.
        let mut withdrawn = newer.clone();
        withdrawn.entries[3].withdrawn =
            Some(Withdrawal { kind: Kind::Broken, since: 1, reason: "it loses data".into() });
        assert!(matches!(withdrawn.offer("org.python.python", "3.15.2"), Some(Offer::Line(_))));
    }

    #[test]
    fn a_bundle_never_moves_to_an_older_version_or_to_a_withdrawn_line() {
        let mut broken = entry("org.python.python@3.15", "3.15.2", 'a');
        broken.withdrawn = Some(Withdrawal { kind: Kind::Broken, since: 1, reason: "x".into() });
        let index = index_of(vec![broken, entry("org.python.python@3.12", "3.12.16", 'b')]);
        // The newest line is the newest one not withdrawn.
        let Some(Offer::Line(line)) = index.offer("org.python.python", "3.12.16") else {
            panic!("the line not withdrawn is offered");
        };
        assert_eq!(line.id, "org.python.python@3.12");
        // But not to a version older than the one installed.
        assert_eq!(index.offer("org.python.python", "3.16.0"), None);
        assert_eq!(index.offer("org.python.python", "3.12.17"), None);
    }

    #[test]
    fn a_bundle_installed_as_a_line_is_never_offered_another_line() {
        let index = index_of(vec![
            entry("org.python.python@3.15", "3.15.2", 'a'),
            entry("org.python.python@3.12", "3.12.15", 'b'),
            entry("org.python.python@3.12", "3.12.16", 'c'),
        ]);
        // Updates stay in the line, and a line that is current has none.
        let Some(Offer::Newer(update)) = index.offer("org.python.python@3.12", "3.12.15") else {
            panic!("a newer version of the line is the update");
        };
        assert_eq!(update.version, "3.12.16");
        assert_eq!(index.offer("org.python.python@3.12", "3.12.16"), None);
        assert_eq!(index.offer("org.python.python@3.15", "3.15.2"), None);
        // Not even a line that is not listed moves to another.
        assert_eq!(index.offer("org.python.python@3.9", "3.9.1"), None);
    }

    #[test]
    fn settings_are_read_defaults_first() {
        let dir = std::env::temp_dir().join(format!("catalogs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = dir.join("settings");
        let defaults = dir.join("defaults");
        for name in ["alpha", "dukovo", "Bad"] {
            std::fs::create_dir_all(settings.join(name)).unwrap();
            std::fs::write(settings.join(name).join(URL_FILE), "https://example.org/c\n").unwrap();
            std::fs::write(settings.join(name).join(ROOT_FILE), "{}").unwrap();
        }
        std::fs::create_dir_all(defaults.join("dukovo")).unwrap();
        std::fs::write(settings.join("alpha").join(OFF_FILE), "").unwrap();
        let (catalogs, errors) = read_all(&settings, &defaults);
        let names: Vec<&str> = catalogs.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["dukovo", "alpha"]);
        assert!(catalogs[0].default && !catalogs[0].off);
        assert!(catalogs[1].off && !catalogs[1].default);
        assert_eq!(catalogs[1].url, "https://example.org/c/");
        assert_eq!(errors.len(), 1, "{errors:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A bundle file of `org.example.app` at `version`, in `dir`.
    fn bundle_file(dir: &Path, version: &str) -> PathBuf {
        let manifest =
            format!(r#"{{"id": "org.example.app", "version": "{version}", "name": "App"}}"#);
        let sbom = "PackageName: org.example.app\n\
                    ExternalRef: PACKAGE-MANAGER purl pkg:cargo/regex@1.10.2\n";
        let path = dir.join(format!("app-{version}.dkv"));
        let mut zip = dkv::zip::Writer::new(std::fs::File::create(&path).unwrap());
        let files = [
            (dkv::MANIFEST, manifest.as_bytes()),
            ("bin/app", version.as_bytes()),
            (dkv::sbom::SBOM, sbom.as_bytes()),
        ];
        for (name, data) in files {
            zip.add(&dkv::zip::Input { path: name, executable: false, data }).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    /// A catalog of two versions of a bundle, signed and published into
    /// `dir/site`, with the rollouts of `plans` signed too when `rolled`;
    /// its address and the root it starts from.
    fn catalog_with(dir: &Path, plans: Option<&mut Plans>) -> (String, Vec<u8>) {
        use bundle_feed::{tuf_key, tuf_signer};
        use catalog_repo::keys::{KeyFile, Signers};
        let secret = dkv::minisign::SecretKey::generate(&[11u8; 40]).unwrap();
        let repo = catalog_repo::Repo::new(&dir.join("repository"));
        let roles = catalog_repo::ROLES.iter().map(|r| (*r).to_string()).collect();
        let key = KeyFile {
            name: "publisher".into(),
            roles,
            yubikey: None,
            key: tuf_key(&secret.public()),
        };
        key.write(&repo.keys_dir()).unwrap();
        let mut signers = Signers::default();
        signers.add(tuf_signer(&secret).unwrap());
        repo.sign_root(&signers, 365).unwrap();
        let files = [bundle_file(dir, "1.0.0"), bundle_file(dir, "1.1.0")];
        let changes = repo.changes(&files, &[], &[], None).unwrap();
        let store = dir.join("store");
        repo.sign_targets(&changes, &files, &store, &signers, 30).unwrap();
        if let Some(plans) = plans {
            let signed =
                repo.sign_rollouts(&store, &signers, Some(plans), tuf::time::now()).unwrap();
            assert!(signed.is_some());
        }
        repo.publish(&store, &dir.join("site"), &signers, (30, 30)).unwrap();
        let first = std::fs::read(dir.join("site/metadata/1.root.json")).unwrap();
        (format!("file://{}/site/", dir.display()), first)
    }

    #[test]
    fn a_rollout_is_read_through_the_catalogs_client() {
        let dir = std::env::temp_dir().join(format!("catalogs-rollout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut plans = Plans::default();
        let release = "org.example.app/1.1.0";
        plans.releases.insert(
            release.into(),
            rollout::Plan { released: tuf::time::now(), open: 0, paused: Some("bad logs".into()) },
        );
        let (address, first) = catalog_with(&dir, Some(&mut plans));
        let mut read = open_dir(&dir.join("state"), &address, Some(&first)).unwrap();
        let newest = read.index.newest("org.example.app").cloned().unwrap();
        assert_eq!(newest.version, "1.1.0");
        let rolled = read.rollout(&newest).unwrap().unwrap();
        assert_eq!(rolled.release, release);
        assert_eq!(rolled.wave, 0);
        assert_eq!(rolled.held.as_deref(), Some("paused: bad logs"));
        // A machine that is not in wave 0 waits, and is told why; read
        // again from what is kept, it says the same.
        let lines = waiting(&newest.id, &newest.version, Some(&rolled), 700, false, false).unwrap();
        assert!(lines.iter().any(|l| l.contains("opens on day 7")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("paused: bad logs")), "{lines:?}");
        assert!(read.rollout(&newest).unwrap().is_some());
        // The version before it has no rollout: it is not the newest.
        let older = Entry { version: "1.0.0".into(), ..newest.clone() };
        assert_eq!(read.rollout(&older).unwrap(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A wheel of `project` 1.0 for any Python, in `dir/3.12/`, listed in
    /// `dir/wheels.json` as `ob wheels` lists it.
    fn wheel_into(dir: &Path, project: &str) {
        let file = format!("{project}-1.0-py3-none-any.whl");
        let metadata = format!("Name: {project}\nVersion: 1.0\nRequires-Python: >=3.12\n");
        let info = format!("{project}-1.0.dist-info/METADATA");
        let mut zip = dkv::zip::Writer::new(Vec::new());
        zip.add(&dkv::zip::Input { path: &info, executable: false, data: metadata.as_bytes() })
            .unwrap();
        let data = zip.finish().unwrap();
        std::fs::create_dir_all(dir.join("3.12")).unwrap();
        std::fs::write(dir.join("3.12").join(&file), &data).unwrap();
        let list = dir.join("wheels.json");
        let mut index: serde_json::Value = std::fs::read(&list)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_else(|| serde_json::json!({ "wheels": [] }));
        index["wheels"].as_array_mut().unwrap().push(serde_json::json!({
            "file": file, "sha256": dkv::sums::hex(&dkv::sums::sha256(&data)),
            "size": data.len(), "project": project, "version": "1.0", "python": "3.12",
            "license": "MIT", "sdist": format!("https://example.org/{project}-1.0.tar.gz"),
            "sdist_sha256": "0".repeat(64),
        }));
        std::fs::write(&list, index.to_string()).unwrap();
    }

    /// [`catalog_with`]'s catalog, with the wheels of `projects` signed
    /// into its `python` role and published; the catalog as its settings
    /// would say it.
    fn catalog_with_wheels(dir: &Path, projects: &[&str]) -> Catalog {
        let (address, first) = catalog_with(dir, None);
        let wheels = dir.join("wheels");
        for project in projects {
            wheel_into(&wheels, project);
        }
        sign_wheels(dir, &[]);
        Catalog { name: "dukovo".into(), url: address, root: first, off: false, default: true }
    }

    /// Signs the wheels in `dir/wheels` into the catalog of [`catalog_with`],
    /// less those of `remove`, and publishes it again.
    fn sign_wheels(dir: &Path, remove: &[String]) {
        use catalog_repo::keys::Signers;
        let secret = dkv::minisign::SecretKey::generate(&[11u8; 40]).unwrap();
        let mut signers = Signers::default();
        signers.add(bundle_feed::tuf_signer(&secret).unwrap());
        let repo = catalog_repo::Repo::new(&dir.join("repository"));
        let wheels = dir.join("wheels");
        let python =
            repo.python_changes(Some(&wheels), None, remove, remove.is_empty(), 30).unwrap();
        let changes = catalog_repo::Changes { python, ..catalog_repo::Changes::default() };
        let store = dir.join("store");
        repo.sign_targets(&changes, &[], &store, &signers, 30).unwrap();
        repo.publish(&store, &dir.join("site"), &signers, (30, 30)).unwrap();
    }

    fn scratch(what: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catalogs-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn page(public: &Path, project: &str) -> Option<String> {
        std::fs::read_to_string(
            public.join("dukovo/python/simple").join(project).join("index.html"),
        )
        .ok()
    }

    #[test]
    fn a_catalogs_wheels_are_written_as_the_index_pip_reads() {
        let dir = scratch("wheels");
        let catalog = catalog_with_wheels(&dir, &["markupsafe", "jinja2"]);
        let (state, public) = (dir.join("state"), dir.join("public"));
        let read = open(&catalog, &state, &public).unwrap();
        assert_eq!(read.python, Ok(Refreshed::Written(2, true)));
        let markupsafe = page(&public, "markupsafe").unwrap();
        let link = format!("{}python/markupsafe-1.0-py3-none-any.whl#sha256=", catalog.url);
        assert!(markupsafe.contains(&link), "{markupsafe}");
        assert!(markupsafe.contains("data-requires-python=\"&gt;=3.12\""), "{markupsafe}");
        let root = std::fs::read_to_string(public.join("dukovo/python/simple/index.html")).unwrap();
        assert!(root.contains("<a href=\"jinja2/\">jinja2</a>"), "{root}");
        // Read again, the same pages are left as they are.
        let read = open(&catalog, &state, &public).unwrap();
        assert_eq!(read.python, Ok(Refreshed::Written(2, false)));
        // A project taken out of the catalog leaves the index.
        sign_wheels(&dir, &["python/jinja2-1.0-py3-none-any.whl".to_string()]);
        let read = open(&catalog, &state, &public).unwrap();
        assert_eq!(read.python, Ok(Refreshed::Written(1, true)));
        assert!(page(&public, "jinja2").is_none());
        assert!(page(&public, "markupsafe").is_some());
        // Removing the catalog removes its index.
        forget(&state, &public, "dukovo");
        assert!(!public.join("dukovo").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_catalog_that_delegates_no_wheels_has_no_index() {
        let dir = scratch("no-wheels");
        let (url, root) = catalog_with(&dir, None);
        let catalog = Catalog { name: "dukovo".into(), url, root, off: false, default: true };
        let public = dir.join("public");
        let left = [("index.html".to_string(), "old".to_string())];
        python_index::write(&public.join("dukovo"), &left).unwrap();
        let read = open(&catalog, &dir.join("state"), &public).unwrap();
        assert_eq!(read.python, Ok(Refreshed::None));
        assert!(!python_index::written(&public.join("dukovo")), "a page left is taken away");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_python_role_that_fails_a_check_takes_the_index_away() {
        let dir = scratch("bad-wheels");
        let catalog = catalog_with_wheels(&dir, &["markupsafe"]);
        let (state, public) = (dir.join("state"), dir.join("public"));
        open(&catalog, &state, &public).unwrap();
        assert!(python_index::written(&public.join("dukovo")));
        // The server changes the role: its bytes are not those the
        // snapshot vouches for. The bundles are still read.
        sign_wheels(&dir, &[]);
        let served = dir.join("site/metadata/2.python.json");
        let text = std::fs::read_to_string(&served).unwrap();
        std::fs::write(&served, text.replace(">=3.12", ">=3.11")).unwrap();
        let read = open(&catalog, &state, &public).unwrap();
        assert!(read.python.is_err(), "{:?}", read.python);
        assert!(!python_index::written(&public.join("dukovo")));
        assert!(read.index.newest("org.example.app").is_some());
        // A role the server does not serve at all is refused the same way.
        std::fs::write(&served, text).unwrap();
        open(&catalog, &state, &public).unwrap();
        assert!(python_index::written(&public.join("dukovo")));
        sign_wheels(&dir, &[]);
        std::fs::remove_file(dir.join("site/metadata/3.python.json")).unwrap();
        let read = open(&catalog, &state, &public).unwrap();
        assert!(read.python.is_err(), "{:?}", read.python);
        assert!(!python_index::written(&public.join("dukovo")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_catalog_that_cannot_be_read_keeps_its_index_until_it_expires() {
        let dir = scratch("unread-wheels");
        let mut catalog = catalog_with_wheels(&dir, &["markupsafe"]);
        let (state, public) = (dir.join("state"), dir.join("public"));
        open(&catalog, &state, &public).unwrap();
        catalog.url = format!("file://{}/nowhere/", dir.display());
        assert!(open(&catalog, &state, &public).is_err());
        assert!(python_index::written(&public.join("dukovo")), "kept while it is good");
        // Once what it was written from has expired, it is taken away.
        let kept = state.join("dukovo/tuf/timestamp.json");
        let text = std::fs::read_to_string(&kept).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let expires = value["signed"]["expires"].as_str().unwrap();
        std::fs::write(&kept, text.replace(expires, "2001-01-01T00:00:00Z")).unwrap();
        assert!(open(&catalog, &state, &public).is_err());
        assert!(!python_index::written(&public.join("dukovo")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_index_is_taken_away_when_its_metadata_expires_unread() {
        let dir = scratch("expired-wheels");
        let catalog = catalog_with_wheels(&dir, &["markupsafe"]);
        let (state, public) = (dir.join("state"), dir.join("public"));
        open(&catalog, &state, &public).unwrap();
        let left = [("index.html".to_string(), "old".to_string())];
        python_index::write(&public.join("gone"), &left).unwrap();
        assert_eq!(indexed(&public), ["dukovo", "gone"]);
        // While the metadata is good the index stays; an index of a
        // catalog bundled keeps no metadata of does not.
        let now = tuf::time::now();
        drop_expired(&state, &public, now);
        assert_eq!(indexed(&public), ["dukovo"]);
        assert!(!public.join("gone").exists());
        // Once the first of it to expire has, the index goes, though the
        // catalog was not read again.
        let kept = python_index::kept_expiry(&state.join("dukovo/tuf")).unwrap();
        drop_expired(&state, &public, kept - 1);
        assert!(python_index::written(&public.join("dukovo")));
        drop_expired(&state, &public, kept);
        assert!(indexed(&public).is_empty());
        assert!(!public.join("dukovo").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_role_that_lists_a_path_it_is_not_delegated_is_refused_whole() {
        let top: Targets = serde_json::from_value(serde_json::json!({
            "targets": {},
            "delegations": { "keys": {}, "roles": [{
                "name": "python", "keyids": [], "threshold": 1, "terminating": true,
                "paths": dkv::wheels::PATHS,
            }]},
        }))
        .unwrap();
        let sha = "a".repeat(64);
        let target = |custom: serde_json::Value| serde_json::json!({ "length": 1, "hashes": { "sha256": sha }, "custom": custom });
        let custom = serde_json::json!({
            "project": "a", "version": "1.0", "tags": ["py3-none-any"]
        });
        let role = |path: &str| -> Targets {
            serde_json::from_value(serde_json::json!({ "targets": {
                "python/a-1.0-py3-none-any.whl": target(custom.clone()),
                path: target(custom.clone()),
            }}))
            .unwrap()
        };
        let good = python_index::wheels_of(&top, &role("python/sources/a-1.0.tar.gz")).unwrap();
        assert_eq!(good.len(), 1, "an sdist is not offered to pip");
        let err = python_index::wheels_of(&top, &role("bundles/a-1.0.dkv")).unwrap_err();
        assert!(err.contains("not delegated"), "{err}");
        let err =
            python_index::wheels_of(&top, &role("python/b-2.0-py3-none-any.whl")).unwrap_err();
        assert!(err.contains("project"), "{err}");
    }

    #[test]
    fn a_catalog_that_signs_no_rollouts_has_every_update_taken() {
        let dir = std::env::temp_dir().join(format!("catalogs-no-rollout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (address, first) = catalog_with(&dir, None);
        let mut read = open_dir(&dir.join("state"), &address, Some(&first)).unwrap();
        let newest = read.index.newest("org.example.app").cloned().unwrap();
        assert_eq!(read.rollout(&newest).unwrap(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn flaw(version: &str, id: &str, aliases: &[&str], severity: Severity) -> dkv::flaws::Flaw {
        dkv::flaws::Flaw {
            bundle: "org.example.app".into(),
            version: version.into(),
            id: id.into(),
            aliases: aliases.iter().map(|a| (*a).to_string()).collect(),
            component: "zlib 1.2.11".into(),
            severity,
            summary: "a flaw".into(),
            fixed: None,
        }
    }

    fn list(checked: &[&str], flaws: Vec<dkv::flaws::Flaw>) -> List {
        List {
            made: "2026-11-14T00:00:00Z".into(),
            checked: checked.iter().map(|v| ("org.example.app".to_string(), (*v).into())).collect(),
            flaws,
        }
    }

    #[test]
    fn a_version_that_ends_a_high_flaw_is_a_fix() {
        let app = "org.example.app";
        let high = flaw("1.0.0", "RUSTSEC-2026-0001", &["CVE-2026-1"], Severity::High);
        let low = flaw("1.0.0", "RUSTSEC-2026-0002", &[], Severity::Low);
        let same = flaw("1.1.0", "RUSTSEC-2026-0001", &[], Severity::High);
        let renamed = flaw("1.1.0", "GHSA-xxxx", &["CVE-2026-1"], Severity::High);
        let from = (app, "1.0.0");
        let to = (app, "1.1.0");
        // The newer version is looked at and has none of it.
        let fixed = list(&["1.0.0", "1.1.0"], vec![high.clone(), low.clone()]);
        assert!(fixes_a_flaw(Some(&fixed), from, to));
        // It still has it, by its ID or by another name of it.
        let kept = list(&["1.0.0", "1.1.0"], vec![high.clone(), same]);
        assert!(!fixes_a_flaw(Some(&kept), from, to));
        let kept = list(&["1.0.0", "1.1.0"], vec![high.clone(), renamed]);
        assert!(!fixes_a_flaw(Some(&kept), from, to));
        // Ending a low flaw alone is no fix.
        let minor = list(&["1.0.0", "1.1.0"], vec![low]);
        assert!(!fixes_a_flaw(Some(&minor), from, to));
        // A newer version the list did not look at is not known to be
        // without the flaw; a catalog with no list tells nothing.
        let unseen = list(&["1.0.0"], vec![high]);
        assert!(!fixes_a_flaw(Some(&unseen), from, to));
        assert!(!fixes_a_flaw(None, from, to));
    }

    fn at_wave(wave: u8, held: Option<&str>) -> Rollout {
        Rollout { release: "org.example.app/1.1.0".into(), wave, held: held.map(str::to_string) }
    }

    #[test]
    fn an_update_waits_for_the_wave_that_reaches_the_machine() {
        let app = "org.example.app";
        let wait = |r: Option<&Rollout>, number, canary, fixes| {
            waiting(app, "1.1.0", r, number, canary, fixes)
        };
        // A catalog that signs no rollout has every update taken at once.
        assert_eq!(wait(None, 999, false, false), None);
        // A wave that is open for the machine.
        assert_eq!(wait(Some(&at_wave(1, None)), 5, false, false), None);
        assert!(wait(Some(&at_wave(0, None)), 5, false, false).is_some(), "wave 0 is canaries");
        assert_eq!(wait(Some(&at_wave(2, None)), 99, false, false), None);
        assert_eq!(wait(Some(&at_wave(4, None)), 999, false, false), None);
        // One not open yet says on which day it opens.
        let lines = wait(Some(&at_wave(0, None)), 700, false, false).unwrap();
        assert_eq!(
            lines,
            [
                "org.example.app 1.1.0 reaches machines in waves; this machine's opens on day 7",
                "`bundle update org.example.app` takes it now",
            ]
        );
        let lines = wait(Some(&at_wave(1, None)), 50, false, false).unwrap();
        assert!(lines[0].ends_with("opens on day 3"), "{lines:?}");
        // A hold says why.
        let lines = wait(Some(&at_wave(0, Some("paused: bad logs"))), 700, false, false).unwrap();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(lines[1], "the waves are held: paused: bad logs");
        // A canary is in every wave, and a fix is held by none.
        assert_eq!(wait(Some(&at_wave(0, Some("paused: x"))), 900, true, false), None);
        assert_eq!(wait(Some(&at_wave(0, Some("paused: x"))), 900, false, true), None);
    }
}
