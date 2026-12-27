// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Mine Mosaic on the desktop: what the window's events do to the game,
//! the records kept after them, the words the screen reader hears and the
//! tree it reads.
//!
//! [`Mosaic`] holds the game's [`Play`], the [`Painter`] and the store of
//! the records. Its plain methods take what was heard and say what the
//! window must do ([`Wants`]), so that every flow runs in the tests below
//! with no window; the `game_kit::window::Game` impl at the end only
//! applies those answers to the window. The screen reader's items are
//! numbered by part, so that a press (`Heard::Asked`) finds what it
//! names: the numbers are the constants at the top. When a key or a press
//! does the wrong thing, look at [`Mosaic::hear`]; when the reader says
//! the wrong thing, at [`Mosaic::describe`] and `said`.

use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use game_kit::scores::Store;
use game_kit::window::{self, Action, Heard, Item, Role, State, Tree, View, Window};
use window_frame::{Canvas, Rect};

use crate::paint::Painter;
use crate::play::{MenuRow, Play, Request, Screen};
use crate::records::{self, SizeChoice};
use crate::said;

const WINDOW: u32 = 1;
const NEW_BOARD: u32 = 2;
const QUIT: u32 = 3;
const STRIP: u32 = 4;
const BOARD: u32 = 5;
/// The board's tile under the cursor, the one item the board shows.
const TILE: u32 = 6;
const CARD: u32 = 7;
const BEST: u32 = 8;
const MENU_BUTTON: u32 = 9;
/// The first row's group; the others follow it.
const GROUP: u32 = 10;
/// The first button of a card; the others follow it.
const CARD_BUTTON: u32 = 20;
/// The first of Custom's number buttons: each number has a button for
/// fewer and one for more.
const NUMBER_BUTTON: u32 = 30;
/// The first row's first choice.
const RADIO: u32 = 100;
/// A row's choice has the number `RADIO + ROW_STRIDE * row + choice`.
const ROW_STRIDE: u32 = 8;

/// The rows that have choices, in the order the menu shows them.
const CHOICE_ROWS: [MenuRow; 3] = [MenuRow::Size, MenuRow::Boards, MenuRow::Effects];
/// Custom's numbers, in the order the menu shows them.
const NUMBER_ROWS: [MenuRow; 3] = [MenuRow::Wide, MenuRow::High, MenuRow::Mines];

/// What the window must do after something was heard.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Wants {
    /// Whether to draw again.
    pub redraw: bool,
    /// Whether to fill the screen (`Some(true)`) or go back to a window
    /// of the usual size (`Some(false)`).
    pub full_screen: Option<bool>,
    /// The window size in units to ask for, since the board's size
    /// changed.
    pub resize: Option<(i32, i32)>,
    /// What to tell a screen reader, oldest first, if one listens.
    pub say: Vec<String>,
    /// What to write on standard error.
    pub trouble: Vec<String>,
    /// Whether the program is done.
    pub done: bool,
}

/// Mine Mosaic as a game of the window.
#[derive(Debug)]
pub struct Mosaic {
    play: Play,
    painter: Painter,
    store: Store,
    done: bool,
    /// Whether a failure to save was told already: it is told once, not
    /// at each save.
    told_save_failed: bool,
}

/// The day, counted in days since 1 January 1970.
#[must_use]
pub fn today() -> u32 {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    u32::try_from(seconds / 86_400).unwrap_or(u32::MAX)
}

impl Mosaic {
    /// The game `play`, keeping its records in `store`.
    #[must_use]
    pub fn new(play: Play, store: Store) -> Mosaic {
        Mosaic { play, painter: Painter::new(), store, done: false, told_save_failed: false }
    }

    /// What the program does when `heard` happens in a window of `view`,
    /// at `now`.
    pub fn hear(&mut self, heard: &Heard, view: &View, now: Instant) -> Wants {
        self.play.advance(now, today());
        match heard {
            Heard::Key { key, down: true } => self.play.key_down(*key),
            Heard::Key { key, down: false } => self.play.key_up(*key),
            Heard::Keyboard(false) | Heard::Minimized(true) | Heard::Gone => {
                self.play.keyboard_lost();
            }
            Heard::Moved { at } => self.play.pointer_moved(at.0, at.1),
            Heard::PointerLeft => self.play.pointer_left(),
            Heard::Button { button, at, down: true } => {
                self.play.pointer_pressed(*button, at.0, at.1);
            }
            Heard::Changed => self.play.resize(view.units.0, view.units.1),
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
        match (self.play.screen(), node) {
            (Screen::Menu, NEW_BOARD) => self.play.press_row(MenuRow::NewBoard),
            (Screen::Menu, QUIT) => self.play.press_row(MenuRow::Quit),
            (Screen::Menu, RADIO..) => self.press_choice(node - RADIO),
            (Screen::Menu, NUMBER_BUTTON..RADIO) => {
                let offset = node - NUMBER_BUTTON;
                if let Some(&row) = NUMBER_ROWS.get((offset / 2) as usize) {
                    self.play.step(row, offset % 2 == 1);
                }
            }
            (Screen::Playing, MENU_BUTTON) => self.play.open_menu(),
            (Screen::Playing, TILE) => self.play.key_down(game_kit::keys::Key::SPACE),
            (Screen::Menu | Screen::Playing, _) => {}
            _ => {
                if let Some(index) = node.checked_sub(CARD_BUTTON) {
                    self.play.press_card_button(index as usize);
                }
            }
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
    /// requests it queued and whether to draw again. `everything` says
    /// the view changed, which draws again whatever the game thinks.
    fn settle(&mut self, view: &View, everything: bool) -> Wants {
        let mut wants = Wants::default();
        let mut save = false;
        for request in self.play.take_requests() {
            match request {
                Request::Quit => self.done = true,
                Request::ToggleFullScreen => wants.full_screen = Some(!view.full),
                Request::SaveRecords => save = true,
                Request::Say(words) => wants.say.push(words),
                Request::Resize(units) => wants.resize = Some(units),
            }
        }
        if save {
            wants.trouble.extend(self.save());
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
                Some(format!("mosaic: the times could not be saved: {error}"))
            }
            Err(_) => None,
        }
    }

    /// When the next effect frame or the strip's next second is due.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        self.play.due()
    }

    /// Runs what is due by `now`: the end of effects, the next second.
    pub fn advance(&mut self, view: &View, now: Instant) -> Wants {
        self.play.advance(now, today());
        self.settle(view, false)
    }

    /// Whether something on the screen moves.
    #[must_use]
    pub fn animating(&self) -> bool {
        self.play.animating()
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
        let choices = &menu.choices;
        let mut root = Item::new(WINDOW, Role::Window, "Mine Mosaic");
        let mut focus = None;
        for (at, row) in (0u32..).zip(CHOICE_ROWS) {
            let (label, names, selected): (&str, Vec<&str>, usize) = match row {
                MenuRow::Size => (
                    "Size",
                    SizeChoice::ALL.iter().map(|size| size.name()).collect(),
                    SizeChoice::ALL.iter().position(|&size| size == choices.size).unwrap_or(1),
                ),
                MenuRow::Boards => {
                    ("Boards", vec!["Classic", "No-guess"], usize::from(choices.no_guess))
                }
                _ => ("Effects", vec!["Full", "Calm"], usize::from(choices.calm)),
            };
            let mut group = Item::new(GROUP + at, Role::Group, label).value(&play.row_words(row));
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
            if row == MenuRow::Size && choices.size == SizeChoice::Custom {
                for (number, row) in (0u32..).zip(NUMBER_ROWS) {
                    let label = ["Wide", "High", "Mines"][number as usize];
                    let id = GROUP + CHOICE_ROWS.len() as u32 + number;
                    let first = NUMBER_BUTTON + 2 * number;
                    let group = Item::new(id, Role::Group, label)
                        .value(&play.row_words(row))
                        .with(Item::new(first, Role::Button, "Fewer"))
                        .with(Item::new(first + 1, Role::Button, "More"));
                    if menu.focus == row {
                        focus = Some(id);
                    }
                    root = root.with(group);
                }
            }
        }
        root = root
            .with(Item::new(BEST, Role::Status, &best_words(play)))
            .with(Item::new(NEW_BOARD, Role::Button, "New board"))
            .with(Item::new(QUIT, Role::Button, "Quit"));
        let focus = match menu.focus {
            MenuRow::NewBoard => Some(NEW_BOARD),
            MenuRow::Quit => Some(QUIT),
            _ => focus,
        };
        Tree { root, focus }
    }

    fn game_tree(&self) -> Tree {
        let play = &self.play;
        let board = play.board();
        let name = said::board_name(play.board_size().name(), board.kind());
        let strip = format!(
            "{name}. {}. {}",
            said::mines_left(board.mines_left()),
            said::clock(play.tenths())
        );
        let mut root = Item::new(WINDOW, Role::Window, "Mine Mosaic")
            .with(Item::new(STRIP, Role::Status, "Status").value(&strip))
            .with(Item::new(MENU_BUTTON, Role::Button, "Menu"));
        let mut focus = Some(TILE);
        if play.screen() == Screen::Paused {
            focus = None;
        } else {
            let at = play.cursor();
            let tile = Item::new(TILE, Role::Image, &said::tile(at, board.shown(at)));
            root = root.with(Item::new(BOARD, Role::Group, "Board").with(tile));
        }
        if let Some(card) = play.card() {
            let mut words = vec![card.subtitle.clone()];
            words.extend(card.big.clone());
            words.extend(card.badge.clone());
            let mut alert = Item::new(CARD, Role::Alert, &card.title).value(&words.join(". "));
            for (index, label) in (0u32..).zip(&card.names) {
                alert = alert.with(Item::new(CARD_BUTTON + index, Role::Button, label));
            }
            focus = Some(CARD_BUTTON + play.card_focus() as u32);
            root = root.with(alert);
        }
        Tree { root, focus }
    }

    /// Draws what changed since the last frame and returns the rectangles
    /// it changed.
    fn paint(&mut self, canvas: &mut Canvas<'_>, view: &View) -> Vec<Rect> {
        if view.whole {
            self.painter.forget();
        }
        self.painter.paint(&self.play, canvas, &*view.letters, view.scheme, view.scale.per_unit())
    }
}

/// The best times of the chosen board as the reader says them.
fn best_words(play: &Play) -> String {
    let choices = &play.menu().choices;
    let name = said::board_name(choices.size.name(), choices.kind());
    let Some(standing) = play.menu_standing() else {
        return "Custom boards keep no times".to_owned();
    };
    if standing.best.is_empty() {
        return format!("{name}: no times yet");
    }
    let times: Vec<String> = standing
        .best
        .iter()
        .map(|time| format!("{}, {}", said::clock(time.tenths), records::date_words(time.day)))
        .collect();
    format!("{name}: best times {}", times.join("; "))
}

/// What standard error says of a records file that could not be read and
/// was kept at `path`.
#[must_use]
pub fn set_aside_words(path: &Path) -> String {
    format!("mosaic: the times file could not be read; it is kept as {}", path.display())
}

impl Mosaic {
    /// Does what the window must do after something happened.
    fn apply(wants: &Wants, window: &mut Window) {
        if let Some(full) = wants.full_screen {
            window.full_screen(full);
        }
        if let Some(units) = wants.resize {
            window.resize(units);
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

impl window::Game for Mosaic {
    fn heard(&mut self, heard: Heard, window: &mut Window) {
        let wants = self.hear(&heard, window.view(), Instant::now());
        Mosaic::apply(&wants, window);
    }

    fn due(&self) -> Option<Instant> {
        Mosaic::due(self)
    }

    fn run_due(&mut self, now: Instant, window: &mut Window) {
        let wants = self.advance(window.view(), now);
        Mosaic::apply(&wants, window);
    }

    fn animating(&self) -> bool {
        Mosaic::animating(self)
    }

    fn paint(&mut self, canvas: &mut Canvas<'_>, view: &View) -> Vec<Rect> {
        Mosaic::paint(self, canvas, view)
    }

    fn describe(&self) -> Tree {
        Mosaic::describe(self)
    }

    fn done(&self) -> bool {
        self.quit()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Duration;

    use game_kit::keys::Key;
    use game_kit::random::Random;
    use game_kit::window::{Button, Scale, Scheme};
    use window_frame::letters::Fixed;

    use super::*;
    use crate::board::{Shown, Size, Tile};
    use crate::paint::window_size;
    use crate::records::Records;

    fn view() -> View {
        View {
            scale: Scale::ONE,
            pixels: (476, 520),
            units: (476, 520),
            scheme: Scheme::Dark,
            full: false,
            whole: false,
            letters: Rc::new(Fixed::new()),
        }
    }

    /// A folder of the test's own to keep records in.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("mosaic-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn mosaic_in(folder: &Path, records: Records) -> Mosaic {
        let shape = records.last.size.size().map_or(Size::Medium.shape(), Size::shape);
        let play =
            Play::new(records, Random::seeded(5), window_size(shape), Instant::now(), 20_000);
        Mosaic::new(play, Store::at(folder, records::FILE_NAME))
    }

    fn small_records() -> Records {
        let mut records = Records::default();
        records.last.size = SizeChoice::Small;
        records
    }

    fn fresh(name: &str) -> Mosaic {
        mosaic_in(&folder(name), small_records())
    }

    fn hear(mosaic: &mut Mosaic, heard: &Heard) -> Wants {
        mosaic.hear(heard, &view(), Instant::now())
    }

    fn key(mosaic: &mut Mosaic, key: Key) -> Wants {
        hear(mosaic, &Heard::Key { key, down: true })
    }

    fn asked(mosaic: &mut Mosaic, node: u32) -> Wants {
        hear(mosaic, &Heard::Asked { node, action: Action::Press })
    }

    fn ids(item: &Item, found: &mut Vec<u32>) {
        found.push(item.id);
        for within in &item.items {
            ids(within, found);
        }
    }

    fn assert_unique(mosaic: &Mosaic, what: &str) {
        let mut found = Vec::new();
        ids(&mosaic.describe().root, &mut found);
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

    #[test]
    fn keys_go_to_the_game_down_and_up() {
        let mut mosaic = fresh("keys");
        let start = mosaic.play.cursor();
        hear(&mut mosaic, &Heard::Key { key: Key::RIGHT, down: false });
        assert_eq!(mosaic.play.cursor(), start, "a key coming up moves nothing");
        let wants = key(&mut mosaic, Key::RIGHT);
        assert!(wants.redraw);
        let moved = Tile { x: start.x + 1, y: start.y };
        assert_eq!(mosaic.play.cursor(), moved);
        // The reader hears the move from the tree's tile, renamed.
        assert!(wants.say.is_empty());
        let tree = mosaic.describe();
        let tile = find(&tree.root, TILE).expect("the tile is in the tree");
        assert_eq!(tile.name, said::tile(moved, mosaic.play.board().shown(moved)));
        assert_eq!(tree.focus, Some(TILE));
    }

    #[test]
    fn f11_asks_for_full_screen_and_back() {
        let mut mosaic = fresh("f11");
        assert_eq!(key(&mut mosaic, Key::F11).full_screen, Some(true));
        let mut full = view();
        full.full = true;
        let heard = Heard::Key { key: Key::F11, down: true };
        assert_eq!(mosaic.hear(&heard, &full, Instant::now()).full_screen, Some(false));
    }

    #[test]
    fn quitting_from_the_menu_saves_and_ends_the_program() {
        let folder = folder("quit");
        let mut mosaic = mosaic_in(&folder, small_records());
        key(&mut mosaic, Key::ESCAPE);
        let wants = asked(&mut mosaic, QUIT);
        assert!(wants.done && mosaic.quit());
        assert!(folder.join(records::FILE_NAME).exists(), "the records were saved");
    }

    #[test]
    fn closing_or_losing_the_server_saves_and_ends_the_program() {
        for heard in [Heard::Close, Heard::Lost] {
            let folder = folder("close");
            let mut mosaic = mosaic_in(&folder, small_records());
            let wants = hear(&mut mosaic, &heard);
            assert!(wants.done, "{heard:?}");
            assert!(folder.join(records::FILE_NAME).exists());
        }
    }

    #[test]
    fn losing_the_keyboard_or_the_window_pauses_the_game() {
        for heard in [Heard::Keyboard(false), Heard::Minimized(true), Heard::Gone] {
            let mut mosaic = fresh("pause");
            let wants = hear(&mut mosaic, &heard);
            assert_eq!(mosaic.play.screen(), Screen::Paused, "{heard:?}");
            assert!(wants.redraw);
        }
    }

    #[test]
    fn a_click_with_any_button_goes_to_the_board_at_the_pointer() {
        let mut mosaic = fresh("click");
        let area = mosaic.play.layout().tile_area(Tile { x: 0, y: 0 });
        let at = (f64::from(area.x + 4), f64::from(area.y + 4));
        hear(&mut mosaic, &Heard::Button { button: Button::RIGHT, at, down: true });
        assert_eq!(mosaic.play.board().shown(Tile { x: 0, y: 0 }), Shown::Flag);
        hear(&mut mosaic, &Heard::Button { button: Button::RIGHT, at, down: false });
        assert_eq!(
            mosaic.play.board().shown(Tile { x: 0, y: 0 }),
            Shown::Flag,
            "a release does nothing"
        );
        hear(&mut mosaic, &Heard::Moved { at });
        assert_eq!(mosaic.play.pointed(), Some(Tile { x: 0, y: 0 }));
        hear(&mut mosaic, &Heard::PointerLeft);
        assert_eq!(mosaic.play.pointed(), None);
    }

    #[test]
    fn a_changed_view_or_a_returned_server_draws_everything_again() {
        let mut mosaic = fresh("changed");
        mosaic.play.take_redraw();
        assert!(hear(&mut mosaic, &Heard::Changed).redraw);
        assert!(hear(&mut mosaic, &Heard::Back).redraw);
        assert!(!hear(&mut mosaic, &Heard::Keyboard(true)).redraw);
    }

    #[test]
    fn a_new_size_asks_the_window_to_resize_and_the_same_size_does_not() {
        let mut mosaic = fresh("resize");
        key(&mut mosaic, Key::ESCAPE);
        let wants = asked(&mut mosaic, RADIO + 1);
        assert_eq!(wants.resize, Some(window_size(Size::Medium.shape())));
        let wants = asked(&mut mosaic, RADIO + 1);
        assert_eq!(wants.resize, None);
    }

    #[test]
    fn nothing_is_due_until_a_game_starts_and_then_the_next_second_is() {
        let mut mosaic = fresh("due");
        assert!(mosaic.due().is_none() && !mosaic.animating());
        key(&mut mosaic, Key::SPACE);
        assert!(mosaic.due().is_some());
        let far = Instant::now() + Duration::from_secs(1);
        let wants = mosaic.advance(&view(), far);
        assert!(wants.redraw, "the strip shows the next second");
    }

    #[test]
    fn every_screens_items_have_their_own_numbers() {
        let mut mosaic = fresh("unique");
        assert_unique(&mosaic, "playing");
        key(&mut mosaic, Key::ESCAPE);
        assert_unique(&mosaic, "menu");
        for _ in 0..3 {
            key(&mut mosaic, Key::RIGHT);
        }
        assert_unique(&mosaic, "custom menu");
        key(&mut mosaic, Key::ESCAPE);
        key(&mut mosaic, Key::P);
        assert_unique(&mosaic, "paused");
    }

    #[test]
    fn the_menu_has_its_rows_as_groups_of_radios_with_the_chosen_one_checked_and_in_focus() {
        let mut mosaic = fresh("menu tree");
        key(&mut mosaic, Key::ESCAPE);
        let tree = mosaic.describe();
        let size = find(&tree.root, GROUP).unwrap();
        assert_eq!(size.role, Role::Group);
        assert_eq!(size.items.len(), 4);
        assert!(size.items[0].states.contains(&State::Checked));
        assert!(!size.items[1].states.contains(&State::Checked));
        assert_eq!(tree.focus, Some(RADIO));
        assert_eq!(find(&tree.root, GROUP + 1).unwrap().items.len(), 2);
        assert_eq!(find(&tree.root, GROUP + 2).unwrap().items.len(), 2);
        assert_eq!(find(&tree.root, NEW_BOARD).unwrap().role, Role::Button);
        assert_eq!(find(&tree.root, QUIT).unwrap().role, Role::Button);
        assert_eq!(find(&tree.root, BEST).unwrap().role, Role::Status);
        assert!(find(&tree.root, GROUP + 3).is_none(), "Custom's numbers show only for Custom");
        key(&mut mosaic, Key::DOWN);
        assert_eq!(
            mosaic.describe().focus,
            Some(RADIO + ROW_STRIDE + 1),
            "No-guess is the default"
        );
    }

    #[test]
    fn custom_adds_numbers_with_buttons_that_change_them() {
        let mut mosaic = fresh("custom");
        key(&mut mosaic, Key::ESCAPE);
        asked(&mut mosaic, RADIO + 3);
        let tree = mosaic.describe();
        for number in 0..3 {
            let group = find(&tree.root, GROUP + 3 + number).unwrap();
            assert_eq!(group.items.len(), 2);
        }
        let before = mosaic.play.menu().choices.width;
        asked(&mut mosaic, NUMBER_BUTTON + 1);
        assert_eq!(mosaic.play.menu().choices.width, before + 1);
        asked(&mut mosaic, NUMBER_BUTTON);
        asked(&mut mosaic, NUMBER_BUTTON);
        assert_eq!(mosaic.play.menu().choices.width, before - 1);
        asked(&mut mosaic, NUMBER_BUTTON + 5);
        assert_eq!(mosaic.play.menu().choices.mines, 41);
    }

    #[test]
    fn pressing_a_radio_does_what_choosing_it_by_key_does() {
        let mut mosaic = fresh("radio");
        key(&mut mosaic, Key::ESCAPE);
        asked(&mut mosaic, RADIO + ROW_STRIDE);
        assert_eq!(mosaic.play.board().kind(), crate::board::Kind::Classic);
        asked(&mut mosaic, RADIO + 2 * ROW_STRIDE);
        assert!(!mosaic.play.menu().choices.calm);
        asked(&mut mosaic, RADIO + 2 * ROW_STRIDE + 1);
        assert!(mosaic.play.menu().choices.calm);
        asked(&mut mosaic, RADIO + 7 * ROW_STRIDE);
        assert_eq!(
            mosaic.play.screen(),
            Screen::Menu,
            "a number that names no choice does nothing"
        );
    }

    #[test]
    fn pressing_new_board_starts_one_and_closes_the_menu() {
        let mut mosaic = fresh("new board");
        key(&mut mosaic, Key::SPACE);
        key(&mut mosaic, Key::ESCAPE);
        asked(&mut mosaic, NEW_BOARD);
        assert_eq!(mosaic.play.screen(), Screen::Playing);
        assert_eq!(mosaic.play.board().opened(), 0);
    }

    #[test]
    fn in_play_the_tree_has_the_strip_and_the_board_with_the_cursor_tile_named_as_said() {
        let mut mosaic = fresh("game tree");
        let tree = mosaic.describe();
        let strip = find(&tree.root, STRIP).unwrap();
        assert_eq!(strip.role, Role::Status);
        assert!(strip.value.contains("Small"));
        let board = find(&tree.root, BOARD).unwrap();
        assert_eq!(board.role, Role::Group);
        let tile = find(&tree.root, TILE).unwrap();
        assert_eq!(tile.name, "Row 5, column 5, hidden");
        assert_eq!(tree.focus, Some(TILE));
        key(&mut mosaic, Key::F);
        assert_eq!(find(&mosaic.describe().root, TILE).unwrap().name, "Row 5, column 5, flagged");
    }

    #[test]
    fn pressing_the_tile_uncovers_it_and_the_menu_button_opens_the_menu() {
        let mut mosaic = fresh("tile press");
        asked(&mut mosaic, TILE);
        assert!(mosaic.play.board().opened() > 0);
        asked(&mut mosaic, MENU_BUTTON);
        assert_eq!(mosaic.play.screen(), Screen::Menu);
    }

    #[test]
    fn a_paused_game_has_an_alert_with_buttons_and_no_board() {
        let mut mosaic = fresh("paused tree");
        key(&mut mosaic, Key::P);
        let tree = mosaic.describe();
        let card = find(&tree.root, CARD).unwrap();
        assert_eq!(card.role, Role::Alert);
        assert_eq!(card.name, "Paused");
        assert_eq!(card.items.len(), 2);
        assert!(find(&tree.root, BOARD).is_none(), "the covered board is not read");
        assert_eq!(tree.focus, Some(CARD_BUTTON));
        key(&mut mosaic, Key::TAB);
        assert_eq!(mosaic.describe().focus, Some(CARD_BUTTON + 1));
        asked(&mut mosaic, CARD_BUTTON);
        assert_eq!(mosaic.play.screen(), Screen::Playing, "Go on");
    }

    #[test]
    fn the_cards_second_button_press_opens_the_menu_and_the_third_of_a_loss_does_too() {
        let mut mosaic = fresh("card press");
        key(&mut mosaic, Key::P);
        asked(&mut mosaic, CARD_BUTTON + 1);
        assert_eq!(mosaic.play.screen(), Screen::Menu);
        asked(&mut mosaic, CARD_BUTTON + 9);
        assert_eq!(mosaic.play.screen(), Screen::Menu, "a number that is no button does nothing");
    }

    #[test]
    fn a_lost_game_has_three_buttons_and_try_again_plays_the_same_board() {
        let mut records = small_records();
        records.last.no_guess = false;
        let mut mosaic = mosaic_in(&folder("lost"), records);
        let shape = mosaic.play.board().shape();
        for index in 0..shape.tiles() {
            let at = Tile::at(index, shape.width);
            let area = mosaic.play.layout().tile_area(at);
            let at = (f64::from(area.x + 4), f64::from(area.y + 4));
            hear(&mut mosaic, &Heard::Button { button: Button::LEFT, at, down: true });
            if mosaic.play.screen() != Screen::Playing {
                break;
            }
        }
        let tree = mosaic.describe();
        assert_eq!(find(&tree.root, CARD).unwrap().items.len(), 3, "{:?}", mosaic.play.screen());
        assert_unique(&mosaic, "lost");
        asked(&mut mosaic, CARD_BUTTON);
        assert_eq!(mosaic.play.screen(), Screen::Playing);
    }

    #[test]
    fn the_best_times_are_read_for_the_chosen_board() {
        let mut records = small_records();
        records.note_won(Size::Small, crate::board::Kind::NoGuess, 456, 20_789);
        let mut mosaic = mosaic_in(&folder("best"), records);
        key(&mut mosaic, Key::ESCAPE);
        let tree = mosaic.describe();
        let best = find(&tree.root, BEST).unwrap();
        assert_eq!(best.name, "Small, No-guess: best times 0:45.6, Dec 2");
        asked(&mut mosaic, RADIO + 3);
        let tree = mosaic.describe();
        assert_eq!(find(&tree.root, BEST).unwrap().name, "Custom boards keep no times");
    }

    #[test]
    fn a_save_that_cannot_be_made_is_told_once() {
        let folder = folder("unsaved");
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::write(&folder, b"a file where the folder should be").unwrap();
        let mut mosaic = mosaic_in(&folder, small_records());
        let first = hear(&mut mosaic, &Heard::Close);
        assert_eq!(first.trouble.len(), 1, "{first:?}");
        assert!(first.trouble[0].starts_with("mosaic: the times could not be saved"));
        let second = hear(&mut mosaic, &Heard::Close);
        assert!(second.trouble.is_empty());
        std::fs::remove_file(&folder).unwrap();
    }

    #[test]
    fn a_records_file_that_was_set_aside_is_named_in_the_words() {
        let words = set_aside_words(Path::new("/home/ann/.local/mosaic/scores.json.bad"));
        assert!(words.starts_with("mosaic: "));
        assert!(words.ends_with("/home/ann/.local/mosaic/scores.json.bad"));
    }

    #[test]
    fn today_counts_days_since_1970() {
        assert!(today() > 20_000);
    }
}
