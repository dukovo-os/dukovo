// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The terminal, as a person meets it (ADRs 0861 to 0866), a program of
//! the system (ADR 1063). Alice signs in at the console as the owner and
//! starts the desktop with `terminal` in it, nothing installed and
//! nothing asked. The host works it with the
//! keys and the pointer, and reads two things: the system's log, in
//! which `logger` in a tab says which shell a line was typed to, and
//! the screen, pixel for pixel where a colour says enough:
//!
//! - the window shows, with a tab in its title bar: the tab in front
//!   has the ground's colour and joins the text below it, so its place
//!   in the bar is read off the screen;
//! - what is typed reaches a shell on a terminal of its own, which
//!   finds an xterm with 24-bit colour;
//! - Ctrl+Shift+T opens a second tab, in front and to the right of the
//!   first, with another shell on another terminal;
//! - a bar in a 24-bit colour shows in that colour, leaves the screen
//!   when a hundred lines follow it, is back with Ctrl+Shift+Home, among
//!   the lines kept, and gone again with Ctrl+Shift+End;
//! - two clicks select a word, Ctrl+C copies it, and Ctrl+V pastes it
//!   to the shell of the other tab, which Ctrl+Shift+Tab put in front;
//! - a program in a tab puts text on the clipboard by OSC 52, as micro
//!   and lazygit of the catalog do (ADR 0892), and Ctrl+V pastes it;
//! - a line that an app puts at the prompt (ADR 1479) has not run: the
//!   shell of a tab has the terminal's connection for it and no program
//!   in the tab has; over a connection of window-test's own, which stands
//!   in for the app, a line with an end of a line in it is refused, Enter
//!   pressed again and again while the line comes does not run it and one
//!   pressed after that does, and a line for an editor or a question comes
//!   to neither;
//! - `terminal --pane`, which the desktop starts for an app's window
//!   (ADR 1476), ends by itself when it is started by hand;
//! - with the terminal in `title_bars.full` of her windowd.json, the
//!   desktop draws the whole bar and the tabs lie in a row beneath it;
//!   without, they are back in the bar;
//! - the window server is started again, as after an update: the
//!   window is back where it was, Ctrl+Alt+2 and Ctrl+Alt+1 bring
//!   each tab to the front, and both tabs' shells are the ones they
//!   were;
//! - Ctrl+Shift+W closes the tab in front, the other's shell is left,
//!   and `exit` in it ends the terminal, the desktop with it, and her
//!   console shows again.
//!
//! What the letters look like is not read: the fonts' drawing is
//! cosmic-text's and swash's, and a text's colours on the ground are
//! the painter's unit tests'.

use window_frame::Theme;

use super::super::*;
use super::desktop_windows::{CARD_AND_TABLET, REST, click, point};
use crate::screen::Image;

/// The terminal's version, its crate's.
const VERSION: &str = "1.1.0";

pub(super) const DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-terminal",
    about: "the terminal, a program of the system (ADRs 0861 to 0866, 1063): alice starts the desktop with it, nothing installed and nothing asked; its window shows with a tab in the title bar; what is typed reaches a shell on a terminal of its own that finds an xterm with 24-bit colour; Ctrl+Shift+T opens a second tab with another shell; a 24-bit colour shows, scrolls away, and is back among the lines kept; a word selected with two clicks and copied with Ctrl+C is pasted with Ctrl+V into the other tab's shell, and so is what a program copied by OSC 52 (ADR 0892); a line that an app puts at the prompt is there and not run, whatever Enter was pressed for before, comes to no editor and no question, and no program in the tab has the connection it comes over (ADR 1479); with the full title bar chosen in windowd.json the tabs lie beneath the bar, and are back in it without; the window server is started again and the window is back with both tabs and their shells; closing the tabs ends the desktop",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: desktop_terminal,
    disks: DISKS,
    second: None,
};

/// The terminal's ground (its `palette::GROUND`), which no pixel of the
/// desktop or of a window's frame has.
const GROUND: [u8; 3] = [0x0b, 0x12, 0x1d];

/// The 24-bit colour the test has a bar drawn in, as `printf` is given
/// it, and the least of its pixels that count as the bar showing: the
/// bar is 20 cells, and a cell is more than 100 pixels at any size of
/// text.
const BAR: [u8; 3] = [200, 30, 90];
const BAR_PIXELS: usize = 2000;

/// How long the screen may take to show what a key or a line brought:
/// a frame of the terminal's, drawn without KVM.
const PATIENCE: Duration = Duration::from_secs(30);

/// How long the screen is looked at after a key that is pressed until
/// it shows, before the key is pressed again.
const BETWEEN_PRESSES: Duration = Duration::from_secs(2);

/// The rows of ground that begin a column of the terminal's: fewer are
/// a letter's own dark pixels.
const GROUND_ROWS: usize = 4;

/// How much higher than the text the ground starts in the columns of
/// the tab in front, at the least.
const TAB_RISE: usize = 8;

/// The word the test selects, and where in the text it is pressed on,
/// from the corner of the text's ground: in the first line, a few
/// letters in, whatever the padding around the text.
const WORD: &str = "pasteme-4471";
const IN_WORD: (i32, i32) = (40, 20);

/// What a program in a tab puts on the clipboard, and the same in
/// base64, as OSC 52 carries it.
const COPY: &str = "osc-52-7713";
const COPY_BASE64: &str = "b3NjLTUyLTc3MTM=";

/// Writes a script that names the sockets among the descriptors that the shell
/// which runs it was handed.
const SOCKETS: &str = "echo 'for n in $(seq 3 99); do if [ -S /devices/fd/$n ]; then echo $n; \
                       fi; done' > ~/sockets\n";

/// How long after a command of the test's an app puts its line there, so that
/// the test has typed by then what the line is to meet, and how long the test
/// waits for it to have come.
const APP_WAITS: u32 = 3;
const APP_CAME: Duration = Duration::from_secs(5);

/// How often Enter is pressed while a line comes, and how long after the one
/// before: together longer than the line takes to come, and each long before
/// the half second is over that the shell waits for. And how many lines may
/// find an Enter waiting, for which they make room.
const ENTERS: u32 = 50;
const ENTER_TRIES: u32 = 5;
const BETWEEN_ENTERS: Duration = Duration::from_millis(60);

/// What the screen shows of the terminal's window: where its text's
/// ground begins, and the tab in front, whose ground is the same and
/// reaches higher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    /// The first column and the first row of the text's ground.
    text: (usize, usize),
    /// The columns of the tab in front, from the first to past the
    /// last.
    tab: (usize, usize),
    /// The tab's first row.
    tab_top: usize,
}

impl Seen {
    /// Reads the window off `image`: `None` while there is no ground, or
    /// no tab in front above it.
    fn of(image: &Image) -> Option<Seen> {
        // Each column's first row of ground.
        let tops: Vec<Option<usize>> = (0..image.width)
            .map(|x| {
                (0..image.height.saturating_sub(GROUND_ROWS))
                    .find(|&y| (y..y + GROUND_ROWS).all(|y| image.pixel(x, y) == GROUND))
            })
            .collect();
        let left = tops.iter().position(Option::is_some)?;
        // The text's ground begins where most columns' ground does, and
        // the tab's columns begin above that.
        let mut sorted: Vec<usize> = tops.iter().flatten().copied().collect();
        sorted.sort_unstable();
        let text_top = *sorted.chunk_by(|a, b| a == b).max_by_key(|same| same.len())?.first()?;
        let in_tab = |top: &Option<usize>| top.is_some_and(|top| top + TAB_RISE <= text_top);
        let from = tops.iter().position(in_tab)?;
        let to = from + tops[from..].iter().position(|top| !in_tab(top))?;
        let tab_top = tops[from..to].iter().flatten().copied().min()?;
        Some(Seen { text: (left, text_top), tab: (from, to), tab_top })
    }
}

/// How many pixels of `image` have `colour`.
fn pixels_of(image: &Image, colour: [u8; 3]) -> usize {
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| image.pixel(x, y) == colour)
        .count()
}

/// Looks at the screen until `read` finds `what` on it, and gives what
/// it found.
fn shown<T>(vm: &mut Vm, what: &str, read: impl Fn(&Image) -> Option<T>) -> Result<T, String> {
    let until = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = read(&vm.screenshot()?) {
            return Ok(found);
        }
        if Instant::now() >= until {
            return Err(format!("the screen does not show {what}"));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Waits until the screen shows the terminal's window as `fits` has it.
fn window(vm: &mut Vm, what: &str, fits: impl Fn(&Seen) -> bool) -> Result<Seen, String> {
    shown(vm, what, |image| Seen::of(image).filter(&fits))
}

/// The terminal's window once it shows and is the same a moment later:
/// as it stays, not as its first frame may have it.
fn settled(vm: &mut Vm) -> Result<Seen, String> {
    let until = Instant::now() + PATIENCE;
    loop {
        let seen = window(vm, "the terminal's window with a tab in its title bar", |_| true)?;
        std::thread::sleep(Duration::from_millis(700));
        if Seen::of(&vm.screenshot()?) == Some(seen) {
            return Ok(seen);
        }
        if Instant::now() >= until {
            return Err("the terminal's window does not come to rest".to_owned());
        }
    }
}

/// Presses `key`, which brings the tab at one place to the front
/// however often it is pressed, until the screen shows the window as
/// `fits` has it: a key pressed while no window server has the
/// keyboard is nobody's, and the screen keeps the old picture until a
/// new one draws.
fn pressed_until(
    vm: &mut Vm,
    key: &str,
    what: &str,
    fits: impl Fn(&Seen) -> bool,
) -> Result<Seen, String> {
    let until = Instant::now() + PATIENCE;
    loop {
        vm.press(&[key])?;
        let look_until = Instant::now() + BETWEEN_PRESSES;
        while Instant::now() < look_until {
            if let Some(seen) = Seen::of(&vm.screenshot()?).filter(&fits) {
                return Ok(seen);
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        if Instant::now() >= until {
            return Err(format!("the screen does not show {what}"));
        }
    }
}

/// Waits until the bar's colour shows, or does not.
fn bar(vm: &mut Vm, shows: bool) -> Result<(), String> {
    let what = if shows { "the bar in its 24-bit colour" } else { "the text without the bar" };
    shown(vm, what, |image| ((pixels_of(image, BAR) >= BAR_PIXELS) == shows).then_some(()))
}

/// Types `words` and Enter into the tab in front, with a `logger` line
/// before them that starts with `mark`, and gives the rest of that
/// line, which the log has once the shell ran it.
fn logged(vm: &mut Vm, mark: &str, words: &str) -> Result<String, String> {
    vm.type_text(&format!("logger {mark} {words}\n"))?;
    let said = format!("alice: {mark} ");
    vm.expect(&said)?;
    let from = vm.cursor;
    vm.expect("\n")?;
    Ok(vm.log().get(from..vm.cursor).unwrap_or_default().trim_end().to_owned())
}

/// The terminal a tab's shell is on, by `mark`: what `tty` says in it.
fn terminal_of(vm: &mut Vm, mark: &str) -> Result<String, String> {
    let said = logged(vm, mark, "$(tty)")?;
    if !said.starts_with("/devices/pts/") {
        return Err(format!("the shell of {mark} is on no terminal: `{said}`"));
    }
    Ok(said)
}

/// Has the app that [`lines_of_an_app`] started put `text` at the prompt in
/// [`APP_WAITS`] seconds. `text` is what printf makes a line of.
fn app_lays(vm: &mut Vm, text: &str) -> Result<(), String> {
    vm.type_text(&format!("(sleep {APP_WAITS}; printf '{text}\\n' > ~/lay) &\n"))
}

/// The lines that an app puts at the prompt of the tab in front (ADR 1479),
/// which is as it was afterwards.
fn lines_of_an_app(vm: &mut Vm) -> Result<(), String> {
    // The shell has the terminal's connection, and what it runs has not.
    let started = logged(vm, "started", "\"$(ps -o args= -p $$)\"")?;
    if !started.contains(" --lines-from ") {
        return Err(format!("the tab's shell takes no lines: `{started}`"));
    }
    vm.type_text(SOCKETS)?;
    let handed = logged(vm, "handed", "$(sh ~/sockets | wc -l)")?;
    if handed != "0" {
        return Err(format!("the tab's shell hands on {handed} sockets to what it runs"));
    }

    // No app of the image puts lines there, so the test's program does, in a
    // shell of its own over the same kind of connection.
    vm.type_text("mkfifo ~/lay; /system/tests/posix/window-test lines ~/lay\n")?;
    vm.expect("lines: a prompt waits")?;
    app_lays(vm, "logger by-app return\\r")?;
    vm.expect("lines: 1 is refused")?;

    // A machine that is slow to draw has an Enter waiting when the line comes,
    // and the shell takes none then.
    let mut number = 2;
    loop {
        app_lays(vm, "logger by-app enter")?;
        for _ in 0..ENTERS {
            vm.press(&["ret"])?;
            std::thread::sleep(BETWEEN_ENTERS);
        }
        let there = format!("lines: {number} is there");
        if vm.expect_first(&[&there, &format!("lines: {number} is busy")])? == 0 {
            break;
        }
        if number > ENTER_TRIES {
            return Err("the shell takes no line between two Enters".to_owned());
        }
        number += 1;
    }
    vm.skip_output();
    vm.keep_picture("line-by-app")?;
    if vm.log().contains("alice: by-app") {
        return Err("a line ran by an Enter that was not meant for it".to_owned());
    }
    vm.press(&["ret"])?;
    vm.expect("alice: by-app enter")?;

    // In an editor the line's letters would be commands, and at a question
    // its first one the answer.
    app_lays(vm, "logger by-app editor")?;
    // Its first key is a letter's: vi has nothing to say first that waits for
    // one, such as that it cannot keep its recovery file.
    vm.type_text("vi ~/note\n")?;
    std::thread::sleep(APP_CAME);
    vm.keep_picture("vi")?;
    vm.type_text("ikept")?;
    vm.press(&["esc"])?;
    vm.type_text(":wq\n")?;
    vm.expect(&format!("lines: {} is busy", number + 1))?;
    let note = logged(vm, "note", "\"$(cat ~/note).\"")?;
    if note != "kept." {
        return Err(format!("the editor wrote `{note}`, and not what was typed in it"));
    }
    app_lays(vm, "logger by-app question")?;
    vm.type_text("read -n 1 -p 'y/n? ' answer\n")?;
    std::thread::sleep(APP_CAME);
    vm.type_text("y")?;
    vm.expect(&format!("lines: {} is busy", number + 2))?;
    let answer = logged(vm, "answer", "$answer")?;
    if answer != "y" {
        return Err(format!("a line for the prompt came to a question: `{answer}`"));
    }
    vm.type_text("exit\n")?;
    terminal_of(vm, "tab-one-again")?;
    for late in ["editor", "question"] {
        if vm.log().contains(&format!("alice: by-app {late}")) {
            return Err(format!("a line for the prompt ran after the {late}"));
        }
    }
    Ok(())
}

/// Waits until the terminal's window shows and stays as it is, for a
/// test that types into it.
pub(super) fn window_shows(vm: &mut Vm) -> Result<(), String> {
    settled(vm).map(|_| ())
}

/// Alice signs in as the owner, and the terminal, a program of the
/// system, runs at once: nothing to install, and nothing asked.
pub(super) fn alice_signs_in_to_the_terminal(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    answer_prompt(vm, "$", "clear; terminal --version; echo \"version $?\"")?;
    vm.expect_screen(&[&format!("terminal {VERSION}"), "version 0"])
}

fn desktop_terminal(vm: &mut Vm, case: &Case) -> Result<(), String> {
    alice_signs_in_to_the_terminal(vm, case)?;

    answer_prompt(vm, "$", "clear; desktop terminal; echo \"desktop $?\"")?;
    // The pointer starts in the screen's middle, over the text: it
    // rests on no window from here on, but to press.
    let first = settled(vm)?;
    point(vm, REST)?;
    let said = logged(vm, "tab-one", "$(tty) $TERM $COLORTERM")?;
    let Some(one) = said.strip_suffix(" xterm-256color truecolor").map(str::to_owned) else {
        return Err(format!("the first tab's shell finds no xterm with 24-bit colour: `{said}`"));
    };

    // A second tab: in front, right of the first, another shell.
    vm.press(&["ctrl-shift-t"])?;
    let second = window(vm, "a second tab in front, right of the first", |seen| {
        seen.tab.0 >= first.tab.1 && seen.tab_top == first.tab_top
    })?;
    let two = terminal_of(vm, "tab-two")?;
    if two == one {
        return Err(format!("both tabs' shells are on {one}"));
    }

    // 24-bit colour, and the lines kept above the screen.
    let [red, green, blue] = BAR;
    vm.type_text(&format!("printf '\\033[48;2;{red};{green};{blue}m%20s\\033[0m\\n'\n"))?;
    bar(vm, true)?;
    vm.type_text("seq 1 100\n")?;
    bar(vm, false)?;
    vm.press(&["ctrl-shift-home"])?;
    bar(vm, true)?;
    vm.press(&["ctrl-shift-end"])?;
    bar(vm, false)?;

    // A word of the first line, selected by two clicks and copied. The
    // log's line says the shell has written the word by then.
    vm.type_text(&format!("clear; echo {WORD}; logger written now\n"))?;
    vm.expect("alice: written now")?;
    let word = (second.text.0 as i32 + IN_WORD.0, second.text.1 as i32 + IN_WORD.1);
    click(vm, word)?;
    click(vm, word)?;
    point(vm, REST)?;
    vm.press(&["ctrl-c"])?;
    // Pasted to the first tab's shell, behind what is typed there.
    vm.press(&["ctrl-shift-tab"])?;
    window(vm, "the first tab in front again", |seen| seen.tab == first.tab)?;
    vm.type_text("logger pasted ")?;
    vm.press(&["ctrl-v"])?;
    vm.type_text("\n")?;
    vm.expect(&format!("alice: pasted {WORD}"))?;

    // A program's own copy (OSC 52), written as the catalog's editor
    // writes one: the clipboard cleared, then set, each ended by ST. It
    // is pasted as the word was, and no program is given it to read.
    vm.type_text(&format!(
        "printf '\\033]52;c;!\\033\\\\\\033]52;c;{COPY_BASE64}\\033\\\\'; logger copied now\n"
    ))?;
    vm.expect("alice: copied now")?;
    vm.type_text("logger pasted ")?;
    vm.press(&["ctrl-v"])?;
    vm.type_text("\n")?;
    vm.expect(&format!("alice: pasted {COPY}"))?;

    lines_of_an_app(vm)?;

    // The desktop alone starts one for an app's window. By hand it is told of
    // no pane, shows no window and ends.
    vm.type_text("terminal --pane 2>~/alone; logger \"alone $? $(cat ~/alone)\"\n")?;
    vm.expect("alice: alone 1 terminal: no window server had this terminal started for an app")?;

    // The whole bar is the desktop's for the terminal, and the tabs
    // lie beneath it; then it is shared again.
    vm.type_text(
        "mkdir -p ~/.config; echo '{\"title_bars\":{\"full\":[\"org.dukovo.terminal\"]}}' > \
         ~/.config/windowd.json; pkill -USR1 -x desktop\n",
    )?;
    let beneath = Theme::basic().bar as usize / 2;
    window(vm, "the tabs in a row beneath the desktop's bar", |seen| {
        seen.tab_top >= first.tab_top + beneath
    })?;
    vm.type_text("echo '{}' > ~/.config/windowd.json; pkill -USR1 -x desktop\n")?;
    window(vm, "the tabs in the title bar again", |seen| *seen == first)?;

    // The window server is started again, as after an update. The
    // screen keeps the old picture, with the first tab in front, until
    // the new one draws; the second tab in front is a picture of the
    // new window server's, after a key that reached the terminal in
    // it. The window is where it was, and each tab's shell is the one
    // it was.
    vm.skip_output();
    vm.type_text("pkill -USR2 -x desktop\n")?;
    vm.expect("consoled: the screens are lent to another program")?;
    pressed_until(vm, "ctrl-alt-2", "the window back, with the second tab in front", |seen| {
        *seen == second
    })?;
    let again = terminal_of(vm, "two-again")?;
    if again != two {
        return Err(format!("the second tab's shell was on {two}, and is on {again}"));
    }
    vm.press(&["ctrl-alt-1"])?;
    window(vm, "the first tab in front", |seen| *seen == first)?;
    let again = terminal_of(vm, "one-again")?;
    if again != one {
        return Err(format!("the first tab's shell was on {one}, and is on {again}"));
    }

    // The tab in front closed by its key: the second tab is the only
    // one, in the first one's place, with its own shell. That shell's
    // end closes the last tab: the terminal ends, and the desktop with
    // it.
    vm.press(&["ctrl-shift-w"])?;
    window(vm, "one tab, in front", |seen| *seen == first)?;
    let left = terminal_of(vm, "left")?;
    if left != two {
        return Err(format!("the first tab was closed, and the shell left is on {left}, not {two}"));
    }
    vm.type_text("exit\n")?;
    vm.expect_screen(&["desktop 0"])?;
    // The terminal lost a window server on the way and found the next:
    // nothing was said of that at the console the desktop was started
    // from.
    vm.expect_screen_without("error")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rectangle of one colour: its corner, its width and height.
    type Filled = ((usize, usize, usize, usize), [u8; 3]);

    /// A picture `size` wide and high, of the desktop's ground, with
    /// `rects` filled over it in turn.
    fn picture(size: (usize, usize), rects: &[Filled]) -> Image {
        let back = [0x12, 0x16, 0x1f];
        let mut pixels = vec![back; size.0 * size.1];
        for &((x, y, w, h), colour) in rects {
            for row in y..y + h {
                pixels[row * size.0 + x..row * size.0 + x + w].fill(colour);
            }
        }
        let mut bytes = format!("P6\n{} {}\n255\n", size.0, size.1).into_bytes();
        bytes.extend(pixels.iter().flatten());
        Image::parse_ppm(&bytes).unwrap()
    }

    #[test]
    fn the_tab_in_front_is_read_off_the_screen_by_its_ground() {
        let text = ((20, 50, 100, 60), GROUND);
        // No window, and a window whose tab is not in front of its text.
        assert_eq!(Seen::of(&picture((160, 120), &[])), None);
        assert_eq!(Seen::of(&picture((160, 120), &[text])), None);
        // A tab above the text's ground, and letters in the text.
        let letters = ((30, 51, 40, 3), [0xd0, 0xd0, 0xd0]);
        let tab = ((40, 30, 25, 20), GROUND);
        let seen = Seen::of(&picture((160, 120), &[text, tab, letters])).unwrap();
        assert_eq!(seen, Seen { text: (20, 50), tab: (40, 65), tab_top: 30 });
        // A few dark rows are no ground.
        let speck = ((90, 10, 3, GROUND_ROWS - 1), GROUND);
        assert_eq!(Seen::of(&picture((160, 120), &[text, tab, letters, speck])), Some(seen));
    }

    #[test]
    fn a_colour_s_pixels_are_counted() {
        let image = picture((64, 64), &[((4, 4, 10, 5), BAR), ((30, 30, 2, 2), BAR)]);
        assert_eq!(pixels_of(&image, BAR), 54);
        assert_eq!(pixels_of(&image, GROUND), 0);
    }
}
