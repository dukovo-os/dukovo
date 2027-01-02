// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text to read (design 14.8): headings, lists, quotes, notes, code and
//! tables of a [`RichText`], laid out as a page.
//!
//! [`rich_text`] makes it. The page scrolls itself where its room has an
//! end, and lays out only what is in view; in a `scroll` it is as tall as
//! all of its text.
//!
//! `page` holds where every piece of the text stands, `widget` what is in
//! view, `input` what the person does, `reader` what the screen reader is
//! told, and `paint` how it looks. When text jumps while it is read, look at
//! `widget::RichWidget::fill`.

mod changed;
mod input;
mod page;
mod paint;
mod paper;
mod pictures;
mod reader;
mod remote;
mod tips;
mod widget;

#[cfg(all(test, feature = "testing"))]
mod tests;

use std::marker::PhantomData;
use std::ops::Range;
use std::rc::Rc;

use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use dukui_tokens::Token;

use crate::controls::picture::image;
use crate::image::ImageSource;
use crate::rich::{BlockId, Find, Heading, Link, RichText};
use crate::widget::{AnyWidget, BuildCx};
use crate::{Commands, Text, Uses};

pub use pictures::Pictures;
pub use remote::RemotePictures;
pub(crate) use tips::told;
pub(crate) use widget::RichWidget;

/// Says how wide the lines of a [`rich_text`] are.
///
/// Lines of 75 characters are the longest that the eye finds its way back
/// from with ease, so a wide window leaves room beside them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Measure {
    /// At most 75 characters, at the start side.
    #[default]
    Start,
    /// At most 75 characters, in the middle of the room.
    Center,
    /// As wide as the room, for a narrow pane or a card.
    Whole,
}

/// A text to read. Made by [`rich_text`].
#[must_use = "a text shows only when it is in a view"]
pub struct RichTextView<C> {
    kind: RichKind,
    pictures: Option<Pictures>,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// The parts of a block's code that have a color, in some of its bytes.
type PartsOfCode = Rc<dyn Fn(BlockId, Range<usize>) -> Vec<(Range<usize>, Token)>>;

/// Shows `text` to be read: headings, lists, notes, code, tables and
/// pictures, as one page.
///
/// ```
/// use dukui::Measure;
/// use dukui::prelude::*;
/// use dukui::rich::RichText;
///
/// fn page<C: 'static>(help: &RichText) -> Element<C> {
///     rich_text(help).measure(Measure::Center).into_element()
/// }
/// # page::<()>(&RichText::from_markdown("# Printing\n\nPress **Print**."));
/// ```
#[track_caller]
pub fn rich_text<C>(text: &RichText) -> RichTextView<C> {
    let kind = RichKind {
        text: text.clone(),
        measure: Measure::default(),
        name: None,
        find: Find::default(),
        small_headings: false,
        anchor: None,
        shown: Rc::new([]),
        web: Rc::new([]),
        remote: RemotePictures::default(),
        code_colors: None,
        on_link: None,
        on_place: None,
    };
    RichTextView { kind, pictures: None, made: MadeAt::here(), _commands: PhantomData }
}

impl<C> RichTextView<C> {
    /// Sends the command that `make` gives for a link that the person
    /// follows, where it gives one: a page of Help that opens in the same
    /// window, say.
    ///
    /// A link for which it gives none does what a link does without it: one
    /// to a heading of this text (`#name`) scrolls there, and an address of
    /// the web or of mail opens in the person's browser or mail program. Any
    /// other, such as one to a file beside the text, is words alone: whoever
    /// wrote the text chose its address, and some start programs.
    ///
    /// It is asked of every link that comes into view, so it only answers.
    pub fn on_link<G>(mut self, make: impl Fn(&Link) -> Option<G> + 'static) -> RichTextView<C>
    where
        C: Uses<G>,
        G: Commands,
    {
        let make = move |link: &Link| Some(Act::new(Rc::new(make(link)?), C::route()));
        self.kind.on_link = Some(Rc::new(make));
        self
    }

    /// Sets how wide the lines are.
    pub fn measure(mut self, measure: Measure) -> RichTextView<C> {
        self.kind.measure = measure;
        self
    }

    /// Sets the headings of sections as large as the text, for a page that is
    /// short, or that has a list of its headings beside it. The page's own
    /// heading stays large.
    pub fn small_headings(mut self) -> RichTextView<C> {
        self.kind.small_headings = true;
        self
    }

    /// Shows the pictures of the text that `pictures` has. The others, and all
    /// without this, are told by their descriptions.
    pub fn pictures(mut self, pictures: Pictures) -> RichTextView<C> {
        self.pictures = Some(pictures);
        self
    }

    /// Says what to do with the pictures that are on the web. Without it, none
    /// is asked for: the text may be from anybody, and a picture tells its
    /// server who reads, and when.
    pub fn remote_pictures(mut self, remote: RemotePictures) -> RichTextView<C> {
        self.kind.remote = remote;
        self
    }

    /// Marks the places that `find` found, and brings the chosen one into
    /// sight when it is another than before. The app's find bar holds the
    /// [`Find`], shows [`Find::count`] and goes on with [`Find::go_on`].
    pub fn find(mut self, find: &Find) -> RichTextView<C> {
        self.kind.find = find.clone();
        self
    }

    /// Scrolls to the heading that has the name `anchor`
    /// ([`Heading::anchor`](crate::rich::Heading::anchor)) when it is another
    /// than before, as for a page of Help that opens at one.
    ///
    /// Where the person picks a heading in a list, `cx.reveal(id, block)` of
    /// [`Cx::reveal`](crate::Cx::reveal) goes there, also when it is the one
    /// picked last: it names the text by its `.id(..)`, and the heading by its
    /// [`block`](crate::rich::Heading::block).
    pub fn scroll_to<'a>(mut self, anchor: impl Into<Option<&'a str>>) -> RichTextView<C> {
        self.kind.anchor = anchor.into().map(Into::into);
        self
    }

    /// Sends the command that `make` gives for the heading under which the
    /// first words in view stand, when that is another than before: a list
    /// of headings beside the text shows where the person reads, and a window
    /// that goes back to the text opens it there with
    /// [`RichTextView::scroll_to`].
    ///
    /// While the person scrolls, it is sent a few times a second at the most.
    /// A heading that the text jumps to is sent at once, also one so near the
    /// end that others stand above it. A text in a `scroll`, which does not
    /// scroll itself, does not know what is in view and sends nothing.
    pub fn on_place<G>(mut self, make: impl Fn(&Heading) -> G + 'static) -> RichTextView<C>
    where
        C: Uses<G>,
        G: Commands,
    {
        let make = move |heading: &Heading| Act::new(Rc::new(make(heading)), C::route());
        self.kind.on_place = Some(Rc::new(make));
        self
    }

    /// Colors the code: `parts` gives the parts of a block that have a color
    /// of their own, in order and apart, for the bytes of its code that are
    /// in view. It is asked each time the text is drawn, so it answers from
    /// what it knows; an app that knows more later shows the text again.
    ///
    /// The colors of the languages that Dukovo reads are in `dukui-code`:
    /// `CodeColors::of` is made for this.
    pub fn code_colors(
        mut self,
        parts: impl Fn(BlockId, Range<usize>) -> Vec<(Range<usize>, Token)> + 'static,
    ) -> RichTextView<C> {
        self.kind.code_colors = Some(Rc::new(parts));
        self
    }

    /// Names the text for the screen reader. Without it, its first heading
    /// names it.
    pub fn accessible_name(mut self, name: impl Into<Text>) -> RichTextView<C> {
        self.kind.name = Some(name.into());
        self
    }
}

impl<C> IntoElement<C> for RichTextView<C> {
    fn into_element(self) -> Element<C> {
        let mut kind = self.kind;
        let (shown, mut children): (Vec<_>, Vec<_>) = self
            .pictures
            .iter()
            .flat_map(|pictures| pictures.of(&kind.text))
            .map(|(block, picture)| (block, picture.into_element()))
            .unzip();
        kind.shown = shown.into();
        if kind.remote == RemotePictures::Ask {
            // Each is asked for once the widget measures it, which it does
            // when the person said so and not before.
            let (web, pictures): (Vec<_>, Vec<_>) = remote::loadable(&kind.text)
                .map(|(block, words, source)| {
                    let shows = image(source.clone(), Text::data(words)).into_element();
                    ((block, source), shows)
                })
                .unzip();
            kind.web = web.into();
            children.extend(pictures);
        }
        // The ring is around the link that the keyboard is at, or the text.
        Element::new(Kind::Widget(Rc::new(kind)), children, false).made(self.made).own_focus_ring()
    }
}

/// What a link that is followed sends, or none for one that opens as links
/// do.
type OnLink = Rc<dyn Fn(&Link) -> Option<Act>>;

/// What the heading that the person reads under sends.
type OnPlace = Rc<dyn Fn(&Heading) -> Act>;

#[derive(Clone)]
struct RichKind {
    text: RichText,
    measure: Measure,
    name: Option<Text>,
    find: Find,
    small_headings: bool,
    anchor: Option<Rc<str>>,
    /// The blocks whose pictures are the element's children, in their order.
    shown: Rc<[usize]>,
    /// The blocks whose pictures are on the web and load when the person
    /// asks, which are the children after those.
    web: Rc<[(usize, ImageSource)]>,
    remote: RemotePictures,
    code_colors: Option<PartsOfCode>,
    on_link: Option<OnLink>,
    on_place: Option<OnPlace>,
}

impl ElementKind for RichKind {
    fn name(&self) -> &'static str {
        "rich_text"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RichWidget::new(self.clone()))
    }
}
