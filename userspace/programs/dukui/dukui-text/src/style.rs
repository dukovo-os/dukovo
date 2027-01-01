// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How text looks and is set: the type roles of section 14.4 as
//! [`TextStyle`] values, and the [`Options`] of one piece of text (how many
//! lines, where it is trimmed, how its lines align, its direction and
//! language).

use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::num::NonZeroU8;
use std::ops::Range;
use std::sync::Arc;

use crate::direction::first_strong;

/// The family of every role but the monospaced one (section 14.7).
pub const UI_FAMILY: &str = "Noto Sans";

/// The family of the monospaced role.
pub const MONO_FAMILY: &str = "JetBrains Mono";

/// The font of names and titles that belong to the brand or to a scene, such
/// as a window's title and a game's: `TextStyle::display().font(BRAND_FAMILY)`.
/// Where the system has none, the interface's font stands in.
pub const BRAND_FAMILY: &str = "Sora";

/// The largest text size, in logical pixels. No screen shows a glyph
/// larger, and a size from an app's data cannot ask the shaper and the
/// glyph cache for more.
const LARGEST_SIZE: f32 = 2048.0;

/// Sets the look of text: its family, size, line height, weight and
/// digits.
///
/// Sizes are in logical pixels, which the person's text size scales as it
/// scales every size (section 11.1). Two styles are equal when every
/// field is, sizes compared bit for bit, as the layout cache keys them.
#[derive(Clone, Debug)]
pub struct TextStyle {
    family: Arc<str>,
    size: f32,
    line_height: f32,
    weight: Weight,
    numerals: Numerals,
}

/// Says how heavy text is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Weight {
    /// 300, the display role's.
    Light,
    /// 400.
    #[default]
    Regular,
    /// 600, the category role's.
    Semibold,
    /// 700.
    Bold,
}

/// Says which digits text uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Numerals {
    /// Each digit as wide as its shape, for numbers in running text.
    #[default]
    Proportional,
    /// Every digit one width, so a running clock or a column of prices
    /// does not jitter.
    Tabular,
}

/// Says where trimmed text loses its characters to an ellipsis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Truncate {
    /// The end: the last line shown ends with an ellipsis.
    #[default]
    End,
    /// The middle, so a file name keeps its end and its kind
    /// ("Quarterly rep…draft 3.pdf"). The text is set on one line, its
    /// line breaks shown as spaces.
    Middle,
    /// The start, so a path keeps its end. The text is set on one line,
    /// its line breaks shown as spaces.
    Start,
}

/// Says where lines sit within the width of the text, following its
/// direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    /// At the start: the left of left-to-right text.
    #[default]
    Start,
    /// In the middle.
    Center,
    /// At the end: the right of left-to-right text.
    End,
}

/// Says which way a paragraph reads, which decides the order of its runs, or
/// a window, which decides where lines start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Direction {
    /// As in English.
    #[default]
    LeftToRight,
    /// As in Arabic and Hebrew.
    RightToLeft,
}

/// How a piece of text is set, beyond its style.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Options {
    /// The most lines the text takes; the last one shown is trimmed with
    /// an ellipsis when more would follow. `Some(1)` is a single line;
    /// `Some(0)` counts as 1. `None` lets the text take every line it
    /// needs, and trims nothing.
    pub max_lines: Option<u32>,
    /// Where trimmed text loses its characters.
    pub truncate: Truncate,
    /// Where lines sit within the width.
    pub align: TextAlign,
    /// Which way what is around the text reads. Lines start on that side, and
    /// a text with no letter of a direction ([`first_strong`]) reads that way.
    /// One that has letters reads as they do, so that the signs of an English
    /// sentence stay in their places among Arabic ones.
    ///
    /// [`first_strong`]: crate::first_strong
    pub direction: Direction,
    /// The BCP 47 tag of the text's language (`"fr"`, `"ja-JP"`), where it
    /// is not the app's: shaping, line breaks and the fallback font for
    /// Chinese characters follow it.
    pub language: Option<String>,
    /// The ranges of the text, in bytes, that have a weight other than its
    /// style's. One that does not begin and end on a character is ignored.
    pub weights: Vec<(Range<usize>, Weight)>,
    /// What else some of the text differs from its style in.
    pub parts: Parts,
    /// How many columns, each as wide as a digit, there are from one tab
    /// stop to the next, for text set as code: a tab ends at the next stop,
    /// and the lines a wrapped line goes on in keep its indentation. `None`
    /// sets the text as prose, where a tab is a space.
    pub tab_stops: Option<NonZeroU8>,
    /// Whether the text is a part of a longer one, which reads as `direction`
    /// says whatever the letters of the part are.
    pub is_part: bool,
}

impl Options {
    /// These options for the paragraph `text` of a document, whose lines
    /// start where its own letters do, whatever the window around it reads
    /// like.
    #[must_use]
    pub fn for_paragraph(&self, text: &str) -> Cow<'_, Options> {
        match first_strong(text) {
            Some(direction) if direction != self.direction => {
                Cow::Owned(Options { direction, ..self.clone() })
            }
            _ => Cow::Borrowed(self),
        }
    }
}

/// The parts of a text that are set in another way than its style says,
/// beside their weight. A range that does not begin and end on a character
/// is ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Parts {
    /// The ranges, in bytes, that are slanted: in the italics of their
    /// family, or its upright letters leaning where it has none.
    pub slanted: Vec<Range<usize>>,
    /// The ranges, in bytes, that are set in the fixed-width family, as code
    /// in a sentence is. They are as much smaller as the mono role is than
    /// the body.
    pub mono: Vec<Range<usize>>,
    /// The room, in logical pixels, that is left behind the character at a
    /// byte, for what is drawn around words, such as the cap of a key.
    pub room: Vec<(usize, u8)>,
}

impl Weight {
    /// The weight as fonts number it.
    pub(crate) fn value(self) -> u16 {
        match self {
            Self::Light => 300,
            Self::Regular => 400,
            Self::Semibold => 600,
            Self::Bold => 700,
        }
    }
}

impl TextStyle {
    fn role(family: &str, size: f32, line_height: f32, weight: Weight) -> TextStyle {
        TextStyle {
            family: family.into(),
            size,
            line_height,
            weight,
            numerals: Numerals::default(),
        }
    }

    /// Body text, 13 on 19 in Noto Sans.
    #[must_use]
    pub fn body() -> TextStyle {
        Self::role(UI_FAMILY, 13.0, 19.0, Weight::Regular)
    }

    /// A view's main instruction, 16 on 22.
    #[must_use]
    pub fn heading() -> TextStyle {
        Self::role(UI_FAMILY, 16.0, 22.0, Weight::Regular)
    }

    /// The header of a group of settings or rows, 15 on 20.
    #[must_use]
    pub fn group_header() -> TextStyle {
        Self::role(UI_FAMILY, 15.0, 20.0, Weight::Regular)
    }

    /// A category's name, 15 on 20 semibold.
    #[must_use]
    pub fn category() -> TextStyle {
        Self::role(UI_FAMILY, 15.0, 20.0, Weight::Semibold)
    }

    /// A caption, 12 on 16; its widget draws it in the muted color.
    #[must_use]
    pub fn caption() -> TextStyle {
        Self::role(UI_FAMILY, 12.0, 16.0, Weight::Regular)
    }

    /// Code and other monospaced text, 12 on 18 in JetBrains Mono.
    #[must_use]
    pub fn mono() -> TextStyle {
        Self::role(MONO_FAMILY, 12.0, 18.0, Weight::Regular)
    }

    /// A large number on its own, such as a clock's time, 32 on 40 light.
    #[must_use]
    pub fn display() -> TextStyle {
        Self::role(UI_FAMILY, 32.0, 40.0, Weight::Light)
    }

    /// At `px` logical pixels, its line height scaled with it. A size past
    /// any screen's is held at the largest, and one that is not a number
    /// leaves the size as it was.
    #[must_use]
    pub fn size(mut self, px: f32) -> Self {
        if px.is_nan() {
            return self;
        }
        let px = px.clamp(0.0, LARGEST_SIZE);
        self.line_height = if self.size > 0.0 { self.line_height * px / self.size } else { px };
        self.size = px;
        self
    }

    /// With its lines `times` as high as they are, for the space between
    /// them that a person reads best with: from 0.8 to 2, and one that is not
    /// a number leaves them as they were.
    #[must_use]
    pub fn taller_lines(mut self, times: f32) -> Self {
        if !times.is_nan() {
            self.line_height *= times.clamp(0.8, 2.0);
        }
        self
    }

    /// Drawn at `weight`.
    #[must_use]
    pub fn weight(mut self, weight: Weight) -> Self {
        self.weight = weight;
        self
    }

    /// With `numerals` for its digits.
    #[must_use]
    pub fn numerals(mut self, numerals: Numerals) -> Self {
        self.numerals = numerals;
        self
    }

    /// In `family`, a font the app bundles (`Fonts::add`) or one of the
    /// system's.
    #[must_use]
    pub fn font(mut self, family: &str) -> Self {
        self.family = family.into();
        self
    }

    /// Sets the text on lines `px` logical pixels tall, as a page to read
    /// is set wider than a control's label.
    #[must_use]
    pub fn on_lines(mut self, px: f32) -> Self {
        self.line_height = if px.is_nan() { self.line_height } else { px.clamp(0.0, LARGEST_SIZE) };
        self
    }

    /// The height of a line, in logical pixels.
    #[must_use]
    pub fn line_height(&self) -> f32 {
        self.line_height
    }

    pub(crate) fn family(&self) -> &str {
        &self.family
    }

    pub(crate) fn text_size(&self) -> f32 {
        self.size
    }

    pub(crate) fn weight_value(&self) -> u16 {
        self.weight.value()
    }

    pub(crate) fn tabular(&self) -> bool {
        self.numerals == Numerals::Tabular
    }
}

impl PartialEq for TextStyle {
    fn eq(&self, other: &Self) -> bool {
        self.family == other.family
            && self.size.to_bits() == other.size.to_bits()
            && self.line_height.to_bits() == other.line_height.to_bits()
            && self.weight == other.weight
            && self.numerals == other.numerals
    }
}

impl Eq for TextStyle {}

impl Hash for TextStyle {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.family.hash(state);
        self.size.to_bits().hash(state);
        self.line_height.to_bits().hash(state);
        self.weight.hash(state);
        self.numerals.hash(state);
    }
}
