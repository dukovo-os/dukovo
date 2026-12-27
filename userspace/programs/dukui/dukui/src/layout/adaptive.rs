// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layout that changes with room (section 11.7 of the design):
//! `adaptive(method)` with a method for each size class, and
//! `responsive(method)`, whose method takes the room itself.
//!
//! Both are deferred views (`deferred.rs`): the room is known only at
//! layout, so the window host calls the component's method once the node
//! has a room, and again after a layout whose room another build needs.
//! `adaptive` builds again only when the room's class or the idiom is
//! another; `responsive` builds again whenever the room's size is another.
//! The methods are component methods, as a submenu's is, so the host can
//! call them with the component whose view holds the element.
//!
//! When a layout shows the wrong content for its room, compare the class
//! the host built for (`Ask::class`, in the host's log of a source that
//! never settles) with the room the node's widget remembers.

use std::any::Any;
use std::rc::Rc;

use crate::Component;
use crate::deferred::{Ask, DeferredKind, DeferredSource, Idiom, SizeClass};
use crate::element::{Element, IntoElement, Kind, Node};
use crate::layout::Size;

#[cfg(test)]
mod tests;

/// Says how much room a layout is given, which `responsive`'s method reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    size: Size,
}

impl Room {
    /// The room of `size` logical pixels.
    #[must_use]
    pub fn new(size: Size) -> Room {
        Room { size }
    }

    /// The room's size in logical pixels.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// The room's width in logical pixels.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.size.width
    }

    /// The room's height in logical pixels.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.size.height
    }

    /// The class of the room, which is a container's own and not its
    /// window's: a pane that is narrow inside a wide window is compact.
    #[must_use]
    pub fn class(&self) -> SizeClass {
        SizeClass::of(self.size.width)
    }
}

/// A component's method that makes the layout for one class.
type ForClass<C, T> = Rc<dyn Fn(&T) -> Element<C>>;

/// A component's method that makes the couch's layout for a room's class.
type ForCouch<C, T> = Rc<dyn Fn(&T, SizeClass) -> Element<C>>;

/// A component's method that makes the layout for a room.
type ForRoom<C, T> = Rc<dyn Fn(&T, Room) -> Element<C>>;

/// The layouts of an `adaptive` element, as [`adaptive`] and its methods
/// give them.
pub struct Adaptive<C, T> {
    compact: ForClass<C, T>,
    regular: Option<ForClass<C, T>>,
    expanded: Option<ForClass<C, T>>,
    couch: Option<ForCouch<C, T>>,
}

/// Shows the layout `compact` makes in a compact room. `.regular(..)`, `.expanded(..)` and
/// `.couch(..)` give the layouts of the wider classes; a class without a method uses the one of the
/// next smaller class. The method is called with the component whose view holds the element, only
/// for the class that shows.
pub fn adaptive<C, T>(compact: impl Fn(&T) -> Element<C> + 'static) -> Adaptive<C, T>
where
    T: Component<Command = C>,
{
    Adaptive { compact: Rc::new(compact), regular: None, expanded: None, couch: None }
}

impl<C, T> Adaptive<C, T>
where
    T: Component<Command = C>,
{
    /// The layout of a regular room, and of an expanded one that has none.
    #[must_use]
    pub fn regular(mut self, method: impl Fn(&T) -> Element<C> + 'static) -> Adaptive<C, T> {
        self.regular = Some(Rc::new(method));
        self
    }

    /// The layout of an expanded room.
    #[must_use]
    pub fn expanded(mut self, method: impl Fn(&T) -> Element<C> + 'static) -> Adaptive<C, T> {
        self.expanded = Some(Rc::new(method));
        self
    }

    /// The layout chosen over the others while the person uses the couch
    /// and the room is regular or wider. Its method takes the room's
    /// class, so one couch layout can still differ between a pane and the
    /// whole screen.
    #[must_use]
    pub fn couch(
        mut self,
        method: impl Fn(&T, SizeClass) -> Element<C> + 'static,
    ) -> Adaptive<C, T> {
        self.couch = Some(Rc::new(method));
        self
    }
}

impl<C, T> IntoElement<C> for Adaptive<C, T>
where
    C: 'static,
    T: Component<Command = C>,
{
    fn into_element(self) -> Element<C> {
        deferred(Rc::new(self))
    }
}

impl<C, T> DeferredSource for Adaptive<C, T>
where
    C: 'static,
    T: Component<Command = C>,
{
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any, ask: &Ask) -> Option<Rc<Node>> {
        let owner = owner.downcast_ref::<T>()?;
        if ask.idiom == Idiom::Couch
            && ask.class >= SizeClass::Regular
            && let Some(couch) = &self.couch
        {
            return Some(couch(owner, ask.class).node);
        }
        let method = if ask.class >= SizeClass::Expanded {
            self.expanded.as_ref().or(self.regular.as_ref())
        } else if ask.class >= SizeClass::Regular {
            self.regular.as_ref()
        } else {
            None
        };
        Some(method.unwrap_or(&self.compact)(owner).node)
    }

    fn rebuild(&self, used: &Ask, now: Size) -> bool {
        SizeClass::of(now.width) != used.class
    }
}

/// The layout `responsive` makes for each room.
struct Responsive<C, T> {
    method: ForRoom<C, T>,
}

/// Shows the layout `method` makes for the room the element has, and makes it again whenever the
/// room's size changes: the general form of [`adaptive`], for a layout that depends on the height,
/// or on a width between classes. On the first build, before the element has a room, the window's
/// size is the room.
///
/// It fills the room it is given, whatever its layout takes of it, in an
/// overlay too: a plate that lies over a part of a page and lets the rest be
/// seen is not wrapped in it, and the page asks for the room instead.
///
/// A page that scrolls has its `scroll` inside. Around this element, the
/// scroll bar would take from the room, so that where a page in two
/// columns fits and one in a single column is too tall, the bar and with
/// it the columns would come and go:
///
/// ```
/// use dukui::layout::Room;
/// use dukui::prelude::*;
///
/// /// A page of cards, one beside the other where there is room for two.
/// fn page<T, C>(cards: impl Fn(&T, usize) -> Element<C> + 'static) -> Element<C>
/// where
///     T: Component<Command = C>,
///     C: Commands,
/// {
///     responsive(move |page: &T, room: Room| {
///         let columns = if room.width() < 640.0 { 1 } else { 2 };
///         scroll(cards(page, columns)).into_element()
///     })
/// }
/// ```
#[track_caller]
pub fn responsive<C, T>(method: impl Fn(&T, Room) -> Element<C> + 'static) -> Element<C>
where
    C: 'static,
    T: Component<Command = C>,
{
    deferred(Rc::new(Responsive { method: Rc::new(method) }))
}

impl<C, T> DeferredSource for Responsive<C, T>
where
    C: 'static,
    T: Component<Command = C>,
{
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any, ask: &Ask) -> Option<Rc<Node>> {
        let owner = owner.downcast_ref::<T>()?;
        let size = ask.room.unwrap_or(ask.window);
        Some((self.method)(owner, Room::new(size)).node)
    }

    fn rebuild(&self, used: &Ask, now: Size) -> bool {
        used.room != Some(now)
    }
}

fn deferred<C: 'static>(source: Rc<dyn DeferredSource>) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(DeferredKind::new(source))), Vec::new(), false)
}

#[cfg(all(test, feature = "testing"))]
mod golden;
