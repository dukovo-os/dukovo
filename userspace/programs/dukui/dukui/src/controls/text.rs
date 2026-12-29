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
//! line by line, a run each.

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Direction, Laid, Options, TextAlign, TextStyle, Truncate, Weight};
use dukui_tokens::Token;

use super::look::{text_options, underline};
use crate::Text;
use crate::access::{self, Role, TextRun};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::i18n::Translations;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Env;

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
        for range in ranges {
            if mark == Mark::Strong {
                self.0.options.weights.push((range.clone(), Weight::Bold));
            }
            self.0.marks.push((range, mark));
        }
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
    string: String,
    /// The translations `string` was formatted in.
    translations: Rc<Translations>,
    /// Where in `string` the texts are that have a color or a weight of
    /// their own.
    filled_in: Vec<Range<usize>>,
    laid: Option<Arc<Laid>>,
}

impl WordsWidget {
    fn new(kind: WordsKind, env: &Env) -> WordsWidget {
        let string = env.text(&kind.text);
        check_marks(&string, &kind.marks);
        let filled_in = filled_in(&kind, &string, env);
        let translations = Rc::clone(&env.translations);
        WordsWidget { kind, string, translations, filled_in, laid: None }
    }

    /// How the text is laid out where text runs in `direction`.
    fn options(&self, env: &Env, direction: Direction) -> Options {
        let mut options = text_options(env, direction, &self.kind.options);
        if self.kind.filled_in_strong {
            let strong = self.filled_in.iter().map(|range| (range.clone(), Weight::Bold));
            options.weights.extend(strong);
        }
        options
    }

    /// Draws the letters: those that the message is filled in with in their
    /// own color, if they have one.
    fn paint_letters(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, laid: &Laid) {
        let (origin, ink) = (cx.bounds().origin, cx.ink(self.kind.color));
        let Some(token) = self.kind.filled_in.filter(|_| !self.filled_in.is_empty()) else {
            laid.paint(painter, origin, ink, Antialias::Gray);
            return;
        };
        let ends = self.filled_in.iter().map(|range| range.end);
        let starts = self.filled_in.iter().map(|range| range.start);
        let between = std::iter::once(0).chain(ends).zip(starts.chain([self.string.len()]));
        let between = between.map(|(from, to)| (from..to, ink));
        let own = self.filled_in.iter().map(|range| (range.clone(), cx.ink(token)));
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

/// Where in `string` the texts are that `kind` gives a color or a weight of
/// their own.
fn filled_in(kind: &WordsKind, string: &str, env: &Env) -> Vec<Range<usize>> {
    if kind.filled_in.is_some() || kind.filled_in_strong {
        env.translations.filled_in(&kind.text, string)
    } else {
        Vec::new()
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

impl AnyWidget for WordsWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<WordsKind>() else { return };
        if *kind == self.kind && Rc::ptr_eq(&self.translations, &cx.env.translations) {
            return;
        }
        self.string = cx.env.text(&kind.text);
        self.translations = Rc::clone(&cx.env.translations);
        check_marks(&self.string, &kind.marks);
        self.filled_in = filled_in(kind, &self.string, cx.env);
        self.kind = kind.clone();
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let options = self.options(cx.env(), cx.inherited.direction);
        let width = room.max.width.is_finite().then_some(room.max.width);
        let scale = cx.scale();
        let first = cx.shaper().layout(&self.string, &self.kind.style, &options, width, scale);
        // Only the text's own ends break its lines: it is as wide as the
        // widest of them, and not as the room, which text that was wrapped
        // takes.
        let unwrapped = first.lines().len() <= self.string.split('\n').count();
        let own = (first.size().width * scale).ceil() / scale;
        let boxed = own.max(room.min.width);
        // Lines that fit are laid out again at the width of the box they are
        // drawn in, which aligns them in that box; those at the left of any
        // box are there already.
        let left = options.align == TextAlign::Start && options.direction == Direction::LeftToRight;
        let laid = if unwrapped && !left && (width.is_some() || boxed > own) {
            cx.shaper().layout(&self.string, &self.kind.style, &options, Some(boxed), scale)
        } else {
            first
        };
        let size = match width {
            Some(width) if !unwrapped => Size::new(width, laid.size().height),
            _ => laid.size(),
        };
        self.laid = Some(laid);
        room.fit(size)
    }

    fn baseline(&self) -> Option<f64> {
        self.laid.as_ref().map(|laid| laid.first_baseline())
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let origin = cx.bounds().origin;
        let ink = cx.ink(self.kind.color);
        paint_marks(cx, painter, laid, origin, &self.kind.marks, ink);
        self.paint_letters(cx, painter, laid);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        match self.kind.level {
            Some(level) => node.set_heading_level(level),
            None => node.set_role(Role::Label),
        }
        node.set_name(self.kind.text.clone());
        if let Some(laid) = &self.laid {
            for run in TextRun::lines(&self.string, laid, cx.bounds().origin) {
                node.add_text_run(run);
            }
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
    let lines = words.laid.as_ref()?.range_rects(0..words.string.len());
    lines.into_iter().reduce(|one, other| one.union(&other))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_message_is_filled_in_with_can_be_bold() {
        let words = Text::message_in("test-on", "test-on = { $folder } on { $computer }\n");
        let words = words.arg("folder", "family").arg("computer", "nas");
        let bold = |words: Words| {
            let env = Env::for_tests();
            let widget = WordsWidget::new(words.0, &env);
            let options = widget.options(&env, Direction::LeftToRight);
            let bold = options.weights.into_iter().map(|(range, weight)| {
                assert_eq!(weight, Weight::Bold);
                widget.string[range].to_owned()
            });
            bold.collect::<Vec<String>>()
        };
        assert_eq!(bold(text(words.clone()).filled_in_strong()), ["family", "nas"]);
        assert!(bold(text(words)).is_empty());
    }
}
