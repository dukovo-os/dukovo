// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A small whole game, as the handbook's page on games builds it up, and its
//! tests (with the `testing` feature): apples fall, and a basket catches
//! them. Its messages are in `i18n/en-US/orchard.ftl`, and the record of its
//! commands in `commands/orchard.toml` and `commands/orchard-kept.toml`.

#![forbid(unsafe_code)]

use dukui::gpu::*;
use dukui::image::ImageKind;
use dukui::prelude::*;
use dukui::queries;
use dukui::serde::{Deserialize, Serialize};

// ANCHOR: rules
/// The orchard's size, in units of its own.
const ORCHARD: Size = Size::new(160.0, 100.0);
/// Half of what the basket is wide.
const BASKET: f64 = 12.0;
/// How many steps the world makes a second.
const STEPS: u32 = 240;

/// A whole game. What comes next follows from it and from the person alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(crate = "dukui::serde")]
struct World {
    random: Random,
    /// Where the basket's middle is.
    basket: f64,
    /// Where the apple is, from the left and from the top.
    apple: (f64, f64),
    caught: u32,
    fallen: u32,
}

impl World {
    fn new(seed: u64) -> World {
        let mut random = Random::from_seed(seed);
        let apple = (World::branch(&mut random), 0.0);
        World { random, basket: ORCHARD.width / 2.0, apple, caught: 0, fallen: 0 }
    }

    /// Where the next apple hangs.
    fn branch(random: &mut Random) -> f64 {
        4.0 + f64::from(random.below(153))
    }

    /// One step: the basket goes `by` to the right, and the apple falls.
    /// Returns whether it was caught, if it is down.
    fn step(&mut self, by: f64) -> Option<bool> {
        self.basket = (self.basket + by).clamp(BASKET, ORCHARD.width - BASKET);
        self.apple.1 += 60.0 / f64::from(STEPS);
        if self.apple.1 < ORCHARD.height - 6.0 {
            return None;
        }
        let caught = (self.apple.0 - self.basket).abs() <= BASKET;
        self.caught += u32::from(caught);
        self.fallen += u32::from(!caught);
        self.apple = (World::branch(&mut self.random), 0.0);
        Some(caught)
    }
}
// ANCHOR_END: rules

// ANCHOR: seen
/// What anybody at the screen can see. A screen reader and an AI client are
/// told this and nothing else: the world also knows where the next apples
/// hang.
#[derive(Clone, Copy, Debug, Default, PartialEq, QueryValue)]
struct Seen {
    caught: u32,
    fallen: u32,
}

impl World {
    fn seen(&self) -> Seen {
        Seen { caught: self.caught, fallen: self.fallen }
    }
}
// ANCHOR_END: seen

// ANCHOR: loop
/// What the window gives the loop.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(crate = "dukui::serde")]
struct Round {
    /// Another number is another game, which begins from `world`.
    number: u32,
    world: World,
    playing: bool,
    /// Another number asks where the apple is.
    asked: u32,
}

/// The loop: the world, and what it is drawn with.
struct Orchard {
    round: Round,
    world: World,
    /// Whether it was asked where the apple is, and has not told yet.
    tells: bool,
    steps: FixedStep,
    /// An apple, drawn for one size of the view and one scale.
    apple: Option<((FieldFit, f64), Sprite)>,
}

impl CanvasContent for Orchard {
    type Input = Round;
    type Command = OrchardCommand;

    fn new(round: &Round) -> Orchard {
        Orchard {
            round: round.clone(),
            world: round.world.clone(),
            tells: false,
            steps: FixedStep::per_second(STEPS),
            apple: None,
        }
    }

    fn update(&mut self, round: &Round) -> Redraw {
        if round.number != self.round.number {
            *self = Orchard { apple: self.apple.take(), ..Orchard::new(round) };
        }
        self.tells |= round.asked != self.round.asked;
        self.round = round.clone();
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<OrchardCommand>, painter: &mut Painter) -> Next {
        let fit = FieldFit::inside(ORCHARD, frame.size());
        self.hear(frame);
        if self.round.playing {
            for step in self.steps.advance(frame) {
                let by = steer(&step, frame.input().pointer_lock(), &fit, &self.world);
                if self.world.step(by).is_some() {
                    frame.send(OrchardCommand::Counted(self.world.seen()));
                }
            }
        }
        if std::mem::take(&mut self.tells) {
            frame.send(OrchardCommand::AppleIs(self.world.apple.0 - self.world.basket));
        }
        self.draw(frame, painter, fit);
        if self.round.playing { Next::Frame } else { Next::Idle }
    }
}
// ANCHOR_END: loop

// ANCHOR: input
/// How far the basket goes in `step`: by the keys, the mouse or the
/// pointer's place.
fn steer(step: &Step, lock: PointerLock, fit: &FieldFit, world: &World) -> f64 {
    let keys = step.keys_down();
    let left = keys.contains(KeyCode::ArrowLeft) || keys.contains(KeyCode::KeyA);
    let right = keys.contains(KeyCode::ArrowRight) || keys.contains(KeyCode::KeyD);
    let mut by = (f64::from(right) - f64::from(left)) * 120.0 / f64::from(STEPS);
    for event in step.events() {
        let InputEvent::Pointer(pointer) = event else { continue };
        if pointer.phase() == PointerPhase::Move {
            by = match lock {
                // The mouse says how far it went, and the pointer rests.
                PointerLock::Held => by + pointer.movement().x / fit.unit(),
                // The basket goes under the pointer.
                _ => fit.to_field(pointer.position()).x - world.basket,
            };
        }
    }
    by
}

impl Orchard {
    /// What the person does beside steering, and the loop's end.
    fn hear(&self, frame: &mut RenderFrame<OrchardCommand>) {
        for event in frame.input().events() {
            match event {
                InputEvent::Key(key) if key.phase() == KeyPhase::Down => match key.code() {
                    KeyCode::Escape => frame.send(OrchardCommand::SetPlaying(false)),
                    KeyCode::Space => frame.send(OrchardCommand::SetPlaying(true)),
                    _ => {}
                },
                InputEvent::FocusLost => frame.send(OrchardCommand::SetPlaying(false)),
                InputEvent::Leaving => frame.send(OrchardCommand::Left(self.world.clone())),
                _ => {}
            }
        }
    }
}
// ANCHOR_END: input

// ANCHOR: draw
impl Orchard {
    fn draw(&mut self, frame: &RenderFrame<OrchardCommand>, painter: &mut Painter, fit: FieldFit) {
        let theme = frame.theme();
        // The trees never move: they are drawn once for a size and a theme.
        painter.backdrop(&theme, |painter| {
            painter.fill(&fit.place(), theme.color(Token::Area));
            painter.transform(fit.transform(), |painter| {
                for tree in 0..5 {
                    let crown = Point::new(16.0 + f64::from(tree) * 32.0, 6.0);
                    painter.fill(&Circle::new(crown, 14.0), Color::hex("#3E7B3A"));
                }
            });
        });
        // The apple is drawn once for a size and a display's scale, and then
        // only put in its place.
        let size = (fit, frame.scale());
        if self.apple.as_ref().is_none_or(|(drawn_for, _)| *drawn_for != size) {
            self.apple = Some((size, apple(fit.unit(), frame.scale())));
        }
        if let Some((_, apple)) = &self.apple {
            let (x, y) = self.world.apple;
            painter.sprite(apple, Pose::at(fit.to_view(Point::new(x, y))).turned(y / 20.0));
        }
        // A part whose look stays is not drawn again.
        painter.part("basket", |painter| {
            painter.transform(fit.transform(), |painter| {
                let corner = Point::new(self.world.basket - BASKET, ORCHARD.height - 6.0);
                let basket = Rect::new(corner, Size::new(BASKET * 2.0, 6.0));
                painter.fill(&RoundedRect::new(basket, 2.0), theme.color(Token::Accent));
            });
        });
        painter.part("score", |painter| {
            let score = self.world.caught.to_string();
            let at = fit.to_view(Point::new(4.0, 4.0));
            frame.text(painter, &score, &TextStyle::display(), at, theme.color(Token::Text));
        });
    }
}

/// An apple of 6 units, each `unit` pixels large.
fn apple(unit: f64, scale: f64) -> Sprite {
    let side = 6.0 * unit;
    Sprite::draw(Size::new(side, side), scale, |painter| {
        let middle = Point::new(side / 2.0, side / 2.0);
        painter.fill(&Circle::new(middle, side * 0.45), Color::hex("#C8372D"));
        let shine = Point::new(side * 0.35, side * 0.35);
        painter.fill(&Circle::new(shine, side * 0.1), Color::hex("#F4B9A7"));
    })
}
// ANCHOR_END: draw

// ANCHOR: kept
/// The game the person is in, which the app keeps.
#[derive(Stored, Clone)]
#[stored(name = "under-way")]
struct UnderWay {
    /// As the loop left it.
    world: World,
    /// As it stands, while the loop goes on.
    seen: Seen,
}

impl Default for UnderWay {
    fn default() -> UnderWay {
        UnderWay { world: World::new(1), seen: Seen::default() }
    }
}

#[derive(Commands)]
#[commands(model = UnderWay, prefix = "orchard-kept")]
enum UnderWayCommand {
    #[command(internal)]
    Keep(World),
    #[command(internal)]
    Count(Seen),
}

impl Model for UnderWay {
    type Command = UnderWayCommand;

    fn declare(d: &mut Declare<UnderWay>) {
        d.queries();
    }

    fn run(&mut self, command: UnderWayCommand, _cx: &mut ModelCx<Self>) {
        match command {
            UnderWayCommand::Keep(world) => (self.seen, self.world) = (world.seen(), world),
            UnderWayCommand::Count(seen) => self.seen = seen,
        }
    }
}

#[queries]
impl UnderWay {
    /// How many apples were caught in the game under way, and how many fell.
    fn status(&self) -> Seen {
        self.seen
    }
}
// ANCHOR_END: kept

// ANCHOR: app

#[derive(Commands)]
#[commands(prefix = "orchard")]
enum OrchardCommand {
    /// Plays the game, or pauses it.
    #[command(view)]
    SetPlaying(bool),
    /// Begins a new game.
    NewGame,
    /// Says where the apple is.
    WhereIsApple,
    /// Saves a picture of the orchard.
    SavePicture,
    /// An apple came down.
    #[command(internal)]
    Counted(Seen),
    /// The loop's answer: how far right of the basket the apple is.
    #[command(internal)]
    AppleIs(f64),
    /// The loop's last word: the world as it leaves.
    #[command(internal)]
    Left(World),
    #[command(internal)]
    Pictured(Carried<Option<Image>>),
    #[command(internal)]
    PlaceChosen(Option<FileRef>),
    #[command(internal)]
    Saved(bool),
}

/// The game's window.
struct OrchardWindow {
    kept: Shared<UnderWay>,
    round: Round,
    picture: Option<Image>,
}

impl OrchardWindow {
    fn new(kept: Shared<UnderWay>) -> OrchardWindow {
        let world = kept.get().world.clone();
        let round = Round { number: 0, world, playing: false, asked: 0 };
        OrchardWindow { kept, round, picture: None }
    }
}

impl Component for OrchardWindow {
    type Command = OrchardCommand;

    fn view(&self) -> Element<OrchardCommand> {
        let Seen { caught, fallen } = self.kept.get().seen;
        col![
            row![
                toggle(self.round.playing, OrchardCommand::SetPlaying),
                button(OrchardCommand::NewGame),
                button(OrchardCommand::WhereIsApple),
                button(OrchardCommand::SavePicture),
            ]
            .padding(Space::Related),
            game_canvas::<Orchard>(self.round.clone())
                .describe(t!("orchard-view", caught = caught, fallen = fallen))
                .pointer_lock(self.round.playing, OrchardCommand::SetPlaying)
                .recorded()
                .initial_focus()
                .id("orchard"),
        ]
    }

    fn run(&mut self, command: OrchardCommand, cx: &mut Cx<Self>) {
        match command {
            OrchardCommand::SetPlaying(playing) => self.round.playing = playing,
            OrchardCommand::NewGame => {
                let world = World::new(cx.random());
                cx.send(&self.kept, UnderWayCommand::Keep(world.clone()));
                let number = self.round.number + 1;
                self.round = Round { number, world, playing: false, ..self.round };
            }
            // ANCHOR: asked
            OrchardCommand::WhereIsApple => self.round.asked += 1,
            OrchardCommand::AppleIs(away) => cx.announce(if away.abs() <= BASKET {
                t!("orchard-apple-over-basket")
            } else if away < 0.0 {
                t!("orchard-apple-left")
            } else {
                t!("orchard-apple-right")
            }),
            // ANCHOR_END: asked
            // ANCHOR: picture
            OrchardCommand::SavePicture => {
                cx.picture_of("orchard", OrchardCommand::Pictured);
            }
            OrchardCommand::Pictured(picture) => {
                self.picture = picture.into_inner();
                let place = FileRequest::save("orchard.png");
                cx.save_file(place, OrchardCommand::PlaceChosen);
            }
            OrchardCommand::PlaceChosen(place) => {
                if let Some((file, picture)) = place.zip(self.picture.take()) {
                    cx.spawn(save(file, picture), OrchardCommand::Saved);
                }
            }
            OrchardCommand::Saved(done) => {
                cx.show_note(if done {
                    t!("orchard-picture-saved")
                } else {
                    t!("orchard-picture-not-saved")
                });
            }
            // ANCHOR_END: picture
            OrchardCommand::Counted(seen) => {
                cx.send(&self.kept, UnderWayCommand::Count(seen));
            }
            OrchardCommand::Left(world) => {
                cx.send(&self.kept, UnderWayCommand::Keep(world));
            }
        }
    }
}

/// Writes `picture` to `file`, and says whether it is there.
async fn save(file: FileRef, picture: Image) -> bool {
    match picture.encode(ImageKind::Png) {
        Ok(png) => file.write(png).await.is_ok(),
        Err(_) => false,
    }
}

/// The app.
fn orchard() -> App {
    App::new("org.dukovo.orchard").stored::<UnderWay>().window(|| {
        Window::new(OrchardWindow::new(Shared::of_app())).kind(WindowKind::Game).size(960.0, 640.0)
    })
}

fn main() -> dukui::Result {
    orchard().launch()
}
// ANCHOR_END: app

#[cfg(all(test, feature = "testing"))]
mod tests {
    use dukui::access::Role;
    use dukui::layout::Vector;
    use dukui::testing::{Ending, FrameCosts, TestApp, TestFrame, json};

    use super::*;

    // ANCHOR: test-rules
    /// Every apple can be reached, whatever the seed: a thousand games, in
    /// less than a second.
    #[test]
    fn a_basket_that_follows_the_apples_catches_them_all() {
        for seed in 0..1000 {
            let mut world = World::new(seed);
            for _ in 0..STEPS * 20 {
                let way = world.apple.0 - world.basket;
                assert_ne!(world.step(way.clamp(-0.5, 0.5)), Some(false), "seed {seed}");
            }
            assert!(world.caught >= 10, "seed {seed}: {world:?}");
        }
    }
    // ANCHOR_END: test-rules

    // ANCHOR: test-seen
    #[test]
    fn nobody_is_told_where_the_next_apple_hangs() {
        for seed in 0..100 {
            let world = World::new(seed);
            let other = World { random: Random::from_seed(seed + 1), ..world.clone() };
            assert_eq!(world.seen(), other.seen());
        }
    }
    // ANCHOR_END: test-seen

    // ANCHOR: test-cost
    #[test]
    fn a_frame_draws_little_of_the_orchard_again() {
        let mut game = started();
        game.measure();
        game.frames(1, []);
        let costs = game.frames(240, [InputEvent::key_down(KeyCode::ArrowLeft)]);
        let costs: FrameCosts = costs.costs().iter().copied().collect();
        println!("middle | 99 of 100 | worst: {costs}");
        assert!(costs.redrawn(0.99) < 0.12, "{costs}");
    }
    // ANCHOR_END: test-cost

    // ANCHOR: test-frame
    /// The loop at the start of the game with the seed 7, in a view of six
    /// pixels a unit.
    fn started() -> TestFrame<Orchard> {
        let round = Round { number: 0, world: World::new(7), playing: true, asked: 0 };
        let mut game = TestFrame::new(&round);
        game.resize(ORCHARD * 6.0);
        game
    }

    #[test]
    fn a_key_moves_the_basket_for_as_long_as_it_is_held() {
        let mut game = started();
        game.frames(30, [InputEvent::key_down(KeyCode::ArrowLeft)]);
        let basket = game.content().world.basket;
        assert!((basket - 20.0).abs() < 1.0, "half a second at 120 units a second: {basket}");
        let frame = game.frames(30, [InputEvent::key_up(KeyCode::ArrowLeft)]);
        assert!((game.content().world.basket - basket).abs() < 1.0);
        frame.snapshot("orchard-left");
    }

    #[test]
    fn the_basket_goes_under_the_pointer_or_with_the_mouse_that_is_held() {
        let mut game = started();
        game.frames(2, [InputEvent::pointer_moved(Point::new(300.0, 10.0))]);
        assert_eq!(game.content().world.basket, 50.0);
        game.set_pointer_lock(PointerLock::Held);
        game.frames(2, [InputEvent::pointer_moved_by(Vector::new(60.0, 0.0))]);
        assert_eq!(game.content().world.basket, 60.0);
    }
    // ANCHOR_END: test-frame

    // ANCHOR: test-replay
    /// A game in which the last apple fell beside the basket, as it was
    /// played.
    #[test]
    fn an_apple_at_the_wall_is_caught_at_the_wall() {
        let mut game = TestFrame::<Orchard>::replay("examples/orchard/at-the-wall.jsonl");
        while game.replay_frame().is_some() {
            let world = &game.content().world;
            assert_eq!(world.fallen, 0, "{world:?}");
        }
        assert_eq!(game.content().world.caught, 1);
    }
    // ANCHOR_END: test-replay

    // ANCHOR: test-app
    #[test]
    fn a_game_goes_on_where_the_person_left_it() {
        let mut app = TestApp::new(orchard());
        app.press_code(KeyCode::Space);
        app.advance_frames(60);
        app.press_code(KeyCode::Escape);
        assert!(!app.window(0).pointer_locked(), "a game that rests lets the mouse go");
        let mut app = app.restarted(Ending::Quit, orchard());
        app.settle();
        let kept = Shared::<UnderWay>::of_app();
        assert!(kept.get().world.apple.1 > 50.0, "{:?}", kept.get().world);
    }

    #[test]
    fn a_client_hears_what_the_person_sees() {
        let mut app = TestApp::new(orchard());
        app.press_code(KeyCode::Space);
        app.advance_frames(200);
        let told = app.mcp_call("orchard-kept.status", json!({}));
        app.settle();
        let told = told.result().structured().cloned();
        assert_eq!(told, Some(json!({ "caught": 1, "fallen": 1 })));
        app.expect(Role::Image, "An orchard. The basket caught 1 apple, and 1 fell beside it");
    }
    // ANCHOR_END: test-app

    // ANCHOR: test-asked
    #[test]
    fn a_person_who_asks_hears_where_the_apple_is_now() {
        let mut app = TestApp::new(orchard());
        app.click(Role::Button, "Where is the apple?");
        app.settle();
        assert_eq!(app.announcements()[0].text, "The apple is right of the basket");
    }
    // ANCHOR_END: test-asked
}
