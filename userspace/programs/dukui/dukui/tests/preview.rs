// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[dukui::preview]` as `dukovo preview` and `dukovo check` use it (ADR
//! 1247): this program, which has previews of its own, is asked for their
//! list, runs one alive with the test at the other end of the pipe, and
//! shows one in several variants.

#![forbid(unsafe_code)]

use dukui::gpu::{CanvasContent, Next, Redraw, RenderFrame};
use dukui::prelude::*;
use dukui::{FileRef, PermissionRequest, PermissionState};

/// Counts who comes in, and asks for the camera.
#[derive(Default)]
struct Gate {
    count: i64,
    camera: Option<PermissionState>,
}

#[derive(Commands)]
enum GateCommand {
    /// Lets one more in.
    LetIn,
    /// Asks for the camera.
    LookOut,
    /// The person answered.
    #[command(internal)]
    Asked(PermissionState),
}

impl Component for Gate {
    type Command = GateCommand;

    fn view(&self) -> Element<GateCommand> {
        let camera = self.camera.map_or("not asked", |state| match state {
            PermissionState::Granted => "granted",
            PermissionState::Denied => "denied",
            _ => "something else",
        });
        col![
            text(t!("gate-count", count = self.count)).heading(),
            text(Text::data(camera)),
            row![button(GateCommand::LookOut), button(GateCommand::LetIn)],
        ]
        .padding(Space::Margin)
        .into_element()
    }

    fn run(&mut self, command: GateCommand, cx: &mut Cx<Self>) {
        match command {
            GateCommand::LetIn => self.count += 1,
            GateCommand::LookOut => cx.request_permission(
                PermissionRequest::camera().reason(Text::verbatim("It looks at the gate.")),
                GateCommand::Asked,
            ),
            GateCommand::Asked(state) => self.camera = Some(state),
        }
    }
}

#[dukui::preview]
fn at_seven() -> Gate {
    Gate { count: 7, camera: None }
}

#[dukui::preview(name = "The app itself")]
fn whole() -> App {
    App::new("org.example.gate").window(Gate::default)
}

/// A preview that cannot be shown: its count is no number of a gate.
#[dukui::preview]
fn broken() -> Gate {
    let count = if std::env::var_os("DUKUI_PREVIEW").is_some() { None } else { Some(1) };
    Gate { count: count.expect("a count"), camera: None }
}

/// A line that is faint, in a window that never comes to rest when each
/// answer asks `again`.
struct Uneasy {
    again: bool,
}

#[derive(Commands)]
enum UneasyCommand {
    /// The answer came.
    #[command(internal)]
    Answered,
}

impl Component for Uneasy {
    type Command = UneasyCommand;

    fn view(&self) -> Element<UneasyCommand> {
        col![text(Text::data("It asks and asks")).opacity(0.2)].into_element()
    }

    fn start(&self, cx: &mut Cx<Self>) {
        cx.spawn(async {}, |()| UneasyCommand::Answered);
    }

    fn run(&mut self, _command: UneasyCommand, cx: &mut Cx<Self>) {
        if self.again {
            cx.spawn(async {}, |()| UneasyCommand::Answered);
        }
    }
}

/// Uneasy where it is asked for, and at rest as the test that a preview is.
#[dukui::preview]
fn uneasy() -> Uneasy {
    Uneasy { again: std::env::var_os("DUKUI_PREVIEW").is_some() }
}

/// Writes the file that [`FILE`] names, and says how that went.
struct Writing {
    wrote: Option<bool>,
}

/// Names a file, for the preview that writes one.
const FILE: &str = "DUKUI_TEST_FILE";

#[derive(Commands)]
enum WritingCommand {
    /// The file was written, or not.
    #[command(internal)]
    Wrote(bool),
}

impl Component for Writing {
    type Command = WritingCommand;

    fn view(&self) -> Element<WritingCommand> {
        let words = self.wrote.map_or("no file", |wrote| if wrote { "written" } else { "refused" });
        text(Text::data(words)).into_element()
    }

    fn start(&self, cx: &mut Cx<Self>) {
        if let Some(file) = std::env::var_os(FILE).map(FileRef::at) {
            let write = move || file.write_blocking(b"written").is_ok();
            cx.spawn_blocking(write, WritingCommand::Wrote);
        }
    }

    fn run(&mut self, WritingCommand::Wrote(wrote): WritingCommand, _cx: &mut Cx<Self>) {
        self.wrote = Some(wrote);
    }
}

#[dukui::preview]
fn writing() -> Writing {
    Writing { wrote: None }
}

/// Words beside work that no command tells the end of.
struct Busy {
    does: Work,
}

#[derive(Clone, Copy, PartialEq)]
enum Work {
    /// It waits for an answer that never comes.
    Waits,
    /// It draws an animation, this many frames of it.
    Draws(u32),
}

#[derive(Commands)]
enum BusyCommand {
    /// The answer came.
    #[command(internal)]
    Answered,
    /// The next frame of the animation is due.
    #[command(internal)]
    Drawn,
}

impl Component for Busy {
    type Command = BusyCommand;

    fn view(&self) -> Element<BusyCommand> {
        text(Text::data("One moment")).into_element()
    }

    fn start(&self, cx: &mut Cx<Self>) {
        if self.does == Work::Waits {
            cx.spawn(std::future::pending::<()>(), |()| BusyCommand::Answered);
        }
    }

    fn subscriptions(&self) -> Subscriptions<BusyCommand> {
        let draws = matches!(self.does, Work::Draws(1..));
        subscriptions![draws.then(|| dukui::frames(|_| BusyCommand::Drawn))]
    }

    fn run(&mut self, _command: BusyCommand, _cx: &mut Cx<Self>) {
        if let Work::Draws(left) = &mut self.does {
            *left -= 1;
        }
    }
}

#[dukui::preview]
fn waiting() -> Busy {
    Busy { does: Work::Waits }
}

/// An animation of two seconds.
#[dukui::preview]
fn drawing() -> Busy {
    Busy { does: Work::Draws(120) }
}

/// One of an hour.
#[dukui::preview]
fn drawing_on() -> Busy {
    Busy { does: Work::Draws(60 * 60 * 60) }
}

/// A game that never ends: a line that is a pixel longer in each frame.
struct Lines;

#[derive(Commands)]
enum LinesCommand {}

impl Component for Lines {
    type Command = LinesCommand;

    fn view(&self) -> Element<LinesCommand> {
        game_canvas::<Longer>(Field { seed: 7 })
            .recorded()
            .describe(Text::verbatim("It grows"))
            .accessible_name(Text::verbatim("The line"))
            .width(Length::Fixed(300.0))
            .height(Length::Fixed(40.0))
            .into_element()
    }

    fn run(&mut self, command: LinesCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

/// What the game begins from.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Field {
    seed: u64,
}

struct Longer {
    length: f64,
}

impl CanvasContent for Longer {
    type Input = Field;
    type Command = LinesCommand;

    fn new(_field: &Field) -> Longer {
        Longer { length: 0.0 }
    }

    fn update(&mut self, _field: &Field) -> Redraw {
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<LinesCommand>, painter: &mut Painter) -> Next {
        self.length = (self.length + 1.0) % frame.size().width;
        let line = Rect::new(Point::new(0.0, 0.0), dukui::layout::Size::new(self.length, 9.0));
        painter.fill(&line, Color::rgb8(255, 0, 0));
        Next::Frame
    }
}

#[dukui::preview]
fn lines() -> Lines {
    Lines
}

#[cfg(feature = "preview")]
mod asked {
    use std::collections::BTreeMap;
    use std::io::BufReader;
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    use accesskit::{Action, ActionRequest, NodeId, TreeId};
    use dukui_host::game::{Game, Plays};
    use dukui_host::report::{Ask, Finding, HOME, LIST, LIVE, Listed, MODE, Seen, Told, Variant};
    use dukui_host::shown::{Allowed, LONG_WORDS, Shown};
    use dukui_host::wire::{Heard, Receiver, Say, Sender, Tell};
    use dukui_host::{Input, News, Room};
    use dukui_platform::{
        Area, Button, Key, KeyEvent, Modifiers, PointerKind, Scheme, Size, WindowId,
    };

    use super::FILE;

    /// This program, asked `mode` of the preview tests named by `filter`.
    fn program(mode: &str, filter: &str) -> Command {
        let mut program = Command::new(std::env::current_exe().unwrap());
        program.args([filter, "--nocapture"]).env(MODE, mode);
        program
    }

    #[test]
    fn the_program_lists_its_previews() {
        let out = program(LIST, "dukui_preview").output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let out = String::from_utf8(out.stdout).unwrap();
        let mut listed: Vec<Listed> = out.lines().filter_map(Listed::read).collect();
        listed.sort_by_key(|one| one.line);
        let names: Vec<&str> = listed.iter().map(|one| one.name.as_str()).collect();
        let all = [
            "At seven",
            "The app itself",
            "Broken",
            "Uneasy",
            "Writing",
            "Waiting",
            "Drawing",
            "Drawing on",
            "Lines",
        ];
        assert_eq!(names, all);
        assert_eq!(listed[0].test, "at_seven::dukui_preview");
        assert!(listed[0].file.ends_with("tests/preview.rs"), "{:?}", listed[0].file);
        assert!(!listed[0].golden);
    }

    /// A preview that runs, and the window that shows it.
    struct Live {
        program: Arc<Mutex<Child>>,
        to: Sender<ChildStdin>,
        from: Receiver<BufReader<ChildStdout>>,
        picture: Vec<u32>,
        size: (u32, u32),
        /// What it said last of how far it was played: it may say so before
        /// or after it says what it shows.
        played: Option<Say>,
    }

    impl Live {
        fn start(test: &str, shown: &Shown) -> Live {
            Live::begin(program(LIVE, test), shown, None)
        }

        /// Starts `program`, which plays the recording that `plays` tells
        /// of.
        fn begin(mut program: Command, shown: &Shown, plays: Option<Tell>) -> Live {
            let mut program = program.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let mut to = Sender::new(program.stdin.take().unwrap());
            let mut from = Receiver::new(BufReader::new(program.stdout.take().unwrap()));
            if let Some(plays) = plays {
                to.tell(&plays).unwrap();
            }
            let room = Room { width: 900, height: 700, scale: 1.0 };
            to.tell(&Tell::Input(Input::Room(room))).unwrap();
            to.tell(&Tell::Input(Input::Focus(true))).unwrap();
            to.tell(&Tell::Shown(Box::new(shown.clone()))).unwrap();
            // There is room for its first picture.
            to.tell(&Tell::Painted).unwrap();
            from.greeting().unwrap().expect("it speaks");
            let program = Arc::new(Mutex::new(program));
            // A test waits for what does not come no longer than this.
            let watched = Arc::downgrade(&program);
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(60));
                if let Some(program) = watched.upgrade() {
                    let _ = program.lock().unwrap().kill();
                }
            });
            Live { program, to, from, picture: Vec::new(), size: (0, 0), played: None }
        }

        /// Hears the preview until it says what `wanted` gives something
        /// for, and shows each picture meanwhile.
        fn until<T>(&mut self, mut wanted: impl FnMut(&Say) -> Option<T>) -> T {
            loop {
                match self.from.heard().unwrap().expect("the preview runs") {
                    Heard::Said(said) => {
                        if matches!(said, Say::Played { .. }) {
                            self.played = Some(said.clone());
                        }
                        if let Some(found) = wanted(&said) {
                            return found;
                        }
                    }
                    Heard::Painted(painted) => self.paint(&painted),
                }
            }
        }

        fn paint(&mut self, painted: &dukui_host::wire::Painted) {
            painted.put(&mut self.picture);
            self.size = (painted.width, painted.height);
            self.to.tell(&Tell::Painted).unwrap();
        }

        /// Shows the pictures that come until `wanted` holds of one.
        fn shows(&mut self, wanted: impl Fn(&[u32]) -> bool) {
            while self.picture.is_empty() || !wanted(&self.picture) {
                if let Heard::Painted(painted) = self.from.heard().unwrap().expect("it runs") {
                    self.paint(&painted);
                }
            }
        }

        /// Where the first window is.
        fn window(&mut self) -> Area {
            self.until(|said| match said {
                Say::News(News::Windows(windows)) => windows.first().map(|window| window.area),
                _ => None,
            })
        }

        /// Waits for a node of the app's tree that says `words`, and gives
        /// where it is.
        fn says(&mut self, words: &str) -> (WindowId, NodeId) {
            self.until(|said| {
                let Say::News(News::Tree { window, update }) = said else { return None };
                let found = update.nodes.iter().find(|(_, node)| {
                    let texts = [node.label(), node.value()].into_iter().flatten();
                    // Fluent sets off what it puts into a message.
                    let plain = |text: &str| text.replace(['\u{2068}', '\u{2069}'], "");
                    texts.map(plain).any(|text| text == words)
                });
                found.map(|(id, _)| (*window, *id))
            })
        }

        /// Presses the button at `at` as a screen reader does.
        fn press(&mut self, (window, target_node): (WindowId, NodeId)) {
            let action = Action::Click;
            let request =
                ActionRequest { action, target_tree: TreeId::ROOT, target_node, data: None };
            self.to.tell(&Tell::Input(Input::Act { window, request })).unwrap();
        }

        fn end(mut self) {
            self.to.tell(&Tell::End).unwrap();
            // The pictures that are still on their way are let through.
            while self.from.heard().unwrap().is_some() {}
            assert!(self.program.lock().unwrap().wait().unwrap().success());
        }
    }

    #[test]
    fn a_preview_runs_alive_and_answers_the_person() {
        let mut live = Live::start("at_seven::dukui_preview", &Shown::default());
        let area = live.window();
        assert!(area.width > 0 && area.x > 0, "{area:?}");
        let middle = 350 * 900 + 450;
        let blue = |picture: &[u32]| picture[middle] & 0xff;
        live.shows(|picture| (0x10..0x40).contains(&blue(picture)));
        assert_eq!(live.size, (900, 700));

        // Another theme is told to the app while it runs.
        let light = Shown { scheme: Scheme::Light, ..Shown::default() };
        live.to.tell(&Tell::Shown(Box::new(light))).unwrap();
        live.shows(|picture| blue(picture) > 0xf0);
        live.end();
    }

    /// Presses the left button at (`x`, `y`) and lets it go.
    /// Has the game of `live` do `plays`, and gives how it is once that is so
    /// as `wanted` says.
    fn game(live: &mut Live, plays: Option<Plays>, wanted: impl Fn(&Game) -> bool) -> Game {
        if let Some(plays) = plays {
            live.to.tell(&Tell::Game(plays)).unwrap();
        }
        live.until(|said| match said {
            Say::Game(Some(game)) if wanted(game) => Some((**game).clone()),
            _ => None,
        })
    }

    #[test]
    fn a_game_is_held_and_goes_back_under_the_bar_of_the_window() {
        let mut live = Live::start("lines::dukui_preview", &Shown::default());
        let area = live.window();
        let on = game(&mut live, None, |game| game.frame > 20);
        assert!(on.plays && on.speed == 100 && on.first == 1 && on.last == on.frame);
        assert_eq!(on.seed.as_deref(), Some("7"));
        assert!(!on.parts.is_empty() && on.share > 0.0 && on.share < 0.5, "{on:?}");

        // How long the line is in the picture that shows.
        let long = |picture: &[u32]| {
            let from = |at: i32| usize::try_from(at).unwrap();
            let rows = picture.as_chunks::<900>().0.iter().skip(from(area.y));
            let red = |row: &[u32; 900]| {
                row.iter().filter(|pixel| **pixel & 0xff_ffff == 0xff_0000).count()
            };
            rows.map(red).max().unwrap_or(0) as u64
        };
        let held = game(&mut live, Some(Plays::On(false)), |game| !game.plays);
        live.shows(|picture| long(picture) == held.frame);
        let back = held.frame - 15;
        game(&mut live, Some(Plays::At(back)), |game| game.frame == back && game.last == held.last);
        live.shows(|picture| long(picture) == back);
        game(&mut live, Some(Plays::Next), |game| game.frame == back + 1);
        live.shows(|picture| long(picture) == back + 1);
        let again = game(&mut live, Some(Plays::Again), |game| game.last == 1);
        assert!(!again.plays && again.frame == 1);
        live.shows(|picture| long(picture) == 1);
        live.end();
    }

    fn click(live: &mut Live, x: f64, y: f64) {
        let modifiers = Modifiers::default();
        let button = |pressed| PointerKind::Button { button: Button::Primary, pressed };
        for kind in [PointerKind::Enter, PointerKind::Move, button(true), button(false)] {
            live.to.tell(&Tell::Input(Input::Pointer { kind, x, y, modifiers })).unwrap();
        }
    }

    #[test]
    fn a_permission_is_asked_of_whoever_shows_the_preview() {
        let mut live = Live::start("whole::dukui_preview", &Shown::default());
        let area = live.window();
        live.shows(|picture| picture.iter().any(|pixel| *pixel != picture[0]));
        // The button is on the window's left side, wherever the text's size
        // puts it.
        for down in (0..area.height.min(200)).step_by(12) {
            click(&mut live, f64::from(area.x) + 40.0, f64::from(area.y) + f64::from(down));
        }
        let (question, asked) = live.until(|said| match said {
            Say::Asks { question, permission, reason } => {
                Some((*question, [permission.clone(), reason.clone()]))
            }
            _ => None,
        });
        assert_eq!(asked, ["devices.camera", "It looks at the gate."]);
        let before = live.picture.clone();
        live.to.tell(&Tell::Answer { question, allow: true, once: false }).unwrap();
        live.shows(|picture| picture != before);
        live.end();
    }

    #[test]
    fn a_preview_writes_no_file_but_those_made_for_it() {
        let folder = folder("files");
        let theirs = folder.join("theirs.txt");
        std::fs::write(&theirs, "theirs").unwrap();
        let mine = folder.join("run/home/Documents/mine.txt");
        for (file, said) in [(&theirs, "refused"), (&mine, "written")] {
            let mut program = program(LIVE, "writing::dukui_preview");
            program.env(HOME, folder.join("run")).env(FILE, file);
            let mut live = Live::begin(program, &Shown::default(), None);
            live.to.tell(&Tell::Input(Input::Read(true))).unwrap();
            live.says(said);
            live.end();
        }
        assert_eq!(std::fs::read(&theirs).unwrap(), b"theirs");
        assert_eq!(std::fs::read(&mine).unwrap(), b"written");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The app as the window starts it, with its files in `home`.
    fn whole(home: &Path) -> Command {
        let mut program = program(LIVE, "whole::dukui_preview");
        program.env(HOME, home);
        program
    }

    #[test]
    fn the_next_build_goes_on_where_this_one_stood() {
        let home = folder("home");
        let file = home.join("recording.jsonl");
        let read = Tell::Input(Input::Read(true));
        let mut old = Live::begin(whole(&home), &Shown::default(), None);
        old.to.tell(&read).unwrap();
        let button = old.says("Let in");
        old.press(button);
        old.says("Count: 1");
        old.press(button);
        old.says("Count: 2");
        old.to.tell(&Tell::Save(file.clone())).unwrap();
        let steps = old.until(|said| match said {
            Say::Saved { steps } => Some(*steps),
            Say::NotSaved(why) => panic!("{why}"),
            _ => None,
        });
        assert_eq!(steps, 2);

        let mut new = Live::begin(whole(&home), &Shown::default(), Some(Tell::Play(file.clone())));
        let played = new.until(|said| match said {
            Say::Played { .. } => Some(said.clone()),
            Say::News(News::Main { .. }) => panic!("it shows before the old one ended"),
            _ => None,
        });
        assert_eq!(played, Say::Played { kept: 2, steps: 2, stopped: None, differs: None });
        old.end();
        assert!(home.join("home/Documents").is_dir(), "the files are the window's");
        new.to.tell(&Tell::TakeOver).unwrap();
        new.to.tell(&read).unwrap();
        new.says("Count: 2");
        new.end();

        // A recording of another app is played by none.
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("org.example.gate", "org.example.door")).unwrap();
        let mut other = Live::begin(whole(&home), &Shown::default(), Some(Tell::Play(file)));
        let (kept, why) = other.until(|said| match said {
            Say::Played { kept, stopped, .. } => Some((*kept, stopped.clone())),
            _ => None,
        });
        let door = "it is a recording of org.example.door".to_owned();
        assert_eq!((kept, why), (0, Some(door)));
        other.to.tell(&Tell::TakeOver).unwrap();
        other.to.tell(&read).unwrap();
        other.says("Count: 0");
        other.end();
        std::fs::remove_dir_all(home).unwrap();
    }

    /// The press of the key `letter`, the `code`th, with what is held.
    fn key(letter: char, code: u32, modifiers: Modifiers) -> Tell {
        Tell::Input(Input::Key(KeyEvent {
            window: WindowId(1),
            key: Key::Character(letter.to_string()),
            code,
            text: None,
            latin: Some(letter),
            pressed: true,
            repeat: false,
            modifiers,
            time: Duration::ZERO,
        }))
    }

    /// How far the app of `live` says that it was played.
    fn played(live: &mut Live) -> Say {
        live.played.take().unwrap_or_else(|| {
            live.until(|said| matches!(said, Say::Played { .. }).then_some(()));
            live.played.take().unwrap()
        })
    }

    #[test]
    fn the_inspector_goes_back_in_time_in_a_window_of_its_own() {
        let home = folder("past");
        let read = Tell::Input(Input::Read(true));
        let mut live = Live::begin(whole(&home), &Shown::default(), None);
        live.to.tell(&read).unwrap();
        let let_in = live.says("Let in");
        live.press(let_in);
        live.says("Count: 1");
        live.press(let_in);
        live.says("Count: 2");
        let modifiers = Modifiers { control: true, shift: true, ..Modifiers::default() };
        live.to.tell(&key('i', 23, modifiers)).unwrap();
        let commands = live.says("Commands");
        live.press(commands);
        let back = live.says("Step Back");
        live.press(back);
        let asked = live.until(|said| match said {
            Say::Past { file, step } => Some((file.clone(), *step)),
            _ => None,
        });
        assert_eq!(asked.1, 1);

        // The window shows a copy, which stands still where it was asked to.
        let (file, step) = asked;
        let plays = Tell::Past { file: file.clone(), step };
        let mut past = Live::begin(whole(&home), &Shown::default(), Some(plays));
        let area = past.window();
        assert_eq!((area.x, area.y), (0, 0), "its window is that of the copy: {area:?}");
        past.to.tell(&read).unwrap();
        let let_in = past.says("Let in");
        let one = Say::Played { kept: 1, steps: 2, stopped: None, differs: None };
        assert_eq!(played(&mut past), one);
        past.press(let_in);
        past.to
            .tell(&Tell::Shown(Box::new(Shown { scheme: Scheme::Light, ..Shown::default() })))
            .unwrap();
        past.end();

        // The inspector says what the window tells of it, and has a test made.
        let shows = Tell::PastShows { kept: 1, stopped: None, differs: Some(1) };
        live.to.tell(&shows).unwrap();
        live.says("After step 1, the app went another way than it did before.");
        live.to.tell(&Tell::Input(Input::Read(false))).unwrap();
        live.to.tell(&read).unwrap();
        let test = live.says("Make a Test of This");
        live.press(test);
        let (test, step) = live.until(|said| match said {
            Say::Test { file, step } => Some((file.clone(), *step)),
            _ => None,
        });
        assert_eq!(step, 1);
        let recorded = std::fs::read_to_string(test).unwrap();
        assert!(recorded.contains("gate.let-in"), "{recorded}");
        live.to.tell(&Tell::PastClosed).unwrap();
        live.says("Step 2 of 2");
        live.end();
        assert!(!file.exists(), "nothing plays it any more");

        // A recording that is of no use shows nothing, and says why.
        std::fs::write(&file, "what is this?").unwrap();
        let plays = Tell::Past { file, step: 1 };
        let mut none = Live::begin(whole(&home), &Shown::default(), Some(plays));
        assert!(matches!(played(&mut none), Say::Played { stopped: Some(_), .. }));
        while none.from.heard().unwrap().is_some() {}
        std::fs::remove_dir_all(home).unwrap();
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("dukui-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn variant(name: &str, shown: Shown) -> Variant {
        Variant { name: name.to_owned(), shown }
    }

    #[test]
    fn a_preview_is_shown_in_every_variant_asked_for() {
        let out = folder("variants");
        let small = Some(Size { width: 400, height: 300 });
        let variants = vec![
            variant("dark", Shown::default()),
            variant("light", Shown { scheme: Scheme::Light, scale: 2.0, ..Shown::default() }),
            variant("long-words", Shown { language: LONG_WORDS.into(), ..Shown::default() }),
            variant("small", Shown { size: small, allowed: Allowed::Nothing, ..Shown::default() }),
        ];
        let names: Vec<String> = variants.iter().map(|variant| variant.name.clone()).collect();
        let previews = BTreeMap::from([
            ("at_seven::dukui_preview".to_owned(), vec![0, 1, 2, 3]),
            ("broken::dukui_preview".to_owned(), vec![2]),
        ]);
        let ask = Ask {
            out: out.clone(),
            variants,
            previews,
            pictures: true,
            findings: true,
            at_once: 2,
        };
        let file = out.join("ask.json");
        ask.write(&file).unwrap();
        let ran = program(file.to_str().unwrap(), "dukui_preview").output().unwrap();
        assert!(ran.status.success(), "{ran:?}");

        // Each says that it begins before it was seen.
        let mut begun = Vec::new();
        let mut seen: BTreeMap<(String, String), Seen> = BTreeMap::new();
        for told in String::from_utf8(ran.stdout).unwrap().lines().filter_map(Told::read) {
            match told {
                Told::Begins { test, variant } => begun.push((test, variant)),
                Told::Seen { test, seen: one } => {
                    let which = (test, one.variant.clone());
                    assert!(begun.contains(&which), "{which:?}");
                    assert_eq!(seen.insert(which, one), None);
                }
            }
        }
        assert_eq!((begun.len(), seen.len()), (5, 5), "what was not asked for is not shown");
        for name in names {
            let seen = &seen[&("at_seven::dukui_preview".to_owned(), name.clone())];
            assert_eq!(seen.failed, None);
            assert_eq!(seen.findings, [], "{name}");
            assert!(out.join(seen.picture.as_ref().unwrap()).is_file());
        }

        // One that panics says so in its answer, and spoils no other.
        let broken = &seen[&("broken::dukui_preview".to_owned(), "long-words".to_owned())];
        let failed = broken.failed.as_ref().unwrap();
        assert!(failed.contains("preview.rs:") && failed.ends_with("a count"), "{failed}");
        if std::env::var_os("DUKUI_KEEP").is_none() {
            std::fs::remove_dir_all(out).unwrap();
        }
    }

    /// What is wrong with the preview that `function` makes, in the dark.
    fn findings_of(function: &str) -> Vec<Finding> {
        let out = folder(function);
        let test = format!("{function}::dukui_preview");
        let ask = Ask {
            out: out.clone(),
            variants: vec![variant("dark", Shown::default())],
            previews: BTreeMap::from([(test.clone(), vec![0])]),
            pictures: false,
            findings: true,
            at_once: 1,
        };
        let file = out.join("ask.json");
        ask.write(&file).unwrap();
        let ran = program(file.to_str().unwrap(), &test).output().unwrap();
        std::fs::remove_dir_all(out).unwrap();
        let told = String::from_utf8(ran.stdout).unwrap();
        let seen = told.lines().filter_map(Told::read).find_map(|told| match told {
            Told::Seen { seen, .. } => Some(seen),
            Told::Begins { .. } => None,
        });
        let seen = seen.expect("it was seen");
        assert_eq!(seen.failed, None);
        seen.findings
    }

    #[test]
    fn a_window_that_waits_for_an_answer_is_at_rest() {
        assert_eq!(findings_of("waiting"), []);
    }

    #[test]
    fn an_animation_has_an_end() {
        assert_eq!(findings_of("drawing"), []);
        let found = findings_of("drawing_on");
        let [restless] = &found[..] else { panic!("{found:?}") };
        assert_eq!(restless.rule, "restless");
        assert!(restless.what.contains("still drew an animation"), "{}", restless.what);
    }

    #[test]
    fn a_finding_names_the_line_of_the_app_that_made_what_is_wrong() {
        let findings = findings_of("uneasy");
        let rules: Vec<&str> = findings.iter().map(|found| found.rule.as_str()).collect();
        assert_eq!(rules, ["restless", "contrast"], "{findings:?}");
        let [restless, faint] = &findings[..] else { unreachable!() };
        assert_eq!(restless.made, None);
        assert!(restless.what.contains("did not come to rest"), "{}", restless.what);

        let (file, line) = faint.made.as_ref().expect("the app made it");
        assert!(file.ends_with("tests/preview.rs"), "{file:?}");
        let made = include_str!("preview.rs").lines().nth(*line as usize - 1);
        assert!(made.is_some_and(|made| made.contains("It asks and asks")), "{made:?}");
    }
}

fn main() -> dukui::Result {
    App::new("org.example.gate").window(Gate::default).launch()
}
