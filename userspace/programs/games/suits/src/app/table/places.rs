// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where everything lies on the table of each solitaire, in a room of any
//! size: the cards, the empty places, and what is under a point. It knows
//! only what is [`Seen`].

use dukui::CommandArg;
use dukui::layout::{Point, Rect, Size, Vector};

use crate::draw::{Mark, card_height};
use crate::rules::{Card, Kind, Pile, SUITS, Seen, SeenPile};
use crate::say;

/// The widest a card gets, on a very large screen.
const WIDEST: f64 = 150.0;
/// The narrowest: smaller ones could not be read.
const NARROWEST: f64 = 24.0;

/// A place on the table: the top `count` cards of a pile, or with none the
/// pile's empty place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Spot {
    pub(crate) pile: Pile,
    pub(crate) count: u8,
}

/// A [`Spot`] as a command carries it: the pile's number among all piles, and
/// the count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub(crate) struct SpotArg {
    pile: u8,
    count: u8,
}

impl SpotArg {
    pub(crate) fn spot(self) -> Option<Spot> {
        Some(Spot { pile: Pile::from_index(self.pile)?, count: self.count })
    }
}

impl From<Spot> for SpotArg {
    fn from(spot: Spot) -> SpotArg {
        SpotArg { pile: spot.pile.index() as u8, count: spot.count }
    }
}

/// A card as it lies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lying {
    pub(crate) spot: Spot,
    /// What tells it from the other cards for the whole game.
    pub(crate) number: u8,
    /// Its face, if that shows.
    pub(crate) card: Option<Card>,
    pub(crate) corner: Point,
    /// Whether another card of the peaks or the pyramid lies on it.
    pub(crate) covered: bool,
    /// Whether it lies right on another, whose shadow serves for both.
    pub(crate) flat: bool,
}

/// The table in one room.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Places {
    pub(crate) size: Size,
    /// How wide a card is.
    pub(crate) card: f64,
    /// The cards, each before those that lie on it.
    pub(crate) cards: Vec<Lying>,
    /// The places of the piles, with what they show while they are empty.
    pub(crate) piles: Vec<(Pile, Point, Mark)>,
}

/// How a solitaire fills a room: what a card's width is of the room's width
/// and height, both for a table with no long column.
fn card_width(kind: Kind, room: Size) -> f64 {
    let (across, down) = match kind {
        Kind::Klondike => (8.23, 4.7),
        Kind::Spider => (11.4, 5.1),
        Kind::FreeCell => (10.97, 5.0),
        Kind::TriPeaks => (10.8, 5.44),
        Kind::Pyramid => (11.54, 5.23),
    };
    (room.width / across).min(room.height / down).clamp(NARROWEST, WIDEST).floor()
}

/// The steps from a card face down, and from one face up, to the next in a
/// column: parts of a card's width.
const DOWN: f64 = 0.137;
const UP: f64 = 0.327;
/// The step from one turned card to the next.
const FANNED: f64 = 0.25;

/// A table while it is laid out.
struct Laying<'a> {
    seen: &'a Seen,
    numbers: &'a [Vec<u8>],
    places: Places,
    /// How high a card is.
    high: f64,
}

impl Places {
    /// The table that shows `seen`, whose cards have these `numbers`, in
    /// `room`. The piles of `above` are drawn over the others, so that a card
    /// flies over what it passes.
    pub(crate) fn of(seen: &Seen, numbers: &[Vec<u8>], room: Size, above: &[Pile]) -> Places {
        let kind = seen.choice.kind();
        let card = card_width(kind, room);
        let places = Places { size: room, card, cards: Vec::new(), piles: Vec::new() };
        let mut laying = Laying { seen, numbers, places, high: card_height(card) };
        match kind {
            Kind::Klondike => laying.klondike(),
            Kind::Spider => laying.spider(),
            Kind::FreeCell => laying.freecell(),
            Kind::TriPeaks => laying.tripeaks(),
            Kind::Pyramid => laying.pyramid(),
        }
        let mut places = laying.places;
        places.cards.sort_by_key(|lying| above.contains(&lying.spot.pile));
        places
    }

    /// The outline of a card at `corner`.
    pub(crate) fn card_at(&self, corner: Point) -> Rect {
        Rect::new(corner, Size::new(self.card, card_height(self.card)))
    }

    /// Where `lying` is dealt from: the stock, or below the table where there
    /// is none. The stock itself lies.
    pub(crate) fn dealt_from(&self, lying: &Lying) -> Point {
        let stock = self.piles.iter().find(|(pile, ..)| *pile == Pile::Stock);
        let below = || Point::new((self.size.width - self.card) / 2.0, self.size.height);
        if lying.spot.pile == Pile::Stock {
            return lying.corner;
        }
        stock.map_or_else(below, |&(_, corner, _)| corner)
    }

    /// What lies under `point`, the topmost card first.
    pub(crate) fn under(&self, point: Point) -> Option<Spot> {
        let hit = |corner| self.card_at(corner).contains(point);
        let card = self.cards.iter().rev().find(|lying| hit(lying.corner));
        card.map(|lying| lying.spot).or_else(|| {
            let pile = self.piles.iter().find(|(_, corner, _)| hit(*corner));
            pile.map(|&(pile, ..)| Spot { pile, count: 0 })
        })
    }

    /// The cards of `spot`, the lowest first.
    pub(crate) fn of_spot(&self, spot: Spot) -> impl Iterator<Item = &Lying> {
        self.cards
            .iter()
            .filter(move |lying| lying.spot.pile == spot.pile && lying.spot.count <= spot.count)
    }

    /// All of what `spot` covers: its cards, or its empty place.
    pub(crate) fn rect(&self, spot: Spot) -> Option<Rect> {
        let cards = self.of_spot(spot).map(|lying| self.card_at(lying.corner));
        cards.reduce(|all, card| all.union(&card)).or_else(|| {
            let pile = self.piles.iter().find(|(pile, ..)| *pile == spot.pile);
            pile.map(|&(_, corner, _)| self.card_at(corner))
        })
    }

    /// All of `pile`: its cards, or its empty place.
    pub(crate) fn whole(&self, pile: Pile) -> Option<Rect> {
        self.rect(Spot { pile, count: u8::MAX })
    }

    /// The middle of `pile`, which held cards have to be over to be laid
    /// there: those that lie on its neighbor and reach over its edge are not.
    pub(crate) fn landing(&self, pile: Pile) -> Option<Rect> {
        let whole = self.whole(pile)?;
        let edge = Vector::new(self.card * 0.25, card_height(self.card) * 0.2);
        let inside = Size::new(whole.size.width - 2.0 * edge.x, whole.size.height - 2.0 * edge.y);
        Some(Rect::new(whole.origin + edge, inside))
    }

    /// The one of `piles` that `held` lies over most, if it lies over one.
    pub(crate) fn most_under(&self, held: Rect, piles: &[Pile]) -> Option<Pile> {
        let shared = |pile: Pile| {
            let common = self.whole(pile)?.intersect(&held)?;
            Some((pile, common.width() * common.height()))
        };
        let most = piles.iter().filter_map(|&pile| shared(pile));
        most.max_by(|one, other| one.1.total_cmp(&other.1)).map(|(pile, _)| pile)
    }

    /// Where the keyboard goes: every card that shows its face, the top of
    /// the stock and each empty place, with its middle.
    fn stops(&self) -> impl Iterator<Item = (Spot, Point)> {
        let cards = self.cards.iter().filter(|lying| {
            lying.card.is_some() || (lying.spot.pile == Pile::Stock && lying.spot.count == 1)
        });
        // Of cards right on one another only the top one is a stop.
        let cards = cards.filter(|lying| {
            lying.spot.count == 1
                || !self.cards.iter().any(|other| {
                    other.spot.pile == lying.spot.pile
                        && other.spot.count + 1 == lying.spot.count
                        && other.corner == lying.corner
                })
        });
        let cards = cards.map(|lying| (lying.spot, self.visible_middle(lying)));
        let empty = self.piles.iter().filter(|(pile, ..)| {
            !self.cards.iter().any(|lying| lying.spot.pile == *pile)
                && !(matches!(pile, Pile::Column(_)) && self.has_single_places())
        });
        cards.chain(
            empty
                .map(|&(pile, corner, _)| (Spot { pile, count: 0 }, self.card_at(corner).center())),
        )
    }

    /// Whether each place holds one card at most: the peaks and the pyramid.
    pub(crate) fn has_single_places(&self) -> bool {
        self.piles.iter().any(|(pile, ..)| *pile == Pile::Column(27))
    }

    /// The middle of the part of a card that the next one leaves free.
    fn visible_middle(&self, lying: &Lying) -> Point {
        let next = self.cards.iter().find(|other| {
            other.spot.pile == lying.spot.pile && other.spot.count + 1 == lying.spot.count
        });
        let middle = self.card_at(lying.corner).center();
        let step = next.map_or(Vector::default(), |next| next.corner - lying.corner);
        if step.y > 0.0 {
            Point::new(middle.x, lying.corner.y + step.y / 2.0)
        } else if step.x > 0.0 {
            Point::new(lying.corner.x + step.x / 2.0, middle.y)
        } else {
            middle
        }
    }

    /// The stop next to `from` in the way of `step`, whose one part is 0 and
    /// the other 1 or -1; the first stop of all where there is no `from`.
    pub(crate) fn next(&self, from: Option<Spot>, step: Vector) -> Option<Spot> {
        let start = from.and_then(|from| self.stops().find(|(spot, _)| *spot == from));
        let Some((from, at)) = start else {
            let first = |(_, middle): &(Spot, Point)| middle.y + middle.x / 1e4;
            return self.stops().min_by(|a, b| first(a).total_cmp(&first(b))).map(|(spot, _)| spot);
        };
        let far = |to: Point| {
            let by = to - at;
            let along = by.x * step.x + by.y * step.y;
            let aside = (by.x * step.y).abs() + (by.y * step.x).abs();
            // A stop to the side counts as further, so that a way straight
            // on is taken where there is one.
            (along > 0.5).then_some(along + 2.5 * aside)
        };
        let others = self.stops().filter(|(spot, _)| *spot != from);
        let near = others.filter_map(|(spot, middle)| Some((spot, far(middle)?)));
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(spot, _)| spot)
    }

    /// The last stop in the way of `step`.
    pub(crate) fn last(&self, from: Option<Spot>, step: Vector) -> Option<Spot> {
        let mut at = self.next(from, step)?;
        // No way is longer than there are cards.
        for _ in 0..self.cards.len() {
            match self.next(Some(at), step) {
                Some(next) => at = next,
                None => break,
            }
        }
        Some(at)
    }
}

impl Laying<'_> {
    fn pile(&self, pile: Pile) -> Option<(&SeenPile, &[u8])> {
        let at = self.seen.piles.iter().position(|seen| seen.pile == pile)?;
        Some((&self.seen.piles[at], &self.numbers[at]))
    }

    /// Lays `pile` out from `corner`: `step` says where each card lies from
    /// the one under it, by whether that one and it show their faces.
    fn lay(&mut self, pile: Pile, corner: Point, mark: Mark, step: impl Fn(bool, bool) -> Vector) {
        let Some((seen, numbers)) = self.pile(pile) else { return };
        let (hidden, covered) = (usize::from(seen.hidden), seen.covered);
        let count = numbers.len();
        let mut at = corner;
        let mut lying = Vec::with_capacity(count);
        for (index, &number) in numbers.iter().enumerate() {
            let card = index.checked_sub(hidden).and_then(|index| seen.cards.get(index)).copied();
            let mut flat = false;
            if index > 0 {
                let by = step(index > hidden, index >= hidden);
                // Cards right on one another cast one shadow together.
                flat = by == Vector::default();
                at += by;
            }
            let spot = Spot { pile, count: (count - index) as u8 };
            lying.push(Lying { spot, number, card, corner: at, covered, flat });
        }
        self.places.piles.push((pile, corner, mark));
        self.places.cards.extend(lying);
    }

    /// Lays `pile` out as a stack.
    fn stack(&mut self, pile: Pile, corner: Point, mark: Mark) {
        self.lay(pile, corner, mark, |_, _| Vector::default());
    }

    /// Lays a column out downward, its steps smaller where it is too long
    /// for the room above `bottom`.
    fn column(&mut self, pile: Pile, corner: Point, bottom: f64) {
        let card = self.places.card;
        let Some((seen, numbers)) = self.pile(pile) else { return };
        let steps = numbers.len().saturating_sub(1);
        let down = usize::from(seen.hidden).min(steps);
        let long = (down as f64 * DOWN + (steps - down) as f64 * UP) * card;
        let free = (bottom - corner.y - self.high).max(0.0);
        let shrunk = if long > free { free / long } else { 1.0 };
        let (down, up) = ((DOWN * card * shrunk).max(1.0), (UP * card * shrunk).max(1.0));
        self.lay(pile, corner, Mark::Nothing, move |from_face, _| {
            Vector::new(0.0, if from_face { up } else { down })
        });
    }

    /// The corners of `count` cards side by side, `gap` of a card between
    /// two, in the middle of the room, all at the height `y`.
    fn row(&self, count: usize, gap: f64, y: f64) -> impl Fn(usize) -> Point + use<> {
        let card = self.places.card;
        let step = (card * (1.0 + gap)).round();
        let wide = step * (count as f64 - 1.0) + card;
        let left = ((self.places.size.width - wide) / 2.0).round();
        move |at| Point::new(left + at as f64 * step, y.round())
    }

    fn klondike(&mut self) {
        let card = self.places.card;
        let bottom = self.places.size.height - 0.12 * card;
        let top = 0.21 * card;
        let upper = self.row(7, 0.135, top);
        let columns = self.row(7, 0.135, top + self.high + 0.25 * card);
        let stock_is_over = self.pile(Pile::Stock).is_none_or(|(_, numbers)| numbers.is_empty());
        let turns = self.pile(Pile::Waste).is_some_and(|(_, numbers)| !numbers.is_empty());
        let mark = if stock_is_over && turns { Mark::Turn } else { Mark::Nothing };
        self.stack(Pile::Stock, upper(0), mark);
        let fans = matches!(self.pile(Pile::Waste), Some((seen, _)) if seen.cards.len() > 2)
            || matches!(self.seen.choice, crate::rules::Choice::Klondike { draw, .. }
                if draw == crate::rules::Draw::Three);
        let fan = if fans { (FANNED * card).round() } else { 0.0 };
        self.lay(Pile::Waste, upper(1), Mark::Nothing, move |from_face, _| {
            Vector::new(if from_face { fan } else { 0.0 }, 0.0)
        });
        for (at, suit) in SUITS.into_iter().enumerate() {
            self.stack(Pile::Foundation(suit as u8), upper(3 + at), Mark::Suit(suit));
        }
        for at in 0..7 {
            self.column(Pile::Column(at), columns(at.into()), bottom);
        }
    }

    fn spider(&mut self) {
        let (card, size) = (self.places.card, self.places.size);
        let columns = self.row(10, 0.113, 0.3 * card);
        let low = (size.height - self.high - 0.13 * card).round();
        // The rows still to deal, ten cards each, lie fanned.
        let row = (0.132 * card).round();
        let left = columns(0).x;
        if let Some((_, numbers)) = self.pile(Pile::Stock) {
            let cards: Vec<Lying> = numbers
                .iter()
                .enumerate()
                .map(|(index, &number)| Lying {
                    spot: Spot { pile: Pile::Stock, count: (numbers.len() - index) as u8 },
                    number,
                    card: None,
                    corner: Point::new(left + row * (index / 10) as f64, low),
                    covered: false,
                    flat: index % 10 > 0,
                })
                .collect();
            self.places.cards.extend(cards);
            self.places.piles.push((Pile::Stock, Point::new(left, low), Mark::Nothing));
        }
        let right = columns(9).x;
        let runs = (0.3 * card).round();
        for at in 0..8 {
            let done = self.pile(Pile::Foundation(at)).is_some_and(|(_, all)| !all.is_empty());
            // An empty place shows for the first run alone.
            if done || at == 0 {
                let corner = Point::new(right - runs * f64::from(at), low);
                self.stack(Pile::Foundation(at), corner, Mark::Nothing);
            }
        }
        for at in 0..10 {
            self.column(Pile::Column(at), columns(at.into()), low - 0.1 * card);
        }
    }

    fn freecell(&mut self) {
        let card = self.places.card;
        let top = 0.19 * card;
        let upper = self.row(8, 0.35, top);
        let columns = self.row(8, 0.35, top + self.high + 0.31 * card);
        for at in 0..4 {
            self.stack(Pile::Cell(at), upper(at.into()), Mark::Nothing);
        }
        for (at, suit) in SUITS.into_iter().enumerate() {
            self.stack(Pile::Foundation(suit as u8), upper(4 + at), Mark::Suit(suit));
        }
        let bottom = self.places.size.height - 0.12 * card;
        for at in 0..8 {
            self.column(Pile::Column(at), columns(at.into()), bottom);
        }
    }

    /// The height a table of single places leaves free above it.
    fn above(&self, high: f64) -> f64 {
        ((self.places.size.height - high) / 2.0).max(0.1 * self.places.card)
    }

    fn tripeaks(&mut self) {
        let card = self.places.card;
        let step = (0.64 * card).round();
        let under = 0.3 * card;
        let top = self.above(3.0 * step + 2.0 * self.high + under);
        let row = self.row(10, 0.04, top);
        let across = row(1).x - row(0).x;
        for number in 0..28 {
            let (line, place) = say::row_and_place(Kind::TriPeaks, number);
            let (line, place) = (f64::from(line - 1), f64::from(place - 1));
            // Each line has `line + 1` cards of each of the three peaks.
            let of_peak = line + 1.0;
            let peak = if line < 3.0 { (place / of_peak).floor() } else { 0.0 };
            let within = place - peak * of_peak;
            let left = row(0).x + across * (3.0 * peak + (3.0 - line) / 2.0 + within);
            let corner = Point::new(left.round(), (top + line * step).round());
            self.stack(Pile::Column(number), corner, Mark::Nothing);
        }
        let low = (top + 3.0 * step + self.high + under).round();
        let pair = self.row(2, 0.35, low);
        self.stack(Pile::Stock, pair(0), Mark::Nothing);
        self.stack(Pile::Waste, pair(1), Mark::Nothing);
    }

    fn pyramid(&mut self) {
        let (card, size) = (self.places.card, self.places.size);
        let step = (0.52 * card).round();
        let high = 6.0 * step + self.high;
        let top = self.above(high);
        let last = self.row(7, 0.077, top);
        let across = last(1).x - last(0).x;
        // The stock and the turned card lie at the start of the last row, so
        // the pyramid stands to the other side of the middle where the room
        // is narrow.
        let aside = ((2.0 * 1.115 + 0.27) * card - last(0).x).max(0.0);
        for number in 0..28 {
            let (line, place) = say::row_and_place(Kind::Pyramid, number);
            let (line, place) = (f64::from(line - 1), f64::from(place - 1));
            let left = last(0).x + aside + across * ((6.0 - line) / 2.0 + place);
            let corner = Point::new(left.round(), (top + line * step).round());
            self.stack(Pile::Column(number), corner, Mark::Nothing);
        }
        let low = (top + high - self.high).round();
        let left = (0.27 * card).round();
        let at = |place: f64| Point::new(left + (place * 1.115 * card).round(), low);
        let turns = self.seen.passes_left != Some(0)
            && self.pile(Pile::Waste).is_some_and(|(_, numbers)| !numbers.is_empty());
        self.stack(Pile::Stock, at(0.0), if turns { Mark::Turn } else { Mark::Nothing });
        self.stack(Pile::Waste, at(1.0), Mark::Nothing);
        // What was taken away lies at the other end, above the last row.
        let corner = Point::new(size.width - left - card, (top + 0.1 * card).round());
        self.stack(Pile::Foundation(0), corner, Mark::Nothing);
    }
}
