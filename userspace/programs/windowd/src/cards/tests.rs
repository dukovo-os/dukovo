// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tests of [`Cards`]: what shows when, and what answers a card. The
//! rules of a press by itself are tested in `press.rs`, the order of the
//! line in `queue.rs`.

use input::abi::{BTN_RIGHT, KEY_A};
use window_frame::Zoom;
use window_frame::consent::Icon;

use super::*;

const MS: u64 = 1_000_000;
const SECOND: u64 = 1000 * MS;

/// Cards on a screen of their own.
struct Rig {
    cards: Cards,
    dress: Dress,
    on: On,
    banners: Vec<Rectangle<i32, Logical>>,
    now: u64,
}

const YES: usize = 0;
const NO: usize = 1;

/// A card with `parts` and the buttons Allow and Cancel.
fn sheet(parts: Vec<Part>) -> Sheet {
    Sheet {
        about: "AI client",
        locked: false,
        icon: Icon::Client,
        parts,
        buttons: vec![Button::yes("Allow"), Button::no("Cancel")],
        default: NO,
        takes_key: false,
    }
}

fn simple() -> Sheet {
    sheet(vec![Part::Sentence(Words::new().name("Terminal").say(" wants to use your apps."))])
}

/// A card with more on it than any screen has rows for.
fn long() -> Sheet {
    let line = |at| Part::Line { label: format!("Line {at}"), value: "a value".into() };
    sheet((0..200).map(line).collect())
}

fn answered(button: usize) -> Told {
    Told::Answered(Answer { button, picked: 0, ticked: false })
}

impl Rig {
    fn new() -> Rig {
        Rig::at(Zoom::ONE)
    }

    fn at(zoom: Zoom) -> Rig {
        let screen = Rectangle::new((100, 50).into(), (1280, 800).into());
        Rig {
            cards: Cards::new(400 * MS),
            dress: Dress::default(),
            on: (screen, zoom),
            banners: Vec::new(),
            now: 10 * SECOND,
        }
    }

    /// The desktop as it is `by` later, with a frame drawn.
    fn pass(&mut self, by: u64) -> bool {
        self.now += by;
        let banners = self.banners.clone().into_iter();
        let changed = self.cards.settle(self.now, &self.dress, self.on, banners);
        self.cards.drawn(self.now);
        changed
    }

    /// `sheet` asked for the client `client`, and shown if none does.
    fn ask(&mut self, client: u32, sheet: Sheet) -> Id {
        let id = self.cards.ask(self.now, Owner::Client(client), Place::InLine, sheet);
        self.pass(0);
        id
    }

    fn middle(&self, spot: Spot) -> Point<f64, Logical> {
        self.cards.middle_of(spot)
    }

    fn point(&mut self, spot: Spot) {
        let at = self.middle(spot);
        self.cards.point(&self.dress, at);
    }

    fn down(&mut self) -> bool {
        self.cards.press(&self.dress, self.now, BTN_LEFT, true)
    }

    fn up(&mut self) -> bool {
        self.cards.release(&self.dress, self.now, BTN_LEFT)
    }

    /// A click on `spot`, as a person does it: the pointer goes there,
    /// the button goes down and comes up.
    fn click(&mut self, spot: Spot) {
        self.point(spot);
        self.down();
        self.pass(80 * MS);
        self.up();
        self.pass(0);
    }

    fn told(&mut self) -> Vec<(Id, Told)> {
        self.cards.take_told()
    }

    fn state(&self) -> State {
        self.cards.shown.as_ref().unwrap().showing.look().state
    }

    fn foot(&self) -> Option<String> {
        self.cards.shown.as_ref().unwrap().showing.look().foot.says()
    }

    fn key(&mut self, code: u16) {
        self.cards.key(&self.dress, self.now, code, false);
        self.pass(0);
    }
}

#[test]
fn a_card_is_answered_by_the_button_the_person_clicks() {
    let mut rig = Rig::new();
    let first = rig.ask(1, simple());
    assert_eq!(rig.told(), [(first, Told::Shown)]);
    rig.pass(SECOND);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), [(first, answered(YES))]);
    assert!(rig.cards.over().is_none() && rig.cards.due(rig.now).is_none());
    let second = rig.ask(1, simple());
    rig.pass(2 * SECOND);
    rig.click(Spot::Button(NO));
    assert_eq!(rig.told(), [(second, Told::Shown), (second, answered(NO))]);
}

#[test]
fn a_press_as_the_card_appears_does_not_answer_it() {
    let mut rig = Rig::new();
    let id = rig.ask(1, simple());
    rig.pass(20 * MS);
    rig.click(Spot::Button(YES));
    rig.pass(150 * MS);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), [(id, Told::Shown)]);
    assert_eq!(rig.state(), State::Held);
}

#[test]
fn a_double_click_answers_one_card() {
    let mut rig = Rig::new();
    let first = rig.ask(1, simple());
    let second = rig.ask(2, simple());
    rig.pass(SECOND);
    rig.click(Spot::Button(YES));
    rig.pass(100 * MS);
    rig.click(Spot::Button(YES));
    // Nor does one a little later: the second card's buttons are off for
    // a whole second, and say so.
    assert_eq!(rig.foot().as_deref(), Some("The buttons turn on in a second."));
    rig.pass(600 * MS);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), [(first, Told::Shown), (first, answered(YES)), (second, Told::Shown)]);
    rig.pass(SECOND);
    assert_eq!((rig.state(), rig.foot()), (State::Ready, None));
    rig.click(Spot::Button(NO));
    assert_eq!(rig.told(), [(second, answered(NO))]);
}

#[test]
fn a_button_is_chosen_where_the_press_and_the_release_are_on_it() {
    let mut rig = Rig::new();
    let id = rig.ask(1, simple());
    rig.pass(SECOND);
    rig.point(Spot::Button(YES));
    assert!(rig.down());
    rig.point(Spot::Button(NO));
    assert!(rig.up());
    // Off the card, the release is still the card's, and chooses nothing.
    rig.pass(SECOND);
    rig.point(Spot::Button(YES));
    assert!(rig.down());
    rig.cards.point(&rig.dress, (0.0, 0.0).into());
    assert!(rig.up() && !rig.up());
    assert_eq!(rig.told(), [(id, Told::Shown)]);
}

#[test]
fn only_the_primary_button_chooses_and_a_second_press_stays_the_cards() {
    let mut rig = Rig::new();
    let id = rig.ask(1, simple());
    rig.pass(SECOND);
    rig.point(Spot::Button(YES));
    assert!(rig.cards.press(&rig.dress, rig.now, BTN_RIGHT, true));
    assert!(rig.cards.release(&rig.dress, rig.now, BTN_RIGHT));
    rig.pass(SECOND);
    assert!(rig.down());
    // Another goes down while it is held, off the card: it is the card's,
    // and the first chooses nothing any more.
    rig.cards.point(&rig.dress, (0.0, 0.0).into());
    assert!(rig.cards.press(&rig.dress, rig.now, BTN_RIGHT, true));
    rig.point(Spot::Button(YES));
    assert!(rig.up() && rig.cards.release(&rig.dress, rig.now, BTN_RIGHT));
    assert_eq!(rig.told(), [(id, Told::Shown)]);
    assert!(!rig.cards.release(&rig.dress, rig.now, BTN_RIGHT));
}

#[test]
fn a_press_that_belongs_to_a_window_is_no_cards() {
    let mut rig = Rig::new();
    let id = rig.ask(1, simple());
    rig.pass(SECOND);
    rig.point(Spot::Button(YES));
    assert!(!rig.cards.press(&rig.dress, rig.now, BTN_LEFT, false));
    assert!(!rig.up());
    rig.cards.point(&rig.dress, (0.0, 0.0).into());
    assert!(!rig.down(), "beside the card");
    assert_eq!(rig.told(), [(id, Told::Shown)]);
}

#[test]
fn the_release_of_a_press_on_a_card_that_went_is_no_windows() {
    let mut rig = Rig::new();
    rig.ask(1, simple());
    rig.pass(ASK_WITHIN_NS - 10 * MS);
    rig.point(Spot::Button(YES));
    assert!(rig.down());
    rig.pass(20 * MS);
    assert!(rig.cards.over().is_none());
    assert!(rig.up() && !rig.up());
}

#[test]
fn a_card_nobody_answers_goes_after_a_minute_and_the_next_has_its_own() {
    let mut rig = Rig::new();
    let first = rig.ask(1, simple());
    rig.pass(30 * SECOND);
    let second = rig.ask(1, simple());
    assert_eq!(rig.foot().as_deref(), Some("1 more waiting"));
    assert_eq!(rig.cards.due(rig.now), Some(10 * SECOND + ASK_WITHIN_NS));
    rig.pass(30 * SECOND);
    let told = [(first, Told::Shown), (first, Told::Unanswered), (second, Told::Shown)];
    assert_eq!(rig.told(), told);
    rig.pass(ASK_WITHIN_NS - 1);
    assert_eq!(rig.told(), []);
    rig.pass(1);
    assert_eq!(rig.told(), [(second, Told::Unanswered)]);
}

#[test]
fn a_card_waits_five_minutes_and_a_patient_one_for_as_long_as_it_takes() {
    let mut rig = Rig::new();
    let patient = Owner::App("org.example.notes".into());
    for client in 1..=6 {
        rig.ask(client, simple());
    }
    let last = rig.ask(7, simple());
    let app = rig.cards.ask(rig.now, patient, Place::Patient, simple());
    for _ in 0..4 {
        rig.pass(ASK_WITHIN_NS);
    }
    assert!(!rig.told().iter().any(|(id, _)| [last, app].contains(id)));
    // Five minutes after they were asked.
    rig.pass(ASK_WITHIN_NS);
    let told = rig.told();
    assert!(told.contains(&(last, Told::Waited)), "{told:?}");
    assert_eq!(told.last(), Some(&(app, Told::Shown)));
}

#[test]
fn nothing_shows_while_the_person_is_away_and_the_card_that_showed_comes_back_first() {
    let mut rig = Rig::new();
    let first = rig.ask(1, simple());
    let second = rig.ask(2, simple());
    rig.pass(50 * SECOND);
    rig.cards.set_away(true);
    assert!(rig.pass(0) && rig.cards.over().is_none());
    rig.pass(200 * SECOND);
    assert_eq!(rig.told(), [(first, Told::Shown)]);
    rig.cards.set_away(false);
    rig.pass(0);
    // It has its whole minute again.
    rig.pass(ASK_WITHIN_NS - 1);
    assert_eq!(rig.told(), [(first, Told::Shown), (second, Told::Waited)]);
    rig.pass(1);
    assert_eq!(rig.told(), [(first, Told::Unanswered)]);
}

#[test]
fn a_card_that_waits_for_a_person_who_stays_away_hears_so() {
    let mut rig = Rig::new();
    let shown = rig.ask(1, simple());
    rig.pass(SECOND);
    rig.cards.set_away(true);
    let asked = rig.ask(2, simple());
    rig.pass(299 * SECOND);
    assert_eq!(rig.told(), [(shown, Told::Shown)]);
    rig.pass(SECOND);
    let mut told = rig.told();
    told.sort_by_key(|(id, _)| *id);
    assert_eq!(told, [(shown, Told::Away), (asked, Told::Away)]);
}

#[test]
fn one_that_is_withdrawn_says_so_for_a_while_and_nothing_answers_it() {
    let mut rig = Rig::new();
    let first = rig.ask(1, simple());
    let waits = rig.ask(1, simple());
    let last = rig.ask(1, simple());
    rig.pass(SECOND);
    rig.cards.withdraw(&rig.dress, rig.now, waits);
    rig.point(Spot::Button(YES));
    rig.down();
    rig.cards.withdraw(&rig.dress, rig.now, first);
    assert_eq!(rig.state(), State::Withdrawn);
    assert!(rig.up() && !rig.cards.take_keyboard(&rig.dress));
    rig.pass(SECOND);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), [(first, Told::Shown)]);
    rig.pass(WITHDRAWN_NS);
    assert_eq!(rig.told(), [(last, Told::Shown)]);
    assert_eq!(rig.foot().as_deref(), Some("The buttons turn on in a second."));
}

#[test]
fn a_card_that_takes_anothers_place_shows_before_those_that_wait() {
    let mut rig = Rig::new();
    let first = rig.ask(1, simple());
    let second = rig.ask(2, simple());
    rig.pass(SECOND);
    rig.click(Spot::Button(YES));
    // The one that waits shows by now, unless the answer and what follows
    // it come together.
    let told = rig.told();
    assert_eq!(told, [(first, Told::Shown), (first, answered(YES)), (second, Told::Shown)]);
    let third = rig.ask(3, simple());
    let next = rig.cards.ask(rig.now, Owner::Client(1), Place::Next, simple());
    rig.pass(2 * SECOND);
    rig.click(Spot::Button(NO));
    rig.pass(2 * SECOND);
    rig.click(Spot::Button(NO));
    let told: Vec<Id> =
        rig.told().into_iter().filter(|(_, told)| *told == Told::Shown).map(|(id, _)| id).collect();
    assert_eq!(told, [next, third]);
}

#[test]
fn a_card_where_a_banner_is_or_was_just_now_is_held_for_a_second() {
    let mut free = Rig::new();
    free.ask(1, simple());
    let yes = free.cards.shown.as_ref().unwrap().showing.area_of(Spot::Button(YES)).unwrap();
    let banner = yes.to_i32_round();
    free.pass(600 * MS);
    assert_eq!(free.state(), State::Ready);
    // The banner shows as the card comes up, or went a moment before.
    for before in [None, Some(900 * MS)] {
        let mut rig = Rig::new();
        rig.banners = vec![banner];
        rig.pass(0);
        if let Some(before) = before {
            rig.banners.clear();
            rig.pass(0);
            rig.now += before;
        }
        rig.ask(1, simple());
        rig.pass(600 * MS);
        assert_eq!(rig.state(), State::Held, "{before:?}");
        rig.pass(400 * MS);
        assert_eq!(rig.state(), State::Ready);
    }
    // One that went longer ago, or is elsewhere, does not matter.
    let mut rig = Rig::new();
    rig.banners = vec![banner];
    rig.pass(0);
    rig.banners = vec![Rectangle::new((0, 0).into(), (90, 40).into())];
    rig.pass(0);
    rig.pass(SECOND);
    rig.ask(1, simple());
    rig.pass(600 * MS);
    assert_eq!(rig.state(), State::Ready);
}

#[test]
fn a_yes_is_off_until_every_part_was_shown() {
    let mut rig = Rig::new();
    let id = rig.ask(1, long());
    let area = rig.cards.area().unwrap();
    assert!(rig.on.0.contains_rect(area), "{area:?}");
    rig.pass(SECOND);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), [(id, Told::Shown)]);
    // The wheel turns the parts, and stops at their end.
    assert!(rig.cards.scroll(&rig.dress, 100.0));
    rig.pass(SECOND);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), []);
    rig.cards.scroll(&rig.dress, 1.0e9);
    rig.cards.scroll(&rig.dress, -50.0);
    rig.pass(SECOND);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), [(id, answered(YES))]);
    // Away from the card, the wheel is a window's.
    rig.ask(1, long());
    rig.cards.point(&rig.dress, (0.0, 0.0).into());
    assert!(!rig.cards.scroll(&rig.dress, 10.0));
}

#[test]
fn a_no_is_there_at_once_on_a_card_that_is_not_read_to_its_end() {
    let mut rig = Rig::new();
    let id = rig.ask(1, long());
    rig.pass(SECOND);
    rig.click(Spot::Button(NO));
    assert_eq!(rig.told(), [(id, Told::Shown), (id, answered(NO))]);
}

#[test]
fn what_is_picked_and_ticked_goes_with_the_answer_and_none_of_them_is_no_yes() {
    let app = |name: &str| Choice { name: name.into(), says: "What it is".into() };
    let mut rig = Rig::new();
    let id = rig.ask(
        1,
        sheet(vec![
            Part::Pick(vec![app("Notes"), app("Sticky Notes")]),
            Part::Tick("Don't ask again"),
        ]),
    );
    rig.pass(SECOND);
    rig.click(Spot::Row(2));
    rig.pass(SECOND);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), [(id, Told::Shown)]);
    for spot in [Spot::Row(1), Spot::Tick, Spot::Button(YES)] {
        rig.pass(SECOND);
        rig.click(spot);
    }
    let answer = Answer { button: YES, picked: 1, ticked: true };
    assert_eq!(rig.told(), [(id, Told::Answered(answer))]);
}

#[test]
fn the_details_open_and_hold_the_card_again_where_the_buttons_move() {
    let mut rig = Rig::new();
    let lines = vec![("Command line".to_owned(), "node agent.js".to_owned())];
    let id = rig.ask(1, sheet(vec![Part::Details(lines)]));
    rig.pass(SECOND);
    let before = rig.middle(Spot::Button(YES));
    rig.click(Spot::Details);
    assert!(rig.middle(Spot::Button(YES)).y > before.y);
    assert_eq!(rig.state(), State::Held);
    rig.pass(420 * MS);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), [(id, Told::Shown)]);
    rig.pass(SECOND);
    rig.click(Spot::Button(YES));
    assert_eq!(rig.told(), [(id, answered(YES))]);
}

#[test]
fn cards_that_come_and_go_behind_it_do_not_hold_the_card() {
    let mut rig = Rig::new();
    let id = rig.ask(1, long());
    rig.cards.scroll(&rig.dress, 0.0);
    rig.pass(SECOND);
    let other = rig.ask(2, simple());
    assert_eq!((rig.state(), rig.foot().as_deref()), (State::Ready, Some("1 more waiting")));
    rig.cards.withdraw(&rig.dress, rig.now, other);
    assert!(rig.pass(0));
    assert_eq!((rig.state(), rig.foot()), (State::Ready, None));
    rig.click(Spot::Button(NO));
    assert_eq!(rig.told(), [(id, Told::Shown), (id, answered(NO))]);
}

#[test]
fn the_keyboard_is_the_cards_only_once_it_is_sent_there() {
    let mut rig = Rig::new();
    assert!(!rig.cards.take_keyboard(&rig.dress), "no card");
    let id = rig.ask(1, simple());
    rig.pass(SECOND);
    assert!(!rig.cards.takes_keys());
    rig.key(KEY_ENTER);
    assert_eq!(rig.told(), [(id, Told::Shown)]);
    // It starts on the button that says no.
    assert!(rig.cards.take_keyboard(&rig.dress) && rig.cards.takes_keys());
    rig.key(KEY_A);
    rig.key(KEY_ENTER);
    assert_eq!(rig.told(), [(id, answered(NO))]);
    assert!(!rig.cards.takes_keys(), "nor has the next card it");
}

#[test]
fn the_keyboard_goes_through_the_card_and_escape_gives_it_back() {
    let mut rig = Rig::new();
    let id = rig.ask(1, sheet(vec![Part::Tick("Don't ask again")]));
    rig.pass(SECOND);
    rig.cards.take_keyboard(&rig.dress);
    rig.key(KEY_ESC);
    assert!(!rig.cards.takes_keys());
    rig.cards.take_keyboard(&rig.dress);
    // From the last button round to the box, and on to the first button.
    rig.key(KEY_TAB);
    rig.key(KEY_SPACE);
    rig.key(KEY_RIGHT);
    rig.key(KEY_ENTER);
    let answer = Answer { button: YES, picked: 0, ticked: true };
    assert_eq!(rig.told(), [(id, Told::Shown), (id, Told::Answered(answer))]);
}

#[test]
fn a_key_too_soon_after_the_card_showed_does_not_count() {
    let mut rig = Rig::new();
    let id = rig.ask(1, simple());
    rig.cards.take_keyboard(&rig.dress);
    rig.pass(490 * MS);
    rig.key(KEY_ENTER);
    rig.pass(490 * MS);
    rig.key(KEY_ENTER);
    assert_eq!(rig.told(), [(id, Told::Shown)]);
    rig.pass(500 * MS);
    rig.key(KEY_ENTER);
    assert_eq!(rig.told(), [(id, answered(NO))]);
}

#[test]
fn the_keyboard_scrolls_a_long_card() {
    let mut rig = Rig::new();
    let id = rig.ask(1, long());
    rig.pass(SECOND);
    rig.cards.take_keyboard(&rig.dress);
    rig.key(KEY_LEFT);
    rig.key(KEY_ENTER);
    assert_eq!(rig.told(), [(id, Told::Shown)], "not read yet");
    for code in [KEY_DOWN, KEY_PAGEDOWN, KEY_UP, KEY_HOME, KEY_PAGEUP, KEY_END] {
        rig.key(code);
    }
    rig.key(KEY_ENTER);
    assert_eq!(rig.told(), [(id, answered(YES))]);
}

#[test]
fn a_card_that_whoever_asked_changes_is_held_and_answers_anew() {
    let mut rig = Rig::new();
    let mut asks = simple();
    asks.buttons.push(Button::on("Change key"));
    let id = rig.ask(1, asks);
    rig.pass(SECOND);
    rig.click(Spot::Button(2));
    assert_eq!(rig.told(), [(id, Told::Shown), (id, answered(2))]);
    assert_eq!(rig.cards.waits_for_key(), None);
    rig.cards.change(&rig.dress, id, Sheet { takes_key: true, ..simple() });
    rig.pass(0);
    assert_eq!((rig.cards.waits_for_key(), rig.state()), (Some(id), State::Held));
    rig.pass(ASK_WITHIN_NS);
    assert_eq!(rig.told(), [(id, Told::Unanswered)]);
}

#[test]
fn a_press_finds_what_is_drawn_at_every_zoom_and_on_another_screen() {
    for zoom in [1.0, 1.25, 1.5, 2.0, 3.75] {
        let mut rig = Rig::at(Zoom::of(zoom).unwrap());
        let id = rig.ask(1, simple());
        let area = rig.cards.area().unwrap();
        let screen = rig.on.0;
        let middle = |rect: Rectangle<i32, Logical>| 2 * rect.loc.x + rect.size.w;
        assert!((middle(area) - middle(screen)).abs() <= 1, "at {zoom}");
        assert!(screen.contains_rect(area) && !rig.cards.holds((101.0, 51.0).into()));
        for (spot, name) in [(Spot::Button(YES), "Allow"), (Spot::Button(NO), "Cancel")] {
            let at = rig.middle(spot);
            let shown = rig.cards.shown.as_ref().unwrap();
            assert_eq!(shown.showing.spot_at(at), Some(spot), "at {zoom}");
            assert_eq!(shown.held.sheet.says(spot), name);
        }
        // The screen goes, and the card is on the one that is left.
        let left = Rectangle::new((0, 0).into(), (800, 600).into());
        rig.pass(SECOND);
        rig.cards.screens(&rig.dress, |_| (left, Zoom::ONE));
        assert!(left.contains_rect(rig.cards.area().unwrap()));
        rig.pass(0);
        assert_eq!(rig.state(), State::Held);
        rig.pass(SECOND);
        rig.click(Spot::Button(NO));
        assert_eq!(rig.told(), [(id, Told::Shown), (id, answered(NO))]);
    }
}

#[test]
fn a_button_draws_lit_under_the_pointer_and_nothing_else_draws_the_card_anew() {
    let mut rig = Rig::new();
    rig.ask(1, simple());
    assert!(rig.pass(SECOND), "its buttons turn on");
    assert!(!rig.pass(SECOND));
    let on = rig.middle(Spot::Button(YES));
    assert!(rig.cards.point(&rig.dress, on));
    assert!(!rig.cards.point(&rig.dress, on));
    assert!(rig.cards.point(&rig.dress, (0.0, 0.0).into()));
    rig.cards.dress_in(&rig.dress);
    assert_eq!(rig.state(), State::Ready);
}

#[test]
fn a_reader_is_told_of_every_part_and_of_what_the_person_made_of_it() {
    let mut rig = Rig::new();
    let app = |name: &str| Choice { name: name.into(), says: format!("{name} says this.") };
    rig.ask(
        1,
        sheet(vec![
            Part::Who {
                icon: Icon::Client,
                words: Words::new().name("Terminal"),
                tag: Some("Remote"),
            },
            Part::Sentence(Words::new().say("Use an app?")),
            Part::Flag { warns: true, words: Words::new().say("You can't undo this.") },
            Part::Quote { whose: "Notes says:".into(), words: "Hello".into() },
            Part::Line { label: "To".into(), value: "Bo".into() },
            Part::Address { before: "https://".into(), host: "a.org".into(), after: "/x".into() },
            Part::Pick(vec![app("Notes"), app("Mail")]),
            Part::Tick("Don't ask again"),
            Part::Details(vec![("To".into(), "Bo Peep".into())]),
        ]),
    );
    rig.pass(SECOND);
    let said = |rig: &Rig| rig.cards.reads().unwrap().said();
    assert_eq!(
        said(&rig),
        "AI client: Terminal (Remote). Use an app? Warning: You can't undo this. \
         Notes says: Hello. To: Bo. https://a.org/x. Notes. Mail. None of these. \
         Press Super A to answer."
    );
    let of = |rig: &Rig, what: fn(&What) -> bool| -> Vec<(String, What, Option<&str>)> {
        let pieces = rig.cards.reads().unwrap().pieces.into_iter();
        let pieces = pieces.filter(|piece| what(&piece.what));
        pieces.map(|piece| (piece.words, piece.what, piece.off)).collect()
    };
    let choices = |rig: &Rig| of(rig, |what| matches!(what, What::Choice(_)));
    let buttons = |rig: &Rig| of(rig, |what| *what == What::Button);
    assert_eq!(choices(&rig)[0], ("Notes".to_owned(), What::Choice(true), None));
    assert_eq!(buttons(&rig)[YES].2, None);
    // None of the apps: there is nothing to allow.
    rig.click(Spot::Row(2));
    assert_eq!(choices(&rig)[2], ("None of these".to_owned(), What::Choice(true), None));
    assert_eq!(buttons(&rig)[YES].2, Some("no app is picked"));
    assert_eq!(buttons(&rig)[NO].2, None);
    rig.pass(SECOND);
    rig.click(Spot::Tick);
    rig.pass(SECOND);
    rig.click(Spot::Details);
    assert_eq!(of(&rig, |what| matches!(what, What::Tick(true))).len(), 1);
    assert_eq!(of(&rig, |what| matches!(what, What::Details(true))).len(), 1);
    let words = of(&rig, |what| *what == What::Words);
    assert_eq!(words.last().unwrap().0, "To: Bo Peep");
}

#[test]
fn a_reader_is_told_why_a_card_that_was_not_read_cannot_be_allowed() {
    let mut rig = Rig::new();
    rig.ask(1, long());
    rig.cards.take_keyboard(&rig.dress);
    rig.pass(SECOND);
    let yes = |rig: &Rig| {
        let mut pieces = rig.cards.reads().unwrap().pieces.into_iter();
        let yes = pieces.find(|piece| piece.words == "Allow").unwrap();
        assert!(pieces.next().unwrap().keyed);
        yes.off
    };
    assert_eq!(yes(&rig), Some("Page Down shows the rest of the card first"));
    rig.key(KEY_END);
    assert_eq!(yes(&rig), None);
}
