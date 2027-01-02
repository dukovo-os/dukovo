// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo preview`: the app's previews in a window that follows the code
//! (design 8, ADR 1247), or as pictures in a folder.
//!
//! The window is a program of its own, `dukovo-preview`, so that no other
//! command carries what draws it ([`packages::of_window`]). It is
//! given the project and closes when its input ends: when this one does, or
//! at Ctrl+C.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::thread;

use app_build::bundle::{Bundle, Kind};
use app_build::{Context, Error, Result};
use app_watch::previews::{self, Program, Question, Stop};
use app_watch::{News, Opening, Problem, Project, Wanted, build_once, variants};
use dukui_host::report::{Listed, RESOURCES, Seen, WEB_PICTURE, stem};
use serde_json::json;

use crate::cli::{Command, Given, Group, flag};
use crate::packages::{self, Part};
use crate::say::{Tone, printable, shown_path};
use crate::{Env, machine, problems, work};

/// The window's program.
const WINDOW: &str = "dukovo-preview";
/// The exit code after a second Ctrl+C: 128 and SIGINT's number, as a shell
/// says it.
const INTERRUPTED: i32 = 130;
/// How many previews are named when none is called what the person typed.
const NAMED_MOST: usize = 8;
/// The longest name of a preview that is said, in characters.
const NAME_MOST: usize = 100;
/// The longest text that is said of a program's.
const TEXT_MOST: usize = 400;

/// `dukovo preview`.
pub const PREVIEW: Command = Command {
    name: "preview",
    group: Some(Group::Write),
    operands: "[NAME]",
    brief: "see the app, in every theme and language",
    help: "Opens a window with the previews of the app, alive, which shows each change\n\
           of the code as it is saved. NAME is the preview to begin with. Ctrl+C closes\n\
           the window.\n\
           \n\
           With --png, no window opens: each preview, or the one named NAME, is written\n\
           into FOLDER as a picture for each theme, language and size.\n\
           \n\
           With --page, the app's page from its folder page/ is shown in the browser\n\
           as the Store shows it, in light and dark.",
    flags: &[
        flag("png", Some("FOLDER"), "write pictures, and open no window"),
        flag("page", None, "show the app's page in the Store"),
    ],
    words: &[],
    run: Some(preview),
};

fn preview(env: &Env, given: &Given) -> Result<()> {
    let name = match given.operands.as_slice() {
        [] => None,
        [name] => Some(name.as_str()),
        [_, more, ..] => return Err(Error::new(format!("`{more}` is one word too many"))),
    };
    if given.has("page") {
        if name.is_some() || given.value("png").is_some() {
            return Err(Error::new("--page shows the whole page, and takes nothing else"));
        }
        return crate::publish::page::store::show(env);
    }
    let (project, resources) = app(env)?;
    if let Some(folder) = given.value("png") {
        return write_all(env, &project, &resources, name, &env.here.join(folder));
    }
    open_window(env, project, resources, name)
}

/// Opens the window with the previews of the app at hand, beginning with the
/// one that `name` calls, until it is closed.
///
/// # Errors
///
/// As [`app`], or if the window cannot be had or does not open.
pub fn open(env: &Env, name: Option<&str>) -> Result<()> {
    let (project, resources) = app(env)?;
    open_window(env, project, resources, name)
}

fn open_window(env: &Env, project: Project, resources: PathBuf, name: Option<&str>) -> Result<()> {
    let program = packages::of_window(env, WINDOW)?;
    let data = env.home.config().join("preview");
    env.say.done("opening", "the window of the previews, which Ctrl+C closes");
    show(&program, &Opening { project, resources, data, preview: name.map(str::to_owned) })
}

/// The app at hand, whose previews can be built, and the folder with
/// Dukovo's fonts and icons to show them with.
///
/// # Errors
///
/// If there is no app, it has nothing to see, or something of its SDK
/// cannot be had.
pub fn app(env: &Env) -> Result<(Project, PathBuf)> {
    let bundle = Bundle::read(&work::app_folder(env)?)?;
    if bundle.kind != Kind::App {
        let error = format!("a bundle of the kind `{}` has nothing to see", bundle.kind.word());
        return Err(Error::new(error).hint("`dukovo run` runs it on a Dukovo."));
    }
    packages::need(env, &bundle.sdk, &[Part::Rust, Part::Dev])?;
    let ready = work::ready(env)?;
    let resources = ready.kit.resources()?;
    Ok((ready.followed(), resources))
}

/// Has the window's `program` show `opening` until it is closed.
fn show(program: &Path, opening: &Opening) -> Result<()> {
    let starting = || format!("starting {}", program.display());
    let mut window = window_of(program, &opening.resources).spawn().context(starting)?;
    let mut open = window.stdin.take();
    if let Some(open) = &mut open {
        opening.write(open).context(starting)?;
    }
    let mut pressed = machine::ctrl_c();
    thread::spawn(move || {
        pressed.blocking_recv();
        drop(open);
        // It does not close.
        if pressed.blocking_recv().is_some() {
            std::process::exit(INTERRUPTED);
        }
    });
    let ended = window.wait().context(starting)?;
    if ended.success() { Ok(()) } else { Err(Error::new(format!("the window ended: {ended}"))) }
}

/// The window's `program`. It is an app itself, which is drawn with what is
/// in `resources`.
fn window_of(program: &Path, resources: &Path) -> Process {
    let mut window = Process::new(program);
    window.stdin(Stdio::piped()).env(RESOURCES, resources);
    fetches_pictures(&mut window);
    app_watch::in_a_group(&mut window);
    window
}

/// Names this program as the one that fetches the pictures from the web of
/// the app that `window` shows.
pub(crate) fn fetches_pictures(window: &mut Process) {
    // Without it the app says in its log why a picture does not show.
    if let Ok(own) = std::env::current_exe() {
        window.env(WEB_PICTURE, own);
    }
}

/// Writes the pictures of the previews of `project` that are called `name`,
/// or of all, into `folder`.
fn write_all(
    env: &Env,
    project: &Project,
    resources: &Path,
    name: Option<&str>,
    folder: &Path,
) -> Result<()> {
    fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    let written = until_stopped(env, |stop| {
        let Some(mut programs) = built(env, project, resources, stop)? else { return Ok(None) };
        choose(&mut programs, name)?;
        write(env, &programs, folder, stop)
    });
    env.say.progress("");
    let Written { pictures, previews, failed } =
        written?.ok_or_else(|| Error::new("stopped before every picture was written"))?;
    let home = std::env::home_dir();
    let text = format!(
        "{pictures} pictures of {previews} previews into {}",
        shown_path(folder, home.as_deref())
    );
    env.say.news(
        Tone::Good,
        "written",
        &text,
        &[("pictures", json!(pictures)), ("folder", json!(folder))],
    );
    match failed {
        0 => Ok(()),
        1 => Err(Error::new("one picture could not be made")),
        some => Err(Error::new(format!("{some} pictures could not be made"))),
    }
}

/// [`programs`], saying what is wrong with the code. None if it was stopped.
///
/// # Errors
///
/// If they do not build, or cannot be run.
pub fn built(
    env: &Env,
    project: &Project,
    resources: &Path,
    stop: &Stop,
) -> Result<Option<Programs>> {
    match programs(env, project, resources, stop)? {
        Some(Ok(programs)) => Ok(Some(programs)),
        Some(Err(wrong)) => {
            env.say.progress("");
            problems::say(env.say, &project.folder, &wrong.iter().collect::<Vec<_>>());
            Err(Error::new("the previews do not build"))
        }
        None => Ok(None),
    }
}

/// Keeps those of `programs` previews that `name` calls, if it is given.
///
/// # Errors
///
/// If there is none.
pub fn choose(programs: &mut Programs, name: Option<&str>) -> Result<()> {
    let all: Vec<String> =
        programs.iter().flat_map(|(_, listed)| listed).map(|one| one.name.clone()).collect();
    if all.is_empty() {
        return Err(Error::new("the app has no previews").hint(
            "Write a function that gives the App in a state worth seeing, with\n\
             #[dukui::preview] on it.",
        ));
    }
    let Some(name) = name else { return Ok(()) };
    for (_, listed) in programs.iter_mut() {
        listed.retain(|one| previews::is_called(one, name));
    }
    programs.retain(|(_, listed)| !listed.is_empty());
    if programs.is_empty() {
        let named: Vec<String> =
            all.iter().take(NAMED_MOST).map(|name| printable(name, TEXT_MOST)).collect();
        let more = if all.len() > NAMED_MOST { " and others" } else { "" };
        return Err(Error::new(format!("no preview is called `{name}`"))
            .hint(format!("There are {}{more}.", named.join(", "))));
    }
    Ok(())
}

/// What [`write()`] did.
#[derive(Debug, Default, PartialEq, Eq)]
struct Written {
    pictures: usize,
    previews: usize,
    failed: usize,
}

/// Writes the pictures of `programs` into `folder`, each as it is made. None
/// if it was stopped.
fn write(
    env: &Env,
    programs: &[(Program, Vec<Listed>)],
    folder: &Path,
    stop: &Stop,
) -> Result<Option<Written>> {
    let question =
        Question { variants: variants(), pictures: true, findings: false, in_turn: false };
    let previews = programs.iter().map(|(_, listed)| listed.len()).sum::<usize>();
    let count = previews * question.variants.len();
    let mut written = Written { previews, ..Written::default() };
    for (program, listed) in programs {
        // The first file that cannot be written ends it.
        let mut wrong = None;
        let seen = |listed: &Listed, seen: &Seen| {
            let file = format!("{}-{}.png", stem(&listed.test), seen.variant);
            match &seen.picture {
                Some(picture) if wrong.is_none() => {
                    let to = folder.join(&file);
                    match fs::copy(picture, &to) {
                        Ok(_) => written.pictures += 1,
                        Err(error) => {
                            wrong = Some((to, error));
                            stop.stop();
                        }
                    }
                }
                Some(_) => {}
                None => {
                    written.failed += 1;
                    let why = seen.failed.as_deref().unwrap_or("it gave no picture");
                    let text = format!("{file}: {}", printable(why, TEXT_MOST));
                    env.say.news(Tone::Bad, "failed", &text, &[("file", json!(file))]);
                }
            }
            env.say.progress(&format!("{} of {count} pictures", written.pictures));
        };
        let answered = previews::ask(program, listed, &question, stop, seen);
        if let Some((to, error)) = wrong {
            return Err(error).context(|| format!("writing {}", to.display()));
        }
        if answered.context(running)?.is_none() {
            return Ok(None);
        }
    }
    Ok(Some(written))
}

/// Does `work` with what Ctrl+C stops meanwhile, since the programs that
/// are run do not hear it themselves, or what the client stops that `env`
/// is confined for.
pub fn until_stopped<T>(env: &Env, work: impl FnOnce(&Stop) -> T) -> T {
    let (stop, mut pressed) = (env.confined.clone().unwrap_or_default(), machine::ctrl_c());
    let (over, is_over) = tokio::sync::oneshot::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread().build();
            // Without one, Ctrl+C ends `dukovo` as it does anywhere.
            let Ok(runtime) = runtime else { return drop(pressed) };
            runtime.block_on(async {
                tokio::select! {
                    Some(()) = pressed.recv() => stop.stop(),
                    _ = is_over => {}
                }
            });
        });
        let done = work(&stop);
        drop(over);
        done
    })
}

/// The test programs of an app, each with its previews.
pub type Programs = Vec<(Program, Vec<Listed>)>;

/// Builds the previews of `project` for this computer, and gives the
/// programs that have them, or what is wrong with the code. They find
/// Dukovo's fonts and icons in `resources`. None if it was stopped.
///
/// # Errors
///
/// If a program cannot be run.
pub fn programs(
    env: &Env,
    project: &Project,
    resources: &Path,
    stop: &Stop,
) -> Result<Option<std::result::Result<Programs, Vec<Problem>>>> {
    let news = |news| {
        if let News::Said(line) = news {
            env.say.progress(line.trim());
        }
    };
    let mut built = match build_once(project, Wanted::Previews, stop, &news) {
        Ok(Some(built)) => built,
        Ok(None) => return Ok(None),
        Err(problems) => return Ok(Some(Err(problems))),
    };
    // Cargo names them as each is done, which differs from run to run.
    built.programs.sort();
    let (mut programs, mut known) = (Vec::new(), Known::new());
    for path in built.programs {
        let resources = Some(resources.to_path_buf());
        let program = Program { path, project: project.folder.clone(), resources };
        let Some(mut listed) = previews::list(&program, stop).context(running)? else {
            return Ok(None);
        };
        add_known(&mut listed, &mut known);
        programs.push((program, listed));
    }
    Ok(Some(Ok(programs)))
}

/// Previews by their tests and their places in the code.
type Known = BTreeSet<(String, PathBuf, u32)>;

/// Leaves of the previews `listed` those that are not `known` yet, with names
/// that can be told. A module that is in the app's library and in its program
/// has its previews in the tests of both.
fn add_known(listed: &mut Vec<Listed>, known: &mut Known) {
    listed.retain(|one| known.insert((one.test.clone(), one.file.clone(), one.line)));
    for preview in listed {
        preview.name = printable(&preview.name, NAME_MOST);
    }
}

/// What fails when a program with previews does.
pub fn running() -> String {
    "running the app's previews".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(function: &str, name: &str) -> Listed {
        Listed {
            test: format!("editor::{function}::dukui_preview"),
            name: name.into(),
            file: "src/editor.rs".into(),
            line: 1,
            golden: false,
            page: false,
        }
    }

    /// The programs of an app with three previews in two of them.
    fn app() -> Programs {
        let program =
            |path: &str| Program { path: path.into(), project: "notes".into(), resources: None };
        vec![
            (program("one"), vec![listed("long", "Long titles"), listed("empty", "Empty")]),
            (program("other"), vec![listed("many", "Many notes")]),
        ]
    }

    #[test]
    fn the_window_is_drawn_with_the_fonts_and_icons_of_the_sdk() {
        let window = window_of(Path::new("dukovo-preview"), Path::new("sdk/dev"));
        let given = window.get_envs().find(|(name, _)| *name == RESOURCES);
        assert_eq!(given, Some((RESOURCES.as_ref(), Some("sdk/dev".as_ref()))));
    }

    #[test]
    fn a_name_chooses_a_preview_as_it_is_read_or_as_its_function_is_called() {
        for name in ["long titles", "long"] {
            let mut programs = app();
            choose(&mut programs, Some(name)).unwrap();
            assert_eq!(programs.len(), 1);
            assert_eq!(programs[0].1, [listed("long", "Long titles")]);
        }
        let mut programs = app();
        choose(&mut programs, None).unwrap();
        assert_eq!(programs.iter().map(|(_, listed)| listed.len()).sum::<usize>(), 3);
    }

    #[test]
    fn a_name_that_is_none_s_is_answered_with_those_there_are() {
        let error = choose(&mut app(), Some("full")).unwrap_err();
        assert_eq!(error.message, "no preview is called `full`");
        assert_eq!(error.hint.as_deref(), Some("There are Long titles, Empty, Many notes."));
        let error = choose(&mut Vec::new(), None).unwrap_err();
        assert!(error.hint.unwrap().contains("#[dukui::preview]"));
    }

    #[test]
    fn a_preview_in_two_programs_is_one_with_a_name_that_can_be_told() {
        let listed = |name: &str, line: u32| Listed { line, ..listed("one", name) };
        let mut known = Known::new();
        let long = "x".repeat(NAME_MOST + 1);
        let mut library = vec![listed("a\x1b[2J", 1), listed(&long, 5), listed(&long, 5)];
        add_known(&mut library, &mut known);
        let names: Vec<_> = library.iter().map(|one| &*one.name).collect();
        assert_eq!(names, ["a [2J", &long[1..]]);
        let mut program = vec![listed(&long, 5), listed(&long, 9)];
        add_known(&mut program, &mut known);
        assert_eq!(program.iter().map(|one| one.line).collect::<Vec<_>>(), [9]);
    }
}
