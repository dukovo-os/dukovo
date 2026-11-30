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
/// 0325), found in what the program writes.
///
/// The terminal's screen takes no notice of the sequence, so the bytes
/// are scanned for it here: for that one command, for the modes that
/// leave the alternate screen, and for a full reset. Everything else
/// is passed over.
#[derive(Debug, Default)]
pub struct Names {
    scan: Scan,
    /// What was named last, until it is taken.
    named: Option<String>,
    /// Whether the program names what it shows itself: from its first
    /// name until it leaves the alternate screen, as a full-screen
    /// program does as it ends, or resets the terminal.
    itself: bool,
}

impl Names {
    /// Whether the program names what it shows itself.
    pub fn itself(&self) -> bool {
        self.itself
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
                Scan::Text
            }
            _ => Scan::Text,
        }
    }

    /// The operating system command `command` ended.
    fn command(&mut self, command: &[u8]) -> Scan {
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

/// What a program wrote to a screen that showed `before` and shows
/// `after`, as a reader hears it: the text that is new on each row from
/// the one the cursor was on, a line for each row. The last line has
/// no end when it is on the cursor's row, where the program may go on
/// writing.
///
/// Rows that moved up as the screen scrolled are found by what is on
/// them, and are not new. A screen of another size shows what it held
/// laid out anew, of which nothing is new.
pub fn wrote(before: &Rows, after: &Rows) -> String {
    if (before.lines.len(), before.columns) != (after.lines.len(), after.columns) {
        return String::new();
    }
    let old_row = before.caret.0;
    let same = |row: usize, by: usize| after.lines.get(row - by) == before.lines.get(row);
    // The least the screen can have scrolled: every row above the one
    // the cursor was on that still shows is as it was. With nothing
    // left of them, the cursor's old row is taken to be the first.
    let scrolled = (0..=old_row).find(|by| (*by..old_row).all(|row| same(row, *by)));
    let scrolled = scrolled.unwrap_or(old_row);
    let mut text = String::new();
    let mut last = None;
    for (row, new) in after.lines.iter().enumerate().skip(old_row - scrolled) {
        let old: Vec<char> =
            before.lines.get(row + scrolled).map_or_default(|l| l.chars().collect());
        let new: Vec<char> = new.chars().collect();
        let differs = |at: &usize| old.get(*at).unwrap_or(&' ') != new.get(*at).unwrap_or(&' ');
        let Some(first) = (0..new.len()).find(differs) else { continue };
        let end = (first..new.len()).rev().find(differs).unwrap_or(first);
        let new: String = new[first..=end].iter().collect();
        if new.trim().is_empty() {
            continue;
        }
        if last.is_some() {
            text.push('\n');
        }
        text.push_str(new.trim_end());
        last = Some(row);
    }
    if last.is_some_and(|last| last != after.caret.0) {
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
        // The line the command wrote has ended; the prompt's has not.
        let answered = sheet(&["$ echo hi", "hi", "$ "], (2, 2));
        assert_eq!(wrote(&command, &answered), "hi\n$");
        assert_eq!(wrote(&answered, &answered), "");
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
        let after = sheet(&["$ ls", "notes.txt", "$ "], (2, 2));
        assert_eq!(wrote(&before, &after), "notes.txt\n$");
        // By one row, with the row above the cursor's still there.
        let after = sheet(&["two", "$ ls", "a.txt b.txt"], (2, 11));
        assert_eq!(wrote(&before, &after), "a.txt b.txt");
        // More was written than the screen holds: what shows is new.
        let after = sheet(&["x", "y", "$ "], (2, 2));
        assert_eq!(wrote(&before, &after), "x\ny\n$");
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
        // The prompt is where it was written before, two rows up.
        assert_eq!(wrote(&before, &after), "");
        let after = sheet(&["Files", "> a.txt", "  b.txt"], (1, 0));
        // Each row from the first character on it that is new.
        assert_eq!(wrote(&before, &after), "Files\n> a.txt\nb.txt\n");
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
        // A sequence that is cancelled, or longer than any that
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
}
