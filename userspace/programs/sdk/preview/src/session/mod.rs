// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the preview window shows and follows, with no part of the window in
//! it: the builds of the app, its previews, the one that is chosen, alive
//! ([`screen`]) and in its variants ([`grid`]), and the pictures of the
//! project that differ ([`golden`]).
//!
//! Everything that takes time is done on other threads. What they hear
//! comes as an [`Event`] in one row, which the window hands to
//! [`Session::hear`]; it then shows what the session says of itself.

pub mod apps;
pub mod golden;
pub mod grid;
pub mod picture;
pub mod post;
pub mod reading;
pub mod scene;
pub mod screen;

use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use app_build::Result;
use app_watch::alive::Heard;
use app_watch::pictures::{Difference, Pictures};
use app_watch::previews::{self, Program, Stop};
use app_watch::{News, Opening, Problem, Project, Wanted, Watch};
use dukui_host::report::Listed;
use dukui_host::shown::Shown;
use dukui_host::{Input, Room};

use self::apps::Apps;
use self::golden::Golden;
use self::grid::Grid;
use self::post::{Post, Taken, row};
use self::scene::{Errand, cut};
use self::screen::{Screen, Starts, Which};

/// How many previews are listed, which is more than anyone finds one in.
const PREVIEWS_MOST: usize = 2000;
/// How many crates that were moved to another version are named.
const MOVED_MOST: usize = 100;

/// How long a window that is told to close has for it: more than its
/// programs are waited for.
const CLOSES_MOST: Duration = Duration::from_secs(5);

/// What a thread of the session's heard.
#[derive(Debug)]
pub enum Event {
    /// Of the builds of the previews.
    Previews(News),
    /// Of the builds of the app itself, which one with no previews has.
    App(News),
    /// The listing of this number found these previews, or says why not.
    Listed(u64, std::result::Result<Vec<Found>, String>),
    /// The program of this number said something.
    Heard(u64, Heard),
    /// The asking of this number for the variants said something.
    Grid(u64, grid::Said),
    /// The look of this number at the golden pictures.
    Golden(u64, golden::Said),
    /// Who started the window wants it closed.
    Ends,
}

/// A preview, and the test program that has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The program's file.
    pub program: PathBuf,
    /// The preview.
    pub listed: Listed,
}

/// Files that were saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The files.
    pub files: Vec<PathBuf>,
    /// When the first of them was.
    pub saved: SystemTime,
}

/// When what shows began to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Since {
    /// The time.
    pub at: SystemTime,
    /// The change it shows, if it is for one.
    pub change: Option<Change>,
}

impl Since {
    /// How long after the change was saved that was.
    pub fn after(&self) -> Option<Duration> {
        self.at.duration_since(self.change.as_ref()?.saved).ok()
    }
}

/// The builds of the previews, as the window tells of them.
#[derive(Debug, Default)]
pub struct Builds {
    /// The change that is built now. Its files are none for the first build.
    pub now: Option<Change>,
    /// Cargo's last line, while it builds.
    pub said: String,
    /// Why the last one failed, the errors first. None once one ends well.
    pub wrong: Vec<Problem>,
    /// What the last good one says to look at.
    pub warnings: Vec<Problem>,
    /// The crates that Dukovo needs in another version, as Cargo has them
    /// now.
    pub moved: Vec<String>,
    /// The folder tells nobody of its changes, and is looked at each second.
    pub polled: bool,
}

/// A good build that is not shown yet.
#[derive(Debug)]
struct Good {
    programs: Vec<PathBuf>,
    change: Option<Change>,
}

/// What the preview window shows.
pub struct Session<S: Starts = Apps> {
    project: Project,
    resources: PathBuf,
    post: Post<Event>,
    /// None in a test.
    watch: Option<Watch>,
    /// Builds the app itself, as long as it has no previews.
    app: Option<Watch>,
    builds: Builds,
    /// Whether good builds are shown as they come.
    follows: bool,
    /// The one that came while they were not. The files of the one that
    /// shows go as more come, so whatever else is to show shows this one.
    waits: Option<Good>,
    /// What shows after the next listing begins with no files.
    anew: bool,
    /// The number of the last listing, and what ends it.
    listing: (u64, Stop),
    /// None until the first were listed.
    previews: Option<Vec<Found>>,
    /// Why the last listing failed.
    unlisted: Option<String>,
    /// The name the first preview was asked for by.
    asked: Option<String>,
    /// The test of the preview that is chosen.
    chosen: Option<String>,
    /// The program of the app itself.
    own: Option<PathBuf>,
    screen: Screen<S>,
    /// The change that the next program shows.
    coming: Option<Change>,
    /// The files that the app reads again, whose picture is still to come.
    reread: Option<Change>,
    since: Option<Since>,
    grid: Grid,
    /// Whether the window shows the variants.
    shows_grid: bool,
    golden: Golden,
    /// Whether the window shows the pictures that differ.
    shows_golden: bool,
}

impl<S: Starts> Drop for Session<S> {
    /// Lets go of the threads, which wait for room in the row else.
    fn drop(&mut self) {
        self.post.close();
        self.listing.1.stop();
    }
}

impl Session {
    /// Follows the app of `opening`, and gives where what is heard comes.
    ///
    /// # Errors
    ///
    /// When its project cannot be followed.
    pub fn open(opening: Opening) -> Result<(Session, Taken<Event>)> {
        let (post, taken) = row();
        let apps = Apps::new(post.clone())
            .map_err(|why| app_build::Error::new(format!("no folder for its files: {why}")))?;
        let news = post.clone();
        let news = move |one| news.put(Event::Previews(one));
        let watch = Watch::start(opening.project.clone(), Wanted::Previews, news)?;
        let mut session = Session::with(opening, post, apps);
        session.watch = Some(watch);
        let post = session.post.clone();
        session.golden.read(move |number, said| post.put(Event::Golden(number, said)));
        Ok((session, taken))
    }

    /// Has the window hear that it is to close once `ends` returns, before
    /// all else that it has yet to hear. One that hangs ends all the same.
    ///
    /// # Errors
    ///
    /// When there is no thread to wait on.
    pub fn close_after(&self, ends: impl FnOnce() + Send + 'static) -> io::Result<()> {
        let post = self.post.clone();
        thread::Builder::new().name("dukovo-ends".into()).spawn(move || {
            ends();
            post.put_first(Event::Ends);
            thread::sleep(CLOSES_MOST);
            std::process::exit(1);
        })?;
        Ok(())
    }
}

impl<S: Starts> Session<S> {
    /// A session that follows nothing yet.
    pub(crate) fn with(opening: Opening, post: Post<Event>, starts: S) -> Session<S> {
        let golden = Golden::new(Pictures::of(&opening.project.package));
        Session {
            project: opening.project,
            resources: opening.resources,
            post,
            watch: None,
            app: None,
            builds: Builds::default(),
            follows: true,
            waits: None,
            anew: false,
            listing: (0, Stop::default()),
            previews: None,
            unlisted: None,
            asked: opening.preview,
            chosen: None,
            own: None,
            screen: Screen::new(starts),
            coming: None,
            reread: None,
            since: None,
            grid: Grid::default(),
            shows_grid: false,
            golden,
            shows_golden: false,
        }
    }

    /// The app's project.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// The builds.
    pub fn builds(&self) -> &Builds {
        &self.builds
    }

    /// The previews, by their files and lines. None until they are known.
    pub fn previews(&self) -> Option<&[Found]> {
        self.previews.as_deref()
    }

    /// Why the previews of the last build are not known.
    pub fn unlisted(&self) -> Option<&str> {
        self.unlisted.as_deref()
    }

    /// The preview that is chosen. None where the app itself shows.
    pub fn chosen(&self) -> Option<&Found> {
        let chosen = self.chosen.as_ref()?;
        self.previews.as_ref()?.iter().find(|one| one.listed.test == *chosen)
    }

    /// The name of the preview that was asked for as the window opened, if
    /// there is none of it.
    pub fn missing(&self) -> Option<&str> {
        self.asked.as_deref().filter(|_| self.previews.is_some())
    }

    /// What shows, and what became of its program.
    pub fn screen(&self) -> &Screen<S> {
        &self.screen
    }

    /// When what shows began to.
    pub fn since(&self) -> Option<&Since> {
        self.since.as_ref()
    }

    /// The chosen preview's variants.
    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    /// The golden pictures.
    pub fn golden(&self) -> &Golden {
        &self.golden
    }

    /// Whether what shows is not the code as it is, or does not run.
    pub fn is_dimmed(&self) -> bool {
        !self.builds.wrong.is_empty() || self.screen.trouble().is_some()
    }

    /// Whether good builds are shown as they come.
    pub fn follows(&self) -> bool {
        self.follows
    }

    /// Shows good builds as they come, or none until this is said again.
    pub fn follow(&mut self, follows: bool) {
        self.follows = follows;
        if follows {
            self.catch_up();
        }
    }

    /// Shows the build that waits. Returns whether there is one.
    fn catch_up(&mut self) -> bool {
        self.waits.take().map(|good| self.take(good)).is_some()
    }

    /// Hears `event`, and gives what is to be done for the app.
    pub fn hear(&mut self, event: Event) -> Option<Errand> {
        match event {
            Event::Previews(news) => self.news(news),
            Event::App(news) => self.news_of_app(news),
            Event::Listed(number, found) if number == self.listing.0 => self.listed(found),
            Event::Listed(..) => {}
            Event::Heard(number, heard) => return self.heard(number, heard),
            Event::Grid(number, said) => self.grid.hear(number, said),
            Event::Golden(number, said) => self.golden.hear(number, said),
            // It is the window that closes.
            Event::Ends => {}
        }
        None
    }

    fn heard(&mut self, number: u64, heard: Heard) -> Option<Errand> {
        let shown = self.screen.number();
        let painted = matches!(heard, Heard::Painted(_));
        let errand = self.screen.hear(number, heard, Instant::now());
        if self.screen.number() != shown {
            self.reread = None;
            let change = self.coming.take();
            self.since = Some(Since { at: SystemTime::now(), change });
        } else if painted && shown == Some(number) && self.reread.is_some() {
            self.since = Some(Since { at: SystemTime::now(), change: self.reread.take() });
        }
        errand
    }

    /// Hears of the builds of the previews.
    fn news(&mut self, news: News) {
        match news {
            News::Polled => self.builds.polled = true,
            News::Moved(what) => {
                if self.builds.moved.len() < MOVED_MOST {
                    self.builds.moved.push(cut(&what));
                }
            }
            News::Building { files, saved } => {
                self.builds.now = Some(Change { files, saved });
                self.builds.said.clear();
            }
            News::Said(line) => self.builds.said = cut(line.trim()),
            News::Assets { files, saved } => {
                self.screen.read_again(files.clone());
                self.reread = Some(Change { files, saved });
                // A build that follows asks again with its own program.
                if self.builds.now.is_none() {
                    self.ask_grid();
                    self.look();
                }
            }
            News::Built { programs, warnings, .. } => {
                self.builds.warnings = warnings;
                let change = self.built().filter(|change| !change.files.is_empty());
                let good = Good { programs, change };
                if self.follows {
                    self.take(good);
                } else {
                    self.waits = Some(good);
                }
            }
            News::Failed { problems, .. } => {
                self.built();
                self.builds.wrong = problems;
                self.screen.still(true);
            }
            News::Unchanged => {
                self.built();
            }
        }
    }

    /// The build that went on ended, and nothing is wrong. Gives what it was
    /// for.
    fn built(&mut self) -> Option<Change> {
        self.builds.wrong.clear();
        self.screen.still(false);
        self.builds.now.take()
    }

    /// Hears of the builds of the app itself. What is wrong with the code
    /// the other builds say too.
    fn news_of_app(&mut self, news: News) {
        if let News::Built { programs, .. } = news {
            self.own = programs.into_iter().next();
            if self.previews.as_ref().is_some_and(Vec::is_empty) {
                self.show(false);
            }
        }
    }

    /// Shows what `good` built, once its previews are listed.
    fn take(&mut self, good: Good) {
        self.coming = good.change;
        self.listing.1.stop();
        self.listing = (self.listing.0 + 1, Stop::default());
        let (number, stop) = self.listing.clone();
        let programs: Vec<Program> =
            good.programs.into_iter().map(|path| self.program(path)).collect();
        let post = self.post.clone();
        let lists = move || {
            if let Some(found) = list(&programs, &stop) {
                post.put(Event::Listed(number, found));
            }
        };
        if let Err(error) = thread::Builder::new().name("preview-list".into()).spawn(lists) {
            self.listed(Err(error.to_string()));
        }
    }

    fn program(&self, path: PathBuf) -> Program {
        let resources = Some(self.resources.clone());
        Program { path, project: self.project.folder.clone(), resources }
    }

    /// The previews of the last build are `found`.
    fn listed(&mut self, found: std::result::Result<Vec<Found>, String>) {
        let found = match found {
            Ok(found) => found,
            Err(why) => {
                self.unlisted = Some(why);
                return;
            }
        };
        self.unlisted = None;
        if found.is_empty() {
            self.chosen = None;
            self.grid.clear();
            self.previews = Some(found);
            self.build_app();
            // Until its next build it is the last one.
            if self.own.is_some() {
                self.show(false);
            }
            return;
        }
        // Its end waits for Cargo's.
        if let Some(app) = self.app.take() {
            thread::spawn(|| drop(app));
        }
        self.own = None;
        let there = |test: &String| found.iter().any(|one| one.listed.test == *test);
        if let Some(asked) = &self.asked
            && let Some(one) = found.iter().find(|one| previews::is_called(&one.listed, asked))
        {
            self.chosen = Some(one.listed.test.clone());
            self.asked = None;
        } else if !self.chosen.as_ref().is_some_and(there) {
            self.chosen = found.first().map(|one| one.listed.test.clone());
        }
        self.previews = Some(found);
        let anew = std::mem::take(&mut self.anew);
        self.show(anew);
        self.ask_grid();
        self.look();
    }

    /// Has the app itself built from now on.
    fn build_app(&mut self) {
        if self.app.is_some() || self.watch.is_none() {
            return;
        }
        let post = self.post.clone();
        let news = move |one| post.put(Event::App(one));
        match Watch::start(self.project.clone(), Wanted::Program, news) {
            Ok(app) => self.app = Some(app),
            Err(error) => self.unlisted = Some(error.to_string()),
        }
    }

    /// Shows the chosen preview, or the app itself where there is none.
    fn show(&mut self, anew: bool) {
        let which = match self.chosen() {
            Some(found) => {
                let test = Some(found.listed.test.clone());
                Which { program: self.program(found.program.clone()), test }
            }
            None => match &self.own {
                Some(own) => Which { program: self.program(own.clone()), test: None },
                None => return,
            },
        };
        self.screen.show(which, anew, Instant::now());
    }

    /// Shows the preview that the test `test` runs.
    pub fn choose(&mut self, test: &str) {
        let there = |found: &Vec<Found>| found.iter().any(|one| one.listed.test == test);
        if self.chosen.as_deref() == Some(test) || !self.previews.as_ref().is_some_and(there) {
            return;
        }
        self.chosen = Some(test.to_owned());
        self.asked = None;
        if !self.catch_up() {
            self.show(false);
            self.ask_grid();
        }
    }

    /// Shows what is chosen from its beginning, with no files.
    pub fn begin_anew(&mut self) {
        self.anew = self.catch_up();
        if !self.anew {
            self.show(true);
        }
    }

    /// Whether the window shows the variants, which are made only then.
    pub fn show_grid(&mut self, shows: bool) {
        if std::mem::replace(&mut self.shows_grid, shows) == shows {
            return;
        }
        if !shows {
            self.grid.stop();
        } else if !self.catch_up() {
            self.ask_grid();
        }
    }

    fn ask_grid(&mut self) {
        let Some(found) = self.chosen().filter(|_| self.shows_grid) else { return };
        let (program, listed) = (self.program(found.program.clone()), found.listed.clone());
        let post = self.post.clone();
        self.grid.ask(program, listed, move |number, said| post.put(Event::Grid(number, said)));
    }

    /// Whether the window shows the pictures that differ, which are compared
    /// only then.
    pub fn show_golden(&mut self, shows: bool) {
        if std::mem::replace(&mut self.shows_golden, shows) == shows {
            return;
        }
        if !shows {
            self.golden.stop();
        } else if !self.catch_up() {
            self.look();
        }
    }

    /// The preview that the golden picture of `difference` is of, and the
    /// variant.
    pub fn preview_of<'a>(&'a self, difference: &'a Difference) -> Option<(&'a Listed, &'a str)> {
        let mut found = self.previews()?.iter();
        found.find_map(|one| difference.preview(std::slice::from_ref(&one.listed)))
    }

    /// The programs that have the previews, with those that each has.
    pub fn programs(&self) -> Vec<(Program, Vec<Listed>)> {
        let mut programs: Vec<(Program, Vec<Listed>)> = Vec::new();
        for one in self.previews.iter().flatten() {
            let there = programs.iter().position(|(program, _)| program.path == one.program);
            let place = there.unwrap_or_else(|| {
                programs.push((self.program(one.program.clone()), Vec::new()));
                programs.len() - 1
            });
            programs[place].1.push(one.listed.clone());
        }
        programs
    }

    /// Has the golden pictures compared.
    fn look(&mut self) {
        if self.previews.is_none() || !self.shows_golden {
            return;
        }
        let (programs, post) = (self.programs(), self.post.clone());
        self.golden.look(programs, move |number, said| post.put(Event::Golden(number, said)));
    }

    /// Takes the golden pictures of `names` as the app draws them now, or
    /// leaves them as they are.
    pub fn settle(&mut self, names: &[String], takes: bool) {
        let post = self.post.clone();
        let said = move |number, said| post.put(Event::Golden(number, said));
        self.golden.settle(names, takes, said);
    }

    /// The person did `input` in the picture, or something changed around
    /// it.
    pub fn input(&mut self, input: Input) {
        self.screen.input(input);
    }

    /// The window that shows the app as it was has this much room.
    pub fn past_has_room(&mut self, room: Room) {
        self.screen.past_mut().has_room(room);
    }

    /// Whether a program waits to hear that its picture was shown.
    pub fn owes(&self) -> bool {
        self.screen.owes()
    }

    /// The picture was shown.
    pub fn presented(&mut self) {
        self.screen.presented();
    }

    /// Shows the preview with `shown` from now on.
    pub fn show_with(&mut self, shown: Shown) {
        self.screen.show_with(shown);
    }

    /// Answers the question of the app's that is open.
    pub fn answer(&mut self, allow: bool, once: bool) {
        self.screen.answer(allow, once);
    }

    /// Presses a notification of the app's, or a button of it.
    pub fn press(&mut self, notice: &str, button: Option<usize>) {
        self.screen.press(notice, button);
    }

    /// When [`Session::time`] is to be called, if nothing is heard before.
    pub fn wakes_at(&self) -> Option<Instant> {
        self.screen.wakes_at()
    }

    /// Goes on without what takes longer than it may.
    pub fn time(&mut self) {
        self.screen.time(Instant::now());
    }

    /// The path of `file` as the person knows it, below the project.
    pub fn short<'a>(&self, file: &'a Path) -> &'a Path {
        file.strip_prefix(&self.project.folder).unwrap_or(file)
    }
}

/// The previews of all of `programs`, one program after the other. None if
/// it was stopped.
fn list(programs: &[Program], stop: &Stop) -> Option<std::result::Result<Vec<Found>, String>> {
    let mut all = Vec::new();
    for program in programs {
        match previews::list(program, stop) {
            Ok(Some(listed)) => {
                all.extend(listed.into_iter().map(|one| Found {
                    program: program.path.clone(),
                    listed: Listed { name: cut(&one.name), ..one },
                }));
            }
            Ok(None) => return None,
            Err(error) => return Some(Err(error.to_string())),
        }
    }
    let place = |one: &Found| (one.listed.file.clone(), one.listed.line);
    all.sort_by_key(place);
    all.truncate(PREVIEWS_MOST);
    Some(Ok(all))
}

#[cfg(test)]
pub(crate) mod tests;
