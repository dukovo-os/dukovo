// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the loan's lines carry for a person who does not see the
//! screens (ADR 0882): the words a borrower in front has the screen
//! reader say, the text screen it has a braille display show, and the
//! keys the display types back.
//!
//! consoled alone speaks to readerd(8) and to the braille display, so a
//! borrower's words pass through it, on the connection the borrower
//! kept. consoled first says who reads ([`Readers`]); a borrower that
//! was never told of one writes none of these lines. What a borrower
//! has said is never consoled's own word: no line here asks for the
//! sound that marks those.
//!
//! The parts of a line are here; the lines themselves are
//! [`Ask`](super::Ask)'s and [`Told`](super::Told)'s.

use radix_abi::input::*;

/// The bytes of the longest text a borrower has said with one line.
pub const TEXT_MAX: usize = 4000;

/// The most columns of a text screen for a braille display.
pub const COLUMNS_MAX: u32 = 400;

/// The columns of a text screen come in steps of this many. BRLTTY moves a
/// program's cursor to a routing key letter by letter, and gives up where the
/// screen has another size at the next letter: so a cursor that moves back
/// from the end of the widest row must not make the screen narrower.
const COLUMNS_STEP: usize = 40;

/// The most rows of a text screen for a braille display.
pub const ROWS_MAX: u32 = 100;

/// A number of at most `most`, if `word` is one: no sign, no space and
/// no leading zero, so that each is written one way.
pub(super) fn number(word: &str, most: u32) -> Option<u32> {
    let plain = (word == "0" || !word.starts_with('0'))
        && !word.is_empty()
        && word.bytes().all(|byte| byte.is_ascii_digit());
    word.parse().ok().filter(|&number| plain && number <= most)
}

/// `text` as one line carries it: a line break or another control
/// character is a blank, and what is over [`TEXT_MAX`] is left off.
fn carried(text: &str) -> String {
    let mut carried = String::with_capacity(text.len().min(TEXT_MAX));
    for c in text.chars() {
        if carried.len() + c.len_utf8() > TEXT_MAX {
            break;
        }
        carried.push(if c.is_control() { ' ' } else { c });
    }
    carried
}

/// Who reads the screens to the person, as consoled tells a borrower.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Readers {
    /// readerd listens: what the borrower has said is spoken.
    pub speech: bool,
    /// A braille display is connected: the borrower's text screen
    /// shows on it.
    pub braille: bool,
}

impl Readers {
    /// Whether anyone reads.
    pub fn any(self) -> bool {
        self.speech || self.braille
    }

    /// The word that says it.
    pub(super) fn word(self) -> &'static str {
        match (self.speech, self.braille) {
            (false, false) => "none",
            (true, false) => "speech",
            (false, true) => "braille",
            (true, true) => "both",
        }
    }

    /// What `word` says, if it is one of the four.
    pub(super) fn parse(word: &str) -> Option<Readers> {
        let (speech, braille) = match word {
            "none" => (false, false),
            "speech" => (true, false),
            "braille" => (false, true),
            "both" => (true, true),
            _ => return None,
        };
        Some(Readers { speech, braille })
    }
}

/// What a borrower has the screen reader do, each as readerd(8) reads
/// the line of the same word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Speech {
    /// Say this after what is still to be said.
    Say(String),
    /// Say this at once, over what was being said.
    Now(String),
    /// Stop speaking.
    Stop,
    /// Speak faster from now on.
    Faster,
    /// Speak slower from now on.
    Slower,
}

impl Speech {
    /// The line that says it, without its newline.
    pub(super) fn line(&self) -> String {
        match self {
            Speech::Say(text) => format!("say {}", carried(text)),
            Speech::Now(text) => format!("now {}", carried(text)),
            Speech::Stop => "stop".to_owned(),
            Speech::Faster => "faster".to_owned(),
            Speech::Slower => "slower".to_owned(),
        }
    }

    /// What `line`, without its newline, has the reader do, if it is
    /// such a line. Text is some, and no longer than a line carries.
    pub(super) fn parse(line: &str) -> Option<Speech> {
        let text = |text: &str| {
            let fits = !text.is_empty() && text.len() <= TEXT_MAX;
            (fits && !text.chars().any(char::is_control)).then(|| text.to_owned())
        };
        match line {
            "stop" => Some(Speech::Stop),
            "faster" => Some(Speech::Faster),
            "slower" => Some(Speech::Slower),
            _ => match line.split_at_checked(4)? {
                ("say ", said) => text(said).map(Speech::Say),
                ("now ", said) => text(said).map(Speech::Now),
                _ => None,
            },
        }
    }
}

/// A key a braille display types, by the name consoled's braille socket
/// gives it (consoled(8)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// A character that is no control character, `U+0061`.
    Character(char),
    /// Enter.
    Enter,
    /// Tab.
    Tab,
    /// Backspace.
    Backspace,
    /// Esc.
    Escape,
    /// The left arrow.
    Left,
    /// The right arrow.
    Right,
    /// The up arrow.
    Up,
    /// The down arrow.
    Down,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Home.
    Home,
    /// End.
    End,
    /// Insert.
    Insert,
    /// Delete.
    Delete,
    /// F1 to F12, by its number.
    Function(u8),
}

/// The keys that are named by a word, with their words and their codes
/// (input(2)).
const WORDS: [(Named, &str, u16); 14] = [
    (Named::Enter, "enter", KEY_ENTER),
    (Named::Tab, "tab", KEY_TAB),
    (Named::Backspace, "backspace", KEY_BACKSPACE),
    (Named::Escape, "escape", KEY_ESC),
    (Named::Left, "left", KEY_LEFT),
    (Named::Right, "right", KEY_RIGHT),
    (Named::Up, "up", KEY_UP),
    (Named::Down, "down", KEY_DOWN),
    (Named::PageUp, "pageup", KEY_PAGEUP),
    (Named::PageDown, "pagedown", KEY_PAGEDOWN),
    (Named::Home, "home", KEY_HOME),
    (Named::End, "end", KEY_END),
    (Named::Insert, "insert", KEY_INSERT),
    (Named::Delete, "delete", KEY_DELETE),
];

impl Named {
    /// The key's name.
    pub fn name(self) -> String {
        match self {
            Named::Character(c) => format!("U+{:04X}", u32::from(c)),
            Named::Function(number) => format!("f{number}"),
            word => WORDS
                .iter()
                .find(|(key, ..)| *key == word)
                .map_or_else(String::new, |(_, name, _)| (*name).to_owned()),
        }
    }

    /// The key `name` names, if it names one. A control character is
    /// none: it comes as the key that types it.
    pub fn parse(name: &str) -> Option<Named> {
        if let Some(hex) = name.strip_prefix("U+") {
            let plain = hex.bytes().all(|byte| byte.is_ascii_hexdigit());
            let c = char::from_u32(u32::from_str_radix(hex, 16).ok().filter(|_| plain)?)?;
            return (!c.is_control()).then_some(Named::Character(c));
        }
        if let Some((key, ..)) = WORDS.iter().find(|(_, word, _)| *word == name) {
            return Some(*key);
        }
        let number = number(name.strip_prefix('f')?, 12).filter(|&number| number > 0)?;
        u8::try_from(number).ok().map(Named::Function)
    }

    /// The key's code on a keyboard (input(2)), which a character has
    /// none of: what types it depends on the layout.
    pub fn code(self) -> Option<u16> {
        match self {
            Named::Character(_) => None,
            Named::Function(number @ 1..=10) => Some(KEY_F1 + u16::from(number) - 1),
            Named::Function(11) => Some(KEY_F11),
            Named::Function(12) => Some(KEY_F12),
            Named::Function(_) => None,
            word => WORDS.iter().find(|(key, ..)| *key == word).map(|(.., code)| *code),
        }
    }
}

/// A key a braille display typed, with the modifiers held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typed {
    /// The key.
    pub key: Named,
    /// Shift is held.
    pub shift: bool,
    /// Ctrl is held.
    pub ctrl: bool,
    /// Alt is held.
    pub alt: bool,
}

impl Typed {
    /// The words that say it: the key's name, then `shift`, `ctrl` and
    /// `alt` for those held, in that order.
    pub(super) fn words(self) -> String {
        let mut words = self.key.name();
        for (held, word) in [(self.shift, " shift"), (self.ctrl, " ctrl"), (self.alt, " alt")] {
            if held {
                words.push_str(word);
            }
        }
        words
    }

    /// What `words` say, if they are a key's name and the modifiers
    /// held, each once and in their order.
    pub(super) fn parse(words: &str) -> Option<Typed> {
        let mut words = words.split(' ');
        let key = Named::parse(words.next()?)?;
        let mut held = [false; 3];
        let mut from = 0;
        for word in words {
            let at = from + ["shift", "ctrl", "alt"][from..].iter().position(|&w| w == word)?;
            held[at] = true;
            from = at + 1;
        }
        Some(Typed { key, shift: held[0], ctrl: held[1], alt: held[2] })
    }
}

/// The first line of a text screen: its size and where its cursor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// The columns, 1 to [`COLUMNS_MAX`].
    pub columns: u32,
    /// The rows, 1 to [`ROWS_MAX`].
    pub rows: u32,
    /// The cursor's column, from 0.
    pub x: u32,
    /// The cursor's row, from 0.
    pub y: u32,
}

impl Shape {
    /// The shape of a screen of `columns` by `rows` with its cursor at
    /// column `x` of row `y`, if that is a screen a display may be
    /// given: of some size, no more than [`COLUMNS_MAX`] by
    /// [`ROWS_MAX`], with its cursor on it.
    pub fn of(columns: u32, rows: u32, x: u32, y: u32) -> Option<Shape> {
        let sized = (1..=COLUMNS_MAX).contains(&columns) && (1..=ROWS_MAX).contains(&rows);
        (sized && x < columns && y < rows).then_some(Shape { columns, rows, x, y })
    }

    /// The words that say it.
    pub(super) fn words(self) -> String {
        format!("{} {} {} {}", self.columns, self.rows, self.x, self.y)
    }

    /// What `words` say, if they are the four numbers of a screen with
    /// its cursor on it.
    pub(super) fn parse(words: &str) -> Option<Shape> {
        let mut words = words.split(' ');
        let mut next = |most: u32| number(words.next()?, most);
        let (columns, rows) = (next(COLUMNS_MAX)?, next(ROWS_MAX)?);
        let (x, y) = (next(COLUMNS_MAX)?, next(ROWS_MAX)?);
        words.next().is_none().then(|| Shape::of(columns, rows, x, y)).flatten()
    }
}

/// A text screen for a braille display, whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Its size and its cursor.
    pub shape: Shape,
    /// Its rows, as many as the shape says, each of at most its
    /// columns.
    pub rows: Vec<String>,
}

impl Screen {
    /// A screen of `rows` with its cursor at column `x` of row `y`, wide
    /// enough for the widest row and for a cursor after its last letter,
    /// in steps of [`COLUMNS_STEP`]. What is over the most a screen holds
    /// is left off, and a screen of no rows has one blank row.
    pub fn of(rows: &[String], x: usize, y: usize) -> Screen {
        let rows: Vec<String> = rows
            .iter()
            .take(ROWS_MAX as usize)
            .map(|row| carried(row).chars().take(COLUMNS_MAX as usize).collect())
            .collect();
        let rows = if rows.is_empty() { vec![String::new()] } else { rows };
        let widest = rows.iter().map(|row| row.chars().count()).max().unwrap_or(0);
        let most = COLUMNS_MAX as usize;
        let columns = (widest.max(x.min(most)) + 1).next_multiple_of(COLUMNS_STEP).min(most);
        // Both are within the most a screen holds.
        let fit = |cells: usize| u32::try_from(cells).unwrap_or(u32::MAX);
        let shape = Shape {
            columns: fit(columns),
            rows: fit(rows.len()),
            x: fit(x.min(columns - 1)),
            y: fit(y.min(rows.len() - 1)),
        };
        Screen { shape, rows }
    }
}

/// Puts a text screen together from a borrower's lines: its shape, then
/// its rows.
#[derive(Debug, Default)]
pub struct Rows {
    /// The shape last said, and the rows that came after it, until they
    /// are all there.
    coming: Option<(Shape, Vec<String>)>,
}

impl Rows {
    /// A screen of `shape` starts; one that was not whole is dropped.
    pub fn start(&mut self, shape: Shape) {
        self.coming = Some((shape, Vec::with_capacity(shape.rows as usize)));
    }

    /// The next row of the screen that started, cut to its columns.
    /// Returns the screen once it is whole.
    ///
    /// # Errors
    ///
    /// When no screen started: the row is no line a borrower may write
    /// there.
    pub fn row(&mut self, text: &str) -> Result<Option<Screen>, Stray> {
        let (shape, mut rows) = self.coming.take().ok_or(Stray)?;
        rows.push(text.chars().take(shape.columns as usize).collect());
        if rows.len() < shape.rows as usize {
            self.coming = Some((shape, rows));
            return Ok(None);
        }
        Ok(Some(Screen { shape, rows }))
    }
}

/// A row that belongs to no screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stray;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_one_way() {
        assert_eq!(number("0", 9), Some(0));
        assert_eq!(number("9", 9), Some(9));
        for word in ["", "10", "01", "+1", "-1", " 1", "1 ", "00", "4294967297"] {
            assert_eq!(number(word, 9), None, "{word:?}");
        }
    }

    #[test]
    fn the_readers_are_one_of_four_words() {
        for (speech, braille) in [(false, false), (true, false), (false, true), (true, true)] {
            let readers = Readers { speech, braille };
            assert_eq!(Readers::parse(readers.word()), Some(readers));
            assert_eq!(readers.any(), speech || braille);
        }
        assert_eq!(Readers::parse("Both"), None);
        assert_eq!(Readers::parse(""), None);
    }

    #[test]
    fn what_is_said_is_one_line_however_it_was_written() {
        let said = Speech::Say("two\nlines\tand a bell\u{7}".to_owned()).line();
        assert_eq!(said, "say two lines and a bell ");
        assert_eq!(Speech::parse(&said), Some(Speech::Say("two lines and a bell ".to_owned())));
        // Cut where a character ends, within what a line carries.
        let long = Speech::Now("é".repeat(TEXT_MAX)).line();
        assert_eq!(long.len(), 4 + TEXT_MAX);
        assert!(matches!(Speech::parse(&long), Some(Speech::Now(text)) if text.len() == TEXT_MAX));
        for speech in [Speech::Stop, Speech::Faster, Speech::Slower] {
            assert_eq!(Speech::parse(&speech.line()), Some(speech));
        }
    }

    #[test]
    fn a_line_that_says_nothing_or_too_much_is_no_speech() {
        let over = format!("say {}", "a".repeat(TEXT_MAX + 1));
        for line in ["say", "say ", "now ", "trusted Elevate.", "stop ", "say a\tb", "é", &over] {
            assert_eq!(Speech::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn every_key_is_read_by_the_name_it_is_written_with() {
        let function = (1..=12).map(Named::Function);
        let characters = ['a', 'Z', ' ', 'é', '€', '\u{1F600}'].map(Named::Character);
        for key in WORDS.iter().map(|(key, ..)| *key).chain(function).chain(characters) {
            assert_eq!(Named::parse(&key.name()), Some(key), "{key:?}");
            assert_eq!(key.code().is_none(), matches!(key, Named::Character(_)), "{key:?}");
        }
        assert_eq!(Named::Function(10).code(), Some(KEY_F10));
        assert_eq!(Named::Function(12).code(), Some(KEY_F12));
        assert_eq!(Named::Function(13).code(), None);
        assert_eq!(Named::Character('a').name(), "U+0061");
        assert_eq!(Named::parse("U+61"), Some(Named::Character('a')));
        for name in ["", "U+", "U+0007", "U+D800", "U+110000", "U+-61", "f0", "f13", "f01", "Enter"]
        {
            assert_eq!(Named::parse(name), None, "{name:?}");
        }
    }

    #[test]
    fn a_typed_key_names_its_modifiers_once_and_in_order() {
        let typed = Typed { key: Named::Left, shift: true, ctrl: false, alt: true };
        assert_eq!(typed.words(), "left shift alt");
        assert_eq!(Typed::parse("left shift alt"), Some(typed));
        let plain = Typed { key: Named::Character('a'), shift: false, ctrl: false, alt: false };
        assert_eq!(Typed::parse(&plain.words()), Some(plain));
        for words in ["left alt shift", "left shift shift", "left  shift", "left super", "shift"] {
            assert_eq!(Typed::parse(words), None, "{words:?}");
        }
    }

    #[test]
    fn a_screen_s_shape_has_its_cursor_on_it() {
        let shape = Shape { columns: 80, rows: 25, x: 79, y: 24 };
        assert_eq!(shape.words(), "80 25 79 24");
        assert_eq!(Shape::parse("80 25 79 24"), Some(shape));
        for words in ["80 25 80 0", "80 25 0 25", "0 1 0 0", "1 0 0 0", "401 1 0 0", "1 101 0 0"] {
            assert_eq!(Shape::parse(words), None, "{words:?}");
        }
        assert_eq!(Shape::parse("80 25 0 0 0"), None);
        assert_eq!(Shape::parse("80 25 0"), None);
    }

    #[test]
    fn a_screen_has_room_for_its_widest_row_and_a_cursor_after_it() {
        let rows = ["Terminal".to_owned(), "# ls -l".to_owned(), String::new()];
        let screen = Screen::of(&rows, 7, 1);
        assert_eq!(screen.shape, Shape { columns: 40, rows: 3, x: 7, y: 1 });
        assert_eq!(screen.rows, rows);
        // A cursor may stand after blanks that the row does not name; one
        // past the screen is kept on it, and no rows are one.
        assert_eq!(Screen::of(&rows, 80, 9).shape, Shape { columns: 120, rows: 3, x: 80, y: 2 });
        let blank = Screen::of(&[], 0, 3);
        let shape = Shape { columns: 40, rows: 1, x: 0, y: 0 };
        assert_eq!((blank.shape, blank.rows.len()), (shape, 1));
        let wide = Screen::of(&["x".repeat(500)], 500, 0);
        assert_eq!((wide.shape.columns, wide.shape.x), (COLUMNS_MAX, COLUMNS_MAX - 1));
    }

    #[test]
    fn a_cursor_that_moves_along_the_widest_row_keeps_the_screen_s_size() {
        let row = ["% logger dukovo-braille".to_owned()];
        let shapes = [23, 22, 9].map(|x| Screen::of(&row, x, 0).shape);
        assert_eq!(shapes.map(|shape| shape.x), [23, 22, 9]);
        assert_eq!(shapes.map(|shape| shape.columns), [40; 3]);
    }

    #[test]
    fn rows_make_a_screen_once_they_are_all_there() {
        let mut rows = Rows::default();
        assert_eq!(rows.row("stray"), Err(Stray));
        let shape = Shape { columns: 4, rows: 2, x: 0, y: 1 };
        rows.start(shape);
        assert_eq!(rows.row("first row"), Ok(None));
        let screen = rows.row("").unwrap().expect("the screen is whole");
        assert_eq!(screen, Screen { shape, rows: vec!["firs".to_owned(), String::new()] });
        // The next row belongs to no screen, and a screen cut short by
        // the next is dropped.
        assert_eq!(rows.row("more"), Err(Stray));
        rows.start(shape);
        assert_eq!(rows.row("a"), Ok(None));
        rows.start(Shape { columns: 4, rows: 1, x: 0, y: 0 });
        assert_eq!(rows.row("b").unwrap().map(|screen| screen.rows), Some(vec!["b".to_owned()]));
    }
}
