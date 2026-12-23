// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A box windowd shows over the windows: the window menu, or the list
//! of windows.
//!
//! A [`Panel`] is lines one under another, one of which may be chosen.
//! The pointer and the keys choose; what a chosen line does is its
//! owner's to know, by the line's place among the rows. The panel's
//! look and the lines' places are the frame library's
//! ([`window_frame::panel`]).

use smithay::utils::{Logical, Point, Rectangle, Size};
use window_frame::letters::Letters;
use window_frame::menu::{self, Check, Icon};
use window_frame::panel::{self, Entry, Mark, Placed};
use window_frame::{Theme, Zoom};

use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;

/// One row of a panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// A line the person can choose, unless it is off.
    Line {
        /// What it says.
        words: String,
        /// The key that does the same, or nothing.
        key: &'static str,
        /// What stands at its left.
        mark: Mark,
        /// Whether it cannot be chosen now.
        off: bool,
    },
    /// A line of a window's menu, as [`menu::Choice`] has it.
    Choice {
        words: String,
        key: &'static str,
        icon: Option<Icon>,
        check: Check,
        /// Whether it opens another menu.
        opens: bool,
        off: bool,
    },
    /// Words to read, which nobody chooses.
    Says(String),
    /// A name, and on a second line what goes on in that name, which
    /// nobody chooses.
    Client { name: String, doing: String },
    /// The room between two groups of lines.
    Gap,
}

impl Row {
    fn entry(&self) -> Entry<'_> {
        match self {
            Row::Line { words, key, mark, off } => {
                Entry::Line { words, key, mark: *mark, off: *off }
            }
            Row::Choice { words, key, icon, check, opens, off } => Entry::Choice(menu::Choice {
                words,
                key,
                icon: *icon,
                check: *check,
                opens: *opens,
                off: *off,
            }),
            Row::Says(words) => Entry::Says(words),
            Row::Client { name, doing } => Entry::Two(name, doing),
            Row::Gap => Entry::Gap,
        }
    }
}

/// Where a box `size` large goes that a line at `line` of the box `of`
/// opens: from the line's height, at the right of `of`, or at the left
/// where only that has room, and whole on `screen` as far as it fits.
pub fn beside(
    size: Size<i32, Logical>,
    of: Rectangle<i32, Logical>,
    line: Rectangle<i32, Logical>,
    screen: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let (right, left) = (of.loc.x + of.size.w, of.loc.x - size.w);
    let ends = screen.loc + screen.size.to_point();
    let at_left = right + size.w > ends.x && left >= screen.loc.x;
    let x = if at_left { left } else { right };
    let within = |at: i32, size: i32, from: i32, to: i32| at.min(to - size).max(from);
    Point::from((
        within(x, size.w, screen.loc.x, ends.x),
        within(line.loc.y, size.h, screen.loc.y, ends.y),
    ))
}

/// A panel on the desktop.
#[derive(Debug)]
pub struct Panel {
    at: Point<i32, Logical>,
    width: i32,
    /// The screen it shows on, which it is no higher than.
    screen: Rectangle<i32, Logical>,
    rows: Vec<Row>,
    /// The first row that shows. A panel with more rows than its screen
    /// has room for shows as many as fit, the chosen one among them.
    first: usize,
    /// Where the rows that show lie.
    placed: Placed,
    chosen: Option<usize>,
    /// How far a drag or a touchpad has gone towards the next row.
    owed: f64,
    /// The zoom of the screen the panel shows on, and its picture for
    /// that screen's pixels.
    zoom: Zoom,
    picture: Picture,
}

/// How wide the menu of `entries` is: as its longest line, up to a list.
pub(crate) fn menu_width(theme: &Theme, letters: &dyn Letters, entries: &[Entry<'_>]) -> i32 {
    let width = menu::width(theme, letters, entries);
    // Letters are shaped for the screen's pixels, and may be a little
    // wider there than for the theme's own.
    (width + width / 32).min(theme.panel.list_width)
}

impl Panel {
    /// A panel of `rows`, `width` wide, with the row `chosen` chosen,
    /// its top left corner as near to `at` as leaves it whole on
    /// `screen`, the area and the zoom of the screen it shows on.
    pub fn new(
        dress: &Dress,
        width: i32,
        rows: Vec<Row>,
        chosen: Option<usize>,
        at: Point<i32, Logical>,
        (screen, zoom): On,
    ) -> Panel {
        let width = width.min(screen.size.w).max(1);
        let placed = Placed { size: (width, 0), entries: Vec::new() };
        let mut panel = Panel {
            at,
            width,
            screen,
            rows,
            first: 0,
            placed,
            chosen: None,
            owed: 0.0,
            zoom,
            picture: Picture::default(),
        };
        panel.chosen = chosen.filter(|chosen| panel.can_choose(*chosen));
        panel.show_from(&dress.theme, 0);
        panel.draw(dress);
        let size = panel.area().size;
        let within =
            |at: i32, size: i32, from: i32, room: i32| at.min(from + room - size).max(from);
        panel.at = Point::from((
            within(at.x, size.w, screen.loc.x, screen.size.w),
            within(at.y, size.h, screen.loc.y, screen.size.h),
        ));
        panel
    }

    /// A panel in the middle of `area`, on a screen at `zoom`.
    pub fn in_the_middle(
        dress: &Dress,
        width: i32,
        rows: Vec<Row>,
        chosen: Option<usize>,
        (screen, zoom): On,
    ) -> Panel {
        let mut panel = Panel::new(dress, width, rows, chosen, screen.loc, (screen, zoom));
        panel.at = screen.loc + (screen.size - panel.area().size).downscale(2).to_point();
        panel
    }

    /// A panel over the box `under`, a gap above it and as far to the
    /// right, as near to that as leaves it whole on its screen.
    pub fn above(
        dress: &Dress,
        width: i32,
        rows: Vec<Row>,
        chosen: Option<usize>,
        (under, screen): (Rectangle<i32, Logical>, On),
    ) -> Panel {
        let mut panel = Panel::new(dress, width, rows, chosen, screen.0.loc, screen);
        let size = panel.area().size;
        let at = under.loc + Point::from((under.size.w - size.w, -size.h - dress.theme.banner.gap));
        panel.at = Point::from((at.x.max(screen.0.loc.x), at.y.max(screen.0.loc.y)));
        panel
    }

    /// The menu of `rows`, as wide as its longest line, its corner as near
    /// to `at` as leaves it whole on the screen.
    pub fn menu(dress: &Dress, rows: Vec<Row>, at: Point<i32, Logical>, on: On) -> Panel {
        let theme = &dress.theme;
        let entries: Vec<Entry<'_>> = rows.iter().map(Row::entry).collect();
        let width = menu_width(theme, &*dress.letters, &entries);
        Panel::new(dress, width, rows, None, at, on)
    }

    /// The menu of `rows` that a line of another opens: beside the box
    /// `of`, from the height of that line, which lies at `line`
    /// ([`beside`]).
    pub fn beside(
        dress: &Dress,
        rows: Vec<Row>,
        (of, line): (Rectangle<i32, Logical>, Rectangle<i32, Logical>),
        on: On,
    ) -> Panel {
        let mut panel = Panel::menu(dress, rows, line.loc, on);
        // Its first line is level with the one that opens it.
        let inset = panel.placed.entries.first().map_or(0, |first| first.y);
        let line = Rectangle::new(line.loc - Point::from((0, inset)), line.size);
        panel.at = beside(panel.area().size, of, line, on.0);
        panel
    }

    /// Whether these are its rows.
    pub fn is_of(&self, rows: &[Row]) -> bool {
        self.rows == rows
    }

    /// Places the rows from `first` on that the panel has room for.
    fn place_from(&mut self, theme: &Theme, first: usize) {
        self.first = first.min(self.rows.len().saturating_sub(1));
        let entries: Vec<Entry<'_>> = self.rows[self.first..].iter().map(Row::entry).collect();
        // At least one row shows, however low the screen.
        let mut shown = entries.len();
        let mut placed = panel::place(theme, self.width, &entries);
        while placed.size.1 > self.screen.size.h && shown > 1 {
            shown -= 1;
            placed = panel::place(theme, self.width, &entries[..shown]);
        }
        self.placed = placed;
    }

    /// Places the rows from `first` on, and from further on if that takes
    /// the chosen row to show.
    fn show_from(&mut self, theme: &Theme, first: usize) {
        self.place_from(theme, first);
        while self.chosen.is_some_and(|chosen| chosen >= self.end())
            && self.first + 1 < self.rows.len()
        {
            self.place_from(theme, self.first + 1);
        }
    }

    /// The place after the last row that shows.
    fn end(&self) -> usize {
        self.first + self.placed.entries.len()
    }

    /// Whether it has more rows than show.
    pub fn scrolls(&self) -> bool {
        self.first > 0 || self.end() < self.rows.len()
    }

    /// The first row that shows.
    pub fn first(&self) -> usize {
        self.first
    }

    /// Shows the rows `by` rows further on, or further back for less than
    /// none, as far as the ends, through rows that cannot be chosen too. A
    /// chosen row that then does not show is chosen no more. Returns
    /// whether other rows show.
    pub fn scroll_rows(&mut self, dress: &Dress, by: isize) -> bool {
        let before = self.first;
        for _ in 0..by.unsigned_abs() {
            if by < 0 && self.first > 0 {
                self.place_from(&dress.theme, self.first - 1);
            } else if by > 0 && self.end() < self.rows.len() {
                self.place_from(&dress.theme, self.first + 1);
            } else {
                break;
            }
        }
        if self.first == before {
            return false;
        }
        self.chosen = self.chosen.filter(|chosen| (self.first..self.end()).contains(chosen));
        // Rows of other heights leave the box as near to its place as
        // keeps it on its screen.
        let lowest = self.screen.loc.y + self.screen.size.h - self.placed.size.1;
        self.at.y = self.at.y.min(lowest).max(self.screen.loc.y);
        self.draw(dress);
        true
    }

    /// Scrolls by `rows` of the desktop, as a wheel, a touchpad or a drag
    /// says: down the list for more than none. Returns whether other rows
    /// show.
    pub fn scroll(&mut self, dress: &Dress, rows: f64) -> bool {
        self.owed += rows;
        let mut moved = false;
        loop {
            let back = self.owed < 0.0;
            // The row that leaves the top, or the one that comes back.
            let at = if back { self.first.checked_sub(1) } else { Some(self.first) };
            let row = at.filter(|_| back || self.end() < self.rows.len());
            let Some(row) = row.and_then(|at| self.rows.get(at)) else {
                self.owed = 0.0;
                return moved;
            };
            let height = panel::place(&dress.theme, self.width, &[row.entry()]).entries[0].h;
            if self.owed.abs() < f64::from(height) {
                return moved;
            }
            self.owed -= f64::from(height).copysign(self.owed);
            moved |= self.scroll_rows(dress, if back { -1 } else { 1 });
        }
    }

    /// Chooses `row` if it shows.
    pub fn choose_shown(&mut self, dress: &Dress, row: usize) {
        if (self.first..self.end()).contains(&row) {
            self.choose(dress, Some(row));
        }
    }

    /// Draws the panel's picture for the pixels of its screen: the
    /// rows that show, laid out again from the theme in those pixels.
    fn draw(&mut self, dress: &Dress) {
        let shown = self.first..self.first + self.placed.entries.len();
        let chosen = self.chosen.filter(|chosen| shown.contains(chosen)).map(|at| at - self.first);
        let entries: Vec<Entry<'_>> = self.rows[shown].iter().map(Row::entry).collect();
        let (zoom, theme) = (self.zoom, dress.theme.zoomed(self.zoom));
        let width = zoom.pixels(self.width);
        let all = panel::bounds_of(&theme, width, &entries);
        self.picture.draw(zoom, all, |canvas| {
            panel::draw(&theme, &*dress.letters, width, &entries, chosen, canvas);
        });
    }

    /// The panel's area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.at, self.placed.size.into())
    }

    /// The panel's picture, and where its box lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.at, picture: &self.picture }
    }

    /// The row that is chosen.
    pub fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    /// Every row, each with where it lies on the desktop if it shows:
    /// what the screen reader is told the panel holds.
    pub fn rows(&self) -> impl Iterator<Item = (&Row, Option<Rectangle<i32, Logical>>)> {
        self.rows.iter().enumerate().map(|(at, row)| {
            let shown = at.checked_sub(self.first).and_then(|at| self.placed.entries.get(at));
            let area = shown.map(|rect| {
                Rectangle::new(self.at + Point::from((rect.x, rect.y)), (rect.w, rect.h).into())
            });
            (row, area)
        })
    }

    fn can_choose(&self, row: usize) -> bool {
        self.rows.get(row).is_some_and(|row| row.entry().can_be_chosen())
    }

    /// Whether the place `at` of the desktop is in the panel.
    pub fn holds(&self, at: Point<f64, Logical>) -> bool {
        self.area().to_f64().contains(at)
    }

    /// The row the person can choose at the place `at` of the desktop.
    pub fn row_at(&self, at: Point<f64, Logical>) -> Option<usize> {
        let within = (at - self.at.to_f64()).to_i32_floor::<i32>();
        let row = self.placed.entry_at(within.x, within.y).map(|entry| entry + self.first);
        row.filter(|row| self.can_choose(*row))
    }

    /// Chooses `row`, or none, and shows it if it did not. Returns
    /// whether that is another than before.
    pub fn choose(&mut self, dress: &Dress, row: Option<usize>) -> bool {
        let row = row.filter(|row| self.can_choose(*row));
        if row == self.chosen {
            return false;
        }
        self.chosen = row;
        self.show_from(&dress.theme, self.first.min(row.unwrap_or(self.first)));
        self.draw(dress);
        true
    }

    /// Chooses the next row that can be chosen after the one that is,
    /// or before it for `back`, going round at the ends.
    pub fn step(&mut self, dress: &Dress, back: bool) {
        self.step_to(dress, back, |_| true);
    }

    /// Chooses the first row that can be chosen, or the last.
    pub fn go_to_end(&mut self, dress: &Dress, last: bool) {
        let from = |row: &usize| self.can_choose(*row);
        let row =
            if last { (0..self.rows.len()).rfind(from) } else { (0..self.rows.len()).find(from) };
        self.choose(dress, row);
    }

    /// Chooses the next row whose words begin with `letter`, small or
    /// large, after the one that is chosen, going round. The choice stays
    /// if no row's do.
    pub fn step_to_letter(&mut self, dress: &Dress, letter: char) {
        let small = |letter: char| letter.to_lowercase().next();
        self.step_to(dress, false, |row| match row {
            Row::Choice { words, .. } | Row::Line { words, .. } => {
                words.chars().next().and_then(small) == small(letter)
            }
            _ => false,
        });
    }

    /// Chooses the next row that can be chosen and is one `wanted` says yes
    /// to, or the one before for `back`, if there is one.
    fn step_to(&mut self, dress: &Dress, back: bool, wanted: impl Fn(&Row) -> bool) {
        let count = self.rows.len();
        let from = self.chosen.unwrap_or(if back { 0 } else { count.saturating_sub(1) });
        let next = (1..=count)
            .map(|by| if back { (from + count - by % count) % count } else { (from + by) % count })
            .find(|row| self.can_choose(*row) && wanted(&self.rows[*row]));
        if next.is_some() {
            self.choose(dress, next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        let line =
            |words: &str, off| Row::Line { words: words.into(), key: "", mark: Mark::None, off };
        vec![line("Restore", true), line("Move", false), Row::Gap, line("Close", false)]
    }

    fn screen() -> On {
        (Rectangle::new((0, 0).into(), (1024, 768).into()), Zoom::ONE)
    }

    #[test]
    fn a_panel_stays_whole_on_its_screen() {
        let dress = Dress::default();
        let panel = Panel::new(&dress, 330, rows(), None, (1000, 760).into(), screen());
        let area = panel.area();
        assert_eq!(area.loc + area.size.to_point(), Point::from((1024, 768)));
        let panel = Panel::new(&dress, 330, rows(), None, (-5, 20).into(), screen());
        assert_eq!(panel.area().loc, Point::from((0, 20)));
        let panel = Panel::in_the_middle(&dress, 330, rows(), None, screen());
        let area = panel.area();
        assert_eq!(area.loc.x, (1024 - 330) / 2);
        assert_eq!(area.loc.y, (768 - area.size.h) / 2);
    }

    #[test]
    fn a_panel_over_a_box_ends_a_gap_above_it_and_stays_on_the_screen() {
        let dress = Dress::default();
        let gap = dress.theme.banner.gap;
        let under = Rectangle::new((900, 700).into(), (110, 40).into());
        let area = Panel::above(&dress, 330, rows(), None, (under, screen())).area();
        assert_eq!((area.loc.x + area.size.w, area.loc.y + area.size.h), (1010, 700 - gap));
        // A box at the left or at the top leaves it no more room.
        let under = Rectangle::new((14, 20).into(), (110, 40).into());
        let area = Panel::above(&dress, 330, rows(), None, (under, screen())).area();
        assert_eq!(area.loc, Point::from((0, 0)));
    }

    #[test]
    fn words_to_read_are_not_chosen() {
        let dress = Dress::default();
        let says = |words: &str| Row::Says(words.to_owned());
        let rows = [vec![says("One"), Row::Gap], rows(), vec![says("Two")]].concat();
        let mut panel = Panel::new(&dress, 330, rows, Some(0), (0, 0).into(), screen());
        assert_eq!(panel.chosen(), None);
        for chosen in [3, 5, 3] {
            panel.step(&dress, false);
            assert_eq!(panel.chosen(), Some(chosen));
        }
    }

    #[test]
    fn only_a_line_that_is_on_is_chosen() {
        let dress = Dress::default();
        let mut panel = Panel::new(&dress, 330, rows(), Some(0), (100, 100).into(), screen());
        assert_eq!(panel.chosen(), None);
        assert_eq!(panel.row_at((120.0, 110.0).into()), None);
        assert_eq!(panel.row_at((120.0, 140.0).into()), Some(1));
        assert_eq!(panel.row_at((120.0, 170.0).into()), None);
        assert_eq!(panel.row_at((120.0, 185.0).into()), Some(3));
        assert_eq!(panel.row_at((90.0, 140.0).into()), None);
        assert!(panel.choose(&dress, Some(1)));
        assert!(!panel.choose(&dress, Some(1)));
        assert!(panel.choose(&dress, Some(2)));
        assert_eq!(panel.chosen(), None);
    }

    #[test]
    fn the_keys_step_over_what_cannot_be_chosen_and_go_round() {
        let dress = Dress::default();
        let mut panel = Panel::new(&dress, 330, rows(), None, (100, 100).into(), screen());
        panel.step(&dress, false);
        assert_eq!(panel.chosen(), Some(1));
        panel.step(&dress, false);
        assert_eq!(panel.chosen(), Some(3));
        panel.step(&dress, false);
        assert_eq!(panel.chosen(), Some(1));
        panel.step(&dress, true);
        assert_eq!(panel.chosen(), Some(3));
        let mut panel = Panel::new(&dress, 330, rows(), None, (100, 100).into(), screen());
        panel.step(&dress, true);
        assert_eq!(panel.chosen(), Some(3));
    }

    #[test]
    fn a_panel_scrolls_through_rows_that_cannot_be_chosen() {
        let dress = Dress::default();
        let client = |at: usize| Row::Client { name: format!("Client {at}"), doing: "x".into() };
        let rows: Vec<Row> = (0..10).map(client).collect();
        let low = Rectangle::new((0, 0).into(), (640, 200).into());
        let mut panel = Panel::in_the_middle(&dress, 480, rows, None, (low, Zoom::ONE));
        assert!(panel.scrolls() && panel.first() == 0);
        assert!(panel.scroll_rows(&dress, 2));
        assert_eq!(panel.first(), 2);
        // As far as the last row, and back as far as the first.
        assert!(panel.scroll_rows(&dress, 100));
        assert!(panel.rows().last().unwrap().1.is_some());
        assert!(!panel.scroll_rows(&dress, 1));
        assert!(panel.scroll_rows(&dress, -100));
        assert_eq!(panel.first(), 0);
        // A drag moves a row once it has gone as far as the row is high.
        assert!(!panel.scroll(&dress, 30.0));
        assert!(panel.scroll(&dress, 30.0));
        assert_eq!(panel.first(), 1);
        assert!(panel.scroll(&dress, -70.0));
        assert_eq!(panel.first(), 0);
        let area = panel.area();
        assert!(area.loc.y >= 0 && area.loc.y + area.size.h <= 200);
    }

    #[test]
    fn a_panel_with_more_rows_than_fit_shows_those_about_the_chosen_one() {
        let dress = Dress::default();
        let line = |at: usize| Row::Line {
            words: format!("Window {at}"),
            key: "",
            mark: Mark::Icon,
            off: false,
        };
        // Rows of 30 with 6 above and below them: a screen 200 high
        // has room for six.
        let low = Rectangle::new((0, 0).into(), (640, 200).into());
        let rows: Vec<Row> = (0..10).map(line).collect();
        let mut panel = Panel::in_the_middle(&dress, 480, rows.clone(), Some(1), (low, Zoom::ONE));
        assert_eq!(panel.area(), Rectangle::new((80, 4).into(), (480, 192).into()));
        assert_eq!(panel.row_at((100.0, 4.0 + 6.0 + 15.0).into()), Some(0));
        // The keys go past the last that shows, and the rows follow.
        for _ in 0..5 {
            panel.step(&dress, false);
        }
        assert_eq!(panel.chosen(), Some(6));
        assert_eq!(panel.row_at((100.0, 4.0 + 6.0 + 15.0).into()), Some(1));
        assert_eq!(panel.row_at((100.0, 4.0 + 6.0 + 5.0 * 30.0 + 15.0).into()), Some(6));
        // And round, to the first.
        for _ in 0..4 {
            panel.step(&dress, false);
        }
        assert_eq!(panel.chosen(), Some(0));
        assert_eq!(panel.row_at((100.0, 4.0 + 6.0 + 15.0).into()), Some(0));
        panel.step(&dress, true);
        assert_eq!(panel.chosen(), Some(9));
        assert_eq!(panel.row_at((100.0, 4.0 + 6.0 + 5.0 * 30.0 + 15.0).into()), Some(9));
        // One that begins with a row far down shows it.
        let panel = Panel::in_the_middle(&dress, 480, rows, Some(8), (low, Zoom::ONE));
        assert_eq!(panel.row_at((100.0, 4.0 + 6.0 + 5.0 * 30.0 + 15.0).into()), Some(8));
        assert_eq!(panel.area().size.h, 192);
    }
}
