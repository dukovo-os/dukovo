// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A pan as an app has it: when it starts, what it holds, what it is over,
//! how it ends and what cancels it; and elements that glide from one
//! container to another and tell when they have come to rest.

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::{Button, PointerKind};

use super::found::{Moving, MovingKind};
use super::{Modifiers, TestApp};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::layout::{Align, Length};
use crate::motion::Motion;
use crate::widget::Direction;
use crate::{
    Attributes, Commands, Component, Cx, Dialog, Origin, Pan, Panned, Text, button, col, dialog,
    pan, responsive, row, stack, text,
};

const CARD: (f64, f64) = (60.0, 80.0);
const PILE: f64 = 100.0;

thread_local! {
    /// What the table ran, in order.
    static RAN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The end of the last pan.
    static ENDED: RefCell<Panned> = RefCell::default();
}

fn ran() -> Vec<String> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Pile(usize);

#[derive(Clone, Debug, PartialEq)]
enum Play {
    Click(u8),
    Lift(u8),
    Over(Option<Pile>),
    PutDown(Panned),
    Landed(u8),
    /// The card goes to the second pile, or out of the game.
    Move(u8),
    Remove(u8),
    Ask,
    Answer,
    /// Shows something else of the table.
    Look,
    Leave,
}

impl Commands for Play {
    fn id(&self) -> &'static str {
        match self {
            Play::Click(_) => "play.click",
            Play::Lift(_) => "play.lift",
            Play::Over(_) => "play.over",
            Play::PutDown(_) => "play.put-down",
            Play::Landed(_) => "play.landed",
            Play::Move(_) => "play.move",
            Play::Remove(_) => "play.remove",
            Play::Ask => "play.ask",
            Play::Answer => "play.answer",
            Play::Look => "play.look",
            Play::Leave => "play.leave",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Play::Look => Attributes::new().view(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Play::Click(card) => {
                Text::verbatim(["Card 0", "Card 1", "Card 2", "Card 3"][usize::from(*card)])
            }
            _ => Text::verbatim("Play"),
        })
    }
}

/// Two piles, on the second of which a card is put down.
struct Table {
    piles: [Vec<u8>; 2],
    held: Vec<u8>,
    motion: Option<Motion>,
    /// Whether the second pile takes what is held.
    takes: bool,
    asks: bool,
    /// The card that a press anywhere on the table takes, where the table has
    /// the pan and not each card.
    taken: Option<u8>,
    /// Whether the table is built for the room it has.
    fits: bool,
    /// Whether each card has a menu, which it is given before its pan.
    menus: bool,
}

impl Table {
    fn new() -> Table {
        Table {
            piles: [vec![1, 2], vec![3]],
            held: Vec::new(),
            motion: None,
            takes: true,
            asks: false,
            taken: None,
            fits: false,
            menus: false,
        }
    }

    fn card(&self, at: usize, card: u8) -> Element<Play> {
        let shown = button(Play::Click(card))
            .width(Length::Fixed(CARD.0))
            .height(Length::Fixed(CARD.1))
            .align_self(Align::Start)
            .offset_y(20.0 * at as f64);
        let shown = if self.menus { shown.context_menu(Table::menu) } else { shown };
        let shown = if self.taken.is_none() { shown.gesture(takes(card)) } else { shown };
        let shown = shown
            .lifted(self.held.contains(&card))
            .on_settled(Play::Landed(card))
            .transition_id(card);
        match self.motion {
            Some(motion) => shown.animate(motion),
            None => shown,
        }
    }

    #[expect(clippy::unused_self, reason = "a context menu's signature")]
    fn menu(&self) -> crate::menu::ContextMenu<Play> {
        crate::context_menu![crate::menu::item(Play::Ask)]
    }

    fn table(&self) -> Element<Play> {
        let piles = self.piles.iter().enumerate().map(|(nth, cards)| {
            let cards = cards.iter().enumerate().map(|(at, card)| self.card(at, *card));
            let pile = stack(cards).width(Length::Fixed(PILE)).height(Length::Fixed(200.0));
            let pile = if nth == 0 || self.takes { pile.landing(Pile(nth)) } else { pile };
            pile.key(nth)
        });
        let table = row(piles).dialog(self.asks.then(asked));
        let Some(card) = self.taken else { return table };
        // A pane over the cards, which hears the pointer for them all.
        stack![table, col![].width(Length::Fill).height(Length::Fill).gesture(takes(card))]
    }
}

/// The pan that takes `card`.
fn takes(card: u8) -> Pan<Play> {
    pan().on_start(Play::Lift(card)).on_over(Play::Over).on_end(Play::PutDown)
}

impl Component for Table {
    type Command = Play;

    fn view(&self) -> Element<Play> {
        if self.fits { responsive(|table: &Table, _| table.table()) } else { self.table() }
    }

    fn run(&mut self, command: Play, cx: &mut Cx<Table>) {
        let ran = match &command {
            Play::PutDown(panned) if panned.is_canceled() => "canceled".to_owned(),
            Play::PutDown(panned) => {
                let by = panned.by();
                format!("put down on {:?} by {},{}", panned.over::<Pile>(), by.x, by.y)
            }
            Play::Over(pile) => format!("over {pile:?}"),
            Play::Lift(card) => format!("lift {card}"),
            Play::Click(card) => format!("click {card}"),
            Play::Landed(card) => format!("landed {card}"),
            _ => String::new(),
        };
        if !ran.is_empty() {
            RAN.with_borrow_mut(|all| all.push(ran));
        }
        match command {
            // The cards on the one that is taken come with it.
            Play::Lift(card) => {
                let pile = self.piles.iter().find(|pile| pile.contains(&card)).unwrap();
                self.held = pile.iter().copied().skip_while(|other| *other != card).collect();
            }
            Play::PutDown(panned) => {
                ENDED.set(panned.clone());
                let held = std::mem::take(&mut self.held);
                if let Some(Pile(pile)) = panned.over() {
                    self.piles.iter_mut().for_each(|pile| pile.retain(|card| !held.contains(card)));
                    self.piles[pile].extend(held);
                }
            }
            Play::Move(card) => {
                self.piles.iter_mut().for_each(|pile| pile.retain(|other| *other != card));
                self.piles[1].push(card);
            }
            Play::Remove(card) => self.piles[0].retain(|other| *other != card),
            Play::Ask => self.asks = true,
            Play::Answer => self.asks = false,
            Play::Look => self.motion = Some(Motion::Medium),
            Play::Leave => cx.close_window(),
            Play::Click(_) | Play::Over(_) | Play::Landed(_) => {}
        }
    }
}

fn asked() -> Dialog<Play> {
    dialog(text(Text::verbatim("Really?"))).on_cancel(Play::Answer)
}

fn table(with: impl FnOnce(&mut Table)) -> TestApp {
    let mut table = Table::new();
    with(&mut table);
    let mut app = TestApp::showing(table);
    app.settle();
    app
}

/// A place on the card that the one on it leaves free.
fn on(app: &mut TestApp, card: u8) -> (f64, f64) {
    let place = app.find(Role::Button, &format!("Card {card}")).place().unwrap();
    (f64::from(place[0]) + CARD.0 / 2.0, f64::from(place[1]) + 8.0)
}

/// Presses `card` and moves it `by` with the button held.
fn take(app: &mut TestApp, card: u8, by: (f64, f64)) -> (f64, f64) {
    let from = on(app, card);
    app.press_at(from);
    app.drag_to((from.0 + 5.0, from.1));
    let at = (from.0 + by.0, from.1 + by.1);
    app.drag_to(at);
    at
}

fn moving(app: &mut TestApp, card: u8) -> Option<Moving> {
    app.find(Role::Button, &format!("Card {card}")).motion()
}

#[test]
fn a_press_that_moves_takes_the_element_and_one_that_does_not_is_a_click() {
    let mut app = table(|_| {});
    let from = on(&mut app, 3);
    app.press_at(from);
    app.drag_to((from.0 + 3.0, from.1));
    app.release_at((from.0 + 3.0, from.1));
    assert_eq!(ran(), ["click 3"]);
    app.press_at(from);
    app.drag_to((from.0 + 3.0, from.1 + 3.0));
    assert_eq!(ran(), ["lift 3", "over Some(Pile(1))"]);
    app.release_at((from.0 + 3.0, from.1 + 3.0));
    assert_eq!(ran()[0], "put down on Some(Pile(1)) by 3,3", "and no click");
}

#[test]
fn a_pan_takes_an_element_that_was_given_its_context_menu_first() {
    let mut app = table(|table| table.menus = true);
    let at = take(&mut app, 3, (30.0, 0.0));
    app.release_at(at);
    assert_eq!(ran()[0], "lift 3");
}

#[test]
fn a_pan_says_where_a_flick_would_come_to_rest_and_how_its_element_lies() {
    let ended = |rest: Duration, direction: Direction| {
        let mut app = TestApp::showing(Table::new());
        app.set_direction(direction);
        app.settle();
        let at = take(&mut app, 3, (30.0, 0.0));
        app.advance(rest);
        app.release_at(at);
        ENDED.take()
    };
    let flicked = ended(Duration::ZERO, Direction::RightToLeft);
    assert_eq!((flicked.size().width, flicked.size().height), CARD);
    assert_eq!(flicked.direction(), Direction::RightToLeft);
    let on = (flicked.predicted() - flicked.by()).x;
    assert!((on - flicked.velocity().x / 4.0).abs() < 1e-9 && on > 30.0, "{flicked:?}");
    let rested = ended(Duration::from_secs(1), Direction::LeftToRight);
    assert_eq!(rested.predicted(), rested.by());
    assert_eq!(rested.direction(), Direction::LeftToRight);
}

#[test]
fn a_pan_says_which_landing_the_element_covers_most_of_once_for_each() {
    let mut app = table(|_| {});
    take(&mut app, 2, (30.0, 0.0));
    let (x, y) = on(&mut app, 2);
    assert_eq!(ran(), ["lift 2", "over Some(Pile(0))"]);
    app.drag_to((x + 40.0, y));
    assert_eq!(ran(), Vec::<String>::new());
    app.drag_to((x + 90.0, y));
    app.drag_to((x + 95.0, y));
    assert_eq!(ran(), ["over Some(Pile(1))"]);
    app.drag_to((x + 90.0, y + 400.0));
    assert_eq!(ran(), ["over None"]);
    app.release_at((x + 90.0, y + 400.0));
    assert_eq!(ran()[0], "put down on None by 90,400");
}

#[test]
fn a_pan_of_the_whole_table_is_over_what_the_card_under_the_press_covers() {
    let mut app = table(|table| table.taken = Some(2));
    let at = take(&mut app, 2, (90.0, 0.0));
    assert_eq!(ran(), ["lift 2", "over Some(Pile(0))", "over Some(Pile(1))"]);
    app.release_at(at);
    assert_eq!(ran()[0], "put down on Some(Pile(1)) by 90,0");
}

#[test]
fn a_pan_runs_in_what_is_built_for_the_room_it_has_too() {
    let mut app = table(|table| table.fits = true);
    let at = take(&mut app, 2, (90.0, 0.0));
    app.release_at(at);
    assert_eq!(ran()[..2], ["lift 2", "over Some(Pile(0))"]);
}

#[test]
fn an_element_that_is_no_landing_is_passed_over() {
    let mut app = table(|table| table.takes = false);
    let at = take(&mut app, 2, (100.0, 0.0));
    app.release_at(at);
    app.settle();
    let ran = ran();
    assert_eq!(
        ran,
        ["lift 2", "over Some(Pile(0))", "over None", "put down on None by 100,0", "landed 2"]
    );
}

#[test]
fn what_is_put_down_glides_from_the_hand_to_its_place_and_says_when_it_is_there() {
    let mut app = table(|_| {});
    let at = take(&mut app, 1, (90.0, 40.0));
    assert!(moving(&mut app, 1).is_none(), "it follows the hand with no motion of its own");
    app.release_at(at);
    // Both cards that were held are on the other pile, and on their way.
    assert!(moving(&mut app, 1).is_some() && moving(&mut app, 2).is_some());
    assert!(moving(&mut app, 3).is_none());
    let left = |place: Option<[i32; 4]>| place.unwrap()[0];
    let card = left(app.find(Role::Button, "Card 1").place());
    assert_eq!(card, left(app.find(Role::Button, "Card 3").place()), "a reader has it there");
    assert!(!ran().iter().any(|ran| ran.starts_with("landed")));
    app.settle();
    assert!(moving(&mut app, 1).is_none());
    let mut landed = ran();
    landed.sort();
    assert_eq!(landed, ["landed 1", "landed 2"], "each once");
}

#[test]
fn with_reduced_motion_what_is_put_down_is_there_at_once() {
    let mut app = table(|_| {});
    app.set_reduce_motion(true);
    let at = take(&mut app, 2, (90.0, 40.0));
    app.release_at(at);
    assert!(moving(&mut app, 2).is_none());
    assert_eq!(ran().last().unwrap(), "landed 2");
}

#[test]
fn escape_a_second_button_and_another_window_each_cancel_a_pan_once() {
    type Cancels = fn(&mut TestApp, (f64, f64));
    let ways: [(&str, Cancels); 5] = [
        ("Escape", |app, _| app.press("Escape")),
        ("a second button", |app, at| {
            let press = PointerKind::Button { button: Button::Secondary, pressed: true };
            app.pointer(press, at, Modifiers::NONE);
            app.settle();
        }),
        ("another window", |app, _| app.window(0).set_focused(false)),
        ("a hidden window", |app, _| app.window(0).hide()),
        ("a dialog", |app, _| app.run(Play::Ask)),
    ];
    for (what, cancel) in ways {
        let mut app = table(|_| {});
        let at = take(&mut app, 2, (90.0, 0.0));
        ran();
        cancel(&mut app, at);
        let heard = ran();
        assert_eq!(heard.iter().filter(|ran| *ran == "canceled").count(), 1, "{what}: {heard:?}");
        app.drag_to((at.0 + 10.0, at.1));
        app.release_at((at.0 + 10.0, at.1));
        let after = ran();
        assert!(
            !after.iter().any(|ran| ran.contains("down") || ran.contains("click")),
            "{after:?}"
        );
    }
}

#[test]
fn a_pan_is_canceled_as_the_person_closes_its_window() {
    let mut app = table(|_| {});
    take(&mut app, 3, (40.0, 0.0));
    ran();
    app.window(0).close();
    assert_eq!(ran(), ["canceled"]);
}

#[test]
fn a_pan_is_canceled_when_the_text_size_changes() {
    let mut app = table(|_| {});
    take(&mut app, 3, (40.0, 0.0));
    ran();
    app.set_text_size(200);
    app.settle();
    assert_eq!(ran(), ["canceled", "landed 3"]);
}

#[test]
fn a_client_that_changes_the_view_cancels_what_the_hand_puts_down() {
    let mut app = table(|_| {});
    let at = take(&mut app, 2, (90.0, 0.0));
    app.send_as(Play::Look, Origin::client("Terminal"));
    app.drag_to((at.0 + 1.0, at.1));
    assert_eq!(ran(), ["lift 2", "over Some(Pile(0))", "over Some(Pile(1))"]);
    app.release_at((at.0 + 1.0, at.1));
    app.settle();
    assert_eq!(ran(), ["canceled", "landed 2"], "it is not put on what the client may have moved");
}

#[test]
fn a_press_on_what_a_client_has_just_changed_takes_nothing() {
    let mut app = table(|_| {});
    app.send_as(Play::Look, Origin::client("Terminal"));
    let at = take(&mut app, 3, (40.0, 0.0));
    app.release_at(at);
    assert_eq!(ran(), Vec::<String>::new());
    assert_eq!(moving(&mut app, 3), None);
}

#[test]
fn an_app_whose_window_closes_while_its_elements_glide_settles() {
    let mut app = table(|_| {});
    app.send_as(Play::Move(1), Origin::App);
    assert!(moving(&mut app, 1).is_some());
    app.send_as(Play::Leave, Origin::App);
    app.settle();
}

#[test]
fn a_pan_is_canceled_when_its_element_leaves_the_view() {
    let mut app = table(|_| {});
    let at = take(&mut app, 2, (30.0, 0.0));
    ran();
    app.run(Play::Remove(2));
    app.drag_to((at.0 + 5.0, at.1));
    assert_eq!(ran(), ["canceled"]);
}

#[test]
fn an_element_on_another_pile_glides_there_and_keeps_the_keyboard() {
    for fits in [false, true] {
        let mut app = table(|table| {
            table.motion = Some(Motion::Medium);
            table.fits = fits;
        });
        app.press("Tab");
        assert!(app.find(Role::Button, "Card 2").has_focus());
        app.run(Play::Move(2));
        let glides = moving(&mut app, 2).expect("it glides");
        assert_eq!(glides.kind, MovingKind::Place);
        assert!(app.find(Role::Button, "Card 2").has_focus());
        app.settle();
        assert_eq!(ran(), ["landed 2"]);
    }
}

#[test]
fn a_view_that_has_one_card_twice_is_named_in_the_log() {
    let warned = |change: fn(&mut Table)| {
        let mut app = table(change);
        let _ = crate::log::take();
        app.run(Play::Look);
        let lines = crate::log::take();
        lines.iter().any(|line| line.contains("have the same `.transition_id(1)`"))
    };
    assert!(!warned(|_| {}));
    assert!(warned(|table| table.piles[1].push(1)));
}
