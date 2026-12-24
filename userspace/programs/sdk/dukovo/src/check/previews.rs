// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is wrong with the app's previews: each is shown on this computer in
//! every theme, language and size a person may have, and DukUI holds what is
//! drawn to its rules (dukovo-check(7)).
//!
//! The same mistake shows in many variants and in every preview that has
//! the element, and is one thing to mend. So what the same line of the app's
//! code made is one finding, which names where it was seen.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::thread;

use app_build::bundle::At;
use app_build::project::{self, Project};
use app_build::{Context, Error, Result};
use app_watch::previews::{self, Answer, Program, Question, Stop};
use app_watch::{Level as Matters, News, Problem, Wanted, build_once};
use dukui_host::report::{self, Listed, Seen, Variant};
use dukui_host::shown::{Allowed, Clock, LONG_WORDS, Shown};
use dukui_platform::{Scheme, Size};

use super::allowed::{self, Marks};
use super::weight::{Opening, Openings};
use super::{Finding, Level, SOURCE_MAX, Source, Spot, sources, spot_in};
use crate::advice::Place;
use crate::packages::{self, Part};
use crate::say::printable;
use crate::{Env, machine, outside, work};

/// What every clock says, so that the same project has the same findings on
/// another day. The names of its weekday and month are the longest English
/// has.
const CLOCK: &str = "2026-09-30T10:08:00Z";
/// The window of a phone held upright, or of half a small screen.
const NARROW: Size = Size { width: 400, height: 700 };
/// The variant in which the app is refused everything.
const REFUSED: &str = "refused";
/// The rule that every preview can be shown.
const PREVIEWS: &str = "previews";
/// The previews of a program that are timed, by their places in the code,
/// since each is opened a few times by itself.
const TIMED_MOST: usize = 50;
/// The previews a finding names. It counts the others.
const NAMED_MOST: usize = 3;
/// The longest name of a preview that is told, and of a rule, both of which
/// a program gives that is the app's own.
const NAME_MOST: usize = 100;

/// A variant the previews are shown in, and how a finding says that it was
/// seen in it.
struct Look {
    variant: Variant,
    words: String,
}

/// The variants of an app that is translated to `languages`.
fn looks(languages: &BTreeSet<String>) -> Vec<Look> {
    let usual = || Shown { clock: Clock::From(CLOCK.into()), ..Shown::default() };
    let look = |name: &str, words: &str, shown: Shown| Look {
        variant: Variant { name: name.into(), shown },
        words: words.into(),
    };
    let mut looks = vec![
        look("dark", "in dark", usual()),
        look("light", "in light", Shown { scheme: Scheme::Light, ..usual() }),
        look(
            "high-contrast",
            "in high contrast",
            Shown { scheme: Scheme::HighContrast, ..usual() },
        ),
        look("text-200", "with text at 200 percent", Shown { text: 200, ..usual() }),
        look("long-words", "in \"Long words\"", Shown { language: LONG_WORDS.into(), ..usual() }),
    ];
    looks.extend(languages.iter().map(|language| {
        look(language, &format!("in {language}"), Shown { language: language.clone(), ..usual() })
    }));
    looks.extend([
        look("right-to-left", "from right to left", Shown { right_to_left: Some(true), ..usual() }),
        look("narrow", "400 points wide", Shown { size: Some(NARROW), ..usual() }),
        look(REFUSED, "with everything refused", Shown { allowed: Allowed::Nothing, ..usual() }),
    ]);
    looks
}

/// What the previews showed.
#[derive(Debug, Default)]
pub struct Looked {
    /// What is wrong.
    pub findings: Vec<Finding>,
    /// How many previews there are.
    pub count: usize,
    /// How long they take to open, if that was asked for.
    pub openings: Openings,
}

/// What [`show`] gave: each preview's answer, and how long they take to open.
type Answered = (Vec<Answer>, Openings);

/// Builds the previews of `project`, the app of `ready`, for this computer,
/// and gives what is wrong with them, and with `timed` how long they take to
/// open. An app that has none, and is not made with DukUI, has nothing to
/// look at.
///
/// # Errors
///
/// If something of the SDK cannot be had, or a test program cannot be run.
/// Code that does not build and a preview that does not show are findings.
pub fn look(env: &Env, project: &Project, ready: &work::Ready, timed: bool) -> Result<Looked> {
    let sources = sources(&project.folder)?;
    let app = ready.followed();
    let mut files = Files::new(&app.folder, &app.package.workspace, sources);
    if !files.own().any(|file| file.marks.previews) {
        let shows = files.own().any(|file| file.text.contains("dukui::"));
        let findings = shows.then(|| {
            Finding::new(
                Level::Advice,
                PREVIEWS,
                "the app has no preview, so nothing that it shows was looked at",
            )
            .fixed_by(
                "Write a function that gives the App in a state worth seeing, with\n\
                 #[dukui::preview] on it. dukovo-check(7) has more.",
            )
        });
        return Ok(Looked { findings: findings.into_iter().collect(), ..Looked::default() });
    }
    packages::need(env, &project.bundle.sdk, &[Part::Rust, Part::Dev])?;
    let resources = ready.kit.resources()?;
    let messages = project::messages(&project.folder).unwrap_or_default();
    let mut languages: BTreeSet<String> = messages.into_iter().map(|m| m.language).collect();
    languages.remove(&Shown::default().language);
    let looks = looks(&languages);
    let shown = until_stopped(|stop| show(env, &app, &resources, &looks, timed, stop));
    // The line is gone before anything else is said, such as why it failed.
    env.say.progress("");
    let shown = shown?.ok_or_else(|| Error::new("the check was stopped"))?;
    Ok(match shown {
        Ok((answers, openings)) => {
            Looked { findings: found(&mut files, &looks, &answers), count: answers.len(), openings }
        }
        Err(problems) => {
            // The compiler's warnings come with its errors, and keep nothing
            // from being built.
            let findings = problems
                .iter()
                .filter(|problem| problem.level == Matters::Error)
                .map(|problem| of_build(&app.folder, &app.package.workspace, problem))
                .collect();
            Looked { findings, ..Looked::default() }
        }
    })
}

/// Does `work` with what Ctrl+C stops meanwhile, since the programs that
/// are run do not hear it themselves.
fn until_stopped<T>(work: impl FnOnce(&Stop) -> T) -> T {
    let (stop, mut pressed) = (Stop::default(), machine::ctrl_c());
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

/// What the previews of `app` answered in `looks`, or why they do not build.
/// None if it was stopped.
fn show(
    env: &Env,
    app: &app_watch::Project,
    resources: &Path,
    looks: &[Look],
    timed: bool,
    stop: &Stop,
) -> Result<Option<std::result::Result<Answered, Vec<Problem>>>> {
    let news = |news| {
        if let News::Said(line) = news {
            env.say.progress(line.trim());
        }
    };
    let mut built = match build_once(app, Wanted::Previews, stop, &news) {
        Ok(Some(built)) => built,
        Ok(None) => return Ok(None),
        Err(problems) => return Ok(Some(Err(problems))),
    };
    let running = || "running the app's previews".to_string();
    // Cargo names them as each is done, which differs from run to run.
    built.programs.sort();
    let (mut programs, mut known) = (Vec::new(), Known::new());
    for path in built.programs {
        let resources = Some(resources.to_path_buf());
        let program = Program { path, project: app.folder.clone(), resources };
        let Some(mut listed) = previews::list(&program, stop).context(running)? else {
            return Ok(None);
        };
        add_known(&mut listed, &mut known);
        programs.push((program, listed));
    }
    let question = Question {
        variants: looks.iter().map(|look| look.variant.clone()).collect(),
        pictures: false,
        findings: true,
        in_turn: false,
    };
    let count = programs.iter().map(|(_, listed)| listed.len()).sum::<usize>() * looks.len();
    let mut done = 0;
    let mut answers = Vec::new();
    for (program, listed) in &programs {
        let seen = |_: &_, _: &_| {
            done += 1;
            env.say.progress(&format!("{done} of {count} looks at the previews"));
        };
        let answered = previews::ask(program, listed, &question, stop, seen).context(running)?;
        let Some(answered) = answered else { return Ok(None) };
        answers.extend(answered.answers);
    }
    let mut openings = Openings::new();
    if timed {
        env.say.progress("timing how the previews open");
        for (program, listed) in &programs {
            let listed = &listed[..listed.len().min(TIMED_MOST)];
            let timed = previews::ask(program, listed, &thrice(), stop, |_, _| {});
            let Some(timed) = timed.context(running)? else { return Ok(None) };
            openings.extend(timed.answers.iter().filter_map(opening));
        }
    }
    Ok(Some(Ok((answers, openings))))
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

/// The question that times a preview, which is opened a few times.
fn thrice() -> Question {
    let variants = ["first", "second", "third"].map(|name| Variant {
        name: name.into(),
        shown: Shown { clock: Clock::From(CLOCK.into()), ..Shown::default() },
    });
    Question { variants: variants.into(), pictures: false, findings: false, in_turn: true }
}

/// The time the preview of `answer` takes to open: the shortest there was, as
/// whatever else the computer did only adds to it. None for one that failed.
fn opening(answer: &Answer) -> Option<(String, Opening)> {
    if answer.seen.iter().any(|seen| seen.failed.is_some()) {
        return None;
    }
    let shortest = answer.seen.iter().map(|seen| seen.opened).min()?;
    let ms = u64::try_from(shortest.as_millis()).ok()?;
    Some((answer.preview.test.clone(), Opening { name: answer.preview.name.clone(), ms }))
}

/// The finding of `problem`, which keeps the previews of the app in `folder`
/// from being built. It is at its place in a file of the `workspace`, or
/// says which other file it is in.
fn of_build(folder: &Path, workspace: &Path, problem: &Problem) -> Finding {
    let of = |place: &str| {
        let what = format!("the previews do not build: {place}{}", problem.message);
        Finding::new(Level::Error, PREVIEWS, what)
    };
    let Some(file) = &problem.file else { return of("") };
    if !file.starts_with(workspace) {
        return of(&format!("{}:{}: ", file.display(), problem.line));
    }
    let code = Some(super::snippet(&problem.text)).filter(|code| !code.is_empty());
    let column = usize::try_from(problem.column).ok().filter(|column| *column > 0);
    let place = Place::new(&below(folder, file), problem.line as usize);
    of("").found_at(Spot { place, column, code })
}

/// The path of `file` from `folder`, both whole: with `..` for a file of
/// another package.
fn below(folder: &Path, file: &Path) -> PathBuf {
    let shared = folder.components().zip(file.components()).take_while(|(a, b)| a == b).count();
    let up = folder.components().skip(shared).map(|_| Component::ParentDir);
    up.chain(file.components().skip(shared)).collect()
}

/// `path` without `.` and `..`. The compiler names a module that a `#[path]`
/// leads to by all of its way there, as `src/ui/../logo.rs`.
fn direct(path: &Path) -> PathBuf {
    let mut direct = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(direct.pop()),
            _ => direct.push(part),
        }
    }
    direct
}

/// A file with code of the developer's.
struct File {
    /// Its path from the app's folder.
    file: PathBuf,
    text: String,
    marks: Marks,
    /// It is one of the app's own `src/`.
    own: bool,
}

impl File {
    /// The lines that allow what `line` made to break `rule`.
    fn lets_through(&self, rule: &str, line: usize) -> Vec<usize> {
        let allowed = self.marks.allowed.iter();
        let here = allowed.filter(|allowed| allowed.rule == rule && allowed.of.contains(&line));
        here.map(|allowed| allowed.line).collect()
    }
}

/// The files that elements are made in, each read once.
struct Files<'a> {
    folder: &'a Path,
    workspace: &'a Path,
    /// By their whole paths. None for one that is not the developer's, or
    /// does not read.
    read: BTreeMap<PathBuf, Option<File>>,
}

impl<'a> Files<'a> {
    /// The files of the app in `folder`, whose `sources` are read already,
    /// and of the other packages of its workspace.
    fn new(folder: &'a Path, workspace: &'a Path, sources: Vec<Source>) -> Files<'a> {
        let read = sources.into_iter().map(|Source { file, text }| {
            let marks = allowed::marks(&text);
            (folder.join(&file), Some(File { file, text, marks, own: true }))
        });
        Files { folder, workspace, read: read.collect() }
    }

    /// The files of the app's own.
    fn own(&self) -> impl Iterator<Item = &File> {
        self.read.values().flatten().filter(|file| file.own)
    }

    /// The file the compiler calls `name`, if it is the developer's.
    fn named(&mut self, name: &Path) -> Option<&File> {
        let path = direct(&self.workspace.join(name));
        let (folder, workspace) = (self.folder, self.workspace);
        let read = || {
            if !path.starts_with(workspace) {
                return None;
            }
            let text = outside::read(&path, SOURCE_MAX).ok()?;
            let marks = allowed::marks(&text);
            Some(File { file: below(folder, &path), text, marks, own: false })
        };
        self.read.entry(path.clone()).or_insert_with(read).as_ref()
    }
}

/// What tells two mistakes apart.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Which {
    /// An element that this line made, in any preview.
    Made { file: PathBuf, line: usize, rule: String },
    /// Something in this preview that no line of the developer's made.
    Shown { file: PathBuf, line: usize, rule: String, short: String },
}

/// A mistake, and where it was seen.
struct Mistake {
    level: Level,
    what: String,
    /// The preview and the variant that [`Self::what`] is of, by their
    /// places: its colors, say, are those of one theme.
    told: (usize, usize),
    /// None for what no line of the developer's made, in a preview that is
    /// in none of their files.
    spot: Option<Spot>,
    /// The previews and the variants, by their places.
    previews: BTreeSet<usize>,
    looks: BTreeSet<usize>,
    /// The preview and variant that is counted, and how often it was seen
    /// there.
    counted: (usize, usize),
    count: usize,
    /// The most it was seen in one of them.
    most: usize,
}

/// The findings of what `answers` say, by their places in the code.
fn found(files: &mut Files<'_>, looks: &[Look], answers: &[Answer]) -> Vec<Finding> {
    let mut mistakes: BTreeMap<Which, Mistake> = BTreeMap::new();
    let mut used = BTreeSet::new();
    let mut all_shown = true;
    for (number, answer) in answers.iter().enumerate() {
        let preview = &answer.preview;
        // One that ends only where it is refused does not bear that.
        let bears_the_rest =
            answer.seen.iter().all(|seen| seen.failed.is_none() || seen.variant == REFUSED);
        for (look, seen) in answer.seen.iter().enumerate() {
            all_shown &= seen.failed.is_none();
            let failed = failed(&preview.name, seen, bears_the_rest);
            for wrong in seen.findings.iter().chain(&failed) {
                let made = wrong.made.as_ref().and_then(|(name, line)| {
                    let line = *line as usize;
                    files.named(name).map(|file| (file, line))
                });
                let is_made = made.is_some();
                let place = match made {
                    Some(made) => Some(made),
                    None => files.named(&preview.file).map(|file| (file, preview.line as usize)),
                };
                let rule = printable(&wrong.rule, NAME_MOST);
                if let Some((file, line)) = place {
                    let lets = file.lets_through(&rule, line);
                    if !lets.is_empty() {
                        used.extend(lets.into_iter().map(|line| (file.file.clone(), line)));
                        continue;
                    }
                }
                let at = place.map_or_else(|| preview.file.clone(), |(file, _)| file.file.clone());
                let line = place.map_or(preview.line as usize, |(_, line)| line);
                let which = if is_made {
                    Which::Made { file: at, line, rule }
                } else {
                    Which::Shown { file: at, line, rule, short: wrong.short.clone() }
                };
                let level = match wrong.level {
                    report::Level::Error => Level::Error,
                    report::Level::Advice => Level::Advice,
                };
                let mistake = mistakes.entry(which).or_insert_with(|| Mistake {
                    level,
                    what: wrong.what.clone(),
                    told: (number, look),
                    spot: place.map(|(file, line)| line_of(file, line)),
                    previews: BTreeSet::new(),
                    looks: BTreeSet::new(),
                    counted: (number, look),
                    count: 0,
                    most: 0,
                });
                mistake.add((number, look), level, &wrong.what);
            }
        }
    }
    let mut findings: Vec<_> = mistakes
        .into_iter()
        .map(|(which, mistake)| {
            let (Which::Made { rule, .. } | Which::Shown { rule, .. }) = which;
            mistake.finding(rule, looks, answers)
        })
        .collect();
    if all_shown {
        findings.extend(files.own().flat_map(|file| unused(file, &used)));
    }
    findings
}

/// The line `line` of `file`, whose column nobody says.
fn line_of(file: &File, line: usize) -> Spot {
    let spot = spot_in(&file.text, &file.file, At { line, column: 1 });
    Spot { column: None, ..spot }
}

/// Why the preview `name` could not be shown in a variant, if it could not.
fn failed(name: &str, seen: &Seen, bears_the_rest: bool) -> Option<report::Finding> {
    let why = seen.failed.as_ref()?;
    let (rule, what) = if bears_the_rest {
        (REFUSED, format!("the app does not go on once it is refused what it asks for: {why}"))
    } else {
        (PREVIEWS, format!("the preview \"{name}\" cannot be shown: {why}"))
    };
    Some(report::Finding {
        rule: rule.into(),
        level: report::Level::Error,
        what,
        // What the program wrote last, below the first line, has numbers in
        // it that are others in each variant.
        short: why.lines().next().unwrap_or_default().into(),
        place: None,
        made: None,
    })
}

/// Advice for each rule that `file` lets through and nothing breaks: `used`
/// has those that something does.
fn unused(file: &File, used: &BTreeSet<(PathBuf, usize)>) -> Vec<Finding> {
    let idle = |line| !used.contains(&(file.file.clone(), line));
    // What was not built for the previews could break no rule in one.
    let allowed = file.marks.allowed.iter().filter(|allowed| !allowed.is_under_cfg);
    allowed
        .filter(|allowed| idle(allowed.line))
        .map(|allowed| {
            let what = format!("`{}` is allowed here, and no preview breaks it", allowed.rule);
            Finding::new(Level::Advice, "unused-allow", what)
                .found_at(line_of(file, allowed.line))
                .fixed_by("Take the line away, or add a preview that shows what it is for.")
        })
        .collect()
}

impl Mistake {
    /// It was seen in `at`, a preview and a variant, as `what`.
    fn add(&mut self, at: (usize, usize), level: Level, what: &str) {
        // The first of the worst is the one that is told.
        if level == Level::Error && self.level == Level::Advice {
            (self.level, self.told) = (level, at);
            what.clone_into(&mut self.what);
        }
        self.previews.insert(at.0);
        self.looks.insert(at.1);
        self.count = if self.counted == at { self.count + 1 } else { 1 };
        self.counted = at;
        self.most = self.most.max(self.count);
    }

    fn finding(self, rule: String, looks: &[Look], answers: &[Answer]) -> Finding {
        let previews: Vec<_> =
            first(self.told.0, &self.previews).map(|at| answers[at].preview.name.clone()).collect();
        let seen: Vec<_> = first(self.told.1, &self.looks).map(|at| &looks[at]).collect();
        let words = words(&previews, &seen, seen.len() == looks.len(), self.most);
        let mut finding = Finding::new(self.level, rule, self.what);
        if let Some(spot) = self.spot {
            finding = finding.found_at(spot);
        }
        finding.shows = Some(super::Shows {
            previews,
            variants: seen.iter().map(|look| look.variant.name.clone()).collect(),
            words: printable(&words, super::MESSAGE_MAX),
        });
        finding
    }
}

/// `places` in their order, but for `told`, one of them, which comes first:
/// it is what the finding tells of.
fn first(told: usize, places: &BTreeSet<usize>) -> impl Iterator<Item = usize> {
    std::iter::once(told).chain(places.iter().copied().filter(move |at| *at != told))
}

/// Where a mistake was seen, in a sentence: in `previews`, shown as `looks`,
/// which are `all` there are, and at most `most` times in one picture.
fn words(previews: &[String], looks: &[&Look], all: bool, most: usize) -> String {
    let mut named: Vec<_> =
        previews.iter().take(NAMED_MOST).map(|name| format!("\"{name}\"")).collect();
    if let Some(more @ 1..) = previews.len().checked_sub(NAMED_MOST) {
        named.push(format!("{more} more preview{}", if more == 1 { "" } else { "s" }));
    }
    let looks = if all {
        "in every variant".to_string()
    } else {
        listed(&looks.iter().map(|look| look.words.clone()).collect::<Vec<_>>())
    };
    let times = if most > 1 { format!("{most} times ") } else { String::new() };
    format!("Seen {times}in {}, {looks}.", listed(&named))
}

/// `words` with commas between them and an "and" before the last.
fn listed(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [before @ .., last] => format!("{} and {last}", before.join(", ")),
    }
}

#[cfg(test)]
mod tests;
