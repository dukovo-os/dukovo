// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rubble Rebound on the desktop: what the window's events do to the
//! game, the clock that runs its rules, the records kept after them, the
//! words the screen reader hears and the tree it reads.
//!
//! [`Rubble`] holds the game's [`Play`], the [`Painter`] and the store of
//! the records. Its plain methods take what was heard and say what the
//! window must do ([`Wants`]), so that every flow runs in the tests below
//! with no window; the `game_kit::window::Game` impl at the end only
//! applies those answers to the window. The screen reader's items are
//! numbered by part, so that a press (`Heard::Asked`) finds what it
//! names: the numbers are the constants at the top. When a key or a press
//! does the wrong thing, look at [`Rubble::hear`]; when the reader says
//! the wrong thing, at [`Rubble::describe`] and `said`.

use std::path::Path;
use std::time::{Duration, Instant};

use game_kit::scores::Store;
use game_kit::window::{self, Action, Button, Heard, Item, Role, State, Tree, View, Window};
use window_frame::{Canvas, Rect};

use crate::game::{Game, Speed};
use crate::levels;
use crate::paint::Painter;
use crate::physics::{Power, STEPS_PER_SECOND};
use crate::play::{MenuRow, Play, Request, Screen};
use crate::said;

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
/// The numbers a row's choices take, so that a row's choice has the number
/// `RADIO + ROW_STRIDE * row + choice`. A row has 32 choices at most, and
/// the Start at row has one for each of the 20 levels.
const ROW_STRIDE: u32 = 32;

/// The rows that have choices, in the order the menu shows them.
const CHOICE_ROWS: [MenuRow; 3] = [MenuRow::StartAt, MenuRow::Speed, MenuRow::Shards];

/// The longest stretch of game time that is run at once, in seconds. After
/// a longer stall the clock starts again from now, so the game does not
/// race to catch up.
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

/// Rubble Rebound as a game of the window.
#[derive(Debug)]
pub struct Rubble {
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

impl Rubble {
    /// The game `play`, keeping its records in `store`, at `now`.
    #[must_use]
    pub fn new(play: Play, store: Store, now: Instant) -> Rubble {
        Rubble {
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
            Heard::Keyboard(false) | Heard::Minimized(true) | Heard::Gone => {
                self.play.keyboard_lost();
            }
            Heard::Moved { at } => self.play.pointer_moved(at.0 as f32, at.1 as f32),
            Heard::Mouse { by } => self.play.pointer_motion(by.0 as f32, by.1 as f32),
            Heard::Button { button: Button::LEFT, at, down: true } => {
                self.play.pointer_pressed(at.0 as f32, at.1 as f32);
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
                Some(format!("rubble: the scores could not be saved: {error}"))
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
        let reached = play.records().reached(menu.speed) as usize;
        let mut root = Item::new(WINDOW, Role::Window, "Rubble Rebound");
        let mut focus = None;
        for (at, row) in (0u32..).zip(CHOICE_ROWS) {
            let (label, value, names, selected) = match row {
                MenuRow::Speed => (
                    "Speed",
                    said::speed_row(menu.speed),
                    Speed::ALL.iter().map(|speed| speed.name().to_owned()).collect(),
                    Speed::ALL.iter().position(|&speed| speed == menu.speed).unwrap_or(1),
                ),
                MenuRow::Shards => (
                    "Shards",
                    said::shards_row(menu.shards),
                    vec!["On".to_owned(), "Off".to_owned()],
                    usize::from(!menu.shards),
                ),
                _ => {
                    let all = levels::all();
                    (
                        "Start at",
                        said::start_row(menu.start_level + 1, &all[menu.start_level].name, reached),
                        (0..reached)
                            .map(|index| said::level_name(index + 1, &all[index].name))
                            .collect(),
                        menu.start_level,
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
                &said::best_line(menu.speed, best.score, best.level),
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
        let mut root = Item::new(WINDOW, Role::Window, "Rubble Rebound");
        if let Some(game) = play.game() {
            let field = game.field();
            let bricks = field.grid.breakable();
            let balls = field.balls.len();
            let value = format!(
                "{bricks} {} left, {balls} {} in play",
                if bricks == 1 { "brick" } else { "bricks" },
                if balls == 1 { "ball" } else { "balls" },
            );
            root = root
                .with(Item::new(STRIP, Role::Status, "Status").value(&strip_words(game)))
                .with(Item::new(FIELD, Role::Image, "Field").value(&value));
        }
        let mut focus = Some(FIELD);
        if let Some(card) = play.card() {
            let mut words = vec![card.subtitle.clone()];
            words.extend(card.big.clone());
            words.extend(card.line.iter().map(|(label, said)| format!("{label} {said}")));
            if card.badge {
                words.push("New best".to_owned());
            }
            words.retain(|part| !part.is_empty());
            let alert = Item::new(CARD, Role::Alert, &card.title)
                .value(&words.join(". "))
                .with(Item::new(CARD_BUTTON, Role::Button, card.primary))
                .with(Item::new(CARD_BUTTON + 1, Role::Button, card.secondary));
            // `card_focus` is 0 or 1, so the cast is exact.
            focus = Some(CARD_BUTTON + play.card_focus() as u32);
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
    format!("rubble: the scores file could not be read; it is kept as {}", path.display())
}

/// The status strip as the reader says it: "Score 1,230, Level 7,
/// Keystone, 3 lives, Wide 12 seconds left".
fn strip_words(game: &Game) -> String {
    let mut effects = Vec::new();
    for (name, power) in [("Wide", Power::Wide), ("Easy", Power::Easy), ("Catch", Power::Catch)] {
        if let Some(timer) = game.timer(power) {
            effects.push((name, timer.left));
        }
    }
    let level = said::level_name(game.level_index() + 1, &game.level().name);
    words_of(game.score(), &level, game.lives(), &effects)
}

/// The strip's words for a score, a level's name, lives and the steps left
/// of each timed effect.
fn words_of(score: u32, level: &str, lives: u32, effects: &[(&str, u32)]) -> String {
    let mut parts = vec![
        format!("Score {}", said::grouped(score)),
        level.to_owned(),
        format!("{lives} {}", if lives == 1 { "life" } else { "lives" }),
    ];
    for (name, left) in effects {
        parts.push(format!("{name} {} seconds left", left.div_ceil(STEPS_PER_SECOND)));
    }
    parts.join(", ")
}

impl Rubble {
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

impl window::Game for Rubble {
    fn heard(&mut self, heard: Heard, window: &mut Window) {
        let wants = self.hear(&heard, window.view(), Instant::now());
        Rubble::apply(&wants, window);
    }

    fn due(&self) -> Option<Instant> {
        Rubble::due(self)
    }

    fn run_due(&mut self, now: Instant, window: &mut Window) {
        let wants = self.advance(window.view(), now);
        Rubble::apply(&wants, window);
    }

    fn animating(&self) -> bool {
        Rubble::animating(self)
    }

    fn paint(&mut self, canvas: &mut Canvas<'_>, view: &View) -> Vec<Rect> {
        Rubble::paint(self, canvas, view, Instant::now())
    }

    fn describe(&self) -> Tree {
        Rubble::describe(self)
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
    use crate::records::{self, Records};

    fn view() -> View {
        View {
            scale: Scale::ONE,
            pixels: (776, 680),
            units: (776, 680),
            scheme: Scheme::Dark,
            full: false,
            whole: false,
            letters: Rc::new(Fixed::new()),
        }
    }

    /// A folder of the test's own to keep records in.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("rubble-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn rubble_in(folder: &Path, records: Records) -> Rubble {
        let play = Play::new(records, Random::seeded(5), (776.0, 680.0));
        Rubble::new(play, Store::at(folder, records::FILE_NAME), Instant::now())
    }

    fn fresh(name: &str) -> Rubble {
        rubble_in(&folder(name), Records::default())
    }

    fn hear(rubble: &mut Rubble, heard: &Heard) -> Wants {
        rubble.hear(heard, &view(), Instant::now())
    }

    fn key(rubble: &mut Rubble, key: Key) -> Wants {
        hear(rubble, &Heard::Key { key, down: true })
    }

    fn asked(rubble: &mut Rubble, node: u32) -> Wants {
        hear(rubble, &Heard::Asked { node, action: Action::Press })
    }

    /// Starts a game and launches the ball.
    fn in_play(name: &str) -> Rubble {
        let mut rubble = fresh(name);
        key(&mut rubble, Key::ENTER);
        key(&mut rubble, Key::SPACE);
        rubble
    }

    fn ids(item: &Item, found: &mut Vec<u32>) {
        found.push(item.id);
        for within in &item.items {
            ids(within, found);
        }
    }

    fn assert_unique(rubble: &Rubble, what: &str) {
        let mut found = Vec::new();
        ids(&rubble.describe().root, &mut found);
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

    fn named<'a>(rubble: &Rubble, id: u32, tree: &'a Tree) -> &'a Item {
        find(&tree.root, id).unwrap_or_else(|| panic!("no item {id} in {:?}", rubble.play.screen()))
    }

    /// Plays with a paddle that follows the lowest ball until the screen
    /// becomes `screen`, with a bound.
    fn run_until(rubble: &mut Rubble, screen: Screen) {
        let layout = crate::paint::Layout::new(776.0, 680.0);
        let mut now = Instant::now();
        for turn in 0..400_000_u32 {
            if rubble.play.screen() == screen {
                return;
            }
            if rubble.play.game().is_some_and(Game::is_holding_a_ball) {
                key(rubble, Key::SPACE);
            }
            let lowest = rubble.play.game().unwrap().field().balls.iter().max_by_key(|ball| ball.y);
            if let Some(ball) = lowest {
                // The aim drifts so that no rally repeats forever.
                let aim = 30.0 - (turn / 800 % 7) as f32 * 10.0;
                let across = ball.x as f32 / crate::physics::UNIT as f32 - aim;
                let at = (f64::from(layout.field().x + across * layout.field_scale()), 0.0);
                hear(rubble, &Heard::Moved { at });
            }
            now += Duration::from_millis(5);
            rubble.advance(&view(), now);
        }
        panic!("the screen never became {screen:?}");
    }

    #[test]
    fn keys_go_to_the_game_down_and_up() {
        let mut rubble = fresh("keys");
        hear(&mut rubble, &Heard::Key { key: Key::ENTER, down: false });
        assert_eq!(rubble.play.screen(), Screen::Menu, "a key coming up chooses nothing");
        let wants = key(&mut rubble, Key::ENTER);
        assert!(wants.redraw);
        assert_eq!(rubble.play.screen(), Screen::Playing);
        key(&mut rubble, Key::RIGHT);
        let before = rubble.play.game().unwrap().field().paddle.center;
        let now = Instant::now();
        rubble.advance(&view(), now + Duration::from_millis(40));
        let moved = rubble.play.game().unwrap().field().paddle.center;
        assert!(moved > before, "a held key moves the paddle");
        hear(&mut rubble, &Heard::Key { key: Key::RIGHT, down: false });
    }

    #[test]
    fn f11_asks_for_full_screen_and_back() {
        let mut rubble = fresh("f11");
        assert_eq!(key(&mut rubble, Key::F11).full_screen, Some(true));
        let mut full = view();
        full.full = true;
        let heard = Heard::Key { key: Key::F11, down: true };
        assert_eq!(rubble.hear(&heard, &full, Instant::now()).full_screen, Some(false));
    }

    #[test]
    fn quitting_from_the_menu_saves_and_ends_the_program() {
        let folder = folder("quit");
        let mut rubble = rubble_in(&folder, Records::default());
        let wants = asked(&mut rubble, QUIT);
        assert!(wants.done && rubble.quit());
        assert!(folder.join(records::FILE_NAME).exists(), "the records were saved");
    }

    #[test]
    fn closing_or_losing_the_server_saves_the_score_and_ends_the_program() {
        for heard in [Heard::Close, Heard::Lost] {
            let folder = folder("close");
            let mut rubble = rubble_in(&folder, Records::default());
            key(&mut rubble, Key::ENTER);
            let wants = hear(&mut rubble, &heard);
            assert!(wants.done, "{heard:?}");
            assert!(folder.join(records::FILE_NAME).exists());
        }
    }

    #[test]
    fn losing_the_keyboard_the_window_or_the_server_pauses() {
        for lost in [Heard::Keyboard(false), Heard::Minimized(true), Heard::Gone] {
            let mut rubble = in_play("pause");
            let wants = hear(&mut rubble, &lost);
            assert!(wants.redraw, "{lost:?}");
            assert_eq!(rubble.play.screen(), Screen::Paused, "{lost:?}");
        }
        let mut rubble = in_play("focus");
        assert_eq!(hear(&mut rubble, &Heard::Keyboard(true)), Wants::default());
        assert_eq!(rubble.play.screen(), Screen::Playing);
    }

    #[test]
    fn the_pointer_is_held_while_a_ball_flies_and_let_go_after() {
        let mut rubble = fresh("hold");
        key(&mut rubble, Key::ENTER);
        assert_eq!(key(&mut rubble, Key::SPACE).pointer, Some(true));
        assert_eq!(key(&mut rubble, Key::P).pointer, Some(false));
        assert_eq!(key(&mut rubble, Key::P).pointer, Some(true));
        assert_eq!(hear(&mut rubble, &Heard::Moved { at: (10.0, 10.0) }).pointer, None);
    }

    #[test]
    fn the_person_taking_the_pointer_away_pauses_a_ball_in_play_only() {
        let mut rubble = in_play("away");
        let wants = hear(&mut rubble, &Heard::Held(false));
        assert_eq!(rubble.play.screen(), Screen::Paused);
        assert_eq!(wants.pointer, None, "the window server let go already");
        let mut waiting = fresh("waiting");
        key(&mut waiting, Key::ENTER);
        hear(&mut waiting, &Heard::Held(false));
        assert_eq!(
            waiting.play.screen(),
            Screen::Playing,
            "a ball on the paddle is no ball in play"
        );
    }

    #[test]
    fn the_pointer_moves_the_paddle_and_a_click_launches() {
        let mut rubble = fresh("pointer");
        key(&mut rubble, Key::ENTER);
        let layout = crate::paint::Layout::new(776.0, 680.0);
        let at = (f64::from(layout.field().x + 100.0), 300.0);
        hear(&mut rubble, &Heard::Moved { at });
        rubble.advance(&view(), rubble.due().unwrap());
        let center = rubble.play.game().unwrap().field().paddle.center;
        assert!(center < 200 * crate::physics::UNIT, "{center}");
        let click = Heard::Button { button: Button::LEFT, at, down: true };
        let wants = hear(&mut rubble, &click);
        assert!(rubble.play.game().unwrap().has_a_ball_in_play());
        assert_eq!(wants.pointer, Some(true));
        hear(&mut rubble, &Heard::Mouse { by: (40.0, 0.0) });
        rubble.advance(&view(), rubble.due().unwrap());
        assert!(rubble.play.game().unwrap().field().paddle.center > center);
    }

    #[test]
    fn a_new_size_is_told_to_the_game_and_everything_is_drawn() {
        let mut rubble = fresh("size");
        let mut small = view();
        small.units = (546, 468);
        let wants = rubble.hear(&Heard::Changed, &small, Instant::now());
        assert!(wants.redraw);
        assert_eq!(rubble.play.window(), (546.0, 468.0));
        assert!(hear(&mut rubble, &Heard::Back).redraw);
    }

    #[test]
    fn the_rules_run_240_steps_a_second_whatever_the_frame_rate() {
        let mut rubble = in_play("clock");
        let start = rubble.due().unwrap();
        for frame in 1..=60u32 {
            rubble.advance(&view(), start + Duration::from_millis(u64::from(frame) * 1000 / 60));
        }
        assert_eq!(rubble.steps, 241, "a second is 240 steps, and the one due at its start");
        assert!(rubble.due().unwrap() > start + Duration::from_secs(1));
    }

    #[test]
    fn after_a_stall_the_clock_starts_again_and_the_game_does_not_race() {
        let mut rubble = in_play("stall");
        let start = rubble.due().unwrap();
        rubble.advance(&view(), start + Duration::from_secs(30));
        assert!(rubble.steps <= 1, "{} steps ran", rubble.steps);
        let at = rubble.due().unwrap();
        assert!(at > start + Duration::from_secs(29));
    }

    #[test]
    fn a_run_of_a_tenth_of_a_second_stays_whole() {
        let mut rubble = in_play("tenth");
        let start = rubble.due().unwrap();
        rubble.advance(&view(), start + Duration::from_millis(99));
        assert!((23..=24).contains(&rubble.steps), "{}", rubble.steps);
    }

    #[test]
    fn nothing_is_due_when_nothing_moves() {
        let mut rubble = fresh("idle");
        assert_eq!(rubble.due(), None);
        assert!(!rubble.animating());
        key(&mut rubble, Key::ENTER);
        assert!(rubble.animating());
        assert!(rubble.due().is_some());
        key(&mut rubble, Key::P);
        assert_eq!(rubble.due(), None);
    }

    #[test]
    fn a_game_that_starts_after_a_long_menu_finds_no_steps_owed() {
        let mut rubble = fresh("owed");
        let later = Instant::now() + Duration::from_secs(600);
        rubble.hear(&Heard::Key { key: Key::ENTER, down: true }, &view(), later);
        assert_eq!(rubble.due(), Some(later));
    }

    #[test]
    fn the_fraction_of_a_step_is_between_none_and_all() {
        let mut rubble = in_play("fraction");
        let start = rubble.due().unwrap();
        rubble.advance(&view(), start + Duration::from_millis(50));
        let step = Duration::from_nanos(1_000_000_000 / u64::from(STEPS_PER_SECOND));
        let last = rubble.step_time(rubble.steps - 1);
        assert!(rubble.fraction(last) < 0.001);
        let half = rubble.fraction(last + step / 2);
        assert!((half - 0.5).abs() < 0.01, "{half}");
        assert!(rubble.fraction(last + step * 3) > 0.999);
    }

    #[test]
    fn the_game_says_what_it_asks_to_say() {
        let mut rubble = fresh("say");
        let wants = key(&mut rubble, Key::ENTER);
        assert_eq!(wants.say.len(), 1);
        assert!(wants.say[0].starts_with("Level 1"), "{:?}", wants.say);
        assert_eq!(key(&mut rubble, Key::P).say, ["Paused"]);
        assert!(key(&mut rubble, Key::P).say.is_empty(), "going on says nothing");
    }

    #[test]
    fn a_save_that_fails_is_told_once() {
        let folder = folder("fails");
        let mut rubble = rubble_in(&folder, Records::default());
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::write(&folder, "a file where the folder should be").unwrap();
        let first = key(&mut rubble, Key::ENTER);
        assert_eq!(first.trouble.len(), 1, "{first:?}");
        assert!(first.trouble[0].starts_with("rubble: the scores could not be saved"));
        let again = key(&mut rubble, Key::P);
        key(&mut rubble, Key::P);
        assert!(again.trouble.is_empty());
        let wants = hear(&mut rubble, &Heard::Close);
        assert!(wants.trouble.is_empty(), "{wants:?}");
        assert!(wants.done);
        let _ = std::fs::remove_file(&folder);
    }

    #[test]
    fn records_are_kept_between_runs_and_merge_with_another_copys() {
        let folder = folder("merge");
        let mut first = rubble_in(&folder, Records::default());
        let mut other = Records::default();
        other.note_score(Speed::Normal, 900);
        let mut second = rubble_in(&folder, other);
        key(&mut first, Key::ENTER);
        hear(&mut first, &Heard::Close);
        hear(&mut second, &Heard::Close);
        let loaded = Store::at(&folder, records::FILE_NAME).load::<Records>().unwrap();
        assert_eq!(loaded.records.best(Speed::Normal).score, 900);
        assert!(loaded.set_aside.is_none());
    }

    #[test]
    fn the_menu_tree_has_a_group_of_radios_for_each_row_and_two_buttons() {
        let mut rubble = fresh("tree");
        assert_unique(&rubble, "the menu");
        let tree = rubble.describe();
        let speed = named(&rubble, GROUP + 1, &tree);
        assert_eq!((speed.role, speed.name.as_str()), (Role::Group, "Speed"));
        assert_eq!(speed.value, "Speed, Normal, 2 of 3");
        let radios: Vec<_> = speed.items.iter().map(|radio| radio.name.as_str()).collect();
        assert_eq!(radios, ["Relaxed", "Normal", "Fast"]);
        assert_eq!(speed.items[1].states, [State::Checked]);
        assert!(speed.items[0].states.is_empty());
        let shards = named(&rubble, GROUP + 2, &tree);
        assert_eq!(shards.items[0].states, [State::Checked]);
        let start = named(&rubble, GROUP, &tree);
        assert_eq!(start.items.len(), 1, "only the levels reached can be chosen");
        assert_eq!(named(&rubble, PLAY, &tree).role, Role::Button);
        assert_eq!(named(&rubble, QUIT, &tree).role, Role::Button);
        let best = named(&rubble, BEST, &tree);
        assert_eq!(best.role, Role::Status);
        assert_eq!(best.name, "Best at Normal 0, furthest level 1");
        assert_eq!(tree.focus, Some(RADIO + ROW_STRIDE + 1), "the keyboard is on the chosen speed");
        key(&mut rubble, Key::DOWN);
        assert_eq!(rubble.describe().focus, Some(RADIO + 2 * ROW_STRIDE));
        key(&mut rubble, Key::DOWN);
        assert_eq!(rubble.describe().focus, Some(PLAY));
        key(&mut rubble, Key::DOWN);
        assert_eq!(rubble.describe().focus, Some(QUIT));
    }

    #[test]
    fn the_start_row_has_a_radio_for_each_level_reached() {
        let mut records = Records::default();
        records.note_level(Speed::Normal, 20);
        let rubble = rubble_in(&folder("twenty"), records);
        assert_unique(&rubble, "twenty levels");
        let tree = rubble.describe();
        let start = named(&rubble, GROUP, &tree);
        assert_eq!(start.items.len(), 20);
        assert_eq!(start.items[0].name, "Level 1, Arch");
        assert_eq!(start.items[19].id, RADIO + 19);
    }

    #[test]
    fn each_press_in_the_menu_does_what_the_matching_key_does() {
        let mut rubble = fresh("press");
        asked(&mut rubble, RADIO + ROW_STRIDE);
        assert_eq!(rubble.play.menu().speed, Speed::Relaxed);
        asked(&mut rubble, RADIO + ROW_STRIDE + 2);
        assert_eq!(rubble.play.menu().speed, Speed::Fast);
        let wants = asked(&mut rubble, RADIO + 2 * ROW_STRIDE + 1);
        assert!(!rubble.play.menu().shards);
        assert!(wants.redraw);
        asked(&mut rubble, RADIO + 2 * ROW_STRIDE);
        assert!(rubble.play.menu().shards);
        asked(&mut rubble, RADIO + 5 * ROW_STRIDE);
        asked(&mut rubble, 9999);
        assert_eq!(rubble.play.screen(), Screen::Menu);
        let wants = asked(&mut rubble, PLAY);
        assert_eq!(rubble.play.screen(), Screen::Playing);
        assert_eq!(rubble.play.menu().speed, Speed::Fast);
        assert!(wants.say[0].starts_with("Level 1"));
    }

    #[test]
    fn a_press_on_something_that_is_not_a_choice_does_nothing() {
        let mut rubble = fresh("nothing");
        for node in [WINDOW, STRIP, FIELD, CARD, BEST, GROUP, CARD_BUTTON] {
            asked(&mut rubble, node);
        }
        assert_eq!(rubble.play.screen(), Screen::Menu);
        let heard = Heard::Asked { node: PLAY, action: Action::Focus };
        hear(&mut rubble, &heard);
        assert_eq!(rubble.play.screen(), Screen::Menu, "only a press acts");
    }

    #[test]
    fn the_game_tree_has_the_strip_the_field_and_no_card_while_playing() {
        let mut rubble = in_play("game tree");
        assert_unique(&rubble, "the game");
        let tree = rubble.describe();
        let strip = named(&rubble, STRIP, &tree);
        assert_eq!(strip.role, Role::Status);
        assert_eq!(strip.value, "Score 0, Level 1, Arch, 3 lives");
        let field = named(&rubble, FIELD, &tree);
        assert_eq!((field.role, field.name.as_str()), (Role::Image, "Field"));
        let bricks = rubble.play.game().unwrap().field().grid.breakable();
        assert_eq!(field.value, format!("{bricks} bricks left, 1 ball in play"));
        assert!(find(&tree.root, CARD).is_none());
        assert_eq!(tree.focus, Some(FIELD));
        key(&mut rubble, Key::P);
        assert_unique(&rubble, "the paused card");
    }

    #[test]
    fn the_strip_names_the_timed_effects_with_their_seconds() {
        let words = words_of(1230, "Level 7, Keystone", 1, &[("Wide", 4800), ("Catch", 1)]);
        assert_eq!(
            words,
            "Score 1,230, Level 7, Keystone, 1 life, Wide 20 seconds left, Catch 1 seconds left"
        );
    }

    #[test]
    fn a_card_is_an_alert_with_its_lines_and_two_buttons_the_first_in_focus() {
        let mut rubble = in_play("card");
        key(&mut rubble, Key::P);
        assert_unique(&rubble, "paused");
        let tree = rubble.describe();
        let card = named(&rubble, CARD, &tree);
        assert_eq!((card.role, card.name.as_str()), (Role::Alert, "Paused"));
        assert_eq!(card.value, "Level 1, Arch");
        let names: Vec<_> = card.items.iter().map(|button| button.name.as_str()).collect();
        assert_eq!(names, ["Go on", "Menu"]);
        assert_eq!(tree.focus, Some(CARD_BUTTON));
        key(&mut rubble, Key::TAB);
        assert_eq!(rubble.describe().focus, Some(CARD_BUTTON + 1), "the keyboard is on Menu");
    }

    #[test]
    fn pressing_a_cards_buttons_goes_on_or_to_the_menu() {
        let mut rubble = in_play("buttons");
        key(&mut rubble, Key::P);
        asked(&mut rubble, CARD_BUTTON);
        assert_eq!(rubble.play.screen(), Screen::Playing);
        key(&mut rubble, Key::P);
        let wants = asked(&mut rubble, CARD_BUTTON + 1);
        assert_eq!(rubble.play.screen(), Screen::Menu);
        assert!(wants.redraw);
        assert_unique(&rubble, "the menu again");
    }

    #[test]
    fn the_game_over_card_says_the_score_and_a_new_best_and_play_again_starts_over() {
        let mut rubble = fresh("over");
        key(&mut rubble, Key::ENTER);
        let layout = crate::paint::Layout::new(776.0, 680.0);
        run_over(&mut rubble, &layout);
        assert_eq!(rubble.play.screen(), Screen::Over);
        assert_unique(&rubble, "game over");
        let tree = rubble.describe();
        let card = named(&rubble, CARD, &tree);
        assert_eq!(card.name, "Game over");
        let names: Vec<_> = card.items.iter().map(|button| button.name.as_str()).collect();
        assert_eq!(names, ["Play again", "Menu"]);
        asked(&mut rubble, CARD_BUTTON);
        assert_eq!(rubble.play.screen(), Screen::Playing);
        assert_eq!(rubble.play.game().unwrap().lives(), crate::game::START_LIVES);
    }

    /// Loses every ball by keeping the paddle away from it.
    fn run_over(rubble: &mut Rubble, layout: &crate::paint::Layout) {
        let mut now = Instant::now();
        for _ in 0..400_000 {
            if rubble.play.screen() != Screen::Playing {
                return;
            }
            if rubble.play.game().is_some_and(Game::is_holding_a_ball) {
                key(rubble, Key::SPACE);
            }
            let ball = rubble.play.game().unwrap().field().balls.first().map_or(0, |ball| ball.x);
            let far = if ball > 364 * crate::physics::UNIT { 10.0 } else { 718.0 };
            let at = (f64::from(layout.field().x + far * layout.field_scale()), 0.0);
            hear(rubble, &Heard::Moved { at });
            now += Duration::from_millis(5);
            rubble.advance(&view(), now);
        }
        panic!("the ball was never lost three times");
    }

    #[test]
    fn a_cleared_level_is_an_alert_whose_first_button_goes_on() {
        let mut rubble = in_play("cleared");
        run_until(&mut rubble, Screen::Cleared);
        assert_unique(&rubble, "cleared");
        let tree = rubble.describe();
        let card = named(&rubble, CARD, &tree);
        assert_eq!(card.name, "Level 1 cleared");
        assert_eq!(card.items[0].name, "Next level");
        asked(&mut rubble, CARD_BUTTON);
        assert_eq!(rubble.play.game().unwrap().level_index(), 1);
    }

    #[test]
    fn painting_draws_everything_first_and_only_changes_after() {
        let mut rubble = in_play("paint");
        let shown = view();
        let mut pixels = vec![0u8; 776 * 680 * 4];
        let now = Instant::now();
        let mut canvas = Canvas::over(Rect::new(0, 0, 776, 680), &mut pixels);
        let first = rubble.paint(&mut canvas, &shown, now);
        assert_eq!(first, vec![Rect::new(0, 0, 776, 680)]);
        let second = rubble.paint(&mut canvas, &shown, now);
        assert!(second.iter().map(|rect| rect.w * rect.h).sum::<i32>() < 776 * 680 / 4);
        let mut whole = shown.clone();
        whole.whole = true;
        let third = rubble.paint(&mut canvas, &whole, now);
        assert_eq!(third, vec![Rect::new(0, 0, 776, 680)]);
    }
}
