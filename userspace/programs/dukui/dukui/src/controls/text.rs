// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `text(t)`: words on screen in one of the type roles (section 14.4).
//!
//! The text is laid out by the window's shaper at the room it is given:
//! wrapped to the width by default, one line with `.single_line()`, cut
//! with an ellipsis where `.max_lines(n)` ends it. A text that fits on one
//! line is as wide as the line, or as the least its room allows, and is
//! laid out again at that width, so it aligns, and a right-to-left line
//! sits at its start edge, within the box it is drawn in; one that wraps
//! takes the whole width its lines align in. Text that names no language
//! is set in the person's first, so a Chinese character takes the face
//! their language writes it in. The screen reader moves through the text
//! line by line, a run each. `.more()` lets the person open a text that
//! `.max_lines(n)` cut (`more`).
//!
//! The numbers of a `.rolling()` text count to their new values (`rolling`).
//! The room it takes and what the screen reader has are those of the values
//! it counts to, from the first moment.

mod rolling;
#[cfg(test)]
mod rolling_tests;

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{CursorShape, Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{
    BRAND_FAMILY, Direction, Laid, Numerals, Options, TextAlign, TextStyle, Truncate, Weight,
};
use dukui_tokens::Token;

use self::more::Cut;
use self::rolling::Count;
use super::look::{text_options, underline};
use crate::Text;
use crate::access::{self, Action, Role, TextRun};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::i18n::Translations;
use crate::keep::Kept;
use crate::log;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyPhase, LayoutCx,
    PaintCx, PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Env;

/// How large the name of a page is, and of one that is the whole window.
const TITLE: f32 = 26.0;
const LARGE_TITLE: f32 = 38.0;

/// Says how a range of a text from the person's data is marked (section 14.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Heavier: a mention, a name.
    Strong,
    /// Slanted: a title, a word of another language.
    Emphasis,
    /// On the find ground, or with a line under it in high contrast: the
    /// letters that matched a search.
    Highlight,
    /// With a line under it: the letters that matched a search, in a row
    /// that has a ground of its own when it is chosen.
    Underline,
    /// With a line through it: what was taken out.
    Struck,
    /// As code: on a sunken ground.
    Code,
}

mod more;

#[cfg(test)]
mod tests;

/// The name of the link's node among the text's parts.
const LINK: u64 = 1;

/// What a text is, as the view describes it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WordsKind {
    text: Text,
    style: TextStyle,
    color: Token,
    level: Option<u8>,
    options: Options,
    marks: Vec<(Range<usize>, Mark)>,
    /// The color of the texts that a message is filled in with, where it is
    /// not that of the rest.
    filled_in: Option<Token>,
    /// Whether those texts are bold.
    filled_in_strong: bool,
    rolling: Option<Rolling>,
    /// Whether a text that is cut can be opened.
    more: bool,
}

/// How the numbers of a text count.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rolling {
    /// The number they count from when the text appears, if they do then.
    from: Option<f64>,
}

impl WordsKind {
    /// The words the text shows.
    pub(crate) fn words(&self) -> &Text {
        &self.text
    }
}

/// A text, as `text(t)` makes it: set its role and how it is cut with the
/// methods, then use it as an element.
#[derive(Clone, Debug, PartialEq)]
pub struct Words(WordsKind, MadeAt);

/// Shows words on screen, as body text until a method gives another role.
#[track_caller]
pub fn text(words: impl Into<Text>) -> Words {
    let kind = WordsKind {
        text: words.into(),
        style: TextStyle::body(),
        color: Token::Text,
        level: None,
        options: Options::default(),
        marks: Vec::new(),
        filled_in: None,
        filled_in_strong: false,
        rolling: None,
        more: false,
    };
    Words(kind, MadeAt::here())
}

impl Words {
    fn role(mut self, style: TextStyle, color: Token, level: Option<u8>) -> Words {
        self.0.style = style;
        self.0.color = color;
        self.0.level = level;
        self
    }

    /// The name of a page at its top, in the brand's face (26), a heading of
    /// level 1 for the screen reader. The parts of the page have a
    /// [`subheading`](Words::subheading).
    #[must_use]
    pub fn title(self) -> Words {
        self.role(TextStyle::display().font(BRAND_FAMILY).size(TITLE), Token::Text, Some(1))
    }

    /// The same, larger (38), for the page that is the whole window, such as
    /// where a game begins.
    #[must_use]
    pub fn large_title(self) -> Words {
        self.role(TextStyle::display().font(BRAND_FAMILY).size(LARGE_TITLE), Token::Text, Some(1))
    }

    /// The name of a part of a page: the body's size, semibold, a heading of
    /// level 2 for the screen reader.
    #[must_use]
    pub fn subheading(self) -> Words {
        self.role(TextStyle::body().weight(Weight::Semibold), Token::Text, Some(2))
    }

    /// The main words of a page or a dialog: 16 points high and blue, a
    /// heading of level 1 for the screen reader.
    #[must_use]
    pub fn heading(self) -> Words {
        self.role(TextStyle::heading(), Token::Instruction, Some(1))
    }

    /// The main instruction as a heading of `level`, from 1, for the
    /// deeper headings of long pages.
    #[must_use]
    pub fn heading_level(self, level: u8) -> Words {
        self.role(TextStyle::heading(), Token::Instruction, Some(level.max(1)))
    }

    /// A group header (15/20).
    #[must_use]
    pub fn group_header(self) -> Words {
        self.role(TextStyle::group_header(), Token::Instruction, None)
    }

    /// A category heading (15/20 semibold).
    #[must_use]
    pub fn category(self) -> Words {
        self.role(TextStyle::category(), Token::Category, None)
    }

    /// A caption (12/16) in the muted color.
    #[must_use]
    pub fn caption(self) -> Words {
        self.role(TextStyle::caption(), Token::Muted, None)
    }

    /// The color of a link, in the size it has: for words inside something
    /// that is pressed as a whole.
    #[must_use]
    pub fn link(mut self) -> Words {
        self.0.color = Token::Link;
        self
    }

    /// The same words in the muted color, for what stands beside what
    /// matters more.
    #[must_use]
    pub fn muted(mut self) -> Words {
        self.0.color = Token::Muted;
        self
    }

    /// Code and fixed-width text (12/18 in the mono family).
    #[must_use]
    pub fn mono(self) -> Words {
        self.role(TextStyle::mono(), Token::Text, None)
    }

    /// A large number on its own (32/40 light).
    #[must_use]
    pub fn display(self) -> Words {
        self.role(TextStyle::display(), Token::Text, None)
    }

    /// A style of the app's own, for its own content.
    #[must_use]
    pub fn style(self, style: TextStyle) -> Words {
        self.role(style, Token::Text, None)
    }

    /// Ends a long line with an ellipsis instead of wrapping it.
    #[must_use]
    pub fn single_line(self) -> Words {
        self.max_lines(1)
    }

    /// Ends the `n`th line with an ellipsis; the lines after it are cut.
    #[must_use]
    pub fn max_lines(mut self, n: u32) -> Words {
        self.0.options.max_lines = Some(n);
        self
    }

    /// Ends the last line that `.max_lines(n)` leaves with "Show more" when
    /// the text is cut, which shows all of it and offers "Show less". The
    /// screen reader reads the whole text either way.
    #[must_use]
    pub fn more(mut self) -> Words {
        self.0.more = true;
        self
    }

    /// Where the ellipsis takes characters from.
    #[must_use]
    pub fn truncate(mut self, truncate: Truncate) -> Words {
        self.0.options.truncate = truncate;
        self
    }

    /// Where lines sit within the text's width.
    #[must_use]
    pub fn text_align(mut self, align: TextAlign) -> Words {
        self.0.options.align = align;
        self
    }

    /// Says the text is in another language than the app's, by its BCP 47
    /// tag (`"fr"`, `"ja-JP"`): shaping and line breaking follow it, and
    /// the screen reader speaks it so.
    #[must_use]
    pub fn language(mut self, tag: impl Into<String>) -> Words {
        self.0.options.language = Some(tag.into());
        self
    }

    /// Marks byte ranges of the text, such as those of the letters a search matched.
    ///
    /// # Panics
    ///
    /// In a debug build, when a range does not begin and end on a
    /// character boundary of the text shown.
    #[must_use]
    pub fn marked(mut self, ranges: impl IntoIterator<Item = Range<usize>>, mark: Mark) -> Words {
        self.0.marks.extend(ranges.into_iter().map(|range| (range, mark)));
        self
    }

    /// Draws the text in the color `token`, in the style it has: red for a
    /// name that cannot be given, amber for a drive that is nearly full. The
    /// words have to say it too, since a color alone tells nothing to many.
    /// A role that is set after this has its own color.
    #[must_use]
    pub fn color(mut self, token: Token) -> Words {
        self.0.color = token;
        self
    }

    /// Draws the texts that the message is filled in with, such as the names
    /// of files and places, in the color `token`, wherever a translation puts
    /// them. Its numbers stay in the color of the rest.
    #[must_use]
    pub fn filled_in(mut self, token: Token) -> Words {
        self.0.filled_in = Some(token);
        self
    }

    /// Draws the texts that the message is filled in with in bold, wherever a
    /// translation puts them, as the names in a sentence that a person checks
    /// before they go on. Its numbers stay as the rest.
    #[must_use]
    pub fn filled_in_strong(mut self) -> Words {
        self.0.filled_in_strong = true;
        self
    }

    /// Has the numbers in the text count to their new values when a view
    /// changes them, as a score does:
    ///
    /// ```
    /// use dukui::format::number;
    /// use dukui::prelude::*;
    ///
    /// fn score<C>(points: u32) -> Element<C> {
    ///     text(number(points)).display().rolling().into_element()
    /// }
    /// ```
    ///
    /// The text can be a message with words round its numbers, whose plurals
    /// follow the count. It counts for six tenths of a second at the most,
    /// and a small change sooner. Text whose words change too, such as from
    /// one player's points to another's, shows the new ones at once.
    ///
    /// Its digits are all as wide as each other, and it takes the room of
    /// the new number from the start, so nothing beside it moves on the way.
    /// The screen reader has the new number at once, and never one on the
    /// way to it. Where the person reduces motion, nothing counts.
    #[must_use]
    pub fn rolling(mut self) -> Words {
        self.0.rolling.get_or_insert(Rolling { from: None });
        self
    }

    /// As [`Words::rolling`], and has the numbers count from `start` when
    /// the text appears: `.rolling_from(0)` for the results of a game.
    #[must_use]
    pub fn rolling_from(mut self, start: impl Into<f64>) -> Words {
        self.0.rolling = Some(Rolling { from: Some(start.into()) });
        self
    }
}

impl<C> IntoElement<C> for Words {
    fn into_element(self) -> Element<C> {
        Element::new(Kind::Widget(Rc::new(self.0)), Vec::new(), false).made(self.1)
    }
}

impl ElementKind for WordsKind {
    fn name(&self) -> &'static str {
        "text"
    }

    fn words(&self) -> Option<&Text> {
        Some(&self.text)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(WordsWidget::new(self.clone(), cx.env))
    }
}

/// A text kept between views, with its last layout.
struct WordsWidget {
    kind: WordsKind,
    said: Said,
    /// The translations `said` was formatted in.
    translations: Rc<Translations>,
    laid: Option<Arc<Laid>>,
    /// Where its numbers are on their way to those of `kind`, and what they
    /// look like there.
    count: Option<Count>,
    counted: Option<Counted>,
    /// Whether the person opened it, and how it shows while it is too long.
    open: bool,
    cut: Option<Cut>,
    /// Whether a press on the link is under way.
    pressed: bool,
}

/// A text whose numbers are on their way, laid out.
struct Counted {
    said: Said,
    laid: Arc<Laid>,
}

/// A text in the person's language.
struct Said {
    string: String,
    /// Where in `string` the texts are that have a color or a weight of
    /// their own.
    filled_in: Vec<Range<usize>>,
    /// The words that the message itself marks.
    marks: Vec<(Range<usize>, Mark)>,
}

impl Said {
    /// What `text` says, for a control of `kind`.
    fn of(kind: &WordsKind, text: &Text, env: &Env) -> Said {
        let (string, marks) = env.translations.marked(text);
        let has_own = kind.filled_in.is_some() || kind.filled_in_strong;
        let filled_in =
            if has_own { env.translations.filled_in(text, &string) } else { Vec::new() };
        Said { string, filled_in, marks }
    }
}

impl WordsWidget {
    fn new(kind: WordsKind, env: &Env) -> WordsWidget {
        let said = Said::of(&kind, &kind.text, env);
        check_marks(&said.string, &kind.marks);
        let translations = Rc::clone(&env.translations);
        let start = kind.rolling.and_then(|rolling| rolling.from);
        let count = start
            .filter(|_| !env.reduce_motion)
            .and_then(|start| Count::new(rolling::with_numbers(&kind.text, start), &kind.text));
        WordsWidget {
            kind,
            said,
            translations,
            laid: None,
            count,
            counted: None,
            open: false,
            cut: None,
            pressed: false,
        }
    }

    /// The numbers' way from what shows to those of `text`, for a text that
    /// counts them.
    fn count_to(&self, text: &Text, rolling: Option<Rolling>, env: &Env) -> Option<Count> {
        rolling.filter(|_| !env.reduce_motion)?;
        let shown = self.count.as_ref().map_or_else(|| self.kind.text.clone(), Count::shown);
        Count::new(shown, text)
    }

    /// `said` laid out in `room`, and the size it takes.
    fn lay(&self, cx: &LayoutCx<'_>, room: Constraints, said: &Said) -> (Arc<Laid>, Size) {
        let options = self.options(cx.env(), cx.inherited.direction, said);
        let string = &*said.string;
        // Digits of one width, so that a count does not shake.
        let tabular = |style: &TextStyle| style.clone().numerals(Numerals::Tabular);
        let style = &self.kind.style;
        let style = &self.kind.rolling.map_or_else(|| style.clone(), |_| tabular(style));
        let width = room.max.width.is_finite().then_some(room.max.width);
        let scale = cx.scale();
        let first = cx.shaper().layout(string, style, &options, width, scale);
        // Only the text's own ends break its lines: it is as wide as the
        // widest of them, and not as the room, which text that was wrapped
        // takes.
        let unwrapped = first.lines().len() <= string.split('\n').count();
        let own = (first.size().width * scale).ceil() / scale;
        let boxed = own.max(room.min.width);
        // Lines that fit are laid out again at the width of the box they are
        // drawn in, which aligns them in that box; those at the left of any
        // box are there already.
        let left = options.align == TextAlign::Start && options.direction == Direction::LeftToRight;
        let laid = if unwrapped && !left && (width.is_some() || boxed > own) {
            cx.shaper().layout(string, style, &options, Some(boxed), scale)
        } else {
            first
        };
        let size = match width {
            Some(width) if !unwrapped => Size::new(width, laid.size().height),
            _ => laid.size(),
        };
        (laid, room.fit(size))
    }

    /// How `said` is laid out where text runs in `direction`.
    fn options(&self, env: &Env, direction: Direction, said: &Said) -> Options {
        let mut options = text_options(env, direction, &self.kind.options);
        if self.kind.filled_in_strong {
            let strong = said.filled_in.iter().map(|range| (range.clone(), Weight::Bold));
            options.weights.extend(strong);
        }
        for (range, mark) in self.kind.marks.iter().chain(&said.marks) {
            match mark {
                Mark::Strong => options.weights.push((range.clone(), Weight::Bold)),
                Mark::Emphasis => options.parts.slanted.push(range.clone()),
                Mark::Highlight | Mark::Underline | Mark::Struck | Mark::Code => {}
            }
        }
        options
    }

    /// Draws the letters: those that the message is filled in with in their
    /// own color, if they have one.
    fn paint_letters(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        (laid, said): (&Laid, &Said),
    ) {
        let (length, filled_in) = (said.string.len(), &said.filled_in);
        let (origin, ink) = (cx.bounds().origin, cx.ink(self.kind.color));
        let Some(token) = self.kind.filled_in.filter(|_| !filled_in.is_empty()) else {
            laid.paint(painter, origin, ink, Antialias::Gray);
            return;
        };
        let ends = filled_in.iter().map(|range| range.end);
        let starts = filled_in.iter().map(|range| range.start);
        let between = std::iter::once(0).chain(ends).zip(starts.chain([length]));
        let between = between.map(|(from, to)| (from..to, ink));
        let own = filled_in.iter().map(|range| (range.clone(), cx.ink(token)));
        for (range, color) in between.chain(own) {
            for rect in laid.range_rects(range) {
                let at = Point::new(origin.x + rect.left(), origin.y + rect.top());
                let letters = Rect::new(at, rect.size);
                painter.clip(&letters, |painter| {
                    laid.paint(painter, origin, color, Antialias::Gray);
                });
            }
        }
    }
}

/// Refuses a mark that cuts a character.
fn check_marks(string: &str, marks: &[(Range<usize>, Mark)]) {
    for (range, _) in marks {
        debug_assert!(
            string.is_char_boundary(range.start) && string.is_char_boundary(range.end),
            "the mark {range:?} cuts a character of {string:?}: marks take the byte ranges \
             that `text::find` gives"
        );
    }
}

impl WordsWidget {
    /// The layout of a text that `.more()` opens when it is longer than its
    /// lines, which also lays the whole of it out.
    fn cut_layout(
        &mut self,
        cx: &mut LayoutCx<'_>,
        options: &Options,
        width: Option<f64>,
    ) -> Option<Cut> {
        if !self.kind.more {
            return None;
        }
        let Some(lines) = options.max_lines else {
            log::bug(format_args!("`.more()` is for a text that `.max_lines(n)` cuts"));
            return None;
        };
        let width = width?;
        let all = Options { max_lines: None, ..options.clone() };
        let scale = cx.scale();
        let full =
            cx.shaper().layout(&self.said.string, &self.kind.style, &all, Some(width), scale);
        let cut = Cut::of(
            cx,
            &self.said.string,
            &self.kind.style,
            &all,
            &full,
            (lines, width),
            self.open,
        )?;
        self.laid = Some(full);
        Some(cut)
    }

    /// Opens the text, or closes it.
    fn turn(&mut self, cx: &mut EventCx<'_>) {
        self.open = !self.open;
        self.pressed = false;
        cx.relayout();
    }
}

impl AnyWidget for WordsWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<WordsKind>() else { return };
        if *kind == self.kind && Rc::ptr_eq(&self.translations, &cx.env.translations) {
            return;
        }
        if kind.text != self.kind.text {
            self.count = self.count_to(&kind.text, kind.rolling, cx.env);
        }
        self.said = Said::of(kind, &kind.text, cx.env);
        self.translations = Rc::clone(&cx.env.translations);
        check_marks(&self.said.string, &kind.marks);
        self.kind = kind.clone();
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.cut = None;
        let width = room.max.width.is_finite().then_some(room.max.width);
        let options = self.options(cx.env(), cx.inherited.direction, &self.said);
        if let Some(cut) = self.cut_layout(cx, &options, width) {
            let size = room.fit(Size::new(width.unwrap_or_default(), cut.height));
            self.cut = Some(cut);
            return size;
        }
        let (laid, mut size) = self.lay(cx, room, &self.said);
        self.laid = Some(laid);
        self.counted = self.count.as_ref().map(|count| {
            // The room of the widest there is on the way: digits are of one
            // width, so that is the first or the last.
            let from = Said::of(&self.kind, count.from(), cx.env());
            let (_, first) = self.lay(cx, room, &from);
            size = Size::new(size.width.max(first.width), size.height.max(first.height));
            let said = Said::of(&self.kind, &count.shown(), cx.env());
            let (laid, _) = self.lay(cx, Constraints { min: size, ..room }, &said);
            Counted { said, laid }
        });
        size
    }

    fn baseline(&self) -> Option<f64> {
        self.laid.as_ref().map(|laid| laid.first_baseline())
    }

    fn wants_window(&self) -> bool {
        self.kind.rolling.is_some()
    }

    fn due(&self) -> Option<Duration> {
        self.count.as_ref().map(Count::due)
    }

    fn tick(&mut self, now: Duration) -> bool {
        let Some(count) = &mut self.count else { return false };
        let changed = count.tick(now);
        if count.is_over() {
            self.count = None;
        }
        changed
    }

    #[cfg(feature = "testing")]
    fn settle(&mut self) -> bool {
        self.count.take().is_some()
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if let Some(Counted { said, laid }) = &self.counted {
            self.paint_letters(cx, painter, (laid, said));
            return;
        }
        let Some(laid) = &self.laid else { return };
        let bounds = cx.bounds();
        let origin = bounds.origin;
        let ink = cx.ink(self.kind.color);
        let whole = |painter: &mut Painter<'_>| {
            paint_marks(cx, painter, laid, origin, &self.kind.marks, ink);
            self.paint_letters(cx, painter, (laid, &self.said));
        };
        let Some(cut) = &self.cut else { return whole(painter) };
        match &cut.tail {
            None => whole(painter),
            Some((tail, start, at)) => {
                let above = Rect::new(origin, Size::new(bounds.width(), at.y));
                painter.clip(&above, whole);
                let place = Point::new(origin.x + at.x, origin.y + at.y);
                let marks = more::shifted(&self.kind.marks, *start);
                paint_marks(cx, painter, tail, place, &marks, ink);
                tail.paint(painter, place, ink, Antialias::Gray);
            }
        }
        let at = Point::new(origin.x + cut.link_at.x, origin.y + cut.link_at.y);
        cut.link.paint(painter, at, cx.color(Token::Link), Antialias::Gray);
    }

    fn focus(&self) -> Focus {
        if self.cut.is_some() { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(cut) = &self.cut else { return Handled::No };
        match event {
            Event::Pointer(pointer) => {
                if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
                    return Handled::No;
                }
                let on_link = cut.link_rect().contains(pointer.position());
                if on_link {
                    cx.set_cursor(CursorShape::Pointer);
                }
                match pointer.phase() {
                    PointerPhase::Down => self.pressed = on_link,
                    PointerPhase::Up if self.pressed && on_link => self.turn(cx),
                    PointerPhase::Up | PointerPhase::Cancel => self.pressed = false,
                    _ => {}
                }
                // A press beside the link is for what holds the text.
                if on_link || self.pressed { Handled::Yes } else { Handled::No }
            }
            Event::Key(key)
                if key.phase() == KeyPhase::Down
                    && matches!(key.key(), Key::Named(Named::Enter | Named::Space)) =>
            {
                self.turn(cx);
                Handled::Yes
            }
            Event::Action(Action::Default) => {
                self.turn(cx);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn kept(&self) -> Option<Kept> {
        self.open.then(|| Kept { open: Some(true), ..Kept::default() })
    }

    fn take_kept(&mut self, kept: &Kept) {
        self.open = kept.open.unwrap_or(false);
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        match self.kind.level {
            Some(level) => node.set_heading_level(level),
            None => node.set_role(Role::Label),
        }
        node.set_name(self.kind.text.clone());
        if let Some(laid) = &self.laid {
            for run in TextRun::lines(&self.said.string, laid, cx.bounds().origin) {
                node.add_text_run(run);
            }
        }
        if let Some(cut) = &self.cut {
            let mut link = access::Node::default();
            link.set_role(Role::Button);
            link.set_name(Cut::label(self.open));
            let state = if self.open { access::State::Expanded } else { access::State::Collapsed };
            link.set_state(state);
            link.add_action(Action::Default);
            let at = cx.bounds().origin;
            let place = cut.link_rect();
            let place = Rect::new(Point::new(at.x + place.left(), at.y + place.top()), place.size);
            node.add_part(LINK, place, link);
        }
    }
}

/// Draws what the marks put behind, under or through the text, whose color is
/// `ink`.
fn paint_marks(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    laid: &Laid,
    origin: Point,
    marks: &[(Range<usize>, Mark)],
    ink: Color,
) {
    for (range, mark) in marks {
        let ground = match mark {
            // The find ground is black in high contrast, as the window's is.
            Mark::Highlight if cx.high_contrast() => {
                underline(painter, laid, origin, range.clone(), ink);
                continue;
            }
            Mark::Highlight => Token::WarnSoft,
            Mark::Code => Token::Sunken,
            Mark::Struck => {
                laid.strike(painter, origin, range.clone(), cx.ink(Token::Text));
                continue;
            }
            Mark::Underline => {
                underline(painter, laid, origin, range.clone(), ink);
                continue;
            }
            Mark::Strong | Mark::Emphasis => continue,
        };
        for rect in laid.range_rects(range.clone()) {
            let corner = Point::new(origin.x + rect.left(), origin.y + rect.top());
            painter.fill(&Rect::new(corner, rect.size), cx.color(ground));
        }
    }
}

/// The layout of `widget`, when it is a text's: a placeholder draws a bar
/// for each of its lines.
pub(super) fn laid(widget: &dyn AnyWidget) -> Option<Arc<Laid>> {
    let widget: &dyn Any = widget;
    widget.downcast_ref::<WordsWidget>().and_then(|words| words.laid.clone())
}

/// Where the words of `widget` are from its corner, when it is a text: a
/// text may be given more room than its words need.
pub(crate) fn extent(widget: &dyn AnyWidget) -> Option<Rect> {
    let widget: &dyn Any = widget;
    let words = widget.downcast_ref::<WordsWidget>()?;
    let lines = words.laid.as_ref()?.range_rects(0..words.said.string.len());
    lines.into_iter().reduce(|one, other| one.union(&other))
}
