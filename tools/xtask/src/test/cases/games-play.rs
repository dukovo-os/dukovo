// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's five games, as a person plays them (ADR 1320). Dukovo's
//! root is on a disk, and the games' bundles, as `ob ports` packed them from
//! their projects, are on a second one. The computer starts with the kernel
//! flags *speech* and *reader-log*, so the desktop's screen reader
//! speaks and logs each thing it says, which the case follows. Alice signs
//! in at the console as the owner, grows the root, which has no room for
//! all five, and installs the bundles.
//!
//! Each game is then played with the keys, in the same steps
//! ([`Game`] says what is its own):
//!
//! - it opens on a game that waits for its first key, or, as Suit Yourself
//!   does, on its home page, from which Enter deals one;
//! - the first keys play it, and Escape, which pauses Zenith Zappers first,
//!   shows the home page, where the reader says the button that goes on with
//!   the game;
//! - Enter goes on, and Alt+F4 closes the window in the middle of the game;
//!   the desktop ends with the game's exit status;
//! - opened again, it shows its home page with the game that was left, Enter
//!   goes on with it, and the next keys play it: Meander's snake runs into
//!   the wall, which the reader says, the paddle and the ship go from side
//!   to side for a while, a second tile opens, and a card is turned;
//! - the game under way and what was played are in the game's own folder.
//!
//! Nothing was said of an error at her console. Whether a game shows is
//! read by the strip over it, which no home page has. What the rest looks
//! like is each game's own tests', which compare it with pictures.

use super::super::*;
use super::help_session::as_root;
use crate::screen::Image;

/// The version of the games' bundles, as their projects have it.
pub(super) const VERSION: &str = "2.0.0";

/// The bundles of the games: their IDs, which start the names of their
/// files on the disk `ob ports` packed them to, and their commands.
pub(crate) const GAMES: [(&str, &str); 5] = [
    ("org.dukovo.meander", "meander"),
    ("org.dukovo.mosaic", "mosaic"),
    ("org.dukovo.suits", "suits"),
    ("org.dukovo.rubble", "rubble"),
    ("org.dukovo.zappers", "zappers"),
];

/// The bundles' disk and where Spark mounts it.
const LABEL: &str = "BUNDLES";
pub(super) const VOLUME: &str = "/volumes/vdb";

pub(super) const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: GAMES_FILES, ..bundle_files_disk(128 * 1024, LABEL) },
];

/// The room after the root the image makes, which is 512 MiB: with it the
/// root has 1 GiB, for all five games.
const ROOM_KIB: u64 = 512 * 1024;

/// The disks for all five games, whose root grows.
const ROOMY: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: ROOM_KIB,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    Disk { fat: GAMES_FILES, ..bundle_files_disk(128 * 1024, LABEL) },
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
    name: "games-play",
    about: "the catalog's five games, Meander, Mine Mosaic, Suit Yourself, Rubble Rebound and Zenith Zappers (ADR 1320), installed from their bundles and played with the keys, by the words of the screen reader and the color of the strip over a game: each opens on a game that waits or on its home page, plays, goes home with Escape and on with Enter, is closed in the middle of a game with Alt+F4, which ends the desktop with the game's status, and goes on with that game when it is opened again; what was played is in the game's own folder",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep speech reader-log",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: games_play,
    disks: ROOMY,
    second: None,
};

/// Makes the disk of the games' bundles.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, is_game)
}

/// Whether the bundle file `name` is one of the games'.
pub(crate) fn is_game(name: &str) -> bool {
    GAMES.iter().any(|(id, _)| name.starts_with(&format!("{id}-")))
}

/// What readerd's log starts each thing it says with.
const SAYS: &str = "readerd: says: ";

/// The strip over a game, on the dark look that a system has at first: it is
/// of glass, so its color goes a little by what lies behind the window. A
/// line of it has at least so many of these pixels, and a game that shows at
/// least so many lines. A strip has over 20 lines in the games' own pictures
/// and over 35 on a screen; a home page has none.
const STRIP: ([u8; 3], [u8; 3]) = ([0x18, 0x30, 0x50], [0x1e, 0x39, 0x63]);
const STRIP_WIDTH: usize = 400;
const STRIP_LINES: usize = 15;

/// How long the screen may take to show what a key or a line brought: a
/// frame of a game, drawn without KVM.
const PATIENCE: Duration = Duration::from_secs(30);

/// How long the cards of a new deal may fly.
const DEALT_WITHIN: Duration = Duration::from_secs(3);

/// How long a snake may crawl or a ball fly before the next key: long
/// enough that the game has begun, and too short for it to end.
const A_MOMENT: Duration = Duration::from_millis(300);

/// How often a paddle or a ship goes from one side to the other in the long
/// play.
const TURNS: usize = 12;

/// One game, and what its play has of its own.
struct Game {
    command: &'static str,
    /// What the reader says of its window: the title, and the command where
    /// the title doesn't have it.
    window: &'static str,
    /// Has a game on the screen after the first start.
    opens: fn(&mut Vm) -> Result<(), String>,
    /// Plays it until it has begun.
    begins: fn(&mut Vm) -> Result<(), String>,
    /// Goes on playing after the second start.
    plays: fn(&mut Vm) -> Result<(), String>,
}

const PLAYED: [Game; 5] = [
    Game {
        command: "meander",
        window: "Meander, window",
        opens: waits,
        // The snake heads right already.
        begins: |vm| {
            vm.press(&["right"])?;
            std::thread::sleep(A_MOMENT);
            Ok(())
        },
        plays: |vm| {
            vm.press(&["right"])?;
            said(vm, "You ran into the wall.").map(|_| ())
        },
    },
    Game {
        command: "mosaic",
        window: "Mine Mosaic, window",
        opens: waits,
        // The ring is in the middle of the board, and the first tile and
        // those around it have no mine.
        begins: |vm| {
            vm.press(&["spc"])?;
            said(vm, "tiles are open").map(|_| ())
        },
        // The next closed tile beside an open one.
        plays: |vm| {
            vm.press(&["n"])?;
            said(vm, "closed")?;
            vm.press(&["f"])?;
            said(vm, "Flagged.").map(|_| ())
        },
    },
    Game {
        command: "suits",
        window: "Suit Yourself, suits, window",
        opens: |vm| {
            said(vm, "New deal, button")?;
            vm.press(&["ret"])?;
            // A search finds a game that can be won.
            said(vm, "is dealt.")?;
            std::thread::sleep(DEALT_WITHIN);
            shown(vm, "a dealt table", playing)
        },
        begins: turns_a_card,
        plays: turns_a_card,
    },
    Game {
        command: "rubble",
        window: "Rubble Rebound, window",
        opens: waits,
        begins: |vm| {
            vm.press(&["spc"])?;
            std::thread::sleep(A_MOMENT);
            Ok(())
        },
        plays: from_side_to_side,
    },
    Game {
        command: "zappers",
        window: "Zenith Zappers, window",
        opens: waits,
        begins: |vm| {
            vm.press(&["spc"])?;
            std::thread::sleep(A_MOMENT);
            // Escape pauses this one, with a button to go on there too,
            // before it goes home.
            vm.press(&["esc"])?;
            said(vm, "Go on").map(|_| ())
        },
        plays: from_side_to_side,
    },
];

/// How many pixels of `image` have each part between the least and the
/// greatest of `range`, as a color that goes through the two does.
pub(super) fn pixels_in(image: &Image, range: ([u8; 3], [u8; 3])) -> usize {
    (0..image.height).map(|y| pixels_of_line(image, y, range)).sum()
}

/// The same for the line `y` of `image`.
fn pixels_of_line(image: &Image, y: usize, (least, greatest): ([u8; 3], [u8; 3])) -> usize {
    let within = |&x: &usize| {
        let pixel = image.pixel(x, y);
        (0..3).all(|part| (least[part]..=greatest[part]).contains(&pixel[part]))
    };
    (0..image.width).filter(within).count()
}

/// Whether the screen shows one of the games being played, waiting or
/// paused, and not its home page.
pub(super) fn playing(image: &Image) -> bool {
    let of_strip = |&y: &usize| pixels_of_line(image, y, STRIP) >= STRIP_WIDTH;
    (0..image.height).filter(of_strip).count() >= STRIP_LINES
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

/// Installs the bundles of `games`, by their IDs, for alice, who has the
/// shell, from the case's second disk, which Spark mounts at [`VOLUME`].
pub(super) fn installs<'a>(
    vm: &mut Vm,
    games: impl IntoIterator<Item = &'a str>,
) -> Result<(), String> {
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    for id in games {
        answer_prompt(
            vm,
            "$",
            &format!("clear; bundle install --yes {VOLUME}/{id}-{VERSION}.dkv | grep installed"),
        )?;
        vm.expect_screen(&[&format!("installed {id} {VERSION}, for you")])?;
    }
    Ok(())
}

/// Dukovo's root takes the room after it.
fn grows_root(vm: &mut Vm) -> Result<(), String> {
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 1 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])
}

/// A game that opens on its field, which waits for the first key.
fn waits(vm: &mut Vm) -> Result<(), String> {
    shown(vm, "a game that waits", playing)
}

/// Turns a card of Klondike's stock, which lies at the left end of the top
/// row.
fn turns_a_card(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["home"])?;
    said(vm, "tock")?;
    vm.press(&["spc"])?;
    std::thread::sleep(A_MOMENT);
    Ok(())
}

/// Plays a paddle or a ship for a while: a ball flies or a shot goes with
/// each turn.
fn from_side_to_side(vm: &mut Vm) -> Result<(), String> {
    for turn in 0..TURNS {
        vm.press(&["spc"])?;
        for _ in 0..3 {
            vm.press(&[if turn % 2 == 0 { "left" } else { "right" }])?;
        }
        std::thread::sleep(A_MOMENT);
    }
    shown(vm, "the game that is played", playing)
}

/// Starts the desktop with `game` in it.
fn starts(vm: &mut Vm, game: &Game) -> Result<(), String> {
    vm.skip_output();
    answer_prompt(vm, "$", &format!("clear; desktop {}; echo \"desktop $?\"", game.command))?;
    vm.expect("consoled: the screens are lent to another program")?;
    said(vm, game.window).map(|_| ())
}

/// Closes the window in the middle of the game, with which the desktop ends.
fn closes(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["alt-f4"])?;
    vm.expect_screen(&["desktop 0"])?;
    vm.expect_screen_without("error")
}

/// Goes on with the game that waits on the home page.
fn goes_on(vm: &mut Vm) -> Result<(), String> {
    said(vm, "Go on")?;
    shown(vm, "the home page", |image| !playing(image))?;
    vm.press(&["ret"])?;
    shown(vm, "the game that goes on", playing)
}

/// Plays `game`, closes it and plays on.
fn played(vm: &mut Vm, game: &Game) -> Result<(), String> {
    starts(vm, game)?;
    (game.opens)(vm)?;
    (game.begins)(vm)?;
    vm.press(&["esc"])?;
    goes_on(vm)?;
    closes(vm)?;

    starts(vm, game)?;
    goes_on(vm)?;
    (game.plays)(vm)?;
    closes(vm)?;

    // The game under way, or the results of one that came to its end.
    let folder = format!("/users/.app-data/1000/{}", game.command);
    let kept = format!("test -s {folder}/under-way.toml -o -s {folder}/results.toml");
    answer_prompt(vm, "$", &format!("clear; {}; echo \"kept $?\"", as_root(&kept)))?;
    vm.expect_screen(&["kept 0"])
}

fn games_play(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    grows_root(vm)?;
    installs(vm, GAMES.map(|(id, _)| id))?;
    // readerd speaks from here on, for the desktop's reader as for the
    // console's.
    vm.expect_anywhere(
        "readerd: speaking with eSpeak NG's en voice at 175 words a minute, for the kernel flag speech",
    )?;
    for game in &PLAYED {
        played(vm, game).map_err(|error| format!("{}: {error}", game.command))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The picture `name` of `game`, as its own tests keep it.
    fn picture(game: &str, name: &str) -> Image {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/programs/games");
        let file = folder.join(game).join("tests/golden").join(format!("{name}.png"));
        let bytes = std::fs::read(&file).expect("the game has this picture");
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::STRIP_16 | png::Transformations::EXPAND);
        let mut reader = decoder.read_info().expect("a PNG file");
        let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
        let info = reader.next_frame(&mut pixels).expect("its pixels");
        let samples = info.color_type.samples();
        assert!(samples >= 3, "{}: not a picture in color", file.display());
        let mut ppm = format!("P6\n{} {}\n255\n", info.width, info.height).into_bytes();
        ppm.extend(pixels[..info.buffer_size()].chunks(samples).flat_map(|pixel| &pixel[..3]));
        Image::parse_ppm(&ppm).expect("a picture of the screen")
    }

    #[test]
    fn a_color_and_those_between_two_are_counted() {
        let pixels: Vec<u8> =
            [[0x10, 0x20, 0x30], [0x12, 0x22, 0x32], [0x14, 0x24, 0x34], [0x15, 0x24, 0x34]]
                .concat();
        let image = Image::parse_ppm(&[&b"P6\n4 1\n255\n"[..], &pixels].concat()).unwrap();
        assert_eq!(pixels_in(&image, ([0x12, 0x22, 0x32], [0x12, 0x22, 0x32])), 1);
        assert_eq!(pixels_in(&image, ([0x10, 0x20, 0x30], [0x14, 0x24, 0x34])), 3);
    }

    /// The strip tells each game from its home page, in the pictures that the
    /// games' own tests hold their windows to.
    #[test]
    fn a_game_is_told_from_its_home_page() {
        let games = [
            ("meander", "first-start"),
            ("mosaic", "first-start"),
            ("suits", "klondike"),
            ("rubble", "first-start"),
            ("zappers", "first-start"),
        ];
        for (game, played) in games {
            assert!(playing(&picture(game, played)), "{game}");
            assert!(!playing(&picture(game, "home")), "{game}");
        }
    }

    #[test]
    fn each_game_is_played_and_its_window_has_its_name() {
        for ((_, command), game) in GAMES.iter().zip(&PLAYED) {
            assert_eq!(*command, game.command);
            let folder =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/programs/games");
            let says = std::fs::read_to_string(folder.join(command).join("bundle.toml")).unwrap();
            let name = game.window.split(',').next().unwrap();
            assert!(says.contains(&format!("name = \"{name}\"")), "{command}");
        }
    }

    #[test]
    fn the_games_are_found_on_the_disk_by_their_ids() {
        assert!(is_game("org.dukovo.meander-2.0.0.dkv"));
        assert!(is_game("org.dukovo.suits-2.0.0.dkv"));
        assert!(!is_game("org.dukovo.terminal-1.1.0.dkv"));
    }
}
