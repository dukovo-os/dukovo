// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Suit Yourself on the desktop: what the window's events do to the game,
//! the clock that runs it, the files kept after it, the words the screen
//! reader hears and the tree it reads.
//!
//! [`Suits`] holds the game's [`Play`], the [`Painter`] and the two stores
//! (`stats.json` and `game.json`). Its plain methods take what was heard
//! and say what the window must do ([`Wants`]), so that every flow runs in
//! the tests below with no window; the `game_kit::window::Game` impl at the
//! end only applies those answers to the window. The screen reader's items
//! are numbered by part, so that a press (`Heard::Asked`) finds what it
//! names: the numbers are the constants at the top. When a key or a press
//! does the wrong thing, look at [`Suits::hear`]; when the reader says the
//! wrong thing, at [`Suits::describe`] and `said`.

use std::path::Path;
use std::time::{Duration, Instant};

use game_kit::scores::Store;
use game_kit::window::{self, Action, Button, Heard, Item, Role, State, Tree, View, Window};
use window_frame::{Canvas, Rect};

use crate::layout::{StripButton, strip_buttons};
use crate::paint::Painter;
use crate::play::{MenuRow, Play, Request, Screen};
use crate::rules::{PileId, PileKind};
use crate::said;
use crate::session::Kind;

const WINDOW: u32 = 1;
const STRIP: u32 = 2;
const TABLE: u32 = 3;
const CARD: u32 = 4;
const DEALING: u32 = 5;
/// The first button of a card; the others follow it.
const CARD_BUTTON: u32 = 10;
/// The first button of the strip; the others follow in the order of
/// [`STRIP_BUTTONS`].
const STRIP_BUTTON: u32 = 20;
/// The first pile of the table; a pile has the number `PILE + 32 * kind +
/// number`, a kind having at most 32 piles.
const PILE: u32 = 100;
const PILE_STRIDE: u32 = 32;
/// The first card of the first pile: a face-up card has the number `CARD_ITEM
/// + CARD_STRIDE * pile + its place among the face-up cards`.
const CARD_ITEM: u32 = 1000;
const CARD_STRIDE: u32 = 128;
/// The first menu group; a row's group has the number `GROUP` plus the
/// row's number.
const GROUP: u32 = 10;
/// The first menu button, as the groups are numbered.
const BUTTON: u32 = 40;
/// The first radio of the first row; a row's choice has the number
/// `RADIO + ROW_STRIDE * row + choice`.
const RADIO: u32 = 100;
const ROW_STRIDE: u32 = 8;

/// The strip's buttons by number.
const STRIP_BUTTONS: [StripButton; 5] = StripButton::ALL;

/// The piles' kinds by number.
const KINDS: [PileKind; 5] =
    [PileKind::Stock, PileKind::Waste, PileKind::Foundation, PileKind::Cell, PileKind::Column];

/// What the window must do after something was heard.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Wants {
    /// Whether to draw again.
    pub redraw: bool,
    /// Whether to fill the screen (`Some(true)`) or go back to a window
    /// of the usual size (`Some(false)`).
    pub full_screen: Option<bool>,
    /// What to tell a screen reader, oldest first, if one listens.
    pub say: Vec<String>,
    /// What to write on standard error.
    pub trouble: Vec<String>,
    /// Whether the program is done.
    pub done: bool,
}

/// Suit Yourself as a game of the window.
#[derive(Debug)]
pub struct Suits {
    play: Play,
    painter: Painter,
    stats: Store,
    games: Store,
    /// The time the game's own clock started at.
    origin: Instant,
    done: bool,
    /// Whether a failure to save was told already: it is told once for
    /// each file, not at each save.
    told: [bool; 2],
}

fn pile_number(id: PileId) -> u32 {
    PILE_STRIDE * KINDS.iter().position(|&kind| kind == id.kind).unwrap_or(0) as u32
        + u32::from(id.number)
}

fn pile_of(number: u32) -> Option<PileId> {
    let kind = *KINDS.get((number / PILE_STRIDE) as usize)?;
    Some(PileId::new(kind, u8::try_from(number % PILE_STRIDE).ok()?))
}

impl Suits {
    /// The game `play`, keeping its files in `stats` and `games`, at
    /// `now`.
    #[must_use]
    pub fn new(play: Play, stats: Store, games: Store, now: Instant) -> Suits {
        Suits {
            play,
            painter: Painter::new(),
            stats,
            games,
            origin: now,
            done: false,
            told: [false; 2],
        }
    }

    /// How long the game's own clock has run at `now`.
    fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.origin)
    }

    /// What the program does when `heard` happens in a window of `view`,
    /// at `now`.
    pub fn hear(&mut self, heard: &Heard, view: &View, now: Instant) -> Wants {
        self.play.advance(self.elapsed(now));
        match heard {
            Heard::Key { key, down: true } => self.play.key_down(*key),
            Heard::Key { key, down: false } => self.play.key_up(*key),
            Heard::Keyboard(false) | Heard::Minimized(true) | Heard::Gone => {
                self.play.set_away(true);
            }
            Heard::Keyboard(true) | Heard::Minimized(false) => self.play.set_away(false),
            Heard::Moved { at } => self.play.pointer_moved(at.0 as f32, at.1 as f32),
            Heard::Button { button: Button::LEFT, at, down: true } => {
                self.play.pointer_pressed(at.0 as f32, at.1 as f32);
            }
            Heard::Button { button: Button::LEFT, at, down: false } => {
                self.play.pointer_released(at.0 as f32, at.1 as f32);
            }
            Heard::Button { button: Button::RIGHT, at, down: true } => {
                self.play.pointer_secondary(at.0 as f32, at.1 as f32);
            }
            Heard::Changed => self.play.resize(view.units.0 as f32, view.units.1 as f32),
            Heard::Back => {
                self.painter.forget();
                self.play.set_away(false);
            }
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
            if let Some(offset) = node.checked_sub(RADIO) {
                let row = MenuRow::ALL.get((offset / ROW_STRIDE) as usize);
                if let Some(&row) = row.filter(|row| !row.is_button()) {
                    self.play.pick(row, (offset % ROW_STRIDE) as usize);
                }
            } else if let Some(row) =
                node.checked_sub(BUTTON).and_then(|at| MenuRow::ALL.get(at as usize))
            {
                self.play.activate(*row);
            }
        } else if let Some(index) = node.checked_sub(CARD_BUTTON).filter(|index| *index < 4) {
            self.play.press_card_button(index as usize);
        } else if let Some(button) =
            node.checked_sub(STRIP_BUTTON).and_then(|at| STRIP_BUTTONS.get(at as usize))
        {
            self.play.press_strip(*button);
        } else if let Some(offset) = node.checked_sub(CARD_ITEM) {
            let slot = offset / CARD_STRIDE;
            let place = (offset % CARD_STRIDE) as usize;
            if let Some(id) = pile_of(slot) {
                let up = self
                    .play
                    .board()
                    .and_then(|board| board.session.table().get(id))
                    .map_or(0, super::rules::Pile::up_count);
                self.play.press_pile(id, up.saturating_sub(place));
            }
        } else if let Some(id) = node.checked_sub(PILE).and_then(pile_of) {
            self.play.press_pile(id, 1);
        }
    }

    /// Answers what the game asked for after something happened: the
    /// requests it queued and whether to draw again. `everything` says the
    /// view changed, which draws again whatever the game thinks.
    fn settle(&mut self, view: &View, everything: bool) -> Wants {
        let mut wants = Wants::default();
        let (mut stats, mut games) = (false, false);
        for request in self.play.take_requests() {
            match request {
                Request::Quit => self.done = true,
                Request::ToggleFullScreen => wants.full_screen = Some(!view.full),
                Request::SaveRecords => stats = true,
                Request::SaveGame => games = true,
                Request::Say(words) => wants.say.push(words),
            }
        }
        if stats {
            wants.trouble.extend(self.save_stats());
        }
        if games {
            wants.trouble.extend(self.save_game());
        }
        wants.redraw = self.play.take_redraw() || everything;
        wants.done = self.done;
        wants
    }

    /// Saves the statistics, merging in what another copy saved. Returns
    /// what to say on standard error: a file that could not be read and
    /// was set aside, or a save that failed (said once).
    fn save_stats(&mut self) -> Option<String> {
        match self.stats.save(self.play.records_mut()) {
            Ok(None) => None,
            Ok(Some(path)) => Some(set_aside_words(&path)),
            Err(error) if !self.told[0] => {
                self.told[0] = true;
                Some(format!("suits: the statistics could not be saved: {error}"))
            }
            Err(_) => None,
        }
    }

    /// Saves the game under way, or empties the file when there is none.
    fn save_game(&mut self) -> Option<String> {
        let mut saved = self.play.saved_game();
        match self.games.save(&mut saved) {
            Ok(None) => None,
            Ok(Some(path)) => Some(set_aside_words(&path)),
            Err(error) if !self.told[1] => {
                self.told[1] = true;
                Some(format!("suits: the game could not be saved: {error}"))
            }
            Err(_) => None,
        }
    }

    /// When the game next has something to do on its own.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        self.play.due().map(|due| self.origin + due)
    }

    /// Runs what is due by `now`.
    pub fn advance(&mut self, view: &View, now: Instant) -> Wants {
        self.play.advance(self.elapsed(now));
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
        if self.play.screen() == Screen::Menu { self.menu_tree() } else { self.table_tree() }
    }

    fn menu_tree(&self) -> Tree {
        let play = &self.play;
        let choices = play.choices();
        let rows = play.rows();
        let focus_row = rows.get(play.focus()).copied();
        let mut root = Item::new(WINDOW, Role::Window, "Suit Yourself");
        let mut focus = None;
        for &row in &rows {
            if row.is_button() {
                let id = BUTTON + row.number();
                root = root.with(Item::new(id, Role::Button, row.label()));
                if focus_row == Some(row) {
                    focus = Some(id);
                }
                continue;
            }
            let chips = row.chips(choices);
            let mut group = Item::new(GROUP + row.number(), Role::Group, row.label())
                .value(&play.row_words(row));
            for (index, name) in (0u32..).zip(&chips) {
                let id = RADIO + ROW_STRIDE * row.number() + index;
                let mut radio = Item::new(id, Role::Radio, name);
                if row == MenuRow::Games {
                    let kind = Kind::ALL[index as usize];
                    let other = crate::records::Choices { game: kind, ..*choices };
                    radio = radio.value(&said::tile_stats(&play.records().stat(&other.stat_key())));
                }
                if index as usize == row.selected(choices) {
                    radio = radio.state(State::Checked);
                    if focus_row == Some(row) {
                        focus = Some(id);
                    }
                }
                group = group.with(radio);
            }
            root = root.with(group);
        }
        Tree { root, focus }
    }

    fn table_tree(&self) -> Tree {
        let play = &self.play;
        let mut root = Item::new(WINDOW, Role::Window, "Suit Yourself");
        let Some(board) = play.board() else {
            root = root.with(Item::new(DEALING, Role::Status, "Dealing"));
            return Tree { root, focus: Some(DEALING) };
        };
        let kind = board.kind();
        let title = said::game_title(board.session.deal());
        root = root.with(
            Item::new(STRIP, Role::Status, "Status")
                .value(&said::strip(&title, &board.strip_numbers())),
        );
        for (button, _) in strip_buttons(play.size().0) {
            let at = STRIP_BUTTONS.iter().position(|&one| one == button).unwrap_or(0) as u32;
            root = root.with(Item::new(STRIP_BUTTON + at, Role::Button, button.label()));
        }
        let table = board.session.table();
        let mut piles = Item::new(TABLE, Role::Group, "Table");
        // The peaks and the pyramid have a place for each of their 28
        // cards, most of which a player cannot use: the tree lists the
        // piles beside them and the places with a free card.
        let free = board.session.game().free_piles();
        let sparse = matches!(kind, Kind::TriPeaks | Kind::Pyramid);
        for pile in table.piles() {
            if sparse && pile.id().kind == PileKind::Column && !free.contains(&pile.id()) {
                continue;
            }
            let slot = pile_number(pile.id());
            // The cursor's pile tells how many cards it takes, which the
            // reader says as Up and Down change it.
            let depth = if pile.id() == board.cursor { board.depth } else { 1 };
            let value = said::value(kind, pile, depth);
            let mut item = Item::new(PILE + slot, Role::Group, &said::pile_name(kind, pile.id()))
                .value(&value);
            // A place of the peaks or the pyramid holds one card, which its
            // value says already.
            let one_card_place = sparse && pile.id().kind == PileKind::Column;
            for (place, slot_card) in
                pile.cards().iter().filter(|slot| slot.up && !one_card_place).enumerate()
            {
                item = item.with(Item::new(
                    CARD_ITEM + CARD_STRIDE * slot + place as u32,
                    Role::Label,
                    &said::card_name(slot_card.card),
                ));
            }
            piles = piles.with(item);
        }
        root = root.with(piles);
        let mut focus = Some(PILE + pile_number(board.cursor));
        if let Some(card) = &board.card {
            let mut words = vec![card.subtitle.clone()];
            words.extend(card.lines.iter().map(|(name, number)| format!("{name} {number}")));
            words.extend(card.badge.clone());
            let mut alert = Item::new(CARD, Role::Alert, &card.title).value(&words.join(". "));
            for (at, label) in (0u32..).zip(&card.buttons) {
                alert = alert.with(Item::new(CARD_BUTTON + at, Role::Button, label));
            }
            focus = Some(CARD_BUTTON + card.focus as u32);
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
        let at = self.elapsed(now).max(self.play.time());
        self.painter.paint(
            &self.play,
            canvas,
            &*view.letters,
            view.scheme,
            view.scale.per_unit(),
            at,
        )
    }
}

/// What standard error says of a file that could not be read and was kept
/// at `path`.
#[must_use]
pub fn set_aside_words(path: &Path) -> String {
    format!("suits: a file could not be read; it is kept as {}", path.display())
}

impl Suits {
    /// Does what the window must do after something happened.
    fn apply(wants: &Wants, window: &mut Window) {
        if let Some(full) = wants.full_screen {
            window.full_screen(full);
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

impl window::Game for Suits {
    fn heard(&mut self, heard: Heard, window: &mut Window) {
        let wants = self.hear(&heard, window.view(), Instant::now());
        Suits::apply(&wants, window);
    }

    fn due(&self) -> Option<Instant> {
        Suits::due(self)
    }

    fn run_due(&mut self, now: Instant, window: &mut Window) {
        let wants = self.advance(window.view(), now);
        Suits::apply(&wants, window);
    }

    fn animating(&self) -> bool {
        Suits::animating(self)
    }

    fn paint(&mut self, canvas: &mut Canvas<'_>, view: &View) -> Vec<Rect> {
        Suits::paint(self, canvas, view, Instant::now())
    }

    fn describe(&self) -> Tree {
        Suits::describe(self)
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
    use game_kit::window::{Scale, Scheme};
    use window_frame::letters::Fixed;

    use super::*;
    use crate::records::{self, Records, Saved};

    fn view() -> View {
        View {
            scale: Scale::ONE,
            pixels: (960, 680),
            units: (960, 680),
            scheme: Scheme::Dark,
            full: false,
            whole: false,
            letters: Rc::new(Fixed::new()),
        }
    }

    /// A folder of the test's own to keep files in.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("suits-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn suits_in(folder: &Path, saved: Option<crate::records::Game>) -> Suits {
        let mut records = Records::default();
        records.last.winnable = false;
        records.last.animations = false;
        let play =
            Play::new(records, saved, game_kit::random::Random::seeded(5), Some(5), (960.0, 680.0));
        Suits::new(
            play,
            Store::at(folder, records::STATS_FILE),
            Store::at(folder, records::GAME_FILE),
            Instant::now(),
        )
    }

    fn fresh(name: &str) -> Suits {
        suits_in(&folder(name), None)
    }

    fn hear(suits: &mut Suits, heard: &Heard) -> Wants {
        suits.hear(heard, &view(), Instant::now())
    }

    fn key(suits: &mut Suits, key: Key) -> Wants {
        hear(suits, &Heard::Key { key, down: true })
    }

    fn asked(suits: &mut Suits, node: u32) -> Wants {
        hear(suits, &Heard::Asked { node, action: Action::Press })
    }

    fn row(row: MenuRow) -> u32 {
        row.number()
    }

    fn ids(item: &Item, found: &mut Vec<u32>) {
        found.push(item.id);
        for within in &item.items {
            ids(within, found);
        }
    }

    fn assert_unique(suits: &Suits, what: &str) {
        let mut found = Vec::new();
        ids(&suits.describe().root, &mut found);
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
        let mut suits = fresh("keys");
        hear(&mut suits, &Heard::Key { key: Key::ENTER, down: false });
        assert_eq!(suits.play.screen(), Screen::Menu, "a key coming up chooses nothing");
        let wants = key(&mut suits, Key::ENTER);
        assert!(wants.redraw);
        assert_eq!(suits.play.screen(), Screen::Table);
    }

    #[test]
    fn f11_asks_for_full_screen_and_back() {
        let mut suits = fresh("f11");
        assert_eq!(key(&mut suits, Key::F11).full_screen, Some(true));
        let mut full = view();
        full.full = true;
        let heard = Heard::Key { key: Key::F11, down: true };
        assert_eq!(suits.hear(&heard, &full, Instant::now()).full_screen, Some(false));
    }

    #[test]
    fn quitting_from_the_menu_saves_and_ends_the_program() {
        let folder = folder("quit");
        let mut suits = suits_in(&folder, None);
        let wants = asked(&mut suits, BUTTON + row(MenuRow::Quit));
        assert!(wants.done && suits.quit());
        assert!(folder.join(records::STATS_FILE).exists(), "the statistics were saved");
    }

    #[test]
    fn closing_or_losing_the_server_saves_and_ends_the_program() {
        for heard in [Heard::Close, Heard::Lost] {
            let folder = folder("close");
            let mut suits = suits_in(&folder, None);
            key(&mut suits, Key::ENTER);
            key(&mut suits, Key::SPACE);
            let wants = hear(&mut suits, &heard);
            assert!(wants.done, "{heard:?}");
            assert!(folder.join(records::STATS_FILE).exists());
            assert!(folder.join(records::GAME_FILE).exists());
        }
    }

    #[test]
    fn a_game_is_saved_on_losing_the_keyboard_and_comes_back_when_the_program_starts_again() {
        let folder = folder("resume");
        let mut suits = suits_in(&folder, None);
        key(&mut suits, Key::ENTER);
        key(&mut suits, Key::S);
        let wants = hear(&mut suits, &Heard::Keyboard(false));
        assert!(wants.trouble.is_empty());
        let table = suits.play.board().unwrap().session.table().clone();
        let loaded = Store::at(&folder, records::GAME_FILE).load::<Saved>().unwrap();
        let again = suits_in(&folder, loaded.records.game);
        assert_eq!(again.play.screen(), Screen::Menu);
        let mut again = again;
        asked(&mut again, BUTTON + row(MenuRow::Resume));
        assert_eq!(*again.play.board().unwrap().session.table(), table);
    }

    #[test]
    fn the_game_file_keeps_the_game_when_it_goes_to_the_menu_and_closes() {
        let folder = folder("emptied");
        let mut suits = suits_in(&folder, None);
        key(&mut suits, Key::ENTER);
        key(&mut suits, Key::ESCAPE);
        let saved = Store::at(&folder, records::GAME_FILE).load::<Saved>().unwrap().records;
        assert!(saved.game.is_some(), "going to the menu keeps the game");
        asked(&mut suits, BUTTON + row(MenuRow::NewDeal));
        key(&mut suits, Key::S);
        hear(&mut suits, &Heard::Close);
        let saved = Store::at(&folder, records::GAME_FILE).load::<Saved>().unwrap().records;
        assert!(saved.game.is_some());
    }

    #[test]
    fn the_menu_presses_choose_and_play() {
        let mut suits = fresh("menu-asked");
        let spider = RADIO + ROW_STRIDE * row(MenuRow::Games) + 1;
        assert!(asked(&mut suits, spider).redraw);
        assert_eq!(suits.play.chosen(), Kind::Spider);
        let four = RADIO + ROW_STRIDE * row(MenuRow::Suits) + 2;
        asked(&mut suits, four);
        assert_eq!(suits.play.choices().suits, crate::cards::SuitCount::Four);
        assert_unique(&suits, "menu");
        asked(&mut suits, BUTTON + row(MenuRow::NewDeal));
        assert_eq!(suits.play.screen(), Screen::Table);
        assert_eq!(suits.play.board().unwrap().kind(), Kind::Spider);
    }

    #[test]
    fn the_menu_tree_has_the_games_as_radios_with_their_statistics_and_the_focus_on_the_row() {
        let suits = fresh("menu-tree");
        let tree = suits.describe();
        let games = find(&tree.root, GROUP + row(MenuRow::Games)).expect("the games");
        assert_eq!(games.items.len(), 5);
        assert!(
            games.items.iter().all(|radio| radio.role == Role::Radio && !radio.value.is_empty())
        );
        assert_eq!(tree.focus, Some(RADIO + ROW_STRIDE * row(MenuRow::Games)));
        let new_deal = find(&tree.root, BUTTON + row(MenuRow::NewDeal)).expect("new deal");
        assert_eq!(new_deal.role, Role::Button);
    }

    #[test]
    fn the_strip_presses_do_what_the_strip_does() {
        let mut suits = fresh("strip");
        key(&mut suits, Key::ENTER);
        let hint = STRIP_BUTTON
            + STRIP_BUTTONS.iter().position(|b| *b == StripButton::Hint).unwrap() as u32;
        let wants = asked(&mut suits, hint);
        assert!(wants.say.iter().any(|words| !words.is_empty()), "a hint is said");
        let menu = STRIP_BUTTON
            + STRIP_BUTTONS.iter().position(|b| *b == StripButton::Menu).unwrap() as u32;
        asked(&mut suits, menu);
        assert_eq!(suits.play.screen(), Screen::Menu);
    }

    #[test]
    fn a_pile_and_a_card_pressed_on_the_tree_pick_the_cards_up() {
        let mut suits = fresh("piles");
        key(&mut suits, Key::ENTER);
        let board = suits.play.board().unwrap();
        let column = (0..7)
            .map(|number| PileId::new(PileKind::Column, number))
            .find(|&id| !board.targets(crate::play::table::Held { from: id, count: 1 }).is_empty())
            .expect("a column whose top card has somewhere to go");
        asked(&mut suits, PILE + pile_number(column));
        let board = suits.play.board().unwrap();
        assert_eq!(board.cursor, column);
        assert!(board.held.is_some());
        asked(&mut suits, PILE + pile_number(column));
        assert!(suits.play.board().unwrap().held.is_none(), "pressing again puts it back");
        asked(&mut suits, CARD_ITEM + CARD_STRIDE * pile_number(column));
        assert_eq!(suits.play.board().unwrap().held.map(|held| held.count), Some(1));
    }

    #[test]
    fn the_table_tree_has_unique_numbers_in_every_game_and_names_no_face_down_card() {
        for kind in Kind::ALL {
            let mut suits = fresh("table-tree");
            suits.play.records_mut().last.game = kind;
            asked(&mut suits, BUTTON + row(MenuRow::NewDeal));
            assert_unique(&suits, &format!("{kind:?}"));
            let board = suits.play.board().unwrap();
            let tree = suits.describe();
            assert_eq!(tree.focus, Some(PILE + pile_number(board.cursor)));
            let cursor = board.session.table().get(board.cursor).unwrap();
            let item = find(&tree.root, PILE + pile_number(board.cursor)).unwrap();
            assert_eq!(item.value, said::value(kind, cursor, board.depth), "what the cursor is on");
            let free = board.session.game().free_piles();
            let sparse = matches!(kind, Kind::TriPeaks | Kind::Pyramid);
            for pile in board.session.table().piles() {
                let one_card_place = sparse && pile.id().kind == PileKind::Column;
                let found = find(&tree.root, PILE + pile_number(pile.id()));
                if one_card_place && !free.contains(&pile.id()) {
                    assert!(found.is_none(), "only free places are listed in {kind:?}");
                    continue;
                }
                let item = found.expect("a pile");
                let up = if one_card_place { 0 } else { pile.up_count() };
                assert_eq!(item.items.len(), up, "only the face-up cards are listed");
                let hidden: Vec<String> = pile
                    .cards()
                    .iter()
                    .filter(|slot| !slot.up)
                    .map(|slot| said::card_name(slot.card))
                    .collect();
                let words = format!("{item:?}");
                for name in hidden {
                    if !pile
                        .cards()
                        .iter()
                        .any(|slot| slot.up && said::card_name(slot.card) == name)
                    {
                        assert!(!words.contains(&name), "{name} is face down in {kind:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_card_is_an_alert_with_buttons_that_press() {
        let mut suits = fresh("alert");
        key(&mut suits, Key::ENTER);
        key(&mut suits, Key::S);
        key(&mut suits, Key::LEFT_CTRL);
        suits.play.key_down(Key::N);
        let tree = suits.describe();
        let alert = find(&tree.root, CARD).expect("the question");
        assert_eq!(alert.role, Role::Alert);
        assert_eq!(alert.items.len(), 2);
        assert_eq!(tree.focus, Some(CARD_BUTTON + 1));
        assert_unique(&suits, "card");
        asked(&mut suits, CARD_BUTTON + 1);
        assert!(find(&suits.describe().root, CARD).is_none());
    }

    #[test]
    fn the_keyboard_going_away_pauses_and_the_timer_waits() {
        let mut suits = fresh("pause");
        key(&mut suits, Key::ENTER);
        let start = Instant::now();
        suits.advance(&view(), start + Duration::from_secs(3));
        hear(&mut suits, &Heard::Keyboard(false));
        assert_eq!(suits.due(), None, "nothing is due while the window has no keyboard");
        let before = suits.play.board().unwrap().seconds();
        suits.advance(&view(), start + Duration::from_secs(60));
        assert_eq!(suits.play.board().unwrap().seconds(), before);
        hear(&mut suits, &Heard::Keyboard(true));
        assert!(suits.due().is_some());
    }

    #[test]
    fn the_pointer_plays_through_the_events_of_the_window() {
        let mut suits = fresh("pointer");
        key(&mut suits, Key::ENTER);
        let board = suits.play.board().unwrap();
        let layout = board.layout(suits.play.size());
        let point = layout.card_frame(PileId::new(PileKind::Stock, 0), 0).unwrap().middle();
        let at = (f64::from(point.0), f64::from(point.1));
        let wants = hear(&mut suits, &Heard::Button { button: Button::LEFT, at, down: true });
        hear(&mut suits, &Heard::Button { button: Button::LEFT, at, down: false });
        assert!(wants.redraw);
        assert_eq!(
            suits.play.board().unwrap().session.game().moves_made(),
            1,
            "the stock was turned"
        );
        hear(&mut suits, &Heard::Moved { at });
    }

    #[test]
    fn the_view_changing_or_coming_back_draws_everything() {
        let mut suits = fresh("changed");
        assert!(hear(&mut suits, &Heard::Changed).redraw);
        assert!(hear(&mut suits, &Heard::Back).redraw);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_told_once_it_is_set_aside() {
        let path = Path::new("/x/stats.json.bad");
        assert!(set_aside_words(path).contains("/x/stats.json.bad"));
    }

    #[test]
    fn the_game_asks_the_window_for_the_next_second() {
        let mut suits = fresh("due");
        key(&mut suits, Key::ENTER);
        assert!(suits.due().is_some());
        assert!(!suits.animating(), "animations are off");
    }
}
