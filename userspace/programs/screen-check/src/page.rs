// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a step of the walk shows and says: a picture, or a page of
//! words in the consoles' letters, white on black; and the same for a
//! person who uses the screen reader, as the window's tree
//! (dukovo-accessibility(7)).

use radix_fbcon::Font;
use reading::tree::{Node, Role, Say, State, Update};

use crate::pictures::{PIXEL, Picture};
use crate::walk::{Flaw, Step};

/// The columns and rows a page of words takes at the most, which the
/// letters are chosen to give.
const GRID: (usize, usize) = (80, 24);

/// How many columns are left free at the left of a page, and rows at
/// its top.
const MARGIN: (usize, usize) = (4, 2);

/// The numbers of the window's nodes: the window, what it shows, and
/// the first of the flaws that are marked.
const WINDOW: u32 = 1;
const SHOWN: u32 = 2;
const FLAWS: u32 = 3;

/// The window's name.
pub const TITLE: &str = "Screen check";

/// A screen that is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Its name, as the window server has it.
    pub name: String,
    /// Its pixels across and down, as a person looks at it.
    pub size: (u32, u32),
    /// Which of the screens it is, from 1, and how many there are.
    pub place: (usize, usize),
}

impl Screen {
    /// The screen as a page's first line names it.
    fn named(&self) -> String {
        let (width, height) = self.size;
        format!("{}, {width} by {height}", self.name)
    }
}

/// The keys every page of words ends with.
const KEYS: &str = "Space or Enter goes on. Backspace goes back. Esc ends the check.";

/// The lines of words `step` shows on `screen`, with `notice` under
/// them if there is one. A picture shows none.
pub fn lines(step: Step, screen: &Screen, notice: Option<&str>) -> Vec<String> {
    let mut lines: Vec<String> = match step {
        Step::Shows(_) => return Vec::new(),
        Step::Start => {
            let (place, count) = screen.place;
            let mut lines = vec![format!("{TITLE}: {}", screen.named())];
            if count > 1 {
                lines.push(format!("Screen {place} of {count}"));
            }
            lines.extend(
                [
                    "",
                    "Eight pictures follow, each over the whole screen: red, green, blue,",
                    "white, black, a gray ramp, a grid and color bars.",
                    "",
                    "Look for dots that stay dark or lit, for lines or bands, for color or",
                    "brightness that is not even, and for a picture cut off at an edge.",
                    "",
                    KEYS,
                ]
                .map(str::to_owned),
            );
            lines
        }
        Step::Asks => [
            "Was every picture whole and even?",
            "",
            "    Y   Yes",
            "    N   No",
            "    S   Skip this screen",
            "",
            "Backspace goes back to the pictures. Esc ends the check.",
        ]
        .map(str::to_owned)
        .into(),
        Step::Which(marked) => {
            let mut lines =
                vec!["What did you see? Press each number that fits, then Enter.".to_owned()];
            lines.push(String::new());
            for (number, (flaw, marked)) in Flaw::ALL.into_iter().zip(marked).enumerate() {
                let mark = if marked { 'x' } else { ' ' };
                lines.push(format!("    [{mark}] {}   {}", number + 1, flaw.asked()));
            }
            lines.push(String::new());
            lines.push("Backspace goes back to the question. Esc ends the check.".to_owned());
            lines
        }
    };
    if let Some(notice) = notice {
        lines.push(String::new());
        lines.push(notice.to_owned());
    }
    lines
}

/// What `step` on `screen` says to a person who uses the screen
/// reader.
pub fn said(step: Step, screen: &Screen) -> String {
    let step = match step {
        Step::Shows(picture) => return format!("{}. {}", picture.name(), picture.shows()),
        // The marks are things of their own, which say how they are.
        Step::Which(_) => Step::Which([false; 4]),
        Step::Start | Step::Asks => step,
    };
    // A paragraph's lines are one piece of what is said, and each
    // answer, which stands in from the margin, is one of its own.
    let mut said: Vec<String> = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let lines = lines(step, screen, None);
    for line in lines.iter().map(String::as_str).chain([""]) {
        let answer = line.starts_with(' ');
        if !answer && !line.is_empty() {
            paragraph.push(line);
            continue;
        }
        if !paragraph.is_empty() {
            said.push(stopped(std::mem::take(&mut paragraph).join(" ")));
        }
        if answer {
            said.extend(answered(line));
        }
    }
    said.join(" ")
}

/// An answer's line as it is said: its key and what the key does, set
/// apart, without its mark.
fn answered(line: &str) -> Option<String> {
    let line = line.trim_start();
    let line = line.strip_prefix("[ ]").or_else(|| line.strip_prefix("[x]")).unwrap_or(line);
    let words: Vec<&str> = line.split_whitespace().collect();
    let (key, does) = words.split_first()?;
    Some(stopped(format!("{key}, {}", does.join(" "))))
}

/// `words` with a stop at their end, if they have none.
fn stopped(words: String) -> String {
    if words.ends_with(['.', '?', ':']) { words } else { format!("{words}.") }
}

/// The window's tree for `step` on `screen`, with `also` said on top
/// of it: what a key did that the tree does not say.
pub fn told(step: Step, screen: &Screen, also: Option<&str>) -> Update {
    let mut window = Node {
        id: WINDOW,
        role: Role::Window,
        name: format!("{TITLE}, {}", screen.name),
        children: vec![SHOWN],
        ..Node::default()
    };
    let shown = Node { id: SHOWN, role: Role::Label, name: said(step, screen), ..Node::default() };
    let mut nodes = vec![shown];
    if let Step::Which(marked) = step {
        for (number, (flaw, marked)) in (0..).zip(Flaw::ALL.into_iter().zip(marked)) {
            window.children.push(FLAWS + number);
            nodes.push(Node {
                id: FLAWS + number,
                role: Role::Check,
                name: flaw.asked().to_owned(),
                hint: (number + 1).to_string(),
                states: if marked { vec![State::Checked] } else { Vec::new() },
                ..Node::default()
            });
        }
    }
    nodes.insert(0, window);
    let say = also.map(|text| Say { text: text.to_owned(), now: true });
    Update { root: Some(WINDOW), focus: Some(SHOWN), nodes, say: say.into_iter().collect() }
}

/// The letters a page of words on a screen of `size` pixels is written
/// in, and how many times as large as they are drawn: the largest that
/// leave the page its columns and rows.
fn letters((width, height): (u32, u32)) -> Option<(Font<'static>, usize)> {
    let (width, height) = (width as usize, height as usize);
    let font = radix_fbcon::builtin_font(radix_fbcon::choose_font_for(width, height, GRID))?;
    let times = (width / (GRID.0 * font.width)).min(height / (GRID.1 * font.height)).max(1);
    Some((font, times))
}

/// The pixels of `step` on `screen`, row after row: its picture, or
/// its words.
pub fn pixels(step: Step, screen: &Screen, notice: Option<&str>) -> Vec<u8> {
    match step {
        Step::Shows(picture) => picture.pixels(screen.size),
        _ => written(screen.size, &lines(step, screen, notice)),
    }
}

/// `lines` in white on black, for a screen of `size` pixels. Words
/// that reach past the screen are cut off there.
fn written(size: (u32, u32), lines: &[String]) -> Vec<u8> {
    let mut pixels = Picture::Black.pixels(size);
    let Some((font, times)) = letters(size) else { return pixels };
    let (width, height) = (size.0 as usize, size.1 as usize);
    let (cell_width, cell_height) = (font.width * times, font.height * times);
    for (row, line) in lines.iter().enumerate() {
        let top = (MARGIN.1 + row) * cell_height;
        for (column, letter) in line.chars().enumerate() {
            let left = (MARGIN.0 + column) * cell_width;
            if left + cell_width > width || top + cell_height > height {
                break;
            }
            let glyph = font.glyph(letter);
            for down in 0..cell_height {
                let bits = glyph.row_bits(down / times);
                let row_at = ((top + down) * width + left) * PIXEL;
                for across in 0..cell_width {
                    if bits >> (font.width - 1 - across / times) & 1 != 0 {
                        let at = row_at + across * PIXEL;
                        pixels[at..at + 3].fill(255);
                    }
                }
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Screen {
        Screen { name: "DP-1".to_owned(), size: (1920, 1080), place: (1, 1) }
    }

    /// How many pixels of `pixels` are not black.
    fn lit(pixels: &[u8]) -> usize {
        pixels.as_chunks::<PIXEL>().0.iter().filter(|pixel| pixel[..3] != [0, 0, 0]).count()
    }

    #[test]
    fn a_page_fits_the_columns_and_rows_the_letters_are_chosen_for() {
        let two = Screen { place: (2, 3), ..screen() };
        let notice = Some("Mark what you saw first, with 1 to 4.");
        for step in [Step::Start, Step::Asks, Step::Which([true; 4])] {
            let lines = lines(step, &two, notice);
            assert!(lines.len() + MARGIN.1 <= GRID.1, "{step:?} has {} lines", lines.len());
            for line in &lines {
                assert!(line.chars().count() + MARGIN.0 <= GRID.0, "{line:?} is too long");
                assert!(line.is_ascii(), "{line:?} has letters the font may lack");
            }
        }
        assert!(lines(Step::Shows(Picture::Red), &two, notice).is_empty());
    }

    #[test]
    fn the_first_page_names_the_screen_and_which_it_is_of_several() {
        let one = lines(Step::Start, &screen(), None);
        assert_eq!(one[0], "Screen check: DP-1, 1920 by 1080");
        assert_eq!(one[1], "");
        let two = lines(Step::Start, &Screen { place: (2, 3), ..screen() }, None);
        assert_eq!(two[1], "Screen 2 of 3");
        assert_eq!(two.last().unwrap(), KEYS);
    }

    #[test]
    fn the_flaws_that_are_marked_show_a_mark() {
        let lines = lines(Step::Which([false, true, false, false]), &screen(), Some("Noted."));
        assert_eq!(lines[2], "    [ ] 1   Dots that stay dark or lit");
        assert_eq!(lines[3], "    [x] 2   Lines or bands");
        assert_eq!(lines[5], "    [ ] 4   A picture cut off at an edge");
        assert_eq!(lines.last().unwrap(), "Noted.");
    }

    #[test]
    fn a_picture_is_said_by_its_name_and_what_the_screen_should_show() {
        let said = said(Step::Shows(Picture::Red), &screen());
        assert_eq!(said, "Red. The whole screen should be red.");
    }

    #[test]
    fn a_page_of_words_is_said_as_sentences() {
        assert_eq!(
            said(Step::Asks, &screen()),
            "Was every picture whole and even? Y, Yes. N, No. S, Skip this screen. Backspace \
             goes back to the pictures. Esc ends the check."
        );
        // The marks are the check boxes' to say, not the question's.
        let which = said(Step::Which([true, false, false, false]), &screen());
        assert_eq!(
            which,
            "What did you see? Press each number that fits, then Enter. 1, Dots that stay dark \
             or lit. 2, Lines or bands. 3, Uneven color or brightness. 4, A picture cut off at \
             an edge. Backspace goes back to the question. Esc ends the check."
        );
        // A paragraph that takes two lines is said as one.
        assert_eq!(
            said(Step::Start, &screen()),
            "Screen check: DP-1, 1920 by 1080. Eight pictures follow, each over the whole \
             screen: red, green, blue, white, black, a gray ramp, a grid and color bars. Look \
             for dots that stay dark or lit, for lines or bands, for color or brightness that \
             is not even, and for a picture cut off at an edge. Space or Enter goes on. \
             Backspace goes back. Esc ends the check."
        );
    }

    #[test]
    fn the_tree_is_the_window_what_it_shows_and_the_marks() {
        let update = told(Step::Shows(Picture::Grid), &screen(), None);
        assert_eq!((update.root, update.focus), (Some(1), Some(2)));
        assert_eq!(update.nodes.len(), 2);
        assert_eq!(update.nodes[0].name, "Screen check, DP-1");
        assert_eq!(update.nodes[0].children, [2]);
        assert!(update.nodes[1].name.starts_with("Grid. Thin gray lines"));
        assert!(update.say.is_empty());
        // No node says where it is: the reader's mark would be drawn
        // over the pictures.
        assert!(update.nodes.iter().all(|node| node.at.is_none()));

        let marked = [false, false, true, false];
        let update =
            told(Step::Which(marked), &screen(), Some("Uneven color or brightness: marked"));
        assert_eq!(update.nodes[0].children, [2, 3, 4, 5, 6]);
        let checks = &update.nodes[2..];
        assert!(checks.iter().all(|node| node.role == Role::Check));
        assert_eq!(checks[2].name, "Uneven color or brightness");
        assert_eq!(checks[2].hint, "3");
        let checked: Vec<bool> = checks.iter().map(|node| node.is(State::Checked)).collect();
        assert_eq!(checked, marked);
        assert_eq!(
            update.say,
            [Say { text: "Uneven color or brightness: marked".into(), now: true }]
        );
        // What is sent is what the reader takes in.
        assert_eq!(Update::read(&update.written()), Some(update));
    }

    #[test]
    fn words_are_white_on_black_and_larger_on_a_larger_screen() {
        let lines = vec!["Was every picture whole and even?".to_owned()];
        let small = written((640, 480), &lines);
        assert_eq!(small.len(), 640 * 480 * PIXEL);
        assert!(
            small
                .as_chunks::<PIXEL>()
                .0
                .iter()
                .all(|pixel| pixel[..3] == [0; 3] || pixel[..3] == [255; 3])
        );
        // Nothing is written in the margins.
        let (font, times) = letters((640, 480)).unwrap();
        assert_eq!((font.width, font.height, times), (8, 16, 1));
        assert_eq!(lit(&small[..MARGIN.1 * 16 * 640 * PIXEL]), 0);
        let letters_lit = lit(&small);
        assert!(letters_lit > 0);
        // Four times the pixels across and down: the largest letters,
        // twice as large, which is 16 times the pixels of the smallest.
        let (font, times) = letters((2560, 1920)).unwrap();
        assert_eq!((font.width, font.height, times), (16, 32, 2));
        // A page of a picture is the picture.
        let red = pixels(Step::Shows(Picture::Red), &screen(), None);
        assert_eq!(red, Picture::Red.pixels((1920, 1080)));
        assert!(lit(&pixels(Step::Asks, &screen(), None)) > 0);
    }

    #[test]
    fn words_that_do_not_fit_a_small_screen_are_cut_off() {
        let lines = vec!["W".repeat(200); 40];
        let pixels = written((100, 40), &lines);
        assert_eq!(pixels.len(), 100 * 40 * PIXEL);
        assert!(written((3, 2), &lines).iter().step_by(PIXEL).all(|blue| *blue == 0));
    }
}
