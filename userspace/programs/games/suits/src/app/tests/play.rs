// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whole games in the window: each of the five to its end by commands, by
//! keys and by dragging, and what the keyboard and the pointer do on the way.

use std::collections::{HashMap, VecDeque};

use dukui::layout::{Size, Vector};
use dukui::stored;

use super::*;
use crate::app::book::Row;
use crate::app::table::places::{Places, Spot};
use crate::app::window::Way;
use crate::app::words;
use crate::kept::Results;
use crate::rules::{Choice, Deal, Kind, Move, Pile, SpiderSuits};
use crate::say;
use crate::solver::{Answer, solve};

/// A deal of each solitaire whose way to win is found at once.
const EASY: [(Choice, u64); 5] = [
    (samples::KLONDIKE, 6),
    (Choice::Spider { suits: SpiderSuits::One }, 11),
    (samples::FREE_CELL, 40_128),
    (samples::TRI_PEAKS, 5),
    (samples::PYRAMID, 3),
];

/// The app with a game on its table, and the same game by the rules, which
/// says what comes next and where each card lies.
struct Sitting {
    app: TestApp,
    mirror: Played,
}

impl Sitting {
    fn new(choice: Choice, number: u64) -> Sitting {
        let game = Game::new(Deal { choice, number }, None).expect("the deal is one there is");
        Sitting::with(game)
    }

    fn with(game: Game) -> Sitting {
        let mut app = app();
        app.set_reduce_motion(true);
        app.resize(944, 640);
        app.run(PreferencesCommand::Finishes(false));
        let mirror = Played::new(1, Arc::new(game));
        app.run(BookCommand::Keep(Arc::clone(&mirror.game)));
        app.run(AppCommand::GoOnWith { game: mirror.game.kind(), moves: 0 });
        app.settle();
        Sitting { app, mirror }
    }

    /// The places of the cards, and where the table begins in the window.
    fn places(&mut self) -> (Places, Vector) {
        let place = self.app.find_id("table").place().expect("the table shows");
        let [x, y, width, height] = place.map(f64::from);
        let size = Size::new(width, height);
        let places = Places::of(&self.mirror.seen, &self.mirror.numbers, size, &[]);
        (places, Vector::new(x, y))
    }

    /// A point of the first card of `spot` that no other card covers.
    fn on(&mut self, spot: Spot) -> (f64, f64) {
        let (places, from) = self.places();
        let rect = places.rect(spot).expect("the spot is on the table");
        let steps = || (1..20).map(|step| f64::from(step) / 20.0);
        let points = steps().flat_map(|down| steps().map(move |across| (across, down)));
        let mut points = points.map(|(across, down)| {
            rect.origin + Vector::new(rect.size.width * across, rect.size.height * down)
        });
        let point = points.find(|&point| places.under(point) == Some(spot));
        let point = point.unwrap_or_else(|| panic!("nothing of {spot:?} is in sight")) + from;
        (point.x, point.y)
    }

    /// The mirror's game after `mv`, which the window has to have now.
    fn played(&mut self, mv: Move) {
        let mut game = Game::clone(&self.mirror.game);
        game.history.play(mv).expect("the way is made of moves that are allowed");
        self.mirror.take(Arc::new(game));
        let at = self.mirror.game.history.at();
        let moves = status(&mut self.app).moves as usize;
        assert_eq!(moves, at, "after {mv:?}: {:?}", self.app.announcements());
    }

    fn command(&mut self, mv: Move) {
        let moves = self.mirror.game.history.table().moves();
        let at = moves.iter().position(|other| *other == mv).expect("the move is allowed");
        self.app.run(AppCommand::Move(at as u32 + 1));
        self.played(mv);
    }

    /// Drags the cards of `spot` until the first lies `off` from the top card
    /// of `to`, and lets them go there.
    fn drag(&mut self, spot: Spot, to: Pile, off: Vector) {
        let from = self.on(spot);
        let (places, _) = self.places();
        let top = places.rect(Spot { pile: to, count: 1 }).expect("the pile has a place").origin;
        let by = top - places.rect(spot).expect("the cards lie there").origin + off;
        self.app.press_at(from);
        self.app.drag_to((from.0 + by.x / 2.0, from.1 + by.y / 2.0));
        let end = (from.0 + by.x, from.1 + by.y);
        self.app.drag_to(end);
        self.app.release_at(end);
    }

    fn by_dragging(&mut self, mv: Move) {
        match mv {
            Move::Stock => {
                let (places, _) = self.places();
                let count = u8::from(places.cards.iter().any(|card| card.spot.pile == Pile::Stock));
                let stock = self.on(Spot { pile: Pile::Stock, count });
                self.app.press_at(stock);
                self.app.release_at(stock);
            }
            Move::Carry { from, to, count } => {
                self.drag(Spot { pile: from, count }, to, Vector::new(9.0, 5.0));
            }
            Move::Pair { a, b } => {
                self.drag(Spot { pile: a, count: 1 }, b, Vector::new(3.0, 2.0));
            }
        }
        self.played(mv);
    }

    /// Has the keyboard at `spot`, by the shortest way the arrows have.
    fn go(&mut self, spot: Spot) {
        const WAYS: [(Way, KeyCode); 4] = [
            (Way::Left, KeyCode::ArrowLeft),
            (Way::Right, KeyCode::ArrowRight),
            (Way::Up, KeyCode::ArrowUp),
            (Way::Down, KeyCode::ArrowDown),
        ];
        let (places, _) = self.places();
        let start = self.mirror.cursor;
        let mut came: HashMap<Spot, (Option<Spot>, KeyCode)> = HashMap::new();
        let mut ahead = VecDeque::from([start]);
        while let Some(at) = ahead.pop_front().filter(|_| !came.contains_key(&spot)) {
            for (way, key) in WAYS {
                if let Some(next) = places.next(at, way.step())
                    && Some(next) != start
                    && !came.contains_key(&next)
                {
                    came.insert(next, (at, key));
                    ahead.push_back(Some(next));
                }
            }
        }
        let mut keys = Vec::new();
        let mut at = Some(spot);
        while at != start {
            let (before, key) = came[&at.unwrap_or_else(|| panic!("no arrows lead to {spot:?}"))];
            keys.push(key);
            at = before;
        }
        for key in keys.into_iter().rev() {
            self.app.press_code(key);
        }
        self.mirror.cursor = Some(spot);
    }

    fn by_keys(&mut self, mv: Move) {
        let (spot, to) = match mv {
            Move::Stock => {
                let (places, _) = self.places();
                let count = u8::from(places.cards.iter().any(|card| card.spot.pile == Pile::Stock));
                (Spot { pile: Pile::Stock, count }, None)
            }
            Move::Carry { from, to, count } => (Spot { pile: from, count }, Some(to)),
            Move::Pair { a, b } => (Spot { pile: a, count: 1 }, Some(b)),
        };
        self.go(spot);
        self.app.press("Space");
        if let Some(to) = to {
            let drops = self.mirror.game.history.table().drops(spot.pile, spot.count);
            let at = drops.iter().position(|pile| *pile == to).expect("the pile takes the cards");
            for _ in 0..at {
                self.app.press_code(KeyCode::ArrowRight);
            }
            self.app.press("Space");
        }
        self.played(mv);
        if let Some(to) = to {
            let shown = self.mirror.seen.pile(to).map_or(0, |seen| seen.cards.len());
            self.mirror.cursor = Some(Spot { pile: to, count: shown.min(1) as u8 });
        }
    }
}

/// The way to win `choice`'s deal of this number.
fn way(choice: Choice, number: u64) -> Vec<Move> {
    let table = crate::rules::Table::new(Deal { choice, number });
    match solve(&table, 5_000, &std::sync::atomic::AtomicBool::new(false)) {
        Answer::Won(way) => way,
        other => panic!("deal {number} of {choice:?}: {other:?}"),
    }
}

/// Plays each of the five to its end, a move at a time as `make` makes it.
fn play_all(make: fn(&mut Sitting, Move)) {
    for (choice, number) in EASY {
        let mut sitting = Sitting::new(choice, number);
        for mv in way(choice, number) {
            make(&mut sitting, mv);
        }
        sitting.app.settle();
        let ended = status(&mut sitting.app);
        assert!(ended.won && !ended.helped, "{choice:?}: {ended:?}");
        assert!(ended.under_way.is_empty(), "a game that is won is not under way");
        assert!(sitting.app.has(Role::Button, "New deal"), "{choice:?} says what comes next");
    }
}

/// However narrow the window is, the strip says that a game was played with
/// help, and nothing of it lies on anything else.
#[test]
fn the_strip_marks_a_game_played_with_help_at_every_width() {
    let mut app = at_evening(TestApp::new(previews::helped()));
    for width in [640, 480, 330] {
        app.resize(width, 400);
        app.settle();
        assert!(app.has(Role::Image, "Played with help"), "{width}");
        let looks = if width == 480 { Variants::DEFAULT } else { Variants::DEFAULT.as_checksums() };
        app.snapshot_in(&format!("helped-{width}"), looks);
        app.check_accessibility();
    }
}

/// The month shows a day as won however often its deal was dealt again.
#[test]
fn a_days_deal_that_is_dealt_again_and_won_wins_the_day() {
    let (choice, number) = EASY[0];
    let day = samples::december(24);
    let game = Game::new(Deal { choice, number }, Some(day)).expect("the deal is one there is");
    let mut sitting = Sitting::with(game.clone());
    let way = way(choice, number);
    sitting.command(way[0]);
    sitting.app.run(AppCommand::StartAgain);
    sitting.app.settle();
    sitting.mirror = Played::new(1, Arc::new(game));
    for mv in way {
        sitting.command(mv);
    }
    sitting.app.settle();
    sitting.app.window(0).close();
    sitting.app.settle();
    let kept = stored::read::<Results>(&sitting.app.data_folder()).expect("the file can be read");
    let results = kept.value.expect("the results are kept");
    assert!(results.day(day).is_some_and(|day| day.won), "{:?}", results.days);
}

#[test]
fn each_of_the_five_is_played_to_its_end_by_commands() {
    play_all(Sitting::command);
}

#[test]
fn each_of_the_five_is_played_to_its_end_by_keys() {
    play_all(Sitting::by_keys);
}

#[test]
fn each_of_the_five_is_played_to_its_end_by_dragging() {
    play_all(Sitting::by_dragging);
}

#[test]
fn a_card_laid_where_it_can_not_lie_goes_back_and_the_strip_says_why() {
    let mut sitting = Sitting::new(samples::FREE_CELL, 40_128);
    let table = *sitting.mirror.game.history.table();
    let columns = (0..8).map(Pile::Column);
    let pairs = columns.clone().flat_map(|from| columns.clone().map(move |to| (from, to)));
    let wrong = |&(from, to): &(Pile, Pile)| from != to && !table.drops(from, 1).contains(&to);
    let (from, to) = pairs.into_iter().find(wrong).expect("some card can't go somewhere");
    let before = sitting.app.announcements().len();
    sitting.drag(Spot { pile: from, count: 1 }, to, Vector::new(4.0, 4.0));
    sitting.app.settle();
    assert_eq!(status(&mut sitting.app).moves, 0);
    let said = sitting.app.announcements().len();
    assert_eq!(said, before + 1, "the reader hears why");
    // Back over its own place it is laid down again, and nothing is said.
    sitting.drag(Spot { pile: from, count: 1 }, from, Vector::new(7.0, 7.0));
    assert_eq!(sitting.app.announcements().len(), said);
}

/// The keys that `games-play` presses in a boot: a new deal can be played at
/// once, from the stock at the left end of the row.
#[test]
fn a_new_deal_is_played_with_home_and_space() {
    let mut app = app();
    app.press("Enter");
    for _ in 0..50 {
        if status(&mut app).page == "table" {
            break;
        }
        app.advance(Duration::from_millis(200));
        app.settle();
    }
    app.advance(Duration::from_secs(3));
    app.press_code(KeyCode::Home);
    let said = app.announcements().last().cloned().expect("it says where the ring is");
    assert!(said.text.to_lowercase().contains("stock"), "{said:?}");
    app.press("Space");
    assert_eq!(status(&mut app).moves, 1);
    app.press("Escape");
    assert_eq!(status(&mut app).page, "home");
    app.press("Enter");
    let stands = status(&mut app);
    assert_eq!((stands.page.as_str(), stands.moves), ("table", 1), "it goes on");
}

#[test]
fn escape_puts_back_what_the_pointer_or_the_keyboard_holds() {
    let mut sitting = Sitting::new(samples::FREE_CELL, 40_128);
    let spot = Spot { pile: Pile::Column(0), count: 1 };
    let from = sitting.on(spot);
    sitting.app.press_at(from);
    sitting.app.drag_to((from.0 + 60.0, from.1 - 200.0));
    sitting.app.press("Escape");
    sitting.app.release_at((from.0 + 60.0, from.1 - 200.0));
    sitting.go(spot);
    sitting.app.press("Space");
    sitting.app.press("Escape");
    let stands = status(&mut sitting.app);
    assert_eq!((stands.page.as_str(), stands.moves), ("table", 0));
    sitting.app.press("Escape");
    assert_eq!(status(&mut sitting.app).page, "home", "with nothing held it goes home");
}

#[test]
fn escape_closes_the_way_back_before_it_leaves_the_table() {
    let mut sitting = Sitting::new(samples::KLONDIKE, 6);
    for mv in way(samples::KLONDIKE, 6).into_iter().take(12) {
        sitting.command(mv);
    }
    sitting.app.press("B");
    sitting.app.settle();
    sitting.app.press_code(KeyCode::ArrowLeft);
    sitting.app.press_code(KeyCode::ArrowLeft);
    assert_eq!(status(&mut sitting.app).moves, 10, "the line is walked with the arrows");
    sitting.app.press("Escape");
    assert_eq!(status(&mut sitting.app).page, "table");
    sitting.app.press("Escape");
    assert_eq!(status(&mut sitting.app).page, "home");
}

#[test]
fn a_new_deal_flies_onto_the_table_and_a_press_ends_that() {
    let mut app = app();
    app.run(PreferencesCommand::Kind(Kind::Spider));
    app.run(AppCommand::NewGame(None));
    app.advance(Duration::from_millis(120));
    assert_eq!(status(&mut app).page, "table");
    app.advance(Duration::from_millis(700));
    app.settle();
    let moves: Vec<MoveSaid> = app.query_id("suits.moves", json!({})).expect("the window answers");
    app.run(AppCommand::Move(1));
    assert_eq!(status(&mut app).moves, 1, "{moves:?}");
}

/// The rows of the statistics, as games played and won.
fn counted(app: &mut TestApp) -> Vec<(u32, u32)> {
    let rows: Vec<Row> = app.query_id("book.statistics", json!({})).expect("the book answers");
    rows.iter().map(|row| (row.played, row.won)).collect()
}

/// A game that was won can be looked back on and played on from there. It
/// was won once all the same, and the next deal makes no loss of it.
#[test]
fn a_win_counts_once_however_often_its_last_move_is_made() {
    let mut sitting = Sitting::new(samples::TRI_PEAKS, 5);
    let way = way(samples::TRI_PEAKS, 5);
    for &mv in &way {
        sitting.command(mv);
    }
    let last = sitting.mirror.game.history.at();
    for _ in 0..2 {
        sitting.app.settle();
        assert_eq!(counted(&mut sitting.app), [(1, 1)]);
        sitting.app.press("Ctrl+Z");
        let mut before = Game::clone(&sitting.mirror.game);
        before.history.go_to(last - 1);
        sitting.mirror.take(Arc::new(before));
        sitting.command(way[last - 1]);
    }
    sitting.app.press("Ctrl+Z");
    sitting.app.run(AppCommand::GoHome);
    sitting.app.settle();
    let stands = status(&mut sitting.app);
    assert!(stands.under_way.is_empty(), "a game that was won is not under way again: {stands:?}");
    sitting.app.run(AppCommand::NewGame(None));
    sitting.app.settle();
    assert_eq!(counted(&mut sitting.app), [(1, 1)]);
}

/// The clock stands while nobody looks at the window, asleep or not.
#[test]
fn the_clock_stands_while_nobody_looks() {
    let mut app = app();
    app.run(BookCommand::Keep(long_game()));
    app.run(AppCommand::GoOnWith { game: Kind::Klondike, moves: 58 });
    app.window(0).set_focused(true);
    app.settle();
    app.advance(Duration::from_secs(5));
    app.window(0).set_focused(false);
    app.settle();
    let left = status(&mut app).seconds;
    app.advance(Duration::from_secs(30));
    app.settle();
    assert_eq!(status(&mut app).seconds, left);
    app.sleep(Duration::from_secs(60));
    app.settle();
    app.advance(Duration::from_secs(30));
    app.settle();
    assert_eq!(status(&mut app).seconds, left, "waking the computer is no look at the table");
    app.window(0).set_focused(true);
    app.settle();
    app.advance(Duration::from_secs(5));
    app.settle();
    assert!(status(&mut app).seconds > left);
}

/// A deal that is still looked for when the person turns to something else
/// does not come onto the table later.
#[test]
fn a_deal_that_is_found_late_takes_no_table() {
    let mut app = app();
    app.run(BookCommand::Keep(Arc::new(samples::played(samples::PYRAMID, 3, 6))));
    app.run(AppCommand::PlayToday);
    app.run(AppCommand::GoOnWith { game: Kind::Pyramid, moves: 6 });
    app.settle();
    let stands = status(&mut app);
    assert_eq!((stands.page.as_str(), stands.moves), ("table", 6), "{stands:?}");
}

/// The day's deal is found whatever the person chooses meanwhile.
#[test]
fn choices_do_not_stop_the_search_for_the_days_deal() {
    let mut app = app();
    app.run(AppCommand::PlayToday);
    app.run(PreferencesCommand::Draw(crate::rules::Draw::Three));
    app.settle();
    assert_eq!(status(&mut app).page, "table");
}

/// Back at the last moment to win from, the game is no longer lost, and the
/// line of the lost game's plate stays while it is walked.
#[test]
fn going_back_there_takes_the_plate_away() {
    let mut app = app();
    // Nothing can be done at its end, and the search for the moment is short.
    let careless = samples::careless(samples::PYRAMID, 9, 400);
    let moments = careless.history.at() as u32;
    app.run(BookCommand::Keep(Arc::new(careless)));
    app.run(AppCommand::GoOnWith { game: Kind::Pyramid, moves: moments });
    app.settle();
    app.expect(Role::Button, "Keep playing");
    app.run(AppCommand::Moment(moments - 1));
    app.settle();
    app.expect(Role::Button, "Keep playing");
    app.run(AppCommand::GoBackThere { moment: 34 });
    app.settle();
    app.expect_none(Role::Button, "Keep playing");
    assert_eq!(status(&mut app).moves, 34);
}

/// How long a new deal of 104 cards and a drag of the longest run take in a
/// window, frame by frame: `cargo test --release -- --ignored --nocapture`.
#[test]
#[ignore = "measures, and only in a build with --release"]
fn times_of_a_deal_and_of_a_drag() {
    let choice = Choice::Spider { suits: SpiderSuits::One };
    let mut sitting = Sitting::new(choice, 11);
    let way = way(choice, 11);
    let longest = |mv: &Move| if let Move::Carry { count, .. } = mv { *count } else { 0 };
    let at = (0..way.len()).max_by_key(|&at| longest(&way[at])).expect("there is a way");
    for &mv in &way[..at] {
        sitting.command(mv);
    }
    sitting.app.set_reduce_motion(false);
    sitting.app.settle();
    let Move::Carry { from, count, .. } = way[at] else { panic!("no run is moved") };
    let start = sitting.on(Spot { pile: from, count });
    sitting.app.press_at(start);
    sitting.app.drag_to((start.0 + 5.0, start.1));
    let times = sitting.app.frame_times(|app| {
        for step in 0..120 {
            let step = f64::from(step);
            app.drag_to((start.0 + 5.0 + 3.0 * step, start.1 - step));
            app.advance_frames(1);
        }
    });
    println!(
        "a drag of {count} cards: {} frames, {:?}, {} missed",
        times.count(),
        (times.build_median(), times.build_p99()),
        times.missed()
    );
    sitting.app.press("Escape");
    sitting.app.settle();
    sitting.app.run(AppCommand::StartAgain);
    let times = sitting.app.frame_times(|app| app.advance_frames(60));
    println!(
        "a deal of 104 cards: {} frames, {:?}, {} missed",
        times.count(),
        (times.build_median(), times.build_p99()),
        times.missed()
    );
}

/// Cards in the hand with the piles that take them ringed, the way back, and
/// the first start.
#[test]
fn what_is_held_and_the_way_back_and_the_first_start_as_they_look() {
    let mut sitting = Sitting::new(samples::KLONDIKE, 6);
    let way = way(samples::KLONDIKE, 6);
    let runs = |mv: &Move| matches!(mv, Move::Carry { to: Pile::Column(_), count: 2.., .. });
    let at = way.iter().position(runs).expect("a run is moved on the way");
    for &mv in &way[..at] {
        sitting.command(mv);
    }
    let Move::Carry { from, to, count } = way[at] else { panic!("it is a run") };
    let start = sitting.on(Spot { pile: from, count });
    let (places, _) = sitting.places();
    let corner = |spot| places.rect(spot).expect("it is on the table").origin;
    let by = corner(Spot { pile: to, count: 1 }) - corner(Spot { pile: from, count });
    let end = (start.0 + by.x * 0.8, start.1 + by.y * 0.8 + 24.0);
    sitting.app.press_at(start);
    sitting.app.drag_to((start.0 + by.x / 2.0, start.1 + by.y / 2.0));
    sitting.app.drag_to(end);
    sitting.app.snapshot("held");
    sitting.app.release_at(end);
    sitting.played(way[at]);
    sitting.app.press("B");
    sitting.app.settle();
    for _ in 0..9 {
        sitting.app.press_code(KeyCode::ArrowLeft);
    }
    compare(&mut sitting.app, "way-back", plate("The way back"), Variants::DEFAULT);
    drop(sitting);

    let mut app = app();
    app.snapshot_in("first-start", Variants::DEFAULT.as_checksums());
    app.check_accessibility();
}

/// A right press on a card opens what that card can do, wherever the
/// keyboard was, and the strip's button every command of the game.
#[test]
fn the_menus_of_a_card_and_of_the_game_as_they_look() {
    let mut sitting = Sitting::new(samples::KLONDIKE, 6);
    sitting.app.resize(620, 560);
    let way = way(samples::KLONDIKE, 6);
    let lifts = |mv: &Move| matches!(mv, Move::Carry { from: Pile::Column(_), count: 1, .. });
    let next = 40 + way[40..].iter().position(lifts).expect("a card goes on from a column");
    for &mv in &way[..next] {
        sitting.command(mv);
    }
    sitting.app.settle();
    sitting.app.click(Role::PopupButton, "Game");
    sitting.app.settle();
    let menu = Some((Role::Menu, ""));
    compare(&mut sitting.app, "menu", menu, Variants::DEFAULT);
    sitting.app.press("Escape");
    let Move::Carry { from, count, .. } = way[next] else { panic!("it is a card") };
    let at = sitting.on(Spot { pile: from, count });
    sitting.go(Spot { pile: Pile::Stock, count: 1 });
    sitting.app.right_click_at(at);
    sitting.app.settle();
    let menu = Some((Role::Menu, ""));
    compare(&mut sitting.app, "card-menu", menu, Variants::DEFAULT);
    sitting.app.press("Escape");
    sitting.app.settle();
    // On the cloth the menu has nothing that needs a card.
    sitting.app.right_click_at((at.0, 500.0));
    sitting.app.settle();
    sitting.app.expect(Role::MenuItem, "Undo");
    sitting.app.expect_none(Role::MenuItem, "Send it to its best place");
    sitting.app.press("Escape");
    sitting.app.settle();
    sitting.app.right_click_at(at);
    sitting.app.settle();
    sitting.app.click(Role::MenuItem, "Send it to its best place");
    sitting.app.settle();
    let best = sitting.mirror.game.history.table().best_move(from, count);
    sitting.played(best.expect("the card has a place to go to"));
    let table: TableSaid = sitting.app.query_id("suits.table", json!({})).expect("it answers");
    let lies = |pile| words::said(&say::holds(pile, Kind::Klondike));
    let mirror: Vec<String> = sitting.mirror.seen.piles.iter().map(lies).collect();
    assert_eq!(table.piles, mirror);
}
