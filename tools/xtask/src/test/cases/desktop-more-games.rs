// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's three later games, as a person plays them (ADR 0951),
//! on the same machine as desktop-games: Dukovo's root on a disk, the
//! bundles of Zenith Zappers, Mine Mosaic and Suit Yourself on a second
//! one, as `ob ports` packed them, and the kernel flags *speech* and
//! *reader-log*, so that the case follows what the screen reader says.
//! Alice signs in at the console as the owner and installs the three
//! bundles; each is installed for her, and each prints its version. The
//! host works each game with the keys and reads the screen by the colors
//! of the game's dark look, counting the pixels that have them:
//!
//! - Zenith Zappers opens on its menu, which the reader says as the
//!   window takes the keyboard, with the item that has it: the chosen
//!   speed. Enter starts stage 1, whose number and name the reader says,
//!   and the field shows. P pauses, and the card that says so shows as
//!   the reader says it. Tab takes the keyboard to the card's Menu
//!   button, which the reader says, and Enter presses it: the menu shows.
//!   Alt+F4 closes the window, and the desktop ends with the game's
//!   status. The menu's choices are in the game's own folder;
//! - Mine Mosaic opens on a Medium No-guess board, which the reader
//!   says as the window takes the keyboard, with the tile under the
//!   cursor in its middle. Space uncovers it and the reader says how many
//!   tiles opened. P pauses: the board is covered, and the card shows as
//!   the reader says so. Esc goes on, and Esc again opens the menu, whose
//!   chosen size the reader says. Alt+F4 closes the window, and the game
//!   is counted as played in its own folder;
//! - Suit Yourself opens on its menu with the keyboard on its games,
//!   Klondike chosen, which the reader says. Enter deals a winnable
//!   Klondike game, which the reader says, and the table shows its
//!   cards. Esc goes back to the menu, and Alt+F4 closes the window: the
//!   game under way is saved in its own folder.
//!
//! Nothing was said of an error at her console. What the letters look
//! like is not read: the fonts' drawing is not the games', and a game's
//! drawing is its own unit tests'.

use super::super::*;
use super::help_session::as_root;
use super::desktop_games::{
    LABEL, MACHINE, alice_installs_games, card, pixels_in, pixels_of, said, shown,
};
use crate::screen::Image;

/// The bundles of the three games: their IDs, which start the names of
/// their files on the disk `ob ports` packed them to, and their
/// commands.
pub(crate) const GAMES: [(&str, &str); 3] = [
    ("org.dukovo.zappers", "zappers"),
    ("org.dukovo.mosaic", "mosaic"),
    ("org.dukovo.suits", "suits"),
];

pub(super) const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: MORE_GAMES_FILES, ..bundle_files_disk(32 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-more-games",
    about: "the desktop's three later games, the catalog's bundles org.dukovo.zappers, org.dukovo.mosaic and org.dukovo.suits (ADR 0951): alice installs all three from a disk and each prints its version; Zenith Zappers opens on its menu, which the screen reader says with the item that has the keyboard, Enter starts stage 1 with the reader saying its number and name and the field showing, P pauses with the card showing and the reader saying so, Tab and Enter press the card's Menu button and the menu shows, and Alt+F4 closes the window and ends the desktop with the game's status; Mine Mosaic opens on a board with the reader saying the tile under the cursor, Space uncovers it with the reader saying how many tiles opened, P pauses with the board covered, the card showing and the reader saying so, Esc goes on and Esc again opens the menu with the reader saying its chosen size, and Alt+F4 closes the window with the game counted as played; Suit Yourself opens on its menu with the reader saying its chosen game, Enter deals Klondike with the reader saying so and the cards showing, Esc goes back to the menu, and Alt+F4 closes the window with the game under way saved; each keeps its choices in its own folder; the screen is read by the colors of each game's dark look",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep speech reader-log",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: desktop_more_games,
    disks: DISKS,
    second: None,
};

/// Makes the disk of the games' bundles.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| {
        GAMES.iter().any(|(id, _)| name.starts_with(&format!("{id}-")))
    })
}

/// Zenith Zappers' `ground` (`Look` for the dark scheme in
/// userspace/programs/zappers/src/look.rs), which fills the window behind
/// its menu, and the least of its pixels that show the menu: the window
/// of 468 by 680 units has over 250000 of them; a game has its card's and
/// a margin's, about 60000 at most.
const ZAPPERS_GROUND: [u8; 3] = [0x10, 0x1a, 0x28];
const ZAPPERS_MENU_PIXELS: usize = 180_000;

/// The colors the field goes through, from `field_top` to `field_bottom`
/// (the same look), as the least and the greatest of each part, and the
/// least of their pixels that show the field: it is about 460 by 630
/// pixels, and the drones of the first stage cover little of it. The
/// strip's `pane` is within the same range, about 19000 pixels, and a
/// card's scrim darkens the rest out of it.
const ZAPPERS_FIELD: ([u8; 3], [u8; 3]) = ([0x0f, 0x1a, 0x2a], [0x16, 0x26, 0x3b]);
const ZAPPERS_FIELD_PIXELS: usize = 150_000;

/// Mine Mosaic's `floor` (`look` for the dark scheme in
/// userspace/programs/mosaic/src/look.rs), between the tiles and under
/// the open ones, and the least of its pixels that show the board: a
/// Medium board of 16 by 16 tiles at a scale of 1 has over 28000 of them
/// before a tile is open. A card's cover hides them all.
const MOSAIC_FLOOR: [u8; 3] = [0x0e, 0x18, 0x28];
const MOSAIC_BOARD_PIXELS: usize = 20_000;

/// Mine Mosaic's `pane` (the same look), the ground of its menu and of
/// its status strip, and the least of its pixels that show the menu: the
/// menu has over 60000 of them, the strip alone about 16000.
const MOSAIC_PANE: [u8; 3] = [0x15, 0x22, 0x38];
const MOSAIC_MENU_PIXELS: usize = 45_000;

/// Suit Yourself's `pane` (`look` for the dark scheme in
/// userspace/programs/suits/src/look.rs), the ground of its menu's tiles
/// and rows and of its status strip, and the least of its pixels that
/// show the menu: the menu has over 180000 of them at a scale of 1, the
/// strip about 30000.
const SUITS_PANE: [u8; 3] = [0x15, 0x22, 0x38];
const SUITS_MENU_PIXELS: usize = 120_000;

/// Suit Yourself's `face` (the same look), the face of a card, and the
/// least of its pixels that show a dealt table: a Klondike deal shows
/// seven cards face up, over 80000 pixels of them, and the menu's
/// pictures of tables about 5000.
const SUITS_FACE: [u8; 3] = [0xf7, 0xf4, 0xee];
const SUITS_TABLE_PIXELS: usize = 50_000;

/// Whether the screen shows Zenith Zappers' menu.
fn zappers_menu(image: &Image) -> bool {
    pixels_of(image, ZAPPERS_GROUND) >= ZAPPERS_MENU_PIXELS
}

/// Whether the screen shows Zenith Zappers' field, with no card over it
/// and no menu.
fn zappers_field(image: &Image) -> bool {
    pixels_in(image, ZAPPERS_FIELD) >= ZAPPERS_FIELD_PIXELS && !zappers_menu(image)
}

/// Whether the screen shows Mine Mosaic's board, with no card or menu
/// over it.
fn mosaic_board(image: &Image) -> bool {
    pixels_of(image, MOSAIC_FLOOR) >= MOSAIC_BOARD_PIXELS && !card(image) && !mosaic_menu(image)
}

/// Whether the screen shows Mine Mosaic's menu.
fn mosaic_menu(image: &Image) -> bool {
    pixels_of(image, MOSAIC_PANE) >= MOSAIC_MENU_PIXELS
}

/// Whether the screen shows Suit Yourself's menu.
fn suits_menu(image: &Image) -> bool {
    pixels_of(image, SUITS_PANE) >= SUITS_MENU_PIXELS
}

/// Whether the screen shows a dealt table of Suit Yourself.
fn suits_table(image: &Image) -> bool {
    pixels_of(image, SUITS_FACE) >= SUITS_TABLE_PIXELS && !suits_menu(image)
}

/// Zenith Zappers, from its menu to its end.
fn zappers(vm: &mut Vm) -> Result<(), String> {
    vm.skip_output();
    answer_prompt(vm, "$", "clear; desktop zappers --seed 7; echo \"desktop $?\"")?;
    vm.expect("consoled: the screens are lent to another program")?;

    // The window as it takes the keyboard, and the item that has it: the
    // speed row's chosen choice, as only stage 1 can be started at yet.
    said(vm, "Zenith Zappers, window")?;
    said(vm, "Normal, radio button")?;
    shown(vm, "Zenith Zappers' menu", zappers_menu)?;

    // Enter starts stage 1: the reader says its number and name
    // (`said::stage_start`, with the name of stages/01-first-light.txt),
    // and the field shows.
    vm.press(&["ret"])?;
    said(vm, "Stage 1, First Light")?;
    shown(vm, "Zenith Zappers' field", zappers_field)?;

    // P pauses: the card shows over the darkened field, and the reader
    // says so (`said::paused`).
    vm.press(&["p"])?;
    shown(vm, "the card of a paused game", |image| card(image) && !zappers_field(image))?;
    said(vm, "Paused")?;

    // Tab takes the keyboard from the card's first button, Go on, to its
    // second, which the reader says, and Enter presses it: the menu shows,
    // and the scores are saved.
    vm.press(&["tab"])?;
    said(vm, "Menu, button")?;
    vm.press(&["ret"])?;
    shown(vm, "Zenith Zappers' menu again", zappers_menu)?;

    vm.press(&["alt-f4"])?;
    vm.expect_screen(&["desktop 0"])?;
    vm.expect_screen_without("error")?;

    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {}; echo \"scores $?\"",
            as_root("grep -e '\"speed\"' -e '\"effects\"' /users/.app-data/1000/zappers/scores.json")
        ),
    )?;
    vm.expect_screen(&["\"speed\": \"normal\"", "\"effects\": \"full\"", "scores 0"])
}

/// Mine Mosaic, from its first board to its end.
fn mosaic(vm: &mut Vm) -> Result<(), String> {
    vm.skip_output();
    answer_prompt(vm, "$", "clear; desktop mosaic --seed 7; echo \"desktop $?\"")?;
    vm.expect("consoled: the screens are lent to another program")?;

    // The window as it takes the keyboard, and the item that has it: the
    // tile under the cursor, which starts in the middle of the board
    // (`said::tile`) even though the window opens under the pointer, which
    // takes the cursor only once it moves (`Play::pointer_moved`).
    said(vm, "Mine Mosaic, window")?;
    said(vm, "Row 9, column 9, hidden")?;
    shown(vm, "Mine Mosaic's board", mosaic_board)?;

    // Space uncovers the tile, which a No-guess board keeps clear of mines
    // with the tiles around it, so that a region opens (`said::opened`).
    vm.press(&["spc"])?;
    said(vm, "tiles opened")?;

    // P covers the board and shows the card (`said::paused`); Esc goes on.
    vm.press(&["p"])?;
    shown(vm, "the card of a paused game", |image| {
        card(image) && pixels_of(image, MOSAIC_FLOOR) < MOSAIC_BOARD_PIXELS
    })?;
    said(vm, "Paused")?;
    vm.press(&["esc"])?;
    shown(vm, "Mine Mosaic's board again", mosaic_board)?;

    // Esc opens the menu, with the keyboard on the chosen size.
    vm.press(&["esc"])?;
    said(vm, "Medium, radio button")?;
    shown(vm, "Mine Mosaic's menu", mosaic_menu)?;

    vm.press(&["alt-f4"])?;
    vm.expect_screen(&["desktop 0"])?;
    vm.expect_screen_without("error")?;

    // The menu's size is kept, and the board was counted as played, the
    // only one of any size and kind.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {}; echo \"scores $?\"",
            as_root("grep -e '\"size\"' -e '\"played\": 1' /users/.app-data/1000/mosaic/scores.json")
        ),
    )?;
    vm.expect_screen(&["\"size\": \"medium\"", "\"played\": 1", "scores 0"])
}

/// Suit Yourself, from its menu to a deal and back.
fn suits(vm: &mut Vm) -> Result<(), String> {
    vm.skip_output();
    answer_prompt(vm, "$", "clear; desktop suits --seed 7; echo \"desktop $?\"")?;
    vm.expect("consoled: the screens are lent to another program")?;

    // The window as it takes the keyboard, named with its command since
    // the title does not hold `suits`, and the item that has it: the
    // chosen game of the menu's first row.
    said(vm, "Suit Yourself, suits, window")?;
    said(vm, "Klondike, radio button")?;
    shown(vm, "Suit Yourself's menu", suits_menu)?;

    // Enter deals the chosen game: a winnable Klondike deal, which a
    // search finds on a thread of its own (`said::game_title`).
    vm.press(&["ret"])?;
    said(vm, "Klondike, draw 3, dealt")?;
    shown(vm, "Suit Yourself's table", suits_table)?;

    // Esc goes back to the menu, which keeps the game to resume.
    vm.press(&["esc"])?;
    shown(vm, "Suit Yourself's menu again", suits_menu)?;

    vm.press(&["alt-f4"])?;
    vm.expect_screen(&["desktop 0"])?;
    vm.expect_screen_without("error")?;

    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {}; echo \"game $?\"",
            as_root("grep -e '\"Klondike\"' /users/.app-data/1000/suits/game.json")
        ),
    )?;
    vm.expect_screen(&["\"Klondike\"", "game 0"])
}

fn desktop_more_games(vm: &mut Vm, case: &Case) -> Result<(), String> {
    alice_installs_games(vm, case, &GAMES)?;
    zappers(vm)?;
    mosaic(vm)?;
    suits(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rectangle of one color: its corner, its width and height.
    type Filled = ((usize, usize, usize, usize), [u8; 3]);

    /// A picture `size` wide and high, of the desktop's ground, with
    /// `rects` filled over it in turn.
    fn picture(size: (usize, usize), rects: &[Filled]) -> Image {
        let back = [0x12, 0x16, 0x1f];
        let mut pixels = vec![back; size.0 * size.1];
        for &((x, y, w, h), color) in rects {
            for row in y..y + h {
                pixels[row * size.0 + x..row * size.0 + x + w].fill(color);
            }
        }
        let mut bytes = format!("P6\n{} {}\n255\n", size.0, size.1).into_bytes();
        bytes.extend(pixels.iter().flatten());
        Image::parse_ppm(&bytes).unwrap()
    }

    #[test]
    fn zappers_screens_are_told_apart_by_their_colors() {
        let menu = picture((468, 680), &[((0, 0, 468, 680), ZAPPERS_GROUND)]);
        assert!(zappers_menu(&menu) && !zappers_field(&menu));
        let field = picture((468, 680), &[((4, 40, 460, 630), ZAPPERS_FIELD.1)]);
        assert!(zappers_field(&field) && !zappers_menu(&field));
        let paused = picture(
            (468, 680),
            &[((0, 0, 468, 40), ZAPPERS_FIELD.0), ((80, 250, 300, 170), ZAPPERS_GROUND)],
        );
        assert!(!zappers_field(&paused) && !zappers_menu(&paused));
    }

    use super::super::desktop_games::CARD_TITLE;

    #[test]
    fn mosaics_screens_are_told_apart_by_their_colors() {
        let board = picture((476, 516), &[((14, 54, 448, 448), MOSAIC_FLOOR)]);
        assert!(mosaic_board(&board) && !mosaic_menu(&board));
        let menu = picture(
            (476, 516),
            &[((0, 0, 476, 40), MOSAIC_PANE), ((58, 60, 360, 150), MOSAIC_PANE)],
        );
        assert!(mosaic_menu(&menu) && !mosaic_board(&menu));
        let paused =
            picture((476, 516), &[((0, 0, 476, 40), MOSAIC_PANE), ((100, 250, 60, 1), CARD_TITLE)]);
        assert!(card(&paused) && !mosaic_board(&paused) && !mosaic_menu(&paused));
    }

    #[test]
    fn suits_screens_are_told_apart_by_their_colors() {
        let menu = picture((960, 680), &[((0, 0, 960, 200), SUITS_PANE)]);
        assert!(suits_menu(&menu) && !suits_table(&menu));
        let table = picture(
            (960, 680),
            &[((0, 0, 960, 30), SUITS_PANE), ((20, 220, 700, 140), SUITS_FACE)],
        );
        assert!(suits_table(&table) && !suits_menu(&table));
    }

    #[test]
    fn the_games_are_found_on_the_disk_by_their_ids() {
        let wanted = |name: &str| GAMES.iter().any(|(id, _)| name.starts_with(&format!("{id}-")));
        assert!(wanted("org.dukovo.zappers-1.0.0.dkv"));
        assert!(wanted("org.dukovo.mosaic-1.0.0.dkv"));
        assert!(wanted("org.dukovo.suits-1.0.0.dkv"));
        assert!(!wanted("org.dukovo.meander-1.0.0.dkv"));
    }
}
