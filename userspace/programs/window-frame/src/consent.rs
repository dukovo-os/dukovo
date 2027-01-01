// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card windowd shows when the person has to say yes or no (ADRs
//! 1048 and 1087): before an AI client uses an app, or a program gets a
//! shortcut that works from anywhere.
//!
//! A card is a box in the look of the other boxes windowd shows
//! ([`crate::panel`]). From its top it has a strip with windowd's mark,
//! which says that the card is windowd's and no program's; an icon beside
//! the [parts](Part) that say who asks and for what; the person's choices
//! as buttons in a band of their own; and, where there is something to
//! say of the card itself, a line at its foot. [`place`] says how large
//! the card is and where each part that can be pressed lies, from the
//! card's own top left corner; [`draw`] draws it. What a press does is
//! windowd's to know.
//!
//! What a program chose stands in a [`Span`] of its own kind, a frame or
//! a line of its own, and is written as it is: windowd has made it
//! plain before it comes here.

pub(crate) mod flow;
pub(crate) mod icons;
mod parts;
#[cfg(test)]
pub(crate) mod tests;

use crate::canvas::{Canvas, Colour, Rect, all_round};
use crate::draw::{shield, tick};
use crate::letters::{Face, Letters, middle, words};
use crate::panel::{cast, with_shadow};
pub use crate::picker::Part as Place;
use crate::picker::WHOLE;
use crate::theme::Theme;
pub use parts::DETAILS;
pub(crate) use parts::Set;
use parts::{Column, Item, plain};

/// The mark in the card's strip.
const MARK: &str = "Dukovo";

/// The tag of a card that offers no yes, because someone else set that.
const LOCKED: &str = "Locked";

/// The word over a card that was withdrawn.
const WITHDRAWN: &str = "Withdrawn";

/// How a piece of a line is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// As the card's own words are.
    Words,
    /// As a name: bold, in the color of text.
    Name,
    /// As a path or a command line: in the letters of a terminal.
    Code,
}

/// A piece of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span<'a> {
    /// What it says.
    pub text: &'a str,
    /// How it is written. A piece that is data keeps its own direction:
    /// it is laid out by itself, whatever is written before and after it.
    pub kind: Kind,
}

/// The icon beside a card's words, or before a part's: one the crate
/// draws itself, or an app's own as windowd has it, square, `size` pixels
/// on a side, four bytes a pixel as [`crate::Canvas::picture`] takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon<'a> {
    /// The sign of an AI client.
    Client,
    /// A circle with an `i`.
    Note,
    /// A triangle with an exclamation mark.
    Warning,
    /// A circle with a bar: nothing can be allowed.
    Blocked,
    /// A lock: someone else set this.
    Lock,
    /// A globe.
    Address,
    /// A person.
    Person,
    /// A key of a keyboard.
    Key,
    /// An app's own.
    App {
        /// Its width and height.
        size: i32,
        /// Its pixels.
        pixels: &'a [u8],
    },
}

/// An app of a list the person picks one of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// Its icon; the last row, for none of them, has no icon.
    pub icon: Option<Icon<'a>>,
    /// Its name.
    pub name: &'a str,
    /// Its own words, on a smaller line.
    pub says: &'a str,
}

/// Something to pick by its picture: a window or a screen. The card has a
/// place for the picture ([`Placed::pictures_at`]), and whoever shows the
/// card draws it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile<'a> {
    /// Its name.
    pub name: &'a str,
    /// What more there is to say of it, on a smaller line.
    pub says: &'a str,
    /// Whether it cannot be picked any more.
    pub off: bool,
}

/// A part of what a card says, each below the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part<'a> {
    /// A framed line that says who the client is, with a tag at its end
    /// where there is one ("Remote").
    Who {
        /// What it came from.
        icon: Icon<'a>,
        /// Who it is.
        words: &'a [Span<'a>],
        /// The tag.
        tag: Option<&'a str>,
    },
    /// What the card asks: larger, in the color of an instruction.
    Sentence(&'a [Span<'a>]),
    /// What an app would do, in its own words: larger, in the color of
    /// text.
    Action(&'a [Span<'a>]),
    /// A plain line of the card's own words.
    Text(&'a [Span<'a>]),
    /// A quiet line of the card's own words.
    Quiet(&'a [Span<'a>]),
    /// What an app says of itself, framed apart from the card's words.
    Quote {
        /// Whose words they are ("Notes says:").
        whose: &'a str,
        /// The words.
        words: &'a str,
    },
    /// A value the sentence does not hold: `label: value`.
    Line {
        /// What it is.
        label: &'a str,
        /// The value.
        value: &'a str,
    },
    /// A framed line of something to know first.
    Flag {
        /// Whether it warns.
        warns: bool,
        /// What it says.
        words: &'a [Span<'a>],
    },
    /// A whole address, wrapped wherever a line is full and never cut,
    /// with its host bold and underlined.
    Address {
        /// What comes before the host.
        before: &'a str,
        /// The host.
        host: &'a str,
        /// What comes after it.
        after: &'a str,
    },
    /// Apps to pick one of.
    Pick {
        /// The apps, and a last row for none of them.
        rows: &'a [Row<'a>],
        /// The one picked.
        picked: usize,
    },
    /// Windows and screens to pick one of, side by side in rows. A card
    /// with them is wider than others.
    Tiles {
        /// What there is.
        tiles: &'a [Tile<'a>],
        /// The one picked: none, if there are no more than that.
        picked: usize,
    },
    /// Windows laid out on a screen: a small picture of it, and beside it a
    /// line for each place, or below it where a line has no room.
    Laid {
        /// Each place, with the name of what goes there.
        places: &'a [(Place, &'a str)],
        /// What there is to say of each.
        lines: &'a [Vec<Span<'a>>],
    },
    /// A picture that the card is about: whole, as large as it is where the
    /// card has the room, and smaller where it has not. A card with one is
    /// wider than others.
    Picture {
        /// Its width and height.
        size: (i32, i32),
        /// Its pixels, as [`Canvas::lay`] takes them. A picture that has not
        /// as many as its size is an empty frame.
        pixels: &'a [u8],
    },
    /// A box to tick.
    Tick {
        /// What it says.
        words: &'a str,
        /// Whether it is ticked.
        on: bool,
    },
    /// What opens to show each value whole.
    Details {
        /// Whether it is open.
        open: bool,
        /// Each value's label, and the value: shown when it is open.
        lines: &'a [(&'a str, &'a str)],
    },
}

/// Whether a card can be answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// It can.
    #[default]
    Ready,
    /// Not yet: its buttons are dimmed, and have dashed frames in high
    /// contrast.
    Held,
    /// Not any more: it is faded, with the word Withdrawn over it.
    Withdrawn,
}

/// A button of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button<'a> {
    /// What it says.
    pub words: &'a str,
    /// Whether it cannot be pressed while the others can, and looks as
    /// each does while the card is held.
    pub off: bool,
}

/// What a card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card<'a> {
    /// The words after the mark in its strip ("AI client").
    pub about: &'a str,
    /// Whether the strip has the tag Locked.
    pub locked: bool,
    /// The icon beside the parts.
    pub icon: Icon<'a>,
    /// What it says.
    pub parts: &'a [Part<'a>],
    /// The buttons, in their order. They take another row where one is
    /// too short for them.
    pub buttons: &'a [Button<'a>],
    /// Which button is the default, which has the default's look.
    pub default: usize,
    /// The line at its foot.
    pub foot: Option<&'a str>,
    /// How many cards wait behind it: up to two edges show.
    pub behind: usize,
    /// Whether it can be answered.
    pub state: State,
}

/// What of a card can be pressed or has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// The button of this place.
    Button(usize),
    /// The row of this place in the list of apps, or the tile of it.
    Row(usize),
    /// The box to tick.
    Tick,
    /// What opens the details.
    Details,
}

/// What the pointer and the keyboard are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lit {
    /// What the pointer is on.
    pub hot: Option<Spot>,
    /// What has the keyboard, with the ring that shows it.
    pub keyed: Option<Spot>,
}

/// How large a card is, and where what can be pressed lies, from its
/// own top left corner.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// The card's width and height, with the edges behind it.
    pub size: (i32, i32),
    /// Each spot that shows while the card is not scrolled, and its
    /// rectangle: the rows, the box and the details that lie in the
    /// view, and then the buttons.
    pub spots: Vec<(Spot, Rect)>,
    /// Where the parts show.
    pub view: Rect,
    /// How high the parts are with the room around them: more than
    /// [`Placed::view`] has when they scroll.
    pub whole: i32,
    /// How many rows of the view the parts fade over where it cuts them: a
    /// quarter of it at the most, so that a low one stays clear.
    pub fade: i32,
    /// How many rows of the parts there are to read before a yes counts:
    /// all of them, or those above the tiles to pick one of.
    pub read: i32,
    /// The place of each tile's picture, as if the view showed them all.
    pictures: Vec<Rect>,
    /// The spots among the parts, as if the view showed them all.
    inside: Vec<(Spot, Rect)>,
    /// The buttons.
    buttons: Vec<(Spot, Rect)>,
}

impl Placed {
    /// The furthest the parts can be scrolled.
    pub fn most_scrolled(&self) -> i32 {
        (self.whole - self.view.h).max(0)
    }

    /// Every spot, shown or scrolled away, in the order the keyboard goes
    /// through them.
    pub fn every_spot(&self) -> impl Iterator<Item = Spot> + '_ {
        self.inside.iter().chain(&self.buttons).map(|(spot, _)| *spot)
    }

    /// The spots that show while the parts are scrolled `scrolled`
    /// rows, each cut to what shows of it.
    pub fn spots_at(&self, scrolled: i32) -> Vec<(Spot, Rect)> {
        let scrolled = scrolled.clamp(0, self.most_scrolled());
        let shown = self.inside.iter().filter_map(|(spot, rect)| {
            let rect = rect.moved(0, -scrolled).shared(&self.view);
            (!rect.is_empty()).then_some((*spot, rect))
        });
        shown.chain(self.buttons.iter().copied()).collect()
    }

    /// The place of each tile's picture while the parts are scrolled
    /// `scrolled` rows, and what of the view shows it clear. A picture is
    /// drawn over the card, so it ends where the parts begin to fade.
    pub fn pictures_at(&self, scrolled: i32) -> impl Iterator<Item = (Rect, Rect)> + '_ {
        let scrolled = scrolled.clamp(0, self.most_scrolled());
        let above = if scrolled > 0 { self.fade } else { 0 };
        let below = if scrolled < self.most_scrolled() { self.fade } else { 0 };
        let view = self.view;
        let clear = Rect::new(view.x, view.y + above, view.w, view.h - above - below);
        self.pictures.iter().map(move |rect| {
            let rect = rect.moved(0, -scrolled);
            (rect, rect.shared(&clear))
        })
    }

    /// How far the parts are to be scrolled, from `scrolled`, for
    /// `spot` to show whole, as when the keyboard goes to it.
    pub fn shows(&self, spot: Spot, scrolled: i32) -> i32 {
        let scrolled = scrolled.clamp(0, self.most_scrolled());
        let Some((_, rect)) = self.inside.iter().find(|(each, _)| *each == spot) else {
            return scrolled;
        };
        let least = rect.bottom() - self.view.bottom();
        let most = rect.y - self.view.y;
        scrolled.max(least).min(most).clamp(0, self.most_scrolled())
    }

    /// Every pixel of the card, with the line outside it and its
    /// shadow: the rectangle of a canvas it shows whole in.
    pub fn bounds(&self, theme: &Theme) -> Rect {
        let line = theme.hairline;
        let around = Rect::new(0, 0, self.size.0, self.size.1).grown(line);
        with_shadow(theme, around, theme.banner.shadow_rows.max(line) - line)
    }
}

/// A card laid out, to be drawn as often as something of it is lit or it
/// is scrolled: its words are wrapped once, and they can be many.
#[derive(Debug, Default)]
pub struct Laid {
    /// How large it is, and where what can be pressed lies.
    pub placed: Placed,
    /// The card's box, without the edges behind it.
    around: Rect,
    /// The line around the box.
    frame: i32,
    strip: Rect,
    /// The band of the buttons.
    band: Rect,
    /// The room the big icon stands in.
    icon: Rect,
    /// Where the column of parts starts, unscrolled.
    column_at: (i32, i32),
    /// What is drawn in the column, what of it can be pressed, and how
    /// high it is: kept, so that the rest of the card can be laid out again
    /// without it ([`Laid::relay`]).
    items: Vec<Item>,
    spots: Vec<(Spot, Rect)>,
    height: i32,
    /// The places of the tiles' pictures in the column, and where the tiles
    /// begin.
    pictures: Vec<Rect>,
    tiles_from: Option<i32>,
    /// How many edges of waiting cards have room below the card.
    edges: usize,
    /// The rectangle of each part in the column.
    #[cfg(test)]
    parts: Vec<Rect>,
    foot: Vec<flow::Line>,
}

/// The rows of the buttons: each takes as many as fit, and each row
/// ends where the band does.
pub(crate) fn button_rows(
    set: Set<'_>,
    width: i32,
    aside: i32,
    buttons: &[Button<'_>],
) -> (Vec<Rect>, i32) {
    let face = set.body();
    let height = set.em(185).max(set.letters.rows(face) + 2 * set.em(30));
    let gap = set.em(45);
    let wide = |words: &str| (set.letters.width(face, words) + 2 * set.em(95)).max(set.em(440));
    let mut rects: Vec<Rect> = Vec::new();
    let (mut first, mut right, mut top) = (0, aside, 0);
    let end_row = |rects: &mut [Rect], right: i32| {
        let over = width - aside - (right - gap);
        rects.iter_mut().for_each(|rect| rect.x += over);
    };
    for button in buttons {
        // One that alone is wider than the card is cut.
        let across = wide(button.words).min(width - 2 * aside);
        if rects.len() > first && right + across > width - aside {
            end_row(&mut rects[first..], right);
            (first, right, top) = (rects.len(), aside, top + height + set.em(50));
        }
        rects.push(Rect::new(right, top, across, height));
        right += across + gap;
    }
    if rects.len() > first {
        end_row(&mut rects[first..], right);
    }
    let all = rects.last().map_or(0, Rect::bottom);
    (rects, all)
}

/// The card's width: 33 em, or 46 with tiles to pick one of or a picture, or as much more
/// as its widest button needs, and never more than the `room` the screen has
/// for it.
fn width_of(set: Set<'_>, card: &Card<'_>, room: i32) -> i32 {
    let pictured = |part: &Part<'_>| matches!(part, Part::Tiles { .. } | Part::Picture { .. });
    let tiles = card.parts.iter().any(pictured);
    let widest = card
        .buttons
        .iter()
        .map(|button| set.letters.width(set.body(), button.words) + 2 * set.em(95))
        .max()
        .unwrap_or(0);
    set.em(if tiles { 4600 } else { 3300 }).max(widest + 2 * (set.em(60) + set.frame(1))).min(room)
}

/// The room around the card's parts and its big icon, at their sides.
fn sides(set: Set<'_>) -> (i32, i32) {
    (set.em(110), set.em(260))
}

/// Where the column of parts starts in a card, from its left.
fn column_x(set: Set<'_>) -> i32 {
    let (pad, side) = sides(set);
    set.frame(1) + pad + side + set.em(80)
}

/// Lays `card` out, whose words are written in `letters`, for a screen that
/// leaves it `room`: as many columns and rows. It is no wider than that,
/// and no higher where its parts can scroll. A screen too low for that
/// loses the edges of the cards that wait first, then the line at the foot,
/// and its buttons stay.
pub fn lay(theme: &Theme, letters: &dyn Letters, card: &Card<'_>, room: (i32, i32)) -> Laid {
    let set = Set { theme, letters };
    let width = width_of(set, card, room.0);
    let parts_width = width - column_x(set) - set.frame(1) - sides(set).0;
    let column = Column::of(set, parts_width, card.parts);
    let mut laid = Laid {
        height: column.height(),
        items: column.items,
        spots: column.spots,
        pictures: column.pictures,
        tiles_from: column.tiles_from,
        #[cfg(test)]
        parts: column.parts,
        ..Laid::default()
    };
    laid.relay(theme, letters, card, room);
    laid
}

/// The rows the foot of a card `foot` high takes, with its line and the
/// room around it.
fn foot_band(set: Set<'_>, foot: i32) -> i32 {
    set.theme.hairline + 2 * set.em(45) + foot
}

impl Laid {
    /// Lays out all of `card` but its parts again, with the theme, the
    /// letters and the `room` it was laid out with by [`lay`]: its strip,
    /// its buttons, its foot and the edges behind it. It is what a change
    /// of how many cards wait takes, whatever the length of the parts.
    pub fn relay(
        &mut self,
        theme: &Theme,
        letters: &dyn Letters,
        card: &Card<'_>,
        (across, most): (i32, i32),
    ) {
        let set = Set { theme, letters };
        let (hairline, frame) = (theme.hairline, set.frame(1));
        let width = width_of(set, card, across);
        let (pad, side) = sides(set);

        let row = set.letters.rows(set.small()).max(theme.icon_side);
        let strip = Rect::new(frame, frame, width - 2 * frame, row + 2 * set.em(50) + hairline);

        let (mut buttons, rows) = button_rows(set, width, frame + set.em(60), card.buttons);
        let band_rows = hairline + rows + 2 * set.em(45);
        let foot_room = width - 2 * (frame + pad) - set.em(170);
        let mut foot = card.foot.map_or_else(Vec::new, |foot| {
            let piece = plain(foot, set.small(), theme.consent.muted);
            flow::wrapped(set.letters, foot_room, &[piece])
        });
        let foot_rows = foot.iter().map(|line| line.rows).sum::<i32>();

        let whole = set.em(100) + self.height.max(side) + set.em(90);

        let edge = set.em(65);
        // A foot's row and two edges have their room whether they show or
        // not: the buttons do not move as other cards come and go. A foot
        // takes two lines in a card narrower than it would be.
        let lines = if width < set.em(3300) { 2 } else { 1 };
        let spare = foot_band(set, lines * set.letters.rows(set.small()));
        let foot_kept = spare.max(if foot.is_empty() { 0 } else { foot_band(set, foot_rows) });
        let base = strip.bottom() + band_rows + frame;
        let least = set.em(300);
        let (edges, foot_kept) = [(2, foot_kept), (0, foot_kept)]
            .into_iter()
            .find(|(edges, foot)| base + edges * edge + foot + least <= most)
            .unwrap_or((0, 0));
        if foot_kept == 0 {
            foot.clear();
        }
        let kept = base + edges * edge + foot_kept;
        // A screen too low even for that is given what it has left, and a
        // line of the parts at the least, so that no card is answered
        // without any of it shown.
        let least = least.min((most - kept).max(set.letters.rows(set.body())));
        let view_rows = whole.min((most - kept).max(least));
        let view = Rect::new(frame, strip.bottom(), width - 2 * frame, view_rows);
        let band = Rect::new(frame, view.bottom(), view.w, band_rows);
        let foot_shown = if foot.is_empty() { 0 } else { foot_band(set, foot_rows) };
        let around = Rect::new(0, 0, width, band.bottom() + foot_shown + frame);
        self.edges = edges as usize;
        let behind = card.behind.min(self.edges) as i32 * edge;

        for rect in &mut buttons {
            rect.y += band.y + hairline + set.em(45);
        }
        let buttons = buttons.into_iter().enumerate().map(|(at, rect)| (Spot::Button(at), rect));
        let column_at = (column_x(set), view.y + set.em(100));
        let inside = self.spots.iter();
        let inside = inside.map(|(spot, rect)| (*spot, rect.moved(column_at.0, column_at.1)));
        let mut placed = Placed {
            size: (width, around.h + behind),
            spots: Vec::new(),
            view,
            whole,
            fade: set.em(120).min(view.h / 4),
            read: self.tiles_from.map_or(whole, |from| set.em(100) + from),
            pictures: self.pictures.iter().map(|it| it.moved(column_at.0, column_at.1)).collect(),
            inside: inside.collect(),
            buttons: buttons.collect(),
        };
        placed.spots = placed.spots_at(0);
        self.placed = placed;
        (self.around, self.frame) = (around, frame);
        (self.strip, self.band, self.foot) = (strip, band, foot);
        self.icon = Rect::new(frame + pad, column_at.1, side, side);
        self.column_at = column_at;
    }
}

/// The color of the card's fill at the row `y` of its box.
pub(crate) fn fill_at(theme: &Theme, around: Rect, y: i32) -> Colour {
    let share = ((y - around.y).clamp(0, around.h) * 255 / around.h.max(1)) as u8;
    theme.consent.pane.towards(theme.consent.background, share)
}

/// The radius of the card's corners.
pub(crate) fn radius_of(theme: &Theme) -> i32 {
    2 * theme.panel.radius
}

/// Draws what lies behind the card and its empty box: the shadow, the
/// edges of the cards that wait, the frame and the fill.
fn draw_box(set: Set<'_>, laid: &Laid, behind: usize, canvas: &mut Canvas<'_>) {
    let theme = set.theme;
    let colors = theme.consent;
    let (around, frame, line) = (laid.around, laid.frame, theme.hairline);
    let radius = radius_of(theme);
    let (frame_color, edge_fill) = if colors.contrast {
        (colors.text, colors.background)
    } else {
        (colors.control, colors.pane)
    };
    if !colors.contrast {
        let outside = around.grown(line);
        let shadow = (theme.banner.shadow_rows, theme.banner.shadow);
        cast(theme, outside, radius + line, shadow, canvas);
    }
    for edge in (1..=behind.min(2) as i32).rev() {
        let inset = edge * set.em(70);
        let bottom = around.bottom() + edge * set.em(65);
        let rows = set.em(220);
        let rect = Rect::new(inset, bottom - rows, around.w - 2 * inset, rows);
        canvas.round(rect, [0, 0, radius, radius], |_| frame_color);
        let inner = rect.grown(-frame);
        let corner = radius - frame;
        canvas.round(inner, [0, 0, corner, corner], |_| edge_fill);
    }
    if !colors.contrast {
        canvas.round(around.grown(line), all_round(radius + line), |_| colors.border);
    }
    canvas.round(around, all_round(radius), |_| frame_color);
    canvas.round(around.grown(-frame), all_round(radius - frame), |y| {
        if colors.contrast { colors.background } else { fill_at(theme, around, y) }
    });
}

/// Draws a tag, such as Locked, that ends at `right` in the rows from
/// `top` for `rows`.
fn locked_tag(set: Set<'_>, (right, top, rows): (i32, i32, i32), canvas: &mut Canvas<'_>) {
    let theme = set.theme;
    let (colors, face, line) = (theme.consent, set.small(), theme.hairline);
    let icon = set.em(100);
    let wide = set.letters.width(face, LOCKED) + icon + set.em(140);
    let height = set.letters.rows(face);
    let rect = Rect::new(right - wide, top + (rows - height) / 2, wide, height);
    canvas.round(rect, all_round(height / 2), |_| colors.control);
    canvas.round(rect.grown(-line), all_round(height / 2 - line), |_| colors.area);
    let at = Rect::new(rect.x + set.em(55), rect.y + (height - icon) / 2, icon, icon);
    icons::draw(canvas, theme, Icon::Lock, at);
    set.letters.write(canvas, (at.right() + set.em(30), rect.y), face, LOCKED, colors.text);
}

/// Draws the strip with windowd's mark.
fn draw_strip(set: Set<'_>, laid: &Laid, card: &Card<'_>, canvas: &mut Canvas<'_>) {
    let theme = set.theme;
    let colors = theme.consent;
    let (strip, line) = (laid.strip, theme.hairline);
    let corner = radius_of(theme) - laid.frame;
    canvas.round(strip, [corner, corner, 0, 0], |_| colors.area);
    let rule = Rect::new(strip.x, strip.bottom() - line, strip.w, line);
    canvas.fill(rule, colors.area_border);
    let rows = strip.h - line;
    let mut x = strip.x + set.em(110);
    let side = theme.icon_side;
    shield(canvas, theme, (x, strip.y + (rows - side) / 2), true);
    x += side + set.em(50);
    let right = strip.right() - set.em(110);
    let small = set.small();
    for (said, face, color) in
        [(MARK, Face::of(small.size, 700), colors.text), (card.about, small, colors.muted)]
    {
        let at = (x, middle(set.letters, face, strip.y, rows));
        words(canvas, set.letters, at, right - x, face, said, color, None);
        x += set.letters.width(face, said) + set.em(50);
    }
    if card.locked {
        locked_tag(set, (right, strip.y, rows), canvas);
    }
}

/// Draws one thing of the column of parts, moved (`x`, `y`).
fn draw_item(set: Set<'_>, item: &Item, lit: Lit, (x, y): (i32, i32), canvas: &mut Canvas<'_>) {
    let theme = set.theme;
    let colors = theme.consent;
    match item {
        Item::Box { rect, radius, width, line, fill: [top, bottom] } => {
            let rect = rect.moved(x, y);
            canvas.round(rect, all_round(*radius), |_| *line);
            let inner = rect.grown(-width);
            canvas.round(inner, all_round((radius - width).max(0)), |row| {
                let share = ((row - inner.y) * 255 / inner.h.max(1)).clamp(0, 255) as u8;
                top.towards(*bottom, share)
            });
        }
        Item::Bar { rect, color } => canvas.fill(rect.moved(x, y), *color),
        Item::Text { at, text, face, color } => {
            let (at, shown) = ((at.0 + x, at.1 + y), canvas.rect());
            // Most of a long card's lines are scrolled away.
            if at.1 < shown.bottom() && at.1 + set.letters.rows(*face) > shown.y {
                set.letters.write(canvas, at, *face, text, *color);
            }
        }
        Item::Icon { rect, icon } => icons::draw(canvas, theme, *icon, rect.moved(x, y)),
        Item::Picture { rect, size, pixels } => {
            let icon = Icon::App { size: *size, pixels };
            icons::draw(canvas, theme, icon, rect.moved(x, y));
        }
        Item::Shown { rect, pixels } => canvas.lay(rect.moved(x, y), pixels),
        Item::Lit { spot, on, off } => {
            let item = if lit.hot == Some(*spot) { Some(on) } else { off.as_ref() };
            if let Some(item) = item {
                draw_item(set, item, lit, (x, y), canvas);
            }
        }
        Item::Radio { rect, on, line } => {
            let rect = rect.moved(x, y);
            icons::disc(canvas, rect, colors.background);
            canvas.ring(rect, rect.w / 2, theme.hairline, *line);
            if *on {
                icons::disc(canvas, rect.grown(-(rect.w / 4).max(1)), colors.accent);
            }
        }
        Item::Tick { rect } => tick(canvas, theme, rect.moved(x, y), colors.text),
        Item::Triangle { rect, open } => {
            let rect = rect.moved(x, y);
            let (left, top) = (rect.x as f32, rect.y as f32);
            let (right, bottom) = (rect.right() as f32, rect.bottom() as f32);
            let corners = if *open {
                [(left, top), (right, top), (f32::midpoint(left, right), bottom)]
            } else {
                [(left, top), (right, f32::midpoint(top, bottom)), (left, bottom)]
            };
            canvas.shape(&corners, colors.link);
        }
    }
}

/// Draws the ring that shows what has the keyboard, just inside `rect`.
pub(crate) fn focus_ring(set: Set<'_>, rect: Rect, radius: i32, canvas: &mut Canvas<'_>) {
    canvas.ring(rect, radius, 2 * set.theme.hairline, set.theme.consent.focus);
}

/// Draws the sign at a cut of the view, at its top edge or at its
/// bottom edge: the parts fade into the card there, up to a line.
fn draw_cut(set: Set<'_>, laid: &Laid, top: bool, canvas: &mut Canvas<'_>) {
    let theme = set.theme;
    let (view, line) = (laid.placed.view, theme.hairline);
    let rows = laid.placed.fade;
    for row in 0..rows {
        let y = if top { view.y + row } else { view.bottom() - 1 - row };
        let cover = ((rows - row) * 230 / rows) as u8;
        let color = if theme.consent.contrast {
            theme.consent.background
        } else {
            fill_at(theme, laid.around, y)
        };
        canvas.fill(Rect::new(view.x, y, view.w, 1), color.covering(cover));
    }
    let y = if top { view.y } else { view.bottom() - line };
    canvas.fill(Rect::new(view.x, y, view.w, line), theme.consent.control);
}

/// Draws the parts where the view shows them, and, where they are more
/// than it has, the signs of that.
fn draw_parts(
    set: Set<'_>,
    laid: &Laid,
    card: &Card<'_>,
    lit: Lit,
    scrolled: i32,
    canvas: &mut Canvas<'_>,
) {
    let placed = &laid.placed;
    let view = placed.view;
    let mut band = canvas.band(view.y, view.bottom());
    let big = laid.icon.moved(0, -scrolled);
    icons::draw(&mut band, set.theme, card.icon, big);
    let at = (laid.column_at.0, laid.column_at.1 - scrolled);
    for item in &laid.items {
        draw_item(set, item, lit, at, &mut band);
    }
    if let Some((_, rect)) = placed.inside.iter().find(|(spot, _)| Some(*spot) == lit.keyed) {
        focus_ring(set, rect.moved(0, -scrolled), 3 * set.theme.hairline, &mut band);
    }
    let most = placed.most_scrolled();
    if most == 0 {
        return;
    }
    if scrolled > 0 {
        draw_cut(set, laid, true, canvas);
    }
    if scrolled < most {
        draw_cut(set, laid, false, canvas);
    }
    let width = set.em(30).max(2 * set.theme.hairline);
    let length = (view.h * view.h / placed.whole).max(set.em(150)).min(view.h);
    let top = view.y + scrolled * (view.h - length) / most;
    let bar = Rect::new(view.right() - width - set.em(20), top, width, length);
    canvas.round(bar, all_round(width / 2), |_| set.theme.consent.control);
}

/// Draws the frame of a button that is held in high contrast: dashes
/// along the sides of `rect`.
fn dashes(set: Set<'_>, rect: Rect, color: Colour, canvas: &mut Canvas<'_>) {
    let (line, dash) = (set.theme.hairline, set.em(40).max(2));
    for x in (rect.x..rect.right()).step_by(2 * dash as usize) {
        let wide = dash.min(rect.right() - x);
        canvas.fill(Rect::new(x, rect.y, wide, line), color);
        canvas.fill(Rect::new(x, rect.bottom() - line, wide, line), color);
    }
    for y in (rect.y..rect.bottom()).step_by(2 * dash as usize) {
        let high = dash.min(rect.bottom() - y);
        canvas.fill(Rect::new(rect.x, y, line, high), color);
        canvas.fill(Rect::new(rect.right() - line, y, line, high), color);
    }
}

/// Draws the button at `rect` that says `said`.
pub(crate) fn draw_button(
    set: Set<'_>,
    rect: Rect,
    said: &str,
    (default, hot, held): (bool, bool, bool),
    canvas: &mut Canvas<'_>,
) {
    let theme = set.theme;
    let colors = theme.consent;
    let (line, radius) = (theme.hairline, 3 * theme.hairline);
    let hot = hot && !held;
    let stops = if hot { colors.hover } else { colors.button };
    let border = if default || hot { colors.hover_border } else { colors.button_border };
    let dashed = held && colors.contrast;
    canvas.round(rect, all_round(radius), |_| if dashed { colors.background } else { border });
    let inner = rect.grown(-line);
    // The default's frame is as wide again in high contrast, where
    // its color is all that sets it apart.
    let ring = if default && !dashed { line } else { 0 };
    let soft = if colors.contrast { border } else { border.towards(stops[0], 140) };
    canvas.round(inner, all_round(radius - line), |_| soft);
    canvas.round(inner.grown(-ring), all_round(radius - line - ring), |y| {
        let share = (y - inner.y) * 4 / inner.h.max(1);
        stops[share.clamp(0, 3) as usize]
    });
    if dashed {
        dashes(set, rect, border, canvas);
    }
    let face = set.body();
    let wide = set.letters.width(face, said).min(rect.w);
    let at = (rect.x + (rect.w - wide) / 2, middle(set.letters, face, rect.y, rect.h));
    let color = if held { colors.muted } else { colors.text };
    words(canvas, set.letters, at, rect.w, face, said, color, None);
    if held && !colors.contrast {
        canvas.round(rect, all_round(radius), |_| colors.area.covering(110));
    }
}

/// Draws a button that says `said` in `rect`, as the cards have theirs, for
/// a box beside them.
pub fn button(
    theme: &Theme,
    letters: &dyn Letters,
    rect: Rect,
    said: &str,
    canvas: &mut Canvas<'_>,
) {
    draw_button(Set { theme, letters }, rect, said, (false, false, false), canvas);
}

/// Draws the band of the buttons and the foot below it.
fn draw_bottom(set: Set<'_>, laid: &Laid, card: &Card<'_>, lit: Lit, canvas: &mut Canvas<'_>) {
    let theme = set.theme;
    let colors = theme.consent;
    let (band, line) = (laid.band, theme.hairline);
    let corner = radius_of(theme) - laid.frame;
    let below = Rect::new(band.x, band.y, band.w, laid.around.bottom() - laid.frame - band.y);
    canvas.round(below, [0, 0, corner, corner], |_| colors.area);
    canvas.fill(Rect::new(band.x, band.y, band.w, line), colors.area_border);
    for ((spot, rect), button) in laid.placed.buttons.iter().zip(card.buttons) {
        let held = card.state == State::Held || button.off;
        let default = *spot == Spot::Button(card.default);
        let hot = lit.hot == Some(*spot);
        draw_button(set, *rect, button.words, (default, hot, held), canvas);
        if lit.keyed == Some(*spot) {
            focus_ring(set, rect.grown(2 * line), 5 * line, canvas);
        }
    }
    if laid.foot.is_empty() {
        return;
    }
    canvas.fill(Rect::new(band.x, band.bottom(), band.w, line), colors.area_border);
    let mut y = band.bottom() + line + set.em(45);
    let x = band.x + set.em(110);
    let icon = set.em(120);
    let rows = laid.foot.first().map_or(0, |first| first.rows);
    let at = Rect::new(x, y + (rows - icon) / 2, icon, icon);
    icons::draw(canvas, theme, Icon::Note, at);
    for said in &laid.foot {
        for run in &said.runs {
            set.letters.write(canvas, (x + set.em(170) + run.x, y), run.face, &run.text, run.color);
        }
        y += said.rows;
    }
}

/// Fades the card and writes over it that it was withdrawn.
fn draw_withdrawn(set: Set<'_>, laid: &Laid, canvas: &mut Canvas<'_>) {
    let theme = set.theme;
    let colors = theme.consent;
    let (around, frame) = (laid.around, laid.frame);
    let veil = around.grown(-frame);
    let faded = colors.background.covering(180);
    canvas.round(veil, all_round(radius_of(theme) - frame), |_| faded);
    let face = set.face(115, 700);
    let (icon, pad) = (set.em(150), set.em(140));
    let wide = icon + set.em(60) + set.letters.width(face, WITHDRAWN) + 2 * pad;
    let high = set.letters.rows(face) + 2 * set.em(60);
    let pill = Rect::new((around.w - wide) / 2, (around.h - high) / 2, wide, high);
    let line = if colors.contrast { colors.text } else { colors.control };
    canvas.round(pill, all_round(high / 2), |_| line);
    canvas.round(pill.grown(-frame), all_round(high / 2 - frame), |_| colors.background);
    let at = Rect::new(pill.x + pad, pill.y + (high - icon) / 2, icon, icon);
    icons::draw(canvas, theme, Icon::Blocked, at);
    let at = (at.right() + set.em(60), middle(set.letters, face, pill.y, high));
    set.letters.write(canvas, at, face, WITHDRAWN, colors.text);
}

/// Draws `card`, which [`lay`] laid out as `laid` with the same theme and
/// letters, with what `lit` names shown so and its parts scrolled
/// `scrolled` rows, where it lies in `canvas`. The canvas's rectangle is
/// [`Placed::bounds`] for all of the card to show. What the canvas held
/// is gone. The card's state and which buttons are off may be others than
/// when it was laid out; nothing else may.
pub fn draw(
    theme: &Theme,
    letters: &dyn Letters,
    laid: &Laid,
    card: &Card<'_>,
    lit: Lit,
    scrolled: i32,
    canvas: &mut Canvas<'_>,
) {
    let set = Set { theme, letters };
    let scrolled = scrolled.clamp(0, laid.placed.most_scrolled());
    canvas.clear();
    draw_box(set, laid, card.behind.min(laid.edges), canvas);
    draw_strip(set, laid, card, canvas);
    draw_parts(set, laid, card, lit, scrolled, canvas);
    draw_bottom(set, laid, card, lit, canvas);
    if card.state == State::Withdrawn {
        draw_withdrawn(set, laid, canvas);
    }
}
