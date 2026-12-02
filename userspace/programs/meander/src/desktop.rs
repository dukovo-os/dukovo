// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Meander on the desktop: what the window's events do to the game, the
//! records kept after them, the words the screen reader hears and the
//! tree it reads.
//!
//! [`Meander`] holds the game's [`Play`] and the store of its records.
//! Its plain methods take what was heard and say what the window must do
//! ([`Wants`]), so that every flow runs in the tests below with no
//! window; the `game_kit::window::Game` impl at the end only applies
//! those answers to the window. The screen reader's items are numbered
//! by part, so that a press (`Heard::Asked`) finds what it names: the
//! numbers are the constants at the top. When a key or a press does the
//! wrong thing, look at [`Meander::hear`]; when the reader says the
//! wrong thing, at [`Meander::describe`] and `said`.

use std::mem;
use std::path::Path;
use std::time::Instant;

use game_kit::keys::Key;
use game_kit::scores::Store;
use game_kit::window::{self, Action, Button, Heard, Item, Role, State, Tree, View, Window};
use window_frame::{Canvas, Rect};

use crate::game::Direction;
use crate::paint::{self, Change, Viewport};
use crate::play::{Advance, Effect, Play, Row, Screen, Stat, Status};
use crate::said;

const WINDOW: u32 = 1;
const PLAY: u32 = 2;
const QUIT: u32 = 3;
const STATUS: u32 = 4;
const BOARD: u32 = 5;
const CARD: u32 = 6;
const BEST: u32 = 7;
/// The first row's group; the others follow it.
const GROUP: u32 = 10;
/// The first button of a card; the others follow it.
const CARD_BUTTON: u32 = 20;
/// The first row's first choice.
const RADIO: u32 = 100;
/// The numbers a row's choices take, so that a row's choice has the number
/// `RADIO + ROW_STRIDE * row + choice`. A row has 10 choices at most.
const ROW_STRIDE: u32 = 16;

/// What the window must do after something was heard.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Wants {
    /// Whether to draw again.
    pub redraw: bool,
    /// Whether to fill the screen (`Some(true)`) or go back to a window
    /// of the usual size (`Some(false)`).
    pub full_screen: Option<bool>,
}

impl Wants {
    /// Draw again.
    const REDRAW: Wants = Wants { redraw: true, full_screen: None };
}

/// Meander as a game of the window.
#[derive(Debug)]
pub struct Meander {
    play: Play,
    store: Store,
    /// How much has changed since the window was last painted.
    pending: Advance,
    done: bool,
    /// Whether a failure to save was told already: it is told once, not
    /// at each save.
    told_save_failed: bool,
}

impl Meander {
    /// The game `play`, keeping its records in `store`.
    #[must_use]
    pub fn new(play: Play, store: Store) -> Meander {
        Meander { play, store, pending: Advance::Changed, done: false, told_save_failed: false }
    }

    /// What the program does when `heard` happens in a window of `view`,
    /// at `now`.
    pub fn hear(&mut self, heard: &Heard, view: &View, now: Instant) -> Wants {
        let effect = match heard {
            Heard::Key { key: Key::F11, down: true } => {
                return Wants { redraw: false, full_screen: Some(!view.full) };
            }
            Heard::Key { key, down: true } => self.play.key(*key, now),
            Heard::Keyboard(false) | Heard::Minimized(true) | Heard::Gone => {
                self.play.focus_lost();
                Effect::Nothing
            }
            Heard::Button { button: Button::LEFT, at, down: true } => {
                let viewport = Viewport {
                    width: view.pixels.0,
                    height: view.pixels.1,
                    scale: view.scale.per_unit(),
                };
                self.play.click(pixels_of(view, *at), viewport)
            }
            Heard::Asked { node, action: Action::Press } => self.press(*node),
            Heard::Changed | Heard::Back => Effect::Nothing,
            Heard::Close | Heard::Lost => {
                self.play.close();
                Effect::Quit
            }
            _ => return Wants::default(),
        };
        self.pending = Advance::Changed;
        self.done |= effect == Effect::Quit;
        Wants::REDRAW
    }

    /// Does what pressing the item numbered `node` does, as the key or
    /// click that matches it.
    fn press(&mut self, node: u32) -> Effect {
        if self.play.screen() == Screen::Menu {
            return match node {
                PLAY => self.play.pick(Row::Play, 0),
                QUIT => self.play.pick(Row::Quit, 0),
                RADIO.. => self.press_choice(node - RADIO),
                _ => Effect::Nothing,
            };
        }
        match node.checked_sub(CARD_BUTTON) {
            Some(index) => self.play.press_card_button(index as usize),
            None => Effect::Nothing,
        }
    }

    /// Chooses the choice a radio's number says, if the menu has it.
    fn press_choice(&mut self, offset: u32) -> Effect {
        let (row, index) = ((offset / ROW_STRIDE) as usize, (offset % ROW_STRIDE) as usize);
        let rows = self.play.menu_rows();
        match rows.get(row) {
            Some(spec) if index < spec.choices.len() => self.play.pick(spec.row, index),
            _ => Effect::Nothing,
        }
    }

    /// When the next move is due.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        self.play.due()
    }

    /// Makes the moves due by `now` and says whether anything changed.
    pub fn advance(&mut self, now: Instant) -> bool {
        let advanced = self.play.advance(now);
        self.pending = self.pending.max(advanced);
        advanced != Advance::Idle
    }

    /// Whether the snake glides: a move is due on a game being played.
    #[must_use]
    pub fn animating(&self) -> bool {
        self.play.screen() == Screen::Playing && self.play.due().is_some()
    }

    /// How much to paint, given that the window says all of it is to be
    /// painted if `whole`; what has changed counts as painted after it.
    pub fn change(&mut self, whole: bool) -> Change {
        match mem::replace(&mut self.pending, Advance::Idle) {
            _ if whole => Change::Everything,
            Advance::Changed => Change::Everything,
            Advance::Moved => Change::Move,
            Advance::Idle => Change::Glide,
        }
    }

    /// Saves the records if they changed since they were last saved.
    /// Returns what to say on standard error: a file that could not be
    /// read and was set aside, or a save that failed (said once).
    pub fn save(&mut self) -> Option<String> {
        let records = self.play.unsaved_records()?;
        match self.store.save(records) {
            Ok(None) => None,
            Ok(Some(path)) => Some(set_aside_words(&path)),
            Err(error) if !self.told_save_failed => {
                self.told_save_failed = true;
                Some(format!("meander: the scores could not be saved: {error}"))
            }
            Err(_) => None,
        }
    }

    /// The words for the screen reader, oldest first: those the game
    /// queued, dropped when no reader `listens`.
    pub fn said(&mut self, listens: bool) -> Vec<String> {
        let words = self.play.take_said();
        if listens { words } else { Vec::new() }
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
        let rows = play.menu_rows();
        let mut root = Item::new(WINDOW, Role::Window, "Meander");
        let mut focus = None;
        for (at, spec) in (0u32..).zip(&rows) {
            let mut group = Item::new(GROUP + at, Role::Group, spec.row.label())
                .value(&play.row_words(spec.row));
            for (index, name) in (0u32..).zip(&spec.choices) {
                let id = RADIO + ROW_STRIDE * at + index;
                let mut radio = Item::new(id, Role::Radio, name);
                if index as usize == spec.selected {
                    radio = radio.state(State::Checked);
                    if play.focus() == spec.row {
                        focus = Some(id);
                    }
                }
                group = group.with(radio);
            }
            root = root.with(group);
        }
        root = root
            .with(Item::new(BEST, Role::Status, &said::best(play.best_for_choices())))
            .with(Item::new(PLAY, Role::Button, Row::Play.label()))
            .with(Item::new(QUIT, Role::Button, Row::Quit.label()));
        let focus = match play.focus() {
            Row::Play => Some(PLAY),
            Row::Quit => Some(QUIT),
            _ => focus,
        };
        Tree { root, focus }
    }

    fn game_tree(&self) -> Tree {
        let play = &self.play;
        let mut root = Item::new(WINDOW, Role::Window, "Meander");
        if let Some(status) = play.status() {
            root =
                root.with(Item::new(STATUS, Role::Status, "Status").value(&status_words(&status)));
        }
        if let Some(game) = play.game() {
            let value =
                format!("Length {}, heading {}", game.length(), heading_name(game.heading()));
            root = root.with(Item::new(BOARD, Role::Image, "Board").value(&value));
        }
        let mut focus = Some(BOARD);
        if let Some(card) = play.card() {
            let mut words = vec![card.line.clone()];
            if let Some(score) = card.score {
                words.push(format!("Score {score}"));
            }
            if card.new_best {
                words.push("New best".to_owned());
            }
            words.retain(|part| !part.is_empty());
            let mut alert = Item::new(CARD, Role::Alert, &card.title).value(&words.join(". "));
            for (index, name) in (0u32..).zip(&card.buttons) {
                alert = alert.with(Item::new(CARD_BUTTON + index, Role::Button, name));
            }
            focus = Some(if card.buttons.is_empty() { CARD } else { CARD_BUTTON });
            root = root.with(alert);
        }
        Tree { root, focus }
    }
}

/// What standard error says of a records file that could not be read and
/// was kept at `path`.
#[must_use]
pub fn set_aside_words(path: &Path) -> String {
    format!("meander: the scores file could not be read; it is kept as {}", path.display())
}

/// The place of the pointer in pixels of the picture.
fn pixels_of(view: &View, at: (f64, f64)) -> (i32, i32) {
    // The pointer is inside the window, whose size in pixels is an `i32`.
    let round = |units: f64| view.scale.pixels(units).round() as i32;
    (round(at.0), round(at.1))
}

/// The status strip as the reader says it: "Score 20, Best 40, Length 6,
/// Classic, Normal, Walls, Medium".
fn status_words(status: &Status) -> String {
    let mut parts: Vec<String> = status
        .stats
        .iter()
        .map(|stat| match stat {
            Stat::Count { label, value } => format!("{label} {value}"),
            Stat::Tries { left, total } => format!("Tries {left} of {total}"),
        })
        .collect();
    parts.push(status.chip.replace(" \u{b7} ", ", "));
    parts.join(", ")
}

/// The way the snake heads, in words.
const fn heading_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Up => "up",
        Direction::Down => "down",
        Direction::Left => "left",
        Direction::Right => "right",
    }
}

impl Meander {
    /// Saves, tells standard error what went wrong in doing so, and has
    /// the screen reader say what the game queued.
    fn settle(&mut self, window: &mut Window) {
        if let Some(trouble) = self.save() {
            eprintln!("{trouble}");
        }
        for words in self.said(window.listens()) {
            window.say(&words, false);
        }
    }
}

impl window::Game for Meander {
    fn heard(&mut self, heard: Heard, window: &mut Window) {
        let wants = self.hear(&heard, window.view(), Instant::now());
        if let Some(full) = wants.full_screen {
            window.full_screen(full);
        }
        if wants.redraw {
            window.redraw();
        }
        self.settle(window);
    }

    fn due(&self) -> Option<Instant> {
        Meander::due(self)
    }

    fn run_due(&mut self, now: Instant, window: &mut Window) {
        if self.advance(now) {
            window.redraw();
        }
        self.settle(window);
    }

    fn animating(&self) -> bool {
        Meander::animating(self)
    }

    fn paint(&mut self, canvas: &mut Canvas<'_>, view: &View) -> Vec<Rect> {
        let change = self.change(view.whole);
        let shown = paint::View {
            scheme: view.scheme,
            scale: view.scale.per_unit(),
            letters: &*view.letters,
        };
        paint::paint(canvas, &shown, &self.play, self.play.glide(Instant::now()), change)
    }

    fn describe(&self) -> Tree {
        Meander::describe(self)
    }

    fn done(&self) -> bool {
        self.quit()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::rc::Rc;

    use game_kit::random::Random;
    use game_kit::window::{Scale, Scheme};
    use window_frame::letters::Fixed;

    use super::*;
    use crate::play::Row;
    use crate::records::Records;

    fn view() -> View {
        View {
            scale: Scale::ONE,
            pixels: (700, 560),
            units: (700, 560),
            scheme: Scheme::Dark,
            full: false,
            whole: false,
            letters: Rc::new(Fixed::new()),
        }
    }

    /// A folder of the test's own to keep records in.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("meander-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn meander(name: &str) -> Meander {
        let store = Store::at(&folder(name), crate::records::FILE_NAME);
        Meander::new(Play::new(Random::seeded(3), Records::default()), store)
    }

    fn key(meander: &mut Meander, key: Key) -> Wants {
        meander.hear(&Heard::Key { key, down: true }, &view(), Instant::now())
    }

    fn asked(meander: &mut Meander, node: u32) -> Wants {
        let heard = Heard::Asked { node, action: Action::Press };
        meander.hear(&heard, &view(), Instant::now())
    }

    fn ids(item: &Item, found: &mut Vec<u32>) {
        found.push(item.id);
        for within in &item.items {
            ids(within, found);
        }
    }

    fn all_ids(meander: &Meander) -> Vec<u32> {
        let mut found = Vec::new();
        ids(&meander.describe().root, &mut found);
        found
    }

    fn assert_unique(meander: &Meander) {
        let mut found = all_ids(meander);
        let count = found.len();
        found.sort_unstable();
        found.dedup();
        assert_eq!(found.len(), count);
    }

    fn find(item: &Item, id: u32) -> Option<&Item> {
        if item.id == id {
            return Some(item);
        }
        item.items.iter().find_map(|within| find(within, id))
    }

    /// Crashes the snake into the top wall from the first key on.
    fn crash(meander: &mut Meander) {
        key(meander, Key::UP);
        for _ in 0..40 {
            if meander.play.screen() != Screen::Playing {
                return;
            }
            let due = meander.due().unwrap();
            meander.advance(due);
        }
        panic!("the snake never crashed");
    }

    #[test]
    fn keys_go_to_the_game_and_key_ups_are_ignored() {
        let mut meander = meander("keys");
        let up = Heard::Key { key: Key::ENTER, down: false };
        assert_eq!(meander.hear(&up, &view(), Instant::now()), Wants::default());
        assert_eq!(meander.play.screen(), Screen::Menu);
        assert_eq!(key(&mut meander, Key::ENTER), Wants::REDRAW);
        assert_eq!(meander.play.screen(), Screen::Playing);
    }

    #[test]
    fn f11_asks_for_full_screen_and_back_in_every_screen() {
        let mut meander = meander("f11");
        let wants = key(&mut meander, Key::F11);
        assert_eq!(wants, Wants { redraw: false, full_screen: Some(true) });
        key(&mut meander, Key::ENTER);
        let mut full = view();
        full.full = true;
        let heard = Heard::Key { key: Key::F11, down: true };
        let wants = meander.hear(&heard, &full, Instant::now());
        assert_eq!(wants.full_screen, Some(false));
        assert_eq!(meander.play.screen(), Screen::Playing);
    }

    #[test]
    fn quitting_from_the_menu_ends_the_program() {
        let mut meander = meander("quit");
        key(&mut meander, Key::DOWN);
        key(&mut meander, Key::ENTER);
        assert!(meander.quit());
    }

    #[test]
    fn losing_the_keyboard_the_window_or_the_server_pauses() {
        for lost in [Heard::Keyboard(false), Heard::Minimized(true), Heard::Gone] {
            let mut meander = meander("pause");
            key(&mut meander, Key::ENTER);
            key(&mut meander, Key::RIGHT);
            let wants = meander.hear(&lost, &view(), Instant::now());
            assert_eq!(wants, Wants::REDRAW);
            assert_eq!(meander.play.screen(), Screen::Paused);
        }
        let mut meander = meander("focus");
        key(&mut meander, Key::ENTER);
        let wants = meander.hear(&Heard::Keyboard(true), &view(), Instant::now());
        assert_eq!(wants, Wants::default());
    }

    #[test]
    fn a_left_click_in_window_units_chooses_in_the_menu() {
        let mut meander = meander("click");
        let mut scaled = view();
        scaled.scale = Scale(240);
        scaled.pixels = (1400, 1120);
        let rows = meander.play.menu_rows();
        let viewport = Viewport { width: 1400, height: 1120, scale: 2.0 };
        let rect = paint::MenuLayout::new(viewport, &rows).choice(Row::Speed, 2).unwrap();
        let at = (f64::from(rect.x + rect.w / 2) / 2.0, f64::from(rect.y + rect.h / 2) / 2.0);
        let left = Heard::Button { button: Button::LEFT, at, down: true };
        meander.hear(&left, &scaled, Instant::now());
        assert_eq!(meander.play.choices().speed, crate::game::Speed::Fast);
        let right = Heard::Button { button: Button(0x111), at, down: true };
        assert_eq!(meander.hear(&right, &scaled, Instant::now()), Wants::default());
        let up = Heard::Button { button: Button::LEFT, at, down: false };
        assert_eq!(meander.hear(&up, &scaled, Instant::now()), Wants::default());
    }

    #[test]
    fn close_and_lost_save_and_end_and_keep_an_unfinished_score() {
        for gone in [Heard::Close, Heard::Lost] {
            let mut meander = meander("close");
            key(&mut meander, Key::ENTER);
            key(&mut meander, Key::RIGHT);
            let game = meander.play.game().unwrap();
            assert_eq!(game.score(), 0);
            meander.hear(&gone, &view(), Instant::now());
            assert!(meander.quit());
            assert_eq!(meander.save(), None);
        }
    }

    #[test]
    fn changed_and_back_draw_everything_again() {
        let mut meander = meander("changed");
        meander.change(false);
        for heard in [Heard::Changed, Heard::Back] {
            assert_eq!(meander.hear(&heard, &view(), Instant::now()), Wants::REDRAW);
            assert_eq!(meander.change(false), Change::Everything);
        }
    }

    #[test]
    fn what_is_painted_follows_what_changed() {
        let mut meander = meander("change");
        assert_eq!(meander.change(false), Change::Everything);
        assert_eq!(meander.change(false), Change::Glide);
        key(&mut meander, Key::ENTER);
        key(&mut meander, Key::RIGHT);
        meander.change(false);
        let due = meander.due().unwrap();
        assert!(meander.advance(due));
        assert_eq!(meander.change(false), Change::Move);
        assert!(!meander.advance(due));
        assert_eq!(meander.change(true), Change::Everything);
        assert_eq!(meander.change(false), Change::Glide);
    }

    #[test]
    fn a_move_and_a_key_since_the_last_paint_draw_everything() {
        let mut meander = meander("both");
        key(&mut meander, Key::ENTER);
        key(&mut meander, Key::RIGHT);
        meander.change(false);
        let due = meander.due().unwrap();
        meander.advance(due);
        key(&mut meander, Key::UP);
        assert_eq!(meander.change(false), Change::Everything);
    }

    #[test]
    fn the_snake_glides_only_while_a_move_is_due_in_a_game_being_played() {
        let mut meander = meander("animating");
        assert!(!meander.animating());
        key(&mut meander, Key::ENTER);
        assert!(!meander.animating(), "the first move waits for a key");
        key(&mut meander, Key::RIGHT);
        assert!(meander.animating());
        meander.hear(&Heard::Keyboard(false), &view(), Instant::now());
        assert!(!meander.animating());
        assert_eq!(meander.due(), None);
    }

    #[test]
    fn records_are_saved_once_and_come_back() {
        let folder = folder("saving");
        let store = Store::at(&folder, crate::records::FILE_NAME);
        let mut meander = Meander::new(Play::new(Random::seeded(3), Records::default()), store);
        key(&mut meander, Key::ENTER);
        assert_eq!(meander.save(), None);
        assert!(folder.join(crate::records::FILE_NAME).exists());
        std::fs::remove_file(folder.join(crate::records::FILE_NAME)).unwrap();
        assert_eq!(meander.save(), None);
        assert!(!folder.join(crate::records::FILE_NAME).exists(), "nothing changed to save");
    }

    #[test]
    fn a_save_that_fails_is_told_once_and_the_game_goes_on() {
        let gone = std::env::temp_dir().join(format!("meander-{}-nofolder", std::process::id()));
        let store = Store::at(&gone.join("inside"), crate::records::FILE_NAME);
        let mut meander = Meander::new(Play::new(Random::seeded(3), Records::default()), store);
        key(&mut meander, Key::ENTER);
        let told = meander.save().unwrap();
        assert!(told.starts_with("meander: the scores could not be saved"), "{told}");
        key(&mut meander, Key::ESCAPE);
        key(&mut meander, Key::ESCAPE);
        key(&mut meander, Key::ENTER);
        assert_eq!(meander.save(), None);
        assert!(!meander.quit());
    }

    #[test]
    fn an_unreadable_file_is_said_once_when_it_is_set_aside() {
        let folder = folder("bad");
        std::fs::write(folder.join(crate::records::FILE_NAME), "not json").unwrap();
        let store = Store::at(&folder, crate::records::FILE_NAME);
        let mut meander = Meander::new(Play::new(Random::seeded(3), Records::default()), store);
        key(&mut meander, Key::ENTER);
        let told = meander.save().unwrap();
        assert!(told.contains(".bad"), "{told}");
        key(&mut meander, Key::ESCAPE);
        key(&mut meander, Key::ESCAPE);
        key(&mut meander, Key::ENTER);
        assert_eq!(meander.save(), None);
    }

    #[test]
    fn words_are_kept_for_a_listening_reader_and_dropped_otherwise() {
        let mut meander = meander("words");
        key(&mut meander, Key::ENTER);
        assert_eq!(meander.said(true), ["Press an arrow key to start."]);
        assert!(meander.said(true).is_empty());
        key(&mut meander, Key::ESCAPE);
        assert!(meander.said(false).is_empty());
        assert!(meander.said(true).is_empty());
    }

    #[test]
    fn the_menu_tree_has_groups_of_radios_and_two_buttons() {
        let meander = meander("menu");
        let tree = meander.describe();
        assert_eq!(tree.root.role, Role::Window);
        let speed = find(&tree.root, GROUP + 1).unwrap();
        assert_eq!(speed.name, "Speed");
        assert_eq!(speed.value, "Speed, Normal, 2 of 3");
        let names: Vec<_> = speed.items.iter().map(|radio| radio.name.as_str()).collect();
        assert_eq!(names, ["Relaxed", "Normal", "Fast"]);
        assert!(speed.items.iter().all(|radio| radio.role == Role::Radio));
        let checked: Vec<_> = speed.items.iter().map(|radio| radio.states.clone()).collect();
        assert_eq!(checked, [vec![], vec![State::Checked], vec![]]);
        assert_eq!(speed.items[1].id, RADIO + ROW_STRIDE + 1);
        let best = find(&tree.root, BEST).unwrap();
        assert_eq!((best.role, best.name.as_str()), (Role::Status, "Best for these choices, 0"));
        assert_eq!(find(&tree.root, PLAY).unwrap().role, Role::Button);
        assert_eq!(find(&tree.root, QUIT).unwrap().name, "Quit");
        assert_eq!(tree.focus, Some(PLAY));
    }

    #[test]
    fn the_focus_is_the_chosen_radio_of_the_focused_row_or_a_button() {
        let mut meander = meander("focus-tree");
        key(&mut meander, Key::UP);
        assert_eq!(meander.describe().focus, Some(RADIO + 3 * ROW_STRIDE + 1));
        key(&mut meander, Key::RIGHT);
        assert_eq!(meander.describe().focus, Some(RADIO + 3 * ROW_STRIDE + 2));
        key(&mut meander, Key::DOWN);
        assert_eq!(meander.describe().focus, Some(PLAY));
        key(&mut meander, Key::DOWN);
        assert_eq!(meander.describe().focus, Some(QUIT));
    }

    #[test]
    fn the_mazes_menu_has_a_level_row_in_place_of_edges_and_board() {
        let mut meander = meander("mazes");
        asked(&mut meander, RADIO + 1);
        let tree = meander.describe();
        let level = find(&tree.root, GROUP + 2).unwrap();
        assert_eq!(level.name, "Start at");
        assert!(find(&tree.root, GROUP + 3).is_none());
        assert_unique(&meander);
    }

    #[test]
    fn every_number_is_unique_in_every_screen() {
        let mut meander = meander("unique");
        assert_unique(&meander);
        asked(&mut meander, RADIO + 1);
        assert_unique(&meander);
        asked(&mut meander, RADIO);
        asked(&mut meander, PLAY);
        assert_unique(&meander);
        key(&mut meander, Key::RIGHT);
        assert_unique(&meander);
        key(&mut meander, Key::SPACE);
        assert_eq!(meander.play.screen(), Screen::Paused);
        assert_unique(&meander);
        key(&mut meander, Key::SPACE);
        crash(&mut meander);
        assert_eq!(meander.play.screen(), Screen::Over);
        assert_unique(&meander);
    }

    #[test]
    fn a_game_has_a_status_a_board_and_a_card_with_its_buttons() {
        let mut meander = meander("game-tree");
        key(&mut meander, Key::ENTER);
        let tree = meander.describe();
        let status = find(&tree.root, STATUS).unwrap();
        assert_eq!(status.role, Role::Status);
        assert_eq!(status.value, "Score 0, Best 0, Length 4, Classic, Normal, Walls, Medium");
        let board = find(&tree.root, BOARD).unwrap();
        assert_eq!((board.role, board.name.as_str()), (Role::Image, "Board"));
        assert_eq!(board.value, "Length 4, heading right");
        assert!(find(&tree.root, CARD).is_none());
        assert_eq!(tree.focus, Some(BOARD));
        key(&mut meander, Key::SPACE);
        let paused = meander.describe();
        let card = find(&paused.root, CARD).unwrap();
        assert_eq!((card.role, card.name.as_str()), (Role::Alert, "Paused"));
        assert!(card.items.is_empty());
        assert_eq!(paused.focus, Some(CARD));
        key(&mut meander, Key::SPACE);
        crash(&mut meander);
        let over = meander.describe();
        let card = find(&over.root, CARD).unwrap();
        assert_eq!(card.name, "Game over");
        assert_eq!(card.value, "Hit the wall. Score 0");
        let buttons: Vec<_> = card.items.iter().map(|button| button.name.as_str()).collect();
        assert_eq!(buttons, ["Play again", "Menu"]);
        assert_eq!(over.focus, Some(CARD_BUTTON));
    }

    #[test]
    fn a_maze_status_names_its_tries() {
        let mut meander = meander("maze-status");
        asked(&mut meander, RADIO + 1);
        asked(&mut meander, PLAY);
        let tree = meander.describe();
        let status = find(&tree.root, STATUS).unwrap();
        assert_eq!(
            status.value,
            "Level 1, Food left 12, Tries 3 of 3, Score 0, Open Field, Normal"
        );
    }

    #[test]
    fn pressing_a_radio_chooses_it_as_a_click_does() {
        let mut pressed = meander("press-radio");
        let wants = asked(&mut pressed, RADIO + ROW_STRIDE + 2);
        assert_eq!(wants, Wants::REDRAW);
        assert_eq!(pressed.play.choices().speed, crate::game::Speed::Fast);
        assert_eq!(pressed.play.focus(), Row::Speed);
        asked(&mut pressed, RADIO + 3 * ROW_STRIDE + 2);
        assert_eq!(pressed.play.choices().board, crate::game::BoardSize::Large);
        let tree = pressed.describe();
        let checked = find(&tree.root, RADIO + ROW_STRIDE + 2).unwrap();
        assert_eq!(checked.states, [State::Checked]);
        assert_eq!(tree.focus, Some(RADIO + 3 * ROW_STRIDE + 2));
    }

    #[test]
    fn pressing_a_radio_the_menu_does_not_have_does_nothing() {
        let mut meander = meander("press-none");
        let before = *meander.play.choices();
        asked(&mut meander, RADIO + 9 * ROW_STRIDE);
        asked(&mut meander, RADIO + ROW_STRIDE + 3);
        asked(&mut meander, GROUP);
        asked(&mut meander, BEST);
        assert_eq!(*meander.play.choices(), before);
        assert_eq!(meander.play.screen(), Screen::Menu);
        assert!(!meander.quit());
    }

    #[test]
    fn pressing_play_acts_as_enter_on_it_and_quit_ends_the_program() {
        let mut by_key = meander("enter-play");
        key(&mut by_key, Key::ENTER);
        let mut by_press = meander("press-play");
        asked(&mut by_press, PLAY);
        assert_eq!(by_press.play.screen(), by_key.play.screen());
        assert_eq!(by_press.play.game().unwrap().length(), by_key.play.game().unwrap().length());
        let mut leaving = meander("press-quit");
        let wants = asked(&mut leaving, QUIT);
        assert_eq!(wants, Wants::REDRAW);
        assert!(leaving.quit());
    }

    #[test]
    fn pressing_a_card_button_acts_as_the_key_or_click_does() {
        let mut meander = meander("press-card");
        key(&mut meander, Key::ENTER);
        crash(&mut meander);
        asked(&mut meander, CARD_BUTTON + 2);
        assert_eq!(meander.play.screen(), Screen::Over);
        asked(&mut meander, CARD_BUTTON);
        assert_eq!(meander.play.screen(), Screen::Playing);
        crash(&mut meander);
        asked(&mut meander, CARD_BUTTON + 1);
        assert_eq!(meander.play.screen(), Screen::Menu);
        asked(&mut meander, CARD_BUTTON);
        assert_eq!(meander.play.screen(), Screen::Menu);
    }

    #[test]
    fn items_of_the_menu_are_not_pressed_in_a_game_and_the_reverse() {
        let mut meander = meander("press-wrong");
        key(&mut meander, Key::ENTER);
        asked(&mut meander, QUIT);
        asked(&mut meander, RADIO + 1);
        assert_eq!(meander.play.screen(), Screen::Playing);
        assert!(!meander.quit());
        key(&mut meander, Key::ESCAPE);
        key(&mut meander, Key::ESCAPE);
        asked(&mut meander, CARD_BUTTON);
        assert_eq!(meander.play.screen(), Screen::Menu);
    }

    #[test]
    fn other_actions_and_events_change_nothing() {
        let mut meander = meander("ignored");
        let focus = Heard::Asked { node: PLAY, action: Action::Focus };
        assert_eq!(meander.hear(&focus, &view(), Instant::now()), Wants::default());
        for heard in [Heard::PointerLeft, Heard::Held(true), Heard::Moved { at: (3.0, 4.0) }] {
            assert_eq!(meander.hear(&heard, &view(), Instant::now()), Wants::default());
        }
        assert_eq!(meander.play.screen(), Screen::Menu);
    }

    #[test]
    fn a_game_finished_through_the_window_saves_its_best_score() {
        let folder = folder("best");
        let store = Store::at(&folder, crate::records::FILE_NAME);
        let mut meander = Meander::new(Play::new(Random::seeded(3), Records::default()), store);
        key(&mut meander, Key::ENTER);
        let start: Vec<_> = meander.play.game().unwrap().snake().collect();
        let game = meander.play.game_mut().unwrap();
        let heading = game.heading();
        game.put_snake(&start, heading);
        game.put_food(start[0].toward(heading));
        key(&mut meander, Key::RIGHT);
        let due = meander.due().unwrap();
        meander.advance(due);
        crash(&mut meander);
        assert_eq!(meander.save(), None);
        let text = std::fs::read_to_string(folder.join(crate::records::FILE_NAME)).unwrap();
        assert!(text.contains("10"), "{text}");
    }
}
