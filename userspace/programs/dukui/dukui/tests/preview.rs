// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[dukui::preview]` as `dukovo preview` and `dukovo check` use it (ADR
//! 1247): this program, which has previews of its own, is asked for their
//! list, runs one alive with the test at the other end of the pipe, and
//! shows one in several variants.

#![forbid(unsafe_code)]

use dukui::prelude::*;
use dukui::{PermissionRequest, PermissionState};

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

#[cfg(feature = "preview")]
mod asked {
    use std::collections::BTreeMap;
    use std::io::BufReader;
    use std::path::PathBuf;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

    use dukui_host::report::{Ask, Finding, LIST, LIVE, Listed, MODE, Seen, Told, Variant};
    use dukui_host::shown::{Allowed, LONG_WORDS, Shown};
    use dukui_host::wire::{Heard, Receiver, Say, Sender, Tell};
    use dukui_host::{Input, News, Room};
    use dukui_platform::{Area, Button, Modifiers, PointerKind, Scheme, Size};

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
        let all =
            ["At seven", "The app itself", "Broken", "Uneasy", "Waiting", "Drawing", "Drawing on"];
        assert_eq!(names, all);
        assert_eq!(listed[0].test, "at_seven::dukui_preview");
        assert!(listed[0].file.ends_with("tests/preview.rs"), "{:?}", listed[0].file);
        assert!(!listed[0].golden);
    }

    /// A preview that runs, and the window that shows it.
    struct Live {
        program: Child,
        to: Sender<ChildStdin>,
        from: Receiver<BufReader<ChildStdout>>,
        picture: Vec<u32>,
        size: (u32, u32),
    }

    impl Live {
        fn start(test: &str, shown: &Shown) -> Live {
            let mut program =
                program(LIVE, test).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let mut to = Sender::new(program.stdin.take().unwrap());
            let mut from = Receiver::new(BufReader::new(program.stdout.take().unwrap()));
            let room = Room { width: 900, height: 700, scale: 1.0 };
            to.tell(&Tell::Input(Input::Room(room))).unwrap();
            to.tell(&Tell::Input(Input::Focus(true))).unwrap();
            to.tell(&Tell::Shown(Box::new(shown.clone()))).unwrap();
            // There is room for its first picture.
            to.tell(&Tell::Painted).unwrap();
            from.greeting().unwrap().expect("it speaks");
            Live { program, to, from, picture: Vec::new(), size: (0, 0) }
        }

        /// Hears the preview until it says what `wanted` gives something
        /// for, and shows each picture meanwhile.
        fn until<T>(&mut self, mut wanted: impl FnMut(&Say) -> Option<T>) -> T {
            loop {
                match self.from.heard().unwrap().expect("the preview runs") {
                    Heard::Said(said) => {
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

        fn end(mut self) {
            self.to.tell(&Tell::End).unwrap();
            // The pictures that are still on their way are let through.
            while self.from.heard().unwrap().is_some() {}
            assert!(self.program.wait().unwrap().success());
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
