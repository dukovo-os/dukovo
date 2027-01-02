// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar of tabs in a title bar: the windows that share one frame.
//!
//! The tabs stand on the title bar's lower edge, where the icon and the
//! title of a window alone are: each with the icon, a dot while it has
//! changes not saved, its title and a cross, and after the last a plus for a
//! new one. They are all of one width. The more there are the narrower they
//! get, down to the theme's least; from there on the bar shows as many as
//! fit, whole, and an arrow at each end for the others. A strip to move the
//! window by stays free before the buttons.
//!
//! [`Laid`] says where all of it is, for a [`Row`] in a bar, and
//! [`Laid::part_at`] what a point is on. [`draw`] draws it as a [`Shown`]
//! has it. What is drawn of a tab in the person's hand is here too: its
//! [`label`] and the [`outline`] of the window it would make.
//!
//! Places are reckoned in points and turned into the pixels of a screen one
//! by one, so that a bar has its tabs at the same places at every scale.

use crate::app_icon::AppIcon;
use crate::canvas::{Canvas, Colour, Line, Rect, all_round};
use crate::developed::badge;
use crate::draw::{CLOSE, Stroke, icon};
use crate::letters::{Face, Letters, fitted, middle};
use crate::theme::Theme;
use crate::zoom::Zoom;

/// The side of the box the signs' strokes are given in.
const SIGN_BOX: f32 = 10.0;

/// A plus.
const PLUS: [Stroke; 2] = [((5.0, 0.5), (5.0, 9.5)), ((0.5, 5.0), (9.5, 5.0))];

/// An arrow to the left.
const TO_THE_LEFT: [Stroke; 2] = [((6.5, 1.0), (3.0, 5.0)), ((3.0, 5.0), (6.5, 9.0))];

/// An arrow to the right.
const TO_THE_RIGHT: [Stroke; 2] = [((3.5, 1.0), (7.0, 5.0)), ((7.0, 5.0), (3.5, 9.0))];

/// The tabs of a frame, as far as where they lie goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// How many there are.
    pub count: usize,
    /// Which one shows, counted from 0.
    pub front: usize,
    /// The first that the bar shows, where not all fit.
    pub first: usize,
    /// Whether there is a plus after the last.
    pub plus: bool,
    /// Whether the row goes from the right to the left.
    pub mirrored: bool,
}

/// What of a bar of tabs a point is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabPart {
    /// A tab, by its place in the row.
    Tab(usize),
    /// The cross of one.
    Close(usize),
    /// The plus.
    New,
    /// The arrow to the tabs before those that show.
    Earlier,
    /// The arrow to those after them.
    Later,
}

impl TabPart {
    /// The tab it is a part of, by its place in the row.
    pub fn tab(self) -> Option<usize> {
        match self {
            TabPart::Tab(tab) | TabPart::Close(tab) => Some(tab),
            TabPart::New | TabPart::Earlier | TabPart::Later => None,
        }
    }
}

/// Where the tabs of a frame are, from the corner of its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Laid {
    row: Row,
    /// How many the bar shows, and whether arrows lead to the others.
    shown: usize,
    arrowed: bool,
    /// The place of those, their rows the tabs' own.
    at: Rect,
    /// How wide one is, and the room between two.
    width: i32,
    between: i32,
    /// The side of the plate of a cross, a plus and an arrow.
    sign: i32,
    /// What the places are made larger by for the pixels of a screen.
    zoom: Zoom,
}

impl Laid {
    /// Where the tabs of `row` are in the part `room` of a title bar. One too
    /// narrow for a tab, the arrows and the plus shows the tab in front
    /// alone.
    pub(crate) fn of(theme: &Theme, row: Row, room: Rect) -> Laid {
        let look = &theme.tabs;
        let (between, sign) = (look.between, look.sign);
        let beside = sign + between;
        let cramped = room.w < look.least + 3 * beside;
        let row = Row { plus: row.plus && !cramped, ..row };
        let left = room.w - if row.plus { beside } else { 0 };
        let count = i32::try_from(row.count).unwrap_or(i32::MAX).max(1);
        // The width of each where `count` of them fill `room`.
        let filling = |room: i32, count: i32| (room - between * (count - 1)) / count;
        let all_fit = filling(left, count) >= look.least;
        let (shown, width) = if cramped {
            (1, left)
        } else if all_fit {
            (count, filling(left, count))
        } else {
            let room = left - 2 * beside;
            let shown = ((room + between) / (look.least + between)).max(1);
            (shown, filling(room, shown))
        };
        let width = width.clamp(0, look.widest);
        let taken = width * shown + between * (shown - 1);
        let arrowed = !cramped && !all_fit;
        let arrow = if arrowed { beside } else { 0 };
        let x = if row.mirrored { room.right() - arrow - taken } else { room.x + arrow };
        let shown = shown as usize;
        let first = if cramped { row.front } else { row.first };
        let row = Row { first: first.min(row.count.saturating_sub(shown)), ..row };
        let height = look.height.min(room.h);
        let at = Rect::new(x, room.bottom() - height, taken, height);
        Laid { row, shown, arrowed, at, width, between, sign, zoom: Zoom::ONE }
    }

    /// The same places in the pixels of a screen at `zoom`.
    #[must_use]
    pub(crate) fn zoomed(self, zoom: Zoom) -> Laid {
        Laid { zoom, ..self }
    }

    /// The tabs it lays out: the first that shows is one with which every
    /// place of the bar is filled.
    pub fn row(&self) -> Row {
        self.row
    }

    /// Whether the bar shows them all.
    pub fn shows_all(&self) -> bool {
        self.shown >= self.row.count
    }

    /// The first tab the bar is to show for the tab `tab` to be one that
    /// shows: the one it is, if that shows already.
    pub fn first_for(&self, tab: usize) -> usize {
        self.row.first.clamp((tab + 1).saturating_sub(self.shown), tab)
    }

    /// The places of the bar that show a tab, and which each shows.
    fn showing(&self) -> impl Iterator<Item = usize> + use<> {
        self.row.first..(self.row.first + self.shown).min(self.row.count)
    }

    /// The left column of the place `place` of the bar, in points.
    fn column(&self, place: usize) -> i32 {
        let along = place as i32 * (self.width + self.between);
        if self.row.mirrored { self.at.right() - along - self.width } else { self.at.x + along }
    }

    /// Where the tab `tab` is, if the bar shows it.
    pub fn tab(&self, tab: usize) -> Option<Rect> {
        let place = tab.checked_sub(self.row.first).filter(|_| self.showing().any(|it| it == tab));
        place.map(|place| self.zoom.rect(Rect { x: self.column(place), w: self.width, ..self.at }))
    }

    /// The plate of a sign in the middle of the tabs' rows, its left column
    /// at `x`.
    fn plate(&self, x: i32) -> Rect {
        let y = self.at.y + (self.at.h - self.sign) / 2;
        self.zoom.rect(Rect::new(x, y, self.sign, self.sign))
    }

    /// The plate of the sign `after` steps past the end of the row of tabs,
    /// or before its start.
    fn beside(&self, after_the_end: bool, steps: i32) -> Rect {
        let step = self.sign + self.between;
        let x = if after_the_end == self.row.mirrored {
            self.at.x - steps * step
        } else {
            self.at.right() + self.between + (steps - 1) * step
        };
        self.plate(x)
    }

    /// The plate of the cross of the tab `tab`, if the bar shows that.
    pub fn close(&self, tab: usize) -> Option<Rect> {
        let place = tab.checked_sub(self.row.first).filter(|_| self.tab(tab).is_some())?;
        let aside = (self.at.h - self.sign) / 2;
        let x = self.column(place);
        let end = if self.row.mirrored { x + aside } else { x + self.width - aside - self.sign };
        Some(self.plate(end))
    }

    /// The plate of the plus.
    pub fn plus(&self) -> Option<Rect> {
        let steps = if self.arrowed { 2 } else { 1 };
        self.row.plus.then(|| self.beside(true, steps))
    }

    /// The plates of the arrows to the tabs before those that show and to
    /// those after them, where not all show.
    pub fn arrows(&self) -> Option<[Rect; 2]> {
        self.arrowed.then(|| [self.beside(false, 1), self.beside(true, 1)])
    }

    /// The column where the row ends: what is free of the bar begins there,
    /// or ends there in a row that goes from the right to the left.
    pub fn end(&self) -> i32 {
        let last = self.plus().or(self.arrows().map(|[_, later]| later));
        let last = last.unwrap_or_else(|| self.zoom.rect(self.at));
        if self.row.mirrored { last.x } else { last.right() }
    }

    /// What of the bar the point (`x`, `y`) is on. The rows above the tabs
    /// are theirs too: the top edge of a screen is the easiest to reach.
    pub fn part_at(&self, x: i32, y: i32) -> Option<TabPart> {
        if y >= self.zoom.pixels(self.at.bottom()) {
            return None;
        }
        let on = |plate: Rect| (plate.x..plate.right()).contains(&x);
        let tab = self.showing().find(|tab| self.tab(*tab).is_some_and(on));
        if let Some(tab) = tab {
            let crossed = self.close(tab).is_some_and(|plate| plate.contains(x, y));
            return Some(if crossed { TabPart::Close(tab) } else { TabPart::Tab(tab) });
        }
        if self.plus().is_some_and(on) {
            return Some(TabPart::New);
        }
        let [earlier, later] = self.arrows()?;
        let arrow = on(later).then_some(TabPart::Later);
        arrow.or_else(|| on(earlier).then_some(TabPart::Earlier))
    }

    /// The place in the row where a tab goes that is let go at the column
    /// `x`: before the tab of that number, or after the last.
    pub fn place_at(&self, x: i32) -> usize {
        let past = |tab: &usize| {
            self.tab(*tab).is_some_and(|tab| {
                let middle = tab.x + tab.w / 2;
                if self.row.mirrored { x < middle } else { x >= middle }
            })
        };
        self.row.first + self.showing().take_while(past).count()
    }

    /// The line that shows the place `place` of the row, `width` wide.
    fn mark(&self, place: usize, width: i32) -> Rect {
        let along = place.saturating_sub(self.row.first).min(self.shown) as i32;
        let along = along * (self.width + self.between) - self.between / 2;
        let x = if self.row.mirrored { self.at.right() - along } else { self.at.x + along };
        let points = Rect { x: x - width / 2, w: width, ..self.at };
        self.zoom.rect(points)
    }
}

/// One tab as it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tab<'a> {
    /// The title of its window.
    pub title: &'a str,
    /// Whether that has changes not saved.
    pub edited: bool,
}

/// What a bar of tabs shows beside where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown<'a> {
    /// The tabs, in their order.
    pub tabs: &'a [Tab<'a>],
    /// What the pointer is on.
    pub lit: Option<TabPart>,
    /// What is pressed.
    pub pressed: Option<TabPart>,
    /// The place in the row where the tab in the person's hand would go.
    pub place: Option<usize>,
    /// Which of the tabs is in the person's hand.
    pub in_hand: Option<usize>,
}

/// The picture of the windows' app beside their titles.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Sign<'a> {
    /// Its icon.
    Icon(&'a AppIcon),
    /// The wrench of an app in the making.
    Wrench,
    /// It has none.
    Plain,
}

impl Sign<'_> {
    fn draw(self, theme: &Theme, at: Rect, canvas: &mut Canvas<'_>) {
        match self {
            Sign::Icon(own) if own.side() == at.w => own.draw(canvas, (at.x, at.y)),
            Sign::Icon(own) => own.resized(at.w.max(1)).draw(canvas, (at.x, at.y)),
            Sign::Wrench => badge(canvas, at),
            Sign::Plain => icon(canvas, &Theme { icon_side: at.w, ..*theme }, (at.x, at.y)),
        }
    }
}

/// What stands in a row in `room`, each thing `gap` after the one before it,
/// from the end the row starts at.
struct Along {
    room: Rect,
    /// How its title is set.
    face: Face,
    taken: i32,
    gap: i32,
    mirrored: bool,
}

impl Along {
    /// The place of the next thing, `side` wide and high.
    fn next(&mut self, side: i32) -> Rect {
        let Along { room, taken, .. } = *self;
        let x = if self.mirrored { room.right() - taken - side } else { room.x + taken };
        self.taken += side + self.gap;
        Rect::new(x, room.y + (room.h - side) / 2, side, side)
    }

    /// Writes `title` in the room that is left, cut to what fits.
    fn title(&self, canvas: &mut Canvas<'_>, letters: &dyn Letters, title: &str, ink: Colour) {
        let (face, room) = (self.face, self.room);
        let Some(fits) = fitted(letters, face, room.w - self.taken, title) else { return };
        let end = room.right() - self.taken;
        let x = if self.mirrored { end - letters.width(face, &fits) } else { room.x + self.taken };
        letters.write(canvas, (x, middle(letters, face, room.y, room.h)), face, &fits, ink);
    }
}

/// Draws `strokes` in the middle of `plate`, half as large.
fn strokes(canvas: &mut Canvas<'_>, theme: &Theme, plate: Rect, strokes: &[Stroke], ink: Colour) {
    let side = plate.w as f32 / 2.0;
    let point = |(x, y): (f32, f32)| {
        let along = |from: i32, room: i32, at: f32| {
            from as f32 + (room as f32 - side) / 2.0 + at * side / SIGN_BOX
        };
        (along(plate.x, plate.w, x), along(plate.y, plate.h, y))
    };
    let lines: Vec<Line> =
        strokes.iter().map(|(from, to)| Line { from: point(*from), to: point(*to) }).collect();
    canvas.stroke(&lines, theme.tabs.stroke_tenths as f32 / 10.0, ink);
}

/// Draws a sign on its plate: the plate shows under the pointer and while
/// it is pressed.
fn sign(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    plate: Rect,
    marks: &[Stroke],
    (lit, pressed): (bool, bool),
    ink: Colour,
) {
    let look = &theme.tabs;
    let radius = look.radius;
    if lit || pressed {
        let fill = if pressed { look.sign_pressed } else { look.sign_lit };
        canvas.round(plate, all_round(radius), |_| fill);
        canvas.ring(plate, radius, theme.hairline, look.sign_line);
    }
    let ink = if pressed { look.sign_pressed_ink.unwrap_or(ink) } else { ink };
    strokes(canvas, theme, plate, marks, ink);
}

/// Draws one tab.
#[allow(clippy::too_many_arguments, reason = "where it is, what it shows and how it is touched")]
fn tab(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    letters: &dyn Letters,
    laid: &Laid,
    shown: &Shown<'_>,
    number: usize,
    picture: Sign<'_>,
    ink: Colour,
) {
    let (Some(around), Some(close)) = (laid.tab(number), laid.close(number)) else { return };
    let Some(its) = shown.tabs.get(number) else { return };
    let look = &theme.tabs;
    let front = laid.row.front == number;
    let touched = |part: Option<TabPart>| part == Some(TabPart::Tab(number));
    let on = touched(shown.lit) || shown.lit == Some(TabPart::Close(number));
    // It stands on the edge below it: its lower corners are past its rows.
    let standing = Rect { h: around.h + look.radius + theme.hairline, ..around };
    let fill = |y: i32| match (front, on) {
        (true, _) => look.front.at(y - around.y, around.h),
        (false, true) => look.lit,
        (false, false) => look.other,
    };
    canvas.round(standing, all_round(look.radius), fill);
    let line = if front || on { look.front_line } else { look.line };
    canvas.ring(standing, look.radius, theme.hairline, line);
    if front && look.top_rows > 0 {
        let radius = look.radius.min(look.top_rows);
        let top = Rect { h: look.top_rows, ..around };
        canvas.round(top, [radius, radius, 0, 0], |_| look.top);
    }

    let room = Rect::new(around.x + look.room, around.y, around.w - 2 * look.room, around.h);
    // The title ends before the cross, and a tab too narrow for that and the
    // icon has no icon.
    let room = Rect {
        x: room.x + if laid.row.mirrored { close.w } else { 0 },
        w: room.w - close.w,
        ..room
    };
    let face = theme.text.tab_face(front);
    let mut along = Along { room, face, taken: 0, gap: look.gap, mirrored: laid.row.mirrored };
    if look.icon_side + look.gap <= room.w {
        picture.draw(theme, along.next(look.icon_side), canvas);
    }
    if its.edited {
        canvas.round(along.next(look.dot), all_round(look.dot / 2), |_| look.edited);
    }
    let faded = shown.in_hand == Some(number);
    let ink = if faded { ink.covering(ink.cover / 2) } else { ink };
    along.title(canvas, letters, its.title, ink);
    let pressed = shown.pressed == Some(TabPart::Close(number));
    sign(canvas, theme, close, &CLOSE, (shown.lit == Some(TabPart::Close(number)), pressed), ink);
}

/// Draws the tabs of `laid` as `shown` has them, each with `picture` and its
/// words in `ink`.
pub(crate) fn draw(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    letters: &dyn Letters,
    laid: &Laid,
    shown: &Shown<'_>,
    picture: Sign<'_>,
    ink: Colour,
) {
    for number in laid.showing() {
        tab(canvas, theme, letters, laid, shown, number, picture, ink);
    }
    let touched = |part: TabPart| (shown.lit == Some(part), shown.pressed == Some(part));
    if let Some(plus) = laid.plus() {
        sign(canvas, theme, plus, &PLUS, touched(TabPart::New), ink);
    }
    if let Some([earlier, later]) = laid.arrows() {
        let (back, on) = if laid.row.mirrored {
            (&TO_THE_RIGHT, &TO_THE_LEFT)
        } else {
            (&TO_THE_LEFT, &TO_THE_RIGHT)
        };
        // An arrow with nothing behind it is faint and cannot be pressed.
        let faint = ink.covering(ink.cover / 3);
        let (before, after) = (laid.row.first > 0, laid.row.first + laid.shown < laid.row.count);
        let of =
            |there: bool, part| if there { (touched(part), ink) } else { ((false, false), faint) };
        let (state, colour) = of(before, TabPart::Earlier);
        sign(canvas, theme, earlier, back, state, colour);
        let (state, colour) = of(after, TabPart::Later);
        sign(canvas, theme, later, on, state, colour);
    }
    if let Some(place) = shown.place {
        let line = laid.mark(place, theme.tabs.mark_width);
        canvas.fill(line, theme.tabs.mark);
    }
}

/// The size of the label of a tab in the person's hand: no wider than a tab
/// gets.
pub fn label_size(theme: &Theme, letters: &dyn Letters, its: Tab<'_>) -> (i32, i32) {
    let look = &theme.tabs;
    let lines = 2 * theme.hairline;
    let dot = if its.edited { look.dot + look.gap } else { 0 };
    let most = look.widest - look.icon_side - look.gap - dot - 2 * look.room;
    let title = letters.width(theme.text.tab_face(false), its.title).min(most.max(0));
    let width = look.icon_side + look.gap + dot + title + 2 * look.room;
    (width + lines, look.height + lines)
}

/// Draws the label of a tab in the person's hand, which goes with the
/// pointer: its icon, the dot and its title in a small box, on a canvas of
/// its size. What the canvas held is gone.
pub fn label(
    theme: &Theme,
    letters: &dyn Letters,
    its: Tab<'_>,
    icon: Option<&AppIcon>,
    mirrored: bool,
    canvas: &mut Canvas<'_>,
) {
    let (look, tip) = (&theme.tabs, &theme.tip);
    let (width, height) = label_size(theme, letters, its);
    let around = Rect::new(0, 0, width, height);
    let radius = look.radius + theme.hairline;
    canvas.clear();
    canvas.round(around, all_round(radius), |_| look.front_line);
    let inside = around.grown(-theme.hairline);
    canvas.round(inside, all_round(radius - theme.hairline), |y| tip.fill.at(y, inside.h));
    let room = Rect::new(inside.x + look.room, inside.y, inside.w - 2 * look.room, inside.h);
    let face = theme.text.tab_face(false);
    let mut along = Along { room, face, taken: 0, gap: look.gap, mirrored };
    let picture = icon.map_or(Sign::Plain, Sign::Icon);
    picture.draw(theme, along.next(look.icon_side), canvas);
    if its.edited {
        canvas.round(along.next(look.dot), all_round(look.dot / 2), |_| look.edited);
    }
    along.title(canvas, letters, its.title, tip.words);
}

/// How long a dash of an outline is, and the room after it, in widths of its
/// line.
const DASH: (i32, i32) = (4, 3);

/// How wide the line of an outline is.
pub fn outline_width(theme: &Theme) -> i32 {
    2 * theme.hairline
}

/// Draws the outline of the window a tab in the person's hand would make, in
/// dashes around the box `size` wide and high at (0, 0), where it lies in
/// `canvas`. What the canvas held is gone.
pub fn outline(theme: &Theme, size: (i32, i32), canvas: &mut Canvas<'_>) {
    let line = outline_width(theme);
    let (dash, step) = (DASH.0 * line, (DASH.0 + DASH.1) * line);
    let colour = theme.tabs.outline;
    canvas.clear();
    let seen = canvas.rect();
    let along = |length: i32, from: i32, to: i32| {
        // The dashes that reach into what the canvas holds, and no other.
        let first = (from.div_euclid(step) - 1).max(0);
        (first..).map(move |at| at * step).take_while(move |at| *at < length.min(to))
    };
    let (width, height) = size;
    for x in along(width, seen.x, seen.right()) {
        let long = dash.min(width - x);
        canvas.fill(Rect::new(x, 0, long, line), colour);
        canvas.fill(Rect::new(x, height - line, long, line), colour);
    }
    for y in along(height, seen.y, seen.bottom()) {
        let long = dash.min(height - y);
        canvas.fill(Rect::new(0, y, line, long), colour);
        canvas.fill(Rect::new(width - line, y, line, long), colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Bar, Button, Layout, Part, Shape};
    use crate::letters::Fixed;

    const ROW: Row = Row { count: 3, front: 0, first: 0, plus: true, mirrored: false };

    fn layout(theme: &Theme, width: i32, row: Row) -> Layout {
        Layout::of(theme, (width, 200), Shape::Normal, Bar::Full, None).with_tabs(theme, Some(row))
    }

    fn laid(width: i32, row: Row) -> Laid {
        layout(&Theme::basic(), width, row).tabs.unwrap()
    }

    #[test]
    fn tabs_are_as_wide_as_a_tab_gets_then_narrower_and_then_some_alone_show() {
        let theme = Theme::basic();
        let width = |of: &Laid, tab| of.tab(tab).map(|tab| tab.w);
        let wide = laid(1200, ROW);
        assert_eq!(width(&wide, 0), Some(theme.tabs.widest));
        assert!(wide.shows_all() && wide.arrows().is_none());
        let narrow = laid(800, Row { count: 5, ..ROW });
        let each = width(&narrow, 4).unwrap();
        assert!(narrow.shows_all() && each < theme.tabs.widest && each >= theme.tabs.least);
        let many = laid(700, Row { count: 40, ..ROW });
        assert!(!many.shows_all() && many.arrows().is_some());
        assert!(width(&many, 0).unwrap() >= theme.tabs.least);
        assert_eq!((many.tab(39), many.close(39)), (None, None));
    }

    #[test]
    fn a_tab_that_does_not_show_is_reached_by_the_least_way() {
        let many = laid(700, Row { count: 40, ..ROW });
        let shown = (0..40).filter(|tab| many.tab(*tab).is_some()).count();
        assert_eq!(many.first_for(shown - 1), 0);
        assert_eq!(many.first_for(shown), 1);
        let end = laid(700, Row { count: 40, first: 99, ..ROW });
        assert_eq!(end.row().first, 40 - shown);
        assert_eq!((end.first_for(2), end.first_for(39)), (2, 40 - shown));
    }

    #[test]
    fn the_strip_before_the_buttons_stays_free_however_many_tabs_there_are() {
        let theme = Theme::basic();
        for (count, width) in [(1, 300), (3, 500), (60, 700), (100, 200), (2, 160)] {
            for mirrored in [false, true] {
                let layout = layout(&theme, width, Row { count, mirrored, ..ROW });
                let free = layout.button(Button::Minimize).x - theme.title_gap - 4;
                let y = theme.bar / 2;
                assert_eq!(layout.part_at(free, y), Part::Title, "{count} in {width}");
            }
        }
    }

    #[test]
    fn a_point_is_on_what_shows_there() {
        let theme = Theme::basic();
        let layout = layout(&theme, 900, ROW);
        let laid = layout.tabs.unwrap();
        let middle = |of: Rect| (of.x + of.w / 2, of.y + of.h / 2);
        let part = |(x, y)| layout.part_at(x, y);
        assert_eq!(part(middle(laid.tab(1).unwrap())), Part::Tab(TabPart::Tab(1)));
        assert_eq!(part(middle(laid.close(2).unwrap())), Part::Tab(TabPart::Close(2)));
        assert_eq!(part(middle(laid.plus().unwrap())), Part::Tab(TabPart::New));
        assert_eq!(part((laid.end() + 20, 20)), Part::Title);
        // The rows above a tab are the tab's.
        assert_eq!(part((laid.tab(1).unwrap().x + 9, 5)), Part::Tab(TabPart::Tab(1)));
        let many = super::tests::laid(700, Row { count: 40, first: 5, ..ROW });
        let [earlier, later] = many.arrows().unwrap();
        let on = |plate| many.part_at(middle(plate).0, middle(plate).1);
        assert_eq!((on(earlier), on(later)), (Some(TabPart::Earlier), Some(TabPart::Later)));
    }

    #[test]
    fn a_row_from_the_right_to_the_left_is_the_other_one_mirrored() {
        let (one, other) = (laid(900, ROW), laid(900, Row { mirrored: true, ..ROW }));
        assert!(one.tab(0).unwrap().x < one.tab(1).unwrap().x);
        assert!(other.tab(0).unwrap().x > other.tab(1).unwrap().x);
        assert!(one.close(0).unwrap().x > one.tab(0).unwrap().x + 80);
        assert!(other.close(0).unwrap().x < other.tab(0).unwrap().x + 20);
        assert!(one.plus().unwrap().x > one.tab(2).unwrap().x);
        assert!(other.plus().unwrap().x < other.tab(2).unwrap().x);
        // Of a row with arrows, the one to the earlier tabs is at its start.
        let many = laid(700, Row { count: 40, mirrored: true, ..ROW });
        let [earlier, later] = many.arrows().unwrap();
        assert!(earlier.x > many.tab(0).unwrap().x && later.x < many.tab(0).unwrap().x);
    }

    #[test]
    fn a_tab_is_let_go_between_the_middles_of_two() {
        for mirrored in [false, true] {
            let laid = laid(900, Row { mirrored, ..ROW });
            let middle = |tab: usize| laid.tab(tab).map(|tab| tab.x + tab.w / 2).unwrap();
            let on = if mirrored { -4 } else { 4 };
            assert_eq!(laid.place_at(middle(0) - on), 0);
            assert_eq!(laid.place_at(middle(0) + on), 1);
            assert_eq!(laid.place_at(middle(1) + on), 2);
            assert_eq!(laid.place_at(middle(2) + 40 * on), 3);
        }
    }

    #[test]
    fn the_places_in_pixels_are_those_in_points_at_every_scale() {
        for scale in [1.25, 1.5, 2.0, 3.0] {
            let zoom = Zoom::of(scale).unwrap();
            let laid = laid(700, Row { count: 40, first: 3, ..ROW });
            let large = laid.zoomed(zoom);
            for tab in 0..40 {
                assert_eq!(large.tab(tab), laid.tab(tab).map(|tab| zoom.rect(tab)));
                assert_eq!(large.close(tab), laid.close(tab).map(|close| zoom.rect(close)));
            }
        }
    }

    /// What the bar of `row` has at the pixels, drawn as `shown`.
    fn drawn(theme: &Theme, row: Row, shown: Shown<'_>) -> (Layout, Rect, Vec<u8>) {
        let layout = layout(theme, 700, row);
        let look = crate::Look {
            title: "",
            acting: None,
            active: true,
            icon: None,
            elevated: false,
            developed: false,
            edited: false,
            opens: false,
            kept: false,
            lit: crate::Lit::NONE,
            pressed: None,
            tabs: Some(shown),
        };
        let rect = Rect::new(0, 0, layout.frame.w, layout.bar_rows());
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        crate::draw::frame(
            theme,
            &Fixed::new(),
            &layout,
            &look,
            &mut Canvas::over(rect, &mut pixels),
        );
        (layout, rect, pixels)
    }

    #[test]
    fn a_dot_shows_on_the_tab_that_is_not_saved_and_on_no_other() {
        let theme = Theme::basic();
        let tabs = [Tab { title: "One", edited: false }, Tab { title: "Two", edited: true }];
        let shown = Shown { tabs: &tabs, lit: None, pressed: None, place: None, in_hand: None };
        let (layout, rect, pixels) = drawn(&theme, Row { count: 2, ..ROW }, shown);
        let dot = theme.tabs.edited;
        let has = |tab: Rect| {
            let columns = tab.x..tab.right();
            columns.flat_map(|x| (tab.y..tab.bottom()).map(move |y| (x, y))).any(|(x, y)| {
                crate::draw::tests::at(&pixels, rect, x, y) == [dot.red, dot.green, dot.blue, 255]
            })
        };
        let laid = layout.tabs.unwrap();
        assert_eq!((has(laid.tab(0).unwrap()), has(laid.tab(1).unwrap())), (false, true));
    }

    #[test]
    fn the_place_for_a_tab_in_the_hand_shows_between_two() {
        let theme = Theme::basic();
        let tabs = [Tab { title: "A", edited: false }; 3];
        let shown = |place| Shown { tabs: &tabs, lit: None, pressed: None, place, in_hand: None };
        let (layout, rect, with) = drawn(&theme, ROW, shown(Some(1)));
        let (.., without) = drawn(&theme, ROW, shown(None));
        let laid = layout.tabs.unwrap();
        let (x, y) = (laid.tab(0).unwrap().right(), laid.tab(0).unwrap().y + 10);
        let at = |pixels: &[u8]| crate::draw::tests::at(pixels, rect, x, y);
        let mark = theme.tabs.mark;
        assert_eq!(at(&with), [mark.red, mark.green, mark.blue, 255]);
        assert_ne!(at(&without), at(&with));
    }

    #[test]
    fn a_label_has_the_corners_of_a_tab_and_the_tab_that_shows_the_heavier_title() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let its = Tab { title: "colors.json", edited: false };
        let (width, height) = label_size(&theme, &letters, its);
        let rect = Rect::new(0, 0, width, height);
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        label(&theme, &letters, its, None, false, &mut Canvas::over(rect, &mut pixels));
        let cover = |x: i32| crate::draw::tests::at(&pixels, rect, x, 0)[3];
        // Past the corner the line goes straight along the top.
        assert_eq!(cover(0), 0);
        assert_eq!(cover(theme.tabs.radius + theme.hairline), cover(width / 2));
        assert_ne!(cover(width / 2), 0);
        assert!(theme.text.tab_face(true).weight > theme.text.tab_face(false).weight);
    }

    #[test]
    fn a_label_is_no_wider_than_a_tab_gets() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let long = "A title that goes on and on, as titles of documents do".repeat(3);
        let of = |title: &str| label_size(&theme, &letters, Tab { title, edited: true });
        assert!(of("a").0 < of("a longer one").0);
        assert_eq!(of(&long).0, theme.tabs.widest + 2 * theme.hairline);
    }

    #[test]
    fn an_outline_in_strips_is_the_outline_as_a_whole() {
        let theme = Theme::basic();
        let size = (90, 60);
        let whole = Rect::new(0, 0, size.0, size.1);
        let of = |rect: Rect| {
            let mut pixels = vec![0; Canvas::bytes_of(&rect)];
            outline(&theme, size, &mut Canvas::over(rect, &mut pixels));
            pixels
        };
        let (all, foot) = (of(whole), of(Rect::new(0, 58, 90, 2)));
        assert_eq!(all[58 * 90 * 4..], foot);
        assert!(foot.iter().any(|byte| *byte != 0) && foot.contains(&0));
    }
}
