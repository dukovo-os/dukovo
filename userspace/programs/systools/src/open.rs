// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! open(1): opens files, folders and links with the apps that the person has
//! for them (ADR 0760), as a double press in Atlas does.
//!
//! bundled(8) knows the apps and what was chosen. docd(8) hands a file to
//! its app, and this program starts that, since docd has no screen to start
//! one on. **Nothing that is opened runs**: a program, a script or a bundle is
//! said to be one, and left (ADR 1228).
//!
//! Where there is no desktop, at a console or over SSH, only what runs in a
//! terminal opens anything, and it does in this one.

mod said;
mod start;
#[cfg(test)]
mod tests;
mod things;

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, IsTerminal};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::FileTypeExt;
use std::path::PathBuf;

use file_types::{ANYTHING, Look, Opening};
use file_work::apps::{self, Manage, NotOpened, NotOpenedWhy, Open, Refused, With};
use file_work::split;
use launchers::openers::{self, At, Opener, Openers};

use crate::args::{Arg, Args};
use crate::bundles;
use crate::bundles::protocol::{Answer, Request};
use crate::elevate;
use crate::trash::service::{self, Service};
use crate::util::{self, Fail, fail, usage};
use said::shown;
use start::Starts;
use things::{Thing, thing};

/// The exit status where nothing here can show what was to be opened.
const NO_DESKTOP: i32 = 3;

/// What is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Does {
    #[default]
    Open,
    Explain,
    Default,
}

/// The options that go with it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    does: Does,
    /// The app to open with.
    with: Option<String>,
    /// Waits until what was started has ended.
    wait: bool,
    /// Takes back what was chosen.
    clear: bool,
    /// Chooses for everyone.
    everyone: bool,
}

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let (options, operands) = options(args)?;
    match (options.does, operands.as_slice()) {
        (_, []) => Err(usage("nothing to open given".into())),
        (Does::Open, things) => open(things, options.with.as_deref(), options.wait),
        (Does::Explain, [thing]) => explain(thing),
        (Does::Explain, _) => Err(usage("--explain takes one file, link or kind".into())),
        (Does::Default, [kind]) if options.clear => choose(&word(kind)?, None, options.everyone),
        (Does::Default, [kind]) => kind_explained(&word(kind)?, Screen::here()),
        (Does::Default, [kind, app]) if !options.clear => {
            choose(&word(kind)?, Some(&word(app)?), options.everyone)
        }
        (Does::Default, _) => Err(usage("--default takes a kind, and an app or --clear".into())),
    }
}

/// What the command line `args` asks for, and its operands.
fn options(args: &mut Args) -> Result<(Options, Vec<OsString>), Fail> {
    let (mut options, mut operands) = (Options::default(), Vec::new());
    while let Some(arg) = args.next()? {
        let does = match &arg {
            Arg::Operand(operand) => {
                operands.push(operand.clone());
                continue;
            }
            Arg::Long(long) => match long.as_str() {
                "with" => {
                    options.with = Some(word(&args.value()?)?);
                    continue;
                }
                "wait" => {
                    options.wait = true;
                    continue;
                }
                "clear" => {
                    options.clear = true;
                    continue;
                }
                "for-everyone" => {
                    options.everyone = true;
                    continue;
                }
                "explain" => Does::Explain,
                "default" => Does::Default,
                _ => return Err(args.unknown(&arg)),
            },
            Arg::Short(_) => return Err(args.unknown(&arg)),
        };
        if options.does != Does::Open && options.does != does {
            return Err(usage("--explain and --default do not go together".into()));
        }
        options.does = does;
    }
    if options.does != Does::Open && (options.with.is_some() || options.wait) {
        return Err(usage("--with and --wait go with what is opened".into()));
    }
    if options.does != Does::Default && (options.clear || options.everyone) {
        return Err(usage("--clear and --for-everyone go with --default".into()));
    }
    Ok((options, operands))
}

/// An operand that is no path.
fn word(operand: &OsString) -> Result<String, Fail> {
    let word = operand.to_str().ok_or_else(|| usage("a kind or an app is not UTF-8".into()))?;
    Ok(word.to_owned())
}

/// Where what is opened can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    /// On the person's desktop, which this was started in.
    Desktop,
    /// In this terminal alone.
    Terminal,
    /// Nowhere: this has no terminal either.
    None,
}

impl Screen {
    fn here() -> Screen {
        let desktop = PathBuf::from(OsString::from_vec(elevate::own_display()));
        if desktop.metadata().is_ok_and(|found| found.file_type().is_socket()) {
            Screen::Desktop
        } else if io::stdin().is_terminal() && io::stdout().is_terminal() {
            Screen::Terminal
        } else {
            Screen::None
        }
    }

    fn at(self) -> At {
        if self == Screen::Desktop { At::Desktop } else { At::Console }
    }

    /// Whether `opener` can show here.
    fn shows(self, opener: &Opener) -> bool {
        match self {
            Screen::Desktop => true,
            Screen::Terminal => opener.terminal,
            Screen::None => false,
        }
    }
}

// Opening.

/// What became of the operands so far.
#[derive(Default)]
struct Opened {
    code: i32,
    starts: Vec<Starts>,
}

impl Opened {
    /// `what` is not opened, for the reason `why`.
    fn not(&mut self, what: &str, why: &str) {
        complain(&format!("{}: {why}", shown(what)));
        self.code = self.code.max(1);
    }

    /// Something was not opened, as `why` says.
    fn failed(&mut self, why: &Fail) {
        complain(&why.message);
        self.code = self.code.max(why.code);
    }

    /// `what` needs a desktop, and there is none here.
    fn no_desktop(&mut self, what: &str, why: &str) {
        self.not(what, why);
        self.code = NO_DESKTOP;
    }
}

/// `open THING...`. What cannot be opened is said, and the others are.
fn open(words: &[OsString], with: Option<&str>, wait: bool) -> Result<i32, Fail> {
    let screen = Screen::here();
    let mut opened = Opened::default();
    let with = with.map(|app| named(app, &every()?)).transpose()?;
    let (mut folders, mut files) = (Vec::new(), Vec::new());
    for word in words {
        match thing(word) {
            Ok(Thing::Folder(folder)) if with.is_none() => folders.push(folder),
            Ok(Thing::Folder(path) | Thing::File(path)) => files.push(path),
            Ok(Thing::Link { scheme, link }) => {
                if let Err(why) = follow(&scheme, link, with.as_ref(), screen, &mut opened) {
                    opened.failed(&why);
                }
            }
            Err(why) => opened.not(&word.to_string_lossy(), &why),
        }
    }
    if screen == Screen::Desktop {
        if !folders.is_empty() {
            opened.starts.push(Starts::atlas(folders));
        }
        hand(files, with.as_ref().map(with_of), &mut opened);
    } else {
        for folder in folders {
            opened.no_desktop(&folder, "a folder opens in Atlas, and there is no desktop here");
        }
        in_terminal(files, with.as_ref(), screen, &mut opened);
    }
    for starts in opened.starts {
        if let Err(why) = starts.start(screen, wait) {
            complain(&why);
            opened.code = opened.code.max(1);
        }
    }
    Ok(opened.code)
}

/// Opens the link `link`.
fn follow(
    scheme: &str,
    link: String,
    with: Option<&Opener>,
    screen: Screen,
    opened: &mut Opened,
) -> Result<(), Fail> {
    let openers = one(scheme, None, screen.at())?;
    let opener = match with {
        Some(with) => openers.apps.iter().find(|opener| opener.launcher == with.launcher),
        None => openers.first(),
    };
    match (opener, with) {
        (Some(opener), _) if screen.shows(opener) => {
            opened.starts.push(Starts::app(opener, vec![link]));
        }
        (None, Some(with)) => {
            opened.not(&link, &format!("{} does not open {scheme}: links", with.name));
        }
        _ if screen != Screen::Desktop => {
            opened.no_desktop(
                &link,
                "nothing that runs in a terminal opens it, and there is no \
                                      desktop here",
            );
        }
        _ => opened.not(&link, &said::no_app(&openers)),
    }
    Ok(())
}

/// Has docd hand `files` to the apps that open them, or to `with` alone.
fn hand(files: Vec<String>, with: Option<With>, opened: &mut Opened) {
    if files.is_empty() {
        return;
    }
    let opens = match handed(Open { files, with, read_only: false }) {
        Ok(opens) => opens,
        Err(why) => return opened.failed(&why),
    };
    opened.starts.extend(opens.starts.into_iter().map(Starts::handed));
    for NotOpened { file, why } in opens.left {
        let said = match why {
            NotOpenedWhy::Acts(_) => acts(&file, opened),
            NotOpenedWhy::NoApp(kind) => {
                let name = split(&file).map(|(_, name)| name);
                let openers = one(&kind, name, At::Desktop);
                openers.map(|openers| opened.not(&file, &said::no_app(&openers)))
            }
            NotOpenedWhy::Failed(why) => {
                opened.not(&file, service::why(&why));
                Ok(())
            }
        };
        if let Err(why) = said {
            opened.failed(&why);
        }
    }
}

/// What docd says to `open`.
fn handed(open: Open) -> Result<apps::Opens, Fail> {
    match Service::connect()?.manage(Manage::Open(open))? {
        apps::Answer::Opens(opens) => Ok(opens),
        apps::Answer::Refused(Refused::TooMany) => {
            Err(fail(format!("at most {} files at once", apps::FILES_MAX)))
        }
        apps::Answer::Refused(Refused::Failed(why)) => Err(fail(service::why(&why).into())),
        _ => Err(fail("the file service did not understand".into())),
    }
}

/// Opens `files` in this terminal, with `with` if there is one. bundled says
/// which of the programs of a terminal opens each, and docd hands it over.
fn in_terminal(files: Vec<String>, with: Option<&Opener>, screen: Screen, opened: &mut Opened) {
    let mut goes: Vec<(Opener, Vec<String>)> = Vec::new();
    for file in files {
        let opener = match with {
            Some(with) => Ok(Some(with.clone())),
            None => opener_in_terminal(&file, opened),
        };
        let opener = match opener {
            Ok(Some(opener)) => opener,
            Ok(None) => continue,
            Err(why) => {
                opened.failed(&why);
                continue;
            }
        };
        if !screen.shows(&opener) {
            let why = match screen {
                Screen::None => "there is no desktop and no terminal here to show it on".into(),
                _ => format!("{} opens in a window, and there is no desktop here", opener.name),
            };
            opened.no_desktop(&file, &why);
            continue;
        }
        match goes.iter_mut().find(|(other, _)| other.launcher == opener.launcher) {
            Some((_, files)) => files.push(file),
            None => goes.push((opener, vec![file])),
        }
    }
    for (opener, files) in goes {
        hand(files, Some(with_of(&opener)), opened);
    }
}

/// The program of a terminal that opens `file`, or none if that was said.
fn opener_in_terminal(file: &str, opened: &mut Opened) -> Result<Option<Opener>, Fail> {
    let (name, look) = match look(file) {
        Ok(look) => look,
        Err(why) => {
            opened.not(file, &why);
            return Ok(None);
        }
    };
    if look.opening != Opening::App {
        return acts(file, opened).map(|()| None);
    }
    let openers = one(look.opened_as(), Some(&name), At::Console)?;
    if openers.first().is_none() {
        opened.no_desktop(file, &said::no_terminal_app(&openers));
    }
    Ok(openers.first().cloned())
}

/// Says what the file `file` is, which does something itself, or follows the
/// link in it.
fn acts(file: &str, opened: &mut Opened) -> Result<(), Fail> {
    let look = match look(file) {
        Ok((_, look)) => look,
        Err(why) => {
            opened.not(file, &why);
            return Ok(());
        }
    };
    match look.link.as_deref().map(|link| thing(link.as_ref())) {
        Some(Ok(Thing::Link { scheme, link })) => {
            follow(&scheme, link, None, Screen::here(), opened)
        }
        _ => {
            opened.not(file, &said::acts(file, &look));
            Ok(())
        }
    }
}

/// The name of the file at `path`, and what it is.
fn look(path: &str) -> Result<(String, Look<'static>), String> {
    let (_, name) = split(path).ok_or("it is a folder")?;
    // A pipe would be waited for until somebody writes to it.
    if !fs::metadata(path).map_err(|e| util::strip_os_error(&e))?.is_file() {
        return Err("it is no file but a device, a pipe or a socket".into());
    }
    let file = File::open(path).map_err(|e| util::strip_os_error(&e))?;
    let look = Look::at(file_types::system(), &file, name).map_err(|e| util::strip_os_error(&e))?;
    Ok((name.to_owned(), look))
}

// Asking bundled.

/// The apps for `of`, a kind and a file's name, or with none for every kind.
fn openers(of: Option<(&str, Option<&str>)>, at: At) -> Result<Vec<Openers>, Fail> {
    let of = of.map(|(kind, name)| (kind.to_owned(), name.map(str::to_owned)));
    let (_stream, mut input) = bundles::ask(&Request::Openers { of, at }, None).map_err(fail)?;
    openers::read(&mut input).map_err(|e| fail(e.to_string()))
}

/// The apps that open `kind`, or the kind that an app brings for the file
/// called `name`.
fn one(kind: &str, name: Option<&str>, at: At) -> Result<Openers, Fail> {
    let kinds = openers(Some((kind, name)), at)?;
    kinds.into_iter().next().ok_or_else(|| fail("bundled gave no answer".into()))
}

/// Every app that opens anything, for each kind.
fn every() -> Result<Vec<Openers>, Fail> {
    openers(None, At::Desktop)
}

/// The app that `word` names among those of `kinds`: by its launcher, its
/// bundle, the last part of that or what people call it.
fn named(word: &str, kinds: &[Openers]) -> Result<Opener, Fail> {
    let all = || kinds.iter().flat_map(|kind| &kind.apps);
    let bundle =
        |opener: &Opener| opener.launcher.split_once('/').map(|(bundle, _)| bundle.to_owned());
    let by: [&dyn Fn(&Opener) -> bool; 4] = [
        &|opener| opener.launcher == word,
        &|opener| bundle(opener).as_deref() == Some(word),
        &|opener| bundle(opener).is_some_and(|id| id.rsplit('.').next() == Some(word)),
        &|opener| opener.name.eq_ignore_ascii_case(word),
    ];
    for is_it in by {
        let mut found: Vec<&Opener> = all().filter(|opener| is_it(opener)).collect();
        found.sort_by(|a, b| a.launcher.cmp(&b.launcher));
        found.dedup_by(|a, b| a.launcher == b.launcher);
        match found.as_slice() {
            [] => {}
            [one] => return Ok((*one).clone()),
            several => {
                let names: Vec<&str> = several.iter().map(|o| o.launcher.as_str()).collect();
                return Err(fail(format!(
                    "{} names several apps, say which: {}",
                    shown(word),
                    names.join(", ")
                )));
            }
        }
    }
    Err(fail(format!("no app here that opens anything is called {}", shown(word))))
}

/// `opener` as docd is told it.
fn with_of(opener: &Opener) -> With {
    let (app, launcher) = opener
        .launcher
        .split_once('/')
        .map_or((opener.launcher.as_str(), None), |(app, launcher)| (app, Some(launcher.into())));
    With { app: app.into(), launcher }
}

// Explaining and choosing.

/// `open --explain THING`.
fn explain(word: &OsString) -> Result<i32, Fail> {
    let screen = Screen::here();
    match thing(word) {
        Ok(Thing::Folder(folder)) => println!("{}: a folder, which opens in Atlas", shown(&folder)),
        Ok(Thing::File(file)) => {
            let (name, look) =
                look(&file).map_err(|why| fail(format!("{}: {why}", shown(&file))))?;
            let openers = one(look.opened_as(), Some(&name), screen.at())?;
            print!("{}", said::file(&file, &look, &openers, screen.at()));
        }
        // With its colon, as `sms` alone is the ending of a kind of files.
        Ok(Thing::Link { scheme, .. }) => return kind_explained(&format!("{scheme}:"), screen),
        Err(why) => {
            // Not a file and not a link: a kind.
            let kind = word.to_str().map(|word| kind_explained(word, screen));
            return kind.unwrap_or_else(|| Err(fail(why)));
        }
    }
    Ok(0)
}

/// What opens the kind `word`: `open --default KIND` and `open --explain KIND`.
fn kind_explained(word: &str, screen: Screen) -> Result<i32, Fail> {
    print!("{}", said::kind(&of_kind(word, screen.at())?, screen.at()));
    Ok(0)
}

/// The apps that open the kind that `word` names.
fn of_kind(word: &str, at: At) -> Result<Openers, Fail> {
    let (kind, name) = things::kind(word, file_types::system());
    let openers = one(&kind, name.as_deref(), at)?;
    match name.as_deref().and_then(|name| name.split_once('.')) {
        Some((_, ending)) if openers.kind == ANYTHING => {
            Err(fail(format!("nobody here knows files that end in .{}", shown(ending))))
        }
        _ => Ok(openers),
    }
}

/// `open --default KIND APP`, and `--clear` without one.
fn choose(word: &str, app: Option<&str>, everyone: bool) -> Result<i32, Fail> {
    let (kind, launcher) = match (app, things::kind(word, file_types::system())) {
        (Some(app), _) => {
            let openers = of_kind(word, At::Desktop)?;
            // One that does not open the kind is named too, for bundled to
            // say so.
            let found = named(app, std::slice::from_ref(&openers));
            let found = found.or_else(|_| named(app, &every()?))?;
            (openers.kind, Some(found.launcher))
        }
        // The app that brought a type may be gone.
        (None, (kind, None)) => (kind, None),
        (None, _) => (of_kind(word, At::Desktop)?.kind, None),
    };
    let request = Request::Choose { kind, launcher, everyone };
    let (_stream, mut input) = bundles::ask(&request, None).map_err(fail)?;
    match bundles::answer(&mut input)? {
        Answer::Ok(said) => {
            println!("{said}");
            Ok(0)
        }
        Answer::Error(why) => Err(fail(why)),
        _ => Err(fail("bundled gave no answer".into())),
    }
}

/// Says to standard error what is not opened, while the rest is.
fn complain(what: &str) {
    eprintln!("open: {what}");
}
