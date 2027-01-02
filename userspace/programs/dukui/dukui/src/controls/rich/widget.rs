// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widget of a text to read: which of its pieces are in view, and what
//! the person does with it.
//!
//! What is in view hangs on one piece, the first that shows, and on how far
//! that is scrolled out: pieces above it that turn out taller or shorter
//! than was guessed then move nothing that a person reads.

use std::any::Any;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_text::TextStyle;
use dukui_text::edit::{Editing, Selection};

use super::changed::Same;
use super::input::{Drag, Stop};
use super::page::{Format, Frame, Page};
use super::paper::next_number;
use super::remote::{AGAIN, LOAD, LOADING, NEVER, ON_WEB, Offer, is_answered, may_pass, remotes};
use super::tips::Rest;
use super::{Measure, RemotePictures, RichKind};
use crate::access;
use crate::controls::field::Clicks;
use crate::controls::look::text_options;
use crate::element::{Act, ElementKind, Node};
use crate::image::ImageFailure;
use crate::keep::{Kept, RowPlace};
use crate::layout::{Bar, TRACK};
use crate::render::Painter;
use crate::rich::{BlockId, BlockKind, RichText};
use crate::standard::Standard;
use crate::widget::{
    AccessCx, AnyWidget, Constraints, Event, EventCx, Focus, Handled, InSight, LayoutCx, PaintCx,
    PointerButton, PointerEvent, PointerPhase, ScrollDelta, UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::{CommandState, Reason, Text};

/// How many characters a line has at the most, as wide as a zero.
const CHARACTERS: f64 = 75.0;

/// How many pieces beside those in view stay laid out, so that scrolling
/// back and forth lays out little.
const NEAR: usize = 60;

/// What the app asks to show.
#[derive(Clone, Debug)]
enum Goal {
    Heading(Rc<str>),
    /// The block that `cx.reveal` named.
    Block(BlockId),
    /// The place that the person found.
    Found,
}

/// How tall a picture is at the most, so that words show beside it.
const TALLEST: f64 = 480.0;

/// How often at the most the app is told which heading the person is at.
const TELL_EVERY: Duration = Duration::from_millis(250);

pub(crate) struct RichWidget {
    /// Tells its blocks from those of another text on paper.
    pub(super) number: u32,
    pub(super) kind: RichKind,
    pub(super) page: Page,
    pub(super) size: Size,
    pub(super) direction: Direction,
    /// Where the page shows, in the widget.
    pub(super) view: Rect,
    /// Whether the page scrolls in the widget, and is not all of it there.
    pub(super) scrolls: bool,
    /// The first piece in view, and how far it is scrolled out.
    first: (usize, f64),
    /// The pieces in view.
    pub(super) shown: Range<usize>,
    pub(super) frames: Vec<Frame>,
    /// The thumb of a bar that the pointer holds.
    held: Option<Held>,
    pub(super) editing: Editing,
    /// Where the chosen words in view stand on the page.
    pub(super) marked: Vec<Rect>,
    pub(super) clicks: Clicks,
    pub(super) drag: Option<Drag>,
    /// The link that was pressed, until the press ends.
    pub(super) pressed: Option<Stop>,
    /// The link that the keyboard is on.
    pub(super) stop: Option<Stop>,
    /// Whether the person asked for the text's pictures on the web, and just
    /// now for those that failed.
    pub(super) asked: bool,
    pub(super) again: bool,
    /// Where its words show on the page, for the ring around them.
    pub(super) ring: Vec<Rect>,
    pub(super) focused: bool,
    /// Where to scroll once the page is laid out.
    goal: Option<Goal>,
    /// The place in it that what it stands in is to scroll to.
    pub(super) in_sight: Option<InSight>,
    /// The link that the person rests on.
    pub(super) rest: Option<Rest>,
    /// The heading that the app was last told the person is at, and when.
    told: Option<(usize, Duration)>,
    /// The first block in view that the app was last told of, and when.
    told_first: Option<(usize, Duration)>,
    /// The heading that the text jumped to, and the first piece in view since:
    /// it is where the person is until they scroll.
    jumped: Option<(usize, (usize, f64))>,
    sends: Vec<Act>,
    /// The code under the pointer, whose button shows, and whether the
    /// pointer is on the button.
    pub(super) pointed: Option<(usize, bool)>,
    /// Whether the chosen words are offered to a middle click.
    pub(super) offers: bool,
    /// Whether the person moved the page since the editor that it scrolls with
    /// last went with it.
    pub(super) went: bool,
    /// Where that editor was when the two last showed the same.
    pub(super) beside: Option<f64>,
}

/// A thumb that the pointer holds: how far along it, and the block whose bar
/// it is of, or none for the page's.
#[derive(Clone, Copy, Debug)]
struct Held {
    along: f64,
    block: Option<usize>,
}

impl RichWidget {
    pub(super) fn new(kind: RichKind) -> RichWidget {
        let goal = kind.anchor.clone().map(Goal::Heading);
        let goal = goal.or(kind.find.place().map(|_| Goal::Found));
        RichWidget {
            number: next_number(),
            page: Page::new(&kind.text, kind.on_link.clone()).with_boxes(kind.on_tick.is_some()),
            kind,
            size: Size::default(),
            direction: Direction::LeftToRight,
            view: Rect::default(),
            scrolls: false,
            first: (0, 0.0),
            shown: 0..0,
            frames: Vec::new(),
            held: None,
            editing: Editing::default(),
            marked: Vec::new(),
            clicks: Clicks::default(),
            drag: None,
            pressed: None,
            stop: None,
            asked: false,
            again: false,
            ring: Vec::new(),
            focused: false,
            goal,
            in_sight: None,
            rest: None,
            told: None,
            told_first: None,
            jumped: None,
            sends: Vec::new(),
            pointed: None,
            offers: false,
            went: false,
            beside: None,
        }
    }

    /// Shows `text`, with what is chosen and in view of the text before where
    /// they share it. Returns whether it is that text with changes in it.
    fn take_text(&mut self, text: &RichText) -> bool {
        let page = Page::new(text, self.page.on_link.take()).with_boxes(self.page.has_boxes);
        let before = std::mem::replace(&mut self.page, page);
        let (old, new) = (before.joined, self.page.joined.clone());
        (self.pressed, self.pointed, self.jumped) = (None, None, None);
        (self.rest, self.in_sight) = (None, None);
        let same = Same::of(&old, &new);
        let stop = self.stop.take().zip(same).and_then(|(stop, same)| {
            let leaf = same.leaf(stop.leaf)?;
            let mut stops = self.page.stops(self.page.piece_of(leaf)).into_iter();
            stops.find(|it| it.along() == stop.along())
        });
        self.stop = stop;
        self.asked &= is_answered(&self.kind.text, text);
        let chosen = self.editing.selections()[0];
        let range = chosen.range();
        let kept = same.and_then(|same| same.range(&old, &new, &range));
        self.editing = Editing::default();
        if let Some(kept) = kept {
            let moved = |at: usize| at - range.start + kept.start;
            let chosen = Selection::new(moved(chosen.anchor), moved(chosen.head));
            self.editing.select(vec![chosen], &*new);
        } else {
            self.drag = None;
        }
        self.first = same.map_or((0, 0.0), |same| {
            let leaf = before.pieces.get(self.first.0).map_or(0, |piece| piece.leaf as usize);
            // What was changed in view stays where it is.
            (self.page.piece_of(same.leaf(leaf).unwrap_or(leaf)), self.first.1)
        });
        same.is_some()
    }

    /// Has the next layout bring `block` to the top.
    pub(crate) fn reveal_block(&mut self, block: BlockId) {
        self.goal = Some(Goal::Block(block));
    }

    /// How far the page is scrolled.
    pub(super) fn scrolled(&self) -> f64 {
        self.page.top(self.first.0) + self.first.1
    }

    /// Lays out what is in view and what it stands on. The first piece in
    /// view keeps its place, unless the page ends above the view's end.
    pub(super) fn fill(&mut self) {
        let count = self.page.pieces.len();
        self.frames.clear();
        self.marked.clear();
        if count == 0 {
            self.shown = 0..0;
            return;
        }
        // Pieces that are laid out anew may move what is in view a little,
        // which is not the person going on.
        let still = self.jumped.filter(|(_, first)| *first == self.first);
        self.first.0 = self.first.0.min(count - 1);
        self.walk(0.0);
        let mut last = self.first.0;
        let mut bottom = -self.first.1;
        loop {
            self.page.set(last);
            bottom += self.page.tall(last);
            last += 1;
            if last == count || bottom >= self.view.height() {
                break;
            }
        }
        if bottom < self.view.height() && (self.first.0 > 0 || self.first.1 > 0.0) {
            self.walk(bottom - self.view.height());
        }
        if let Some((heading, _)) = still {
            self.jumped = Some((heading, self.first));
        }
        self.shown = self.first.0..last;
        let near = self.first.0.saturating_sub(NEAR)..last + NEAR;
        self.page.keep(&near);
        self.frames = self.page.frames(self.shown.clone());
        self.mark_chosen();
        self.ring.clear();
        if let Some(stop) = self.stop.clone()
            && self.shown.contains(&self.page.piece_of(stop.leaf))
        {
            self.ring = self.page.places(&stop);
        }
    }

    /// Moves the page's place in the view by `by`, over pieces that are laid
    /// out on the way, so that it moves by just that.
    fn walk(&mut self, by: f64) {
        let (mut piece, mut out) = self.first;
        out += by;
        while out < 0.0 && piece > 0 {
            piece -= 1;
            self.page.set(piece);
            out += self.page.tall(piece);
        }
        self.page.set(piece);
        while out >= self.page.tall(piece) && piece + 1 < self.page.pieces.len() {
            out -= self.page.tall(piece);
            piece += 1;
            self.page.set(piece);
        }
        self.first = (piece, out.max(0.0));
    }

    /// Scrolls by `by`. Returns whether anything moved.
    pub(super) fn scroll_by(&mut self, by: f64) -> bool {
        if !self.scrolls {
            return false;
        }
        let before = self.first;
        // Far away the guesses are as good as what a walk would lay out.
        if by.abs() > 4.0 * self.view.height() {
            return self.scroll_to(self.scrolled() + by);
        }
        self.walk(by);
        self.fill();
        self.has_moved(before)
    }

    /// Scrolls so that the page shows from `y` on.
    pub(super) fn scroll_to(&mut self, y: f64) -> bool {
        if !self.scrolls || self.page.pieces.is_empty() {
            return false;
        }
        let before = self.first;
        let y = y.clamp(0.0, (self.page.height() - self.view.height()).max(0.0));
        let piece = self.page.at(y);
        self.first = (piece, y - self.page.top(piece));
        self.fill();
        self.has_moved(before)
    }

    /// Scrolls so that `piece` is the first in view.
    pub(super) fn scroll_to_piece(&mut self, piece: usize) -> bool {
        if !self.scrolls {
            return false;
        }
        let before = self.first;
        self.first = (piece, 0.0);
        self.fill();
        self.has_moved(before)
    }

    /// Whether the page is scrolled elsewhere than `before`, which the editor
    /// that it scrolls with is to hear of.
    fn has_moved(&mut self, before: (usize, f64)) -> bool {
        let moves = self.first != before;
        self.went |= moves;
        moves
    }

    /// Scrolls to `piece`, the first of `block`, for the person who asked for
    /// it: at a heading, that is where they are.
    pub(super) fn jump_to_piece(&mut self, piece: usize, block: usize) -> bool {
        let moves = self.scroll_to_piece(piece);
        let outline = self.kind.text.outline();
        let heading = outline.iter().position(|heading| heading.block().place() == block);
        self.jumped = heading.map(|heading| (heading, self.first));
        moves
    }

    /// Which heading of the outline the first words in view stand under, for
    /// a page that tells the app of it.
    fn at_heading(&self) -> Option<usize> {
        self.kind.on_place.as_ref().filter(|_| self.scrolls)?;
        if let Some((heading, _)) = self.jumped.filter(|(_, first)| *first == self.first) {
            return Some(heading);
        }
        // A heading that shows whole at the top is the one the person is at.
        let first = self.first.0 + usize::from(self.first.1 > 0.0);
        let block = self.page.pieces.get(first.min(self.page.pieces.len().max(1) - 1))?.block;
        let outline = self.kind.text.outline();
        let after = outline.partition_point(|it| it.block().place() <= block as usize);
        after.checked_sub(1)
    }

    /// The first block in view, for a page that tells the app of it.
    fn at_block(&self) -> Option<usize> {
        self.kind.on_scroll.as_ref().filter(|_| self.scrolls)?;
        Some(self.page.pieces.get(self.first.0)?.block as usize)
    }

    /// When the app next hears where the person is, where that is another
    /// place than it was told last.
    fn next_telling(&self) -> Option<Duration> {
        let told = self.told.filter(|(at, _)| self.at_heading().is_some_and(|now| now != *at));
        let heading =
            told.map(|(_, since)| if self.is_at_jumped() { since } else { since + TELL_EVERY });
        let told = self.told_first.filter(|(at, _)| self.at_block().is_some_and(|now| now != *at));
        let block = told.map(|(_, since)| since + TELL_EVERY);
        heading.into_iter().chain(block).min()
    }

    /// Whether the person is still where the text jumped to.
    fn is_at_jumped(&self) -> bool {
        self.jumped.is_some_and(|(_, first)| first == self.first)
    }

    /// The bar beside the page.
    pub(super) fn bar(&self) -> Option<Bar> {
        let content = self.page.height();
        let limit = content - self.view.height();
        (self.scrolls && limit > 0.5).then(|| Bar {
            length: self.size.height,
            content,
            offset: self.scrolled(),
            limit,
            touchpad: false,
            down: true,
            across_track: 0.0,
        })
    }

    /// What a press, a drag and a release do to the bar. Returns whether the
    /// pointer is its own.
    fn drag_bar(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> bool {
        let at = pointer.position();
        match pointer.phase() {
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {
                let on_page = self.on_page(at);
                let wide = self.wide_under(at).filter(|block| {
                    let bar = self.page.wide_bar(*block);
                    bar.is_some_and(|(_, track, _)| track.contains(on_page))
                });
                let track = self
                    .bar()
                    .map(|bar| bar.track(Rect::new(Point::default(), self.size), self.direction));
                if wide.is_none() && !track.is_some_and(|track| track.contains(at)) {
                    return false;
                }
                let Some((bar, from, _)) = self.along_bar(wide, at) else { return false };
                let (long, start) = bar.thumb();
                let along = from - start;
                // A press beside the thumb brings its middle there.
                let along = if (0.0..=long).contains(&along) { along } else { long / 2.0 };
                self.held = Some(Held { along, block: wide });
                self.drag_to(cx, at);
                true
            }
            PointerPhase::Move if self.held.is_some() => {
                self.drag_to(cx, at);
                true
            }
            PointerPhase::Up | PointerPhase::Cancel => self.held.take().is_some(),
            _ => false,
        }
    }

    /// The bar of `block`, or of the page, how far along its track `at` is, a
    /// point of the widget, and the way it runs.
    fn along_bar(&self, block: Option<usize>, at: Point) -> Option<(Bar, f64, Direction)> {
        let Some(block) = block else {
            return Some((self.bar()?, at.y, Direction::LeftToRight));
        };
        let (bar, track, way) = self.page.wide_bar(block)?;
        let at = self.on_page(at).x;
        let along = match way {
            Direction::LeftToRight => at - track.left(),
            Direction::RightToLeft => track.right() - at,
        };
        Some((bar, along, way))
    }

    /// Scrolls so that the held thumb is under `at`.
    fn drag_to(&mut self, cx: &mut EventCx<'_>, at: Point) {
        let Some(held) = self.held else { return };
        let Some((bar, from, way)) = self.along_bar(held.block, at) else { return };
        let (thumb, _) = bar.thumb();
        let share = (from - held.along) / (bar.length - thumb).max(1.0);
        let to = share.clamp(0.0, 1.0) * bar.limit;
        let went = match held.block {
            None => self.scroll_to(to),
            Some(block) => {
                let to = if way == Direction::RightToLeft { -to } else { to };
                self.slide(block, to - self.page.slid(block))
            }
        };
        if went {
            self.moved(cx);
        }
    }

    /// The code or the table under `at`, a point of the widget, which is
    /// wider than its frame.
    fn wide_under(&self, at: Point) -> Option<usize> {
        let at = self.on_page(at);
        let under = self.frames.iter().rev().find(|frame| frame.rect.contains(at))?;
        self.page.slides(under.block).then_some(under.block)
    }

    /// Something in the page stands elsewhere, and its pictures with it.
    pub(super) fn moved(&self, cx: &mut EventCx<'_>) {
        cx.repaint();
        cx.accessibility_changed();
        let has_pictures = !self.kind.shown.is_empty() || !self.kind.web.is_empty();
        if has_pictures || self.in_sight.is_some() {
            cx.relayout();
        }
    }

    /// The pictures from the web that came, by the child and the block of
    /// each, and what stands under the descriptions of the others.
    fn web_pictures(&mut self, cx: &LayoutCx<'_>) -> (Vec<(usize, usize)>, HashMap<usize, Offer>) {
        let never = match self.kind.remote {
            RemotePictures::Never => return (Vec::new(), HashMap::new()),
            RemotePictures::Explain => ON_WEB,
            RemotePictures::Ask => NEVER,
        };
        let says = |message: Text, is_button| Offer { words: cx.words(&message).into(), is_button };
        let told = says(Text::message(never), false);
        let mut offers: HashMap<usize, Offer> =
            remotes(&self.kind.text).map(|(block, ..)| (block, told.clone())).collect();
        let mut came = Vec::new();
        let again = std::mem::take(&mut self.again);
        let first = self.kind.shown.len();
        for (index, (block, source)) in (first..).zip(self.kind.web.iter()) {
            let pictures = &cx.env().pictures;
            if again {
                pictures.retry(source);
            }
            // Nothing is asked for before the person says so.
            let header = self.asked.then(|| pictures.header(source, cx.serial()));
            let offer = match header {
                None => says(Text::message(LOAD), true),
                Some(None) => says(Text::message(LOADING), false),
                Some(Some(Err(failure))) if may_pass(failure) => says(Text::message(AGAIN), true),
                Some(Some(Err(failure))) => {
                    says(ImageFailure::new(source.clone(), failure).reason(), false)
                }
                Some(Some(Ok(_))) => {
                    offers.remove(block);
                    came.push((index, *block));
                    continue;
                }
            };
            offers.insert(*block, offer);
        }
        (came, offers)
    }

    /// Puts the pictures in view where their pieces are. The others get no
    /// place and do not show.
    fn place_pictures(&self, cx: &mut LayoutCx<'_>) {
        let web = self.kind.web.iter().map(|(block, _)| block);
        for (index, block) in self.kind.shown.iter().chain(web).enumerate() {
            let Some(piece) = self.page.first_of(*block) else { continue };
            let (Some(set), true) = (self.page.laid(piece), self.shown.contains(&piece)) else {
                continue;
            };
            let Some(size) = self.page.picture(*block) else { continue };
            let top = self.page.top(piece) + set.gap - self.scrolled();
            let (left, wide) = self.page.room_of(*block);
            let left = self.view.left() + left;
            let left = if self.page.is_rtl(*block) { left + wide - size.width } else { left };
            // A child's place is from the start side of the window's way.
            let from = match self.direction {
                Direction::LeftToRight => left,
                Direction::RightToLeft => self.size.width - left - size.width,
            };
            cx.place(index, Point::new(from, top), size);
        }
    }

    /// Where `at`, a point of the widget, is on the page.
    pub(super) fn on_page(&self, at: Point) -> Point {
        at - self.corner()
    }

    /// Where the page begins in the widget, out of view when it is scrolled.
    pub(super) fn corner(&self) -> Vector {
        Vector::new(self.view.left(), self.view.top() - self.scrolled())
    }

    /// Scrolls `block` sideways by `by`, with what is marked in it.
    pub(super) fn slide(&mut self, block: usize, by: f64) -> bool {
        let slides = self.page.slide(block, by);
        if slides {
            self.fill();
        }
        slides
    }

    /// A wheel or a touchpad: down and up moves the page, sideways the code
    /// or the table under the pointer.
    fn scroll(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Handled {
        let by = scroll.delta();
        let sideways = if by.x != 0.0 && by.x.abs() > by.y.abs() {
            let under = self.wide_under(scroll.position());
            under.is_some_and(|block| self.slide(block, by.x))
        } else {
            false
        };
        if sideways || self.scroll_by(by.y) {
            self.moved(cx);
            return Handled::Yes;
        }
        Handled::No
    }
}

/// The messages with the names of the kinds of notes, in the order of
/// `page::place_of`.
pub(super) const NOTES: [&str; 5] = [
    "dukui-rich-note",
    "dukui-rich-tip",
    "dukui-rich-important",
    "dukui-rich-warning",
    "dukui-rich-caution",
];

impl AnyWidget for RichWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<RichKind>() else { return };
        self.page.on_link.clone_from(&kind.on_link);
        if self.page.has_boxes != kind.on_tick.is_some() {
            self.page.has_boxes = kind.on_tick.is_some();
            cx.repaint();
            cx.accessibility_changed();
        }
        let lines = |kind: &RichKind| kind.together.as_ref().map(|it| it.lines.clone());
        if lines(kind) != lines(&self.kind) {
            // The same line of the editor may be another place of the page.
            self.beside = None;
        }
        let mut goes_on = false;
        if !kind.text.is_clone_of(&self.kind.text) && kind.text != self.kind.text {
            goes_on = self.take_text(&kind.text);
            cx.relayout();
            cx.accessibility_changed();
        }
        let headings = kind.small_headings != self.kind.small_headings;
        let room = (kind.measure, kind.around) != (self.kind.measure, self.kind.around);
        if kind.shown != self.kind.shown || room || headings {
            cx.relayout();
        }
        if kind.find != self.kind.find {
            // A change of the text takes nobody back to what they found in it.
            if !goes_on || kind.find.chosen() != self.kind.find.chosen() {
                self.goal = kind.find.place().map(|_| Goal::Found);
            }
            cx.relayout();
        }
        if kind.anchor != self.kind.anchor {
            self.goal = kind.anchor.clone().map(Goal::Heading);
            cx.relayout();
        }
        // What the app knows of the colors may be more than it was.
        if kind.code_colors.is_some() || self.kind.code_colors.is_some() {
            cx.repaint();
        }
        if kind.name != self.kind.name {
            cx.accessibility_changed();
        }
        if kind.remote != self.kind.remote {
            cx.relayout();
            cx.accessibility_changed();
        }
        self.kind = kind.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.direction = cx.direction();
        let options = text_options(cx.env(), self.direction, &dukui_text::Options::default());
        let zero = cx.shaper().layout("0", &TextStyle::body(), &options, None, cx.scale());
        let measure = match self.kind.measure {
            Measure::Whole if room.max_width().is_finite() => f64::INFINITY,
            _ => (zero.size().width * CHARACTERS).ceil(),
        };
        self.scrolls = room.max_height().is_finite();
        let around = self.kind.around.px(cx.inherited.tokens);
        // The bar stands in the room at the end.
        let end = around.end.max(if self.scrolls { TRACK } else { 0.0 });
        let (left, right) = match self.direction {
            Direction::LeftToRight => (around.start, end),
            Direction::RightToLeft => (end, around.start),
        };
        let width = (room.max_width() - left - right).min(measure).max(1.0).floor();
        let (web, offers) = self.web_pictures(cx);
        self.page.format(Format {
            shaper: cx.shaper().clone(),
            width,
            above: around.top,
            under: around.bottom,
            scale: cx.scale(),
            options,
            names: Rc::new(NOTES.map(|name| cx.words(&Text::message(name)))),
            offers: Rc::new(offers),
            small_headings: self.kind.small_headings,
        });
        let mut sizes = HashMap::new();
        let own = self.kind.shown.iter().copied().enumerate();
        for (index, block) in own.chain(web) {
            let room = Size::new(self.page.room_of(block).1, TALLEST);
            sizes.insert(block, cx.measure(index, Constraints::loose(room)));
        }
        self.page.show_pictures(sizes);
        let takes_all = self.scrolls || self.kind.measure == Measure::Center;
        let across = if takes_all && room.max_width().is_finite() {
            room.max_width()
        } else {
            left + width + right
        };
        // Words with no room left begin at the edge all the same.
        let furthest = (across - width - right).max(left);
        let left = match (self.kind.measure, self.direction) {
            (Measure::Center, _) => ((across - width) / 2.0).floor().clamp(left, furthest),
            (_, Direction::RightToLeft) => furthest,
            _ => left,
        };
        let height = room.max_height();
        self.view = Rect::new(Point::new(left, 0.0), Size::new(width, height));
        self.fill();
        let tall = self.page.height().ceil().min(height);
        let size = room.fit(Size::new(across, tall));
        self.view.size.height = size.height;
        self.size = size;
        match self.goal.take() {
            Some(Goal::Heading(anchor)) => {
                self.go_to(&anchor);
            }
            Some(Goal::Block(block)) => {
                self.go_to_block(block.place());
            }
            Some(Goal::Found) => {
                if let Some(place) = self.kind.find.place().cloned()
                    && let Some((leaf, range)) = self.page.place(&place)
                {
                    self.show(leaf, range);
                }
            }
            None => {}
        }
        self.place_pictures(cx);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        self.draw(cx, painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Scroll(scroll) => self.scroll(cx, scroll),
            Event::Pointer(pointer) if self.drag_bar(cx, pointer) => Handled::Yes,
            event => self.act(cx, event),
        }
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        self.standard_states()
    }

    fn due(&self) -> Option<Duration> {
        self.drag_due().into_iter().chain(self.next_telling()).min()
    }

    fn tick(&mut self, now: Duration) -> bool {
        // What there is to tell goes out with the layout that follows.
        self.drag_on(now) || self.next_telling().is_some_and(|due| due <= now)
    }

    fn take_sends(&mut self, now: Duration) -> Vec<Act> {
        if self.goal.is_some() {
            // The next layout says where the person is.
            return std::mem::take(&mut self.sends);
        }
        if let (Some(make), Some(at)) = (&self.kind.on_place, self.at_heading())
            && self.told.is_none_or(|(told, since)| {
                told != at && (self.is_at_jumped() || now >= since + TELL_EVERY)
            })
        {
            self.told = Some((at, now));
            self.sends.push(make(&self.kind.text.outline()[at]));
        }
        if let (Some(make), Some(at)) = (&self.kind.on_scroll, self.at_block())
            && self.told_first.is_none_or(|(told, since)| told != at && now >= since + TELL_EVERY)
        {
            self.told_first = Some((at, now));
            self.sends.extend(self.kind.text.id(at).map(|block| make(block)));
        }
        std::mem::take(&mut self.sends)
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        self.tell(cx, node);
    }

    fn kept(&self) -> Option<Kept> {
        let row = i64::try_from(self.first.0).ok().filter(|_| self.scrolls)?;
        Some(Kept { rows: Some(RowPlace { row, into: self.first.1 }), ..Kept::default() })
    }

    fn take_kept(&mut self, kept: &Kept) {
        let Some(place) = kept.rows else { return };
        // The first layout has the piece where the text has fewer.
        let row = usize::try_from(place.row).unwrap_or(0);
        self.first = (row, if place.into.is_finite() { place.into.max(0.0) } else { 0.0 });
    }

    fn take_in_sight(&mut self) -> Option<InSight> {
        self.in_sight.take()
    }

    fn part_card(&self, on_card: bool) -> Option<(Rc<Node>, Rect)> {
        self.resting_card(on_card)
    }

    fn inspect(&self) -> Vec<(&'static str, String)> {
        let blocks = self.kind.text.blocks();
        let sources = blocks.iter().filter(|it| matches!(it.kind(), BlockKind::Source(_))).count();
        vec![
            ("blocks", blocks.len().to_string()),
            ("sources", sources.to_string()),
            ("shown pieces", format!("{:?} of {}", self.shown, self.page.pieces.len())),
        ]
    }
}
