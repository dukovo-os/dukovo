// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of a block, with the stretches of them that are strong, a
//! link, code and so on.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use dukui_tokens::Token;

use crate::Url;

/// The longest address a link or a picture keeps, in bytes, which is what
/// browsers take.
const LONGEST_ADDRESS: usize = 32 * 1024;

/// Words, some of them with a style: a name in bold, a link, a key.
///
/// ```
/// use dukui::rich::StyledText;
///
/// let words = StyledText::new()
///     .plain("Press ")
///     .key("Alt+Up")
///     .plain(" and choose ")
///     .strong("Previous versions");
/// assert_eq!(words.text(), "Press Alt+Up and choose Previous versions");
/// ```
///
/// A line end in them begins another line of the same block.
#[derive(Clone, Default, PartialEq)]
pub struct StyledText {
    text: String,
    /// The stretches that have a style, in order and apart. Two that meet
    /// differ in their style.
    spans: Vec<Span>,
}

/// A stretch of a [`StyledText`] with a style of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    range: Range<usize>,
    style: SpanStyle,
}

/// How a stretch of words differs from the rest.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct SpanStyle {
    /// Heavier: what matters most, or the name of a thing to press.
    pub strong: bool,
    /// Slanted: a title, a word that is stressed.
    pub emphasis: bool,
    /// With a line through it: what no longer holds.
    pub struck: bool,
    /// With a line under it.
    pub underlined: bool,
    /// As code, on a ground of its own.
    pub code: bool,
    /// As the cap of a key.
    pub key: bool,
    /// Drawn in another color of the theme.
    pub color: Option<TextColor>,
    /// Where a press on it goes.
    pub link: Option<Link>,
    /// What Markdown has and DukUI does not, as it was written.
    pub(crate) source: bool,
}

/// The colors words can have. Each is one of the theme's, which reads in
/// every scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextColor {
    /// The accent.
    Accent,
    /// What went well.
    Ok,
    /// What needs a look.
    Warn,
    /// What went wrong.
    Bad,
    /// What matters less.
    Muted,
}

/// An address in a text, as the person follows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Link {
    address: Arc<str>,
    title: Option<Arc<str>>,
}

impl StyledText {
    /// No words yet.
    #[must_use]
    pub fn new() -> StyledText {
        StyledText::default()
    }

    /// Adds words without a style.
    #[must_use]
    pub fn plain(self, words: impl AsRef<str>) -> StyledText {
        self.styled(words, SpanStyle::default())
    }

    /// Adds words that are heavier.
    #[must_use]
    pub fn strong(self, words: impl AsRef<str>) -> StyledText {
        self.styled(words, SpanStyle { strong: true, ..SpanStyle::default() })
    }

    /// Adds words that are slanted.
    #[must_use]
    pub fn emphasis(self, words: impl AsRef<str>) -> StyledText {
        self.styled(words, SpanStyle { emphasis: true, ..SpanStyle::default() })
    }

    /// Adds code.
    #[must_use]
    pub fn code(self, words: impl AsRef<str>) -> StyledText {
        self.styled(words, SpanStyle { code: true, ..SpanStyle::default() })
    }

    /// Adds a key to press, or several with a plus between them.
    #[must_use]
    pub fn key(self, words: impl AsRef<str>) -> StyledText {
        self.styled(words, SpanStyle { key: true, ..SpanStyle::default() })
    }

    /// Adds words that go to `address` when they are pressed.
    #[must_use]
    pub fn link(self, words: impl AsRef<str>, address: impl AsRef<str>) -> StyledText {
        let link = Some(Link::to(address.as_ref()));
        self.styled(words, SpanStyle { link, ..SpanStyle::default() })
    }

    /// Adds words in another of the theme's colors. The words have to say
    /// the same, since a color alone tells nothing to many.
    #[must_use]
    pub fn colored(self, words: impl AsRef<str>, color: TextColor) -> StyledText {
        self.styled(words, SpanStyle { color: Some(color), ..SpanStyle::default() })
    }

    /// Adds words in a style of several parts.
    #[must_use]
    pub fn styled(mut self, words: impl AsRef<str>, style: SpanStyle) -> StyledText {
        self.push(words.as_ref(), style);
        self
    }

    /// The words alone.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The stretches that have a style, in order.
    #[must_use]
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// Whether there are no words.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn push(&mut self, words: &str, style: SpanStyle) {
        let start = self.text.len();
        if words.contains(shows_nothing) {
            self.text.push_str(&cleaned(words.to_owned()));
        } else {
            self.text.push_str(words);
        }
        let end = self.text.len();
        if start == end || style == SpanStyle::default() {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if last.range.end == start && last.style == style => last.range.end = end,
            _ => self.spans.push(Span { range: start..end, style }),
        }
    }

    /// All of the words, stretch by stretch, with those between two spans.
    pub(crate) fn runs(&self) -> impl Iterator<Item = (&str, SpanStyle)> {
        let ends = std::iter::once(0).chain(self.spans.iter().map(|span| span.range.end));
        let spans = self.spans.iter().map(Some).chain([None]);
        ends.zip(spans).flat_map(|(from, span)| {
            let to = span.map_or(self.text.len(), |span| span.range.start);
            let plain = Some((&self.text[from..to], SpanStyle::default()));
            let styled = span.map(|span| (&self.text[span.range.clone()], span.style.clone()));
            [plain, styled].into_iter().flatten().filter(|(words, _)| !words.is_empty())
        })
    }

    /// The words in `range`, with their styles. Its ends are cut to what
    /// there is.
    pub(crate) fn part(&self, range: Range<usize>) -> StyledText {
        let range = range.start.min(self.text.len())..range.end.min(self.text.len());
        let first = self.spans.partition_point(|span| span.range.end <= range.start);
        let spans = self.spans[first..].iter().take_while(|span| span.range.start < range.end);
        let spans = spans.map(|span| Span {
            range: span.range.start.max(range.start) - range.start
                ..span.range.end.min(range.end) - range.start,
            style: span.style.clone(),
        });
        StyledText { text: self.text[range.clone()].to_owned(), spans: spans.collect() }
    }

    /// Leaves out the links that `leads` says lead nowhere, whose words stay.
    pub(crate) fn keep_links(&mut self, leads: impl Fn(&Link) -> bool) {
        for span in &mut self.spans {
            span.style.link.take_if(|link| !leads(link));
        }
    }

    /// Leaves out the blanks and line ends at both ends, which a block does
    /// not have.
    pub(crate) fn trim(&mut self) {
        let blank = [' ', '\t', '\n'];
        let start = self.text.len() - self.text.trim_start_matches(blank).len();
        let end = self.text.trim_end_matches(blank).len().max(start);
        if start > 0 || end < self.text.len() {
            *self = self.part(start..end);
        }
    }
}

/// How long it is and how many stretches have a style, and never its words:
/// a log may keep it.
impl fmt::Debug for StyledText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("StyledText");
        shown.field("bytes", &self.text.len()).field("spans", &self.spans.len()).finish()
    }
}

impl From<&str> for StyledText {
    fn from(words: &str) -> StyledText {
        StyledText::new().plain(words)
    }
}

impl From<String> for StyledText {
    fn from(words: String) -> StyledText {
        StyledText { text: cleaned(words), spans: Vec::new() }
    }
}

impl Span {
    /// The bytes of the text it covers.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    /// How they differ from the rest.
    #[must_use]
    pub fn style(&self) -> &SpanStyle {
        &self.style
    }
}

impl TextColor {
    /// Each of them.
    pub(crate) const ALL: [TextColor; 5] =
        [TextColor::Accent, TextColor::Ok, TextColor::Warn, TextColor::Bad, TextColor::Muted];

    /// Its name in JSON and in Markdown.
    pub(crate) fn name(self) -> &'static str {
        match self {
            TextColor::Accent => "accent",
            TextColor::Ok => "ok",
            TextColor::Warn => "warn",
            TextColor::Bad => "bad",
            TextColor::Muted => "muted",
        }
    }

    pub(crate) fn named(name: &str) -> Option<TextColor> {
        TextColor::ALL.into_iter().find(|color| color.name() == name)
    }

    /// The color it has in the theme.
    pub(crate) fn token(self) -> Token {
        match self {
            TextColor::Accent => Token::Accent,
            TextColor::Ok => Token::Ok,
            TextColor::Warn => Token::Warn,
            TextColor::Bad => Token::Bad,
            TextColor::Muted => Token::Muted,
        }
    }
}

impl Link {
    /// The link to `address`.
    pub(crate) fn to(address: &str) -> Link {
        Link { address: self::address(address), title: None }
    }

    pub(crate) fn titled(mut self, title: Option<String>) -> Link {
        self.title = title.and_then(self::title).map(Into::into);
        self
    }

    /// The address as it was written, a relative one such as `other.md`
    /// included.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.address
    }

    /// The address, when it names a place outside the text and what is
    /// beside it: `None` for `other.md` and `#anchor`.
    #[must_use]
    pub fn url(&self) -> Option<Url> {
        Url::parse(&self.address).ok()
    }

    /// The address a press may open outside the app: that of a page or of
    /// mail. Whoever wrote the text can name any scheme, and most others
    /// start something.
    pub(crate) fn opens(&self) -> Option<Url> {
        let is_opened = |url: &Url| {
            let scheme = url.scheme();
            ["https", "http", "mailto"].iter().any(|opened| scheme.eq_ignore_ascii_case(opened))
        };
        self.url().filter(is_opened)
    }

    /// The heading it goes to, for an address that begins with `#`.
    #[must_use]
    pub fn anchor(&self) -> Option<&str> {
        self.address.strip_prefix('#')
    }

    /// The path of the file that it leads to from the folder the text is in:
    /// `notes/a b.md` of `notes/a%20b.md#top`. `None` for an address of the
    /// web, a heading of the text and a path that begins at the root.
    ///
    /// The path may lead out of the folder (`../other.md`). Whoever wrote the
    /// text chose the file, so an app opens it to be read, and starts nothing.
    ///
    /// ```
    /// use dukui::rich::{BlockKind, RichText};
    ///
    /// let text = RichText::from_markdown("[Map](maps/the%20lake.md#east)");
    /// let BlockKind::Paragraph(words) = text.blocks()[0].kind() else { unreachable!() };
    /// let link = words.spans()[0].style().link.as_ref().expect("the words are a link");
    /// assert_eq!(link.file().as_deref(), Some("maps/the lake.md"));
    /// ```
    #[must_use]
    pub fn file(&self) -> Option<String> {
        let path = self.address.split(['#', '?']).next().unwrap_or_default();
        let path = decoded(path);
        // A colon parts a scheme, and on some disks a stream, from the rest.
        let is_beside =
            !path.is_empty() && !path.starts_with('/') && !path.contains(['\\', ':', '\0']);
        is_beside.then(|| path.into_owned())
    }

    /// What was written about where it goes, if anything was.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
}

/// Never the address, which can hold what a person keeps to themselves.
impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link").field("bytes", &self.address.len()).finish_non_exhaustive()
    }
}

/// `text` with one kind of line end, and without the characters that show
/// nothing on a page and move a terminal or turn letters around.
pub(crate) fn cleaned(mut text: String) -> String {
    if text.contains('\r') {
        text = text.replace("\r\n", "\n").replace('\r', "\n");
    }
    if text.contains(shows_nothing) {
        text.retain(|character| !shows_nothing(character));
    }
    text
}

/// `text` as `cleaned` has it, and without all that changes its direction:
/// code reads from the left, and one that is copied has to be the one that
/// was read.
pub(crate) fn cleaned_code(text: String) -> String {
    let mut text = cleaned(text);
    let turns = |character| matches!(character, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    if text.contains(turns) {
        text.retain(|character| !turns(character));
    }
    text
}

/// Whether `character` has no part in a text to read. The two that turn
/// letters of every language around are among those: no language is written
/// with them, and one makes the name of a program look like that of a
/// picture.
fn shows_nothing(character: char) -> bool {
    character.is_control() && !matches!(character, '\n' | '\t')
        || matches!(character, '\u{202D}' | '\u{202E}')
}

/// `address`, a path or the name of a heading, with the characters that are
/// written as numbers in it (`%20`) as they are. One that says no text that
/// way stays as it is.
pub(crate) fn decoded(address: &str) -> Cow<'_, str> {
    if !address.contains('%') {
        return Cow::Borrowed(address);
    }
    let bytes = address.as_bytes();
    let digit = |at: usize| (*bytes.get(at)? as char).to_digit(16);
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let number = digit(at + 1).zip(digit(at + 2)).filter(|_| bytes[at] == b'%');
        decoded.push(number.map_or(bytes[at], |(high, low)| (high * 16 + low) as u8));
        at += if number.is_some() { 3 } else { 1 };
    }
    String::from_utf8(decoded).map_or(Cow::Borrowed(address), Cow::Owned)
}

/// `address` as a link keeps it: on one line, and no longer than one can be.
pub(crate) fn address(address: &str) -> Arc<str> {
    let address = address.trim();
    if address.len() > LONGEST_ADDRESS {
        return "".into();
    }
    if address.contains(char::is_control) {
        let kept = address.chars().filter(|character| !character.is_control());
        return kept.collect::<String>().into();
    }
    address.into()
}

/// `title` as a link keeps it: on one line, and none when it is empty.
pub(crate) fn title(title: String) -> Option<String> {
    let title = cleaned(title).replace(['\n', '\t'], " ").trim().to_owned();
    (!title.is_empty()).then_some(title)
}
