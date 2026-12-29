// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game's window: whether it opens full screen, and what becomes of the
//! game's world as its view, its window or its app ends. The loop hands it
//! over in one last frame, and it is there when the person comes back.

use serde::{Deserialize, Serialize};

use crate::access::Role;
use crate::gpu::*;
use crate::prelude::*;
use crate::testing::{Ending, TestApp};
use crate::{Attributes, Model, ModelCommands, ModelCx, WindowKind};

/// How many frames the walk has gone, which is its whole world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct World(u32);

#[derive(Clone, Debug, Default, PartialEq, Stored)]
#[stored(name = "under-way")]
struct UnderWay {
    world: World,
}

#[derive(Clone, Debug, PartialEq)]
struct Keep(World);

impl Commands for Keep {
    fn id(&self) -> &'static str {
        "under-way.keep"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for Keep {
    type Model = UnderWay;
}

impl Model for UnderWay {
    type Command = Keep;

    fn run(&mut self, Keep(world): Keep, _: &mut ModelCx<UnderWay>) {
        self.world = world;
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Path {
    Play,
    Home,
    /// The loop's world as it leaves.
    Left(World),
}

impl Commands for Path {
    fn id(&self) -> &'static str {
        match self {
            Path::Play => "path.play",
            Path::Home => "path.home",
            Path::Left(_) => "path.left",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Path::Left(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(self.id().trim_start_matches("path.")))
    }
}

struct Walk {
    world: World,
}

impl CanvasContent for Walk {
    type Input = World;
    type Command = Path;

    fn new(world: &World) -> Walk {
        Walk { world: *world }
    }

    fn update(&mut self, _: &World) -> Redraw {
        Redraw::No
    }

    fn render(&mut self, frame: &mut RenderFrame<Path>, _: &mut Painter) -> Next {
        if frame.input().events().contains(&InputEvent::Leaving) {
            assert!(frame.since_last().is_zero());
            frame.send(Path::Left(self.world));
            return Next::Idle;
        }
        self.world.0 += 1;
        Next::Frame
    }
}

struct Garden {
    kept: Shared<UnderWay>,
    /// The world the game goes on from, while it is played.
    plays: Option<World>,
}

impl Component for Garden {
    type Command = Path;

    fn view(&self) -> Element<Path> {
        let World(steps) = self.kept.get().world;
        match self.plays {
            Some(world) => col![
                button(Path::Home),
                game_canvas::<Walk>(world).describe(Text::verbatim("The walk")).initial_focus(),
            ],
            None => col![button(Path::Play), text(Text::data(&format!("{steps} steps")))],
        }
    }

    fn run(&mut self, command: Path, cx: &mut Cx<Garden>) {
        match command {
            Path::Play => self.plays = Some(self.kept.get().world),
            Path::Home => self.plays = None,
            Path::Left(world) => {
                cx.send(&self.kept, Keep(world));
            }
        }
    }
}

fn garden() -> App {
    app_of(|window| window)
}

/// The app whose window is a game's and has what `change` gives it.
fn app_of(change: fn(Window<Garden>) -> Window<Garden>) -> App {
    App::new("org.example.garden").stored::<UnderWay>().window(move || {
        let garden = Garden { kept: Shared::of_app(), plays: None };
        change(Window::new(garden).kind(WindowKind::Game))
    })
}

/// The app with a game played for `frames` frames.
fn played(frames: usize) -> TestApp {
    let mut app = TestApp::new(garden());
    app.click(Role::Button, "play");
    app.advance_frames(frames);
    app
}

/// How many steps the home page says were kept.
fn kept(app: &mut TestApp) -> u32 {
    app.settle();
    let steps = (0..200).find(|steps| app.has(Role::Label, &format!("{steps} steps")));
    steps.expect("the home page says how many")
}

#[test]
fn a_game_opens_full_screen_or_in_a_window_as_it_says() {
    let full = |change| TestApp::new(app_of(change)).window(0).is_full_screen();
    assert!(full(|window| window));
    assert!(!full(|window| window.size(944.0, 640.0)));
    assert!(full(|window| window.size(944.0, 640.0).full_screen_when(true)));
    assert!(!full(|window| window.full_screen_when(false)));
}

#[test]
fn a_game_opens_as_the_person_left_it() {
    let sized = || app_of(|window| window.size(944.0, 640.0));
    let mut app = TestApp::new(sized());
    app.press("F11");
    assert!(app.window(0).is_full_screen());
    let mut app = app.restarted(Ending::Quit, sized());
    assert!(app.window(0).is_full_screen());
    app.press("F11");
    let mut app = app.restarted(Ending::Quit, garden());
    assert!(!app.window(0).is_full_screen(), "in a window, though a new one would fill the screen");
}

#[test]
fn a_world_comes_home_with_the_view_that_went() {
    let mut app = played(30);
    app.click(Role::Button, "home");
    let steps = kept(&mut app);
    assert!(steps >= 30, "{steps}");
    app.click(Role::Button, "play");
    app.advance_frames(30);
    app.click(Role::Button, "home");
    assert!(kept(&mut app) >= steps + 30);
}

#[test]
fn a_world_is_there_after_the_app_ended_or_the_person_signed_out() {
    for ending in [Ending::Quit, Ending::SignOut] {
        let mut app = played(30).restarted(ending, garden());
        let steps = kept(&mut app);
        assert!(steps >= 30, "{ending:?}: {steps}");
    }
}

#[test]
fn a_world_whose_loop_left_before_the_app_ends_is_kept_too() {
    let mut app = played(30);
    let link = app.games().remove(0).link;
    // It drew its last frame, and the app hasn't read what it sent.
    link.send(vec![Box::new(Path::Left(World(77)))]);
    link.has_left();
    let mut app = app.restarted(Ending::Quit, garden());
    assert_eq!(kept(&mut app), 77);
}

#[test]
fn a_world_goes_on_when_the_window_server_ends() {
    let mut app = played(30);
    app.end_window_server();
    // The thread that drew for it hands the world over as it ends, which the
    // app finds out by itself.
    app.games().remove(0).link.send(vec![Box::new(Path::Left(World(77)))]);
    app.start_window_server();
    assert_eq!(Shared::<UnderWay>::of_app().get().world, World(77));
}

#[test]
fn a_world_is_kept_by_a_sign_out_that_is_called_off_and_goes_on() {
    let mut app = played(30);
    app.sign_out_forced();
    let steps = Shared::<UnderWay>::of_app().get().world.0;
    assert!(steps >= 30, "{steps}");
    app.advance_frames(30);
    app.click(Role::Button, "home");
    assert!(kept(&mut app) >= steps + 30);
}
