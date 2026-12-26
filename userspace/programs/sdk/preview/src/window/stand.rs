// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window whose builds, listings and programs a [`Script`] speaks for, for
//! its previews and its tests. The app it shows is Notes, in the folder
//! `/home/ada/notes`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};
use std::{fs, io};

use accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use app_watch::alive::Heard;
use app_watch::pictures::{Change, Difference, Differs, Place};
use app_watch::{Level, News, Problem};
use dukui::image::ImageKind;
use dukui::prelude::*;
use dukui_host::report::{Finding, Level as Weight, Listed};
use dukui_host::wire::{Say, Tell};
use dukui_host::{Input, News as Told, Placed, Room};
use dukui_platform::{Area, Limits, WindowId};

use super::past::{Past, Was};
use super::viewing::{View, Viewing};
use super::with::With;
use super::{FIRST_SIZE, ID, Window};
use crate::session::golden::{self, Seen};
use crate::session::grid::{self, Cell};
use crate::session::picture::Picture;
use crate::session::post::{Post, Taken, row};
use crate::session::screen::tests::{Fake, Fakes, Log, painted};
use crate::session::screen::{Runs, Starts, Which};
use crate::session::tests::opening;
use crate::session::{Event, Found, Session};

/// The previews of Notes: their functions, names, files and lines.
const PREVIEWS: [(&str, &str, &str, u32); 6] = [
    ("editor::empty", "Empty", "src/editor.rs", 41),
    ("editor::long_titles", "Long titles", "src/editor.rs", 52),
    ("editor::offline", "Offline", "src/editor.rs", 63),
    ("library::one_note", "One note", "src/library.rs", 70),
    ("library::thousand_notes", "A thousand notes", "src/library.rs", 88),
    ("settings::settings", "Settings", "src/settings.rs", 30),
];

/// How large Notes' window is, in points.
const WINDOW: (u32, u32) = (760, 480);
/// The desktop that shows around it, in points.
const AROUND: u32 = 28;
/// The room a program paints in until it is told of the one there is.
const ROOM_AT_FIRST: Room =
    Room { width: WINDOW.0 + 2 * AROUND, height: WINDOW.1 + 2 * AROUND, scale: 1.0 };

/// What the session hears, in its order.
pub struct Script {
    post: Post<Event>,
    painter: Arc<Painter>,
    files: Arc<Files>,
}

/// The programs of Notes, which only say what a [`Script`] does.
pub struct Programs {
    fakes: Fakes,
    painter: Arc<Painter>,
    /// The files that the window shows, which go once it has.
    _files: Arc<Files>,
}

/// One of them.
pub struct Program {
    fake: Fake,
    number: u64,
    painter: Arc<Painter>,
}

impl Starts for Programs {
    type Runs = Program;

    fn start(&mut self, which: &Which, fresh: bool, number: u64) -> io::Result<Program> {
        let fake = self.fakes.start(which, fresh, number)?;
        Ok(Program { fake, number, painter: Arc::clone(&self.painter) })
    }

    fn recording(&self) -> PathBuf {
        self.fakes.recording()
    }
}

impl Runs for Program {
    fn tell(&self, tell: Tell) {
        if let Tell::Input(Input::Room(room)) = &tell {
            self.painter.has_room(self.number, *room);
        }
        self.fake.tell(tell);
    }

    fn printed(&self) -> Vec<String> {
        self.fake.printed()
    }
}

/// What paints Notes for the programs, each as large as its room.
struct Painter {
    post: Post<Event>,
    /// The room of each, and whether it paints already.
    programs: Mutex<HashMap<u64, (Option<Room>, bool)>>,
}

impl Painter {
    fn has_room(&self, number: u64, room: Room) {
        self.change(number, |known| known.0 = Some(room));
    }

    fn begins(&self, number: u64) {
        self.change(number, |known| known.1 = true);
    }

    fn change(&self, number: u64, change: impl FnOnce(&mut (Option<Room>, bool))) {
        let mut programs = self.programs.lock().unwrap();
        let known = programs.entry(number).or_default();
        change(known);
        if let (room, true) = known {
            let room = room.unwrap_or(ROOM_AT_FIRST);
            let picture = painted(room.width, room.height, &notes(room));
            self.post.put(Event::Heard(number, Heard::Painted(picture)));
        }
    }
}

/// A folder for pictures, which goes when this does.
struct Files(PathBuf);

impl Files {
    fn new() -> Files {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("dukovo-preview-stand-{}-{number}", std::process::id());
        Files(std::env::temp_dir().join(name))
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(&self.0).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        // It is there only if something was written.
        _ = fs::remove_dir_all(&self.0);
    }
}

impl Script {
    /// The change of `files` builds well.
    pub fn builds(&self, files: &[&str]) {
        let saved = SystemTime::now() - Duration::from_millis(1300);
        let files = files.iter().map(PathBuf::from).collect();
        self.post.put(Event::Previews(News::Building { files, saved }));
        let (programs, warnings) = (vec!["notes-tests".into()], Vec::new());
        self.post.put(Event::Previews(News::Built {
            programs,
            saved,
            took: Duration::from_millis(900),
            warnings,
        }));
    }

    /// The app itself is built, which shows where it has no previews.
    pub fn starts(&self) {
        self.post.put(Event::App(News::Built {
            programs: vec!["notes".into()],
            saved: SystemTime::now(),
            took: Duration::from_millis(900),
            warnings: Vec::new(),
        }));
    }

    /// `dukovo` ended.
    pub fn ends(&self) {
        self.post.put_first(Event::Ends);
    }

    /// The first build ends well, with all of Notes' previews, and the
    /// first of them shows.
    pub fn shows(&self) {
        self.builds(&[]);
        self.lists(1, &PREVIEWS.map(|(function, ..)| function));
        self.paints(1);
    }

    /// The listing `number` found those of Notes' previews whose functions
    /// are `functions`.
    pub fn lists(&self, number: u64, functions: &[&str]) {
        let found = PREVIEWS.iter().filter(|(function, ..)| functions.contains(function));
        let found = found.map(|&(function, name, file, line)| Found {
            program: "notes-tests".into(),
            listed: Listed {
                test: test_of(function),
                name: name.to_owned(),
                file: file.into(),
                line,
                golden: true,
                page: false,
            },
        });
        self.post.put(Event::Listed(number, Ok(found.collect())));
    }

    /// The program `number` paints Notes, now and as its room changes.
    pub fn paints(&self, number: u64) {
        self.painter.begins(number);
        self.titles(number, "Notes");
    }

    /// The program `number` says `said`.
    pub fn says(&self, number: u64, said: Say) {
        self.post.put(Event::Heard(number, Heard::Said(said)));
    }

    /// The program `number` asks for how it was, which `copy` shows.
    pub fn goes_back(&self, number: u64, copy: u64) {
        self.says(number, Say::Past { file: "steps".into(), step: 118 });
        self.painter.begins(copy);
        self.titles(copy, PAST_TITLE);
        self.says(copy, Say::Played { kept: 118, steps: 118, stopped: None, differs: None });
    }

    /// The first window of the program `number` has this title.
    fn titles(&self, number: u64, title: &str) {
        let (width, height) = WINDOW;
        let size = dukui_platform::Size { width, height };
        let (title, limits) = (title.to_owned(), Limits::default());
        self.says(number, Say::News(Told::Main { title, size, room: size, limits, edited: false }));
    }

    /// A change of src/editor.rs does not build.
    pub fn fails(&self) {
        self.fails_with("src/editor.rs", Self::mismatched());
    }

    /// A change of Cargo.toml does not build, and Cargo names no place.
    pub fn fails_nowhere(&self) {
        let said = "error: no matching package named `dukuy` found".to_owned();
        let nowhere =
            Problem { file: None, line: 0, column: 0, rendered: said, ..Self::mismatched() };
        self.fails_with("Cargo.toml", nowhere);
    }

    fn fails_with(&self, file: &str, problem: Problem) {
        let saved = SystemTime::now();
        self.post.put(Event::Previews(News::Building { files: vec![file.into()], saved }));
        self.post.put(Event::Previews(News::Failed { problems: vec![problem], saved }));
    }

    fn mismatched() -> Problem {
        Problem {
            level: Level::Error,
            code: Some("E0308".to_owned()),
            message: "mismatched types".to_owned(),
            file: Some("/home/ada/notes/src/editor.rs".into()),
            line: 52,
            column: 24,
            text: "    let words: usize = self.title();".to_owned(),
            marked: (23, 35),
            rendered: RENDERED.to_owned(),
        }
    }

    /// The variants of the asking `number` were seen, one of which has
    /// words that are cut.
    pub fn sees(&self, number: u64) {
        let picture = file_of(false);
        for variant in app_watch::variants() {
            let cut = Finding {
                rule: "cut-words".to_owned(),
                level: Weight::Error,
                what: "the words of the button “New note” are cut".to_owned(),
                short: "the button's words are cut".to_owned(),
                place: None,
                made: None,
            };
            let findings = if variant.name == "long-words" { vec![cut] } else { Vec::new() };
            let cell = Cell {
                variant: variant.name,
                picture: Some(Arc::clone(&picture)),
                findings,
                failed: None,
                old: false,
            };
            self.post.put(Event::Grid(number, grid::Said::Seen(cell)));
        }
        self.post.put(Event::Grid(number, grid::Said::Done(Ok(()))));
    }

    /// The look `number` at Notes' golden pictures found that two of them
    /// differ.
    pub fn differs(&self, number: u64) {
        self.differs_in(number, "library-one_note");
    }

    /// The same of the pictures whose names begin with `stem`.
    pub fn differs_in(&self, number: u64, stem: &str) {
        let (was, is) = (file_of(false), file_of(true));
        let file = |name: &str, bytes: &[u8]| self.files.write(name, bytes);
        let (left, top, width, height) = MARK;
        let place = Place { left, top, width, height };
        let one = |variant: &str| Difference {
            name: format!("{stem}-{variant}"),
            before: file(&format!("{variant}-before.png"), &was),
            now: file(&format!("{variant}-now.png"), &is),
            differs: Some(file(&format!("{variant}-differs.png"), &is)),
            change: Change::Differs(Differs { places: vec![place], sizes: None, percent: 0.4 }),
        };
        self.compares(number, vec![one("high-contrast-100-ltr"), one("light-100-ltr")]);
    }

    /// The look `number` found that `differing` differ.
    pub fn compares(&self, number: u64, differing: Vec<Difference>) {
        let seen = Seen {
            differing,
            count: 31,
            compared: Some((SystemTime::now(), Duration::from_millis(4200))),
            part: false,
        };
        self.post.put(Event::Golden(number, golden::Said::Differ(Ok(seen))));
    }

    /// The pictures of the look `number` could not be taken for the reason
    /// `why`.
    pub fn cannot_take(&self, number: u64, why: &str) {
        let settled = golden::Said::Settled(Vec::new(), Err(io::Error::other(why)));
        self.post.put(Event::Golden(number, settled));
    }

    /// The program `number` says what its window holds, one button of which
    /// has no name.
    pub fn reads(&self, number: u64) {
        let (width, height) = WINDOW;
        let area = Area { x: 0, y: 0, width, height };
        self.says(
            number,
            Say::News(Told::Windows(vec![Placed {
                window: MAIN,
                parent: None,
                title: "Notes".to_owned(),
                area,
                keyboard: true,
            }])),
        );
        let node = |role, name: &str| {
            let mut node = Node::new(role);
            if !name.is_empty() {
                node.set_label(name);
            }
            node
        };
        let mut nodes = vec![
            node(Role::Window, "Notes"),
            node(Role::SearchInput, "Search notes"),
            node(Role::Button, "New note"),
            node(Role::Button, ""),
            node(Role::Heading, "A trip to the coast in the last week of May"),
            node(Role::MultilineTextInput, "The note"),
        ];
        nodes[0].set_children((2..=6).map(NodeId).collect::<Vec<_>>());
        nodes[3].set_author_id("src/library.rs:64");
        let update = TreeUpdate {
            nodes: (1..).map(NodeId).zip(nodes).collect(),
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        };
        self.says(number, Say::News(Told::Tree { window: MAIN, update }));
    }
}

/// What the compiler writes of the change that does not build.
const RENDERED: &str = "\
error[E0308]: mismatched types
  --> src/editor.rs:52:24
   |
52 |     let words: usize = self.title();
   |                -----   ^^^^^^^^^^^^ expected `usize`, found `&str`
   |                |
   |                expected due to this
";

/// The name of the test of the preview `function`.
pub fn test_of(function: &str) -> String {
    format!("{function}::dukui_preview")
}

/// What makes the window of Notes once the app runs, whose session hears what
/// the script says, and that script. What is asked of its programs is written
/// into `log`.
pub fn open(log: Log) -> (impl FnOnce() -> Window<Programs>, Script) {
    // What the threads of the session hear goes nowhere, since the script
    // speaks for them.
    let (nowhere, _): (_, Taken<Event>) = row();
    let (post, taken) = row();
    let files = Arc::new(Files::new());
    let painter = Arc::new(Painter { post: post.clone(), programs: Mutex::default() });
    let programs = Programs {
        fakes: Fakes { log, broken: false },
        painter: Arc::clone(&painter),
        _files: Arc::clone(&files),
    };
    let session = Session::with(opening(None), nowhere, programs);
    (move || Window::new(session, taken), Script { post, painter, files })
}

/// The window whose script is `says`.
fn window(says: fn(&Script)) -> Window<Programs> {
    let (window, script) = open(Log::default());
    says(&script);
    window()
}

/// The app with the `window` of one of its previews, `size` large, which
/// shows `view`.
pub fn app(view: View, size: Size, script: fn(&Script)) -> App {
    app_with(view, size, move || window(script))
}

/// The app whose window is the one that `open` gives, `size` large, which
/// shows `view`.
pub fn app_with(view: View, size: Size, open: impl Fn() -> Window<Programs> + 'static) -> App {
    App::new(ID)
        .model_with(With::default)
        .model(Viewing { view, ..Viewing::default() })
        .single_window()
        .window(move || dukui::Window::new(open()).size(size.width, size.height))
}

/// The app with the window alone that shows Notes as it was after a step.
pub fn app_as_it_was() -> App {
    App::new(ID).window(|| {
        let (width, height) = WINDOW;
        let picture = picture_in(Room { width, height, scale: 1.0 });
        let was = Shared::new(Was::showing(PAST_TITLE, &picture));
        Past::window(&was, Size::new(width.into(), height.into())).0
    })
}

/// One that is as large as the window is at first.
pub fn app_of(view: View, script: fn(&Script)) -> App {
    app(view, FIRST_SIZE, script)
}

/// Where a golden picture of Notes differs: its corner and its size, in
/// pixels.
const MARK: (u16, u16, u16, u16) = (90, 68, 80, 20);

/// The title of Notes' window as it was after a step.
pub const PAST_TITLE: &str = "Notes: step 118 of 230";

/// The window the app's news are of.
pub const MAIN: WindowId = WindowId(1);

/// Notes on a piece of desktop as large as `room`, in its middle, drawn with
/// rectangles alone.
fn notes(room: Room) -> Vec<u32> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is a small whole number"
    )]
    let scale = room.scale.round().max(1.0) as u32;
    let (width, height) = (room.width as usize, room.height as usize);
    let mut pixels = vec![0xff12_3a6b; width * height];
    let (across, down) = WINDOW;
    let corner = |has: u32, needs: u32| has.saturating_sub(needs * scale) / 2;
    let (left, top) = (corner(room.width, across), corner(room.height, down));
    // Each is in points, from the corner of the window.
    let mut fill = |x: u32, y: u32, across: u32, down: u32, color: u32| {
        let place = |corner: u32, points: u32| (corner + points * scale) as usize;
        let columns = place(left, x).min(width)..place(left, x + across).min(width);
        let rows = pixels.chunks_exact_mut(width).take(place(top, y + down)).skip(place(top, y));
        rows.for_each(|row| row[columns.clone()].fill(color));
    };
    fill(0, 0, across, down, 0xff10_1a2b);
    fill(0, 0, across, 30, 0xff24_4a7c);
    fill(12, 10, 60, 10, 0xffe8_eef7);
    fill(0, 30, across, 36, 0xff19_2940);
    fill(0, 66, 200, down - 66, 0xff15_2238);
    for (words, top) in [120, 90, 140, 70, 110].into_iter().zip((78..).step_by(44)) {
        if words == 90 {
            fill(8, top, 184, 36, 0xff2f_7de1);
        }
        fill(20, top + 8, words, 8, 0xffe8_eef7);
        fill(20, top + 22, 60, 6, 0xff93_a4bd);
    }
    fill(232, 94, 300, 16, 0xffe8_eef7);
    for (words, top) in [480, 440, 470, 210].into_iter().zip((134..).step_by(22)) {
        fill(232, top, words, 8, 0xffb9_c6d9);
    }
    pixels
}

/// What Notes paints in `room`.
fn picture_in(room: Room) -> Picture {
    let mut picture = Picture::default();
    picture.put(&painted(room.width, room.height, &notes(room)));
    picture
}

/// A PNG file of Notes, as it `is` with one command more, or as it was.
fn file_of(is: bool) -> Arc<[u8]> {
    /// Each is made once, which is what takes long.
    static FILES: [OnceLock<Arc<[u8]>>; 2] = [const { OnceLock::new() }; 2];
    let made = FILES[usize::from(is)].get_or_init(|| {
        let side = |points: u32| points + 2 * AROUND;
        let (width, height) = (side(WINDOW.0), side(WINDOW.1));
        let mut pixels = notes(Room { width, height, scale: 1.0 });
        if is {
            let (left, top, across, down) = MARK;
            let rows = pixels.chunks_exact_mut(width as usize).skip(top.into());
            for row in rows.take(down.into()) {
                row[left.into()..(left + across).into()].fill(0xffd0_8c4a);
            }
        }
        let mut picture = Picture::default();
        picture.put(&painted(width, height, &pixels));
        picture.whole().unwrap().encode(ImageKind::Png).unwrap().into()
    });
    Arc::clone(made)
}
