// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The box for an AI client that runs in a terminal (ADR 1311): what a
//! program in it sees, and what bundle(1) does differently in one.
//!
//! `actions box` becomes `bundle run-box` with the box as JSON ([`main`]).
//! That process is the box's runner: it lays out the view ([`layout`]),
//! which has the system, the applications, a home folder of the box's own
//! and the folders the person picked; makes it, a resource domain, a network
//! space and a terminal, and starts the program in them ([`kernel`]); relays
//! that terminal to the person's ([`terminal`]), but for what a terminal
//! would do beyond showing text ([`written`]); and ends all that is left in
//! the box when the program ends, as a process of its own does if the runner
//! is killed. A socket of the runner's
//! ([`relay`]) finds bundles for programs in the box and does nothing else.
//!
//! A program in a box finds [`MARK`] ([`inside`]). There a bundle's program
//! is one of the box: `bundle` runs it in place, with no question and no
//! sandbox of its own, since it has nothing that the box does not have. A
//! Linux bundle's program has a Linux view made of the box's ([`in_linux`]).
//!
//! What a box does not have is what [`layout`] does not name. If a program
//! misses something in a box, look there; if it reaches too much, the boot
//! test `box-programs` has a try for each way out.

mod kernel;
pub(super) mod other_names;
mod relay;
mod terminal;
mod written;

use std::path::Path;
use std::sync::OnceLock;

use actions::boxes::{self, BOX_MOST, Boxed, Boxes, MARK, PROGRAMS, shortened};

use super::guarded::Guarded;
use super::run::{caller_environment, environment, own_folder};
use crate::args::{Arg, Args};
use crate::bundled;
use crate::linux::view::{Attach, Source, View};
use crate::util::{Fail, fail, usage};

/// The word `actions box` starts the runner by.
pub(super) const WORD: &str = "run-box";

/// What a program in a box says that needs more than a box has.
pub(crate) const OUTSIDE: &str = "Not from a box. An administrator can do it outside.";

/// The box's own places, for a program in it that makes a view: a view's
/// own folder goes into no other view, so each has a second name here.
const HOME_AT: &str = "/system/live/box/home";
const DEVICES_AT: &str = "/system/live/box/devices";

/// Where the box's resolver is told, when it has the internet: its own
/// gateway, which passes names on to the computer's resolver.
const RESOLVER_AT: &str = "/system/live/resolved";
const RESOLVER: &str = "nameserver 10.88.0.1\n";

/// The desktops' folders, each with the sockets of one.
const SCREENS: &str = sysapi::desktop::SCREENS;

/// What of the system every box has, each with whether it may be changed:
/// no `/system/live` but the network's file, and of the devices those that
/// every program needs. `/devices/fuse` serves Linux programs their `/proc`.
const SYSTEM: [(&str, bool); 13] = [
    ("/system/commands", false),
    ("/system/libraries", false),
    ("/system/resources", false),
    ("/system/settings", false),
    ("/system/live/network", false),
    ("/kernel", false),
    ("/applications", false),
    ("/devices/null", true),
    ("/devices/zero", false),
    ("/devices/random", false),
    ("/devices/urandom", false),
    ("/devices/memory", true),
    ("/devices/fuse", true),
];

/// What a place of the view leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum From {
    /// A file or folder of the computer's.
    Path(String),
    /// These names alone of a folder of the computer's.
    Names(String, &'static str),
    /// The box's own pseudo-terminals.
    Terminals,
    /// The processes of the box.
    Processes,
}

/// A place of the box's view. Each is locked, so that no view that a
/// program in the box makes shows what lies beneath.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Laid {
    at: String,
    from: From,
    write: bool,
    /// It goes under the view's own folder, for what comes after in it.
    under: bool,
    /// It is of the person's: the box reaches no socket there (ADR 1482).
    given: bool,
}

impl Laid {
    /// It, of the person's.
    fn given(self) -> Laid {
        Laid { given: true, ..self }
    }
}

/// Refuses a box with a folder of which a box finds nothing. By its name in
/// the home [`boxes::usable`] refuses such a one already, but `~/.ssh` may be
/// a link to the folder that was picked.
fn check_hidden(boxed: &Boxed, guarded: &Guarded, home: &str) -> Result<(), String> {
    let hidden = boxed.folders.iter().find(|folder| guarded.hides(&folder.path));
    hidden.map_or(Ok(()), |folder| {
        let folder = shortened(&folder.path, home);
        Err(format!("{folder} is where your keys or your boxes are: no box has it"))
    })
}

/// What the runner makes for one run, below a folder of its own.
struct Places<'a> {
    /// The person's home, by its real path.
    home: &'a str,
    /// The home folder that is kept with the box.
    own_home: &'a str,
    /// The runner's folder: `tmp`, `bundled`, `resolved` and `box.json`.
    private: &'a str,
    /// The folder of the desktop's sockets, if it is started from one.
    screen: Option<&'a str>,
}

fn laid(at: &str, from: &str, write: bool) -> Laid {
    placed(at, From::Path(from.into()), write)
}

fn placed(at: &str, from: From, write: bool) -> Laid {
    Laid { at: at.into(), from, write, under: false, given: false }
}

/// The view of `boxed`, in the order it is laid out. `there` says whether a
/// path of the computer's is.
fn layout(
    boxed: &Boxed,
    places: &Places<'_>,
    guarded: &Guarded,
    there: impl Fn(&str) -> bool,
) -> Vec<Laid> {
    let Places { home, own_home, private, screen } = *places;
    let system = SYSTEM.iter().filter(|(path, _)| there(path));
    let mut view: Vec<Laid> = system.map(|(path, write)| laid(path, path, *write)).collect();
    view.push(placed("/processes", From::Processes, false));
    view.push(placed("/devices/pts", From::Terminals, true));
    view.push(placed(DEVICES_AT, From::Names("/devices".into(), "tty"), true));
    view.push(laid(MARK, &format!("{private}/box.json"), false));
    view.push(laid(HOME_AT, own_home, true));
    view.push(laid("/tmp", &format!("{private}/tmp"), true));
    view.push(laid("/system/live/bundled", &format!("{private}/bundled"), false));
    if boxed.internet {
        view.push(laid(RESOLVER_AT, &format!("{private}/resolved"), false));
    }
    if let Some(screen) = screen {
        view.push(placed(screen, From::Names(screen.into(), actions::SOCKET), false));
    }
    view.push(Laid { under: true, ..laid(home, own_home, true) });
    let programs = format!("{home}/{PROGRAMS}");
    if there(&programs) {
        view.push(laid(&programs, &programs, false).given());
    }
    let given: Vec<(String, bool)> =
        boxed.folders.iter().map(|folder| (folder.path.clone(), folder.write)).collect();
    for (path, write) in &given {
        // A place that is guarded is hidden or read alone also in a folder
        // the box only reads, as a key is no less a key there.
        let shown = guarded.within(path, &given);
        let whole = shown.first().is_some_and(|first| first.at == *path);
        view.push(Laid {
            under: !shown.is_empty() && !whole,
            ..laid(path, path, *write && !whole).given()
        });
        for place in shown.iter().filter(|_| !whole) {
            view.push(Laid {
                under: place.how.is_under(),
                ..laid(&place.at, &place.from, place.how.is_way() && *write).given()
            });
        }
    }
    view
}

/// The box this program runs in, if it is in one.
pub(crate) fn inside() -> Option<&'static Boxed> {
    static INSIDE: OnceLock<Option<Boxed>> = OnceLock::new();
    let read = || {
        let json = std::fs::read(MARK).ok()?;
        // The runner wrote it, and no program of the box can.
        Boxed::read(json.trim_ascii()).ok()
    };
    INSIDE.get_or_init(read).as_ref()
}

/// Changes `view`, a Linux program's, for a run in `boxed`, whose home
/// folder is `home`: the home and the terminal from the box's second names
/// for them, and each of the box's folders on top.
pub(crate) fn in_linux(view: &mut View, boxed: &Boxed, home: &str, guarded: &Guarded) {
    let of_box = |attach: &Attach| {
        let person = matches!(attach.source, Source::Person(_));
        person && boxed.folders.iter().any(|folder| boxes::is_within(&attach.at, &folder.path))
    };
    view.attaches.retain(|attach| !of_box(attach));
    for attach in &mut view.attaches {
        match &mut attach.source {
            Source::Person(path) if path == home => {
                *path = HOME_AT.into();
                (attach.under, attach.locked) = (true, true);
            }
            Source::Names { folder, .. } if folder == "/devices" => *folder = DEVICES_AT.into(),
            _ => {}
        }
    }
    let mut add = |path: &str, write: bool| {
        view.attaches.push(Attach {
            at: path.into(),
            source: Source::Person(path.into()),
            write,
            under: false,
            locked: true,
            given: true,
        });
    };
    let programs = format!("{home}/{PROGRAMS}");
    if Path::new(&programs).is_dir() {
        add(&programs, false);
    }
    let given: Vec<(String, bool)> =
        boxed.folders.iter().map(|folder| (folder.path.clone(), folder.write)).collect();
    for (path, write) in &given {
        let shown = guarded.within(path, &given);
        if shown.is_empty() || shown[0].at == *path {
            add(path, *write && shown.is_empty());
        } else {
            view.notes.push(format!(
                "{} is not given to a Linux program in a box: files that decide what starts are \
                 in it",
                shortened(path, home)
            ));
        }
    }
}

/// The folder where the box's program starts: the one `actions box` was
/// typed in if the box has it, else the first of its folders.
fn starts_in(boxed: &Boxed, here: Option<&str>) -> String {
    let has = |here: &&str| boxed.folders.iter().any(|f| boxes::is_within(here, &f.path));
    let first = boxed.folders.first().map_or("/", |folder| folder.path.as_str());
    here.filter(has).unwrap_or(first).into()
}

/// The environment in the box: a clean one, as an app's, with the person's
/// commands and the box's name before each line of its shell. Nothing leads
/// to an SSH agent, a keyring or a desktop.
fn box_environment(
    boxed: &Boxed,
    user: &accounts::User,
    home: &str,
    caller: &[(String, String)],
) -> Vec<String> {
    let mut env = environment(user, home, caller);
    env.retain(|entry| !entry.starts_with("PATH="));
    env.push(format!(
        "PATH={home}/.local/bin:/system/commands:/applications/commands:{home}/{PROGRAMS}/commands"
    ));
    env.push(format!("PS1={}:\\w$ ", boxed.name));
    env
}

/// The arguments of the shell that starts the program, which it finds as a
/// line typed in the box would, or of the shell that is the program.
fn arguments(boxed: &Boxed) -> Vec<String> {
    if boxed.program.is_empty() {
        return vec!["nukesh".into()];
    }
    let words = ["nukesh", "-c", terminal::START, "nukesh"].map(String::from);
    words.into_iter().chain(boxed.program.iter().cloned()).collect()
}

/// The folder of the desktop's sockets that the caller's environment names,
/// if it is one of the system's.
fn screen_of(caller: &[(String, String)]) -> Option<String> {
    let of = |name: &str| caller.iter().find(|(n, _)| n == name).map(|(_, value)| value.as_str());
    let display = Path::new(of("XDG_RUNTIME_DIR").unwrap_or("/")).join(of("WAYLAND_DISPLAY")?);
    let folder = std::fs::canonicalize(display.parent()?).ok()?;
    let folder = folder.to_str()?;
    let number = folder.strip_prefix(SCREENS)?.strip_prefix('/')?;
    let whole = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    whole.then(|| folder.to_owned())
}

/// The runner's folder, which goes with the run.
struct Private(String);

impl Private {
    /// Makes it in the person's `/tmp`, for `boxed`.
    fn make(boxed: &Boxed, uid: u32) -> Result<Private, String> {
        let private = Private(format!("/tmp/.box-{}", std::process::id()));
        // What a run of the same number left that was killed.
        let _ = std::fs::remove_dir_all(&private.0);
        own_folder(&private.0, uid)?;
        for name in ["tmp", "bundled", "resolved"] {
            own_folder(&private.at(name), uid)?;
        }
        let write = |name: &str, text: &str| {
            let path = private.at(name);
            std::fs::write(&path, text).map_err(|err| format!("{path}: {err}"))
        };
        write("box.json", &boxed.json()?)?;
        write("resolved/resolv.conf", RESOLVER)?;
        Ok(private)
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.0)
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        // What stays is in the person's own /tmp, which goes with their
        // session.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `bundle run-box JSON`, which `actions box` becomes: runs the box, and
/// ends as its program did.
///
/// # Errors
///
/// Why the box does not start, in words for the person.
pub(super) fn main(args: &mut Args) -> Result<i32, Fail> {
    let mut json = None;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(word) if json.is_none() => json = word.into_string().ok(),
            _ => return Err(usage("run-box is what actions box starts".into())),
        }
    }
    let json = json.filter(|json| json.len() <= BOX_MOST);
    let json = json.ok_or_else(|| usage("run-box takes a box".into()))?;
    let boxed = Boxed::read(json.as_bytes()).map_err(|why| usage(format!("run-box: {why}")))?;
    if inside().is_some() {
        return Err(fail("not from a box: a box is started outside of one".into()));
    }
    run(&boxed).map_err(|why| fail(format!("the box {} cannot start: {why}", boxed.name)))
}

fn run(boxed: &Boxed) -> Result<i32, String> {
    let uid = sysapi::process::uid();
    if uid == 0 {
        return Err("it would have the system's rights: start it without elevate".into());
    }
    let user = bundled::account(uid)?;
    let home = std::fs::canonicalize(&user.home).map_err(|err| format!("{}: {err}", user.home))?;
    let home = home.to_str().ok_or("your home folder's name is no text")?;
    for folder in &boxed.folders {
        if boxes::usable(Path::new(&folder.path), home)? != folder.path {
            return Err(format!("{} leads through a link", folder.path));
        }
    }
    let kept = Boxes::of(home);
    let _held = kept.hold(&boxed.name)?;
    let own_home = kept.home(&boxed.name);
    let own_home = own_home.to_str().ok_or("the box's home folder's name is no text")?;
    super::guarded::make_folders(home);
    for why in super::guarded::leave_one_name(home) {
        eprintln!("bundle: a program in the box may change this file by its other name: {why}");
    }
    let guarded = Guarded::of_box(home);
    check_hidden(boxed, &guarded, home)?;
    let says = |why: String| eprintln!("bundle: {why}");
    other_names::check(&boxed.folders, home, other_names::Most::OF_A_START, says)
        .map_err(other_names::Not::words)?;
    let private = Private::make(boxed, uid)?;
    let caller = caller_environment();
    let screen = screen_of(&caller);
    let places = Places { home, own_home, private: &private.0, screen: screen.as_deref() };
    let there = |path: &str| std::fs::symlink_metadata(path).is_ok();
    let view = layout(boxed, &places, &guarded, there);
    let here = std::env::current_dir().ok();
    let start = kernel::Start {
        view: &view,
        arguments: &arguments(boxed),
        environment: &box_environment(boxed, &user, home, &caller),
        folder: &starts_in(boxed, here.as_deref().and_then(Path::to_str)),
        internet: boxed.internet,
    };
    kernel::run(&start, || relay::serve(&private.at("bundled")))
}

#[cfg(test)]
pub(super) mod tests;
