// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The table: the cloth, an element for each card, what is held, and over
//! all of it a pane that shows rings and takes the pointer and the keys.
//!
//! A card's element has the card's number for its key, so DukUI moves it
//! from one place to the next by itself, and has those that are held follow
//! the pointer. The pane over the cards knows from [`Places`] what is under
//! the pointer, and a screen reader finds a node there for each card in
//! sight.

pub(super) mod places;
mod show;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use dukui::access::{Role, State};
use dukui::layout::{Children, Constraints, Layout, RoundedRect, Vector};
use dukui::prelude::*;
use dukui::render::{Shadow, StrokeStyle};
use dukui::style::Elevation;
use dukui::widget::PointerButton;
use dukui::{Canvas, CanvasCx, CanvasNode, Pan};

use self::places::{Lying, Places, Spot};
use super::played::{Dealt, Hand, Played, With};
use super::window::{AppCommand, Suits, Way};
use crate::draw::{self, Deck, Dress, Look, MARGIN, Side, card_height, card_shape};
use crate::preferences::Cloth;
use crate::rules::{Kind, Move, Pile, Seen};
use crate::say;

/// The time between two cards of a deal.
const AFTER: Duration = Duration::from_millis(20);
/// The room round held cards for their shadow.
const LIFTED: f64 = 36.0;
/// Where cards the keyboard holds hover over their pile.
const HOVERS: Vector = Vector::new(7.0, -9.0);

/// Lays each child where its [`Rect`] says. A table has no side at which it
/// begins to read, so it is the same in every language.
struct Board(Size);

impl Layout for Board {
    fn size(&self, room: Constraints, _: &mut Children<'_>) -> Size {
        room.fit(self.0)
    }

    fn place(&self, _: Rect, children: &mut Children<'_>) {
        for index in 0..children.len() {
            let Some(&place) = children.data::<Rect>(index) else { continue };
            children.measure(index, Constraints::tight(place.size));
            children.place(index, place.origin, place.size);
        }
    }

    fn mirrors(&self) -> bool {
        false
    }
}

/// The table of the game that is played, in a room of `size`.
pub(super) fn table(window: &Suits, played: &Played, size: Size) -> Element<AppCommand> {
    let preferences = window.preferences.get();
    let kind = played.seen.choice.kind();
    let places = Rc::new(Places::of(&played.seen, &played.numbers, size, &played.above));
    let calm = preferences.is_calm();
    let look = LookOf { four: preferences.four_colors, back: preferences.back };
    let shown = Shown { places: &places, look, calm: calm || window.resizes(size) };

    let mut children = vec![
        ground(&places, preferences.cloth(kind))
            .layout_data(Rect::new(Point::default(), size))
            .key("cloth"),
    ];
    let held = played.hand.as_ref();
    let by = held.map(|hand| shift(&places, hand)).unwrap_or_default();
    if let Some(rect) = held.and_then(|hand| places.rect(hand.spot)) {
        let rect = Rect::new(rect.origin + by, rect.size);
        children.push(shadow(rect, places.card, shown.motion()));
    }
    let show = played.show.map(|step| show::Show::new(size, places.card, step));
    let mut cards: Vec<&Lying> = places.cards.iter().collect();
    if played.dealt.is_some() {
        in_rows(&mut cards);
    }
    let last = cards.last().map(|lying| lying.number);
    for lying in cards {
        let is_held = held.is_some_and(|hand| {
            lying.spot.pile == hand.spot.pile && lying.spot.count <= hand.spot.count
        });
        let (corner, turned) = match &show {
            Some(show) => show.place(lying),
            None if is_held => (lying.corner + by, 0.0),
            None if played.dealt == Some(Dealt::Stacked) => (places.dealt_from(lying), 0.0),
            None => (lying.corner, 0.0),
        };
        let card = shown.card(lying, corner, turned).lifted(is_held);
        let ends = played.dealt.is_some() && last == Some(lying.number);
        children.push(if ends { card.on_settled(AppCommand::Lies) } else { card });
    }
    let ringed: Vec<Pile> = match (held, played.shows) {
        (Some(hand), _) => hand.drops.clone(),
        (None, Some(spot)) => played.game.history.table().drops(spot.pile, spot.count),
        (None, None) => Vec::new(),
    };
    if let Some(hand) = held {
        children.extend(hand.drops.iter().filter_map(|&pile| {
            let takes = Element::empty().landing(pile);
            Some(takes.layout_data(places.landing(pile)?).key(("takes", pile)))
        }));
    }
    let rings = Rings {
        takes: ringed.iter().filter_map(|&pile| places.whole(pile)).collect(),
        over: held.and_then(|hand| places.whole(hand.over?)),
        hint: played.hint.map(|mv| hint_of(&places, mv)).unwrap_or_default(),
        corner: places.card * 0.075,
    };
    let whole = Rect::new(Point::default(), size);
    children.push(rings.show().layout_data(whole).key("rings"));
    children.push(pane(window, played, &places).layout_data(whole).key("pane"));
    let board = dukui::layout::layout(Board(size), children);
    if played.dealt.is_some() { board.stagger(AFTER) } else { board }
}

/// Puts the cards that are dealt after the stock's, a row after the other and
/// the lowest first, as a hand deals them.
fn in_rows(cards: &mut [&Lying]) {
    let mut deepest: HashMap<Pile, u8> = HashMap::new();
    for lying in cards.iter() {
        let most = deepest.entry(lying.spot.pile).or_default();
        *most = lying.spot.count.max(*most);
    }
    cards.sort_by_key(|lying| {
        let Spot { pile, count } = lying.spot;
        (pile != Pile::Stock, deepest[&pile] - count, pile)
    });
}

/// How the cards look, apart from the window's scheme.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LookOf {
    four: bool,
    back: crate::preferences::Back,
}

/// What each card's element is made with.
struct Shown<'a> {
    places: &'a Places,
    look: LookOf,
    /// Whether every card is at once where it belongs.
    calm: bool,
}

impl Shown<'_> {
    fn motion(&self) -> Motion {
        if self.calm { Motion::None } else { Motion::Medium }
    }

    /// The element of `lying`, whose corner is at `corner`, turned by
    /// `turned` degrees.
    fn card(&self, lying: &Lying, corner: Point, turned: f64) -> Element<AppCommand> {
        let LookOf { four, back } = self.look;
        let width = self.places.card;
        let side = lying.card.map_or(Side::Back, Side::of);
        // A back says by itself that the card is of no use now.
        let covered = lying.covered && lying.card.is_some();
        let flat = lying.flat;
        let card: Canvas<AppCommand> = canvas(move |painter, cx| {
            let look = Look::of(cx.scheme());
            let deck = Deck::of(Dress { look, four, back }, width, cx.scale());
            let at = Point::new(MARGIN, MARGIN);
            deck.draw(painter, cx, side, at, !flat);
            if covered {
                let shade = Color::rgb8(8, 20, 18).with_alpha(0.24);
                painter.fill(&card_shape(at, width), shade);
            }
        });
        let room = Size::new(width + 2.0 * MARGIN, card_height(width) + 2.0 * MARGIN);
        let place = Rect::new(Point::new(corner.x - MARGIN, corner.y - MARGIN), room);
        card.redraw_when(&(side, width as u32, covered, flat, four, back))
            .rotate(turned)
            .animate(self.motion())
            // A card draws its own small shadow, and one lies under all that
            // are held.
            .shadow(Elevation::Flat)
            .layout_data(place)
            .key(("card", lying.number))
    }
}

/// The cloth and the empty places on it.
fn ground(places: &Rc<Places>, on: Cloth) -> Canvas<AppCommand> {
    // A place of the peaks or the pyramid is gone with its card.
    let is_gone = |pile| matches!(pile, Pile::Column(_)) && places.has_single_places();
    let piles = places.piles.iter().filter(|(pile, ..)| !is_gone(*pile));
    let empty: Vec<_> = piles.copied().collect();
    let (size, width) = (places.size, places.card);
    let key = (empty.iter().map(|&(pile, at, mark)| (pile, at, mark)).collect::<Vec<_>>(), on);
    canvas(move |painter, cx| {
        let look = Look::of(cx.scheme());
        draw::cloth(painter, size, on, look);
        for &(_, at, mark) in &empty {
            draw::empty_place(painter, at, width, mark, look);
        }
    })
    .redraw_when(&(key, width as u32))
}

/// How far the cards in the hand are from where they lay: nothing with the
/// pointer, which DukUI has them follow.
fn shift(places: &Places, hand: &Hand) -> Vector {
    if hand.with == With::Pointer {
        return Vector::default();
    }
    let from = places.rect(hand.spot).map(|rect| rect.origin);
    let over = hand.over.and_then(|pile| {
        let top = places.rect(Spot { pile, count: 1 })?;
        Some(top.origin)
    });
    match (from, over) {
        (Some(from), Some(over)) => over - from + HOVERS,
        _ => HOVERS,
    }
}

/// The one shadow under all the held cards, which cover `rect`.
fn shadow(rect: Rect, width: f64, motion: Motion) -> Element<AppCommand> {
    let size = rect.size;
    let shadow: Canvas<AppCommand> = canvas(move |painter, cx| {
        if cx.high_contrast() {
            return;
        }
        let held = Rect::new(Point::new(LIFTED, LIFTED), size);
        let shadow =
            Shadow::new(Vector::new(0.0, 12.0), 20.0, Color::rgb8(0, 0, 0).with_alpha(0.45));
        painter.shadow(&RoundedRect::new(held, width * 0.075), &shadow);
    });
    shadow
        .redraw_when(&(size.width as u32, size.height as u32))
        .lifted(true)
        .shadow(Elevation::Flat)
        .animate(motion)
        .layout_data(rect.outset(LIFTED))
        .key("shadow")
}

/// The cards and the place a hint is about.
fn hint_of(places: &Places, mv: Move) -> Vec<Rect> {
    let whole = |pile| places.whole(pile);
    let top = |pile| places.rect(Spot { pile, count: 1 });
    match mv {
        Move::Stock => vec![whole(Pile::Stock)],
        Move::Pair { a, b } => vec![top(a), top(b)],
        Move::Carry { from, to, count } => {
            vec![places.rect(Spot { pile: from, count }), whole(to)]
        }
    }
    .into_iter()
    .flatten()
    .collect()
}

/// The rings over the cards.
#[derive(Clone, Debug, PartialEq)]
struct Rings {
    /// The piles that take what is held.
    takes: Vec<Rect>,
    /// The one of them it is over.
    over: Option<Rect>,
    /// What the hint is about.
    hint: Vec<Rect>,
    /// The corners of a card.
    corner: f64,
}

impl Rings {
    fn show(self) -> Canvas<AppCommand> {
        let key = self.clone();
        canvas(move |painter, cx| {
            for &rect in self.takes.iter().chain(&self.hint) {
                ring(painter, cx, rect, self.corner, 2.8);
            }
            if let Some(over) = self.over {
                ring(painter, cx, over, self.corner, 4.0);
            }
        })
        .redraw_when(&key)
    }
}

/// Draws the amber ring, `wide` wide, round the cards that cover `rect` and
/// have this `corner`.
fn ring(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, rect: Rect, corner: f64, wide: f64) {
    let around = RoundedRect::new(rect.outset(2.5), corner + 2.0);
    painter.stroke(&around, Color::rgb8(26, 14, 0), &StrokeStyle::new(wide + 2.2));
    painter.stroke(&around, cx.color(Token::Highlight), &StrokeStyle::new(wide));
}

/// The pane over the cards: it takes the pointer and the keys, shows where
/// the keyboard is and which card the open menu is about, and tells a screen
/// reader what lies under it.
fn pane(window: &Suits, played: &Played, places: &Rc<Places>) -> Element<AppCommand> {
    let cursor = played.cursor.filter(|_| played.by_keys && played.hand.is_none());
    let ring = cursor.and_then(|spot| places.rect(spot));
    let corner = places.card * 0.075;
    let nodes = nodes(played, places);
    let (at, lies) = (window.spot(), Rc::clone(places));
    let pane = canvas(move |painter: &mut Painter<'_>, cx| {
        if cx.menu_is_open() {
            let of_menu = cx.menu_press().map_or(at, |press| lies.under(press));
            if let Some(rect) = of_menu.and_then(|spot| lies.rect(spot)) {
                self::ring(painter, cx, rect, corner, 2.8);
            }
        } else if let Some(ring) = ring {
            cx.focus_ring(painter, &RoundedRect::new(ring, corner));
        }
    })
    .redraw_when(&ring)
    .describe(said_of_table(&played.seen))
    .accessible(nodes)
    .on_pointer(pointer(played, Rc::clone(places)))
    .on_key(keys(played, Rc::clone(places)))
    .focusable();
    let takes = takes(played, Rc::clone(places));
    let lies = Rc::clone(places);
    let menu = move |window: &Suits, press: Option<Point>| {
        card_menu(press.map_or_else(|| window.spot(), |press| lies.under(press)))
    };
    pane.into_element().gesture(takes).id("table").context_menu(menu)
}

/// The menu of what lies at `spot`; that of the game alone on the cloth.
fn card_menu(spot: Option<Spot>) -> Menu<AppCommand> {
    let of_card = spot.map(|spot| {
        let named = Some(spot.into());
        vec![
            menu::item(AppCommand::SendOn(named)).keys("Enter"),
            menu::item(AppCommand::PickUp(named)).keys("Space"),
            menu::item(AppCommand::ShowWhere(named)),
            menu::separator(),
        ]
    });
    dukui::menu![
        t!("card-menu"),
        of_card,
        menu::item(AppCommand::Undo),
        menu::item(AppCommand::WayBack),
    ]
}

/// What the pointer does on the table, but for the cards it takes.
fn pointer(
    played: &Played,
    places: Rc<Places>,
) -> impl Fn(PointerEvent) -> Option<AppCommand> + 'static {
    let (pressed, hover) = (played.pressed, played.hover);
    move |event| match event.phase() {
        PointerPhase::Down if event.button().is_none_or(is_primary) => {
            Some(AppCommand::Press(places.under(event.position())))
        }
        PointerPhase::Move => {
            let under = places.under(event.position());
            (under != hover).then_some(AppCommand::Hover(under))
        }
        PointerPhase::Up if pressed.is_some() => Some(AppCommand::LetGo),
        _ => None,
    }
}

fn is_primary(button: PointerButton) -> bool {
    button == PointerButton::Primary
}

/// The pointer takes the cards that it pressed and lays them on another pile.
/// On one that doesn't take them it hears why.
fn takes(played: &Played, places: Rc<Places>) -> Pan<AppCommand> {
    let held = played.hand.as_ref().map(|hand| hand.spot);
    let missed = move |panned: &Panned| {
        let from = held?;
        let first = places.card_at(places.rect(from)?.origin + panned.by());
        let piles: Vec<Pile> = places.piles.iter().map(|&(pile, ..)| pile).collect();
        places.most_under(first, &piles).filter(|&pile| pile != from.pile)
    };
    pan().on_start(AppCommand::Lift).on_over(AppCommand::HeldOver).on_end(move |panned| {
        let to = panned.over().or_else(|| missed(&panned));
        AppCommand::PutDown(to.filter(|_| !panned.is_canceled()))
    })
}

/// What the keys do on the table: the arrows go from card to card, and with
/// cards in the hand from one pile that takes them to the next.
fn keys(
    played: &Played,
    places: Rc<Places>,
) -> impl Fn(dukui::widget::KeyEvent) -> Option<AppCommand> + 'static {
    let (cursor, hand, way_back) = (played.cursor, played.hand.clone(), played.way_back);
    move |event| {
        let way = match event.code() {
            KeyCode::ArrowUp | KeyCode::Numpad8 => Way::Up,
            KeyCode::ArrowDown | KeyCode::Numpad2 => Way::Down,
            KeyCode::ArrowLeft | KeyCode::Numpad4 => Way::Left,
            KeyCode::ArrowRight | KeyCode::Numpad6 => Way::Right,
            KeyCode::Home => return places.last(cursor, Way::Left.step()).map(AppCommand::Cursor),
            KeyCode::End => return places.last(cursor, Way::Right.step()).map(AppCommand::Cursor),
            KeyCode::Escape if hand.is_some() => return Some(AppCommand::PutBack),
            KeyCode::Escape if way_back => return Some(AppCommand::WayBack),
            _ => return None,
        };
        if way_back {
            return match way {
                Way::Left | Way::Down => Some(AppCommand::Undo),
                Way::Right | Way::Up => Some(AppCommand::Redo),
            };
        }
        if let Some(hand) = &hand {
            let at = hand.drops.iter().position(|&pile| Some(pile) == hand.over)?;
            let count = hand.drops.len();
            let next = match way {
                Way::Left | Way::Up => (at + count - 1) % count,
                Way::Right | Way::Down => (at + 1) % count,
            };
            return Some(AppCommand::Over(hand.drops[next]));
        }
        places.next(cursor, way.step()).map(AppCommand::Cursor)
    }
}

/// A node for each card in sight, for the face-down ones under them and for
/// each empty place, pile by pile.
fn nodes(played: &Played, places: &Places) -> Vec<CanvasNode<AppCommand>> {
    let kind = played.seen.choice.kind();
    let mut nodes = Vec::new();
    for lies in &played.seen.piles {
        let pile = lies.pile;
        let node = |spot: Spot, name: Text| {
            let rect = places.rect(spot)?;
            let mut states = Vec::new();
            if played.by_keys && played.cursor == Some(spot) {
                states.push(State::Focused);
            }
            if played.hand.as_ref().is_some_and(|hand| hand.spot == spot) {
                states.push(State::Selected);
            }
            let node = CanvasNode::new(rect, Role::Button).key((pile, spot.count)).name(name);
            Some(node.states(states).command(AppCommand::Choose(spot)))
        };
        if lies.cards.is_empty() && lies.hidden == 0 {
            if !(matches!(pile, Pile::Column(_)) && is_of_places(kind)) {
                nodes.extend(node(Spot { pile, count: 0 }, say::empty(pile, kind)));
            }
            continue;
        }
        let count = lies.cards.len();
        if lies.hidden > 0 {
            let spot = Spot { pile, count: (count + usize::from(lies.hidden)) as u8 };
            let spot = if pile == Pile::Stock { Spot { pile, count: 1 } } else { spot };
            nodes.extend(node(spot, say::face_down(lies, kind)));
        }
        // Of cards right on one another the top one alone is in sight.
        let stacked = matches!(pile, Pile::Foundation(_))
            || (pile == Pile::Waste && !is_fanned(places, pile));
        let first = if stacked { count - 1 } else { 0 };
        for at in first..count {
            let spot = Spot { pile, count: (count - at) as u8 };
            nodes.extend(node(spot, say::placed(lies, at, kind)));
        }
    }
    nodes
}

/// Whether each column of `kind` is a place for one card.
fn is_of_places(kind: Kind) -> bool {
    matches!(kind, Kind::TriPeaks | Kind::Pyramid)
}

fn is_fanned(places: &Places, pile: Pile) -> bool {
    places.cards.iter().any(|lying| lying.spot.pile == pile && lying.card.is_some() && !lying.flat)
        && places.rect(Spot { pile, count: 2 }).is_some_and(|rect| rect.size.width > places.card)
}

/// What the whole table is called.
fn said_of_table(seen: &Seen) -> Text {
    t!("table-of", game = super::words::choice(seen.choice))
}

/// What lies at `spot`, for a screen reader.
pub(super) fn said_of(seen: &Seen, spot: Spot) -> Text {
    let kind = seen.choice.kind();
    let Some(lies) = seen.pile(spot.pile) else { return say::empty(spot.pile, kind) };
    if spot.pile == Pile::Stock && lies.hidden > 0 {
        return say::face_down(lies, kind);
    }
    match lies.cards.len().checked_sub(spot.count.into()) {
        Some(at) if spot.count > 0 => say::placed(lies, at, kind),
        _ => say::empty(spot.pile, kind),
    }
}
