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

/// How a piece of a line is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// As the card's own words are.
    Words,
    /// As a name: bold, in the colour of text.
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
    /// What the card asks: larger, in the colour of an instruction.
    Sentence(&'a [Span<'a>]),
    /// What an app would do, in its own words: larger, in the colour of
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
    /// The buttons' words, in their order. They take another row where
    /// one is too short for them.
    pub buttons: &'a [&'a str],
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
    /// The row of this place in the list of apps.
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
