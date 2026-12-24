// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use app_build::cargo::Package;
use app_build::kit::{About, Kit};
use app_watch::Level;
use app_watch::alive::Ended;
use dukui_host::wire::{Say, Tell};
use dukui_platform::{Modifiers, PointerKind};

use super::screen::tests::{Asked, Fakes, Log, pixel, started};
use super::*;

/// A session whose builds, listings and programs a test speaks for.
struct Rig {
    session: Session<Fakes>,
    log: Log,
    taken: Taken<Event>,
}

impl Rig {
    fn new(preview: Option<&str>) -> Rig {
        let log = Log::default();
        let starts = Fakes { log: log.clone(), broken: false };
        let (post, taken) = row();
        let session = Session::with(opening(preview), post, starts);
        Rig { session, log, taken }
    }

    /// One whose first build has the previews `long` and `quick`, and shows
    /// the first.
    fn showing() -> Rig {
        let mut rig = Rig::new(None);
        rig.builds(&[]);
        rig.lists(&["long", "quick"]);
        rig.paints(1);
        rig.log.take();
        rig
    }

    fn hear(&mut self, news: News) {
        self.session.hear(Event::Previews(news));
    }

    /// The change of `files` builds well.
    fn builds(&mut self, files: &[&str]) {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        let saved = SystemTime::now();
        self.hear(News::Building { files, saved });
        let (programs, warnings) = (vec!["notes-tests".into()], Vec::new());
        self.hear(News::Built { programs, saved, took: Duration::ZERO, warnings });
    }

    fn fails(&mut self) {
        let saved = SystemTime::now();
        self.hear(News::Building { files: vec!["src/main.rs".into()], saved });
        self.hear(News::Failed { problems: vec![problem()], saved });
    }

    /// The change of `files` builds well, of the app itself.
    fn builds_app(&mut self, program: &str, files: &[&str]) {
        let files = files.iter().map(PathBuf::from).collect();
        let saved = SystemTime::now();
        self.session.hear(Event::App(News::Building { files, saved }));
        let (programs, warnings) = (vec![program.into()], Vec::new());
        let built = News::Built { programs, saved, took: Duration::ZERO, warnings };
        self.session.hear(Event::App(built));
    }

    /// The last build's previews are `names`, each in its module.
    fn lists(&mut self, names: &[&str]) {
        let found = names.iter().map(|name| found(name)).collect();
        self.session.hear(Event::Listed(self.session.listing.0, Ok(found)));
    }

    fn paints(&mut self, number: u64) {
        self.session.hear(Event::Heard(number, Heard::Painted(pixel(7))));
    }

    /// The tests that were started since this was last called.
    fn starts(&self) -> Vec<(u64, Asked)> {
        let mut asked = self.log.take();
        asked.retain(|(_, asked)| matches!(asked, Asked::Started { .. }));
        asked
    }

    fn chosen(&self) -> Option<&str> {
        self.session.chosen().map(|one| &*one.listed.test)
    }
}

fn problem() -> Problem {
    Problem {
        level: Level::Error,
        code: None,
        message: "expected `;`".into(),
        file: None,
        line: 0,
        column: 0,
        text: String::new(),
        marked: (0, 0),
        rendered: String::new(),
    }
}

pub fn opening(preview: Option<&str>) -> Opening {
    let package = Package {
        manifest: "/home/ada/notes/Cargo.toml".into(),
        name: "notes".into(),
        program: "notes".into(),
        workspace: "/home/ada/notes".into(),
        target: "/home/ada/notes/target".into(),
    };
    let about =
        About { sdk: "1.1".into(), rust: "nightly".into(), given: Vec::new(), changed: Vec::new() };
    let project = Project {
        folder: "/home/ada/notes".into(),
        kit: Kit { folder: "kit".into(), about },
        toolchain: "toolchain".into(),
        wrapper: "dukovo".into(),
        package,
    };
    let preview = preview.map(str::to_owned);
    Opening { project, resources: "res".into(), data: "data".into(), preview }
}

/// Something the person does in the picture.
fn press() -> Input {
    Input::Pointer { kind: PointerKind::Move, x: 1.0, y: 1.0, modifiers: Modifiers::default() }
}

fn test_of(name: &str) -> String {
    format!("editor::{name}::dukui_preview")
}

fn found(name: &str) -> Found {
    let listed = Listed {
        test: test_of(name),
        name: format!("{name} notes"),
        file: "src/editor.rs".into(),
        line: 7,
        golden: false,
        page: false,
    };
    Found { program: "notes-tests".into(), listed }
}

#[test]
fn the_first_preview_shows_once_its_program_paints() {
    let mut rig = Rig::new(None);
    rig.builds(&[]);
    assert!(rig.session.previews().is_none(), "they are still being listed");
    rig.lists(&["long", "quick"]);
    assert_eq!(rig.session.previews().unwrap().len(), 2);
    assert_eq!(rig.chosen(), Some(&*test_of("long")));
    assert_eq!(rig.starts(), [(1, started(&test_of("long"), true))]);
    assert!(rig.session.since().is_none());
    rig.paints(1);
    // No change brought it.
    assert_eq!(rig.session.since().unwrap().change, None);
}

#[test]
fn the_preview_asked_for_shows_first_by_its_name_or_its_function() {
    for asked in ["quick notes", "Quick Notes", "quick"] {
        let mut rig = Rig::new(Some(asked));
        rig.builds(&[]);
        rig.lists(&["long", "quick"]);
        assert_eq!(rig.chosen(), Some(&*test_of("quick")), "{asked}");
        assert_eq!(rig.session.missing(), None);
    }
}

#[test]
fn a_preview_that_is_not_there_is_said_and_shows_as_it_is_written() {
    let mut rig = Rig::new(Some("empty"));
    assert_eq!(rig.session.missing(), None, "nothing is known yet");
    rig.builds(&[]);
    rig.lists(&["long"]);
    assert_eq!(rig.session.missing(), Some("empty"));
    assert_eq!(rig.chosen(), Some(&*test_of("long")));
    rig.builds(&["src/editor.rs"]);
    rig.lists(&["long", "empty"]);
    assert_eq!(rig.session.missing(), None);
    assert_eq!(rig.chosen(), Some(&*test_of("empty")));
}

#[test]
fn a_change_shows_in_the_same_preview_and_says_what_it_was() {
    let mut rig = Rig::showing();
    rig.session.choose(&test_of("quick"));
    rig.paints(2);
    rig.log.take();
    rig.builds(&["src/editor.rs"]);
    // Others come before it now.
    rig.lists(&["a", "long", "quick"]);
    assert_eq!(rig.chosen(), Some(&*test_of("quick")));
    let starts = (3, started(&test_of("quick"), false));
    assert_eq!(rig.log.take(), [starts, (2, Asked::Told(Tell::Save("steps".into())))]);
    // It ends as it is asked, so the next one begins as the app does.
    let ended = Ended { good: false, how: String::new(), said: Vec::new() };
    rig.session.hear(Event::Heard(2, Heard::Ended(ended)));
    rig.paints(2);
    assert_eq!(rig.session.since().unwrap().change, None, "that was the last one's");
    rig.paints(3);
    let since = rig.session.since().unwrap();
    assert_eq!(since.change.as_ref().unwrap().files, [Path::new("src/editor.rs")]);
    assert!(since.after().is_some());
}

#[test]
fn the_first_preview_shows_where_the_chosen_one_is_gone() {
    let mut rig = Rig::showing();
    rig.builds(&["src/editor.rs"]);
    rig.lists(&["quick"]);
    assert_eq!(rig.chosen(), Some(&*test_of("quick")));
}

#[test]
fn a_listing_that_a_newer_build_overtook_changes_nothing() {
    let mut rig = Rig::showing();
    rig.builds(&["src/editor.rs"]);
    let old = rig.session.listing.0;
    rig.builds(&["src/editor.rs"]);
    rig.session.hear(Event::Listed(old, Ok(vec![found("old")])));
    assert_eq!(rig.session.previews().unwrap().len(), 2);
}

#[test]
fn a_change_that_does_not_build_leaves_the_picture_to_be_looked_at() {
    let mut rig = Rig::showing();
    rig.fails();
    assert!(rig.session.is_dimmed());
    assert_eq!(rig.session.builds().wrong.len(), 1);
    rig.session.input(press());
    assert!(rig.log.take().is_empty(), "the app is not given what the person does");
    // The change is taken back, which builds nothing.
    rig.hear(News::Building { files: Vec::new(), saved: SystemTime::now() });
    rig.hear(News::Unchanged);
    assert!(!rig.session.is_dimmed());
    rig.session.input(press());
    assert_eq!(rig.log.take(), [(1, Asked::Told(Tell::Input(press())))]);
}

#[test]
fn what_was_built_waits_while_the_code_is_not_followed() {
    let mut rig = Rig::showing();
    rig.session.follow(false);
    let listed = rig.session.listing.0;
    rig.builds(&["src/a.rs"]);
    rig.builds(&["src/b.rs"]);
    assert_eq!(rig.session.listing.0, listed);
    rig.session.follow(true);
    assert_eq!(rig.session.listing.0, listed + 1, "only the last one is listed");
    let lists = rig.session.lists.as_ref().unwrap();
    assert_eq!(lists.files, [Path::new("src/b.rs")]);
}

#[test]
fn another_preview_shows_the_last_build_though_the_code_is_not_followed() {
    let mut rig = Rig::showing();
    rig.session.follow(false);
    rig.builds(&["src/a.rs"]);
    rig.session.choose(&test_of("quick"));
    assert!(rig.starts().is_empty(), "its files are of a build that may be gone");
    rig.lists(&["long", "quick"]);
    assert_eq!(rig.starts(), [(2, started(&test_of("quick"), true))]);
    rig.builds(&["src/b.rs"]);
    rig.session.begin_anew();
    rig.lists(&["long", "quick"]);
    assert_eq!(rig.starts(), [(3, started(&test_of("quick"), true))]);
}

#[test]
fn a_picture_the_app_reads_again_shows_in_the_program_that_runs() {
    let mut rig = Rig::showing();
    let files = vec![PathBuf::from("i18n/en-US/app.ftl")];
    rig.hear(News::Assets { files: files.clone(), saved: SystemTime::now() });
    assert_eq!(rig.log.take(), [(1, Asked::Told(Tell::Reread(files.clone())))]);
    rig.paints(1);
    assert_eq!(rig.session.since().unwrap().change.as_ref().unwrap().files, files);
}

#[test]
fn an_app_with_no_previews_shows_itself_until_it_has_one() {
    let mut rig = Rig::new(None);
    rig.builds(&[]);
    rig.lists(&[]);
    assert!(rig.starts().is_empty(), "the app itself is not built yet");
    rig.builds_app("notes", &[]);
    assert_eq!(rig.starts(), [(1, Asked::Started { test: None, fresh: true })]);
    assert!(rig.session.chosen().is_none());
    rig.paints(1);
    rig.builds(&["src/editor.rs"]);
    rig.lists(&["long"]);
    assert_eq!(rig.starts(), [(2, started(&test_of("long"), true))]);
}

/// One whose app has no previews and shows itself.
fn showing_itself() -> Rig {
    let mut rig = Rig::new(None);
    rig.builds(&[]);
    rig.lists(&[]);
    rig.builds_app("notes", &[]);
    rig.paints(1);
    rig.log.take();
    rig
}

#[test]
fn an_app_that_shows_itself_is_started_once_for_a_change_and_says_which() {
    let mut rig = showing_itself();
    rig.builds(&["src/main.rs"]);
    rig.lists(&[]);
    assert!(rig.starts().is_empty(), "its own program is still the last one");
    rig.builds_app("notes", &["src/main.rs"]);
    assert_eq!(rig.starts(), [(2, Asked::Started { test: None, fresh: false })]);
    let ended = Ended { good: true, how: String::new(), said: Vec::new() };
    rig.session.hear(Event::Heard(1, Heard::Ended(ended)));
    rig.paints(2);
    let since = rig.session.since().unwrap();
    assert_eq!(since.change.as_ref().unwrap().files, [Path::new("src/main.rs")]);
}

#[test]
fn an_app_that_shows_itself_waits_too_while_the_code_is_not_followed() {
    let mut rig = showing_itself();
    rig.session.follow(false);
    rig.builds_app("a", &["src/a.rs"]);
    rig.builds_app("b", &["src/b.rs"]);
    assert!(rig.starts().is_empty());
    rig.session.follow(true);
    assert_eq!(rig.starts().len(), 1);
    assert_eq!(rig.session.own.as_deref(), Some(Path::new("b")));
    rig.session.follow(false);
    rig.builds(&["src/c.rs"]);
    rig.session.begin_anew();
    rig.lists(&[]);
    assert_eq!(rig.starts(), [(3, Asked::Started { test: None, fresh: true })]);
}

#[test]
fn what_is_wrong_with_the_app_alone_is_said_until_it_is_right() {
    let mut rig = showing_itself();
    rig.session
        .hear(Event::App(News::Failed { problems: vec![problem()], saved: SystemTime::now() }));
    assert!(rig.session.is_dimmed());
    assert_eq!(rig.session.builds().wrong.len(), 1);
    rig.builds_app("notes", &["src/main.rs"]);
    assert!(!rig.session.is_dimmed());
    // What the other builds say of the same code stays.
    rig.fails();
    rig.builds_app("notes", &["src/main.rs"]);
    assert!(rig.session.is_dimmed());
}

#[test]
fn a_preview_that_shows_while_a_build_is_listed_does_not_show_its_change() {
    let mut rig = Rig::showing();
    rig.builds(&["src/editor.rs"]);
    rig.session.choose(&test_of("quick"));
    rig.paints(2);
    assert_eq!(rig.session.since().unwrap().change, None, "it is of the build before");
    rig.lists(&["long", "quick"]);
    rig.session.hear(Event::Heard(2, Heard::Said(Say::NotSaved("full".into()))));
    let ended = Ended { good: true, how: String::new(), said: Vec::new() };
    rig.session.hear(Event::Heard(2, Heard::Ended(ended)));
    rig.paints(3);
    assert!(rig.session.since().unwrap().change.is_some());
}

#[test]
fn a_preview_in_the_library_and_in_the_program_is_listed_once() {
    let in_both = |name| [found(name), Found { program: "notes-library".into(), ..found(name) }];
    let mut other = found("quick");
    other.listed.line = 90;
    let all = in_both("long").into_iter().chain([other.clone()]).chain(in_both("quick"));
    let listed = by_place(all.collect());
    let first = |name| in_both(name)[1].clone();
    assert_eq!(listed, [first("long"), first("quick"), other]);
}

#[test]
fn previews_that_cannot_be_listed_leave_the_last_ones() {
    let mut rig = Rig::showing();
    rig.builds(&["src/editor.rs"]);
    let number = rig.session.listing.0;
    rig.session.hear(Event::Listed(number, Err("it ended".into())));
    assert_eq!(rig.session.unlisted(), Some("it ended"));
    assert_eq!(rig.session.previews().unwrap().len(), 2);
    rig.builds(&["src/editor.rs"]);
    rig.lists(&["long"]);
    assert_eq!(rig.session.unlisted(), None);
}

#[test]
fn the_variants_are_made_only_while_they_show() {
    let mut rig = Rig::showing();
    assert!(!rig.session.grid().is_asking());
    rig.session.show_grid(true);
    assert!(rig.session.grid().is_asking());
    rig.session.show_grid(false);
    assert!(!rig.session.grid().is_asking());
}

#[test]
fn the_golden_pictures_are_compared_only_while_what_differs_shows() {
    let mut rig = Rig::showing();
    assert!(!rig.session.golden().is_looking());
    rig.session.show_golden(true);
    assert!(rig.session.golden().is_looking());
    rig.session.show_golden(false);
    assert!(!rig.session.golden().is_looking());
}

#[test]
fn what_the_kit_changes_in_the_project_is_named_up_to_a_bound() {
    let mut rig = Rig::new(None);
    for _ in 0..=MOVED_MOST {
        rig.hear(News::Moved("winit 0.31.0".into()));
    }
    assert_eq!(rig.session.builds().moved.len(), MOVED_MOST);
}

#[test]
fn the_threads_of_a_session_that_ends_end() {
    let rig = Rig::showing();
    let post = rig.session.post.clone();
    drop(rig.session);
    // Nobody takes these out of the row, which has room for fewer.
    for _ in 0..10_000 {
        post.put(Event::Previews(News::Unchanged));
    }
    drop(rig.taken);
}
