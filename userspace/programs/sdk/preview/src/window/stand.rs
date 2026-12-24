// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window whose builds, listings and programs a [`Script`] speaks for, for
//! its previews and its tests. The app it shows is Notes, in the folder
//! `/home/ada/notes`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};
use std::{fs, io};

use accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use app_watch::alive::Heard;
use app_watch::pictures::{Change, Difference, Differs, Place};
use app_watch::{Level, News, Problem};
use dukui::App;
use dukui::image::ImageKind;
use dukui::layout::Size;
use dukui_host::report::{Finding, Level as Weight, Listed};
use dukui_host::wire::Say;
use dukui_host::{News as Told, Placed};
use dukui_platform::{Area, Limits, WindowId};

use super::viewing::{View, Viewing};
use super::with::With;
use super::{FIRST_SIZE, ID, Window};
use crate::session::golden::{self, Seen};
use crate::session::grid::{self, Cell};
use crate::session::post::{Post, Taken, row};
use crate::session::screen::tests::{Fake, Fakes, Log, painted};
use crate::session::screen::{Starts, Which};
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

/// How large the pictures of Notes are, in pixels.
const PICTURE: (u32, u32) = (760, 480);

/// What the session hears, in its order.
pub struct Script {
    post: Post<Event>,
    files: Files,
}

/// The programs of Notes, which only say what a [`Script`] does.
pub struct Programs {
    fakes: Fakes,
    /// They go with the window.
    _files: Files,
}

impl Starts for Programs {
    type Runs = Fake;

    fn start(&mut self, which: &Which, fresh: bool, number: u64) -> io::Result<Fake> {
        self.fakes.start(which, fresh, number)
    }

    fn recording(&self) -> PathBuf {
        self.fakes.recording()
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
            },
        });
        self.post.put(Event::Listed(number, Ok(found.collect())));
    }

    /// The program `number` paints Notes.
    pub fn paints(&self, number: u64) {
        let (width, height) = PICTURE;
        self.post.put(Event::Heard(number, Heard::Painted(painted(width, height, &notes()))));
        self.says(
            number,
            Say::News(Told::Main {
                title: "Notes".to_owned(),
                size: dukui_platform::Size { width, height },
                limits: Limits::default(),
                edited: false,
            }),
        );
    }

    /// The program `number` says `said`.
    pub fn says(&self, number: u64, said: Say) {
        self.post.put(Event::Heard(number, Heard::Said(said)));
    }

    /// A change of src/editor.rs does not build.
    pub fn fails(&self) {
        let saved = SystemTime::now();
        let files = vec!["src/editor.rs".into()];
        self.post.put(Event::Previews(News::Building { files, saved }));
        let problem = Problem {
            level: Level::Error,
            code: Some("E0308".to_owned()),
            message: "mismatched types".to_owned(),
            file: Some("/home/ada/notes/src/editor.rs".into()),
            line: 52,
            column: 24,
            text: "    let words: usize = self.title();".to_owned(),
            marked: (23, 35),
            rendered: RENDERED.to_owned(),
        };
        self.post.put(Event::Previews(News::Failed { problems: vec![problem], saved }));
    }

    /// The variants of the asking `number` were seen, one of which has
    /// words that are cut.
    pub fn sees(&self, number: u64) {
        let picture = file_of(PICTURE, &notes());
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
        let file = |name: &str, light: bool| {
            let mut pixels = notes();
            if light {
                pixels.iter_mut().take(9000).for_each(|pixel| *pixel = 0xffd0_8c4a);
            }
            self.files.write(name, &file_of(PICTURE, &pixels))
        };
        let place = Place { left: 0, top: 0, width: 760, height: 12 };
        let one = |stem: &str, variant: &str| Difference {
            name: format!("{stem}-{variant}"),
            before: file(&format!("{variant}-before.png"), false),
            now: file(&format!("{variant}-now.png"), true),
            differs: Some(file(&format!("{variant}-differs.png"), true)),
            change: Change::Differs(Differs { places: vec![place], sizes: None, percent: 0.4 }),
        };
        self.compares(
            number,
            vec![
                one("library-one_note", "high-contrast-100-ltr"),
                one("library-one_note", "light-100-ltr"),
            ],
        );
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

    /// The program `number` says what its window holds, one button of which
    /// has no name.
    pub fn reads(&self, number: u64) {
        let (width, height) = PICTURE;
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

/// The window of Notes, whose session hears what the script `says`, with what
/// was asked of its programs.
pub fn window(says: impl FnOnce(&Script), log: Log) -> Window<Programs> {
    // What the threads of the session hear goes nowhere, since the script
    // speaks for them.
    let (nowhere, _): (_, Taken<Event>) = row();
    let (post, taken) = row();
    let script = Script { post, files: Files::new() };
    says(&script);
    script.post.end();
    let programs = Programs { fakes: Fakes { log, broken: false }, _files: script.files };
    let session = Session::with(opening(None), nowhere, programs);
    Window::new(session, Some(taken))
}

/// The app with the `window` of one of its previews, `size` large, which
/// shows `view`.
pub fn app(view: View, size: Size, script: fn(&Script)) -> App {
    App::new(ID)
        .model_with(With::default)
        .model(Viewing { view, ..Viewing::default() })
        .single_window()
        .window(move || {
            dukui::Window::new(window(script, Log::default())).size(size.width, size.height)
        })
}

/// One that is as large as the window is at first.
pub fn app_of(view: View, script: fn(&Script)) -> App {
    app(view, FIRST_SIZE, script)
}

/// The window the app's news are of.
pub const MAIN: WindowId = WindowId(1);

/// A picture of Notes, drawn with rectangles alone.
fn notes() -> Vec<u32> {
    let (width, height) = PICTURE;
    let mut pixels = vec![0xff10_1a2b; (width * height) as usize];
    let mut fill = |left: u32, top: u32, across: u32, down: u32, color: u32| {
        for y in top..(top + down).min(height) {
            let row = (y * width) as usize;
            pixels[row + left as usize..row + (left + across).min(width) as usize].fill(color);
        }
    };
    fill(0, 0, width, 36, 0xff19_2940);
    fill(0, 36, 200, height, 0xff15_2238);
    fill(330, 13, 100, 10, 0xffe8_eef7);
    for (place, words) in [120, 90, 140, 70, 110].into_iter().enumerate() {
        let top = 48 + 44 * u32::try_from(place).unwrap_or_default();
        if place == 1 {
            fill(8, top, 184, 36, 0xff2f_7de1);
        }
        fill(20, top + 8, words, 8, 0xffe8_eef7);
        fill(20, top + 22, 60, 6, 0xff93_a4bd);
    }
    fill(232, 64, 300, 16, 0xffe8_eef7);
    for (place, words) in [480, 440, 470, 210].into_iter().enumerate() {
        let top = 104 + 22 * u32::try_from(place).unwrap_or_default();
        fill(232, top, words, 8, 0xffb9_c6d9);
    }
    pixels
}

/// The PNG file of `pixels`.
fn file_of((width, height): (u32, u32), pixels: &[u32]) -> Arc<[u8]> {
    let mut picture = crate::session::picture::Picture::default();
    picture.put(&painted(width, height, pixels));
    picture.whole().unwrap().encode(ImageKind::Png).unwrap().into()
}
