// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The place of a Terminal goes to the window server with a frame of the
//! window, through the render thread: also when nothing else of the window
//! changed, and with the very frame that has the app's own picture around it
//! there, however the window scrolls and is resized.

use std::cell::Cell;
use std::time::Duration;

use dukui_platform::headless::{Pane, Shown};
use dukui_platform::terminal_pane::{State, Told};
use dukui_platform::{
    Button, Headless, Key, KeyEvent, Modifiers, Named, PointerEvent, PointerKind, ScrollPhase,
    Size, WindowOptions,
};

use super::{AppHost, Event};
use crate::layout::{Length, scroll};
use crate::runtime::Runtime;
use crate::terminal_pane::{TerminalPane, TerminalState};
use crate::window_tree::env::Shared;
use crate::{
    Attributes, Commands, Component, Cx, Element, FileRef, IntoElement, PermissionKind,
    PermissionState, Text, button, col, list, terminal_pane, text,
};

/// A millisecond of the host's clock.
const MS: u64 = 1_000_000;

thread_local! {
    /// The host's clock.
    static NOW: Cell<u64> = const { Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq)]
enum OpensCommand {
    Open,
    Heard,
}

impl Commands for OpensCommand {
    fn id(&self) -> &'static str {
        match self {
            OpensCommand::Open => "opens.open",
            OpensCommand::Heard => "opens.heard",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            OpensCommand::Open => Attributes::new().shortcuts(&["Ctrl+F9"]),
            OpensCommand::Heard => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Terminal"))
    }
}

/// Where the window has its Terminal.
#[derive(Clone, Copy, Debug, PartialEq)]
enum In {
    /// Under the button that opens it.
    Window,
    /// In a page that scrolls, over the button, 100 points from its top and
    /// 160 high.
    Scroll,
    /// The second row of a list that scrolls, as high.
    List,
}

/// A window with a Terminal and a button that opens it, or Ctrl+F9.
struct Opens(TerminalPane, In);

impl Opens {
    /// The second row is the Terminal's.
    fn row(&self, row: u32) -> Element<OpensCommand> {
        match row {
            1 => terminal_pane(&self.0).height(Length::Fixed(160.0)),
            _ => blank(100.0),
        }
    }
}

/// Nothing to see, this high.
fn blank(high: f64) -> Element<OpensCommand> {
    text(Text::verbatim("")).height(Length::Fixed(high)).into_element()
}

impl Component for Opens {
    type Command = OpensCommand;

    fn view(&self) -> Element<OpensCommand> {
        let open = button(OpensCommand::Open);
        match self.1 {
            In::Window => col![open, terminal_pane(&self.0)].into_element(),
            In::Scroll => {
                let page = scroll(col![blank(100.0), self.row(1), blank(2_000.0)].spacing(0.0));
                col![page.height(Length::Fill), open].into_element()
            }
            In::List => {
                let rows = list(
                    |_: &Opens| (0..20).collect::<Vec<u32>>(),
                    |its: &Opens, row: &u32| its.row(*row),
                );
                let rows = rows.height(Length::Fill);
                col![rows, button(OpensCommand::Open)].into_element()
            }
        }
    }

    fn run(&mut self, command: OpensCommand, cx: &mut Cx<Opens>) {
        if let OpensCommand::Open = command {
            let folder = FileRef::at(env!("CARGO_MANIFEST_DIR"));
            cx.open_terminal(&self.0, &folder, |_: TerminalState| OpensCommand::Heard);
        }
    }
}

/// Turns the host, a second later each time, until `done`.
fn until(host: &mut AppHost<Headless>, done: impl Fn(&AppHost<Headless>) -> bool) -> bool {
    (0..2_000).any(|_| {
        NOW.set(NOW.get() + 1_000_000_000);
        host.turn().unwrap();
        std::thread::sleep(Duration::from_millis(1));
        done(host)
    })
}

/// The window, after the key that opens its Terminal and until a frame said
/// where that is.
fn open(at: In) -> AppHost<Headless> {
    let options = WindowOptions {
        app_id: "org.example.opens".into(),
        size: Size { width: 400, height: 300 },
        ..WindowOptions::default()
    };
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    runtime.permission_changed(PermissionKind::Terminal, PermissionState::Granted);
    let root = runtime.open_root(Opens(TerminalPane::new(), at));
    let platform = Headless::default();
    let shared = Shared::for_tests();
    let mut host =
        AppHost::open_for_test(platform, runtime, root, options, shared, || NOW.get()).unwrap();
    host.app.render.keeps_its_times();
    host.turn().unwrap();
    host.app.platform.push(Event::Key(KeyEvent {
        window: host.windows[0].id,
        key: Key::Named(Named::F(9)),
        code: 0,
        text: None,
        latin: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers { control: true, ..Modifiers::default() },
        time: Duration::from_nanos(NOW.get()),
    }));
    // No Terminal draws yet, and the window looks as it did.
    assert!(until(&mut host, |host| place(host).is_some()), "no frame says it");
    host
}

/// Where the frames of the window last said that its Terminal is.
fn place(host: &AppHost<Headless>) -> Option<[i32; 4]> {
    let pane = host.app.platform.panes().first().map(|pane: &Pane| pane.number)?;
    host.app.platform.pane_place(host.windows[0].id, pane)
}

#[test]
fn a_frame_in_which_nothing_else_changed_says_where_the_terminal_is() {
    let host = open(In::Window);
    let [left, top, width, height] = place(&host).expect("it has a place");
    assert_eq!((left, width, top + height), (0, 400, 300), "all the room under the button");
}

/// The last frame that shows, if it is a newer one than `seen`, and where it
/// said that the Terminal is.
fn newer(host: &AppHost<Headless>, seen: u64) -> Option<(Shown, Option<[i32; 4]>)> {
    let shown = || host.app.platform.shown(host.windows[0].id);
    (0..200).find_map(|_| {
        let (before, place, after) = (shown()?, place(host), shown()?);
        // No frame came while the place was read.
        let is_one = before.number == after.number && before.number > seen;
        if !is_one {
            std::thread::sleep(Duration::from_millis(1));
        }
        is_one.then_some((before, place))
    })
}

/// The rows from the first at the left edge of `shown` that are not the
/// page's ground: the picture of the Terminal's frame stands there.
fn drawn(shown: &Shown) -> (i32, i32) {
    let width = shown.width as usize;
    let edge = |row: usize| shown.pixels[row * width];
    let ground = shown.pixels[width / 2];
    let rows = 0..shown.height as usize;
    let first = rows.clone().find(|row| edge(*row) != ground).unwrap_or(rows.end);
    let end = (first..rows.end).find(|row| edge(*row) == ground).unwrap_or(rows.end);
    (i32::try_from(first).unwrap(), i32::try_from(end).unwrap())
}

fn points(host: &mut AppHost<Headless>, kind: PointerKind) {
    host.app.platform.push(Event::Pointer(PointerEvent {
        window: host.windows[0].id,
        kind,
        x: 50.0,
        y: 50.0,
        modifiers: Modifiers::default(),
        time: Duration::from_nanos(NOW.get()),
    }));
}

#[test]
fn every_frame_has_the_terminal_where_it_has_the_apps_own_picture_around_it() {
    for at in [In::Scroll, In::List] {
        let mut host = open(at);
        // It is there, so its picture is drawn.
        let pane = host.app.platform.panes()[0].number;
        host.app.platform.push(Event::Pane { pane, told: Told::State(State::Shown) });
        let is_drawn = |host: &AppHost<Headless>| {
            let shown = host.app.platform.shown(host.windows[0].id);
            shown.is_some_and(|shown| drawn(&shown).0 == 100)
        };
        assert!(until(&mut host, is_drawn), "{at:?}: no frame has it");
        let scrolls = |y: f64, phase| PointerKind::Scroll { x: 0.0, y, precise: true, phase };
        let (mut seen, mut tops) = (0, Vec::new());
        for step in 0..60_u32 {
            NOW.set(NOW.get() + 10 * MS);
            match step {
                0 => points(&mut host, scrolls(0.5, ScrollPhase::Begin)),
                1..5 => points(&mut host, scrolls(-3.0, ScrollPhase::Update)),
                5..9 => points(&mut host, scrolls(5.0, ScrollPhase::Update)),
                // From here on it goes by itself, also under another size.
                9 => points(&mut host, scrolls(0.0, ScrollPhase::End)),
                15 | 20 | 25 => {
                    let size = Size { width: 380 + step * 4, height: 260 + step * 3 };
                    host.app.platform.set_size(host.windows[0].id, size);
                }
                // A touch stops it. In a list it would choose a row, which
                // draws at the edge that is looked at.
                40 if at == In::Scroll => {
                    let (button, pressed) = (Button::Primary, true);
                    points(&mut host, PointerKind::Button { button, pressed });
                }
                _ => {}
            }
            host.turn().unwrap();
            let Some((shown, place)) = newer(&host, seen) else { continue };
            seen = shown.number;
            let Some([left, top, width, height]) = place else { continue };
            // A mouse has a bar beside what scrolls.
            let beside = i32::try_from(shown.width).unwrap() - width;
            assert!(left == 0 && [0, 10].contains(&beside), "{at:?}, step {step}: {beside}");
            let (first, end) = drawn(&shown);
            let apart = (first - top).abs().max((end - top - height).abs());
            assert!(apart <= 1, "{at:?}, step {step}: {first} to {end}, told {top} and {height}");
            tops.push(top);
        }
        tops.dedup();
        assert!(tops.len() > 12, "{at:?}: it moved {tops:?}");
    }
}
