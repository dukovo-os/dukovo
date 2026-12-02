// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Zenith Zappers on the desktop: what the window's events do to the
//! game, the clock that runs its rules, the records kept after them, the
//! words the screen reader hears and the tree it reads.
//!
//! [`Zappers`] holds the game's [`Play`], the [`Painter`] and the store of
//! the records. Its plain methods take what was heard and say what the
//! window must do ([`Wants`]), so that every flow runs in the tests below
//! with no window; the `game_kit::window::Game` impl at the end only
//! applies those answers to the window. The screen reader's items are
//! numbered by part, so that a press (`Heard::Asked`) finds what it
//! names: the numbers are the constants at the top. When a key or a press
//! does the wrong thing, look at [`Zappers::hear`]; when the reader says
//! the wrong thing, at [`Zappers::describe`] and `said`.

use std::path::Path;
use std::time::{Duration, Instant};

use game_kit::scores::Store;
use game_kit::window::{self, Action, Button, Heard, Item, Role, State, Tree, View, Window};
use window_frame::{Canvas, Rect};

use crate::game::{Game, Speed};
use crate::paint::Painter;
use crate::play::{MenuRow, Play, Request, Screen};
use crate::records::Effects;
use crate::said;
use crate::world::{Power, STEPS_PER_SECOND};

const WINDOW: u32 = 1;
const PLAY: u32 = 2;
const QUIT: u32 = 3;
const STRIP: u32 = 4;
const FIELD: u32 = 5;
const CARD: u32 = 6;
const BEST: u32 = 7;
/// The first row's group; the others follow it.
const GROUP: u32 = 10;
/// The first button of a card; the other follows it.
const CARD_BUTTON: u32 = 20;
/// The first row's first choice.
const RADIO: u32 = 100;
/// The numbers a row's choices take, so that a row's choice has the
/// number `RADIO + ROW_STRIDE * row + choice`. A row has 32 choices at
/// most, and the Start at row has 4.
const ROW_STRIDE: u32 = 32;

/// The rows that have choices, in the order the menu shows them.
const CHOICE_ROWS: [MenuRow; 3] = [MenuRow::StartAt, MenuRow::Speed, MenuRow::Effects];

/// The longest stretch of game time that is run at once. After a longer
/// stall the clock starts again from now, so the game does not race to
/// catch up.
const LONGEST_RUN: Duration = Duration::from_millis(100);

/// What the window must do after something was heard.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Wants {
    /// Whether to draw again.
    pub redraw: bool,
    /// Whether to fill the screen (`Some(true)`) or go back to a window
    /// of the usual size (`Some(false)`).
    pub full_screen: Option<bool>,
    /// Whether to hold the pointer (`Some(true)`) or let it go
    /// (`Some(false)`).
    pub pointer: Option<bool>,
    /// What to tell a screen reader, oldest first, if one listens.
    pub say: Vec<String>,
    /// What to write on standard error.
    pub trouble: Vec<String>,
    /// Whether the program is done.
    pub done: bool,
}

/// Zenith Zappers as a game of the window.
#[derive(Debug)]
pub struct Zappers {
    play: Play,
    painter: Painter,
    store: Store,
    /// When the clock of the rules started, and how many steps it has run
    /// since: the next step is due at `origin` plus that many steps' time.
    origin: Instant,
    steps: u64,
    /// Whether the window server was last asked to hold the pointer.
    held: bool,
    done: bool,
    /// Whether a failure to save was told already: it is told once, not
    /// at each save.
    told_save_failed: bool,
}

impl Zappers {
    /// The game `play`, keeping its records in `store`, at `now`.
    #[must_use]
    pub fn new(play: Play, store: Store, now: Instant) -> Zappers {
        Zappers {
            play,
            painter: Painter::new(),
            store,
            origin: now,
            steps: 0,
            held: false,
            done: false,
            told_save_failed: false,
        }
    }

    /// What the program does when `heard` happens in a window of `view`,
    /// at `now`.
    pub fn hear(&mut self, heard: &Heard, view: &View, now: Instant) -> Wants {
        if !self.play.animating() {
            // The clock waits while nothing runs, so that a game that
            // starts does not find steps owed.
            self.restart(now);
        }
        match heard {
            Heard::Key { key, down: true } => self.play.key_down(*key),
            Heard::Key { key, down: false } => self.play.key_up(*key),
            Heard::Keyboard(false) | Heard::Gone => self.play.keyboard_lost(),
            Heard::Minimized(true) => self.play.minimized(),
            Heard::Mouse { by } => self.play.pointer_motion(by.0 as f32, by.1 as f32),
            Heard::Button { button: Button::LEFT, at, down: true } => {
                self.play.pointer_pressed(at.0 as f32, at.1 as f32);
            }
            Heard::Button { button: Button::LEFT, down: false, .. } => {
                self.play.pointer_released();
            }
            Heard::Held(held) => {
                self.held = *held;
                if !held && self.play.holds_pointer() {
                    self.play.keyboard_lost();
                }
            }
            Heard::Changed => {
                self.play.resize(view.units.0 as f32, view.units.1 as f32);
            }
            Heard::Back => self.painter.forget(),
            Heard::Close | Heard::Lost => self.play.close(),
            Heard::Asked { node, action: Action::Press } => self.press(*node),
            _ => {}
        }
        self.settle(view, matches!(heard, Heard::Back | Heard::Changed))
    }

    /// Does what pressing the item numbered `node` does, as the key or
    /// click that matches it.
    fn press(&mut self, node: u32) {
        if self.play.screen() == Screen::Menu {
            match node {
                PLAY => self.play.pick(MenuRow::Play, 0),
                QUIT => self.play.pick(MenuRow::Quit, 0),
                RADIO.. => self.press_choice(node - RADIO),
                _ => {}
            }
        } else if let Some(index) = node.checked_sub(CARD_BUTTON) {
            self.play.press_card_button(index as usize);
        }
    }

    /// Chooses the choice a radio's number says, if the menu has it.
    fn press_choice(&mut self, offset: u32) {
        let (row, index) = ((offset / ROW_STRIDE) as usize, (offset % ROW_STRIDE) as usize);
        if let Some(&row) = CHOICE_ROWS.get(row) {
            self.play.pick(row, index);
        }
    }

    /// Answers what the game asked for after something happened: the
    /// requests it queued, whether the pointer should be held and whether
    /// to draw again. `everything` says the view changed, which draws
    /// again whatever the game thinks.
    fn settle(&mut self, view: &View, everything: bool) -> Wants {
        let mut wants = Wants::default();
        let mut save = false;
        for request in self.play.take_requests() {
            match request {
                Request::Quit => self.done = true,
                Request::ToggleFullScreen => wants.full_screen = Some(!view.full),
                Request::SaveRecords => save = true,
                Request::Say(words) => wants.say.push(words),
            }
        }
        if save {
            wants.trouble.extend(self.save());
        }
        let hold = self.play.holds_pointer();
        if hold != self.held {
            self.held = hold;
            wants.pointer = Some(hold);
        }
        wants.redraw = self.play.take_redraw() || everything;
        wants.done = self.done;
        wants
    }

    /// Saves the records, merging in what another copy saved. Returns what
    /// to say on standard error: a file that could not be read and was set
    /// aside, or a save that failed (said once).
    fn save(&mut self) -> Option<String> {
        match self.store.save(self.play.records_mut()) {
            Ok(None) => None,
            Ok(Some(path)) => Some(set_aside_words(&path)),
            Err(error) if !self.told_save_failed => {
                self.told_save_failed = true;
                Some(format!("zappers: the scores could not be saved: {error}"))
            }
            Err(_) => None,
        }
    }

    /// When the next step of the rules is due, while a game runs.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        self.play.animating().then(|| self.step_time(self.steps))
    }

    /// Starts the clock again at `now`.
    fn restart(&mut self, now: Instant) {
        self.origin = now;
        self.steps = 0;
    }

    /// The time the step numbered `steps` since the clock started is due.
    fn step_time(&self, steps: u64) -> Instant {
        let nanos = steps * 1_000_000_000 / u64::from(STEPS_PER_SECOND);
        self.origin + Duration::from_nanos(nanos)
    }

    /// Runs the steps due by `now`, at most a tenth of a second's worth.
    pub fn advance(&mut self, view: &View, now: Instant) -> Wants {
        if now > self.step_time(self.steps) + LONGEST_RUN {
            self.restart(now);
        }
        while self.play.animating() && self.step_time(self.steps) <= now {
            self.play.tick();
            self.steps += 1;
        }
        self.settle(view, false)
    }

    /// Whether something on the screen moves.
    #[must_use]
    pub fn animating(&self) -> bool {
        self.play.animating()
    }

    /// How far, from 0 to 1, the moving things are between the last step
    /// and the next at `now`.
    fn fraction(&self, now: Instant) -> f32 {
        if !self.play.animating() || self.steps == 0 {
            return 1.0;
        }
        let last = self.step_time(self.steps - 1);
        let step = self.step_time(self.steps).duration_since(last);
        (now.saturating_duration_since(last).as_secs_f32() / step.as_secs_f32()).clamp(0.0, 1.0)
    }

    /// Whether the program has quit.
    #[must_use]
    pub const fn quit(&self) -> bool {
        self.done
    }

    /// What the window holds, for a screen reader.
    #[must_use]
    pub fn describe(&self) -> Tree {
        if self.play.screen() == Screen::Menu { self.menu_tree() } else { self.game_tree() }
    }

    fn menu_tree(&self) -> Tree {
        let play = &self.play;
        let menu = play.menu();
        let starts = play.starts();
        let mut root = Item::new(WINDOW, Role::Window, "Zenith Zappers");
        let mut focus = None;
        for (at, row) in (0u32..).zip(CHOICE_ROWS) {
            let (label, value, names, selected) = match row {
                MenuRow::Speed => {
                    let place = Speed::ALL.iter().position(|&speed| speed == menu.speed);
                    (
                        "Speed",
                        said::speed_row(menu.speed),
                        Speed::ALL
                            .iter()
                            .map(|speed| speed.name().to_owned())
                            .collect::<Vec<String>>(),
                        place.unwrap_or(1),
                    )
                }
                MenuRow::Effects => {
                    let place = Effects::ALL.iter().position(|&effects| effects == menu.effects);
                    (
                        "Effects",
                        said::effects_row(menu.effects),
                        Effects::ALL
                            .iter()
                            .map(|effects| effects.name().to_owned())
                            .collect::<Vec<String>>(),
                        place.unwrap_or(0),
                    )
                }
                _ => {
                    let place = starts.iter().position(|&stage| stage == menu.start_stage);
                    let place = place.unwrap_or(0);
                    (
                        "Start at",
                        said::start_row(place + 1, menu.start_stage, starts.len()),
                        starts
                            .iter()
                            .map(|&stage| said::stage_label(stage))
                            .collect::<Vec<String>>(),
                        place,
                    )
                }
            };
            let mut group = Item::new(GROUP + at, Role::Group, label).value(&value);
            for (index, name) in (0u32..).zip(&names) {
                let id = RADIO + ROW_STRIDE * at + index;
                let mut radio = Item::new(id, Role::Radio, name);
                if index as usize == selected {
                    radio = radio.state(State::Checked);
                    if menu.focus == row {
                        focus = Some(id);
                    }
                }
                group = group.with(radio);
            }
            root = root.with(group);
        }
        let best = play.records().best(menu.speed);
        root = root
            .with(Item::new(
                BEST,
                Role::Status,
                &said::best_line(menu.speed, best.score, best.stage),
            ))
            .with(Item::new(PLAY, Role::Button, "Play"))
            .with(Item::new(QUIT, Role::Button, "Quit"));
        let focus = match menu.focus {
            MenuRow::Play => Some(PLAY),
            MenuRow::Quit => Some(QUIT),
            _ => focus,
        };
        Tree { root, focus }
    }

    fn game_tree(&self) -> Tree {
        let play = &self.play;
        let mut root = Item::new(WINDOW, Role::Window, "Zenith Zappers");
        if let Some(game) = play.game() {
            let value = match game.boss() {
                Some(boss) => format!(
                    "{}, {} percent of its strength left",
                    boss.kind().name(),
                    u64::from(boss.left()) * 100 / u64::from(boss.total().max(1))
                ),
                None => {
                    let left = game.drones_left();
                    format!(
                        "{}, {left} {} left",
                        said::stage_name(game.stage(), game.stage_name()),
                        if left == 1 { "drone" } else { "drones" }
                    )
                }
            };
            root = root
                .with(Item::new(STRIP, Role::Status, "Status").value(&strip_words(game)))
                .with(Item::new(FIELD, Role::Image, "Field").value(&value));
        }
        let mut focus = Some(FIELD);
        if let Some(card) = play.card() {
            let mut words = vec![card.subtitle.clone()];
            words.extend(card.big.clone());
            for line in &card.lines {
                words.extend(line.iter().map(|(label, said)| format!("{label} {said}")));
            }
            if card.badge {
                words.push("New best".to_owned());
            }
            words.retain(|part| !part.is_empty());
            let mut alert = Item::new(CARD, Role::Alert, &card.title).value(&words.join(". "));
            for (index, label) in (0u32..).zip(card.buttons) {
                alert = alert.with(Item::new(CARD_BUTTON + index, Role::Button, label));
            }
            if !card.buttons.is_empty() {
                // `card_focus` is 0 or 1, so the cast is exact.
                focus = Some(CARD_BUTTON + play.card_focus() as u32);
            }
            root = root.with(alert);
        }
        Tree { root, focus }
    }

    /// Draws what changed since the last frame, at `now`, and returns the
    /// rectangles it changed.
    fn paint(&mut self, canvas: &mut Canvas<'_>, view: &View, now: Instant) -> Vec<Rect> {
        if view.whole {
            self.painter.forget();
        }
        let fraction = self.fraction(now);
        self.painter.paint(
            &self.play,
            canvas,
            &*view.letters,
            view.scheme,
            view.scale.per_unit(),
            fraction,
        )
    }
}

/// What standard error says of a records file that could not be read and
/// was kept at `path`.
#[must_use]
pub fn set_aside_words(path: &Path) -> String {
    format!("zappers: the scores file could not be read; it is kept as {}", path.display())
}

/// The status strip as the reader says it: "Score 1,230, Stage 7, Spires,
/// 3 lives, Twin shot 12 seconds left".
fn strip_words(game: &Game) -> String {
    let place = match game.boss() {
        Some(boss) => boss.kind().name().to_owned(),
        None => said::stage_name(game.stage(), game.stage_name()),
    };
    let effects: Vec<(&str, u32)> = [Power::Twin, Power::Fan, Power::Rapid]
        .into_iter()
        .filter_map(|power| game.timer(power).map(|timer| (power.name(), timer.left)))
        .collect();
    words_of(game.score(), &place, game.lives(), &effects)
}

/// The strip's words for a score, where the game is, lives and the steps
/// left of each timed effect.
fn words_of(score: u32, place: &str, lives: u32, effects: &[(&str, u32)]) -> String {
    let mut parts = vec![
        format!("Score {}", said::grouped(score)),
        place.to_owned(),
        format!("{lives} {}", if lives == 1 { "life" } else { "lives" }),
    ];
    for (name, left) in effects {
        parts.push(format!("{name} {} seconds left", left.div_ceil(STEPS_PER_SECOND)));
    }
    parts.join(", ")
}

impl Zappers {
    /// Does what the window must do after something happened.
    fn apply(wants: &Wants, window: &mut Window) {
        if let Some(full) = wants.full_screen {
            window.full_screen(full);
        }
        match wants.pointer {
            Some(true) => window.hold_pointer(),
            Some(false) => window.release_pointer(),
            None => {}
        }
        for trouble in &wants.trouble {
            eprintln!("{trouble}");
        }
        if window.listens() {
            for words in &wants.say {
                window.say(words, false);
            }
        }
        if wants.redraw {
            window.redraw();
        }
    }
}

impl window::Game for Zappers {
    fn heard(&mut self, heard: Heard, window: &mut Window) {
        let wants = self.hear(&heard, window.view(), Instant::now());
        Zappers::apply(&wants, window);
    }

    fn due(&self) -> Option<Instant> {
        Zappers::due(self)
    }

    fn run_due(&mut self, now: Instant, window: &mut Window) {
        let wants = self.advance(window.view(), now);
        Zappers::apply(&wants, window);
    }

    fn animating(&self) -> bool {
        Zappers::animating(self)
    }

    fn paint(&mut self, canvas: &mut Canvas<'_>, view: &View) -> Vec<Rect> {
        Zappers::paint(self, canvas, view, Instant::now())
    }

    fn describe(&self) -> Tree {
        Zappers::describe(self)
    }

    fn done(&self) -> bool {
        self.quit()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::rc::Rc;

    use game_kit::keys::Key;
    use game_kit::random::Random;
    use game_kit::window::{Scale, Scheme};
    use window_frame::letters::Fixed;

    use super::*;
    use crate::game::CARD_STEPS;
    use crate::records::{self, Records};
    use crate::world::{MOST_STEP, UNIT};

    fn view() -> View {
        View {
            scale: Scale::ONE,
            pixels: (468, 680),
            units: (468, 680),
            scheme: Scheme::Dark,
            full: false,
            whole: false,
            letters: Rc::new(Fixed::new()),
        }
    }

    /// A folder of the test's own to keep records in.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("zappers-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn zappers_in(folder: &Path, records: Records) -> Zappers {
        let play = Play::new(records, Random::seeded(5), (468.0, 680.0));
        Zappers::new(play, Store::at(folder, records::FILE_NAME), Instant::now())
    }

    fn fresh(name: &str) -> Zappers {
        zappers_in(&folder(name), Records::default())
    }

    fn hear(zappers: &mut Zappers, heard: &Heard) -> Wants {
        zappers.hear(heard, &view(), Instant::now())
    }

    fn key(zappers: &mut Zappers, key: Key) -> Wants {
        hear(zappers, &Heard::Key { key, down: true })
    }

    fn asked(zappers: &mut Zappers, node: u32) -> Wants {
        hear(zappers, &Heard::Asked { node, action: Action::Press })
    }

    /// Starts a game and goes through the stage's card.
    fn in_play(name: &str) -> Zappers {
        let mut zappers = fresh(name);
        key(&mut zappers, Key::ENTER);
        let start = Instant::now();
        zappers.advance(&view(), start);
        let mut now = zappers.due().unwrap();
        while zappers.play.screen() == Screen::Card {
            zappers.advance(&view(), now);
            now = zappers.due().unwrap();
        }
        zappers
    }

    fn ids(item: &Item, found: &mut Vec<u32>) {
        found.push(item.id);
        for within in &item.items {
            ids(within, found);
        }
    }

    fn assert_unique(zappers: &Zappers, what: &str) {
        let mut found = Vec::new();
        ids(&zappers.describe().root, &mut found);
        let count = found.len();
        found.sort_unstable();
        found.dedup();
        assert_eq!(found.len(), count, "{what}: every number names one item");
    }

    fn find(item: &Item, id: u32) -> Option<&Item> {
        if item.id == id {
            return Some(item);
        }
        item.items.iter().find_map(|within| find(within, id))
    }

    fn named<'a>(zappers: &Zappers, id: u32, tree: &'a Tree) -> &'a Item {
        find(&tree.root, id)
            .unwrap_or_else(|| panic!("no item {id} in {:?}", zappers.play.screen()))
    }

    /// Steers until the screen is `screen`, with a bound.
    fn run_until(zappers: &mut Zappers, screen: Screen) {
        let mut now = Instant::now();
        for _ in 0..400_000_u32 {
            if zappers.play.screen() == screen {
                return;
            }
            zappers.play.steer_for_test();
            now += Duration::from_millis(5);
            zappers.advance(&view(), now);
        }
        panic!("the screen never became {screen:?}");
    }

    #[test]
    fn keys_go_to_the_game_down_and_up() {
        let mut zappers = fresh("keys");
        hear(&mut zappers, &Heard::Key { key: Key::ENTER, down: false });
        assert_eq!(zappers.play.screen(), Screen::Menu, "a key coming up chooses nothing");
        let wants = key(&mut zappers, Key::ENTER);
        assert!(wants.redraw);
        assert_eq!(zappers.play.screen(), Screen::Card);
        key(&mut zappers, Key::RIGHT);
        let before = zappers.play.game().unwrap().world().ship.x;
        let now = Instant::now();
        zappers.advance(&view(), now + Duration::from_millis(40));
        let moved = zappers.play.game().unwrap().world().ship.x;
        assert!(moved > before, "a held key moves the ship");
        hear(&mut zappers, &Heard::Key { key: Key::RIGHT, down: false });
    }

    #[test]
    fn f11_asks_for_full_screen_and_back() {
        let mut zappers = fresh("f11");
        assert_eq!(key(&mut zappers, Key::F11).full_screen, Some(true));
        let mut full = view();
        full.full = true;
        let heard = Heard::Key { key: Key::F11, down: true };
        assert_eq!(zappers.hear(&heard, &full, Instant::now()).full_screen, Some(false));
    }

    #[test]
    fn quitting_from_the_menu_saves_and_ends_the_program() {
        let folder = folder("quit");
        let mut zappers = zappers_in(&folder, Records::default());
        let wants = asked(&mut zappers, QUIT);
        assert!(wants.done && zappers.quit());
        assert!(folder.join(records::FILE_NAME).exists(), "the records were saved");
    }

    #[test]
    fn closing_or_losing_the_server_saves_the_score_and_ends_the_program() {
        for heard in [Heard::Close, Heard::Lost] {
            let folder = folder("close");
            let mut zappers = zappers_in(&folder, Records::default());
            key(&mut zappers, Key::ENTER);
            let wants = hear(&mut zappers, &heard);
            assert!(wants.done, "{heard:?}");
            assert!(folder.join(records::FILE_NAME).exists());
        }
    }

    #[test]
    fn a_save_that_fails_is_told_once() {
        let folder = folder("fails");
        let mut zappers = zappers_in(&folder, Records::default());
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::write(&folder, "a file where the folder was").unwrap();
        let first = key(&mut zappers, Key::ENTER);
        assert_eq!(first.trouble.len(), 1, "{:?}", first.trouble);
        assert!(first.trouble[0].starts_with("zappers: the scores could not be saved"));
        let second = key(&mut zappers, Key::P);
        let third = key(&mut zappers, Key::P);
        assert!(second.trouble.is_empty() && third.trouble.is_empty());
        std::fs::remove_file(&folder).unwrap();
    }

    #[test]
    fn losing_the_keyboard_the_window_or_the_server_pauses() {
        for lost in [Heard::Keyboard(false), Heard::Minimized(true), Heard::Gone] {
            let mut zappers = in_play("pause");
            let wants = hear(&mut zappers, &lost);
            assert!(wants.redraw, "{lost:?}");
            assert_eq!(zappers.play.screen(), Screen::Paused, "{lost:?}");
            assert_eq!(wants.say, vec!["Paused".to_owned()]);
        }
        let mut zappers = in_play("focus");
        assert_eq!(hear(&mut zappers, &Heard::Keyboard(true)), Wants::default());
        assert_eq!(zappers.play.screen(), Screen::Playing);
    }

    #[test]
    fn the_pointer_is_held_while_the_stage_is_in_play_and_let_go_after() {
        let mut zappers = fresh("hold");
        assert_eq!(key(&mut zappers, Key::ENTER).pointer, None, "the card holds no pointer");
        let mut now = zappers.due().unwrap();
        let mut told = None;
        for _ in 0..(CARD_STEPS + 10) {
            let wants = zappers.advance(&view(), now);
            told = told.or(wants.pointer);
            now = zappers.due().unwrap();
        }
        assert_eq!(told, Some(true), "held as the card ends");
        assert_eq!(key(&mut zappers, Key::P).pointer, Some(false));
        assert_eq!(key(&mut zappers, Key::P).pointer, Some(true));
        assert_eq!(hear(&mut zappers, &Heard::Moved { at: (10.0, 10.0) }).pointer, None);
    }

    #[test]
    fn the_person_taking_the_pointer_away_pauses_a_stage_in_play_only() {
        let mut zappers = in_play("away");
        let wants = hear(&mut zappers, &Heard::Held(false));
        assert_eq!(zappers.play.screen(), Screen::Paused);
        assert_eq!(wants.pointer, None, "the window server let go already");
        let mut waiting = fresh("waiting");
        key(&mut waiting, Key::ENTER);
        hear(&mut waiting, &Heard::Held(false));
        assert_eq!(waiting.play.screen(), Screen::Card, "a card holds no pointer");
    }

    #[test]
    fn the_mouse_moves_the_ship_and_its_button_fires() {
        let mut zappers = in_play("mouse");
        let start = zappers.play.game().unwrap().world().ship.x;
        hear(&mut zappers, &Heard::Mouse { by: (40.0, 0.0) });
        let mut now = zappers.due().unwrap();
        for _ in 0..60 {
            zappers.advance(&view(), now);
            now = zappers.due().unwrap();
        }
        assert!(zappers.play.game().unwrap().world().ship.x > start);
        let click = Heard::Button { button: Button::LEFT, at: (100.0, 100.0), down: true };
        hear(&mut zappers, &click);
        for _ in 0..100 {
            zappers.advance(&view(), now);
            now = zappers.due().unwrap();
        }
        assert!(!zappers.play.game().unwrap().world().bolts.is_empty(), "the button fires");
        let up = Heard::Button { button: Button::LEFT, at: (100.0, 100.0), down: false };
        hear(&mut zappers, &up);
        for _ in 0..600 {
            zappers.advance(&view(), now);
            now = zappers.due().unwrap();
        }
        assert!(zappers.play.game().unwrap().world().bolts.is_empty(), "letting go stops it");
    }

    #[test]
    fn a_quick_flick_of_the_mouse_never_moves_the_ship_more_than_the_most_a_step() {
        let mut zappers = in_play("flick");
        hear(&mut zappers, &Heard::Mouse { by: (3_000.0, 0.0) });
        let mut now = zappers.due().unwrap();
        let mut last = zappers.play.game().unwrap().world().ship.x;
        let mut ran = 0;
        for _ in 0..400 {
            zappers.advance(&view(), now);
            let x = zappers.play.game().unwrap().world().ship.x;
            assert!((x - last).abs() <= MOST_STEP);
            ran += i32::from(x != last);
            last = x;
            now = zappers.due().unwrap();
        }
        assert!(ran > 8);
        assert!(last > 300 * UNIT);
    }

    #[test]
    fn a_new_size_is_told_to_the_game_and_everything_is_drawn() {
        let mut zappers = fresh("size");
        let mut small = view();
        small.units = (315, 468);
        let wants = zappers.hear(&Heard::Changed, &small, Instant::now());
        assert!(wants.redraw);
        assert_eq!(zappers.play.window(), (315.0, 468.0));
        assert!(hear(&mut zappers, &Heard::Back).redraw);
    }

    #[test]
    fn the_rules_run_240_steps_a_second_whatever_the_frame_rate() {
        let mut zappers = in_play("clock");
        zappers.restart(Instant::now());
        zappers.play.take_requests();
        let start = zappers.due().unwrap();
        for frame in 1..=60u32 {
            zappers.advance(&view(), start + Duration::from_millis(u64::from(frame) * 1000 / 60));
        }
        assert_eq!(zappers.steps, 241, "a second is 240 steps, and the one due at its start");
        assert!(zappers.due().unwrap() > start + Duration::from_secs(1));
    }

    #[test]
    fn a_faster_screen_runs_the_same_steps() {
        let steps = |frames: u32| {
            let mut zappers = in_play("rate");
            zappers.restart(Instant::now());
            let start = zappers.due().unwrap();
            for frame in 1..=frames {
                let at =
                    start + Duration::from_micros(u64::from(frame) * 1_000_000 / u64::from(frames));
                zappers.advance(&view(), at);
            }
            zappers.steps
        };
        assert_eq!(steps(60), steps(144));
    }

    #[test]
    fn after_a_stall_the_clock_starts_again_and_the_game_does_not_race() {
        let mut zappers = in_play("stall");
        zappers.restart(Instant::now());
        let start = zappers.due().unwrap();
        zappers.advance(&view(), start + Duration::from_secs(30));
        assert!(zappers.steps <= 1, "{} steps ran", zappers.steps);
        let at = zappers.due().unwrap();
        assert!(at > start + Duration::from_secs(29));
    }

    #[test]
    fn a_run_of_a_tenth_of_a_second_stays_whole() {
        let mut zappers = in_play("tenth");
        zappers.restart(Instant::now());
        let start = zappers.due().unwrap();
        zappers.advance(&view(), start + Duration::from_millis(99));
        assert!((23..=24).contains(&zappers.steps), "{}", zappers.steps);
    }

    #[test]
    fn nothing_is_due_when_nothing_moves() {
        let mut zappers = fresh("idle");
        assert_eq!(zappers.due(), None);
        assert!(!zappers.animating());
        key(&mut zappers, Key::ENTER);
        assert!(zappers.animating());
        assert!(zappers.due().is_some());
        key(&mut zappers, Key::P);
        assert_eq!(zappers.due(), None);
    }

    #[test]
    fn a_game_that_starts_after_a_long_menu_finds_no_steps_owed() {
        let mut zappers = fresh("owed");
        let later = Instant::now() + Duration::from_secs(600);
        zappers.hear(&Heard::Key { key: Key::ENTER, down: true }, &view(), later);
        assert_eq!(zappers.due(), Some(later));
    }

    #[test]
    fn moving_things_are_drawn_between_the_last_step_and_the_next() {
        let mut zappers = in_play("fraction");
        zappers.restart(Instant::now());
        let start = zappers.due().unwrap();
        zappers.advance(&view(), start + Duration::from_millis(100));
        let step = Duration::from_nanos(1_000_000_000 / u64::from(STEPS_PER_SECOND));
        let last = zappers.step_time(zappers.steps - 1);
        assert_eq!(zappers.fraction(last), 0.0);
        assert!((zappers.fraction(last + step / 2) - 0.5).abs() < 0.01);
        assert_eq!(zappers.fraction(last + step * 3), 1.0);
        assert_eq!(fresh("still").fraction(Instant::now()), 1.0);
    }

    #[test]
    fn a_frame_is_painted_and_its_rectangles_told() {
        let mut zappers = in_play("paint");
        let mut pixels = vec![0; 468 * 680 * 4];
        let mut canvas = Canvas::over(Rect::new(0, 0, 468, 680), &mut pixels);
        let first = zappers.paint(&mut canvas, &view(), Instant::now());
        assert_eq!(first, vec![Rect::new(0, 0, 468, 680)]);
        let second = zappers.paint(&mut canvas, &view(), Instant::now());
        assert_ne!(second, first);
        let mut whole = view();
        whole.whole = true;
        assert_eq!(zappers.paint(&mut canvas, &whole, Instant::now()), first);
    }

    #[test]
    fn the_menus_tree_has_a_group_of_radio_buttons_for_each_row() {
        let zappers = fresh("tree");
        let tree = zappers.describe();
        assert_eq!(tree.root.role, Role::Window);
        let speed = named(&zappers, GROUP + 1, &tree);
        assert_eq!(speed.role, Role::Group);
        assert_eq!(speed.name, "Speed");
        assert_eq!(speed.value.as_str(), "Speed, Normal, 2 of 3");
        assert_eq!(speed.items.len(), 3);
        let normal = named(&zappers, RADIO + ROW_STRIDE + 1, &tree);
        assert_eq!((normal.name.as_str(), normal.role), ("Normal", Role::Radio));
        assert!(normal.states.contains(&State::Checked));
        assert!(!named(&zappers, RADIO + ROW_STRIDE, &tree).states.contains(&State::Checked));
        let effects = named(&zappers, GROUP + 2, &tree);
        assert_eq!(effects.value.as_str(), "Effects, Full, 1 of 2");
        let start = named(&zappers, GROUP, &tree);
        assert_eq!(start.value.as_str(), "Start at, Stage 1, 1 of 1");
        assert_eq!(named(&zappers, PLAY, &tree).role, Role::Button);
        assert_eq!(named(&zappers, QUIT, &tree).role, Role::Button);
        let best = named(&zappers, BEST, &tree);
        assert_eq!(best.role, Role::Status);
        assert_eq!(best.name, "Best at Normal 0, furthest stage 1");
        assert_eq!(tree.focus, Some(RADIO + ROW_STRIDE + 1), "the keyboard is on Speed");
        assert_unique(&zappers, "the menu");
    }

    #[test]
    fn the_start_at_row_has_a_radio_for_each_stage_offered() {
        let mut records = Records::default();
        records.note_stage(crate::game::Speed::Normal, 12);
        let zappers = zappers_in(&folder("offered"), records);
        let tree = zappers.describe();
        let group = named(&zappers, GROUP, &tree);
        let labels: Vec<&str> = group.items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(labels, ["Stage 1", "Stage 6", "Stage 11"]);
        assert_eq!(group.value.as_str(), "Start at, Stage 1, 1 of 3");
    }

    #[test]
    fn the_menus_focus_follows_the_row_with_the_keyboard() {
        let mut zappers = fresh("focus-row");
        key(&mut zappers, Key::DOWN);
        key(&mut zappers, Key::DOWN);
        assert_eq!(zappers.describe().tree_focus(), Some(PLAY));
        key(&mut zappers, Key::DOWN);
        assert_eq!(zappers.describe().tree_focus(), Some(QUIT));
        key(&mut zappers, Key::DOWN);
        key(&mut zappers, Key::DOWN);
        assert_eq!(zappers.describe().tree_focus(), Some(RADIO + ROW_STRIDE + 1));
    }

    trait Focused {
        fn tree_focus(&self) -> Option<u32>;
    }

    impl Focused for Tree {
        fn tree_focus(&self) -> Option<u32> {
            self.focus
        }
    }

    #[test]
    fn asking_to_press_a_radio_button_chooses_it_as_a_click_does() {
        let mut zappers = fresh("press-radio");
        let wants = asked(&mut zappers, RADIO + ROW_STRIDE);
        assert!(wants.redraw);
        assert_eq!(zappers.play.menu().speed, crate::game::Speed::Relaxed);
        asked(&mut zappers, RADIO + 2 * ROW_STRIDE + 1);
        assert_eq!(zappers.play.menu().effects, Effects::Calm);
        asked(&mut zappers, RADIO + 7);
        assert_eq!(zappers.play.menu().start_stage, 1, "no such stage is offered");
        asked(&mut zappers, RADIO + 3 * ROW_STRIDE);
        assert_eq!(zappers.play.menu().speed, crate::game::Speed::Relaxed, "no such row");
        assert_eq!(zappers.play.screen(), Screen::Menu);
    }

    #[test]
    fn asking_to_press_play_starts_a_game_and_says_the_stage() {
        let mut zappers = fresh("press-play");
        let wants = asked(&mut zappers, PLAY);
        assert_eq!(zappers.play.screen(), Screen::Card);
        assert_eq!(wants.say, vec!["Stage 1, First Light".to_owned()]);
        assert_unique(&zappers, "the stage's card");
        let tree = zappers.describe();
        let card = named(&zappers, CARD, &tree);
        assert_eq!(card.role, Role::Alert);
        assert_eq!(card.name, "Stage 1");
        assert!(card.items.is_empty(), "the stage's card has no buttons");
        assert_eq!(tree.focus, Some(FIELD));
    }

    #[test]
    fn the_games_tree_has_the_strip_and_the_field_and_says_what_is_left() {
        let zappers = in_play("game-tree");
        let tree = zappers.describe();
        let strip = named(&zappers, STRIP, &tree);
        assert_eq!(strip.role, Role::Status);
        assert_eq!(strip.value.as_str(), ("Score 0, Stage 1, First Light, 3 lives"));
        let field = named(&zappers, FIELD, &tree);
        assert_eq!(field.role, Role::Image);
        assert_eq!(field.value.as_str(), "Stage 1, First Light, 10 drones left");
        assert!(find(&tree.root, CARD).is_none());
        assert_eq!(tree.focus, Some(FIELD));
        assert_unique(&zappers, "play");
    }

    #[test]
    fn a_boss_stage_says_its_strength_in_the_field_and_its_name_in_the_strip() {
        let mut zappers = fresh("boss-tree");
        zappers.play.show_for_test(Game::new(crate::game::Speed::Normal, 5, Random::seeded(1)));
        let tree = zappers.describe();
        assert_eq!(
            named(&zappers, FIELD, &tree).value.as_str(),
            ("The Lantern, 100 percent of its strength left")
        );
        assert_eq!(named(&zappers, STRIP, &tree).value.as_str(), ("Score 0, The Lantern, 3 lives"));
    }

    #[test]
    fn the_strip_says_the_timed_effects_and_their_seconds() {
        assert_eq!(
            words_of(1_230, "Stage 7, Spires", 3, &[("Twin shot", 2_400), ("Rapid fire", 1)]),
            "Score 1,230, Stage 7, Spires, 3 lives, Twin shot 10 seconds left, Rapid fire 1 seconds left"
        );
        assert_eq!(
            words_of(0, "Stage 1, First Light", 1, &[]),
            "Score 0, Stage 1, First Light, 1 life"
        );
    }

    #[test]
    fn the_paused_card_is_an_alert_with_its_buttons_and_the_focus_on_one() {
        let mut zappers = in_play("paused-tree");
        key(&mut zappers, Key::P);
        let tree = zappers.describe();
        let card = named(&zappers, CARD, &tree);
        assert_eq!(card.role, Role::Alert);
        assert_eq!(card.name, "Paused");
        assert_eq!(card.value.as_str(), "Stage 1, First Light");
        assert_eq!(named(&zappers, CARD_BUTTON, &tree).name, "Go on");
        assert_eq!(named(&zappers, CARD_BUTTON + 1, &tree).name, "Menu");
        assert_eq!(tree.focus, Some(CARD_BUTTON));
        key(&mut zappers, Key::TAB);
        assert_eq!(zappers.describe().focus, Some(CARD_BUTTON + 1));
        assert_unique(&zappers, "the paused card");
    }

    #[test]
    fn asking_to_press_the_cards_buttons_does_what_the_keys_do() {
        let mut zappers = in_play("press-card");
        key(&mut zappers, Key::P);
        asked(&mut zappers, CARD_BUTTON);
        assert_eq!(zappers.play.screen(), Screen::Playing);
        key(&mut zappers, Key::P);
        asked(&mut zappers, CARD_BUTTON + 1);
        assert_eq!(zappers.play.screen(), Screen::Menu);
        assert!(zappers.play.game().is_none());
        assert_unique(&zappers, "the menu again");
        // A press of the menu's numbers on a card does nothing.
        let mut other = in_play("press-menu-number");
        asked(&mut other, PLAY);
        assert_eq!(other.play.screen(), Screen::Playing);
    }

    #[test]
    fn the_cleared_card_says_the_bonus_and_the_next_stage_button() {
        let mut zappers = fresh("cleared");
        key(&mut zappers, Key::ENTER);
        run_until(&mut zappers, Screen::Cleared);
        let tree = zappers.describe();
        let card = named(&zappers, CARD, &tree);
        assert_eq!(card.name, "Stage 1 cleared");
        let words = card.value.clone();
        assert!(words.contains("Accuracy") && words.contains("Score"), "{words}");
        assert_eq!(named(&zappers, CARD_BUTTON, &tree).name, "Next stage");
        assert_unique(&zappers, "the cleared card");
        let wants = asked(&mut zappers, CARD_BUTTON);
        assert_eq!(zappers.play.screen(), Screen::Card);
        assert_eq!(wants.say, vec!["Stage 2, Wings".to_owned()]);
    }

    #[test]
    fn the_game_over_card_says_the_score_and_a_new_best() {
        let mut zappers = fresh("over");
        key(&mut zappers, Key::ENTER);
        let mut now = Instant::now();
        for _ in 0..900_000_u32 {
            if zappers.play.screen() == Screen::Over {
                break;
            }
            hear(&mut zappers, &Heard::Key { key: Key::LEFT, down: true });
            now += Duration::from_millis(5);
            zappers.advance(&view(), now);
        }
        assert_eq!(zappers.play.screen(), Screen::Over);
        let tree = zappers.describe();
        let card = named(&zappers, CARD, &tree);
        assert_eq!(card.name, "Game over");
        assert_eq!(named(&zappers, CARD_BUTTON, &tree).name, "Play again");
        assert_unique(&zappers, "the game over card");
        assert!(zappers.play.take_requests().is_empty(), "the glue already took them");
    }

    #[test]
    fn a_stage_that_ends_saves_the_records() {
        let folder = folder("saves");
        let mut zappers = zappers_in(&folder, Records::default());
        key(&mut zappers, Key::ENTER);
        assert!(folder.join(records::FILE_NAME).exists(), "a start saves the choices");
        std::fs::remove_file(folder.join(records::FILE_NAME)).unwrap();
        run_until(&mut zappers, Screen::Cleared);
        assert!(folder.join(records::FILE_NAME).exists(), "a stage cleared saves the score");
        let loaded = Store::at(&folder, records::FILE_NAME).load::<Records>().unwrap();
        assert!(loaded.records.best(crate::game::Speed::Normal).score > 0);
    }

    #[test]
    fn a_damaged_file_is_told_with_where_it_is_kept() {
        let words = set_aside_words(Path::new("/home/x/scores.json.bad"));
        assert_eq!(
            words,
            "zappers: the scores file could not be read; it is kept as /home/x/scores.json.bad"
        );
    }

    #[test]
    fn the_numbers_of_the_trees_never_collide_across_every_screen() {
        let mut zappers = fresh("numbers");
        assert_unique(&zappers, "menu");
        let mut records = Records::default();
        records.note_stage(crate::game::Speed::Normal, 17);
        let full = zappers_in(&folder("numbers-full"), records);
        assert_unique(&full, "a menu with every start");
        let mut highest = 0;
        let mut found = Vec::new();
        ids(&full.describe().root, &mut found);
        for id in found {
            highest = highest.max(id);
        }
        assert!(highest < RADIO + 3 * ROW_STRIDE, "{highest}");
        key(&mut zappers, Key::ENTER);
        assert_unique(&zappers, "card");
    }
}
