// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A card as the screen reader is told of it: every part in its order, in
//! words ([`crate::reader::own`]).
//!
//! The reader says a card when it appears, and never answers one: the
//! person sends the keyboard to it, as everyone can, and the reader says
//! what the keyboard is on.

use smithay::utils::{Logical, Rectangle};
use window_frame::consent::Spot;

use super::sheet::{Made, Part, Sheet};
use super::{Cards, Id};

/// What a piece of a card is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Words to read.
    Words,
    /// An app, a window or a screen to pick: whether it is the one that is picked.
    Choice(bool),
    /// A box to tick: whether it is ticked.
    Tick(bool),
    /// What opens the details: whether they are open.
    Details(bool),
    /// A button.
    Button,
}

/// A piece of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub what: What,
    pub words: String,
    /// What more there is to say of it.
    pub more: String,
    /// Why it cannot be pressed now, if it cannot.
    pub off: Option<&'static str>,
    /// Whether the keyboard is on it.
    pub keyed: bool,
    /// Its area of the desktop, if it can be pressed and shows.
    pub at: Option<Rectangle<i32, Logical>>,
}

/// The card that shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reads {
    pub id: Id,
    /// What whoever asks had it say, without what the person made of it:
    /// none once it was withdrawn.
    pub sheet: Option<Sheet>,
    /// What it is about.
    pub about: &'static str,
    /// Its pieces: none once it was withdrawn.
    pub pieces: Vec<Read>,
    pub area: Rectangle<i32, Logical>,
}

/// Why a button that says yes is off.
const UNSEEN: &str = "Page Down shows the rest of the card first";
const UNPICKED: &str = "no app is picked";
const NO_TILE: &str = "nothing is picked";

impl Read {
    fn words(words: String) -> Read {
        let more = String::new();
        Read { what: What::Words, words, more, off: None, keyed: false, at: None }
    }

    /// The words of `part`, or nothing for one that is not read as words.
    fn of(part: &Part) -> Option<Read> {
        Some(Read::words(match part {
            Part::Who { words, tag: Some(tag), .. } => format!("{} ({tag})", words.plain()),
            Part::Who { words, .. }
            | Part::Pictured { words, .. }
            | Part::Sentence(words)
            | Part::Action(words)
            | Part::Text(words)
            | Part::Quiet(words) => words.plain(),
            Part::Flag { warns: true, words } => format!("Warning: {}", words.plain()),
            Part::Flag { words, .. } => words.plain(),
            // The end is said too: what an app says of itself cannot pass
            // for the words that follow it.
            Part::Quote { whose, words } => {
                format!("{whose} \u{201c}{words}\u{201d} End of quote.")
            }
            Part::Line { label, value } => format!("{label}: {value}"),
            Part::Address { before, host, after } => format!("{before}{host}{after}"),
            Part::Laid(places) => {
                let said: Vec<_> = places.iter().map(|(.., words)| words.plain()).collect();
                said.join(". ")
            }
            Part::Picture { of: (width, height), .. } => {
                format!("The picture, {width} by {height} pixels.")
            }
            Part::Pick(_) | Part::Tiles(_) | Part::Tick(_) | Part::Details(_) => return None,
        }))
    }
}

impl Sheet {
    /// The card's pieces, in their order, with what the person `made` of
    /// it. `put` says of what can be pressed whether the keyboard is on it
    /// and where it lies.
    fn pieces(
        &self,
        made: Made,
        put: impl Fn(Spot) -> (bool, Option<Rectangle<i32, Logical>>),
    ) -> Vec<Read> {
        let pressed = |what: What, spot: Spot| {
            let (keyed, at) = put(spot);
            Read { what, keyed, at, ..Read::words(self.says(spot)) }
        };
        let mut pieces = Vec::new();
        for part in &self.parts {
            pieces.extend(Read::of(part));
            match part {
                Part::Pick(apps) => {
                    let says = apps.iter().map(|app| app.says.as_str()).chain([""]);
                    pieces.extend(says.enumerate().map(|(at, says)| Read {
                        more: says.to_owned(),
                        ..pressed(What::Choice(made.picked == at), Spot::Row(at))
                    }));
                }
                Part::Tiles(tiles) => pieces.extend(tiles.iter().enumerate().map(|(at, tile)| {
                    let (more, off) = (tile.says.clone(), tile.off);
                    Read { more, off, ..pressed(What::Choice(made.picked == at), Spot::Row(at)) }
                })),
                Part::Tick(_) => pieces.push(pressed(What::Tick(made.ticked), Spot::Tick)),
                Part::Details(lines) => {
                    pieces.push(pressed(What::Details(made.open), Spot::Details));
                    let lines = lines.iter().filter(|_| made.open);
                    pieces.extend(
                        lines.map(|(label, value)| Read::words(format!("{label}: {value}"))),
                    );
                }
                _ => {}
            }
        }
        for at in 0..self.buttons.len() {
            let why = match (made.seen, self.tiles().is_some()) {
                (false, _) => UNSEEN,
                (true, false) => UNPICKED,
                (true, true) => NO_TILE,
            };
            let off = self.is_off(at, made).then_some(why);
            pieces.push(Read { off, ..pressed(What::Button, Spot::Button(at)) });
        }
        pieces
    }
}

/// `keys`, as `Super+A`, as they are said.
fn spoken(keys: &str) -> String {
    match keys.strip_suffix("++") {
        Some(held) => format!("{} Plus", held.replace('+', " ")),
        None => keys.replace('+', " "),
    }
}

impl Reads {
    /// What is said of the card as it appears: all it asks, and the `keys`
    /// that take the keyboard to it, if there are any.
    pub fn said(&self, keys: Option<&str>) -> String {
        if self.pieces.is_empty() {
            return format!("{}: withdrawn", self.about);
        }
        let mut said = format!("{}:", self.about);
        for piece in &self.pieces {
            if matches!(piece.what, What::Words | What::Choice(_)) {
                let end = if piece.words.ends_with(['.', '?', '!', ':']) { "" } else { "." };
                said.push(' ');
                said.push_str(&piece.words);
                said.push_str(end);
            }
        }
        if let Some(keys) = keys {
            said.push_str(&format!(" Press {} to answer.", spoken(keys)));
        }
        said
    }
}

impl Cards {
    /// The card that shows, and its area of the desktop.
    pub fn on_screen(&self) -> Option<(Id, Rectangle<i32, Logical>)> {
        let shown = self.shown.as_ref()?;
        Some((shown.held.id, shown.showing.area()))
    }

    /// The card that shows, as the reader is told of it.
    pub fn reads(&self) -> Option<Reads> {
        let shown = self.shown.as_ref()?;
        let (sheet, showing) = (&shown.held.sheet, &shown.showing);
        let pieces = if shown.withdrawn {
            Vec::new()
        } else {
            sheet.pieces(showing.made(), |spot| {
                let area = showing.area_of(spot).map(Rectangle::to_i32_round);
                (showing.keyed() == Some(spot), area)
            })
        };
        let spoken = shown.held.spoken.as_ref().unwrap_or(sheet);
        let asked = (!shown.withdrawn).then(|| spoken.clone());
        let (id, about, area) = (shown.held.id, sheet.about, showing.area());
        Some(Reads { id, sheet: asked, about, pieces, area })
    }
}
