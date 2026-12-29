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
pub mod work;

use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use app_build::Result;
use app_watch::alive::Heard;
use app_watch::pictures::{Difference, Pictures};
use app_watch::previews::{self, Program, Stop};
use app_watch::{News, Opening, Problem, Project, Wanted, Watch};
use dukui_host::game::Plays;
use dukui_host::report::Listed;
use dukui_host::shown::Shown;
use dukui_host::wire::Wants;
use dukui_host::{Input, Room};

use self::apps::Apps;
use self::golden::Golden;
use self::grid::Grid;
use self::post::{Post, Taken, Weighs, row};
use self::scene::{Errand, cut};
use self::screen::{Screen, Starts, Which};
use self::work::AtWork;

/// How many previews are listed, which is more than anyone finds one in.
const PREVIEWS_MOST: usize = 2000;
/// How many crates that were moved to another version are named.
const MOVED_MOST: usize = 100;

/// How long a window that is told to close has for it: more than all that is
/// waited for then, its programs, its threads and Cargo.
const CLOSES_MOST: Duration = Duration::from_secs(12);
/// How long what is at work is waited for as the window closes. What was
/// stopped is over at once, and a picture that is taken is soon written.
const WORKS_MOST: Duration = Duration::from_secs(3);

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
    /// Something that was opened outside of the window failed.
    Failed(Failed),
    /// Who started the window wants it closed.
    Ends,
}

/// What was opened outside of the window, and failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    /// What it is.
    pub what: Opened,
    /// The editor's program, or the folder of the other app.
    pub name: String,
    /// How it ended, in the words of the system.
    pub how: String,
}

/// What is opened outside of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    /// The person's editor.
    Editor,
    /// The window of another app.
    App,
}

impl Weighs for Event {
    /// Those of what a program says. A picture of it waits alone, and the
    /// variants' are small.
    fn bytes(&self) -> usize {
        if let Event::Heard(_, Heard::Said(said)) = self { said.size() } else { 0 }
    }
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
    /// What a clock on the wall shows.
    now: fn() -> SystemTime,
    /// What the threads do that is waited for at the end.
    at_work: AtWork,
    /// Dropped before the watches, which clear away the files of its
    /// programs: Windows keeps the file of one that still runs.
    screen: Screen<S>,
    /// None in a test.
    watch: Option<Watch>,
    /// Builds the app itself, as long as it has no previews.
    app: Option<Watch>,
    builds: Builds,
    /// Whether what is wrong in `builds` is of the app itself alone.
    app_is_wrong: bool,
    /// Whether good builds are shown as they come.
    follows: bool,
    /// The one that came while they were not. Whatever else is to show shows
    /// this one.
    waits: Option<Good>,
    /// What shows after the next listing begins with no files.
    anew: bool,
    /// The number of the last listing, and what ends it.
    listing: (u64, Stop),
    /// The change of the build that is listed.
    lists: Option<Change>,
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
    /// The change that is built now of the app itself.
    own_change: Option<Change>,
    /// The last good build of the app itself, until it shows.
    own_waits: Option<Good>,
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
    /// Lets go of the threads, which wait for room in the row else, and lets
    /// them clear away what they leave.
    fn drop(&mut self) {
        self.post.close();
        self.listing.1.stop();
        self.grid.stop();
        self.golden.stop();
        self.at_work.wait(WORKS_MOST);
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
        let at_work = AtWork::default();
        let golden = Golden::new(Pictures::of(&opening.project.package), at_work.clone());
        Session {
            project: opening.project,
            resources: opening.resources,
            post,
            now: SystemTime::now,
            at_work: at_work.clone(),
            screen: Screen::new(starts),
            watch: None,
            app: None,
            builds: Builds::default(),
            app_is_wrong: false,
            follows: true,
            waits: None,
            anew: false,
            listing: (0, Stop::default()),
            lists: None,
            previews: None,
            unlisted: None,
            asked: opening.preview,
            chosen: None,
            own: None,
            own_change: None,
            own_waits: None,
            coming: None,
            reread: None,
            since: None,
            grid: Grid::new(at_work),
            shows_grid: false,
            golden,
            shows_golden: false,
        }
    }

    /// The same with `now` for the clock on the wall, whose window looks the
    /// same whenever it is drawn.
    #[cfg(test)]
    pub(crate) fn with_clock(mut self, now: fn() -> SystemTime) -> Session<S> {
        self.now = now;
        self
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
        if follows && !self.catch_up() && self.own_waits.is_some() {
            self.show(false);
        }
    }

    /// Shows the build that waits. Returns whether there is one.
    fn catch_up(&mut self) -> bool {
        self.waits.take().map(|good| self.take(good)).is_some()
    }

    /// Where a thread of the window's own puts what it hears.
    pub fn post(&self) -> Post<Event> {
        self.post.clone()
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
            // It is the window that says so, or closes.
            Event::Failed(_) | Event::Ends => {}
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
            self.since = Some(Since { at: (self.now)(), change });
            // It is started again, and shows the app as it was, for as long
            // as it shows, however many builds come.
            for watch in self.watch.iter().chain(&self.app) {
                self.screen.program().inspect(|program| watch.hold(program));
            }
        } else if painted && shown == Some(number) && self.reread.is_some() {
            self.since = Some(Since { at: (self.now)(), change: self.reread.take() });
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
                self.wrong(problems);
            }
            News::Unchanged => {
                self.built();
            }
        }
    }

    /// The build that went on ended, and nothing is wrong. Gives what it was
    /// for.
    fn built(&mut self) -> Option<Change> {
        self.right();
        self.builds.now.take()
    }

    /// Nothing is wrong with the code any more.
    fn right(&mut self) {
        self.app_is_wrong = false;
        self.builds.wrong.clear();
        self.screen.still(false);
    }

    /// The code does not build, for these `problems`.
    fn wrong(&mut self, problems: Vec<Problem>) {
        self.builds.wrong = problems;
        self.screen.still(true);
    }

    /// Hears of the builds of the app itself, which one with previews has no
    /// more. What is told here of none of them the other builds tell.
    fn news_of_app(&mut self, news: News) {
        if !self.has_no_previews() {
            return;
        }
        match news {
            News::Building { files, saved } => self.own_change = Some(Change { files, saved }),
            News::Built { programs, .. } => {
                self.app_is_right();
                let change = self.own_change.take().filter(|change| !change.files.is_empty());
                self.own_waits = Some(Good { programs, change });
                if self.follows || self.screen.number().is_none() {
                    self.show(false);
                }
            }
            // The previews are built without what is of the app alone.
            News::Failed { problems, .. } if self.builds.wrong.is_empty() => {
                self.wrong(problems);
                self.app_is_wrong = true;
            }
            News::Unchanged => self.app_is_right(),
            _ => {}
        }
    }

    fn app_is_right(&mut self) {
        if self.app_is_wrong {
            self.right();
        }
    }

    /// Whether the app is known to have no previews, so that it shows itself.
    fn has_no_previews(&self) -> bool {
        self.previews.as_ref().is_some_and(Vec::is_empty)
    }

    /// Shows what `good` built, once its previews are listed.
    fn take(&mut self, good: Good) {
        self.lists = good.change;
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
        let change = self.lists.take();
        let anew = std::mem::take(&mut self.anew);
        if found.is_empty() {
            let shows_itself = self.has_no_previews();
            self.chosen = None;
            self.grid.clear();
            self.previews = Some(found);
            self.build_app();
            if !shows_itself {
                self.coming = change;
            }
            // Its own builds show it, but for one that waits for this.
            if anew || !shows_itself || self.own_waits.is_some() {
                self.show(anew);
            }
            return;
        }
        if let Some(app) = self.app.take() {
            let work = self.at_work.begin();
            // Its end waits for Cargo's.
            let ends = move || {
                drop(app);
                drop(work);
            };
            // Where no thread starts, it is dropped here.
            let _ = thread::Builder::new().name("preview-app-ends".into()).spawn(ends);
        }
        (self.own, self.own_waits, self.own_change) = (None, None, None);
        self.coming = change;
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
            None => {
                if let Some(good) = self.own_waits.take() {
                    self.own = good.programs.into_iter().next();
                    self.coming = good.change.or(self.coming.take());
                }
                let Some(own) = &self.own else { return };
                Which { program: self.program(own.clone()), test: None }
            }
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

    /// The person has the app's game do `plays`.
    pub fn game(&self, plays: Plays) {
        self.screen.game(plays);
    }

    /// The person `wants` something of the element at this place of the
    /// picture, or of the one with the focus, which the program answers.
    pub fn element(&self, at: Option<(f64, f64)>, wants: Wants) {
        self.screen.element(at, wants);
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
    Some(Ok(by_place(all)))
}

/// The previews `all` by their places in the code, each once: a module that
/// is in the app's library and in its program has its previews in the tests
/// of both.
fn by_place(mut all: Vec<Found>) -> Vec<Found> {
    let place = |one: &Found| (one.listed.file.clone(), one.listed.line, one.listed.test.clone());
    all.sort_by_key(|one| (place(one), one.program.clone()));
    all.dedup_by_key(|one| place(one));
    all.truncate(PREVIEWS_MOST);
    all
}

#[cfg(test)]
pub(crate) mod tests;
