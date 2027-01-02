// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window of the terminal holds, as a screen reader is told it
//! (dukovo-accessibility(7), ADR 0885).
//!
//! A window is its row of tabs and the screen of the tab in front. The
//! screen is a `terminal`: its rows as they show, where its cursor is,
//! and what its program wrote since the reader was last told, which is
//! what a reader says of a terminal (ADR 0324). Nothing is built while
//! no reader listens.
//!
//! What a program wrote is told from what the screen shows, not from
//! what the program sent ([`wrote`]): a shell's line editor that draws
//! its line again for each key has written nothing new, and a reader
//! that heard the line once does not hear it again. The consoles'
//! reader hears a console the same way (consoled(8)).
//!
//! A full-screen program may name what has its focus itself, with
//! `OSC 7700` (ADR 0325). Its drawing is then not told as writing, and
//! the name is passed on to be said ([`Names`]).

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;
use reading::tree::{Node, Role, Say, State, Update};
use window_protocols::accessibility::UPDATE_MOST;
use window_protocols::shell::Progress;

use crate::tab::Heard;

/// The numbers of the window's own nodes, and of the first tab's: each
/// tab has one for its place in the row and one for its screen.
const WINDOW: u32 = 1;
const ROW: u32 = 2;
const TABS: u32 = 100;

/// How many bytes of an `OSC` string are kept: a name to say is short,
/// and what is longer is cut.
const NAME_MOST: usize = 4096;

/// How many bytes of a control sequence's parameters are kept: the
/// modes that matter here take a few.
const PARAMETERS_MOST: usize = 32;

const ESCAPE: u8 = 0x1b;
const BELL: u8 = 0x07;
/// The two bytes that end any sequence where they come.
const CANCEL: u8 = 0x18;
const SUBSTITUTE: u8 = 0x1a;

/// The node of the place in the row of the tab `number`.
pub fn tab_id(number: u32) -> u32 {
    TABS.saturating_add(number.saturating_mul(2))
}

/// The node of the screen of the tab `number`.
fn screen_id(number: u32) -> u32 {
    tab_id(number).saturating_add(1)
}

/// Where in what a program writes the scan for names is.
#[derive(Debug, Default)]
enum Scan {
    /// In text, or in a sequence that names nothing.
    #[default]
    Text,
    /// After the escape character.
    Escape,
    /// In an operating system command, with its bytes so far.
    Command(Vec<u8>),
    /// After an escape character in one, which ends it if a backslash
    /// follows.
    CommandEscape(Vec<u8>),
    /// In a control sequence, with its parameters so far.
    Control(Vec<u8>),
}

/// What a tab's program names for a screen reader (`OSC 7700`, ADR
/// 0325) and how far it says it is (`OSC 9;4`), found in what the program
/// writes.
///
/// The terminal's screen takes no notice of these sequences, so the bytes
/// are scanned for them here: for those two commands, for a shell's marks
/// of a command's end and of its prompt (`OSC 133`), for the modes that
/// leave the alternate screen, and for a full reset. Everything else is
/// passed over.
#[derive(Debug, Default)]
pub struct Names {
    scan: Scan,
    /// What was named last, until it is taken.
    named: Option<String>,
    /// Whether the program names what it shows itself: from its first
    /// name until it leaves the alternate screen, as a full-screen
    /// program does as it ends, or resets the terminal.
    itself: bool,
    /// How far the program says it is, and how much of 1000 is done.
    progress: (Progress, u32),
}

impl Names {
    /// Whether the program names what it shows itself.
    pub fn itself(&self) -> bool {
        self.itself
    }

    /// How far the program says it is, and how much of 1000 is done.
    pub fn progress(&self) -> (Progress, u32) {
        self.progress
    }

    /// What the program named since this was last asked.
    pub fn take(&mut self) -> Option<String> {
        self.named.take()
    }

    /// Takes in `bytes`, which the program wrote.
    pub fn hear(&mut self, bytes: &[u8]) {
        let mut rest = bytes;
        while let Some((&byte, after)) = rest.split_first() {
            rest = after;
            self.scan = match std::mem::take(&mut self.scan) {
                Scan::Text => {
                    // Most of what a program writes is text: it is
                    // passed over to the next escape character at once.
                    let Some(escape) =
                        std::iter::once(&byte).chain(rest).position(|b| *b == ESCAPE)
                    else {
                        return;
                    };
                    rest = &rest[escape..];
                    Scan::Escape
                }
                Scan::Escape => self.escaped(byte),
                Scan::Command(mut command) => match byte {
                    BELL => self.command(&command),
                    ESCAPE => Scan::CommandEscape(command),
                    CANCEL | SUBSTITUTE => Scan::Text,
                    _ => {
                        if command.len() < NAME_MOST {
                            command.push(byte);
                        }
                        Scan::Command(command)
                    }
                },
                Scan::CommandEscape(command) => match byte {
                    b'\\' => self.command(&command),
                    // Another sequence began in its place.
                    _ => self.escaped(byte),
                },
                Scan::Control(mut parameters) => match byte {
                    0x20..=0x3f if parameters.len() < PARAMETERS_MOST => {
                        parameters.push(byte);
                        Scan::Control(parameters)
                    }
                    // Longer than any that matters here.
                    0x20..=0x3f => Scan::Text,
                    0x40..=0x7e => {
                        self.control(&parameters, byte);
                        Scan::Text
                    }
                    ESCAPE => Scan::Escape,
                    CANCEL | SUBSTITUTE => Scan::Text,
                    // A control character within a sequence is done by
                    // the screen, and the sequence goes on.
                    _ => Scan::Control(parameters),
                },
            };
        }
    }

    /// What follows the escape character and `byte`.
    fn escaped(&mut self, byte: u8) -> Scan {
        match byte {
            b']' => Scan::Command(Vec::new()),
            b'[' => Scan::Control(Vec::new()),
            ESCAPE => Scan::Escape,
            // A full reset.
            b'c' => {
                (self.named, self.itself) = (None, false);
                self.progress = (Progress::None, 0);
                Scan::Text
            }
            _ => Scan::Text,
        }
    }

    /// The operating system command `command` ended.
    fn command(&mut self, command: &[u8]) -> Scan {
        if let Some(said) = command.strip_prefix(b"9;4;") {
            self.progress = progress_said(said, self.progress.1).unwrap_or(self.progress);
        }
        // A command is done, or the shell waits at its prompt: a program
        // that was interrupted never says that it is no further.
        if matches!(command.strip_prefix(b"133;"), Some([b'A' | b'D'] | [b'A' | b'D', b';', ..])) {
            self.progress = (Progress::None, 0);
        }
        let text = match command.strip_prefix(b"7700") {
            Some([]) => Some(&[][..]),
            Some([b';', text @ ..]) => Some(text),
            _ => None,
        };
        if let Some(text) = text {
            let text = String::from_utf8_lossy(text);
            self.named = Some(text.chars().filter(|c| !c.is_control()).collect());
            self.itself = true;
        }
        Scan::Text
    }

    /// The control sequence of `parameters` ended with the byte `last`.
    fn control(&mut self, parameters: &[u8], last: u8) {
        // A program that leaves the alternate screen has ended: what
        // comes next is told by what it writes again.
        let Some(modes) = parameters.strip_prefix(b"?").filter(|_| last == b'l') else { return };
        let leaves = |mode: &[u8]| matches!(mode, b"47" | b"1047" | b"1049");
        if modes.split(|byte| *byte == b';').any(leaves) {
            self.itself = false;
        }
    }
}

/// What the parameters `said` of an `OSC 9;4` sequence, a state and a
/// percentage, say of a program that was `done` of 1000; none for a state
/// that is not one. A failure or a pause without a percentage is of what
/// was done.
fn progress_said(said: &[u8], done: u32) -> Option<(Progress, u32)> {
    let mut parts = std::str::from_utf8(said).ok()?.split(';');
    let state = parts.next()?;
    let percent = parts.next().and_then(|percent| percent.parse::<u32>().ok());
    let kind = match state {
        "0" => return Some((Progress::None, 0)),
        "1" => Progress::Normal,
        "2" => Progress::Failed,
        "3" => return Some((Progress::Busy, 0)),
        "4" => Progress::Paused,
        _ => return None,
    };
    Some((kind, percent.map_or(done, |percent| percent.min(100) * 10)))
}

/// The rows of a screen as text, and where its cursor is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    /// Each row, without the blanks at its end.
    pub lines: Vec<String>,
    /// How many cells a row has.
    pub columns: usize,
    /// The cursor's row, and its place among the row's characters.
    pub caret: (usize, usize),
}

/// The rows of `screen` as it is now, whatever of what it keeps the
/// view shows: a reader reads what the program writes to.
pub fn rows(screen: &Term<Heard>) -> Rows {
    let grid = screen.grid();
    let cursor = grid.cursor.point;
    let cursor_row = usize::try_from(cursor.line.0).unwrap_or(0);
    let mut caret = (cursor_row, 0);
    let mut lines = Vec::with_capacity(screen.screen_lines());
    for row in 0..screen.screen_lines() {
        let Ok(line) = i32::try_from(row) else { break };
        let cells = &grid[Line(line)];
        let mut text = String::new();
        let mut count = 0;
        for column in 0..screen.columns() {
            let cell = &cells[Column(column)];
            // The second half of a wide character is no character.
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            if row == cursor_row && column == cursor.column.0 {
                caret.1 = count;
            }
            text.push(if cell.c.is_control() { ' ' } else { cell.c });
            count += 1;
        }
        text.truncate(text.trim_end().len());
        lines.push(text);
    }
    Rows { lines, columns: screen.columns(), caret }
}

/// How many rows the screen moved up between `before`, whose cursor
/// was on the row `old_row`, and `after`: the least by which every row
/// above the cursor's that still shows is as it was. With none of
/// them left to tell by, the cursor's own row tells, which a program
/// adds to as the screen scrolls and does not take from. Where nothing
/// tells, the screen was drawn anew where it stood.
fn scrolled(before: &Rows, after: &Rows, old_row: usize) -> usize {
    let same = |row: usize, by: usize| after.lines.get(row - by) == before.lines.get(row);
    let kept = |by: usize| {
        if by < old_row {
            return (by..old_row).all(|row| same(row, by));
        }
        let old = before.lines.get(old_row).map_or("", String::as_str);
        !old.is_empty() && after.lines.first().is_some_and(|first| first.starts_with(old))
    };
    (0..=old_row).find(|by| kept(*by)).unwrap_or(0)
}

/// The places of the first and the last character in which the row `new` is
/// not as the row `old` in its place was.
fn changed(old: &str, new: &[char]) -> Option<(usize, usize)> {
    let old: Vec<char> = old.chars().collect();
    let differs = |at: &usize| old.get(*at).unwrap_or(&' ') != new.get(*at).unwrap_or(&' ');
    let first = (0..new.len()).find(differs)?;
    Some((first, (first..new.len()).rev().find(differs).unwrap_or(first)))
}

/// The characters `text` without the blanks they end in, if any is left.
fn seen(text: &[char]) -> Option<String> {
    let text: String = text.iter().collect();
    Some(text.trim_end().to_owned()).filter(|text| !text.trim().is_empty())
}

/// What of the row `new` is not as the row `old` in its place was, and
/// the place of its first character in the row: from the first
/// character that differs to the last, or nothing when that is blank.
fn new_text(old: &str, new: &str) -> Option<(usize, String)> {
    let new: Vec<char> = new.chars().collect();
    let (first, last) = changed(old, &new)?;
    Some((first, seen(&new[first..=last])?))
}

/// What of the row `new` is not as the row `old` in its place was, in
/// whole words: of two lines that have nothing to do with each other, some
/// characters are the same by chance.
fn new_words(old: &str, new: &str) -> Option<String> {
    let new: Vec<char> = new.chars().collect();
    let (first, last) = changed(old, &new)?;
    seen(&new[first..=last])?;
    let from = new[..first].iter().rposition(|c| *c == ' ').map_or(0, |blank| blank + 1);
    let to = new[last..].iter().position(|c| *c == ' ').map_or(new.len(), |blank| last + blank);
    seen(&new[from..to])
}

/// How many characters the row `line` has, without the blanks it ends
/// in.
fn length(line: &str) -> usize {
    line.trim_end().chars().count()
}

/// The blanks a program wrote on the cursor's row, which the screen
/// does not tell from cells that were never written: those between
/// where that row's text or the cursor ended in `before` and the text
/// that is new on it, `new`, and those the cursor of `after` stands
/// past the row's text by. Returns the row's new text with them, if
/// there is any of either.
///
/// So a typed line keeps the blanks between its words however the
/// typing falls into what the reader is told, and a typed blank is
/// heard when it is typed. A cursor that a key moved over the blanks
/// a row ends in is heard as blanks written, which is what it is on.
fn with_blanks(
    before: &Rows,
    after: &Rows,
    old_row: usize,
    was_on: usize,
    new: Option<(usize, String)>,
) -> Option<String> {
    let old = length(before.lines.get(old_row).map_or("", String::as_str));
    let now = length(after.lines.get(was_on).map_or("", String::as_str));
    // Where the row ended before, by its text or by the cursor past it.
    let ended = old.max(before.caret.1);
    let stays = after.caret.0 == was_on;
    let past = if now > old { now } else { now.max(ended) };
    let after_it = if stays { after.caret.1.saturating_sub(past) } else { 0 };
    let (before_it, text) = match new {
        Some((first, text)) => (first.saturating_sub(ended), text),
        None => (0, String::new()),
    };
    let text = format!("{}{text}{}", " ".repeat(before_it), " ".repeat(after_it));
    Some(text).filter(|text| !text.is_empty())
}

/// The line ends of a cursor that moved down with nothing written, by
/// `down` rows: a program ended a line, as a shell does when Enter is
/// typed, if the cursor is at the start of a row with nothing on it or
/// under it. A cursor that an editor moved onto a row of its text
/// wrote nothing.
fn line_ends(after: &Rows, down: usize) -> String {
    let under = after.lines.get(after.caret.0..).unwrap_or_default();
    let ended = down > 0 && after.caret.1 == 0 && under.iter().all(|line| line.trim().is_empty());
    if ended { "\n".repeat(down) } else { String::new() }
}

/// What a program wrote to a screen that showed `before` and shows
/// `after`, as a stream with its line ends, which is how a reader
/// hears a terminal: the text that is new on each row, from the first
/// row with any, or from the row the cursor was on if that is higher,
/// to the last. A row with nothing new is an empty line, so that what
/// was written on the cursor's row before is a line of its own. The
/// last line has no end when it is on the cursor's row, where the
/// program may go on writing.
///
/// What was written on the cursor's row before ends first, too, when
/// what is new begins above that row, or the cursor left the row and
/// its text is gone: the screen was cleared, or the program draws
/// where it likes. No other text goes on with that line, and so the
/// words of the other rows are told whole ([`new_words`]).
///
/// Rows that moved up as the screen scrolled are not new
/// ([`scrolled`]). A screen of another size shows what it held laid
/// out anew, of which nothing is new. The blanks of the cursor's row
/// are told by where the cursor is ([`with_blanks`]), and a line that
/// ended with nothing after it by where the cursor went
/// ([`line_ends`]).
pub fn wrote(before: &Rows, after: &Rows) -> String {
    if (before.lines.len(), before.columns) != (after.lines.len(), after.columns) {
        return String::new();
    }
    let old_row = before.caret.0.min(before.lines.len().saturating_sub(1));
    let by = scrolled(before, after, old_row);
    // The row of `after` that the cursor was on.
    let was_on = old_row - by;
    // Whether the line that was on it goes on, or stands there as it ended.
    let line = before.lines.get(old_row).map_or("", String::as_str);
    let goes_on =
        after.caret.0 == was_on || after.lines.get(was_on).is_some_and(|now| now.starts_with(line));
    let news = after.lines.iter().enumerate().map(|(row, new)| {
        let old = before.lines.get(row + by).map_or("", String::as_str);
        if goes_on && row == was_on {
            return with_blanks(before, after, old_row, was_on, new_text(old, new));
        }
        // On another row the cursor stands past what was just written
        // there by the blanks written after it, as a prompt's.
        let past = if row == after.caret.0 { after.caret.1.saturating_sub(length(new)) } else { 0 };
        new_words(old, new).map(|text| format!("{text}{}", " ".repeat(past)))
    });
    let news: Vec<Option<String>> = news.collect();
    let Some(first) = news.iter().position(Option::is_some) else {
        if !goes_on {
            return "\n".to_owned();
        }
        return line_ends(after, (after.caret.0 + by).saturating_sub(old_row));
    };
    let last = news.iter().rposition(Option::is_some).unwrap_or(first);
    let continues = goes_on && first >= was_on;
    let from = if continues { was_on } else { first };
    let rows: Vec<&str> =
        news[from..=last].iter().map(|new| new.as_deref().unwrap_or("")).collect();
    let mut text = if continues { String::new() } else { "\n".to_owned() };
    text += &rows.join("\n");
    if last != after.caret.0 {
        text.push('\n');
    }
    text
}

/// A window as it is now, for [`Described::update`].
#[derive(Debug)]
pub struct Seen<'a> {
    /// The window's title.
    pub title: &'a str,
    /// Each tab's number and name, in the row's order.
    pub tabs: Vec<(u32, &'a str)>,
    /// The place of the tab in front.
    pub front: usize,
    /// The screen of the tab in front.
    pub rows: Rows,
    /// Whether that tab's program names what it shows itself, and what
    /// it named since the reader was last told.
    pub names: bool,
    pub named: Option<String>,
    /// Where the screen is in the window: x, y, width, height.
    pub area: [i32; 4],
}

/// What a reader was last told of a window.
#[derive(Debug, Default)]
pub struct Described {
    /// The nodes as they were sent.
    sent: Vec<Node>,
    /// The node that was said to have the keyboard.
    focus: Option<u32>,
    /// The tab whose screen the reader heard, and its rows then.
    heard: Option<(u32, Rows)>,
}

impl Described {
    /// The update that tells a reader of `seen`: every node the first
    /// time, and from then on the nodes that are not as the reader has
    /// them. Nothing when the reader has it all.
    pub fn update(&mut self, seen: Seen<'_>) -> Option<Update> {
        let (front, name) = *seen.tabs.get(seen.front)?;
        let screen = screen_id(front);
        let mut nodes = vec![
            Node {
                id: WINDOW,
                role: Role::Window,
                name: seen.title.to_owned(),
                children: vec![ROW, screen],
                ..Node::default()
            },
            Node {
                id: ROW,
                role: Role::Tabs,
                name: "Tabs".to_owned(),
                children: seen.tabs.iter().map(|(number, _)| tab_id(*number)).collect(),
                ..Node::default()
            },
        ];
        nodes.extend(seen.tabs.iter().map(|(number, name)| Node {
            id: tab_id(*number),
            role: Role::Tab,
            name: (*name).to_owned(),
            states: if *number == front { vec![State::Selected] } else { Vec::new() },
            ..Node::default()
        }));
        let caret = (seen.rows.caret.0, seen.rows.caret.1);
        let fit = |place: usize| u32::try_from(place).unwrap_or(u32::MAX);
        nodes.push(Node {
            id: screen,
            role: Role::Terminal,
            name: name.to_owned(),
            states: if seen.names { vec![State::NamesItself] } else { Vec::new() },
            at: Some(seen.area),
            lines: seen.rows.lines.clone(),
            caret: Some([fit(caret.0), fit(caret.1)]),
            ..Node::default()
        });
        // What the program wrote, unless the reader has not heard this
        // screen before, or the program speaks for itself.
        let written = match &self.heard {
            Some((tab, before)) if *tab == front && !seen.names => wrote(before, &seen.rows),
            _ => String::new(),
        };
        let mut changed: Vec<Node> =
            nodes.iter().filter(|node| !self.sent.contains(node)).cloned().collect();
        if let Some(node) = changed.iter_mut().find(|node| node.id == screen) {
            node.wrote = written;
        }
        // A name is said when the program gave it while the reader
        // heard its screen, or is one of a program that names itself
        // still: one left by a program that ended behind another tab
        // names nothing that shows.
        let fresh = seen.names || self.heard.as_ref().is_some_and(|(tab, _)| *tab == front);
        let named = seen.named.filter(|named| fresh && !named.trim().is_empty());
        let say: Vec<Say> = named.into_iter().map(|text| Say { text, now: true }).collect();
        let moved = self.focus != Some(screen);
        if changed.is_empty() && say.is_empty() && !moved {
            return None;
        }
        let root = self.sent.is_empty().then_some(WINDOW);
        self.sent = nodes;
        self.focus = Some(screen);
        self.heard = Some((front, seen.rows));
        Some(Update { root, focus: moved.then_some(screen), nodes: changed, say })
    }

    /// Whether a reader was told of the window.
    pub fn told(&self) -> bool {
        !self.sent.is_empty()
    }

    /// The reader listens no more, or is another: the next update is of
    /// everything.
    pub fn forget(&mut self) {
        *self = Described::default();
    }
}

/// `update` as it is sent: whole when it is no longer than an update
/// may be ([`UPDATE_MOST`]). A screen of more text than that, as one
/// of a great many small characters each of several bytes, is told
/// without its rows and what was written to it, so that the window and
/// its tabs are still read.
pub fn fitted(mut update: Update) -> Vec<u8> {
    let most = UPDATE_MOST as usize;
    let whole = update.written();
    if whole.len() <= most {
        return whole;
    }
    for node in update.nodes.iter_mut().filter(|node| node.role == Role::Terminal) {
        (node.lines, node.caret, node.wrote) = (Vec::new(), None, String::new());
    }
    update.written()
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    use super::*;
    use crate::tab::Size;

    /// The rows `lines` with the cursor at the row and character
    /// `caret`.
    fn sheet(lines: &[&str], caret: (usize, usize)) -> Rows {
        Rows { lines: lines.iter().map(|line| (*line).to_owned()).collect(), columns: 12, caret }
    }

    #[test]
    fn what_is_typed_is_heard_a_character_at_a_time_and_output_a_line_at_a_time() {
        let prompt = sheet(&["$ ", "", ""], (0, 2));
        let typed = sheet(&["$ e", "", ""], (0, 3));
        assert_eq!(wrote(&prompt, &typed), "e");
        let command = sheet(&["$ echo hi", "", ""], (0, 9));
        assert_eq!(wrote(&typed, &command), "cho hi");
        // The line that was typed has ended, and so has the one the
        // command wrote; the prompt's has not.
        let answered = sheet(&["$ echo hi", "hi", "$ "], (2, 2));
        assert_eq!(wrote(&command, &answered), "\nhi\n$ ");
        // The command's line alone, before the prompt is drawn.
        let between = sheet(&["$ echo hi", "hi", ""], (2, 0));
        assert_eq!(wrote(&command, &between), "\nhi\n");
        assert_eq!(wrote(&between, &answered), "$ ");
        assert_eq!(wrote(&answered, &answered), "");
    }

    #[test]
    fn the_blanks_between_typed_words_are_heard_however_the_typing_falls() {
        // Rows as a screen gives them, without the blanks they end in.
        let word = sheet(&["$ echo", "", ""], (0, 6));
        let blank = sheet(&["$ echo", "", ""], (0, 7));
        assert_eq!(wrote(&word, &blank), " ");
        let next = sheet(&["$ echo hi", "", ""], (0, 9));
        assert_eq!(wrote(&blank, &next), "hi");
        // The blank and the word after it at once, and a word with the
        // blank after it.
        assert_eq!(wrote(&word, &next), " hi");
        let prompt = sheet(&["$", "", ""], (0, 2));
        assert_eq!(wrote(&prompt, &blank), "echo ");
        // A second blank is one more, and a cursor that goes back over
        // them writes nothing.
        let two = sheet(&["$ echo", "", ""], (0, 8));
        assert_eq!(wrote(&blank, &two), " ");
        assert_eq!(wrote(&two, &blank), "");
        // A character changed in a row that ends in blanks under the
        // cursor is that character alone.
        let changed = sheet(&["$ ezho", "", ""], (0, 8));
        assert_eq!(wrote(&two, &changed), "z");
    }

    #[test]
    fn a_line_that_ends_with_nothing_after_it_is_heard_to_end() {
        // Enter is typed, and the command has written nothing yet.
        let command = sheet(&["$ sleep 9", "", ""], (0, 9));
        let ended = sheet(&["$ sleep 9", "", ""], (1, 0));
        assert_eq!(wrote(&command, &ended), "\n");
        let answered = sheet(&["$ sleep 9", "done", "$"], (2, 2));
        assert_eq!(wrote(&ended, &answered), "done\n$ ");
        // On the last row the screen scrolls for it.
        let last = sheet(&["one", "two", "$ sleep 9"], (2, 9));
        let scrolled = sheet(&["two", "$ sleep 9", ""], (2, 0));
        assert_eq!(wrote(&last, &scrolled), "\n");
        // A cursor that only went down a row, to the middle of it or
        // with text under it, wrote nothing.
        assert_eq!(wrote(&command, &sheet(&["$ sleep 9", "", ""], (1, 4))), "");
        let status = sheet(&["$ sleep 9", "", "saved"], (0, 9));
        assert_eq!(wrote(&status, &sheet(&["$ sleep 9", "", "saved"], (1, 0))), "");
    }

    #[test]
    fn a_line_drawn_again_as_it_was_and_a_cursor_that_moved_are_nothing_written() {
        let line = sheet(&["$ echo hi"], (0, 9));
        let moved = sheet(&["$ echo hi"], (0, 4));
        assert_eq!(wrote(&line, &moved), "");
        // A character rubbed out leaves a blank, which is not said.
        let rubbed = sheet(&["$ echo h"], (0, 8));
        assert_eq!(wrote(&line, &rubbed), "");
        // One changed in the middle: from it to the last that changed.
        let changed = sheet(&["$ echo ho"], (0, 9));
        assert_eq!(wrote(&line, &changed), "o");
        let more = sheet(&["$ each ho"], (0, 9));
        assert_eq!(wrote(&line, &more), "ach ho");
    }

    #[test]
    fn rows_that_scrolled_up_are_not_new() {
        let before = sheet(&["one", "two", "$ ls"], (2, 4));
        // By two rows: the cursor's own row is the first now.
        let after = sheet(&["$ ls", "notes.txt", "$ "], (2, 2));
        assert_eq!(wrote(&before, &after), "\nnotes.txt\n$ ");
        // By one row, with the row above the cursor's still there.
        let after = sheet(&["two", "$ ls", "a.txt b.txt"], (2, 11));
        assert_eq!(wrote(&before, &after), "\na.txt b.txt");
        // More was written than the screen holds: what shows is new,
        // but for a prompt where one stood.
        let after = sheet(&["x", "y", "$ "], (2, 2));
        assert_eq!(wrote(&before, &after), "\nx\ny\n");
        // An empty row under the cursor tells nothing of a scroll.
        let before = sheet(&["one", "two", ""], (2, 0));
        assert_eq!(wrote(&before, &sheet(&["one", "two", "x"], (2, 1))), "x");
        assert_eq!(wrote(&before, &sheet(&["tick", "two", ""], (2, 0))), "\ntick\n");
    }

    #[test]
    fn a_line_that_an_app_put_at_the_prompt_is_heard_with_who_put_it_there() {
        // Drawn at once, with the cursor at the end of the line.
        let before = sheet(&["$ ", "", ""], (0, 2));
        let after = sheet(&["$ ls -l", "  Put here by “Fern”.", ""], (0, 7));
        assert_eq!(wrote(&before, &after), "ls -l\nPut here by “Fern”.\n");
        // And it is heard once, whatever the cursor does after it.
        let moved =
            Rows { caret: (0, 2), ..sheet(&["$ ls -l", "  Put here by “Fern”.", ""], (0, 0)) };
        assert_eq!(wrote(&after, &moved), "");
    }

    #[test]
    fn what_changes_above_the_cursor_is_new_where_it_is() {
        // A full-screen program's clock in its first row, and a line of
        // status in its last, with the cursor between them.
        let before = sheet(&["12:00 notes", "one", "", "saved"], (1, 3));
        let after = sheet(&["12:01 notes", "one", "", "saved"], (1, 3));
        assert_eq!(wrote(&before, &after), "\n12:01\n");
        let after = sheet(&["12:00 notes", "one", "", "3 lines"], (1, 3));
        assert_eq!(wrote(&before, &after), "\n\n3 lines\n");
        // A cursor that moved down, with nothing written.
        let after = sheet(&["12:00 notes", "one", "", "saved"], (2, 0));
        assert_eq!(wrote(&before, &after), "");
    }

    #[test]
    fn a_screen_of_another_size_has_nothing_new() {
        let before = sheet(&["$ ls", "a.txt", "$ "], (2, 2));
        let wider = Rows { columns: 20, ..sheet(&["$ ls", "a.txt b.txt", "$ "], (2, 2)) };
        assert_eq!(wrote(&before, &wider), "");
        let higher = sheet(&["$ ls", "a.txt", "$ ", "new"], (2, 2));
        assert_eq!(wrote(&before, &higher), "");
    }

    #[test]
    fn a_screen_that_was_cleared_says_what_is_on_it_now() {
        let before = sheet(&["one", "two", "$ clear"], (2, 7));
        let after = sheet(&["$ ", "", ""], (0, 2));
        assert_eq!(wrote(&before, &after), "\n$ ");
        let after = sheet(&["Files", "> a.txt", "  b.txt"], (1, 0));
        assert_eq!(wrote(&before, &after), "\nFiles\n> a.txt\n  b.txt\n");
    }

    #[test]
    fn what_a_cleared_screen_shows_goes_on_with_no_line_that_was_there() {
        // "clear; x" was typed and answered before the reader was told.
        let after = sheet(&["again-42", "a$ ", ""], (1, 3));
        for before in [
            sheet(&["a$ ls", "notes", "a$ clear; x"], (2, 11)),
            // In the row that the answer is in now, and that begins as it does.
            sheet(&["a$ clear; x", "", ""], (0, 11)),
        ] {
            assert_eq!(wrote(&before, &after), "\nagain-42\na$ ", "{before:?}");
        }
        // The same words show again, and what was typed has ended.
        let typed = sheet(&["a$ ", "a$ clear", ""], (1, 8));
        assert_eq!(wrote(&typed, &sheet(&["a$ ", "", ""], (0, 3))), "\n");
    }

    #[test]
    fn a_row_that_another_line_took_is_told_in_whole_words() {
        let before = sheet(&["alice-42 in", "", "$ "], (2, 2));
        let after = |row: &str| sheet(&[row, "", "$ "], (2, 2));
        assert_eq!(wrote(&before, &after("again-42 in")), "\nagain-42\n");
        assert_eq!(wrote(&before, &after("alice-42 on")), "\non\n");
        assert_eq!(wrote(&before, &after("alice 42 in")), "");
    }

    /// A screen of 3 rows by 12 columns that took in `bytes`.
    fn screen(bytes: &[u8]) -> Term<Heard> {
        let size = Size { columns: 12, lines: 3, cell: (8, 16) };
        let mut screen = Term::new(Config::default(), &size, Heard::default());
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new()
            .advance(&mut screen, bytes);
        screen
    }

    #[test]
    fn a_screen_s_rows_are_its_text_with_the_cursor_among_the_characters() {
        let rows = rows(&screen(b"$ ls\r\nnotes.txt  \r\n$ "));
        assert_eq!(rows, sheet(&["$ ls", "notes.txt", "$"], (2, 2)));
        // A wide character is one character, in two cells.
        let rows = rows_of_wide();
        assert_eq!(rows.lines[0], "\u{65e5}\u{672c}x");
        assert_eq!(rows.caret, (0, 3));
    }

    fn rows_of_wide() -> Rows {
        rows(&screen("\u{65e5}\u{672c}x".as_bytes()))
    }

    #[test]
    fn a_name_is_found_however_the_program_s_writing_is_cut() {
        let mut names = Names::default();
        names.hear(b"plain text \x1b[1mbold\x1b[0m \x1b]0;a title\x07");
        assert!(!names.itself());
        assert_eq!(names.take(), None);
        names.hear(b"\x1b]7700;Language, list\x07");
        assert!(names.itself());
        assert_eq!(names.take().as_deref(), Some("Language, list"));
        assert_eq!(names.take(), None);
        // Ended by the string terminator, and cut between any two
        // bytes.
        for cut in 1..23 {
            let whole = b"\x1b]7700;English; 1 of 9\x1b\\";
            names.hear(&whole[..cut]);
            names.hear(&whole[cut..]);
            assert_eq!(names.take().as_deref(), Some("English; 1 of 9"), "cut at {cut}");
        }
        // No text is a name of nothing, and control characters are left
        // out of one.
        names.hear(b"\x1b]7700\x07");
        assert_eq!(names.take().as_deref(), Some(""));
        names.hear(b"\x1b]7700;a\tb\x07\x1b]77001;no\x07\x1b]8;;link\x07");
        assert_eq!(names.take().as_deref(), Some("ab"));
    }

    #[test]
    fn a_program_names_itself_until_it_leaves_the_alternate_screen_or_resets() {
        let mut names = Names::default();
        for leaves in [&b"\x1b[?1049l"[..], b"\x1b[?47l", b"\x1b[?25;1047l", b"\x1bc"] {
            names.hear(b"\x1b[?1049h\x1b]7700;Menu\x07");
            assert!(names.itself());
            // Entering it, and other modes, change nothing.
            names.hear(b"\x1b[?1049h\x1b[?25l\x1b[4l\x1b[1049l");
            assert!(names.itself());
            names.hear(leaves);
            assert!(!names.itself(), "{leaves:?}");
        }
        // A sequence that is canceled, or longer than any that
        // matters, is passed over.
        names.hear(b"\x1b]7700;Menu\x07\x1b[?1049\x18l");
        assert!(names.itself());
        names.hear(&[&b"\x1b[?"[..], &[b'1'; 64], b"l"].concat());
        assert!(names.itself());
        names.hear(b"\x1b]7700;cut\x18short\x07");
        assert_eq!(names.take().as_deref(), Some("Menu"));
    }

    fn seen<'a>(
        tabs: &[(u32, &'a str)],
        front: usize,
        lines: &[&str],
        caret: (usize, usize),
    ) -> Seen<'a> {
        Seen {
            title: "sh - Terminal",
            tabs: tabs.to_vec(),
            front,
            rows: sheet(lines, caret),
            names: false,
            named: None,
            area: [0, 36, 640, 384],
        }
    }

    #[test]
    fn the_first_update_is_the_whole_window_and_the_next_what_changed() {
        let mut described = Described::default();
        let update = described.update(seen(&[(1, "sh")], 0, &["$ "], (0, 2))).unwrap();
        assert_eq!((update.root, update.focus), (Some(1), Some(103)));
        let ids: Vec<u32> = update.nodes.iter().map(|node| node.id).collect();
        assert_eq!(ids, [1, 2, 102, 103]);
        let screen = &update.nodes[3];
        assert_eq!((screen.role, screen.name.as_str()), (Role::Terminal, "sh"));
        assert_eq!((&screen.lines[..], screen.caret), (&["$ ".to_owned()][..], Some([0, 2])));
        // Nothing was written as far as the reader knows.
        assert_eq!(screen.wrote, "");
        assert_eq!(update.nodes[2].states, [State::Selected]);
        // Nothing changed: nothing is sent.
        assert!(described.update(seen(&[(1, "sh")], 0, &["$ "], (0, 2))).is_none());
        // The screen alone, with what was written.
        let update = described.update(seen(&[(1, "sh")], 0, &["$ ls"], (0, 4))).unwrap();
        assert_eq!((update.root, update.focus), (None, None));
        assert_eq!(update.nodes.len(), 1);
        assert_eq!((update.nodes[0].id, update.nodes[0].wrote.as_str()), (103, "ls"));
        // A cursor that moved is a change of the screen, with nothing
        // written.
        let update = described.update(seen(&[(1, "sh")], 0, &["$ ls"], (0, 2))).unwrap();
        assert_eq!((update.nodes[0].caret, update.nodes[0].wrote.as_str()), (Some([0, 2]), ""));
    }

    #[test]
    fn another_tab_in_front_is_another_screen_with_nothing_written() {
        let mut described = Described::default();
        let tabs = [(1, "sh"), (2, "top")];
        described.update(seen(&tabs, 0, &["$ "], (0, 2))).unwrap();
        let update = described.update(seen(&tabs, 1, &["Tasks: 12"], (0, 0))).unwrap();
        assert_eq!(update.focus, Some(105));
        let ids: Vec<u32> = update.nodes.iter().map(|node| node.id).collect();
        // The window holds another screen, and each tab is another way.
        assert_eq!(ids, [1, 102, 104, 105]);
        assert_eq!(update.nodes[3].wrote, "");
        // Back in front, the first tab's screen is not told as written
        // either: the reader did not hear it meanwhile.
        let update = described.update(seen(&tabs, 0, &["$ ls", "a"], (1, 1))).unwrap();
        assert_eq!((update.focus, update.nodes.last().unwrap().wrote.as_str()), (Some(103), ""));
        // Once forgotten, everything is told again.
        described.forget();
        let update = described.update(seen(&tabs, 0, &["$ ls", "a"], (1, 1))).unwrap();
        assert_eq!((update.root, update.nodes.len()), (Some(1), 5));
    }

    #[test]
    fn a_name_left_by_a_program_that_ended_behind_another_tab_is_not_said() {
        let mut described = Described::default();
        let tabs = [(1, "sh"), (2, "setup")];
        described.update(seen(&tabs, 0, &["$ "], (0, 2))).unwrap();
        let left = Seen { named: Some("Done".to_owned()), ..seen(&tabs, 1, &["$ "], (0, 2)) };
        assert!(described.update(left).unwrap().say.is_empty());
        // One of a program that names itself still is what has its
        // focus.
        let names = Seen {
            names: true,
            named: Some("Language, list".to_owned()),
            ..seen(&tabs, 0, &["Language"], (0, 0))
        };
        assert_eq!(described.update(names).unwrap().say[0].text, "Language, list");
    }

    #[test]
    fn an_update_longer_than_one_may_be_goes_without_the_screen_s_text() {
        let mut described = Described::default();
        let row = "\u{65e5}".repeat(1000);
        let lines: Vec<&str> = std::iter::repeat_n(row.as_str(), 100).collect();
        let whole = described.update(seen(&[(1, "sh")], 0, &lines, (0, 0))).unwrap();
        assert!(whole.written().len() > UPDATE_MOST as usize);
        let sent = Update::read(&fitted(whole)).unwrap();
        assert_eq!(sent.nodes.len(), 4);
        assert_eq!((sent.nodes[3].role, sent.nodes[3].lines.len()), (Role::Terminal, 0));
        assert_eq!(sent.nodes[0].name, "sh - Terminal");
        // One that fits goes as it is.
        let small = described.update(seen(&[(1, "sh")], 0, &["$ "], (0, 2))).unwrap();
        assert_eq!(Update::read(&fitted(small.clone())), Some(small));
    }

    #[test]
    fn a_program_that_names_itself_is_told_by_its_names_and_not_by_its_drawing() {
        let mut described = Described::default();
        described.update(seen(&[(1, "setup")], 0, &["Language"], (0, 0))).unwrap();
        let named = |lines: &[&str], named: Option<&str>| Seen {
            names: true,
            named: named.map(str::to_owned),
            ..seen(&[(1, "setup")], 0, lines, (0, 0))
        };
        let update = described.update(named(&["Language", "> Deutsch"], Some("Deutsch"))).unwrap();
        assert_eq!(update.say, [Say { text: "Deutsch".to_owned(), now: true }]);
        assert_eq!(update.nodes[0].states, [State::NamesItself]);
        assert_eq!(update.nodes[0].wrote, "");
        // A name alone is an update of its own.
        let update = described.update(named(&["Language", "> Deutsch"], Some("English"))).unwrap();
        assert!(update.nodes.is_empty());
        assert_eq!(update.say[0].text, "English");
        assert!(described.update(named(&["Language", "> Deutsch"], Some(" "))).is_none());
    }

    fn said(bytes: &[u8]) -> (Progress, u32) {
        let mut names = Names::default();
        names.hear(bytes);
        names.progress()
    }

    #[test]
    fn osc_9_4_says_how_far_a_program_is_in_each_of_its_states() {
        assert_eq!(said(b"\x1b]9;4;1;40\x07"), (Progress::Normal, 400));
        assert_eq!(said(b"\x1b]9;4;2;100\x1b\\"), (Progress::Failed, 1000));
        assert_eq!(said(b"\x1b]9;4;3\x07"), (Progress::Busy, 0));
        assert_eq!(said(b"\x1b]9;4;4;250\x07"), (Progress::Paused, 1000));
        assert_eq!(said(b"\x1b]9;4;1;40\x07\x1b]9;4;0;0\x07"), (Progress::None, 0));
    }

    #[test]
    fn a_program_s_progress_ends_where_the_shell_marks_its_end_or_a_prompt() {
        for mark in ["133;D;130", "133;D", "133;A", "133;A;k=i"] {
            let bytes = format!("\x1b]9;4;1;40\x07\x1b]{mark}\x1b\\");
            assert_eq!(said(bytes.as_bytes()), (Progress::None, 0), "{mark}");
        }
        // The command's start and the typed line's say nothing of the end.
        assert_eq!(said(b"\x1b]9;4;1;40\x07\x1b]133;C\x07\x1b]133;B\x07"), (Progress::Normal, 400));
    }

    #[test]
    fn a_pause_without_a_percentage_keeps_what_was_done_and_a_wrong_state_changes_nothing() {
        assert_eq!(said(b"\x1b]9;4;1;40\x07\x1b]9;4;4\x07"), (Progress::Paused, 400));
        assert_eq!(said(b"\x1b]9;4;1;40\x07\x1b]9;4;7;90\x07"), (Progress::Normal, 400));
        assert_eq!(said(b"\x1b]9;4;1;40\x07\x1b]9;done\x07"), (Progress::Normal, 400));
        assert_eq!(said(b"\x1b]9;4;1;40\x07\x1bc"), (Progress::None, 0));
    }
}
