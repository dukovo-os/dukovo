// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a card says, as whoever asks for one hands it over, and what the
//! person has made of it: which app is picked, whether the box is ticked
//! and the details are open.
//!
//! A [`Sheet`] owns its texts. [`Sheet::as_card`] lends them as
//! [`window_frame::consent`] draws them.

use std::fmt;
use std::sync::Arc;

use window_frame::consent::{self, Icon, Kind, Row, Span, Spot, State};

use crate::screen_picture::taking::Pixels;

/// A line of a card in pieces, each written in its way. A piece that a
/// program chose is one of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words(Vec<(Kind, String)>);

impl Words {
    /// No words.
    pub fn new() -> Words {
        Words::default()
    }

    fn and(mut self, kind: Kind, text: impl Into<String>) -> Words {
        let text = text.into();
        if !text.is_empty() {
            self.0.push((kind, text));
        }
        self
    }

    /// These words, and then the card's own words `text`.
    pub fn say(self, text: impl Into<String>) -> Words {
        self.and(Kind::Words, text)
    }

    /// These words, and then the name `name`.
    pub fn name(self, name: impl Into<String>) -> Words {
        self.and(Kind::Name, name)
    }

    /// These words, and then `code`, a path or a command line.
    pub fn code(self, code: impl Into<String>) -> Words {
        self.and(Kind::Code, code)
    }

    /// These words, and then all of `words`.
    pub fn and_all(mut self, words: Words) -> Words {
        self.0.extend(words.0);
        self
    }

    fn spans(&self) -> Vec<Span<'_>> {
        self.0.iter().map(|(kind, text)| Span { text, kind: *kind }).collect()
    }

    /// The words as a reader says them.
    pub fn plain(&self) -> String {
        self.to_string()
    }

    /// Those of the words that are the card's own.
    #[cfg(test)]
    pub fn own(&self) -> String {
        let own = self.0.iter().filter(|(kind, _)| *kind == Kind::Words);
        own.map(|(_, text)| text.as_str()).collect()
    }
}

impl fmt::Display for Words {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|(_, text)| f.write_str(text))
    }
}

/// An app of a list the person picks one of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Its name.
    pub name: String,
    /// Its own words.
    pub says: String,
}

/// A window or a screen that the person picks by its picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    /// Its name.
    pub name: String,
    /// What more there is to say of it.
    pub says: String,
    /// Why it cannot be picked any more, if it cannot: said in the place of
    /// the rest.
    pub off: Option<&'static str>,
}

/// A part of what a card says, each below the one before: as
/// [`consent::Part`] has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Who asks.
    Who { icon: Icon<'static>, words: Words, tag: Option<&'static str> },
    /// Something an app has, framed as who asks is, with a picture of its
    /// own: `side` pixels wide and high, as [`Icon::App`] has them.
    Pictured { side: i32, pixels: Arc<Vec<u8>>, words: Words },
    /// What the card asks.
    Sentence(Words),
    /// What an app would do, in its own words.
    Action(Words),
    /// A line of the card's own words.
    Text(Words),
    /// A quiet line of the card's own words.
    Quiet(Words),
    /// What an app says of itself, after a line that says `whose` words
    /// they are.
    Quote { whose: Words, words: String },
    /// A value the sentence does not hold.
    Line { label: String, value: String },
    /// Something to know first.
    Flag { warns: bool, words: Words },
    /// A whole address.
    Address { before: String, host: String, after: String },
    /// Apps to pick one of; the card adds a last row for none of them.
    Pick(Vec<Choice>),
    /// Windows and screens to pick one of. None is picked at first: the card
    /// chooses nothing for the person. They are the last of the parts, and
    /// the yes waits for those above them to be read, and for the pick.
    Tiles(Vec<Tile>),
    /// Windows laid out on a screen: each place, the name of what goes
    /// there and what there is to say of it.
    Laid(Vec<(consent::Place, String, Words)>),
    /// A picture that the card is about, and its own width and height: what
    /// the card shows may be smaller.
    Picture { shows: Arc<Pixels>, of: (u32, u32) },
    /// A box to tick.
    Tick(&'static str),
    /// Each value whole, behind Details.
    Details(Vec<(String, String)>),
}

/// The last row of a list of apps.
const NONE: &str = "None of these";

/// A button of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    /// What it says.
    pub words: &'static str,
    /// Whether it says yes: it is off until every part of the card has
    /// been shown, and while no app is picked.
    pub gives: bool,
    /// Whether the card stays once it is chosen, and whoever asks has it
    /// say something else ([`super::Cards::change`]).
    pub stays: bool,
}

impl Button {
    /// The button `words`, which says yes.
    pub const fn yes(words: &'static str) -> Button {
        Button { words, gives: true, stays: false }
    }

    /// The button `words`, which says no, or nothing.
    pub const fn no(words: &'static str) -> Button {
        Button { words, gives: false, stays: false }
    }

    /// The button `words`, which leads on.
    pub const fn on(words: &'static str) -> Button {
        Button { words, gives: false, stays: true }
    }
}

/// What a card says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    /// The words after the mark in its strip.
    pub about: &'static str,
    /// Whether it offers no yes because someone else set that.
    pub locked: bool,
    /// The icon beside the parts.
    pub icon: Icon<'static>,
    /// What it says.
    pub parts: Vec<Part>,
    /// Its buttons.
    pub buttons: Vec<Button>,
    /// Which button is the default, and the first to have the keyboard:
    /// one that says no.
    pub default: usize,
    /// Whether the next key the person presses is an answer
    /// ([`super::Cards::waits_for_key`]).
    pub takes_key: bool,
}

/// What the person has made of a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Made {
    /// The place of the app or the tile that is picked, or the one after
    /// them for none of them.
    pub picked: usize,
    /// Whether the box is ticked.
    pub ticked: bool,
    /// Whether the details are open.
    pub open: bool,
    /// Whether every part that there is to read has been on a screen, from
    /// the first to the last ([`super::Cards::drawn`]).
    pub seen: bool,
}

/// How a card shows.
#[derive(Clone, Copy, Debug)]
pub struct Shows<'a> {
    /// What the person made of it.
    pub made: Made,
    /// The line at its foot.
    pub foot: Option<&'a str>,
    /// How many wait behind it.
    pub behind: usize,
    /// Whether it can be answered.
    pub state: State,
}

/// What a part lends, for the parts that hold lists.
#[derive(Default)]
struct Lent<'a> {
    spans: Vec<Span<'a>>,
    rows: Vec<Row<'a>>,
    tiles: Vec<consent::Tile<'a>>,
    lines: Vec<(&'a str, &'a str)>,
    places: Vec<(consent::Place, &'a str)>,
    says: Vec<Vec<Span<'a>>>,
}

impl Sheet {
    /// Whether the person picks an app of a list on it.
    pub fn picks(&self) -> bool {
        self.parts.iter().any(|part| matches!(part, Part::Pick(_)))
    }

    /// The windows and screens on it, if the person picks one of those.
    pub fn tiles(&self) -> Option<&[Tile]> {
        self.parts.iter().find_map(|part| match part {
            Part::Tiles(tiles) => Some(&tiles[..]),
            _ => None,
        })
    }

    /// What the card is before the person made anything of it.
    pub fn untouched(&self) -> Made {
        Made { picked: self.tiles().map_or(0, <[Tile]>::len), ..Made::default() }
    }

    /// Whether the button at place `at` is off by itself, with what the
    /// person `made` of the card.
    pub fn is_off(&self, at: usize, made: Made) -> bool {
        let none_picked = self.parts.iter().any(|part| match part {
            Part::Pick(apps) => made.picked >= apps.len(),
            Part::Tiles(tiles) => tiles.get(made.picked).is_none_or(|tile| tile.off.is_some()),
            _ => false,
        });
        self.buttons.get(at).is_some_and(|button| button.gives && (!made.seen || none_picked))
    }

    /// The words of `spot`, as a reader says them.
    pub fn says(&self, spot: Spot) -> String {
        let of_part = |part: &Part| match (spot, part) {
            (Spot::Row(at), Part::Pick(apps)) => {
                Some(apps.get(at).map_or(NONE, |app| &app.name).to_owned())
            }
            (Spot::Row(at), Part::Tiles(tiles)) => tiles.get(at).map(|tile| tile.name.clone()),
            (Spot::Tick, Part::Tick(words)) => Some((*words).to_owned()),
            (Spot::Details, Part::Details(_)) => Some(consent::DETAILS.to_owned()),
            _ => None,
        };
        match spot {
            Spot::Button(at) => self.buttons.get(at).map_or_default(|button| button.words.into()),
            _ => self.parts.iter().find_map(of_part).unwrap_or_default(),
        }
    }

    /// Hands `draw` the card as it `shows`.
    pub fn as_card<T>(&self, shows: Shows<'_>, draw: impl FnOnce(&consent::Card<'_>) -> T) -> T {
        let lent: Vec<Lent<'_>> = self.parts.iter().map(lend).collect();
        let mut parts: Vec<consent::Part<'_>> = Vec::with_capacity(self.parts.len());
        for (part, lent) in self.parts.iter().zip(&lent) {
            // The frame of a quote says whose it is in one piece, in which
            // a name would not stand apart.
            if matches!(part, Part::Quote { .. }) {
                parts.push(consent::Part::Text(&lent.spans));
            }
            parts.push(as_part(part, lent, shows.made));
        }
        let buttons: Vec<consent::Button<'_>> = self
            .buttons
            .iter()
            .enumerate()
            .map(|(at, button)| consent::Button {
                words: button.words,
                off: self.is_off(at, shows.made),
            })
            .collect();
        draw(&consent::Card {
            about: self.about,
            locked: self.locked,
            icon: self.icon,
            parts: &parts,
            buttons: &buttons,
            default: self.default,
            foot: shows.foot,
            behind: shows.behind,
            state: shows.state,
        })
    }
}

fn lend(part: &Part) -> Lent<'_> {
    match part {
        Part::Who { words, .. }
        | Part::Pictured { words, .. }
        | Part::Sentence(words)
        | Part::Action(words)
        | Part::Text(words)
        | Part::Quiet(words)
        | Part::Quote { whose: words, .. }
        | Part::Flag { words, .. } => Lent { spans: words.spans(), ..Lent::default() },
        Part::Pick(apps) => {
            let rows = apps.iter().map(|app| Row { icon: None, name: &app.name, says: &app.says });
            let none = Row { icon: None, name: NONE, says: "" };
            Lent { rows: rows.chain([none]).collect(), ..Lent::default() }
        }
        Part::Tiles(tiles) => {
            let tiles = tiles.iter().map(|tile| consent::Tile {
                name: &tile.name,
                says: tile.off.unwrap_or(&tile.says),
                off: tile.off.is_some(),
            });
            Lent { tiles: tiles.collect(), ..Lent::default() }
        }
        Part::Laid(places) => Lent {
            places: places.iter().map(|(place, name, _)| (*place, name.as_str())).collect(),
            says: places.iter().map(|(_, _, words)| words.spans()).collect(),
            ..Lent::default()
        },
        Part::Details(lines) => {
            let lines = lines.iter().map(|(label, value)| (label.as_str(), value.as_str()));
            Lent { lines: lines.collect(), ..Lent::default() }
        }
        Part::Picture { .. } | Part::Line { .. } | Part::Address { .. } | Part::Tick(_) => {
            Lent::default()
        }
    }
}

fn as_part<'a>(part: &'a Part, lent: &'a Lent<'a>, made: Made) -> consent::Part<'a> {
    let words = &lent.spans[..];
    match part {
        Part::Who { icon, tag, .. } => consent::Part::Who { icon: *icon, words, tag: *tag },
        Part::Pictured { side, pixels, .. } => {
            consent::Part::Who { icon: Icon::App { size: *side, pixels }, words, tag: None }
        }
        Part::Sentence(_) => consent::Part::Sentence(words),
        Part::Action(_) => consent::Part::Action(words),
        Part::Text(_) => consent::Part::Text(words),
        Part::Quiet(_) => consent::Part::Quiet(words),
        Part::Quote { words, .. } => consent::Part::Quote { whose: "", words },
        Part::Line { label, value } => consent::Part::Line { label, value },
        Part::Flag { warns, .. } => consent::Part::Flag { warns: *warns, words },
        Part::Address { before, host, after } => consent::Part::Address { before, host, after },
        Part::Pick(_) => consent::Part::Pick { rows: &lent.rows, picked: made.picked },
        Part::Tiles(_) => consent::Part::Tiles { tiles: &lent.tiles, picked: made.picked },
        Part::Laid(_) => consent::Part::Laid { places: &lent.places, lines: &lent.says },
        Part::Picture { shows, .. } => {
            // No picture on a card has a side that is longer than a screen's.
            let size = (shows.size.0 as i32, shows.size.1 as i32);
            consent::Part::Picture { size, pixels: &shows.bytes }
        }
        Part::Tick(words) => consent::Part::Tick { words, on: made.ticked },
        Part::Details(_) => consent::Part::Details { open: made.open, lines: &lent.lines },
    }
}

/// The card of `sheet` in the desktop's look `dress`, over the opaque
/// `ground`, once every part of it was seen, for the tests that hold a card
/// to its picture: its width, its height and its pixels.
#[cfg(test)]
pub fn pictured(
    dress: &crate::look::Dress,
    sheet: &Sheet,
    ground: [u8; 4],
) -> ((i32, i32), Vec<u8>) {
    /// A screen with room for the whole card.
    const ROOM: (i32, i32) = (1280, 1200);
    let made = Made { seen: true, ..sheet.untouched() };
    let shows = Shows { made, foot: None, behind: 0, state: State::Ready };
    sheet.as_card(shows, |card| {
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let laid = consent::lay(theme, letters, card, ROOM);
        let bounds = laid.placed.bounds(theme);
        let mut pixels = ground.repeat((bounds.w * bounds.h) as usize);
        let canvas = &mut window_frame::Canvas::over(bounds, &mut pixels);
        consent::draw(theme, letters, &laid, card, consent::Lit::default(), 0, canvas);
        ((bounds.w, bounds.h), pixels)
    })
}
