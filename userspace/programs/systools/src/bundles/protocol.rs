// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What bundle(1) and bundled(8) say to each other on bundled's socket
//! (ADRs 0223, 0224 and 0225). A request is one line, tab-separated; an
//! `install` request comes with the archive's descriptor (SCM_RIGHTS).
//! bundled answers with lines too: the install sheet (`sheet N` and N bytes
//! of text), a question for a yes or a no, a listed bundle, the bundle to
//! run, or the lines of an ID to choose it from (ADR 0387), what the
//! asker said of its permissions, and last `ok` or `error` with why. A `watch` connection then stays open, for the permissions
//! the person takes away while the app runs.

use std::io::{self, BufRead, Read};
use std::path::PathBuf;

use manifest::bundle::permissions::at_use;

use super::catalogs::Kind;
use super::developed::check_from;
use super::developed::folder::check_path;
use super::grants::{self, Grant, Said};
use super::history::Event;
use super::minisign::PublicKey;
use super::registry::{Place, Source};
use crate::admind::store::versions::sha256;
use dkv::develop::FromFolder;
use dkv::flaws::Severity;
use launchers::clear::{self, Clear};
use launchers::openers::{self, At};
use launchers::{adds, permitted};

/// Where bundled answers.
pub const SOCKET: &str = "/system/live/bundled/socket";
/// The longest request line, and the longest answer line.
pub const LINE_MAX: usize = 4096;
/// The longest sheet.
pub const SHEET_MAX: usize = 64 * 1024;
/// The most characters of the reason kept with a hold.
pub const WHY_MAX: usize = 200;
/// What an answer says between what was done and the reason kept with it.
pub const REASON_KEPT: &str = "; the reason kept with it: ";

/// Whether `text` can be the reason kept with a hold: one line of 1 to
/// [`WHY_MAX`] characters, with no control character (a tab would break
/// the history's fields and a request's).
#[must_use]
pub fn why_ok(text: &str) -> bool {
    (1..=WHY_MAX).contains(&text.chars().count()) && !text.chars().any(char::is_control)
}

/// What bundle asks bundled. The `id` of a request that a person makes
/// of a bundle (`info`, `remove`, `run`, `grant`, `revoke`, `update`,
/// `rollback`, `forget`, `hold`, `tonight`, `history`, and `get` and
/// `sheet` of a catalog's) is a word that names it: its full ID, its
/// folder's name or a command (ADR 0931), which bundled turns into its
/// full ID. Those that programs make (`ask`, `watch`, `folders`) take
/// full IDs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Installs the archive sent with the request, for everyone or for the
    /// asker; with `yes`, without asking after the sheet. With `facts` its
    /// facts come before the question as one JSON document, for a program
    /// that shows the sheet its own way. With `sha256`, only the file that
    /// has it is installed: the one that somebody saw the sheet of.
    Install { everyone: bool, yes: bool, facts: bool, sha256: Option<String> },
    /// Lists the bundles the asker can run.
    List,
    /// Shows an installed bundle's sheet, or, with `json`, says its facts
    /// as one JSON document (ADR 0541).
    Info { id: String, json: bool },
    /// Removes a bundle, for everyone or the asker's; with `purge`, the
    /// asker's data of it too.
    Remove { id: String, everyone: bool, purge: bool },
    /// Keeps the asker's developer key.
    DeveloperKey { key: PublicKey },
    /// Finds the bundle to run, of the asker's or everyone's.
    Run { find: Find },
    /// Asks the person, through the trusted prompt, whether app `id`,
    /// whose signed list's SHA-256 is `list`, may have `permission`, as
    /// its manifest asks for it (ADR 0224).
    Ask { id: String, permission: String, list: String },
    /// Gives app `id` `permission`, with `words`, or as it asks for it
    /// with none, after the trusted prompt's yes.
    Grant { id: String, permission: String, words: Vec<String> },
    /// Says what the question whether app `id` may have `permission` tells
    /// the account `uid` in the web console, as one JSON document
    /// (ADR 1430): root's, for authd.
    PermissionWords { uid: u32, id: String, permission: String },
    /// Keeps the yes of the account `uid` to that question, for the version
    /// whose signed list's SHA-256 is `list`: root's, and only from the
    /// process authd started for a yes that a person proved.
    PermissionGive { uid: u32, id: String, permission: String, list: String },
    /// Takes `permission` away from app `id`, at once.
    Revoke { id: String, permission: String },
    /// Keeps the connection, to say each permission the person takes
    /// away from app `id` while it runs.
    Watch { id: String },
    /// Installs the newest version of `id` a catalog lists, from
    /// `catalog` or the first that lists it (ADR 0383), as `Install`; with
    /// `sha256`, only a file that has it, and otherwise nothing is
    /// fetched or unpacked.
    Get { id: String, catalog: Option<String>, everyone: bool, yes: bool, sha256: Option<String> },
    /// Lists the bundles the catalogs list whose ID or name holds every
    /// one of `words`; with `json`, as one JSON document of the bundles of
    /// the catalogs read now and of the catalogs that could not be, and
    /// then `words` may be none, for every bundle.
    Search { words: Vec<String>, json: bool },
    /// Fetches the newest version of `id` from `from`, or the first
    /// catalog that lists it, checks it as an install does, and says its
    /// sheet, and then its facts as one JSON document; installs nothing.
    Sheet { id: String, from: Option<String> },
    /// Lists the catalogs.
    Catalogs,
    /// Adds catalog `name` at `url`, with the root sent with the request:
    /// an administrator's.
    CatalogAdd { name: String, url: String },
    /// Removes catalog `name`, or turns off one the system comes with:
    /// an administrator's.
    CatalogRemove { name: String },
    /// Updates the bundles `ids`, or every one, of the asker's or
    /// everyone's (ADR 0384); with `check`, only says which would update;
    /// with `yes`, without asking about one that asks for more. `unasked` is
    /// updated(8)'s, which does it each day by itself: the servers that are
    /// read for it are noted for the person.
    Update { ids: Vec<String>, everyone: bool, check: bool, yes: bool, unasked: bool },
    /// Goes back to the version bundle `id` replaced.
    Rollback { id: String, everyone: bool },
    /// Forgets the publisher's key and the catalog the ID `id` is bound to,
    /// for everyone or the asker, where no bundle of it is installed (ADR
    /// 0925).
    Forget { id: String, everyone: bool },
    /// Holds bundle `id` at its version, or lets it go; a hold may keep
    /// the reason `why`, which [`why_ok`] accepts. `by` is the person who
    /// asked, which root may say for the person it runs for (the web
    /// console runs `bundle hold` elevated); bundled takes anyone else as
    /// themselves.
    Hold { id: String, everyone: bool, on: bool, by: u32, why: Option<String> },
    /// Has the updates of `ids`, or of every app that has one when there
    /// is none, installed in tonight's window and not now (`on`), or takes
    /// the apps off it (ADR 0565). `by` is the user who asked, which
    /// `elevate` knows and the connection does not say. An administrator's.
    Tonight { ids: Vec<String>, on: bool, yes: bool, by: u32 },
    /// Turns updating by themselves on or off, for the asker's bundles or
    /// everyone's.
    Automatic { everyone: bool, on: bool },
    /// Whether everyone's bundles update by themselves: `on` or `off`,
    /// which anyone may ask, since bundled's state is root's to read.
    AutomaticForEveryone,
    /// What bundled did to the asker's bundles and everyone's, or to `id`.
    History { id: Option<String> },
    /// The lines of `name`, an ID or a command one of its lines adds,
    /// installed for the asker or for everyone (ADR 0387).
    Lines { name: String },
    /// Makes `line` the default line of `name`'s ID, the asker's or
    /// everyone's, or forgets it with none.
    Default { name: String, line: Option<String>, everyone: bool },
    /// Links the commands of the asker's add-ons anew: their own, or
    /// everyone's for an administrator (ADR 0388).
    AddOns,
    /// The folder names of the apps `ids`, at most [`FOLDERS_MAX`], that
    /// are installed for the asker or for everyone (ADR 0930): what an
    /// app given other apps' data finds their folders by.
    Folders { ids: Vec<String> },
    /// Forgets every grant held for the account `uid`, in memory and on
    /// disk: root's, which authd asks as it erases the guest (ADR 1126).
    ForgetPerson { uid: u32 },
    /// authd starts app `id` for the account `uid`, `how` (ADR 1098): root's
    /// alone. It comes with the tree as that account sees it, which passes
    /// every folder, so that bundled opens the folders it gives the run as
    /// the person's (ADR 1099). bundled answers as it does `run`, and the
    /// connection stays, as a `watch` one does. authd gives it to the app's
    /// runner, and bundled takes the word of whoever holds it for that one
    /// run: the runner asks for its app's data once ([`data_line`]), then
    /// says which process is the app ([`started_line`]) before it runs.
    /// `by` is the process that asked, if one did: the person is asked of
    /// this run's arguments for it alone ([`Request::Asked`]).
    Started { id: String, uid: u32, how: Started, by: Option<u64> },
    /// authd starts a runner that gives the data of app `id` to one command
    /// of the account `uid`'s, for the process `by` (ADR 1099): root's
    /// alone, with the tree as `Started` has it. The runner says what the
    /// command is ([`DataAsk`]) on the connection, and is given the folder
    /// there, once the person said yes.
    ///
    /// [`DataAsk`]: super::data_ask::DataAsk
    Lend { id: String, uid: u32, by: u64 },
    /// The home of the account `uid` is there now, as its person signs in:
    /// root's alone, which authd says and waits for no answer to. bundled
    /// moves the apps' data it holds to where that is kept (ADR 1099).
    Home { uid: u32 },
    /// Has the rest of this connection speak for the account `uid`: root's
    /// alone, which authd opens for the service that answers AI clients on
    /// a person's desktop. Only `RunOf`, `Reach`, `Apps`, `Openers`,
    /// `Wish`, `Asked` and `Allow` come after it.
    Account { uid: u32 },
    /// Which app the process is, if it is one that bundled knows as an
    /// app's first, of a run of the account's.
    RunOf { process: u64 },
    /// A connection to the socket on which app `id` of the account's, which
    /// runs, takes what other programs hand it ([`app_socket`]), or to the
    /// program of the system of that ID, which makes it itself
    /// ([`Request::TakesCalls`]).
    Reach { id: String },
    /// The process that asks is the program `id` of the system, was reached
    /// for, and has this connection be the one that AI clients call it on
    /// (ADR 1266). bundled looks at who it is, and answers `ok` before it
    /// hands the connection on.
    TakesCalls { id: String },
    /// Which apps the account can run: a
    /// line for each ([`Answer::App`]), then [`Answer::End`].
    Apps,
    /// Has the rest of this connection be the link on which windowd(8) hears
    /// what the person's apps may while they run, and says what the person
    /// answered (ADR 1270). bundled looks at who connects.
    Permissions,
    /// Which apps open a kind of files or links, `of` being the kind and
    /// the file's name if it is known, or with none each kind that some app
    /// opens (ADR 0760): answered as the launchers crate writes it.
    Openers { of: Option<(String, Option<String>)>, at: At },
    /// The lines that the apps of the asker add to the menu of files, by the
    /// kinds of the files (ADR 1291), in the first of these languages that has
    /// each: answered as [`Request::Openers`] is.
    FileLines { languages: Vec<String> },
    /// Has the app `launcher` open `kinds` by itself, or with none takes back
    /// what was chosen for them, for the asker or everyone.
    Choose { kinds: Vec<String>, launcher: Option<String>, everyone: bool },
    /// The app whose first process this is would open its kinds by itself:
    /// the person is asked once, after the answer that they will be.
    Wish { process: u64 },
    /// The launchers of the account `uid`, its own bundles' and
    /// everyone's, as the launchers crate writes them (ADR 1203); with
    /// `follow`, again each time they change. An account's are its own
    /// and root's to ask for.
    Launchers { uid: u32, follow: bool },
    /// A read-only descriptor to the icon `file` of the launcher `id`,
    /// sent with the answer.
    LauncherIcon { id: String, file: String },
    /// Keeps the launcher `id`, which an app of the asker's wants and they
    /// agreed to (ADR 1408), called `name` and with the words `summary`. Its
    /// picture, a PNG, is sent with the request, open to read. One that the
    /// app added before is changed.
    LauncherAdd { id: String, name: String, summary: String },
    /// Removes the launcher `id` that an app of the asker's added. The list
    /// of launchers says so until the app was told.
    LauncherRemove { id: String },
    /// Says that the app was told that its launcher `id` is gone.
    LauncherTold { id: String },
    /// What the run that waits as `number` for the person's answer asks of
    /// an app's data ([`Asker::line`]).
    ///
    /// [`Asker::line`]: super::data_ask::Asker::line
    Asked { number: u64 },
    /// The person allowed what the run that waits as `number` asks, which
    /// goes on: once, as no other run has that number.
    Allow { number: u64 },
    /// Runs the app in the folder at `path`, which the asker opened and sends
    /// with the request, from that folder (ADR 1244): bundled checks it and
    /// answers with the ID that runs it ([`Answer::Developed`]). Its ID has
    /// the ending of `what`; with none it is the one of its manifest, on a
    /// test machine alone. With `fresh`, its data is removed first. A package
    /// of somebody else always begins with no data and no permission allowed.
    Develop { path: String, what: Option<FromFolder>, fresh: bool },
    /// Lists the keys that may sign the folder of an app the asker runs (ADR
    /// 1252): a [`Answer::DevelopKey`] for each.
    DevelopKeys,
    /// Has `key`, of the computer `from`, sign the folders of apps that the
    /// asker runs.
    DevelopKeyAdd { key: PublicKey, from: String },
    /// Forgets an added key.
    DevelopKeyRemove { key: PublicKey },
    /// Whether people run apps from their folders on this computer. An
    /// administrator's.
    DevelopAllow { on: bool },
    /// What each app the asker runs adds to the system, or the app `id`
    /// with what its settings are: the launchers crate says how
    /// ([`launchers::adds`]).
    Adds { id: Option<String> },
    /// The app `id` as [`Request::Adds`] has it, and again each time that it is
    /// another, which Settings alone asks for.
    AddsFollowed { id: String },
    /// Writes the setting `key` of `model` of the app `id`, which Settings
    /// alone asks for. `value` is held to the row of the app's manifest.
    SetSetting { id: String, model: String, key: String, value: String },
    /// Has an app run the command of a button on a page of its settings, which
    /// Settings alone asks for, after a press that the window server knows of.
    PressButton(adds::Pressed),
    /// What each app the asker runs may do, and with `follow` again each time
    /// that it is another ([`launchers::permitted`]). Settings alone asks for it
    /// and for the three that follow.
    Permitted { follow: bool },
    /// Gives an app back what the person had refused it, after a press that the
    /// window server knows of.
    GivePermission(permitted::Give),
    /// Closes an app and deletes the files that it keeps for the asker, for
    /// Settings alone.
    ClearData(Clear),
    /// Takes a permission back from an app, or from each that has it.
    TakePermission(permitted::Take),
    /// Whether an app that nobody opens loses what it was allowed, with the
    /// serial of the person's press.
    TakeBackIdle { on: bool, serial: u32 },
}

/// How an app that authd starts came to be started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Started {
    /// A program of the person's asked for it, as `bundle run` does.
    Asked,
    /// Their desktop started it, with no program of theirs between.
    Launched,
}

impl Started {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Started::Asked => "asked",
            Started::Launched => "launched",
        }
    }

    pub(crate) fn from_word(word: &str) -> Result<Started, String> {
        match word {
            "asked" => Ok(Started::Asked),
            "launched" => Ok(Started::Launched),
            _ => Err(format!("{word:?} is neither asked nor launched")),
        }
    }
}

/// The longest ID that names its app's socket itself.
const SOCKET_ID_MOST: usize = 64;

/// The socket in an app's own `/tmp` on which the app `id` takes what
/// other programs hand it, which it knows as
/// `$XDG_RUNTIME_DIR/dukui/ID.sock`, as a DukUI app makes it: a long ID is
/// there by the first 32 digits of its SHA-256. Two lines of an app name it
/// alike, each in its own `/tmp`, and so does an app that runs from a
/// folder, which knows itself by its manifest's ID. Only what runs in the
/// app's sandbox can listen there.
#[must_use]
pub fn app_socket(id: &str) -> PathBuf {
    let base = id.split_once('@').map_or(id, |(base, _)| base);
    let base = FromFolder::split(base).map_or(base, |(released, _)| released);
    let name = match base.len() {
        ..=SOCKET_ID_MOST => base.to_owned(),
        _ => sha256(base.as_bytes())[..32].to_owned(),
    };
    PathBuf::from(format!("runtime/dukui/{name}.sock"))
}

/// The most that a runner says on the run's connection once it has its data:
/// a [`started_line`] and [`ENDED_LINE`].
pub const RUNNER_MAX: usize = 64;

/// What it says once it waited for the app's first process: the number is no
/// longer the app's, and another process may have it. The run goes on for as
/// long as what the app left running does.
pub const ENDED_LINE: &str = "ended\n";

/// What an app's runner says on the run's connection before the app runs:
/// that process `process` is the app.
#[must_use]
pub fn started_line(process: u64) -> String {
    format!("started\t{process}\n")
}

/// The process of a [`started_line`].
#[must_use]
pub fn started_process(line: &[u8]) -> Option<u64> {
    let line = std::str::from_utf8(line).ok()?.strip_suffix('\n')?;
    line.strip_prefix("started\t")?.parse().ok()
}

/// The most apps one `folders` request names, and the most other apps
/// whose data a run is given.
pub const FOLDERS_MAX: usize = 64;

/// The longest line in which a runner asks for its app's data
/// ([`data_line`]): [`FOLDERS_MAX`] full IDs, of 255 bytes and a line's
/// each, and the word before them.
pub const DATA_LINE_MAX: usize = FOLDERS_MAX * 320 + 16;

/// What an app's runner asks on the run's connection, once, before the app
/// runs (ADR 1099): the folder of the app's data, and those of the apps
/// `others`, at most [`FOLDERS_MAX`], whose data the person lets it read.
/// bundled answers with what is to be said of the data (`note`), a
/// `folder` line for each folder, the app's own first, whose descriptors
/// come in that order, and `ok`.
#[must_use]
pub fn data_line(others: &[String]) -> String {
    let mut line = "data".to_string();
    for id in others {
        line += &format!("\t{id}");
    }
    line + "\n"
}

/// The other apps of a [`data_line`], which is `line` without its newline.
///
/// # Errors
///
/// When it is another line, or names more apps than one may or what is no
/// app.
pub fn data_others(line: &str) -> Result<Vec<String>, String> {
    let mut words = line.split('\t');
    if words.next() != Some("data") {
        return Err("a run asks for its data first".into());
    }
    let others: Vec<String> = words.map(checked_id).collect::<Result<_, _>>()?;
    if others.len() > FOLDERS_MAX {
        return Err(format!("a run is given the data of at most {FOLDERS_MAX} other apps"));
    }
    Ok(others)
}

/// Which bundle `run` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Find {
    /// The bundle of this ID, or of this folder's name, or of this
    /// command (ADR 0931).
    Id(String),
    /// The bundle that adds this command.
    Command(String),
}

fn whose(everyone: bool) -> &'static str {
    if everyone { "everyone" } else { "me" }
}

/// The number of a process, or of a run that waits.
fn checked_number(number: &str) -> Result<u64, String> {
    number.parse().map_err(|_| format!("{number:?} is no number"))
}

/// An ID, or a full ID with its line (ADR 0387).
fn checked_id(id: &str) -> Result<String, String> {
    manifest::bundle::check_full_id(id).map_err(|why| format!("{id:?}: {why}"))?;
    Ok(id.into())
}

fn checked_uid(uid: &str) -> Result<u32, String> {
    uid.parse().map_err(|_| format!("{uid:?} is no account's number"))
}

fn checked_at(at: &str) -> Result<At, String> {
    At::from_word(at).ok_or_else(|| format!("{at:?} is neither desktop nor console"))
}

/// Checks a word that names a bundle (ADR 0931): a full ID, an app's
/// folder name (`notes-2`, `node@24`), or a command's name. Which bundle
/// it names is bundled's to find.
///
/// # Errors
///
/// When `word` is none of these.
pub fn check_bundle_word(word: &str) -> Result<(), String> {
    if manifest::bundle::check_full_id(word).is_ok()
        || super::names::check_folder(word).is_ok()
        || manifest::bundle::check_command_name(word).is_ok()
    {
        return Ok(());
    }
    Err(format!("{word:?} is neither a bundle's ID nor its folder's name nor a command"))
}

/// A word that names a bundle ([`check_bundle_word`]).
fn checked_bundle(word: &str) -> Result<String, String> {
    check_bundle_word(word)?;
    Ok(word.into())
}

/// The name of an app's folder: its full ID, from before names, or its
/// folder name (ADR 0930).
fn checked_folder(name: &str) -> Result<String, String> {
    if manifest::bundle::check_full_id(name).is_ok() {
        return Ok(name.into());
    }
    super::names::check_folder(name)?;
    Ok(name.into())
}

/// The path of a folder an app runs from (ADR 1244).
fn checked_developed(path: &str) -> Result<String, String> {
    check_path(path)?;
    Ok(path.into())
}

/// An ID or a command's name, as `bundle default` takes them.
fn checked_name(name: &str) -> Result<String, String> {
    if manifest::bundle::check_id(name).is_ok() {
        return Ok(name.into());
    }
    manifest::bundle::check_command_name(name).map_err(|why| format!("{name:?}: {why}"))?;
    Ok(name.into())
}

fn checked_line(line: &str) -> Result<String, String> {
    manifest::bundle::check_version_line(line).map_err(|why| format!("{line:?}: {why}"))?;
    Ok(line.into())
}

fn checked_catalog(name: &str) -> Result<String, String> {
    super::catalogs::check_name(name)?;
    Ok(name.into())
}

/// A word to search for: printable, without tabs.
fn checked_word(word: &str) -> Result<String, String> {
    if word.is_empty() || word.chars().any(char::is_control) {
        return Err(format!("{word:?} is no word to search for"));
    }
    Ok(word.into())
}

fn checked_permission(name: &str) -> Result<String, String> {
    manifest::bundle::permissions::find(name)
        .map(|p| p.name.to_string())
        .ok_or_else(|| format!("{name:?} is no permission of the list"))
}

/// A file's SHA-256, as 64 hex digits, kept in lowercase.
fn checked_sha256(hex: &str) -> Result<String, String> {
    let ok = hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| hex.to_ascii_lowercase()).ok_or_else(|| "not a SHA-256 of 64 hex digits".into())
}

/// A list's SHA-256, as 64 hex digits, in lowercase.
fn checked_list(list: &str) -> Result<String, String> {
    checked_sha256(list).map_err(|_| "not a list's SHA-256".into())
}

/// Words, separated by commas, `-` for none.
fn word_list(words: &[String]) -> String {
    if words.is_empty() { "-".into() } else { words.join(",") }
}

/// Words a request or an answer carries: each of a permission's words
/// as [`grants::check_word`] takes them.
fn read_words(permission: &str, field: &str) -> Result<Vec<String>, String> {
    if field == "-" {
        return Ok(Vec::new());
    }
    let found = manifest::bundle::permissions::find(permission)
        .ok_or_else(|| format!("{permission:?} is no permission of the list"))?;
    let words: Vec<String> = field.split(',').map(String::from).collect();
    for word in &words {
        grants::check_word(found, word)?;
    }
    Ok(words)
}

impl Request {
    /// The request's line, with its newline.
    pub fn line(&self) -> String {
        match self {
            Request::Install { everyone, yes, facts, sha256 } => {
                let asks = if *yes { "yes" } else { "ask" };
                let facts = if *facts { "\tfacts" } else { "" };
                let only = sha256.as_ref().map_or_else(String::new, |hex| format!("\t{hex}"));
                format!("install\t{}\t{asks}{facts}{only}\n", whose(*everyone))
            }
            Request::List => "list\n".into(),
            Request::Info { id, json: false } => format!("info\t{id}\n"),
            Request::Info { id, json: true } => format!("info\t{id}\tjson\n"),
            Request::Remove { id, everyone, purge } => {
                let data = if *purge { "purge" } else { "keep-data" };
                format!("remove\t{id}\t{}\t{data}\n", whose(*everyone))
            }
            Request::DeveloperKey { key } => format!("developer-key\t{}\n", key.encoded()),
            Request::Run { find: Find::Id(id) } => format!("run\tid\t{id}\n"),
            Request::Run { find: Find::Command(name) } => format!("run\tcommand\t{name}\n"),
            Request::Ask { id, permission, list } => format!("ask\t{id}\t{permission}\t{list}\n"),
            Request::Grant { id, permission, words } => {
                format!("grant\t{id}\t{permission}\t{}\n", word_list(words))
            }
            Request::PermissionWords { uid, id, permission } => {
                format!("permission-words\t{uid}\t{id}\t{permission}\n")
            }
            Request::PermissionGive { uid, id, permission, list } => {
                format!("permission-give\t{uid}\t{id}\t{permission}\t{list}\n")
            }
            Request::Revoke { id, permission } => format!("revoke\t{id}\t{permission}\n"),
            Request::Watch { id } => format!("watch\t{id}\n"),
            Request::Get { id, catalog, everyone, yes, sha256 } => format!(
                "get\t{id}\t{}\t{}\t{}{}\n",
                catalog.as_deref().unwrap_or("-"),
                whose(*everyone),
                if *yes { "yes" } else { "ask" },
                // An older bundled reads no more than the four words.
                sha256.as_ref().map_or_else(String::new, |hex| format!("\t{hex}"))
            ),
            Request::Search { words, json: false } => format!("search\t{}\n", words.join("\t")),
            Request::Search { words, json: true } => {
                let mut line = "search-json".to_string();
                for word in words {
                    line += &format!("\t{word}");
                }
                line + "\n"
            }
            Request::Sheet { id, from } => {
                format!("sheet\t{id}\t{}\n", from.as_deref().unwrap_or("-"))
            }
            Request::Catalogs => "catalogs\n".into(),
            Request::CatalogAdd { name, url } => format!("catalog-add\t{name}\t{url}\n"),
            Request::CatalogRemove { name } => format!("catalog-remove\t{name}\n"),
            Request::Update { ids, everyone, check, yes, unasked } => {
                let mut line = format!(
                    "update\t{}\t{}\t{}\t{}",
                    whose(*everyone),
                    if *check { "check" } else { "apply" },
                    if *yes { "yes" } else { "ask" },
                    if *unasked { "unasked" } else { "asked" }
                );
                for id in ids {
                    line += &format!("\t{id}");
                }
                line + "\n"
            }
            Request::Rollback { id, everyone } => format!("rollback\t{id}\t{}\n", whose(*everyone)),
            Request::Forget { id, everyone } => format!("forget\t{id}\t{}\n", whose(*everyone)),
            Request::Hold { id, everyone, on, by, why } => format!(
                "hold\t{id}\t{}\t{}\t{by}{}\n",
                whose(*everyone),
                if *on { "on" } else { "off" },
                why.as_ref().map_or_else(String::new, |why| format!("\t{why}"))
            ),
            Request::Tonight { ids, on, yes, by } => {
                let mut line = format!(
                    "tonight\t{}\t{}\t{by}",
                    if *on { "on" } else { "off" },
                    if *yes { "yes" } else { "ask" }
                );
                for id in ids {
                    line += &format!("\t{id}");
                }
                line + "\n"
            }
            Request::Automatic { everyone, on } => {
                format!("automatic\t{}\t{}\n", whose(*everyone), if *on { "on" } else { "off" })
            }
            Request::AutomaticForEveryone => "automatic\n".into(),
            Request::History { id } => format!("history\t{}\n", id.as_deref().unwrap_or("-")),
            Request::Lines { name } => format!("lines\t{name}\n"),
            Request::Default { name, line, everyone } => format!(
                "default\t{name}\t{}\t{}\n",
                line.as_deref().unwrap_or("-"),
                whose(*everyone)
            ),
            Request::AddOns => "add-ons\n".into(),
            Request::Folders { ids } => {
                let mut line = "folders".to_string();
                for id in ids {
                    line += &format!("\t{id}");
                }
                line + "\n"
            }
            Request::ForgetPerson { uid } => format!("forget-person\t{uid}\n"),
            Request::Started { id, uid, how, by } => {
                let by = by.map_or_else(|| "-".into(), |by| by.to_string());
                format!("started\t{id}\t{uid}\t{}\t{by}\n", how.word())
            }
            Request::Lend { id, uid, by } => format!("lend\t{id}\t{uid}\t{by}\n"),
            Request::Asked { number } => format!("asked\t{number}\n"),
            Request::Allow { number } => format!("allow\t{number}\n"),
            Request::Home { uid } => format!("home\t{uid}\n"),
            Request::Account { uid } => format!("account\t{uid}\n"),
            Request::RunOf { process } => format!("run-of\t{process}\n"),
            Request::Reach { id } => format!("reach\t{id}\n"),
            Request::TakesCalls { id } => format!("takes-calls\t{id}\n"),
            Request::Apps => "apps\n".into(),
            Request::Permissions => format!("{}\n", at_use::LINK),
            Request::Openers { of: Some((kind, name)), at } => {
                openers::request(kind, name.as_deref(), *at)
            }
            Request::Openers { of: None, at } => openers::all_request(*at),
            Request::FileLines { languages } => {
                openers::lines_request(&languages.iter().map(String::as_str).collect::<Vec<_>>())
            }
            Request::Choose { kinds, launcher, everyone } => {
                openers::choose_request(kinds, launcher.as_deref(), *everyone)
            }
            Request::Wish { process } => format!("wish\t{process}\n"),
            Request::Develop { path, what, fresh } => format!(
                "develop\t{}\t{}\t{path}\n",
                match what {
                    None => "release",
                    Some(FromFolder::Build) => "dev",
                    Some(FromFolder::Package) => "package",
                },
                if *fresh { "fresh" } else { "keep" }
            ),
            Request::DevelopKeys => "develop-keys\n".into(),
            Request::DevelopKeyAdd { key, from } => {
                format!("develop-key-add\t{}\t{from}\n", key.encoded())
            }
            Request::DevelopKeyRemove { key } => {
                format!("develop-key-remove\t{}\n", key.encoded())
            }
            Request::DevelopAllow { on } => {
                format!("develop-allow\t{}\n", if *on { "on" } else { "off" })
            }
            Request::Adds { id } => adds::request(id.as_deref()),
            Request::AddsFollowed { id } => adds::follow_request(id),
            Request::PressButton(pressed) => adds::press_request(pressed),
            Request::ClearData(clear) => clear.request(),
            Request::Permitted { follow } => permitted::request(*follow),
            Request::GivePermission(give) => give.request(),
            Request::TakePermission(take) => take.request(),
            Request::TakeBackIdle { on, serial } => permitted::idle_request(*on, *serial),
            Request::SetSetting { id, model, key, value } => {
                format!("{}\t{id}\t{model}\t{key}\t{value}\n", adds::SET)
            }
            Request::Launchers { uid, follow } => launchers::request(*uid, *follow),
            Request::LauncherIcon { id, file } => launchers::icon_request(id, file),
            Request::LauncherAdd { id, name, summary } => launchers::add_request(id, name, summary),
            Request::LauncherRemove { id } => launchers::remove_request(id),
            Request::LauncherTold { id } => launchers::told_request(id),
        }
    }

    /// Reads a request's line, without its newline.
    pub fn read(line: &str) -> Result<Request, String> {
        let words: Vec<&str> = line.split('\t').collect();
        let everyone = |word: &str| match word {
            "everyone" => Ok(true),
            "me" => Ok(false),
            _ => Err(format!("{word:?} is neither everyone nor me")),
        };
        let yes = |word: &str| match word {
            "yes" => Ok(true),
            "ask" => Ok(false),
            _ => Err(format!("{word:?} is neither yes nor ask")),
        };
        let on = |word: &str| match word {
            "on" => Ok(true),
            "off" => Ok(false),
            _ => Err(format!("{word:?} is neither on nor off")),
        };
        let kinds = |of: &[&str]| {
            if !(1..=openers::CHOSEN_MAX).contains(&of.len()) {
                return Err(format!("{} kinds are not 1 to {}", of.len(), openers::CHOSEN_MAX));
            }
            let checked = |kind: &&str| openers::check_kind(kind).map(|()| (*kind).to_owned());
            of.iter().map(checked).collect::<Result<Vec<_>, _>>()
        };
        match words.as_slice() {
            ["install", place, answer, rest @ ..] => {
                let facts = rest.first() == Some(&"facts");
                let sha256 = match &rest[usize::from(facts)..] {
                    [] => None,
                    [hex] => Some(checked_sha256(hex)?),
                    _ => return Err("an install names one file".into()),
                };
                let (everyone, yes) = (everyone(place)?, yes(answer)?);
                Ok(Request::Install { everyone, yes, facts, sha256 })
            }
            ["get", id, catalog, place, answer, rest @ ..] if rest.len() <= 1 => Ok(Request::Get {
                id: checked_bundle(id)?,
                catalog: if *catalog == "-" { None } else { Some(checked_catalog(catalog)?) },
                everyone: everyone(place)?,
                yes: yes(answer)?,
                sha256: rest.first().map(|hex| checked_sha256(hex)).transpose()?,
            }),
            ["search", words @ ..] if !words.is_empty() => Ok(Request::Search {
                words: words.iter().map(|w| checked_word(w)).collect::<Result<_, _>>()?,
                json: false,
            }),
            ["search-json", words @ ..] => Ok(Request::Search {
                words: words.iter().map(|w| checked_word(w)).collect::<Result<_, _>>()?,
                json: true,
            }),
            ["sheet", id, from] => Ok(Request::Sheet {
                id: checked_bundle(id)?,
                from: if *from == "-" { None } else { Some(checked_catalog(from)?) },
            }),
            ["catalogs"] => Ok(Request::Catalogs),
            ["add-ons"] => Ok(Request::AddOns),
            [adds::ASK] => Ok(Request::Adds { id: None }),
            [adds::ASK, id] => Ok(Request::Adds { id: Some(checked_id(id)?) }),
            [adds::ASK, id, "follow"] => Ok(Request::AddsFollowed { id: checked_id(id)? }),
            [adds::SET, words @ ..] => {
                let [id, model, key, value] = adds::set_words(words)?.map(str::to_owned);
                Ok(Request::SetSetting { id, model, key, value })
            }
            [adds::PRESS, words @ ..] => Ok(Request::PressButton(adds::press_words(words)?)),
            [permitted::ASK] => Ok(Request::Permitted { follow: false }),
            [permitted::ASK, "follow"] => Ok(Request::Permitted { follow: true }),
            [clear::CLEAR, words @ ..] => Ok(Request::ClearData(Clear::read(words)?)),
            [permitted::GIVE, words @ ..] => {
                Ok(Request::GivePermission(permitted::Give::read(words)?))
            }
            [permitted::TAKE, words @ ..] => {
                Ok(Request::TakePermission(permitted::Take::read(words)?))
            }
            [permitted::IDLE, words @ ..] => {
                let (on, serial) = permitted::idle_words(words)?;
                Ok(Request::TakeBackIdle { on, serial })
            }
            ["lines", name] => Ok(Request::Lines { name: checked_name(name)? }),
            ["default", name, line, place] => Ok(Request::Default {
                name: checked_name(name)?,
                line: if *line == "-" { None } else { Some(checked_line(line)?) },
                everyone: everyone(place)?,
            }),
            ["catalog-add", name, url] => Ok(Request::CatalogAdd {
                name: checked_catalog(name)?,
                url: super::catalogs::check_url(url)?,
            }),
            ["catalog-remove", name] => Ok(Request::CatalogRemove { name: checked_catalog(name)? }),
            ["update", place, mode, answer, by, ids @ ..] => Ok(Request::Update {
                ids: ids.iter().map(|id| checked_bundle(id)).collect::<Result<_, _>>()?,
                everyone: everyone(place)?,
                check: match *mode {
                    "check" => true,
                    "apply" => false,
                    _ => return Err(format!("{mode:?} is neither check nor apply")),
                },
                yes: yes(answer)?,
                unasked: match *by {
                    "unasked" => true,
                    "asked" => false,
                    _ => return Err(format!("{by:?} is neither asked nor unasked")),
                },
            }),
            ["rollback", id, place] => {
                Ok(Request::Rollback { id: checked_bundle(id)?, everyone: everyone(place)? })
            }
            ["forget", id, place] => {
                Ok(Request::Forget { id: checked_bundle(id)?, everyone: everyone(place)? })
            }
            ["hold", id, place, state, by, rest @ ..] => Ok(Request::Hold {
                id: checked_bundle(id)?,
                everyone: everyone(place)?,
                on: on(state)?,
                by: by.parse().map_err(|_| "who asked is not a user ID".to_string())?,
                why: match rest {
                    [] => None,
                    [why] if why_ok(why) => Some((*why).into()),
                    _ => return Err("the reason is not one line of 1 to 200 characters".into()),
                },
            }),
            ["tonight", state, answer, by, ids @ ..] => Ok(Request::Tonight {
                ids: ids.iter().map(|id| checked_bundle(id)).collect::<Result<_, _>>()?,
                on: on(state)?,
                yes: yes(answer)?,
                by: by.parse().map_err(|_| "who asked is not a user ID".to_string())?,
            }),
            ["automatic", place, state] => {
                Ok(Request::Automatic { everyone: everyone(place)?, on: on(state)? })
            }
            ["automatic"] => Ok(Request::AutomaticForEveryone),
            ["history", id] => Ok(Request::History {
                id: if *id == "-" { None } else { Some(checked_bundle(id)?) },
            }),
            ["list"] => Ok(Request::List),
            ["info", id] => Ok(Request::Info { id: checked_bundle(id)?, json: false }),
            ["info", id, "json"] => Ok(Request::Info { id: checked_bundle(id)?, json: true }),
            ["remove", id, place, data] => {
                let purge = match *data {
                    "purge" => true,
                    "keep-data" => false,
                    _ => return Err(format!("{data:?} is neither purge nor keep-data")),
                };
                Ok(Request::Remove { id: checked_bundle(id)?, everyone: everyone(place)?, purge })
            }
            ["developer-key", key] => Ok(Request::DeveloperKey { key: PublicKey::decode(key)? }),
            ["run", "id", id] => Ok(Request::Run { find: Find::Id(checked_bundle(id)?) }),
            ["run", "command", name] => {
                manifest::bundle::check_command_name(name)?;
                Ok(Request::Run { find: Find::Command((*name).into()) })
            }
            ["ask", id, permission, list] => Ok(Request::Ask {
                id: checked_id(id)?,
                permission: checked_permission(permission)?,
                list: checked_list(list)?,
            }),
            ["grant", id, permission, words] => {
                let permission = checked_permission(permission)?;
                let words = read_words(&permission, words)?;
                Ok(Request::Grant { id: checked_bundle(id)?, permission, words })
            }
            ["permission-words", uid, id, permission] => Ok(Request::PermissionWords {
                uid: checked_uid(uid)?,
                id: checked_id(id)?,
                permission: checked_permission(permission)?,
            }),
            ["permission-give", uid, id, permission, list] => Ok(Request::PermissionGive {
                uid: checked_uid(uid)?,
                id: checked_id(id)?,
                permission: checked_permission(permission)?,
                list: checked_list(list)?,
            }),
            ["revoke", id, permission] => Ok(Request::Revoke {
                id: checked_bundle(id)?,
                permission: checked_permission(permission)?,
            }),
            ["watch", id] => Ok(Request::Watch { id: checked_id(id)? }),
            ["forget-person", uid] => Ok(Request::ForgetPerson { uid: checked_uid(uid)? }),
            ["started", id, uid, how, by] => Ok(Request::Started {
                id: checked_id(id)?,
                uid: checked_uid(uid)?,
                how: Started::from_word(how)?,
                by: if *by == "-" { None } else { Some(checked_number(by)?) },
            }),
            ["lend", id, uid, by] => Ok(Request::Lend {
                id: checked_id(id)?,
                uid: checked_uid(uid)?,
                by: checked_number(by)?,
            }),
            ["asked", number] => Ok(Request::Asked { number: checked_number(number)? }),
            ["allow", number] => Ok(Request::Allow { number: checked_number(number)? }),
            ["home", uid] => Ok(Request::Home { uid: checked_uid(uid)? }),
            ["account", uid] => Ok(Request::Account { uid: checked_uid(uid)? }),
            ["run-of", process] => Ok(Request::RunOf { process: checked_number(process)? }),
            ["reach", id] => Ok(Request::Reach { id: checked_id(id)? }),
            ["takes-calls", id] => Ok(Request::TakesCalls { id: checked_id(id)? }),
            ["apps"] => Ok(Request::Apps),
            [at_use::LINK] => Ok(Request::Permissions),
            ["openers", at] => Ok(Request::Openers { of: None, at: checked_at(at)? }),
            [openers::LINES, languages @ ..] => {
                if languages.len() > openers::LANGUAGES_MAX {
                    return Err("the menu of files is asked for in too many languages".into());
                }
                languages.iter().try_for_each(|tag| openers::check_language(tag))?;
                let languages = languages.iter().map(|tag| (*tag).to_owned()).collect();
                Ok(Request::FileLines { languages })
            }
            ["openers", at, kind, name] => {
                openers::check_kind(kind)?;
                let name = (!name.is_empty()).then(|| (*name).to_owned());
                Ok(Request::Openers { of: Some(((*kind).into(), name)), at: checked_at(at)? })
            }
            ["choose", whose, launcher, of @ ..] => {
                launchers::check_id(launcher)?;
                let launcher = Some((*launcher).into());
                Ok(Request::Choose { kinds: kinds(of)?, launcher, everyone: everyone(whose)? })
            }
            ["unchoose", whose, of @ ..] => {
                let (kinds, everyone) = (kinds(of)?, everyone(whose)?);
                Ok(Request::Choose { kinds, launcher: None, everyone })
            }
            ["wish", process] => Ok(Request::Wish { process: checked_number(process)? }),
            ["develop", id, data, path] => Ok(Request::Develop {
                path: checked_developed(path)?,
                what: match *id {
                    "release" => None,
                    "dev" => Some(FromFolder::Build),
                    "package" => Some(FromFolder::Package),
                    _ => return Err(format!("{id:?} is neither release, dev nor package")),
                },
                fresh: match *data {
                    "fresh" => true,
                    "keep" => false,
                    _ => return Err(format!("{data:?} is neither fresh nor keep")),
                },
            }),
            ["develop-keys"] => Ok(Request::DevelopKeys),
            ["develop-key-add", key, from] => {
                check_from(from)?;
                Ok(Request::DevelopKeyAdd { key: PublicKey::decode(key)?, from: (*from).into() })
            }
            ["develop-key-remove", key] => {
                Ok(Request::DevelopKeyRemove { key: PublicKey::decode(key)? })
            }
            ["develop-allow", state] => Ok(Request::DevelopAllow { on: on(state)? }),
            ["launchers", uid] => Ok(Request::Launchers { uid: checked_uid(uid)?, follow: false }),
            ["launchers", uid, "follow"] => {
                Ok(Request::Launchers { uid: checked_uid(uid)?, follow: true })
            }
            ["launcher-icon", id, file] => {
                launchers::check_id(id)?;
                manifest::bundle::check_bundle_path(file)?;
                Ok(Request::LauncherIcon { id: (*id).into(), file: (*file).into() })
            }
            ["launcher-add", id, name, summary] => {
                launchers::check_id(id)?;
                let [id, name, summary] = [*id, *name, *summary].map(str::to_owned);
                Ok(Request::LauncherAdd { id, name, summary })
            }
            ["launcher-remove", id] => {
                launchers::check_id(id)?;
                Ok(Request::LauncherRemove { id: (*id).into() })
            }
            ["launcher-told", id] => {
                launchers::check_id(id)?;
                Ok(Request::LauncherTold { id: (*id).into() })
            }
            ["folders", ids @ ..] if (1..=FOLDERS_MAX).contains(&ids.len()) => {
                Ok(Request::Folders {
                    ids: ids.iter().map(|id| checked_id(id)).collect::<Result<_, _>>()?,
                })
            }
            _ => Err("not a request bundled knows".into()),
        }
    }
}

/// A bundle as `list` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub place: Place,
    pub id: String,
    /// The name of its folder (ADR 0930).
    pub folder: String,
    pub version: String,
    pub key: PublicKey,
    /// When it was installed, in seconds since 1970.
    pub when: u64,
    /// Its name, as it says it, shown.
    pub name: String,
    /// What its catalog's list of flaws says of it.
    pub flags: Flags,
    /// The catalog it is bound to, none for one that updates from its own
    /// feed or from none.
    pub catalog: Option<String>,
    /// Whether it is held at its version.
    pub held: bool,
    /// While it is held, since when, in seconds since 1970.
    pub held_since: Option<u64>,
    /// While it is held, who held it: the user ID the newest event of its
    /// hold names.
    pub held_by: Option<u32>,
    /// While it is held, the reason kept with it, if one was.
    pub held_reason: Option<String>,
    /// The newest version the catalog listed when bundled last read it,
    /// when that is newer than this one.
    pub update: Option<String>,
    /// While its update is asked for tonight, what was asked.
    pub tonight: Option<Tonight>,
    /// While a catalog's or its feed's withdrawal applies to this version
    /// (ADR 0593), what it says. Boxed, so that a listed bundle is not
    /// the largest answer by far.
    pub withdrawn: Option<Box<WithdrawnBy>>,
    /// The folder of the developer's it runs from, if it is not installed
    /// (ADR 1244).
    pub developed: Option<DevelopedIn>,
}

/// The folder of a developer's that an app runs from, as `list` says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevelopedIn {
    pub path: String,
    /// Whether the folder is there. An app whose folder is gone does not run,
    /// and stays in the list until it is removed.
    pub there: bool,
}

/// A withdrawal that applies to an installed version, as `list` says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WithdrawnBy {
    pub source: Source,
    pub kind: Kind,
    /// Since when, as the source says, in seconds since 1970.
    pub since: u64,
    /// Why, as the source says: one line.
    pub reason: String,
    /// Whether it is stopped: a malicious version stays installed, but
    /// cannot run.
    pub stopped: bool,
}

impl WithdrawnBy {
    /// What `bundle list` and `bundle info` say of bundle `id` in words.
    #[must_use]
    pub fn line(&self, id: &str) -> String {
        let who = self.source.words();
        if self.stopped {
            format!(
                "stopped by {who}: {}; remove it, or `bundle update {id}` takes a fixed version",
                self.reason
            )
        } else {
            format!("withdrawn by {who}: {}", self.reason)
        }
    }
}

/// An update asked for tonight's window, as `list` says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tonight {
    /// The version it installs, which was the newest when it was asked.
    pub to: String,
    /// When it was asked, in milliseconds since 1970.
    pub asked_ms: u64,
    /// The user ID of who asked.
    pub by: u32,
    /// When a window first passed without it, if one did.
    pub missed_ms: Option<u64>,
    /// When the window it installs in starts, in milliseconds since 1970:
    /// now, in the window.
    pub starts_ms: u64,
}

/// The bundle to run, as `run` finds it: where, and what bundled
/// recorded of it, which the runner checks the folder against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub place: Place,
    pub id: String,
    pub key: PublicKey,
    /// The SHA-256 of its signed list, in hex.
    pub list: String,
    /// The name of its folder in its place: its full ID, from before
    /// names, or its folder name (ADR 0930).
    pub folder: String,
    /// The name its new folders take, its data's and its copies', its
    /// add-ons' and its temporary folder's: its folder name where names
    /// are in force, else its full ID. A folder its ID names is found
    /// first.
    pub name: String,
    /// The folder of the person's it runs from, if it is not an installed
    /// one (ADR 1244): the app sees it at the place that `folder` would be.
    pub developed: Option<String>,
}

/// The app that runs from a folder, as `develop` answers (ADR 1244).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Develops {
    /// The ID it has while it does.
    pub id: String,
    pub version: String,
    /// Its name, as its manifest says it.
    pub name: String,
}

/// A key that may sign the folder of an app the asker runs, as
/// `develop-keys` answers (ADR 1252).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevelopKey {
    pub key: PublicKey,
    /// The computer it came from and when it did, in seconds since 1970;
    /// none for the asker's own developer key on this computer.
    pub added: Option<(String, u64)>,
}

/// An app that runs, as `run-of` says (ADR 1098).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOf {
    pub id: String,
    /// The key that signed the version that runs.
    pub key: PublicKey,
    pub how: Started,
    pub version: String,
    /// Its manifest asks to send urgent notifications (ADR 1205).
    pub critical: bool,
    /// It may reach the network, so what it saves may have come from there
    /// (ADR 1228).
    pub network: bool,
    /// It may read the person's name, email and signing key from Git's
    /// settings (`git.settings`), as they say at the moment it is asked.
    pub git_settings: bool,
    /// It may be given a folder in place while it runs (`files.in-place`, ADR
    /// 1471), as the person had it when it started.
    pub in_place: bool,
    /// The number of its maker among those that its ID had on this computer,
    /// from 0: what the person said of it is kept by that
    /// (`manifest::bundle::said_of`, ADR 1291).
    pub maker: u32,
}

/// An app the account can run, as `apps` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offering {
    pub id: String,
    pub version: String,
    pub from: AppFrom,
    /// The folder of the version installed, or of what the image says of a
    /// program of the system.
    pub folder: String,
}

/// Where an app that the account can run is from, which its manifest cannot
/// say of itself, and the key that signed the version installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppFrom {
    /// It is a program of the system: the image's own seal is its proof.
    Sealed,
    /// It is bound to Dukovo's own catalog.
    Dukovo(PublicKey),
    Other(PublicKey),
}

impl AppFrom {
    /// The key as a line has it, empty for none, and the word after it.
    fn words(self) -> (String, &'static str) {
        match self {
            AppFrom::Sealed => (String::new(), "sealed"),
            AppFrom::Dukovo(key) => (key.encoded(), "dukovo"),
            AppFrom::Other(key) => (key.encoded(), "other"),
        }
    }

    fn from_words(key: &str, word: &str) -> Result<AppFrom, String> {
        match word {
            "sealed" if key.is_empty() => Ok(AppFrom::Sealed),
            "dukovo" => PublicKey::decode(key).map(AppFrom::Dukovo),
            "other" => PublicKey::decode(key).map(AppFrom::Other),
            _ => Err(format!("{word:?} is neither sealed, dukovo nor other")),
        }
    }
}

/// A command of a line's add-ons, as `run` finds it (ADR 0388): the
/// add-ons' place, the line, and the command's path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddOn {
    pub place: Place,
    pub id: String,
    pub path: String,
    /// The line is a Linux one, whose add-ons run in its Linux view (ADR
    /// 0625).
    pub linux: bool,
}

/// The lines of an ID installed for the asker or for everyone, to choose
/// the one to run from (ADR 0387).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lines {
    /// The ID.
    pub id: String,
    /// Its lines, oldest first.
    pub lines: Vec<String>,
    /// The files a project keeps that say which it wants, of every line.
    pub files: Vec<String>,
    /// The asker's default line, and everyone's.
    pub mine: Option<String>,
    pub everyone: Option<String>,
}

/// A bundle a catalog lists, as `search` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub catalog: String,
    pub id: String,
    pub version: String,
    /// Its name, as the catalog gives it, shown.
    pub name: String,
    /// What the catalog's list of flaws says of it.
    pub flags: Flags,
}

/// What a catalog's list of known flaws says of a version of a bundle,
/// in short (ADR 0389).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flags {
    /// Nothing: it is from no catalog, or its catalog's list does not
    /// list it, or there is no list that is good.
    #[default]
    Unknown,
    /// The list knows of no flaw in it.
    None,
    /// It knows of `count`, the worst of them this bad.
    Known { count: u32, worst: Severity },
}

impl Flags {
    /// As a word: `unknown`, `none`, or `COUNT-WORST`, such as `2-high`.
    #[must_use]
    pub fn word(self) -> String {
        match self {
            Flags::Unknown => "unknown".into(),
            Flags::None => "none".into(),
            Flags::Known { count, worst } => format!("{count}-{}", worst.word()),
        }
    }

    /// Reads [`Flags::word`].
    #[must_use]
    pub fn from_word(word: &str) -> Option<Flags> {
        match word {
            "unknown" => Some(Flags::Unknown),
            "none" => Some(Flags::None),
            _ => {
                let (count, worst) = word.split_once('-')?;
                let count = count.parse().ok().filter(|&c| c > 0)?;
                Some(Flags::Known { count, worst: Severity::from_word(worst)? })
            }
        }
    }

    /// As `bundle list` and `bundle search` show it: `-`, `none`, or
    /// such as `2, high`.
    #[must_use]
    pub fn shown(self) -> String {
        match self {
            Flags::Unknown => "-".into(),
            Flags::None => "none".into(),
            Flags::Known { count, worst } => format!("{count}, {}", worst.word()),
        }
    }
}

/// A catalog, as `catalogs` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub name: String,
    pub url: String,
    /// Whether it is off, or the system's own.
    pub off: bool,
    pub default: bool,
    /// How many bundles it lists, and when bundled last read it and what
    /// it read expires, in seconds since 1970; none if never.
    pub bundles: usize,
    pub read: Option<i64>,
    pub expires: Option<i64>,
}

/// A bundle that would update, as `update --check` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Available {
    pub place: Place,
    pub id: String,
    /// The version installed, and the newest its catalog, or its own
    /// feed, lists.
    pub from: String,
    pub to: String,
    /// Its catalog, or none for its own feed (ADR 0390).
    pub catalog: Option<String>,
    /// Whether it is held at its version.
    pub held: bool,
    /// While it is held, the reason kept with the hold, if one was.
    pub held_reason: Option<String>,
    /// Why the newest version was built again, when it is a rebuild and
    /// its catalog says.
    pub rebuild_reason: Option<String>,
    /// What is new in it, if its publisher said, in one line.
    pub news: Option<String>,
}

/// What bundled answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The install sheet's text.
    Sheet(String),
    /// Whether to go on: bundle answers `yes` or `no`.
    Question,
    /// A bundle of a list.
    Listed(Listed),
    /// A JSON document, the answer to a request that asks for one.
    Document(String),
    /// The bundle to run.
    Found(Found),
    /// The lines to choose the bundle to run from.
    Lines(Lines),
    /// The add-on command to run.
    AddOn(AddOn),
    /// The folder name of an app a `folders` request named (ADR 0930).
    Folder { id: String, name: String },
    /// The app a process is.
    Run(RunOf),
    /// The person is asked what a run waits for, by this number, which
    /// `actions data` takes to the service that asks them.
    Asks(u64),
    /// The app a `develop` request's folder holds.
    Developed(Develops),
    /// A key of a `develop-keys` request's.
    DevelopKey(DevelopKey),
    /// An app of an `apps` request's.
    App(Offering),
    /// The last of an `apps` request's answer.
    End,
    /// On a connection for an account, at any time between answers: a
    /// bundle of its was installed, updated or removed, so `apps` answers
    /// anew.
    Changed,
    /// What the asker said of one of its permissions.
    Granted(Grant),
    /// A permission the person took away, on a `watch` connection.
    Revoked(String),
    /// Why the app's version was stopped, on a `watch` connection: a
    /// catalog or its feed withdrew it as malicious (ADR 0593), and the
    /// run ends.
    Withdrawn(String),
    /// A bundle a catalog lists.
    Hit(Hit),
    /// A catalog.
    Catalog(Shown),
    /// A bundle that would update.
    Available(Available),
    /// Something bundled did, of the history.
    Event(Event),
    /// What became of one of several things asked, such as one bundle of
    /// an update.
    Note(String),
    /// The program of the system that was asked for runs, and AI clients
    /// may not use it, for this reason: to start it again changes nothing
    /// (ADR 1266).
    Refused(String),
    /// Done, and what was done.
    Ok(String),
    /// Not done, and why.
    Error(String),
}

/// Text on one line, as an answer carries it.
fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

impl Answer {
    /// The answer's bytes.
    pub fn bytes(&self) -> Vec<u8> {
        match self {
            Answer::Sheet(text) => {
                let text: String = text.chars().filter(|&c| c == '\n' || !c.is_control()).collect();
                format!("sheet {}\n{text}", text.len()).into_bytes()
            }
            Answer::Question => b"question\n".to_vec(),
            Answer::App(app) => {
                let (key, from) = app.from.words();
                let Offering { id, version, folder, .. } = app;
                format!("app\t{id}\t{version}\t{key}\t{from}\t{folder}\n").into_bytes()
            }
            Answer::End => b"end\n".to_vec(),
            Answer::Changed => b"changed\n".to_vec(),
            Answer::Document(text) => format!("document {}\n{text}", text.len()).into_bytes(),
            Answer::Listed(l) => format!(
                "listed\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                l.place,
                l.id,
                l.folder,
                one_line(&l.version),
                l.key.encoded(),
                l.when,
                l.flags.word(),
                l.catalog.as_deref().unwrap_or("-"),
                if l.held { "held" } else { "free" },
                l.update.as_deref().map_or_else(|| "-".into(), one_line),
                l.held_since.map_or_else(|| "-".into(), |since| since.to_string()),
                l.held_by.map_or_else(|| "-".into(), |by| by.to_string()),
                // Empty for none: a reason may be any one line, `-` too.
                l.held_reason.as_deref().map_or_else(String::new, one_line),
                // Five words for what was asked for tonight, a dash each for none.
                l.tonight.as_ref().map_or_else(|| "-".into(), |t| one_line(&t.to)),
                l.tonight.as_ref().map_or_else(|| "-".into(), |t| t.asked_ms.to_string()),
                l.tonight.as_ref().map_or_else(|| "-".into(), |t| t.by.to_string()),
                l.tonight
                    .as_ref()
                    .and_then(|t| t.missed_ms)
                    .map_or_else(|| "-".into(), |ms| ms.to_string()),
                l.tonight.as_ref().map_or_else(|| "-".into(), |t| t.starts_ms.to_string()),
                // Five words for the withdrawal that applies, a dash each for none.
                l.withdrawn.as_ref().map_or_else(|| "-".into(), |w| w.source.to_string()),
                l.withdrawn.as_ref().map_or_else(|| "-".into(), |w| w.kind.word().to_string()),
                l.withdrawn.as_ref().map_or_else(|| "-".into(), |w| w.since.to_string()),
                l.withdrawn.as_ref().map_or_else(|| "-".into(), |w| w.stopped.to_string()),
                l.withdrawn.as_ref().map_or_else(|| "-".into(), |w| one_line(&w.reason)),
                // Whether the folder it runs from is there, and which it is.
                l.developed.as_ref().map_or("-", |d| if d.there { "there" } else { "gone" }),
                l.developed.as_ref().map_or("-", |d| &d.path),
                one_line(&l.name)
            )
            .into_bytes(),
            Answer::Found(f) => format!(
                "found\t{}\t{}\t{}\t{}\t{}\t{}{}\n",
                f.place,
                f.id,
                f.key.encoded(),
                f.list,
                f.folder,
                f.name,
                // A word more for the folder an app that is not installed
                // runs from.
                f.developed.as_ref().map_or_else(String::new, |path| format!("\t{path}"))
            )
            .into_bytes(),
            Answer::Developed(d) => {
                format!("developed\t{}\t{}\t{}\n", d.id, one_line(&d.version), one_line(&d.name))
                    .into_bytes()
            }
            Answer::DevelopKey(k) => {
                let (from, when) = match &k.added {
                    Some((from, when)) => (one_line(from), when.to_string()),
                    None => ("-".into(), "-".into()),
                };
                format!("develop-key\t{}\t{when}\t{from}\n", k.key.encoded()).into_bytes()
            }
            Answer::Folder { id, name } => format!("folder\t{id}\t{name}\n").into_bytes(),
            Answer::Run(run) => format!(
                "run\t{}\t{}\t{}\t{}{}{}{}{}{}\n",
                run.id,
                run.key.encoded(),
                run.how.word(),
                one_line(&run.version),
                if run.critical { "\tcritical" } else { "" },
                if run.network { "\tnetwork" } else { "" },
                if run.git_settings { "\tgit-settings" } else { "" },
                if run.in_place { "\tin-place" } else { "" },
                if run.maker == 0 { String::new() } else { format!("\tmaker-{}", run.maker) }
            )
            .into_bytes(),
            Answer::Asks(number) => format!("asks\t{number}\n").into_bytes(),
            Answer::Lines(l) => format!(
                "lines\t{}\t{}\t{}\t{}\t{}\n",
                l.id,
                word_list(&l.lines),
                if l.files.is_empty() { "-".into() } else { l.files.join("/") },
                l.mine.as_deref().unwrap_or("-"),
                l.everyone.as_deref().unwrap_or("-")
            )
            .into_bytes(),
            Answer::AddOn(a) => {
                let runtime = if a.linux { "linux" } else { "native" };
                format!("add-on\t{}\t{}\t{}\t{runtime}\n", a.place, a.id, a.path).into_bytes()
            }
            Answer::Granted(g) => format!(
                "granted\t{}\t{}\t{}\t{}\t{}\n",
                g.permission,
                g.said.word(),
                g.since,
                word_list(&g.given),
                word_list(&g.asked)
            )
            .into_bytes(),
            Answer::Revoked(permission) => format!("revoked\t{permission}\n").into_bytes(),
            Answer::Withdrawn(why) => format!("withdrawn\t{}\n", one_line(why)).into_bytes(),
            Answer::Refused(why) => format!("refused\t{}\n", one_line(why)).into_bytes(),
            Answer::Hit(h) => format!(
                "hit\t{}\t{}\t{}\t{}\t{}\n",
                h.catalog,
                h.id,
                one_line(&h.version),
                h.flags.word(),
                one_line(&h.name)
            )
            .into_bytes(),
            Answer::Catalog(c) => {
                let time = |t: Option<i64>| t.map_or_else(|| "-".into(), |t| t.to_string());
                format!(
                    "catalog\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    c.name,
                    one_line(&c.url),
                    if c.off { "off" } else { "on" },
                    if c.default { "default" } else { "added" },
                    c.bundles,
                    time(c.read),
                    time(c.expires)
                )
                .into_bytes()
            }
            Answer::Available(a) => format!(
                "available\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                a.place,
                a.id,
                one_line(&a.from),
                one_line(&a.to),
                a.catalog.as_deref().unwrap_or("-"),
                if a.held { "held" } else { "free" },
                a.held_reason.as_deref().map_or_else(String::new, one_line),
                a.rebuild_reason.as_deref().map_or_else(String::new, one_line),
                a.news.as_deref().map_or_else(String::new, one_line)
            )
            .into_bytes(),
            Answer::Event(e) => format!("event\t{}", e.line()).into_bytes(),
            Answer::Note(what) => format!("note {}\n", one_line(what)).into_bytes(),
            Answer::Ok(what) => format!("ok {}\n", one_line(what)).into_bytes(),
            Answer::Error(why) => format!("error {}\n", one_line(why)).into_bytes(),
        }
    }

    /// Reads the next answer from `input`; none at its end.
    pub fn read(input: &mut impl BufRead) -> io::Result<Option<Answer>> {
        let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_string());
        let mut line = Vec::new();
        let n = input.by_ref().take(LINE_MAX as u64 + 1).read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(None);
        }
        if line.pop() != Some(b'\n') {
            return Err(bad("bundled's answer has no end"));
        }
        let line = String::from_utf8(line).map_err(|_| bad("bundled's answer is not text"))?;
        if let Some(length) = line.strip_prefix("sheet ") {
            let length: usize = length.parse().map_err(|_| bad("a sheet without its length"))?;
            if length > SHEET_MAX {
                return Err(bad("bundled's sheet is too long"));
            }
            let mut text = vec![0; length];
            input.read_exact(&mut text)?;
            let text = String::from_utf8(text).map_err(|_| bad("bundled's sheet is not text"))?;
            return Ok(Some(Answer::Sheet(
                text.chars().filter(|&c| c == '\n' || !c.is_control()).collect(),
            )));
        }
        if let Some(length) = line.strip_prefix("document ") {
            let length: usize = length.parse().map_err(|_| bad("a document without its length"))?;
            if length > SHEET_MAX {
                return Err(bad("bundled's document is too long"));
            }
            let mut text = vec![0; length];
            input.read_exact(&mut text)?;
            let text =
                String::from_utf8(text).map_err(|_| bad("bundled's document is not text"))?;
            return Ok(Some(Answer::Document(text)));
        }
        if line == "question" {
            return Ok(Some(Answer::Question));
        }
        if let Some(what) = line.strip_prefix("ok ") {
            return Ok(Some(Answer::Ok(one_line(what))));
        }
        if let Some(why) = line.strip_prefix("error ") {
            return Ok(Some(Answer::Error(one_line(why))));
        }
        if let Some(what) = line.strip_prefix("note ") {
            return Ok(Some(Answer::Note(one_line(what))));
        }
        if let Some(event) = line.strip_prefix("event\t") {
            return Ok(Some(Answer::Event(Event::read(event).map_err(|why| bad(&why))?)));
        }
        let words: Vec<&str> = line.split('\t').collect();
        let place = |word: &str| match word {
            "everyone" => Ok(Place::Everyone),
            uid => uid.parse().map(Place::User).map_err(|_| bad("a bundle's place")),
        };
        if let ["lines", id, lines, files, mine, everyone] = words.as_slice() {
            let line = |word: &str| -> Result<Option<String>, io::Error> {
                if word == "-" {
                    Ok(None)
                } else {
                    checked_line(word).map(Some).map_err(|w| bad(&w))
                }
            };
            let lines = if *lines == "-" {
                Vec::new()
            } else {
                lines.split(',').map(checked_line).collect::<Result<_, _>>().map_err(|w| bad(&w))?
            };
            let files: Vec<String> = if *files == "-" {
                Vec::new()
            } else {
                files.split('/').map(String::from).collect()
            };
            if files.iter().any(|f| f.is_empty() || f == "." || f == ".." || f.len() > 64) {
                return Err(bad("a line's file"));
            }
            manifest::bundle::check_id(id).map_err(|why| bad(&why))?;
            return Ok(Some(Answer::Lines(Lines {
                id: (*id).into(),
                lines,
                files,
                mine: line(mine)?,
                everyone: line(everyone)?,
            })));
        }
        if let ["add-on", at, id, path, runtime] = words.as_slice() {
            let path_ok = path.starts_with('/')
                && path.len() <= 4096
                && path.split('/').skip(1).all(|p| !p.is_empty() && p != "." && p != "..")
                && !path.chars().any(char::is_control);
            if !path_ok {
                return Err(bad("an add-on's path"));
            }
            let linux = match *runtime {
                "native" => false,
                "linux" => true,
                _ => return Err(bad("an add-on's runtime")),
            };
            return Ok(Some(Answer::AddOn(AddOn {
                place: place(at)?,
                id: checked_id(id).map_err(|why| bad(&why))?,
                path: (*path).into(),
                linux,
            })));
        }
        if let ["found", at, id, key, list, folder, name, rest @ ..] = words.as_slice()
            && rest.len() <= 1
        {
            return Ok(Some(Answer::Found(Found {
                place: place(at)?,
                id: checked_id(id).map_err(|why| bad(&why))?,
                key: PublicKey::decode(key).map_err(|why| bad(&why))?,
                list: checked_list(list).map_err(|_| bad("a found bundle's list"))?,
                folder: checked_folder(folder).map_err(|why| bad(&why))?,
                name: checked_folder(name).map_err(|why| bad(&why))?,
                developed: rest
                    .first()
                    .map(|path| checked_developed(path).map_err(|why| bad(&why)))
                    .transpose()?,
            })));
        }
        if let ["developed", id, version, name] = words.as_slice() {
            return Ok(Some(Answer::Developed(Develops {
                id: checked_id(id).map_err(|why| bad(&why))?,
                version: one_line(version),
                name: one_line(name),
            })));
        }
        if let ["develop-key", key, when, from] = words.as_slice() {
            let added = match *when {
                "-" => None,
                when => {
                    check_from(from).map_err(|why| bad(&why))?;
                    Some(((*from).into(), when.parse().map_err(|_| bad("a key's time"))?))
                }
            };
            return Ok(Some(Answer::DevelopKey(DevelopKey {
                key: PublicKey::decode(key).map_err(|why| bad(&why))?,
                added,
            })));
        }
        if let ["app", id, version, key, from, folder] = words.as_slice() {
            return Ok(Some(Answer::App(Offering {
                id: checked_id(id).map_err(|why| bad(&why))?,
                version: one_line(version),
                from: AppFrom::from_words(key, from).map_err(|why| bad(&why))?,
                folder: one_line(folder),
            })));
        }
        if words == ["end"] {
            return Ok(Some(Answer::End));
        }
        if words == ["changed"] {
            return Ok(Some(Answer::Changed));
        }
        if let ["run", id, key, how, version, rest @ ..] = words.as_slice() {
            let later = |word: &str| word.strip_prefix("maker-").and_then(|its| its.parse().ok());
            let is_known =
                |word: &str| matches!(word, "critical" | "network" | "git-settings" | "in-place");
            if rest.iter().any(|word| !is_known(word) && later(word).is_none()) {
                return Err(bad("words after a run's version"));
            }
            return Ok(Some(Answer::Run(RunOf {
                id: checked_id(id).map_err(|why| bad(&why))?,
                key: PublicKey::decode(key).map_err(|why| bad(&why))?,
                how: Started::from_word(how).map_err(|why| bad(&why))?,
                version: one_line(version),
                critical: rest.contains(&"critical"),
                network: rest.contains(&"network"),
                git_settings: rest.contains(&"git-settings"),
                in_place: rest.contains(&"in-place"),
                maker: rest.iter().find_map(|word| later(word)).unwrap_or(0),
            })));
        }
        if let ["asks", number] = words.as_slice() {
            return Ok(Some(Answer::Asks(checked_number(number).map_err(|why| bad(&why))?)));
        }
        if let ["folder", id, name] = words.as_slice() {
            return Ok(Some(Answer::Folder {
                id: checked_id(id).map_err(|why| bad(&why))?,
                name: checked_folder(name).map_err(|why| bad(&why))?,
            }));
        }
        if let ["granted", permission, said, since, given, asked] = words.as_slice() {
            let permission = checked_permission(permission).map_err(|why| bad(&why))?;
            return Ok(Some(Answer::Granted(Grant {
                said: Said::from_word(said).ok_or_else(|| bad("neither allow nor never"))?,
                since: since.parse().map_err(|_| bad("a grant's time"))?,
                given: read_words(&permission, given).map_err(|why| bad(&why))?,
                asked: read_words(&permission, asked).map_err(|why| bad(&why))?,
                permission,
            })));
        }
        if let ["hit", catalog, id, version, flags, name] = words.as_slice() {
            return Ok(Some(Answer::Hit(Hit {
                catalog: checked_catalog(catalog).map_err(|why| bad(&why))?,
                id: checked_id(id).map_err(|why| bad(&why))?,
                version: one_line(version),
                name: one_line(name),
                flags: Flags::from_word(flags).ok_or_else(|| bad("a hit's flaws"))?,
            })));
        }
        if let ["catalog", name, url, off, default, bundles, read, expires] = words.as_slice() {
            let time = |t: &str| -> io::Result<Option<i64>> {
                if t == "-" {
                    return Ok(None);
                }
                t.parse().map(Some).map_err(|_| bad("a catalog's time"))
            };
            return Ok(Some(Answer::Catalog(Shown {
                name: checked_catalog(name).map_err(|why| bad(&why))?,
                url: one_line(url),
                off: match *off {
                    "off" => true,
                    "on" => false,
                    _ => return Err(bad("neither on nor off")),
                },
                default: match *default {
                    "default" => true,
                    "added" => false,
                    _ => return Err(bad("neither default nor added")),
                },
                bundles: bundles.parse().map_err(|_| bad("a catalog's bundles"))?,
                read: time(read)?,
                expires: time(expires)?,
            })));
        }
        if let ["available", at, id, from, to, catalog, held, reason, rebuilt, news] =
            words.as_slice()
        {
            return Ok(Some(Answer::Available(Available {
                place: place(at)?,
                id: checked_id(id).map_err(|why| bad(&why))?,
                from: one_line(from),
                to: one_line(to),
                catalog: match *catalog {
                    "-" => None,
                    name => Some(checked_catalog(name).map_err(|why| bad(&why))?),
                },
                held: match *held {
                    "held" => true,
                    "free" => false,
                    _ => return Err(bad("neither held nor free")),
                },
                held_reason: (!reason.is_empty()).then(|| one_line(reason)),
                rebuild_reason: (!rebuilt.is_empty()).then(|| one_line(rebuilt)),
                news: (!news.is_empty()).then(|| one_line(news)),
            })));
        }
        if let ["refused", why] = words.as_slice() {
            return Ok(Some(Answer::Refused(one_line(why))));
        }
        if let ["withdrawn", why] = words.as_slice() {
            return Ok(Some(Answer::Withdrawn(one_line(why))));
        }
        if let ["revoked", permission] = words.as_slice() {
            let permission = checked_permission(permission).map_err(|why| bad(&why))?;
            return Ok(Some(Answer::Revoked(permission)));
        }
        if let [
            "listed",
            place_word,
            id,
            folder,
            version,
            key,
            when,
            flags,
            catalog,
            held,
            update,
            since,
            by,
            reason,
            to,
            asked,
            asked_by,
            missed,
            starts,
            withdrawn_source,
            withdrawn_kind,
            withdrawn_since,
            withdrawn_stopped,
            withdrawn_reason,
            developed,
            developed_path,
            name,
        ] = words.as_slice()
        {
            let withdrawn = match *withdrawn_source {
                "-" => None,
                text => {
                    let source = match text.split_once(':') {
                        Some(("catalog", name)) => {
                            Source::Catalog(checked_catalog(name).map_err(|why| bad(&why))?)
                        }
                        Some(("feed", at)) => Source::Feed(place(at)?),
                        _ => return Err(bad("a withdrawal's source")),
                    };
                    Some(WithdrawnBy {
                        source,
                        kind: Kind::read(withdrawn_kind).map_err(|why| bad(&why))?,
                        since: withdrawn_since.parse().map_err(|_| bad("a withdrawal's time"))?,
                        reason: one_line(withdrawn_reason),
                        stopped: match *withdrawn_stopped {
                            "true" => true,
                            "false" => false,
                            _ => return Err(bad("neither true nor false")),
                        },
                    })
                }
            };
            let place = place(place_word)?;
            return Ok(Some(Answer::Listed(Listed {
                place,
                id: checked_id(id).map_err(|why| bad(&why))?,
                folder: checked_folder(folder).map_err(|why| bad(&why))?,
                version: one_line(version),
                key: PublicKey::decode(key).map_err(|why| bad(&why))?,
                when: when.parse().map_err(|_| bad("a listed bundle's time"))?,
                name: one_line(name),
                flags: Flags::from_word(flags).ok_or_else(|| bad("a listed bundle's flaws"))?,
                catalog: match *catalog {
                    "-" => None,
                    name => Some(checked_catalog(name).map_err(|why| bad(&why))?),
                },
                held: match *held {
                    "held" => true,
                    "free" => false,
                    _ => return Err(bad("neither held nor free")),
                },
                update: (*update != "-").then(|| one_line(update)),
                held_since: match *since {
                    "-" => None,
                    since => Some(since.parse().map_err(|_| bad("a hold's time"))?),
                },
                held_by: match *by {
                    "-" => None,
                    by => Some(by.parse().map_err(|_| bad("who held a bundle"))?),
                },
                held_reason: (!reason.is_empty()).then(|| one_line(reason)),
                tonight: match *to {
                    "-" => None,
                    to => Some(Tonight {
                        to: one_line(to),
                        asked_ms: asked.parse().map_err(|_| bad("when it was asked"))?,
                        by: asked_by.parse().map_err(|_| bad("who asked"))?,
                        missed_ms: match *missed {
                            "-" => None,
                            ms => Some(ms.parse().map_err(|_| bad("when a window passed"))?),
                        },
                        starts_ms: starts.parse().map_err(|_| bad("when a window starts"))?,
                    }),
                },
                withdrawn: withdrawn.map(Box::new),
                developed: match *developed {
                    "-" => None,
                    "there" | "gone" => Some(DevelopedIn {
                        path: checked_developed(developed_path).map_err(|why| bad(&why))?,
                        there: *developed == "there",
                    }),
                    _ => return Err(bad("neither there nor gone")),
                },
            })));
        }
        Err(bad("not an answer bundle knows"))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::bundles::minisign::SecretKey;

    fn key() -> PublicKey {
        let mut random = [9u8; 40];
        random[0] = 1;
        SecretKey::generate(&random).unwrap().public()
    }

    #[test]
    fn an_apps_socket_is_named_after_its_id_without_its_line() {
        let named = PathBuf::from("runtime/dukui/org.example.notes.sock");
        assert_eq!(app_socket("org.example.notes"), named);
        assert_eq!(app_socket("org.example.notes@2"), named);
        assert_eq!(app_socket("org.example.notes.dev"), named);
        assert_eq!(app_socket("org.example.notes.dev-package@2"), named);
        // As DukUI's `launch::single` names it.
        let long = format!("org.example.{}", "a".repeat(60));
        let named = Path::new("runtime/dukui/b3d5501d1fe6086455ce8b86d4f2daf6.sock");
        assert_eq!(app_socket(&long), named);
        let named = format!("runtime/dukui/{}.sock", &long[..64]);
        assert_eq!(app_socket(&long[..64]), Path::new(&named));
    }

    #[test]
    fn requests_read_back() {
        for request in [
            Request::Install { everyone: false, yes: false, facts: false, sha256: None },
            Request::Install { everyone: false, yes: false, facts: true, sha256: None },
            Request::Install {
                everyone: true,
                yes: true,
                facts: false,
                sha256: Some("0d".repeat(32)),
            },
            Request::List,
            Request::Info { id: "org.example.notes".into(), json: false },
            Request::Info { id: "org.example.notes".into(), json: true },
            // A folder's name, or a command, names a bundle (ADR 0931).
            Request::Info { id: "notes-2".into(), json: false },
            Request::Remove { id: "node@24".into(), everyone: false, purge: false },
            Request::Run { find: Find::Id("rg".into()) },
            Request::Get {
                id: "Notes".into(),
                catalog: None,
                everyone: false,
                yes: true,
                sha256: None,
            },
            Request::Sheet { id: "rg".into(), from: None },
            Request::Remove { id: "org.example.notes".into(), everyone: false, purge: true },
            Request::Remove { id: "org.example.notes".into(), everyone: true, purge: false },
            Request::DeveloperKey { key: key() },
            Request::Run { find: Find::Id("org.example.notes".into()) },
            Request::Run { find: Find::Command("notes".into()) },
            Request::Ask {
                id: "org.example.notes".into(),
                permission: "files.folder".into(),
                list: "ab".repeat(32),
            },
            Request::PermissionWords {
                uid: 0,
                id: "io.podman.podman".into(),
                permission: "runs-with-your-access".into(),
            },
            Request::PermissionGive {
                uid: 1000,
                id: "org.nodejs.node@24".into(),
                permission: "runs-with-your-access".into(),
                list: "ab".repeat(32),
            },
            Request::Grant {
                id: "org.example.notes".into(),
                permission: "files.folder".into(),
                words: vec!["documents=read".into(), "music=read-write".into()],
            },
            Request::Grant {
                id: "org.example.notes".into(),
                permission: "files.home".into(),
                words: Vec::new(),
            },
            Request::Revoke {
                id: "org.example.notes".into(),
                permission: "network.outbound".into(),
            },
            Request::Watch { id: "org.example.notes".into() },
            Request::Get {
                id: "io.github.burntsushi.ripgrep".into(),
                catalog: None,
                everyone: false,
                yes: false,
                sha256: None,
            },
            Request::Get {
                id: "io.github.burntsushi.ripgrep".into(),
                catalog: Some("dukovo".into()),
                everyone: true,
                yes: true,
                sha256: None,
            },
            Request::Get {
                id: "org.nginx.nginx".into(),
                catalog: None,
                everyone: true,
                yes: true,
                sha256: Some("ab".repeat(32)),
            },
            Request::Search { words: vec!["rip".into(), "grep tool".into()], json: false },
            Request::Search { words: vec!["rip".into(), "grep tool".into()], json: true },
            Request::Search { words: Vec::new(), json: true },
            Request::Sheet { id: "org.nginx.nginx".into(), from: None },
            Request::Sheet { id: "org.nodejs.node@22".into(), from: Some("dukovo".into()) },
            Request::Catalogs,
            Request::CatalogAdd { name: "feed".into(), url: "https://example.org/catalog/".into() },
            Request::CatalogRemove { name: "dukovo".into() },
            Request::Update {
                ids: Vec::new(),
                everyone: false,
                check: true,
                yes: false,
                unasked: true,
            },
            Request::Update {
                ids: vec!["org.example.notes".into(), "org.example.tea".into()],
                everyone: true,
                check: false,
                yes: true,
                unasked: false,
            },
            Request::Rollback { id: "org.example.notes".into(), everyone: false },
            Request::Adds { id: None },
            Request::Adds { id: Some("org.example.notes".into()) },
            Request::AddsFollowed { id: "org.example.notes".into() },
            Request::SetSetting {
                id: "org.example.notes".into(),
                model: "prefs".into(),
                key: "font-name".into(),
                value: "\"Noto\\tSans\"".into(),
            },
            Request::PressButton(adds::Pressed {
                id: "org.example.notes".into(),
                page: "general".into(),
                row: "sign-in".into(),
                command: "prefs.sign-in".into(),
                serial: 31,
            }),
            Request::Permitted { follow: false },
            Request::Permitted { follow: true },
            Request::ClearData(Clear { id: "org.lantern.meeting".into(), serial: 3 }),
            Request::GivePermission(permitted::Give {
                id: "org.example.notes".into(),
                permission: "files.folder".into(),
                words: vec!["documents=read".into(), "music=read-write".into()],
                serial: 31,
            }),
            Request::TakePermission(permitted::Take {
                permission: "network.outbound".into(),
                when: permitted::When::AsItCloses,
                id: None,
            }),
            Request::TakeBackIdle { on: false, serial: 31 },
            Request::Forget { id: "org.example.notes".into(), everyone: true },
            Request::Forget { id: "org.example.notes".into(), everyone: false },
            Request::Hold {
                id: "org.example.notes".into(),
                everyone: true,
                on: true,
                by: 0,
                why: None,
            },
            Request::Hold {
                id: "org.example.notes".into(),
                everyone: false,
                on: false,
                by: 1000,
                why: None,
            },
            Request::Hold {
                id: "org.example.notes".into(),
                everyone: true,
                on: true,
                by: 1000,
                why: Some("app tests use this version".into()),
            },
            Request::Hold {
                id: "org.example.notes".into(),
                everyone: true,
                on: true,
                by: 1000,
                why: Some("-".into()),
            },
            Request::Tonight { ids: Vec::new(), on: true, yes: true, by: 1000 },
            Request::Tonight {
                ids: vec!["org.example.notes".into(), "org.example.tea@2".into()],
                on: true,
                yes: false,
                by: 1000,
            },
            Request::Tonight {
                ids: vec!["org.example.notes".into()],
                on: false,
                yes: false,
                by: 0,
            },
            Request::Automatic { everyone: false, on: true },
            Request::History { id: None },
            Request::History { id: Some("org.example.notes".into()) },
            Request::Run { find: Find::Id("org.nodejs.node@22".into()) },
            Request::Rollback { id: "org.python.python@3.13".into(), everyone: true },
            Request::Lines { name: "node".into() },
            Request::Lines { name: "org.nodejs.node".into() },
            Request::Default { name: "node".into(), line: Some("22".into()), everyone: false },
            Request::Default { name: "org.nodejs.node".into(), line: None, everyone: true },
            Request::AddOns,
            Request::AutomaticForEveryone,
            Request::Folders { ids: vec!["org.example.notes".into(), "org.nodejs.node@22".into()] },
            Request::ForgetPerson { uid: 59_001 },
            Request::Started {
                id: "org.nodejs.node@22".into(),
                uid: 1000,
                how: Started::Asked,
                by: Some(310),
            },
            Request::Started {
                id: "org.example.a".into(),
                uid: 1000,
                how: Started::Launched,
                by: None,
            },
            Request::Lend { id: "org.example.a".into(), uid: 1000, by: 310 },
            Request::Asked { number: 4 },
            Request::Allow { number: 4 },
            Request::Home { uid: 1000 },
            Request::Account { uid: 1000 },
            Request::RunOf { process: 71 },
            Request::Reach { id: "org.example.a".into() },
            Request::TakesCalls { id: "org.example.a".into() },
            Request::Apps,
            Request::Permissions,
            Request::Openers { of: None, at: At::Desktop },
            Request::Openers {
                of: Some(("text/plain".into(), Some("notes.odd".into()))),
                at: At::Desktop,
            },
            Request::Openers { of: Some(("mailto".into(), None)), at: At::Console },
            Request::FileLines { languages: Vec::new() },
            Request::FileLines { languages: vec!["pt-BR".into(), "de".into()] },
            Request::Choose {
                kinds: vec!["image/png".into(), "image/gif".into()],
                launcher: Some("org.example.a/main".into()),
                everyone: false,
            },
            Request::Choose { kinds: vec!["https".into()], launcher: None, everyone: true },
            Request::Wish { process: 71 },
            Request::Develop {
                path: "/users/alex/a folder/notes".into(),
                what: Some(FromFolder::Build),
                fresh: true,
            },
            Request::Develop { path: "/n".into(), what: None, fresh: false },
            Request::Develop { path: "/n".into(), what: Some(FromFolder::Package), fresh: false },
            Request::DevelopKeys,
            Request::DevelopKeyAdd { key: key(), from: "Alex's laptop".into() },
            Request::DevelopKeyRemove { key: key() },
            Request::DevelopAllow { on: false },
            Request::Launchers { uid: 1000, follow: false },
            Request::Launchers { uid: 1000, follow: true },
            Request::LauncherIcon {
                id: "org.example.a@3.12/main".into(),
                file: "icons/a.svg".into(),
            },
            Request::LauncherAdd {
                id: "org.example.browser/maps".into(),
                name: "Maps".into(),
                summary: String::new(),
            },
            Request::LauncherRemove { id: "org.example.browser/maps".into() },
            Request::LauncherTold { id: "org.example.browser/maps".into() },
        ] {
            let line = request.line();
            assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
            assert_eq!(Request::read(line.trim_end_matches('\n')), Ok(request));
        }
        for bad in [
            "",
            "install\tme",
            "install\tall\tyes",
            "install\tme\tsure",
            "info\tno/tes",
            "info\torg.example.notes\textra",
            "remove\torg.example.notes\tme\tall",
            "developer-key\tRWnope",
            "uninstall\torg.example.notes",
            "run\tid\t-notes",
            "run\tcommand\t-rf",
            "run\tcommand\ta/b",
            "run\tprogram\tnotes",
            "ask\torg.example.notes\tfiles.folder\tab",
            "ask\torg.example.notes\tfiles.everything\t-",
            "grant\torg.example.notes\tfiles.folder\tsecrets=read",
            "grant\torg.example.notes\tfiles.home\tdocuments=read",
            "grant\torg.example.notes\tfiles.folder",
            "revoke\torg.example.notes",
            "watch\tNotes",
            "get\tRip/grep\t-\tme\task",
            "get\tio.github.burntsushi.ripgrep\tDukovo\tme\task",
            "get\torg.nginx.nginx\t-\teveryone\tyes\tabcd",
            "get\torg.nginx.nginx\t-\teveryone\tyes\t",
            "search",
            "search\t",
            "search-json\t",
            "search-json\trip\t",
            "sheet",
            "sheet\torg.nginx.nginx",
            "sheet\tng inx\t-",
            "sheet\torg.nginx.nginx\tDukovo",
            "sheet\torg.nginx.nginx\t-\textra",
            "catalog-add\tfeed\tftp://example.org/",
            "catalog-remove\t../x",
            "update\tme\tcheck",
            "update\tme\tmaybe\task",
            "update\tme\tapply\task\t.notes",
            "rollback\torg.example.notes",
            "hold\torg.example.notes\tme\tsometimes\t1000",
            "hold\torg.example.notes\tme\ton",
            "hold\torg.example.notes\tme\ton\tsomeone",
            "hold\torg.example.notes\tme\ton\t1000\t",
            "hold\torg.example.notes\tme\ton\t1000\ttwo\ttabs",
            "automatic\tall\ton",
            "tonight\ton\tyes",
            "tonight\ton\tyes\tme",
            "tonight\tmaybe\tyes\t1000",
            "tonight\ton\tsure\t1000",
            "tonight\ton\task\t1000\tno tes",
            "history",
            "folders",
            "folders\tnotes",
            "forget-person",
            "forget-person\tguest",
            "forget-person\t-1",
            "forget-person\t59001\t59002",
            "home",
            "home\tanna",
            "started\torg.example.a\t1000\tasked",
            "started\torg.example.a\t1000\tasked\tnobody",
            "lend\torg.example.a\t1000",
            "lend\torg.example.a\t1000\t-",
            "asked",
            "allow\t",
            "allow\t4\t5",
            "openers",
            "openers\tscreen",
            "openers\tdesktop\ttext/plain",
            "openers\tdesktop\tfile\t",
            "openers\tdesktop\tno type\tnotes",
            "file-lines\t",
            "file-lines\t../de",
            "file-lines\tde\tno language",
            "file-lines\tde\tde\tde\tde\tde\tde\tde\tde\tde",
            "choose\tme\tnano",
            "choose\tall\tnano\ttext/plain",
            "choose\tme\tno app\ttext/plain",
            "choose\tme\tnano\ttext/plain\timage/*",
            "unchoose\tme",
            "unchoose\tme\timage/*",
            "wish",
            "wish\tnobody",
            "develop\t/users/alex/notes",
            "develop\tdev\tkeep\tnotes",
            "develop\tdev\tkeep\t/users/../root",
            "develop\treal\tkeep\t/n",
            "develop\tdev\tall\t/n",
            "develop-key-add\tRWnope\tlaptop",
            "develop-key-remove\t",
        ] {
            assert!(Request::read(bad).is_err(), "{bad:?}");
        }
        for name in ["", " ", "lap\u{1b}top"] {
            let bad = format!("develop-key-add\t{}\t{name}", key().encoded());
            assert!(Request::read(&bad).is_err(), "{name:?}");
        }
    }

    #[test]
    fn a_run_asks_for_the_data_of_as_many_apps_as_it_may_and_of_apps_alone() {
        // The longest full ID there is, and as many as may be.
        let id = format!("{}.{}@20", [&*"a".repeat(63); 3].join("."), "b".repeat(63));
        for others in [vec![], vec!["org.example.notes".into()], vec![id; FOLDERS_MAX]] {
            let line = data_line(&others);
            assert!(line.len() <= DATA_LINE_MAX);
            assert_eq!(data_others(line.trim_end_matches('\n')), Ok(others));
        }
        let many = data_line(&vec!["org.example.notes".to_string(); FOLDERS_MAX + 1]);
        assert!(data_others(many.trim_end_matches('\n')).unwrap_err().contains("at most 64"));
        for bad in ["", "started\t71", "data\tnotes", "data\t", "data\t../x"] {
            assert!(data_others(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_lines_an_older_bundle_sends_still_read() {
        // An install by ID names no SHA-256, and a later one may; it is read
        // in lowercase.
        assert_eq!(
            Request::read("get\torg.nginx.nginx\t-\tme\task"),
            Ok(Request::Get {
                id: "org.nginx.nginx".into(),
                catalog: None,
                everyone: false,
                yes: false,
                sha256: None,
            })
        );
        let upper = format!("get\torg.nginx.nginx\t-\tme\task\t{}", "AB".repeat(32));
        let Ok(Request::Get { sha256, .. }) = Request::read(&upper) else { panic!("{upper}") };
        assert_eq!(sha256, Some("ab".repeat(32)));
        // The words of a search with no `--json`, and a search of no words
        // that only `--json` makes.
        assert_eq!(
            Request::read("search\trip"),
            Ok(Request::Search { words: vec!["rip".into()], json: false })
        );
        assert_eq!(Request::read("search-json"), Ok(Request::Search { words: vec![], json: true }));
        assert_eq!(Request::read("search"), Err("not a request bundled knows".into()));
    }

    #[test]
    fn a_reason_is_one_line_of_at_most_200_characters() {
        assert!(why_ok("Waiting for the nginx fix"));
        assert!(why_ok(&"é".repeat(200)));
        for bad in ["", "two\nlines", "a\ttab", "bell\x07", "del\x7f"] {
            assert!(!why_ok(bad), "{bad:?}");
        }
        assert!(!why_ok(&"x".repeat(201)));
        // A request line of the longest reason is no longer than a line may be.
        let longest = Request::Hold {
            id: "org.example.notes".into(),
            everyone: true,
            on: true,
            by: u32::MAX,
            why: Some("é".repeat(200)),
        };
        assert!(longest.line().len() < LINE_MAX);
        assert_eq!(Request::read(longest.line().trim_end()), Ok(longest));
        let too_long = format!("hold\torg.example.notes\tme\ton\t1000\t{}", "x".repeat(201));
        assert!(Request::read(&too_long).is_err());
    }

    #[test]
    fn answers_read_back() {
        let listed = Listed {
            place: Place::User(1000),
            id: "org.example.notes".into(),
            folder: "notes".into(),
            version: "0.1.0".into(),
            key: key(),
            when: 1_793_000_000,
            name: "Notes".into(),
            flags: Flags::Known { count: 2, worst: Severity::High },
            catalog: Some("dukovo".into()),
            held: true,
            held_since: Some(1_793_100_000),
            held_by: Some(1000),
            held_reason: Some("app tests use this version".into()),
            update: Some("0.2.0".into()),
            tonight: Some(Tonight {
                to: "0.2.0".into(),
                asked_ms: 1_793_200_000_000,
                by: 1000,
                missed_ms: Some(1_793_250_000_000),
                starts_ms: 1_793_300_000_000,
            }),
            withdrawn: Some(Box::new(WithdrawnBy {
                source: Source::Catalog("dukovo".into()),
                kind: Kind::Malicious,
                since: 1_793_400_000,
                reason: "it sends your files away".into(),
                stopped: true,
            })),
            developed: None,
        };
        let unbound = Listed {
            catalog: None,
            held: false,
            held_since: None,
            held_by: None,
            held_reason: None,
            update: None,
            tonight: None,
            withdrawn: None,
            ..listed.clone()
        };
        // Broken, not stopped, by its own feed, with a reason that is a dash.
        let by_feed = Listed {
            withdrawn: Some(Box::new(WithdrawnBy {
                source: Source::Feed(Place::User(1000)),
                kind: Kind::Broken,
                since: 1_793_400_001,
                reason: "-".into(),
                stopped: false,
            })),
            ..listed.clone()
        };
        // Asked, with no window missed yet.
        let fresh = Listed {
            tonight: Some(Tonight { missed_ms: None, ..listed.tonight.clone().unwrap() }),
            ..listed.clone()
        };
        // One that runs from a folder, and one whose folder is gone.
        let developed = |there| {
            let path = "/users/alex/a folder/notes".into();
            Listed { developed: Some(DevelopedIn { path, there }), ..unbound.clone() }
        };
        let (developed, gone) = (developed(true), developed(false));
        // A hold with no reason, and one whose reason is a dash.
        let unsaid = Listed { held_reason: None, ..listed.clone() };
        let dash = Listed { held_reason: Some("-".into()), ..listed.clone() };
        let lists = [listed, unbound, by_feed, fresh, unsaid, dash, developed, gone];
        let lists = lists.map(Answer::Listed);
        let answers = [
            Answer::Sheet("Notes 0.1.0, for yourself\n  Signed by key RW...\n".into()),
            Answer::Question,
            Answer::Document("{\"format\":1,\"id\":\"org.example.notes\"}".into()),
            Answer::Lines(Lines {
                id: "org.nodejs.node".into(),
                lines: vec!["20".into(), "22".into()],
                files: vec![".nvmrc".into(), ".node-version".into()],
                mine: Some("20".into()),
                everyone: None,
            }),
            Answer::Lines(Lines {
                id: "org.example.tide".into(),
                lines: vec!["1".into()],
                files: Vec::new(),
                mine: None,
                everyone: Some("1".into()),
            }),
            Answer::AddOn(AddOn {
                place: Place::User(1000),
                id: "org.nodejs.node@22".into(),
                path: "/users/alice/applications/add-ons/org.nodejs.node@22/bin/tsc".into(),
                linux: true,
            }),
            Answer::AddOn(AddOn {
                place: Place::Everyone,
                id: "org.python.python@3.14".into(),
                path: "/applications/add-ons/org.python.python@3.14/bin/black".into(),
                linux: false,
            }),
            Answer::Found(Found {
                place: Place::Everyone,
                id: "org.example.notes@2".into(),
                key: key(),
                list: "cd".repeat(32),
                folder: "notes-2@2".into(),
                name: "notes-2@2".into(),
                developed: None,
            }),
            // From before names, and where they are not in force.
            Answer::Found(Found {
                place: Place::Everyone,
                id: "org.example.notes".into(),
                key: key(),
                list: "ab".repeat(32),
                folder: "org.example.notes".into(),
                name: "org.example.notes".into(),
                developed: None,
            }),
            Answer::Found(Found {
                place: Place::User(1000),
                id: "org.example.notes.dev".into(),
                key: key(),
                list: "ab".repeat(32),
                folder: "notes-dev".into(),
                name: "notes-dev".into(),
                developed: Some("/users/alex/a folder/notes".into()),
            }),
            Answer::Developed(Develops {
                id: "org.example.notes.dev".into(),
                version: "1.2.0".into(),
                name: "Notes of today".into(),
            }),
            Answer::DevelopKey(DevelopKey { key: key(), added: None }),
            Answer::DevelopKey(DevelopKey {
                key: key(),
                added: Some(("Alex's laptop".into(), 1_793_000_000)),
            }),
            Answer::Folder { id: "org.nodejs.node@22".into(), name: "node@22".into() },
            Answer::Run(RunOf {
                id: "org.example.a".into(),
                key: key(),
                how: Started::Launched,
                version: "1.2.0".into(),
                critical: false,
                network: true,
                git_settings: false,
                in_place: true,
                maker: 1,
            }),
            Answer::Run(RunOf {
                id: "org.example.b".into(),
                key: key(),
                how: Started::Asked,
                version: "1.2.0".into(),
                critical: true,
                network: false,
                git_settings: true,
                in_place: false,
                maker: 0,
            }),
            Answer::Asks(4),
            Answer::App(Offering {
                id: "org.example.notes@2".into(),
                version: "2.0.0".into(),
                from: AppFrom::Dukovo(key()),
                folder: "/users/alice/applications/notes@2".into(),
            }),
            Answer::App(Offering {
                id: "org.example.draw".into(),
                version: "1.0.0".into(),
                from: AppFrom::Other(key()),
                folder: "/system/applications/draw".into(),
            }),
            Answer::App(Offering {
                id: "org.dukovo.atlas".into(),
                version: "1.0.0".into(),
                from: AppFrom::Sealed,
                folder: "/system/resources/actions/apps/org.dukovo.atlas".into(),
            }),
            Answer::Refused("Atlas was started from a terminal.".into()),
            Answer::End,
            Answer::Changed,
            Answer::Granted(Grant {
                permission: "files.folder".into(),
                said: Said::Allow,
                since: 1_793_000_000,
                given: vec!["documents=read".into()],
                asked: vec!["documents=read-write".into()],
            }),
            Answer::Granted(Grant {
                permission: "network.outbound".into(),
                said: Said::Never,
                since: 1,
                given: Vec::new(),
                asked: Vec::new(),
            }),
            Answer::Revoked("files.folder".into()),
            Answer::Withdrawn("catalog dukovo: it sends the keys away".into()),
            Answer::Hit(Hit {
                catalog: "dukovo".into(),
                id: "io.github.sharkdp.bat".into(),
                version: "0.26.1".into(),
                name: "bat".into(),
                flags: Flags::None,
            }),
            Answer::Hit(Hit {
                catalog: "dukovo".into(),
                id: "org.example.notes".into(),
                version: "1.0.0".into(),
                name: "Notes".into(),
                flags: Flags::Unknown,
            }),
            Answer::Catalog(Shown {
                name: "dukovo".into(),
                url: "https://updates.dukovo.org/catalog/".into(),
                off: false,
                default: true,
                bundles: 2,
                read: Some(1_793_000_000),
                expires: Some(1_793_086_400),
            }),
            Answer::Catalog(Shown {
                name: "feed".into(),
                url: "file:///volumes/vdb/catalog/".into(),
                off: true,
                default: false,
                bundles: 0,
                read: None,
                expires: None,
            }),
            Answer::Available(Available {
                place: Place::User(1000),
                id: "org.example.notes".into(),
                from: "1.0.0".into(),
                to: "1.1.0".into(),
                catalog: Some("dukovo".into()),
                held: true,
                held_reason: Some("app tests use this version".into()),
                rebuild_reason: Some("Linked with the C library fix".into()),
                news: None,
            }),
            Answer::Available(Available {
                place: Place::Everyone,
                id: "org.example.notes@2".into(),
                from: "2.0.0".into(),
                to: "2.1.0".into(),
                catalog: None,
                held: false,
                held_reason: None,
                rebuild_reason: None,
                news: Some("- Reminders. - Finds faster.".into()),
            }),
            Answer::Event(crate::bundles::history::Event {
                when: 1_793_000_000,
                place: Place::Everyone,
                id: "org.example.notes".into(),
                what: crate::bundles::history::What::RolledBack,
                from: Some("1.1.0".into()),
                to: Some("1.0.0".into()),
                by: Some(0),
                note: String::new(),
            }),
            Answer::Note("updated org.example.notes 1.0.0 to 1.1.0".into()),
            Answer::Ok("installed org.example.notes 0.1.0".into()),
            Answer::Error("it is not signed".into()),
        ];
        let answers: Vec<&Answer> = lists.iter().chain(&answers).collect();
        let bytes: Vec<u8> = answers.iter().flat_map(|answer| answer.bytes()).collect();
        let mut input = io::Cursor::new(bytes);
        for answer in answers {
            assert_eq!(Answer::read(&mut input).unwrap().as_ref(), Some(answer));
        }
        assert_eq!(Answer::read(&mut input).unwrap(), None);
        // What could draw on the terminal never arrives.
        let sneaky = Answer::Sheet("a\u{1b}[2Jb\n".into()).bytes();
        let read = Answer::read(&mut io::Cursor::new(sneaky)).unwrap();
        assert_eq!(read, Some(Answer::Sheet("a[2Jb\n".into())));
        let sneaky = Answer::Error("x\ny\u{7}".into()).bytes();
        assert_eq!(sneaky, b"error x y \n");
        for bad in [
            &b"sheet 5\nab"[..],
            b"sheet x\n",
            b"maybe\n",
            b"ok fine",
            b"sheet 99999999\n",
            b"found\teveryone\torg.example.notes\tRWnope\tab\n",
            b"found\teveryone\torg.example.notes\tRWnope\tab\tnotes\tnotes\n",
            b"folder\torg.example.notes\t.previous-notes\n",
            b"folder\torg.example.notes\tnotes/x\n",
            b"folder\tnotes\tnotes\n",
            b"granted\tfiles.folder\tmaybe\t1\t-\t-\n",
            b"granted\tfiles.folder\tallow\t1\tsecrets=read\t-\n",
            b"revoked\tfiles.everything\n",
            b"available\t1000\torg.example.notes\t1\t2\tdukovo\tmaybe\n",
            b"available\t1000\torg.example.notes\t1\t2\tdukovo\tfree\t\n",
            b"event\t1\t1000\tNotes\tupdated\t-\t-\t1\t-\n",
            b"add-on\t1000\torg.nodejs.node@22\tbin/tsc\n",
            b"add-on\t1000\torg.nodejs.node@22\t/users/alice/../bob/tsc\n",
            b"add-on\t1000\tnode@22\t/users/alice/tsc\n",
            b"hit\tdukovo\torg.example.notes\t1\t0-high\tNotes\n",
            b"hit\tdukovo\torg.example.notes\t1\t2-dire\tNotes\n",
            b"hit\tdukovo\torg.example.notes\t1\tNotes\n",
        ] {
            assert!(Answer::read(&mut io::Cursor::new(bad.to_vec())).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_listed_bundles_withdrawal_is_read_strictly() {
        let row = Answer::Listed(Listed {
            place: Place::Everyone,
            id: "org.example.notes".into(),
            folder: "notes".into(),
            version: "0.1.0".into(),
            key: key(),
            when: 1_793_000_000,
            name: "Notes".into(),
            flags: Flags::None,
            catalog: None,
            held: false,
            held_since: None,
            held_by: None,
            held_reason: None,
            update: None,
            tonight: None,
            withdrawn: None,
            developed: None,
        })
        .bytes();
        let row = String::from_utf8(row).unwrap();
        let words: Vec<&str> = row.trim_end().split('\t').collect();
        // Two words before the name are the folder an app runs from, the one
        // before them is the withdrawal's reason, and four more come before
        // that: source, kind, time and whether stopped.
        let at = words.len() - 8;
        let sound = ["catalog:dukovo", "broken", "5", "false"];
        let with = |change: [&str; 4]| {
            let mut changed = words.clone();
            changed[at..at + 4].copy_from_slice(&change);
            format!("{}\n", changed.join("\t")).into_bytes()
        };
        assert!(Answer::read(&mut io::Cursor::new(with(sound))).is_ok());
        for bad in [
            ["depot:x", "-", "-", "-"],
            ["catalog:Bad Name", "broken", "5", "false"],
            ["catalog:dukovo", "evil", "5", "false"],
            ["catalog:dukovo", "broken", "soon", "false"],
            ["catalog:dukovo", "broken", "5", "maybe"],
            ["feed:someone", "broken", "5", "false"],
        ] {
            let line = with(bad);
            assert!(Answer::read(&mut io::Cursor::new(line.clone())).is_err(), "{line:?}");
        }
        for (state, path) in [("there", "notes"), ("gone", "/a/../b"), ("lost", "/a")] {
            let mut changed = words.clone();
            (changed[at + 5], changed[at + 6]) = (state, path);
            let line = format!("{}\n", changed.join("\t")).into_bytes();
            assert!(Answer::read(&mut io::Cursor::new(line)).is_err(), "{state} {path}");
        }
    }

    #[test]
    fn a_withdrawal_says_what_the_person_may_do() {
        let by = |source: Source, stopped: bool| WithdrawnBy {
            source,
            kind: if stopped { Kind::Malicious } else { Kind::Broken },
            since: 5,
            reason: "it crashes".into(),
            stopped,
        };
        let id = "org.example.notes";
        assert_eq!(
            by(Source::Catalog("dukovo".into()), false).line(id),
            "withdrawn by catalog dukovo: it crashes"
        );
        assert_eq!(
            by(Source::Catalog("dukovo".into()), true).line(id),
            "stopped by catalog dukovo: it crashes; remove it, or `bundle update \
             org.example.notes` takes a fixed version"
        );
        assert_eq!(
            by(Source::Feed(Place::Everyone), false).line(id),
            "withdrawn by its publisher's feed: it crashes"
        );
    }
}
