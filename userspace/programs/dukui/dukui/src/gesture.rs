// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Gestures on elements (section 16.7 of the design): [`pan`], an element
//! taken by the pointer and moved, and [`long_press`], a finger that rests on
//! one.
//!
//! A pan says when it starts, what it is over and how it ends. It is not the
//! drag of `drag.rs`, which carries data from one place, window or program to
//! another, and shows a picture of it at the pointer. In a pan the person
//! has the element itself in the hand: those that say `.lifted(true)` go with
//! it, and fly to where the view has them once it ends. `host/pan.rs` follows
//! the pointer, and `window_tree/hand.rs` moves what is held.

use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

use dukui_render::motion::Coast;

use crate::command::{Commands, Uses};
use crate::element::{Act, Element};
use crate::key::ModelKey;
use crate::layout::{Point, Size, Vector};
use crate::window_tree::env::Direction;

/// A gesture for an element's `.gesture(..)`: [`pan`] or [`long_press`]. An
/// element can have one of each.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no gesture of an element whose commands are `{C}`",
    note = "an element's gestures are `pan()`, `long_press(command)` and `long_press_at(make)`",
    note = "`double_tap_at(..)` and `pen_gesture(..)` are a canvas's, for its `.on_gesture(..)`"
)]
pub trait Gesture<C>: sealed::GiveTo<C> {}

mod sealed {
    use crate::element::Element;

    pub trait GiveTo<C> {
        /// `element` with the gesture.
        fn give_to(self, element: Element<C>) -> Element<C>;
    }
}

pub(crate) use sealed::GiveTo;

/// How long what a hand threw coasts on, in seconds: its speed falls by e in
/// each such time.
const COASTS: f64 = 0.25;

/// What a [`pan`] did so far, which its `.on_move(..)` and its `.on_end(..)`
/// are given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Panned {
    pub(crate) by: Vector,
    pub(crate) velocity: Vector,
    pub(crate) over: Option<ModelKey>,
    pub(crate) canceled: bool,
    pub(crate) size: Size,
    pub(crate) direction: Direction,
}

impl Panned {
    /// How far the pointer is from where it pressed, in logical pixels.
    #[must_use]
    pub fn by(&self) -> Vector {
        self.by
    }

    /// How fast it moved last, in logical pixels a second: nothing where it
    /// rested before it let go.
    #[must_use]
    pub fn velocity(&self) -> Vector {
        self.velocity
    }

    /// How far from where it pressed it would come to rest if it coasted on
    /// from here at its [`velocity`](Panned::velocity), so that a quick flick
    /// is enough to turn a page or to throw a piece off the board:
    ///
    /// ```
    /// use dukui::Panned;
    ///
    /// /// How many pages a pan of a page turns: none, one, or one back.
    /// fn turned(panned: &Panned) -> i32 {
    ///     let share = panned.predicted().x / panned.size().width;
    ///     if share.abs() < 0.5 { 0 } else { -share.signum() as i32 }
    /// }
    /// ```
    #[must_use]
    pub fn predicted(&self) -> Vector {
        let coast = Coast::new(COASTS);
        let Vector { x, y } = self.velocity;
        self.by + Vector::new(coast.distance(x), coast.distance(y))
    }

    /// The size of the element that has the pan, in logical pixels.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// Which way the text in the element runs. The way of [`Panned::by`] is
    /// to the right in every language, so what goes on toward the end of a line
    /// goes to the left where this is [`Direction::RightToLeft`].
    #[must_use]
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// The key of the `.landing(..)` that the element covers most of: none
    /// over no landing, or over one with a key of another type, or where the
    /// pan was canceled.
    #[must_use]
    pub fn over<K: Clone + 'static>(&self) -> Option<K> {
        self.over.as_ref()?.downcast().cloned()
    }

    /// Whether the pan ended without the pointer letting go: Escape or a
    /// second button was pressed, the window lost the keyboard, or the
    /// element left the view. A pan let go right after a program that works
    /// with the app changed the view counts as canceled too. What it was about
    /// to do is not to happen.
    #[must_use]
    pub fn is_canceled(&self) -> bool {
        self.canceled
    }
}

type OfPanned = Rc<dyn Fn(Panned) -> Act>;
type OfLanding = Rc<dyn Fn(Option<&ModelKey>) -> Act>;

/// What an element's pan sends.
#[derive(Clone, Default)]
pub(crate) struct Panning {
    pub(crate) start: Option<Act>,
    pub(crate) moved: Option<OfPanned>,
    pub(crate) over: Option<OfLanding>,
    pub(crate) end: Option<OfPanned>,
}

/// Two are taken as the same: what they send is asked of the view that shows
/// when it is sent.
impl PartialEq for Panning {
    fn eq(&self, _: &Panning) -> bool {
        true
    }
}

impl fmt::Debug for Panning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Panning(..)")
    }
}

/// A gesture in which the person takes the element with the pointer and
/// moves it, for `.gesture(..)`: a card, a piece, a tile.
///
/// It starts once a press on the element has moved 4 logical pixels; until
/// then it is a click like any other. The elements that say `.lifted(true)`
/// go with the pointer, above all else in the window, for which no command is
/// sent and no view is built. So `.on_start(..)` notes what is in the hand,
/// and `.on_end(..)`, which is sent once however the pan ends, puts it down:
///
/// ```
/// use dukui::prelude::*;
/// # #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] struct Card(u8);
/// # #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] struct Pile(u8);
/// # #[derive(Commands)]
/// # enum TableCommand {
/// #     #[command(internal)] Lift(Card),
/// #     #[command(internal)] PutDown(Panned),
/// # }
/// # struct Table { held: Option<Card> }
/// # impl Table {
/// #     fn picture<C>(&self, _card: Card) -> Element<C> { Element::empty() }
/// #     fn takes(&self, _pile: Pile) -> bool { true }
///
/// fn card(&self, card: Card) -> Element<TableCommand> {
///     self.picture(card)
///         .gesture(pan().on_start(TableCommand::Lift(card)).on_end(TableCommand::PutDown))
///         .lifted(self.held == Some(card))
///         .transition_id(card)
/// }
///
/// // In `run`: `over` says on which pile the card is let go, if on any.
/// fn put_down(&mut self, panned: &Panned) {
///     if let (Some(card), Some(pile)) = (self.held.take(), panned.over::<Pile>()) {
///         if self.takes(pile) { self.play(card, pile) }
///     }
/// }
/// #     fn play(&mut self, _card: Card, _pile: Pile) {}
/// # }
/// ```
///
/// A card that goes nowhere flies back by itself, as it is lifted no more
/// and the view has it where it was.
///
/// Escape, a second button and another window that takes the keyboard end a
/// pan with [`Panned::is_canceled`]. A pan is a quick way for those who use a
/// pointer and never the only one: a click, the keys or a menu do the same.
#[must_use = "a pan is given to an element's `.gesture(..)`"]
pub struct Pan<C> {
    does: Panning,
    _commands: PhantomData<fn() -> C>,
}

/// The gesture in which the person takes the element and moves it ([`Pan`]).
pub fn pan<C>() -> Pan<C> {
    Pan { does: Panning::default(), _commands: PhantomData }
}

impl<C> Pan<C> {
    /// Sends `command` as the pan starts: the view it leaves says which
    /// elements are `.lifted(..)`.
    pub fn on_start<G: Commands>(mut self, command: G) -> Pan<C>
    where
        C: Uses<G>,
    {
        self.does.start = Some(Act::new(Rc::new(command), C::route()));
        self
    }

    /// Sends `make(panned)` for each move of the pointer, for what follows it
    /// other than by `.lifted(..)`, as a line drawn to it does. The view is
    /// built for each, so a pan that needs none has none.
    pub fn on_move<G: Commands>(mut self, make: impl Fn(Panned) -> G + 'static) -> Pan<C>
    where
        C: Uses<G>,
    {
        self.does.moved = Some(Rc::new(move |panned| Act::new(Rc::new(make(panned)), C::route())));
        self
    }

    /// Sends `make(key)` each time that another `.landing(key)` is under the
    /// element, and `make(None)` when none is any more: to mark the pile that
    /// a card would go to.
    pub fn on_over<K: Clone + 'static, G: Commands>(
        mut self,
        make: impl Fn(Option<K>) -> G + 'static,
    ) -> Pan<C>
    where
        C: Uses<G>,
    {
        self.does.over = Some(Rc::new(move |key| {
            let key = key.and_then(|key| key.downcast().cloned());
            Act::new(Rc::new(make(key)), C::route())
        }));
        self
    }

    /// Sends `make(panned)` once the pan is over: where the person let go,
    /// or that it was canceled. Only an app that closes the window itself
    /// hears of no end.
    pub fn on_end<G: Commands>(mut self, make: impl Fn(Panned) -> G + 'static) -> Pan<C>
    where
        C: Uses<G>,
    {
        self.does.end = Some(Rc::new(move |panned| Act::new(Rc::new(make(panned)), C::route())));
        self
    }
}

impl<C> Gesture<C> for Pan<C> {}

impl<C> GiveTo<C> for Pan<C> {
    fn give_to(self, element: Element<C>) -> Element<C> {
        element.modified(|modifiers| modifiers.pan = Some(Rc::new(self.does)))
    }
}

impl<C> fmt::Debug for Pan<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pan").finish_non_exhaustive()
    }
}

/// What a long press of an element sends, for the point where the finger is.
#[derive(Clone)]
pub(crate) struct LongPressed {
    pub(crate) make: Rc<dyn Fn(Point) -> Act>,
    /// The ID of the command, where it is one with a name that something else
    /// can send too.
    pub(crate) sends: Option<&'static str>,
}

/// Two are taken as the same, as two [`Panning`]s are.
impl PartialEq for LongPressed {
    fn eq(&self, _: &LongPressed) -> bool {
        true
    }
}

impl fmt::Debug for LongPressed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LongPressed(..)")
    }
}

/// A gesture in which a finger rests on the element for as long as opens a
/// context menu, for `.gesture(..)`. The person's settings say how long that
/// is.
///
/// While the finger rests, a ring round it fills, so the person sees that
/// something comes, and that they can still lift the finger for the tap it
/// would be. Once the ring is full the command is sent, and the lift does
/// nothing more:
///
/// ```
/// use dukui::prelude::*;
/// # #[derive(Commands)]
/// # enum BoardCommand {
/// #     /// Open
/// #     Open(u8),
/// #     /// Flag
/// #     Flag(u8),
/// # }
///
/// fn tile(at: u8) -> Element<BoardCommand> {
///     button(BoardCommand::Open(at))
///         .gesture(long_press(BoardCommand::Flag(at)))
///         .context_menu(context_menu![menu::item(BoardCommand::Flag(at))])
/// }
/// ```
///
/// It is touch's own, as a mouse has a second button, so what it does needs
/// another way: a key, a button or a menu does the same, as the menu here.
/// The screen reader offers `command` by its name. An element with a context
/// menu opens that for a press that rests, unless it, or one inside it, has a
/// long press.
#[must_use = "a long press is given to an element's `.gesture(..)`"]
pub struct LongPress<C> {
    pressed: LongPressed,
    /// What the screen reader offers for it.
    offers: Option<Act>,
    _commands: PhantomData<fn() -> C>,
}

/// The gesture in which a finger rests on the element ([`LongPress`]), which
/// sends `command`.
pub fn long_press<C: Uses<G>, G: Commands>(command: G) -> LongPress<C> {
    let act = Act::new(Rc::new(command), C::route());
    let offers = Some(act.clone()).filter(|act| !act.command.attributes().internal);
    let sends = offers.as_ref().map(|act| act.command.id());
    let pressed = LongPressed { make: Rc::new(move |_| act.clone()), sends };
    LongPress { pressed, offers, _commands: PhantomData }
}

/// As [`long_press`], and sends the command `make` gives for the point where
/// the finger rests, from the element's top-left corner in logical pixels.
pub fn long_press_at<C: Uses<G>, G: Commands>(make: impl Fn(Point) -> G + 'static) -> LongPress<C> {
    let make = move |at| Act::new(Rc::new(make(at)), C::route());
    let pressed = LongPressed { make: Rc::new(make), sends: None };
    LongPress { pressed, offers: None, _commands: PhantomData }
}

impl<C> Gesture<C> for LongPress<C> {}

impl<C> GiveTo<C> for LongPress<C> {
    fn give_to(self, element: Element<C>) -> Element<C> {
        let element =
            element.modified(|modifiers| modifiers.long_press = Some(Box::new(self.pressed)));
        match self.offers {
            Some(act) => element.offering(act),
            None => element,
        }
    }
}

impl<C> fmt::Debug for LongPress<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LongPress").finish_non_exhaustive()
    }
}
