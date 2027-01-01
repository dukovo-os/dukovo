// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `bundle develop`: running an app from the folder it was built in, without
//! installing it (ADR 1244), and the keys of a person's other computers that
//! may sign such a folder (ADR 1252).
//!
//! bundled(8) checks the folder and keeps it ([`super::developed`]); the app
//! then runs by its ID, which ends in `.dev`, as `bundle run` runs any other.
//! Without `--news` this program becomes that `bundle run`, so that the app
//! has the terminal, its signals and its exit status. With `--news` it
//! follows it ([`follow`]), and with `--trace` it writes the app's trace
//! between the news ([`super::tracing`]).
//!
//! An app that shows windows needs a desktop. Started on one, it shows there.
//! Started over SSH, it shows on the screen its person is signed in at, which
//! authd(8) allows for a session of the same person's alone.

pub(crate) mod end;
mod follow;

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, IsTerminal, Read};
use std::os::fd::RawFd;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use dkv::develop::{FromFolder, id_of};
use manifest::bundle::{Manifest, Need};
use serde::Serialize;
use sysapi::fd::Standard;
use sysapi::signal::{self, Caught};

use super::developed::{FROM_UNNAMED, check_from};
use super::minisign::PublicKey;
use super::protocol::{Answer, DevelopKey, Develops, Request};
use super::tracing::Wanted;
use super::{USAGE, answer, ask, key, simple, tell_bundled};
use crate::args::{Arg, Args};
use crate::bundled::develop::is_allowed;
use crate::trash::service::Service;
use crate::util::{self, Fail, fail, usage};
use crate::{elevate, json, proc, sessions, signin};

/// The program that runs the app: this one, from the system's own files.
const LAUNCHER: &str = "/system/commands/bundle";
/// The option by which `bundle run` is told where the news goes.
pub(super) const NEWS_TO: &str = "news-to";
/// The most bytes read of a public key: its file has two short lines.
const KEY_MOST: u64 = 4096;
/// How the comment begins that `bundle key` and minisign give a public key's
/// file, which names no computer.
const NO_NAME: &str = "minisign public key";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Help,
    Run(Run),
    /// To add the key on the standard input, from this computer.
    AddKey(Option<String>),
    /// The keys, as one document with `json`.
    Keys {
        json: bool,
    },
    RemoveKey(String),
    /// Whether apps run from folders on this computer.
    Allow(bool),
}

/// An app to run from its folder.
#[derive(Debug, Default, PartialEq, Eq)]
struct Run {
    folder: PathBuf,
    news: bool,
    /// What of its trace comes between the news.
    trace: Option<Wanted>,
    fresh: bool,
    release_id: bool,
    /// Whether it is somebody else's package, and not a build of the
    /// person's.
    package: bool,
    command: Option<String>,
    /// The files it opens.
    open: Vec<PathBuf>,
    args: Vec<OsString>,
}

/// `bundle develop`.
pub(super) fn main(args: &mut Args) -> Result<i32, Fail> {
    match asked(args)? {
        Asked::Help => {
            println!("{USAGE}");
            Ok(0)
        }
        Asked::Run(run) => develop(&run),
        Asked::AddKey(from) => add_key(from),
        Asked::Keys { json } => list_keys(json),
        Asked::Allow(on) => simple(&Request::DevelopAllow { on }, "develop --allow"),
        Asked::RemoveKey(key) => {
            let key = PublicKey::decode(&key);
            let key = key.map_err(|why| usage(format!("--remove-key: {why}")))?;
            simple(&Request::DevelopKeyRemove { key }, "develop --remove-key")
        }
    }
}

/// Reads the command line: one of the things it does with keys, or a folder
/// and what follows it, which is the app's.
fn asked(args: &mut Args) -> Result<Asked, Fail> {
    let wrong = || usage(USAGE.into());
    let mut run = Run::default();
    let (mut add, mut keys, mut remove, mut from) = (false, false, None, None);
    let (mut json, mut allow, mut data) = (false, None, false);
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "help" => return Ok(Asked::Help),
            Arg::Long(l) if l == "news" => run.news = true,
            Arg::Long(l) if l == "trace" => {
                run.news = true;
                run.trace.get_or_insert_default();
            }
            Arg::Long(l) if l == "data" => data = true,
            Arg::Long(l) if l == "fresh" => run.fresh = true,
            Arg::Long(l) if l == "release-id" => run.release_id = true,
            Arg::Long(l) if l == "package" => run.package = true,
            Arg::Long(l) if l == "command" && run.command.is_none() => {
                run.command = Some(args.text()?);
            }
            Arg::Long(l) if l == "open" => run.open.push(args.value()?.into()),
            Arg::Long(l) if l == "add-key" => add = true,
            Arg::Long(l) if l == "from" && from.is_none() => from = Some(args.text()?),
            Arg::Long(l) if l == "keys" => keys = true,
            Arg::Long(l) if l == "json" => json = true,
            Arg::Long(l) if l == "allow" && allow.is_none() => {
                allow = Some(match args.text()?.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err(wrong()),
                });
            }
            Arg::Long(l) if l == "remove-key" && remove.is_none() => remove = Some(args.text()?),
            Arg::Operand(operand) => operands.push(operand),
            _ => return Err(wrong()),
        }
    }
    match &mut run.trace {
        Some(trace) => trace.data = data,
        None if data => return Err(wrong()),
        None => {}
    }
    if run.package && run.release_id {
        return Err(wrong());
    }
    let runs = run != Run::default() || !operands.is_empty();
    if let Some(on) = allow {
        let alone = !runs && !add && !keys && remove.is_none() && from.is_none() && !json;
        return if alone { Ok(Asked::Allow(on)) } else { Err(wrong()) };
    }
    if json && !keys {
        return Err(wrong());
    }
    match (add, keys, remove) {
        (false, false, None) if from.is_none() && !operands.is_empty() => {
            run.folder = operands.remove(0).into();
            run.args = operands;
            Ok(Asked::Run(run))
        }
        (true, false, None) if !runs => Ok(Asked::AddKey(from)),
        (false, true, None) if !runs && from.is_none() => Ok(Asked::Keys { json }),
        (false, false, Some(key)) if !runs && from.is_none() => Ok(Asked::RemoveKey(key)),
        _ => Err(wrong()),
    }
}

/// Runs the app in a folder: its exit status.
fn develop(run: &Run) -> Result<i32, Fail> {
    // As bundled opens it, through no link and from the root.
    let shown = run.folder.display().to_string();
    let folder = fs::canonicalize(&run.folder).map_err(|e| util::failed(&shown, e))?;
    let path = folder.to_str().ok_or_else(|| fail(format!("{shown}: its path is not text")))?;
    let sent = File::open(&folder).map_err(|e| util::failed(&shown, e))?;
    let opens = run.open.iter().map(|file| to_open(file)).collect::<Result<Vec<_>, _>>()?;
    // A manifest that does not read is bundled's to refuse, in its words.
    let text = fs::read_to_string(folder.join(super::MANIFEST)).unwrap_or_default();
    let manifest = manifest::bundle::from_json(&text).ok();
    let desktop = own_desktop(manifest.as_ref())?;
    // So that bundled knows the key that `bundle sign` made.
    if let Some(key) = key::own_public() {
        tell_bundled(&key).map_err(fail)?;
    }
    let what = match (run.release_id, run.package) {
        (true, _) => None,
        (false, true) => Some(FromFolder::Package),
        (false, false) => Some(FromFolder::Build),
    };
    let request = Request::Develop { path: path.into(), what, fresh: run.fresh };
    let keep = || kept(&request, &sent, &shown);
    // Root has no file service, and so hands no app anything.
    let app = if run.package && util::own_user() != 0 {
        let id = manifest.as_ref().map(|its| id_of(&its.full_id(), FromFolder::Package));
        let mut files = Service::connect()?;
        without_files(id.as_deref(), |id| files.take_back_all(id), keep, forget)?
    } else {
        keep()?
    };
    let start = |news: Option<RawFd>| {
        let mut command = Command::new(LAUNCHER);
        command.args(run_words(&app.id, run.command.as_deref(), news, run.trace));
        command.args(&run.args).args(&opens);
        if let Some(desktop) = &desktop {
            command.env("WAYLAND_DISPLAY", desktop);
        }
        command
    };
    if run.news {
        let asks = manifest.iter().flat_map(|manifest| manifest.permissions.iter());
        let asks = asks.map(|(name, _)| name.to_string()).collect();
        return follow_run(|news| start(Some(news)), asks);
    }
    Err(util::failed(&LAUNCHER, start(None).exec()))
}

/// Has bundled `keep` a package, which is to have the ID `id`, with nothing
/// that the one before it under that ID was handed, whose maker may be
/// another: `take_back` takes the files of an ID. Where they are not taken the
/// package is not there to start: bundled is not asked, or is to `forget` it.
fn without_files(
    id: Option<&str>,
    mut take_back: impl FnMut(&str) -> Result<(), Fail>,
    keep: impl FnOnce() -> Result<Develops, Fail>,
    forget: impl FnOnce(&str),
) -> Result<Develops, Fail> {
    // One without a manifest that reads has no ID, and bundled refuses it.
    id.map_or(Ok(()), &mut take_back)?;
    let app = keep()?;
    // The one before it ran until now, and may have been handed one more.
    take_back(&app.id).inspect_err(|_| forget(&app.id))?;
    Ok(app)
}

/// Has bundled run the app `id` from its folder no more.
fn forget(id: &str) {
    let remove = Request::Remove { id: id.into(), everyone: false, purge: true };
    // Why the app does not run is said already.
    if let Ok((_stream, mut input)) = ask(&remove, None) {
        let _ = answer(&mut input);
    }
}

/// The words of the `bundle run` that runs `command` of the app `id`, before
/// the app's own arguments.
fn run_words(
    id: &str,
    command: Option<&str>,
    news: Option<RawFd>,
    trace: Option<Wanted>,
) -> Vec<String> {
    let mut words = vec!["run".to_string()];
    words.extend(news.map(|number| format!("--{NEWS_TO}={number}")));
    words.extend(trace.map(|wanted| if wanted.data { "--data" } else { "--trace" }.to_string()));
    words.extend(command.map(|name| format!("--command={name}")));
    words.push(id.into());
    words
}

/// The file that the app is to open, as the desktop hands one over: by its
/// whole path, as an argument.
fn to_open(file: &std::path::Path) -> Result<PathBuf, Fail> {
    let shown = file.display();
    fs::metadata(file).map_err(|e| util::failed(&shown, e))?;
    std::path::absolute(file).map_err(|e| util::failed(&shown, e))
}

/// Has bundled keep the app in the folder `sent`, as `request` says it: what
/// it is. `shown` is the folder as the command line has it.
fn kept(request: &Request, sent: &File, shown: &str) -> Result<Develops, Fail> {
    let (_stream, mut input) = ask(request, Some(sent)).map_err(fail)?;
    let out_of_turn = || fail("bundled answered out of turn".into());
    let app = match answer(&mut input)? {
        Answer::Developed(app) => app,
        Answer::Error(why) => return Err(fail(format!("{shown}: {why}"))),
        _ => return Err(out_of_turn()),
    };
    match answer(&mut input)? {
        Answer::Ok(_) => Ok(app),
        Answer::Error(why) => Err(fail(format!("{shown}: {why}"))),
        _ => Err(out_of_turn()),
    }
}

/// Follows the run that `start` makes of an app that asks for the permissions
/// `asks`, until it ended or this program is told to end, which ends the run
/// first. The run is handed SIGUSR1 on.
fn follow_run(start: impl FnOnce(RawFd) -> Command, asks: Vec<String>) -> Result<i32, Fail> {
    static SENT: Caught = Caught::new();
    let (sent, wake) = sysapi::fd::pipe().map_err(|e| util::failed(&"a pipe", e))?;
    // A key of the terminal reaches the run as well, which may not end by it.
    let caught = sysapi::fd::set_nonblocking(&wake, true)
        .and_then(|()| SENT.wake_through(wake))
        .and_then(|()| {
            [libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGHUP, libc::SIGUSR1]
                .into_iter()
                .filter(|&signal| !signal::ignored_at_start(signal))
                .try_for_each(|signal| signal::catch(signal, &SENT, libc::SA_RESTART))
        })
        // The end of who reads the news ends the run, not this program.
        .and_then(|()| signal::ignore(libc::SIGPIPE));
    caught.map_err(|e| util::failed(&"its signals", e))?;
    // Nothing but news is written there, by whatever part of this program.
    let to = sysapi::fd::take_standard(Standard::Output)
        .map_err(|e| util::failed(&"the standard output", e))?;
    follow::follow(start, asks, &sent, &File::from(to)).map_err(|e| util::failed(&LAUNCHER, e))
}

/// The desktop that the app of `manifest` is to show its windows on, when it
/// is another than the one this program was started on: `WAYLAND_DISPLAY`.
fn own_desktop(manifest: Option<&Manifest>) -> Result<Option<String>, Fail> {
    if !elevate::own_display().is_empty() {
        return Ok(None);
    }
    let uid = sysapi::process::uid();
    let screens = || {
        let sessions = sessions::sessions(&proc::processes().unwrap_or_default());
        let theirs = sessions.into_iter().filter(|session| session.leader.user == uid);
        theirs.filter_map(|session| Some((session.leader.started_ns, session.screen?))).collect()
    };
    desktop_of(manifest, screens, &util::user_name(uid)).map_err(fail)
}

/// The desktop of the newest of `screens`, the screen sessions of `person`,
/// each by when it began and its number, for the app of `manifest`; none for
/// one that shows no windows.
fn desktop_of(
    manifest: Option<&Manifest>,
    screens: impl Fn() -> Vec<(u64, u64)>,
    person: &str,
) -> Result<Option<String>, String> {
    let Some(asked) = manifest.and_then(|manifest| manifest.permissions.get("display")) else {
        return Ok(None);
    };
    match screens().into_iter().max() {
        Some((_, number)) => Ok(Some(signin::wayland_display(number))),
        None if asked.need == Need::Required => Err(format!(
            "{person} is not signed in at this computer, so the app has no screen to show its \
             windows on: sign in at the computer itself, and run this again"
        )),
        None => Ok(None),
    }
}

/// `bundle develop --add-key`: the key on the standard input may sign the
/// folders this person runs apps from. `from` names the computer it is of.
fn add_key(from: Option<String>) -> Result<i32, Fail> {
    if let Some(from) = &from {
        check_from(from).map_err(|why| usage(format!("--from: {why}")))?;
    }
    if io::stdin().is_terminal() {
        eprintln!("Paste the public key of the other computer, as `bundle key` shows it there:");
    }
    let mut text = String::new();
    let read = if io::stdin().is_terminal() {
        io::stdin().read_line(&mut text)
    } else {
        io::stdin().take(KEY_MOST).read_to_string(&mut text)
    };
    read.map_err(|e| util::failed(&"the key", e))?;
    let key = PublicKey::read(&text).map_err(fail)?;
    let from = from.unwrap_or_else(|| name_in(&text).unwrap_or(FROM_UNNAMED).into());
    simple(&Request::DevelopKeyAdd { key, from }, "develop --add-key")
}

/// The name of a computer in the comment of `text`, a public key's file.
fn name_in(text: &str) -> Option<&str> {
    let comment = text.lines().next()?.strip_prefix("untrusted comment: ")?.trim();
    (!comment.starts_with(NO_NAME) && check_from(comment).is_ok()).then_some(comment)
}

/// `bundle develop --keys`: the keys that may sign the folders this person
/// runs apps from.
fn list_keys(json: bool) -> Result<i32, Fail> {
    let (_stream, mut input) = ask(&Request::DevelopKeys, None).map_err(fail)?;
    let mut keys = Vec::new();
    loop {
        match answer(&mut input)? {
            Answer::DevelopKey(key) => keys.push(key),
            Answer::Ok(_) => break,
            Answer::Error(why) => return Err(fail(why)),
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
    if json {
        json::print(&Keys::of(&keys, is_allowed()))?;
        return Ok(0);
    }
    if keys.is_empty() {
        println!("no key signs apps you run from folders: `bundle key` makes yours");
    }
    for key in &keys {
        println!("{}", key_line(key));
    }
    Ok(0)
}

/// What `bundle develop --keys --json` says.
#[derive(Serialize)]
struct Keys {
    /// Whether apps run from folders on this computer.
    allowed: bool,
    keys: Vec<KeyDetails>,
}

/// A key that may sign the folder of an app: this computer's own, of which
/// `from` and `added` are `null`, or one that was added.
#[derive(Serialize)]
struct KeyDetails {
    key: String,
    from: Option<String>,
    added: Option<String>,
}

impl Keys {
    fn of(keys: &[DevelopKey], allowed: bool) -> Keys {
        let one = |DevelopKey { key, added }: &DevelopKey| {
            let (from, when) = added.clone().unzip();
            let when = when.and_then(|when| i64::try_from(when).ok());
            KeyDetails { key: key.encoded(), from, added: when.map(json::time) }
        };
        Keys { allowed, keys: keys.iter().map(one).collect() }
    }
}

/// A key as `bundle develop --keys` lists it.
fn key_line(DevelopKey { key, added }: &DevelopKey) -> String {
    let whose = added.as_ref().map_or_else(
        || "this computer's own".to_string(),
        |(from, when)| {
            let day = i64::try_from(*when).unwrap_or(0);
            format!("{from}, added {}", util::time_text(day, "%Y-%m-%d", true))
        },
    );
    format!("{}  {whose}", key.encoded())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundles::developed::testing;

    fn read(line: &[&str]) -> Result<Asked, String> {
        let items = line.iter().map(OsString::from).collect();
        asked(&mut Args::new("bundle", items)).map_err(|why| why.message)
    }

    #[test]
    fn a_package_is_not_there_to_start_while_the_files_of_another_are_not_taken_back() {
        const ID: &str = "org.example.notes.dev-package";
        // docd takes files back `takes` times, and what is done in what order.
        let done = |takes: usize, id: Option<&str>| {
            let steps = std::cell::RefCell::new(Vec::new());
            let step = |what: &str, id: &str| {
                assert_eq!(id, ID);
                steps.borrow_mut().push(what.to_string());
            };
            let mut left = takes;
            let take_back = |id: &str| {
                step("take back", id);
                let taken = left.checked_sub(1).ok_or_else(|| fail("docd is busy".into()))?;
                left = taken;
                Ok(())
            };
            let keep = || {
                step("keep", ID);
                Ok(Develops { id: ID.into(), version: "1".into(), name: "Notes".into() })
            };
            let runs = without_files(id, take_back, keep, |id| step("forget", id)).is_ok();
            (runs, steps.into_inner().join(", "))
        };
        assert_eq!(done(2, Some(ID)), (true, "take back, keep, take back".into()));
        assert_eq!(done(0, Some(ID)), (false, "take back".into()));
        assert_eq!(done(1, Some(ID)), (false, "take back, keep, take back, forget".into()));
        assert_eq!(done(0, None), (false, "keep, take back, forget".into()));
    }

    #[test]
    fn a_folder_comes_first_and_what_follows_it_is_the_apps() {
        assert_eq!(
            read(&[
                "notes",
                "--news",
                "--fresh",
                "--open",
                "a.txt",
                "--open=b.txt",
                "--command",
                "edit",
                "--release-id",
                "--",
                "-x",
                "--news",
            ]),
            Ok(Asked::Run(Run {
                folder: "notes".into(),
                news: true,
                trace: None,
                fresh: true,
                release_id: true,
                package: false,
                command: Some("edit".into()),
                open: vec!["a.txt".into(), "b.txt".into()],
                args: vec!["-x".into(), "--news".into()],
            }))
        );
        let plain = Run { folder: ".".into(), ..Run::default() };
        assert_eq!(read(&["."]), Ok(Asked::Run(plain)));
        let package = Run { folder: ".".into(), package: true, ..Run::default() };
        assert_eq!(read(&[".", "--package"]), Ok(Asked::Run(package)));
        assert!(read(&[".", "--package", "--release-id"]).is_err());
    }

    #[test]
    fn a_trace_comes_with_the_news_and_has_data_only_if_it_is_asked_for() {
        let run = |trace| Run { folder: ".".into(), news: true, trace, ..Run::default() };
        let wants = |data| Ok(Asked::Run(run(Some(Wanted { data }))));
        assert_eq!(read(&["--trace", "."]), wants(false));
        assert_eq!(read(&["--data", "--news", ".", "--trace"]), wants(true));
        assert!(read(&["--data", "."]).is_err());
        assert!(read(&["--trace"]).is_err());
    }

    #[test]
    fn keys_are_added_listed_and_removed_one_way_at_a_time() {
        assert_eq!(read(&["--add-key"]), Ok(Asked::AddKey(None)));
        let from = Some("laptop".to_string());
        assert_eq!(read(&["--add-key", "--from", "laptop"]), Ok(Asked::AddKey(from)));
        assert_eq!(read(&["--keys"]), Ok(Asked::Keys { json: false }));
        assert_eq!(read(&["--keys", "--json"]), Ok(Asked::Keys { json: true }));
        assert_eq!(read(&["--allow", "off"]), Ok(Asked::Allow(false)));
        assert_eq!(read(&["--remove-key", "RWx"]), Ok(Asked::RemoveKey("RWx".into())));
        assert_eq!(read(&["--help"]), Ok(Asked::Help));
        for wrong in [
            &[][..],
            &["--news"],
            &["--keys", "--add-key"],
            &["--keys", "notes"],
            &["--add-key", "--json"],
            &["--json", "notes"],
            &["--allow", "no"],
            &["--allow", "on", "--keys"],
            &["--allow", "on", "notes"],
            &["--add-key", "--news"],
            &["--keys", "--from", "laptop"],
            &["notes", "--from", "laptop"],
            &["notes", "--what"],
        ] {
            assert!(read(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn the_keys_document_holds_its_fields() {
        let key = |random| testing::key(random).public();
        let own = DevelopKey { key: key(1), added: None };
        let laptop =
            DevelopKey { key: key(2), added: Some(("Alex's laptop".into(), 1_797_768_000)) };
        let line = json::line(&Keys::of(&[own, laptop], true)).unwrap();
        json::assert_golden(&line, include_str!("../../tests/json/bundle-develop-keys.json"));
    }

    #[test]
    fn the_run_has_the_apps_id_last() {
        assert_eq!(run_words("a.b.dev", None, None, None), ["run", "a.b.dev"]);
        assert_eq!(
            run_words("a.b.dev", Some("edit"), Some(7), None),
            ["run", "--news-to=7", "--command=edit", "a.b.dev"]
        );
        for (data, word) in [(false, "--trace"), (true, "--data")] {
            let words = run_words("a.b.dev", None, Some(7), Some(Wanted { data }));
            assert_eq!(words, ["run", "--news-to=7", word, "a.b.dev"]);
        }
    }

    #[test]
    fn an_app_shows_on_the_screen_its_person_signed_in_at_last() {
        let read = |need: &str| {
            let asks =
                format!(",\n  \"permissions\": {{ \"display\": {{ \"need\": \"{need}\" }} }}");
            manifest::bundle::from_json(&testing::manifest(&asks)).unwrap()
        };
        let (required, optional) = (read("required"), read("optional"));
        let two = || vec![(40, 9), (70, 4)];
        let display = Ok(Some("/system/live/authd/screens/4/wayland-0".to_string()));
        assert_eq!(desktop_of(Some(&required), two, "alex"), display);
        assert_eq!(desktop_of(Some(&optional), two, "alex"), display);
        let why = desktop_of(Some(&required), Vec::new, "alex").unwrap_err();
        assert!(why.starts_with("alex is not signed in at this computer"), "{why}");
        assert!(why.contains("run this again"), "{why}");
        // One that does without windows runs without, as does one that has none.
        assert_eq!(desktop_of(Some(&optional), Vec::new, "alex"), Ok(None));
        let none = manifest::bundle::from_json(&testing::manifest("")).unwrap();
        assert_eq!(desktop_of(Some(&none), two, "alex"), Ok(None));
        assert_eq!(desktop_of(None, two, "alex"), Ok(None));
    }

    #[test]
    fn a_key_is_named_by_its_comment_unless_that_names_no_computer() {
        assert_eq!(name_in("untrusted comment: laptop\nRWx\n"), Some("laptop"));
        for text in [
            "RWx\n",
            "",
            "untrusted comment: \nRWx",
            "untrusted comment: minisign public key 0A1B\nRWx",
            "untrusted comment: a\u{202e}b\nRWx",
        ] {
            assert_eq!(name_in(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_key_is_listed_with_the_computer_it_came_from() {
        let key = testing::key(1).public();
        let own = key_line(&DevelopKey { key, added: None });
        assert_eq!(own, format!("{}  this computer's own", key.encoded()));
        let added = key_line(&DevelopKey { key, added: Some(("laptop".into(), 1_793_000_000)) });
        assert!(added.ends_with("  laptop, added 2026-10-26"), "{added}");
    }
}
