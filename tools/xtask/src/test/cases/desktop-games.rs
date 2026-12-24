// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two games of the desktop, as a person plays them (ADR 0950).
//! Dukovo's root is on a disk, and the bundles of Meander and Rubble
//! Rebound on a second one, as `ob ports` packed them. The computer
//! starts with the kernel flags *speech* and *reader-log*, so the
//! desktop's screen reader speaks and logs each thing it says, which
//! the case follows. Alice signs in at the console as the owner and
//! installs both bundles; each is installed for her, and each prints its
//! version. The host works each game with the keys and reads the screen
//! by the colors of the game's dark look, counting the pixels that have
//! them:
//!
//! - Meander opens on its menu, which the reader says as the window
//!   takes the keyboard, with the item that has it: Play. Enter starts a
//!   Classic game, and the window server is started again, as after an
//!   update: the window is back, paused, with the card that says so,
//!   which the reader says too. Space goes on and the board shows, a
//!   turning key the snake already heads in starts it, and with no more
//!   keys it runs into the wall: the reader says the cause and the end
//!   of the game, and the game-over card shows;
//! - Enter plays again, which the reader says is ready, Esc pauses, and
//!   Esc in the pause goes back to the menu. Alt+F4 closes the window,
//!   and the desktop ends with the game's exit status. The choices of the
//!   menu are in the game's own folder, in scores.json;
//! - Rubble Rebound opens on its menu, which the reader says in the
//!   same way. Enter starts level 1, whose field and paddle show and
//!   whose number and name the reader says. Space launches the ball, P
//!   pauses, and the card that says so shows as the reader says it. Tab
//!   takes the keyboard to the card's Menu button, which the reader says,
//!   and Enter presses it: the menu shows. Alt+F4 closes the window, and
//!   the choices of the menu are in the game's own folder.
//!
//! Nothing was said of an error at her console. The window server is
//! started again by a program of alice's that waits for Meander's
//! records file, which the game writes as a game starts, as no shell is
//! in reach while the desktop has the screens. When it does, the game
//! pauses, whether its first key came or not, so the case holds however
//! slow the machine is. What the letters look like is not read: the
//! fonts' drawing is not the games', and a game's drawing is its own unit
//! tests'.

use super::super::*;
use super::help_session::as_root;
use crate::screen::Image;

/// The version of the games' bundles, as their recipes have it.
const VERSION: &str = "1.0.0";

/// The bundles of the two games: their IDs, which start the names of
/// their files on the disk `ob ports` packed them to, and their
/// commands.
pub(crate) const GAMES: [(&str, &str); 2] =
    [("org.dukovo.meander", "meander"), ("org.dukovo.rubble", "rubble")];

/// The bundles' disk and where Spark mounts it.
pub(super) const LABEL: &str = "BUNDLES";
pub(super) const VOLUME: &str = "/volumes/vdb";

pub(super) const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: GAMES_FILES, ..bundle_files_disk(32 * 1024, LABEL) },
];

/// The machine's graphics card with its tablet, as the desktop's other
/// tests have it, and the sound card readerd plays on.
pub(super) const MACHINE: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
    "-audiodev",
    "none,id=snd0",
    "-device",
    "virtio-sound-pci,audiodev=snd0",
];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-games",
    about: "the desktop's two games, the catalog's bundles org.dukovo.meander and org.dukovo.rubble (ADR 0950): alice installs both from a disk and each prints its version; Meander opens on its menu, which the screen reader says with the item that has the keyboard, Enter starts a Classic game, the window server is started again and the window is back, paused, with the card and the reader saying so, Space goes on and the board shows, a turning key starts the snake and the wall ends the game with the reader saying the cause and the end and the game-over card showing, Enter plays again with the reader saying it is ready and Esc twice goes back to the menu, and Alt+F4 closes the window and ends the desktop with the game's status; Rubble Rebound opens on its menu, Enter starts level 1 with its field and paddle showing and the reader saying its number and name, Space launches the ball, P pauses with the card showing and the reader saying so, Tab and Enter press the card's Menu button and the menu shows, and Alt+F4 closes the window; both keep their choices in their own folder; the screen is read by the colors of each game's dark look",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep speech reader-log",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: desktop_games,
    disks: DISKS,
    second: None,
};

/// Makes the disk of the games' bundles.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| {
        GAMES.iter().any(|(id, _)| name.starts_with(&format!("{id}-")))
    })
}

/// What readerd's log starts each thing it says with.
const SAYS: &str = "readerd: says: ";

/// Meander's `pane` (`Look::dark` in userspace/programs/meander/src/look.rs),
/// the ground of the menu's box and of the status strip over a game, and
/// the least of its pixels that show the menu: the box is over 70000
/// pixels at a scale of 1, the strip about 30000.
const MEANDER_PANE: [u8; 3] = [0x15, 0x22, 0x38];
const MEANDER_MENU_PIXELS: usize = 50_000;

/// Meander's `check` (`Look::dark` in the same file), the floor's alternate
/// cells, which only a board has, and the least of its pixels that show
/// the board undimmed: a board of 28 by 20 cells of about 24 pixels has
/// 280 cells of them. A card dims the board, so none is left of them.
const MEANDER_CHECK: [u8; 3] = [0x0e, 0x18, 0x28];
const MEANDER_BOARD_PIXELS: usize = 20_000;

/// Rubble Rebound's `ground` (`look` for the dark scheme in
/// userspace/programs/rubble/src/look.rs), which fills the whole window
/// behind its menu, and the least of its pixels that show the menu: the
/// window of 776 by 680 units has over 450000 of them; a game has its
/// card's and a margin's, about 110000 at most.
const RUBBLE_GROUND: [u8; 3] = [0x10, 0x1a, 0x28];
const RUBBLE_MENU_PIXELS: usize = 250_000;

/// The colors the field goes through, from `field_top` to `field_bottom`
/// (the same function), as the least and the greatest of each part, and
/// the least of their pixels that show the field: it is 776 by 597
/// pixels and the first level's bricks leave over half of it open. The
/// status strip's `pane` is within the same range, about 31000 pixels,
/// so a field under a card shows fewer than [`RUBBLE_DIMMED_PIXELS`].
const RUBBLE_FIELD: ([u8; 3], [u8; 3]) = ([0x0f, 0x1a, 0x2a], [0x16, 0x26, 0x3b]);
const RUBBLE_FIELD_PIXELS: usize = 100_000;
const RUBBLE_DIMMED_PIXELS: usize = 60_000;

/// The colors the paddle goes through below its sheen, from
/// `paddle_bottom` to `paddle_top` (the same function), and the least of
/// their pixels that show the paddle: it is about 100 by 15 pixels, and
/// its sheen and rounded ends are outside the range.
const RUBBLE_PADDLE: ([u8; 3], [u8; 3]) = ([0x3d, 0x7c, 0xc0], [0x8f, 0xd0, 0xff]);
const RUBBLE_PADDLE_PIXELS: usize = 300;

/// Both games' `heading` (Meander's `Look::dark`) and `title` (Rubble's
/// `look`) are the color of a card's title, which nothing else draws;
/// the least of its pixels that show a card: the title is in letters of
/// about 21 pixels in a heavy face, whose strokes are whole pixels.
pub(super) const CARD_TITLE: [u8; 3] = [0x9c, 0xd0, 0xff];
const CARD_PIXELS: usize = 40;

/// How long the screen may take to show what a key or a line brought: a
/// frame of a game, drawn without KVM.
const PATIENCE: Duration = Duration::from_secs(30);

/// How many pixels of `image` have `color`.
pub(super) fn pixels_of(image: &Image, color: [u8; 3]) -> usize {
    pixels_in(image, (color, color))
}

/// How many pixels of `image` have each part between the least and the
/// greatest of `range`, as a color that goes through the two does.
pub(super) fn pixels_in(image: &Image, (least, greatest): ([u8; 3], [u8; 3])) -> usize {
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let pixel = image.pixel(x, y);
            (0..3).all(|part| (least[part]..=greatest[part]).contains(&pixel[part]))
        })
        .count()
}

/// Whether the screen shows Meander's menu.
fn meander_menu(image: &Image) -> bool {
    pixels_of(image, MEANDER_PANE) >= MEANDER_MENU_PIXELS
}

/// Whether the screen shows Meander's board, with no card over it.
fn meander_board(image: &Image) -> bool {
    pixels_of(image, MEANDER_CHECK) >= MEANDER_BOARD_PIXELS
}

/// Whether the screen shows Rubble Rebound's menu.
pub(super) fn rubble_menu(image: &Image) -> bool {
    pixels_of(image, RUBBLE_GROUND) >= RUBBLE_MENU_PIXELS
}

/// Whether the screen shows Rubble Rebound's field and paddle, with no
/// card over them and no menu.
fn rubble_field(image: &Image) -> bool {
    pixels_in(image, RUBBLE_FIELD) >= RUBBLE_FIELD_PIXELS
        && pixels_in(image, RUBBLE_PADDLE) >= RUBBLE_PADDLE_PIXELS
        && !rubble_menu(image)
}

/// Whether the screen shows a card: the title's color is on it. Rubble
/// Rebound's field is dimmed under it as well.
pub(super) fn card(image: &Image) -> bool {
    pixels_of(image, CARD_TITLE) >= CARD_PIXELS
}

/// Looks at the screen until `shows` is true of it.
pub(super) fn shown(vm: &mut Vm, what: &str, shows: impl Fn(&Image) -> bool) -> Result<(), String> {
    let until = Instant::now() + PATIENCE;
    loop {
        if shows(&vm.screenshot()?) {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(format!("the screen does not show {what}"));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Waits until readerd says something with `words` in it, and gives all
/// it said then. What it says in between is passed over.
pub(super) fn said(vm: &mut Vm, words: &str) -> Result<String, String> {
    loop {
        let waited = |error| format!("the reader did not say `{words}`: {error}");
        vm.expect(SAYS).map_err(waited)?;
        let from = vm.cursor;
        vm.expect("\n").map_err(waited)?;
        // A name within a sentence stands between marks that show nothing
        // and keep its direction to itself.
        let line = vm.log().get(from..vm.cursor).unwrap_or_default().trim_end().to_owned();
        let line = line.replace(['\u{2068}', '\u{2069}'], "");
        if line.contains(words) {
            return Ok(line);
        }
    }
}

/// Alice signs in at the console as the owner and installs the bundles of
/// `games`, their IDs and commands, from the case's second disk, which
/// Spark mounts at [`VOLUME`]; each prints its version.
pub(super) fn alice_installs_games(
    vm: &mut Vm,
    case: &Case,
    games: &[(&str, &str)],
) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    for &(id, command) in games {
        answer_prompt(
            vm,
            "$",
            &format!("clear; bundle install --yes {VOLUME}/{id}-{VERSION}.dkv | grep installed"),
        )?;
        vm.expect_screen(&[&format!("installed {id} {VERSION}, for you")])?;
        // The command runs in the bundle's sandbox, with the one
        // permission it asked for at install: no question is asked.
        answer_prompt(vm, "$", &format!("clear; {command} --version; echo \"version $?\""))?;
        vm.expect_screen(&[&format!("{command} {VERSION}"), "version 0"])?;
    }
    // readerd speaks from here on, for the desktop's reader as for the
    // console's.
    vm.expect_anywhere(
        "readerd: speaking with eSpeak NG's en voice at 175 words a minute, for the kernel flag speech",
    )
}

/// What alice's second program does: waits until Meander has made its
/// records file, which it does as a game starts (`Play::start`), and
/// starts the window server again. The file is out of her programs' reach
/// (ADR 1099), so she looks for it as an administrator. A program of hers
/// because no shell is in reach while the desktop has the screens and the
/// keys.
const RESTART: &str = "echo \"queen of hearts\" | elevate -S sh -c \"until [ -e \
                       /users/.app-data/1000/meander/scores.json ]; do sleep 1; done\" \
                       > /dev/null 2>&1; pkill -USR2 -x desktop";

/// Meander, from its menu to its end.
fn meander(vm: &mut Vm) -> Result<(), String> {
    vm.skip_output();
    answer_prompt(
        vm,
        "$",
        &format!("clear; cd; sh -c '{RESTART}' & desktop meander --seed 7; echo \"desktop $?\""),
    )?;
    vm.expect("consoled: the screens are lent to another program")?;

    // The window as it takes the keyboard (`Meander::menu_tree` names the
    // window), and the item that has it: the Play button, whose name and
    // role the reader says.
    said(vm, "Meander, window")?;
    said(vm, "Play, button")?;
    shown(vm, "Meander's menu", meander_menu)?;

    // Enter starts a Classic game, and the program above starts the
    // window server again: the window comes back with the game paused,
    // as `Play::focus_lost` has it for a game on or waiting for its first
    // key. The reader says the card's title (`Play::card`) as the window
    // takes the keyboard again. Space goes on, and the board shows.
    vm.press(&["ret"])?;
    shown(vm, "the card of a paused game", card)?;
    said(vm, "Paused")?;
    vm.press(&["spc"])?;
    shown(vm, "Meander's board", meander_board)?;

    // The snake heads right: a key that turns it that way starts it, and
    // it runs into the wall. `said::crashed` and `said::ended` say the
    // cause and the end, `Play::card` shows "Game over".
    vm.press(&["right"])?;
    said(vm, "Hit the wall.")?;
    said(vm, "Game over. Score ")?;
    shown(vm, "the card of a game that is over", card)?;

    // Enter plays again: the reader says what `said::ready` gives
    // `Play::begin`, and the board shows. Esc pauses (`said::paused`),
    // and Esc in the pause goes back to the menu.
    vm.press(&["ret"])?;
    said(vm, "Press an arrow key to start.")?;
    shown(vm, "Meander's board for a second game", meander_board)?;
    vm.press(&["esc"])?;
    said(vm, "Paused.")?;
    shown(vm, "the card of a paused game", card)?;
    vm.press(&["esc"])?;
    shown(vm, "Meander's menu again", meander_menu)?;

    // Alt+F4 closes the window: the game ends, and the desktop with the
    // status of its program.
    vm.press(&["alt-f4"])?;
    vm.expect_screen(&["desktop 0"])?;
    vm.expect_screen_without("error")?;

    // What the menu chose last is in the game's own folder.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {}; echo \"scores $?\"",
            as_root(
                "grep -e '\"mode\"' -e '\"speed\"' -e '\"edges\"' -e '\"board\"' \
                 /users/.app-data/1000/meander/scores.json"
            )
        ),
    )?;
    vm.expect_screen(&[
        "\"mode\": \"classic\"",
        "\"speed\": \"normal\"",
        "\"edges\": \"walls\"",
        "\"board\": \"medium\"",
        "scores 0",
    ])
}

/// Rubble Rebound, from its menu to its end.
fn rubble(vm: &mut Vm) -> Result<(), String> {
    vm.skip_output();
    answer_prompt(vm, "$", "clear; desktop rubble --seed 7; echo \"desktop $?\"")?;
    vm.expect("consoled: the screens are lent to another program")?;

    // The window as it takes the keyboard, and the item that has it: the
    // speed row's chosen choice, which `Rubble::menu_tree` gives the
    // keyboard first.
    said(vm, "Rubble Rebound, window")?;
    said(vm, "Normal, radio button")?;
    shown(vm, "Rubble Rebound's menu", rubble_menu)?;

    // Enter starts level 1: the reader says its number and name
    // (`said::level_start`, with the name of levels/01-arch.txt), and the
    // field and the paddle show.
    vm.press(&["ret"])?;
    said(vm, "Level 1, Arch")?;
    shown(vm, "Rubble Rebound's field and paddle", rubble_field)?;

    // Space launches the ball. P pauses: the card shows, and the reader
    // says so (`said::paused`).
    vm.press(&["spc"])?;
    vm.press(&["p"])?;
    shown(vm, "the card of a paused game", |image| {
        card(image) && pixels_in(image, RUBBLE_FIELD) < RUBBLE_DIMMED_PIXELS
    })?;
    said(vm, "Paused")?;

    // Tab takes the keyboard from the card's first button to its second
    // (`Play::card_key`), which the reader says as it is renamed, and
    // Enter presses it: the menu shows, and the scores are saved.
    vm.press(&["tab"])?;
    said(vm, "Menu, button")?;
    vm.press(&["ret"])?;
    shown(vm, "Rubble Rebound's menu again", rubble_menu)?;

    // Alt+F4 closes the window, and the desktop ends with the status of
    // its program.
    vm.press(&["alt-f4"])?;
    vm.expect_screen(&["desktop 0"])?;
    vm.expect_screen_without("error")?;

    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {}; echo \"scores $?\"",
            as_root(
                "grep -e '\"speed\"' -e '\"shards\"' /users/.app-data/1000/rubble/scores.json"
            )
        ),
    )?;
    vm.expect_screen(&["\"speed\": \"normal\"", "\"shards\": true", "scores 0"])
}

fn desktop_games(vm: &mut Vm, case: &Case) -> Result<(), String> {
    alice_installs_games(vm, case, &GAMES)?;
    meander(vm)?;
    rubble(vm)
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
    fn a_colors_pixels_are_counted() {
        let image = picture((64, 64), &[((4, 4, 10, 5), CARD_TITLE), ((30, 30, 2, 2), CARD_TITLE)]);
        assert_eq!(pixels_of(&image, CARD_TITLE), 54);
        assert_eq!(pixels_of(&image, MEANDER_PANE), 0);
    }

    #[test]
    fn the_colors_between_two_are_counted_with_the_two() {
        let (top, bottom) = RUBBLE_FIELD;
        let middle = [0x12, 0x20, 0x30];
        let outside = [0x10, 0x1a, 0x28];
        let image = picture(
            (32, 32),
            &[
                ((0, 0, 4, 1), top),
                ((0, 1, 4, 1), middle),
                ((0, 2, 4, 1), bottom),
                ((0, 3, 4, 1), outside),
            ],
        );
        assert_eq!(pixels_in(&image, RUBBLE_FIELD), 12);
    }

    #[test]
    fn the_games_screens_are_told_apart_by_their_colors() {
        let menu = picture((400, 300), &[((0, 0, 400, 300), MEANDER_PANE)]);
        assert!(meander_menu(&menu) && !meander_board(&menu) && !card(&menu));
        let board = picture((400, 300), &[((0, 0, 400, 300), MEANDER_CHECK)]);
        assert!(meander_board(&board) && !meander_menu(&board));
        let over = picture((400, 300), &[((0, 0, 60, 1), CARD_TITLE)]);
        assert!(card(&over) && !meander_board(&over));
        // A few letters' worth of the title's color is no card.
        let speck = picture((400, 300), &[((0, 0, CARD_PIXELS - 1, 1), CARD_TITLE)]);
        assert!(!card(&speck));
    }

    #[test]
    fn rubbles_field_needs_the_paddle_and_no_menu() {
        let field = ((0, 0, 400, 300), RUBBLE_FIELD.0);
        let paddle = ((10, 10, 20, 20), RUBBLE_PADDLE.1);
        assert!(rubble_field(&picture((400, 300), &[field, paddle])));
        assert!(!rubble_field(&picture((400, 300), &[field])));
        let menu = picture((600, 500), &[((0, 0, 600, 500), RUBBLE_GROUND)]);
        assert!(rubble_menu(&menu) && !rubble_field(&menu));
    }

    #[test]
    fn the_games_are_found_on_the_disk_by_their_ids() {
        let wanted = |name: &str| GAMES.iter().any(|(id, _)| name.starts_with(&format!("{id}-")));
        assert!(wanted("org.dukovo.meander-1.0.0.dkv"));
        assert!(wanted("org.dukovo.rubble-1.0.0.dkv"));
        assert!(!wanted("org.dukovo.terminal-1.1.0.dkv"));
    }
}
