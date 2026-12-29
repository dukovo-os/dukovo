// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The handbook's examples of the page "Games" that are no part of a whole
//! game, which is `orchard.rs`: the cards of a day, a board in a canvas, its
//! tiles for a screen reader, cards that are taken in the hand, the person's
//! keys, a plate over the field, colors of a game's own, a power that runs out
//! and points that count up. Their messages are in `i18n/en-US/games.ftl`.

#![forbid(unsafe_code)]

use std::time::Duration;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::serde::{Deserialize, Serialize};
use dukui::style::{ByScheme, ColorFile, NamedColor};
use dukui::{Canvas, CanvasNode};

// ANCHOR: random
/// The deck of the day, the same for everybody who plays it.
fn deck_of(day: Date) -> Vec<u8> {
    let mut random = Random::for_day(day, "patience");
    let mut deck: Vec<u8> = (0..52).collect();
    random.shuffle(&mut deck);
    deck
}
// ANCHOR_END: random

// ANCHOR: fit
/// The board's 28 by 20 cells in a canvas of `size`.
fn fit(size: Size, scale: f64) -> FieldFit {
    FieldFit::whole_cells(28, 20, size, scale)
}

/// A board with a berry in the cell at `berry`.
fn board<C>(berry: Point) -> Canvas<C> {
    canvas(move |painter, cx| {
        painter.transform(fit(cx.size(), cx.scale()).transform(), |painter| {
            // Cells are the units here: the berry's cell is 1 by 1.
            let cell = Rect { origin: berry, size: Size::new(1.0, 1.0) };
            painter.fill(&cell, cx.color(Token::Accent));
        });
    })
}

/// The cell under the pointer at `point`, or none beside the board.
fn cell_at(size: Size, scale: f64, point: Point) -> Option<(u32, u32)> {
    let fit = fit(size, scale);
    let on = fit.to_field(point);
    fit.holds(point).then_some((on.x as u32, on.y as u32))
}
// ANCHOR_END: fit

// ANCHOR: tiles
#[derive(Commands)]
#[commands(prefix = "field")]
enum FieldCommand {
    /// Opens the tile of a number.
    #[command(view)]
    Open(u32),
}

/// A board of tiles 20 pixels wide, `columns` in a row, each a button that a
/// screen reader finds.
fn field(open: &[bool], columns: u32) -> Canvas<FieldCommand> {
    let place = move |at: u32| {
        let corner = Point::new(f64::from(at % columns * 20), f64::from(at / columns * 20));
        Rect::new(corner, Size::new(20.0, 20.0))
    };
    let tiles = (0..).zip(open).map(|(at, open)| {
        let (row, column) = (at / columns + 1, at % columns + 1);
        let name = match open {
            true => t!("games-tile-open", row = row, column = column),
            false => t!("games-tile-closed", row = row, column = column),
        };
        CanvasNode::new(place(at), Role::Button).name(name).command(FieldCommand::Open(at))
    });
    let drawn = open.to_vec();
    canvas(move |painter, cx| {
        for (at, open) in (0..).zip(&drawn) {
            let color = if *open { Token::Sunken } else { Token::Accent };
            painter.fill(&place(at).inset(1.0), cx.color(color));
        }
    })
    .accessible(tiles)
}
// ANCHOR_END: tiles

// ANCHOR: pan
/// Where a card lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Side {
    Hand,
    Table,
}

/// The cards by their number: where each lies, and which one is held.
struct Cards {
    sides: [Side; 5],
    held: Option<u8>,
}

#[derive(Commands)]
#[commands(prefix = "cards")]
enum CardsCommand {
    /// Plays a card of the hand, or takes it back from the table.
    PlayCard(u8),
    /// The pointer took a card.
    #[command(internal)]
    Lift(u8),
    /// The pointer let go of it.
    #[command(internal)]
    PutDown(Panned),
}

impl Cards {
    /// A card: a click, the keyboard and the screen reader play it, and the
    /// pointer takes it.
    fn card(&self, card: u8) -> Element<CardsCommand> {
        button(CardsCommand::PlayCard(card))
            .gesture(pan().on_start(CardsCommand::Lift(card)).on_end(CardsCommand::PutDown))
            .lifted(self.held == Some(card))
            .transition_id(card)
            .animate(Motion::Medium)
    }

    /// The cards of a side, which is where one can be put down.
    fn side(&self, side: Side) -> Element<CardsCommand> {
        let here = (0..5).filter(|&card| self.sides[usize::from(card)] == side);
        row(here.map(|card| self.card(card))).landing(side).width(Length::Fill).min_height(48.0)
    }
}

impl Component for Cards {
    type Command = CardsCommand;

    fn view(&self) -> Element<CardsCommand> {
        col![self.side(Side::Table), self.side(Side::Hand)]
    }

    fn run(&mut self, command: CardsCommand, _cx: &mut Cx<Cards>) {
        match command {
            CardsCommand::PlayCard(card) => {
                let side = &mut self.sides[usize::from(card)];
                *side = if *side == Side::Hand { Side::Table } else { Side::Hand };
            }
            CardsCommand::Lift(card) => self.held = Some(card),
            CardsCommand::PutDown(panned) => {
                let card = self.held.take();
                if let (Some(card), Some(side)) = (card, panned.over()) {
                    self.sides[usize::from(card)] = side;
                }
            }
        }
    }
}
// ANCHOR_END: pan

// ANCHOR: keys
/// What a key does in the game.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(crate = "dukui::serde")]
enum Action {
    Left,
    Fire,
    Pause,
}

impl Action {
    fn name(self) -> Text {
        match self {
            Action::Left => t!("games-left"),
            Action::Fire => t!("games-fire"),
            Action::Pause => t!("games-pause"),
        }
    }
}

#[derive(Stored, Clone)]
#[stored(name = "prefs")]
struct Prefs {
    keys: GameKeys<Action>,
}

impl Default for Prefs {
    fn default() -> Prefs {
        let keys = GameKeys::new([
            (Action::Left, [KeyCode::ArrowLeft, KeyCode::KeyA]),
            (Action::Fire, [KeyCode::Space, KeyCode::KeyK]),
        ])
        .and([(Action::Pause, [KeyCode::KeyP])]);
        Prefs { keys }
    }
}

#[derive(Commands)]
#[commands(prefix = "games")]
enum KeysCommand {
    /// Sets the first key for firing.
    #[command(internal)]
    FireFirst(Option<KeyCode>),
}

/// The field of the first key for firing.
fn fire_first(keys: &GameKeys<Action>) -> Element<KeysCommand> {
    let all = keys.clone();
    key_field(keys.places(Action::Fire)[0], KeysCommand::FireFirst)
        .first(keys.first_key(Action::Fire, 0))
        .used_by(move |key| {
            let action = all.action(key).filter(|&action| action != Action::Fire);
            action.map(Action::name)
        })
        .into_element()
}
// ANCHOR_END: keys

// ANCHOR: cover
#[derive(Default)]
struct Round {
    paused: bool,
    points: u32,
}

#[derive(Commands)]
#[commands(prefix = "round")]
enum RoundCommand {
    /// Stops the clock.
    Pause,
    /// Goes on with the game.
    GoOn,
    /// Begins another.
    Again,
}

impl Component for Round {
    type Command = RoundCommand;

    fn view(&self) -> Element<RoundCommand> {
        let paused = self.paused.then(|| {
            let points = (t!("games-so-far"), text(format::number(self.points)));
            let plate = plate(t!("games-paused"))
                .content(facts([points]).at_ends())
                .button(button(RoundCommand::GoOn).prominent())
                .button(button(RoundCommand::Again));
            cover(plate).on_press_outside(RoundCommand::GoOn)
        });
        let field = board(Point::new(3.0, 4.0)).overlay(paused, Anchor::Center);
        col![row![button(RoundCommand::Pause)], field.height(Length::Fill)].spacing(0.0)
    }

    fn run(&mut self, command: RoundCommand, _cx: &mut Cx<Round>) {
        match command {
            RoundCommand::Pause => self.paused = true,
            RoundCommand::GoOn => self.paused = false,
            RoundCommand::Again => *self = Round::default(),
        }
    }
}
// ANCHOR_END: cover

// ANCHOR: colors
/// The colors of the garden, where the theme has none.
#[derive(Deserialize)]
#[serde(crate = "dukui::serde", deny_unknown_fields)]
struct Garden {
    grass: [Color; 2],
    berry: Color,
    edge: Color,
}

// An app writes `include_str!("../garden.toml")`.
static GARDEN: ColorFile<ByScheme<Garden>> = ColorFile::new(
    r##"
    [dark]
    grass = ["#1F3B24", "#24452A"]
    berry = "#F06A5D"
    edge = "#5A0E12"
    [light]
    grass = ["#CFE8C4", "#C2E0B5"]
    berry = "#D8392B"
    edge = "#5A0E12"
    "##,
);

/// A berry in the garden's colors, and in high contrast in the person's.
fn berry<C>() -> Canvas<C> {
    canvas(|painter, cx| {
        let [grass, edge, berry] = match GARDEN.of(cx.scheme()) {
            Some(garden) => [garden.grass[0], garden.edge, garden.berry],
            None => [Token::Background, Token::Text, Token::Accent].map(|token| cx.color(token)),
        };
        let square =
            |at: f64, side: f64| Rect { origin: Point::new(at, at), size: Size::new(side, side) };
        painter.fill(&Rect { origin: Point::new(0.0, 0.0), size: cx.size() }, grass);
        painter.fill(&square(8.0, 16.0), edge);
        painter.fill(&square(10.0, 12.0), berry);
    })
}
// ANCHOR_END: colors

// ANCHOR: runs-out
/// The bar of a shield that lasts eight seconds.
fn shield<C: Commands>(paused: bool) -> Element<C> {
    meter(1.0, 0.0..=1.0)
        .fill_color(NamedColor::Teal)
        .runs_out(Duration::from_secs(8))
        .held(paused)
        .accessible_name(t!("games-shield"))
        .into_element()
}
// ANCHOR_END: runs-out

// ANCHOR: rolling
/// How a game ended: its points count up from nothing, and to their new
/// number when the bonus comes on top.
fn results<C: Commands>(points: u32) -> Element<C> {
    col![
        text(t!("games-over")).heading(),
        text(t!("games-points", points = points)).display().rolling_from(0),
    ]
}
// ANCHOR_END: rolling

fn main() {
    if let Some(day) = Date::new(2026, 12, 26) {
        println!("{:?}", deck_of(day));
    }
    let view = Size::new(640.0, 480.0);
    let _board = board::<()>(Point::new(3.0, 4.0));
    let _field = field(&[false; 960], 40);
    println!("{:?}", cell_at(view, 1.0, Point::new(320.0, 240.0)));
    let (_round, _berry) = (Round::default().view(), berry::<()>());
    let _cards = Cards { sides: [Side::Hand; 5], held: None }.view();
    let _keys = col![fire_first(&Prefs::default().keys), shield(false), results(1_240)];
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use dukui::testing::{TestApp, assert_shape_shows};

    use super::*;

    #[test]
    fn a_card_is_played_by_a_click_and_by_the_hand() {
        let mut app = TestApp::showing(Cards { sides: [Side::Hand; 5], held: None });
        app.settle();
        let top = |app: &mut TestApp, card: &str| app.find(Role::Button, card).place().unwrap()[1];
        let hand = top(&mut app, "Card 3");
        app.click(Role::Button, "Card 0");
        app.settle();
        let table = top(&mut app, "Card 0");
        assert!(table < hand);

        let [x, y, ..] = app.find(Role::Button, "Card 3").place().unwrap().map(f64::from);
        app.press_at((x + 8.0, y + 8.0));
        app.drag_to((x + 8.0, y + 16.0));
        app.drag_to((x + 8.0, y + 8.0 + f64::from(table - hand)));
        app.release_at((x + 8.0, y + 8.0 + f64::from(table - hand)));
        app.settle();
        assert_eq!(top(&mut app, "Card 3"), table);
        assert_eq!(top(&mut app, "Card 4"), hand);
    }
    /// A board whose tiles open.
    struct Tiles([bool; 6]);

    impl Component for Tiles {
        type Command = FieldCommand;

        fn view(&self) -> Element<FieldCommand> {
            field(&self.0, 3).into_element()
        }

        fn run(&mut self, FieldCommand::Open(tile): FieldCommand, _cx: &mut Cx<Tiles>) {
            self.0[tile as usize] = true;
        }
    }

    #[test]
    fn a_press_beside_the_plate_goes_on_with_the_round() {
        let mut app = TestApp::showing(Round { points: 40, ..Round::default() });
        app.click(Role::Button, "Pause");
        app.settle();
        app.find(Role::Group, "Paused");
        app.press_at((20.0, 200.0));
        app.release_at((20.0, 200.0));
        app.settle();
        app.expect_none(Role::Group, "Paused");
    }

    // ANCHOR: test-colors
    #[test]
    fn a_berry_shows_on_all_grass() {
        for garden in [&GARDEN.dark, &GARDEN.light] {
            assert_shape_shows("a berry", &[garden.berry, garden.edge], &garden.grass);
        }
    }
    // ANCHOR_END: test-colors

    #[test]
    fn a_screen_reader_opens_a_tile() {
        let mut app = TestApp::showing(Tiles([false; 6]));
        app.find(Role::Button, "Row 2, column 3, closed").perform(dukui::access::Action::Default);
        app.find(Role::Button, "Row 2, column 3, open");
    }
}
