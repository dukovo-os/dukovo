// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `choice(value, make)` and `choices(set, make)`: one choice out of
//! several, and several at once (sections 10.1 and 12 of the design).
//!
//! Both are value controls like [`toggle`](super::toggle): they show the
//! value they are given and keep none of their own. `make` is called once
//! with the value that shows, and the command it makes is kept; picking a
//! choice sends that command with the choice in its value field, and the
//! view that follows shows what the state holds.
//!
//! `choice` lists the variants of an enum argument ([`Choices`]), or the
//! values `.of(..)` gives for choices known only when the app runs, each
//! with the words `.label(..)` makes. Up to five choices it is a radio
//! group; with more it is a combo box that opens its list in a layer over
//! the window (`group` and `combo`). `.radio()`, `.segmented()` and
//! `.combo()` choose the look; a strip with too little room for its choices
//! side by side is a combo box (`fitting`). `choices` takes a set of an enum, kept as
//! a list in the order the enum declares its variants, and shows check
//! boxes, or toggle buttons in a strip with `.segmented()`.
//!
//! `.drawn(..)` is a radio group of items that the app draws, such as
//! pictures or colors to pick one of: each item's content is the app's,
//! which also marks the chosen one, and its `.label(..)` is the name the
//! screen reader says. A second press on one, or Enter, sends the command
//! that `.on_activate(..)` gives.
//!
//! `.listed()` is a radio group too: lines in a box, each with an icon, its
//! words and a word at the end, the chosen one on the selection (`listed`).
//!
//! A radio group and a segmented strip are each one stop of Tab's: the
//! arrows move within, and in a radio group they choose the item they
//! reach (`window_tree::focus`). When a control reads wrong, compare its
//! node of the accessibility tree with the tests of this module.

pub(crate) mod combo;
mod fitting;
mod group;
pub(crate) mod list;
mod listed;
#[cfg(all(test, feature = "testing"))]
mod tests;

use std::marker::PhantomData;
use std::rc::Rc;

use super::look::same_act;
use crate::access::Role;
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, IntoElement, Kind, MadeAt};
use crate::text::Text;
use crate::{Choices, CommandArg, log};
use combo::ComboKind;
use group::{GroupKind, ItemKind, Mark, Place, Shape};

/// The most choices a radio group is the default look for.
const RADIO_MOST: usize = 5;

/// One choice, as the control keeps it: what it reads as, and the command
/// that picks it.
#[derive(Clone)]
struct Pick {
    label: Text,
    act: Act,
}

impl Pick {
    fn new<G: Commands>(command: G, label: Text, route: crate::command::Route) -> Pick {
        Pick { label, act: Act::new(Rc::new(command), route) }
    }
}

/// A combo box of `picks`, each what it reads as and what picking it sends,
/// for the value whose command is `shown`.
pub(crate) fn combo_box<C>(
    shown: Act,
    picks: impl Iterator<Item = (Text, Act)>,
    chosen: Option<usize>,
) -> Element<C> {
    let picks = picks.map(|(label, act)| Pick { label, act }).collect();
    let kind = ComboKind { shown, picks, chosen };
    Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
}

/// Whether two lists of choices read and send the same.
fn same_picks(one: &[Pick], other: &[Pick]) -> bool {
    one.len() == other.len()
        && one
            .iter()
            .zip(other)
            .all(|(one, other)| one.label == other.label && same_act(&one.act, &other.act))
}

/// How a single choice shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Radio,
    RadioRow,
    Segmented,
    Combo,
    Drawn,
    Listed,
}

/// Where a choice's values and words come from: the variants of an enum
/// or what `.of(..)` and `.label(..)` give.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`choice(..)` cannot list the choices of `{V}` yet",
    label = "this has no words for its choices",
    note = "`#[derive(CommandArg)]` on an enum gives it its choices; for values known when the \
            app runs, follow `.of(..)` with `.label(..)`"
)]
pub trait Source<V> {
    /// Each choice with its words, in the order a person sees them.
    fn entries(&self) -> Vec<(V, Text)>;
}

/// The variants of an enum argument, as the derive lists them.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Variants;

impl<V: Choices> Source<V> for Variants {
    fn entries(&self) -> Vec<(V, Text)> {
        V::all().iter().map(|variant| (variant.clone(), variant.label())).collect()
    }
}

/// Values given with `.of(..)`, which still need `.label(..)`.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Given<V>(Vec<V>);

/// Values given with `.of(..)` and the words `.label(..)` makes for each.
#[doc(hidden)]
pub struct Labeled<'a, V> {
    values: Vec<V>,
    label: Box<dyn Fn(&V) -> Text + 'a>,
}

impl<V: Clone> Source<V> for Labeled<'_, V> {
    fn entries(&self) -> Vec<(V, Text)> {
        self.values.iter().map(|value| (value.clone(), (self.label)(value))).collect()
    }
}

/// Values of an enum given with `.of(..)` read as the enum names them.
impl<V: Choices> Source<V> for Given<V> {
    fn entries(&self) -> Vec<(V, Text)> {
        self.0.iter().map(|value| (value.clone(), value.label())).collect()
    }
}

/// A choice, as `choice(value, make)` makes it.
pub struct Choice<'a, C, G, V, S = Variants> {
    value: V,
    command: G,
    make: Box<dyn Fn(V) -> G + 'a>,
    source: S,
    look: Option<Look>,
    /// Where the app's code made it.
    made: MadeAt,
    draw: Option<Draw<'a, C, V>>,
    describe: Option<Describe<'a, V>>,
    activate: Option<Activation<'a, V>>,
    icon: Option<Icon<'a, V>>,
    trailing: Option<Describe<'a, V>>,
    _commands: PhantomData<fn() -> C>,
}

/// Makes the content of the item of a value.
type Draw<'a, C, V> = Box<dyn Fn(&V) -> Element<C> + 'a>;

/// Names the icon of a value's line.
type Icon<'a, V> = Box<dyn Fn(&V) -> &'static str + 'a>;

/// Says what the drawn item of a value shows, or what is at the end of its
/// line.
type Describe<'a, V> = Box<dyn Fn(&V) -> Text + 'a>;

/// Makes the command that a second press on the item of a value sends.
type Activation<'a, V> = Box<dyn Fn(V) -> Act + 'a>;

/// Shows one choice out of the variants of the enum `V`, or out of the values `.of(..)` gives. It
/// shows `value`, and a change sends the command `make` gives for it.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn choice<'a, C, G, V>(value: V, make: impl Fn(V) -> G + 'a) -> Choice<'a, C, G, V, Variants>
where
    G: Commands + SetsValue<V>,
    V: CommandArg,
{
    let command = make(value.clone());
    debug_assert!(
        command == command.clone().with_value(value.clone()),
        "the `make` of the choice for {command:?} does more than place its argument in the \
         command's value field: it must make the same command for every value"
    );
    Choice {
        value,
        command,
        make: Box::new(make),
        source: Variants,
        look: None,
        made: MadeAt::here(),
        draw: None,
        describe: None,
        activate: None,
        icon: None,
        trailing: None,
        _commands: PhantomData,
    }
}

impl<'a, C, G, V> Choice<'a, C, G, V, Variants> {
    /// Offers `values`, which are known only when the app runs, in place of
    /// the variants of an enum. Values of an enum keep its words; others
    /// need `.label(..)`, which also gives an enum's other words.
    #[must_use]
    pub fn of(self, values: impl IntoIterator<Item = V>) -> Choice<'a, C, G, V, Given<V>> {
        self.with_source(Given(values.into_iter().collect()))
    }
}

impl<'a, C, G, V> Choice<'a, C, G, V, Given<V>> {
    /// Reads each of the values `.of(..)` gave as `label` makes it: a
    /// name an app's `Names` gives, or a message of its own.
    #[must_use]
    pub fn label(self, label: impl Fn(&V) -> Text + 'a) -> Choice<'a, C, G, V, Labeled<'a, V>> {
        let Given(values) = self.source;
        Choice {
            value: self.value,
            command: self.command,
            make: self.make,
            source: Labeled { values, label: Box::new(label) },
            look: self.look,
            made: self.made,
            draw: self.draw,
            describe: self.describe,
            activate: self.activate,
            icon: self.icon,
            trailing: self.trailing,
            _commands: PhantomData,
        }
    }
}

impl<'a, C, G, V, S> Choice<'a, C, G, V, S> {
    fn with_source<T>(self, source: T) -> Choice<'a, C, G, V, T> {
        Choice {
            value: self.value,
            command: self.command,
            make: self.make,
            source,
            look: self.look,
            made: self.made,
            draw: self.draw,
            describe: self.describe,
            activate: self.activate,
            icon: self.icon,
            trailing: self.trailing,
            _commands: PhantomData,
        }
    }

    /// Shows the choices as items side by side, wrapped into rows, each with
    /// the element `draw` gives for its value as all it shows: a picture, or
    /// a color. The items are one radio group, so `draw` marks the chosen
    /// one: a picture with `.border(Border::Chosen)`, a row of words with
    /// `.ground(Ground::Chosen)`. The screen reader says each by its words
    /// and reads nothing of the element. Those in a row are equally high,
    /// and `.spacing(..)` says how far apart they are.
    #[must_use]
    pub fn drawn(mut self, draw: impl Fn(&V) -> Element<C> + 'a) -> Choice<'a, C, G, V, S> {
        self.draw = Some(Box::new(draw));
        self.look = Some(Look::Drawn);
        self
    }

    /// What the item of a value drawn by `.drawn(..)` shows beyond its
    /// name, such as the words on it ("Won 23 of 41"), for the screen
    /// reader, which reads nothing of the drawing. An empty text says that
    /// the name tells all, as for a swatch of a named color.
    /// [`check_accessibility`](crate::testing::TestApp::check_accessibility)
    /// fails for a drawn item that nothing describes.
    #[must_use]
    pub fn describe(mut self, describe: impl Fn(&V) -> Text + 'a) -> Choice<'a, C, G, V, S> {
        self.describe = Some(Box::new(describe));
        self
    }

    /// The command that Enter, a double-click and a double tap send for an
    /// item drawn by `.drawn(..)`, as `.on_activate` of a list does for a
    /// row: `.on_activate(AppCommand::PlayLevel)` plays the level whose card
    /// the person pressed twice. The first press chooses the item, and so do
    /// the arrows and Space. The screen reader's press on the item that is
    /// chosen sends it too.
    #[must_use]
    pub fn on_activate<A: Commands>(mut self, make: impl Fn(V) -> A + 'a) -> Choice<'a, C, G, V, S>
    where
        C: Uses<A>,
    {
        let route = C::route();
        self.activate = Some(Box::new(move |value| Act::new(Rc::new(make(value)), route)));
        self
    }

    /// Shows radio buttons, one under the other.
    #[must_use]
    pub fn radio(mut self) -> Choice<'a, C, G, V, S> {
        self.look = Some(Look::Radio);
        self
    }

    /// Shows radio buttons side by side, for a few short words. Those that
    /// do not fit go on in rows under them.
    #[must_use]
    pub fn radio_row(mut self) -> Choice<'a, C, G, V, S> {
        self.look = Some(Look::RadioRow);
        self
    }

    /// Shows the choices as buttons side by side in one strip, the chosen
    /// one pressed, or a combo box where its room is too narrow for the
    /// strip. A part is as wide as its words with 12 pixels at each side,
    /// and 75 pixels at least (`control-size.button-width`), so a strip of
    /// four needs about 300 pixels.
    #[must_use]
    pub fn segmented(mut self) -> Choice<'a, C, G, V, S> {
        self.look = Some(Look::Segmented);
        self
    }

    /// Shows the choices as lines in a box, the chosen one on the selection,
    /// as a page does that shows on one side what the other side is about.
    /// Each has its words, an `.icon(..)` before them and a word at its end
    /// with `.trailing(..)`. The box is as wide as its room, and `.height(..)`
    /// makes it reach further than its lines. It is one radio group: the
    /// arrows choose.
    #[must_use]
    pub fn listed(mut self) -> Choice<'a, C, G, V, S> {
        self.look = Some(Look::Listed);
        self
    }

    /// The icon of the system's set before the words of each value's line,
    /// for a choice that is `.listed()`.
    #[must_use]
    pub fn icon(mut self, icon: impl Fn(&V) -> &'static str + 'a) -> Choice<'a, C, G, V, S> {
        self.icon = Some(Box::new(icon));
        self
    }

    /// The few words at the end of each value's line, for a choice that is
    /// `.listed()`: how many there are of it ("6 apps"). The screen reader
    /// says them after the line's words.
    #[must_use]
    pub fn trailing(mut self, trailing: impl Fn(&V) -> Text + 'a) -> Choice<'a, C, G, V, S> {
        self.trailing = Some(Box::new(trailing));
        self
    }

    /// Shows the chosen one in a box that opens the list of the choices.
    #[must_use]
    pub fn combo(mut self) -> Choice<'a, C, G, V, S> {
        self.look = Some(Look::Combo);
        self
    }
}

impl<C, G, V, S> IntoElement<C> for Choice<'_, C, G, V, S>
where
    C: Uses<G>,
    G: Commands + SetsValue<V>,
    V: CommandArg,
    S: Source<V>,
{
    fn into_element(self) -> Element<C> {
        let (route, made) = (C::route(), self.made);
        let entries = self.source.entries();
        let chosen = entries.iter().position(|(value, _)| *value == self.value);
        let trailing: Vec<Option<Text>> =
            entries.iter().map(|(value, _)| self.trailing.as_ref().map(|say| say(value))).collect();
        let contents: Vec<Element<C>> = match (&self.draw, self.look) {
            (_, Some(Look::Listed)) => entries
                .iter()
                .zip(&trailing)
                .map(|((value, label), trailing)| {
                    let icon = self.icon.as_ref().map(|icon| icon(value));
                    listed::content(icon, label.clone(), trailing.clone())
                })
                .collect(),
            (Some(draw), _) => entries.iter().map(|(value, _)| draw(value)).collect(),
            (None, _) => Vec::new(),
        };
        let descriptions: Vec<Option<Text>> = match &self.describe {
            Some(describe) => entries.iter().map(|(value, _)| Some(describe(value))).collect(),
            None => trailing,
        };
        let mut activations = match &self.activate {
            Some(make) => entries.iter().map(|(value, _)| Some(make(value.clone()))).collect(),
            None => Vec::new(),
        }
        .into_iter();
        let picks: Vec<Pick> = entries
            .into_iter()
            .map(|(value, label)| {
                let command = self.command.clone().with_value(value.clone());
                debug_assert!(
                    command == (self.make)(value.clone()),
                    "the `make` of the choice for {:?} does more than place its argument in the \
                     command's value field: it must make the same command for every value",
                    self.command
                );
                Pick::new(command, label, route)
            })
            .collect();
        let shown = Act::new(Rc::new(self.command), route);
        let of_drawn =
            [("describe", self.describe.is_some()), ("on_activate", self.activate.is_some())];
        let misplaced = of_drawn.iter().find(|(_, is_given)| *is_given);
        if let Some((method, _)) = misplaced.filter(|_| self.look != Some(Look::Drawn)) {
            log::bug(format_args!(
                "`.{method}` is for a choice whose items `.drawn` shows, and {} shows words",
                shown.command.id()
            ));
        }
        let of_listed = [("icon", self.icon.is_some()), ("trailing", self.trailing.is_some())];
        let misplaced = of_listed.iter().find(|(_, is_given)| *is_given);
        if let Some((method, _)) = misplaced.filter(|_| self.look != Some(Look::Listed)) {
            log::bug(format_args!(
                "`.{method}` is for the lines of a choice that is `.listed()`, and {} is not",
                shown.command.id()
            ));
        }
        let look =
            self.look.unwrap_or(if picks.len() <= RADIO_MOST { Look::Radio } else { Look::Combo });
        match look {
            Look::Combo => {
                let kind = ComboKind { shown, picks: picks.into(), chosen };
                Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(made)
            }
            Look::Radio | Look::RadioRow | Look::Segmented | Look::Drawn | Look::Listed => {
                let (shape, mark) = match look {
                    Look::Segmented => (Shape::Strip, Mark::Segment),
                    Look::Drawn => (Shape::Flow, Mark::Drawn),
                    Look::Listed => (Shape::Lines, Mark::Line),
                    Look::RadioRow => (Shape::Row, Mark::Radio),
                    _ => (Shape::Column, Mark::Radio),
                };
                let combo = (look == Look::Segmented).then(|| ComboKind {
                    shown: shown.clone(),
                    picks: picks.as_slice().into(),
                    chosen,
                });
                let mut contents = contents.into_iter();
                let mut descriptions = descriptions.into_iter();
                let count = picks.len();
                let items = picks
                    .into_iter()
                    .enumerate()
                    .map(|(index, pick)| {
                        let item = ItemKind {
                            mark,
                            role: Role::RadioButton,
                            label: pick.label,
                            act: pick.act,
                            gate: shown.clone(),
                            on: chosen == Some(index),
                            place: Place::of(index, count),
                            description: descriptions.next().flatten(),
                            activation: activations.next().flatten(),
                        };
                        let content = contents.next().into_iter().collect();
                        Element::new(Kind::Widget(Rc::new(item)), content, false)
                    })
                    .collect();
                let raised = chosen.into_iter().collect();
                let group = GroupKind::of_choice(shown, shape, raised);
                let group = Element::new(Kind::Widget(Rc::new(group)), items, false).made(made);
                let group = match shape {
                    Shape::Row | Shape::Flow => group.modified(|m| m.reflows = true),
                    Shape::Column | Shape::Strip | Shape::Lines => group,
                };
                match combo {
                    Some(combo) => fitting::fitting(group, combo).made(made),
                    None => group,
                }
            }
        }
    }
}

/// Several choices at once out of the variants of the enum `V`, as
/// `choices(set, make)` makes them.
pub struct Several<'a, C, G, V> {
    set: Vec<V>,
    command: G,
    make: Box<dyn Fn(Vec<V>) -> G + 'a>,
    segmented: bool,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// Shows a check box for each variant of the enum `V`, with those of `set` checked. A change sends
/// the command `make` gives for the new set. The set is a list in the order the enum declares its
/// variants.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn choices<'a, C, G, V>(set: Vec<V>, make: impl Fn(Vec<V>) -> G + 'a) -> Several<'a, C, G, V>
where
    G: Commands + SetsValue<Vec<V>>,
    V: Choices,
{
    let command = make(set.clone());
    debug_assert!(
        command == command.clone().with_value(set.clone()),
        "the `make` of the choices for {command:?} does more than place its argument in the \
         command's value field: it must make the same command for every set"
    );
    let make = Box::new(make);
    let made = MadeAt::here();
    Several { set, command, make, segmented: false, made, _commands: PhantomData }
}

impl<C, G, V> Several<'_, C, G, V> {
    /// Shows toggle buttons side by side in one strip, in place of check
    /// boxes.
    #[must_use]
    pub fn segmented(mut self) -> Self {
        self.segmented = true;
        self
    }
}

impl<C, G, V> IntoElement<C> for Several<'_, C, G, V>
where
    C: Uses<G>,
    G: Commands + SetsValue<Vec<V>>,
    V: Choices,
{
    fn into_element(self) -> Element<C> {
        let route = C::route();
        let variants = V::all();
        let count = variants.len();
        let shown = Act::new(Rc::new(self.command.clone()), route);
        let items = variants
            .iter()
            .enumerate()
            .map(|(index, variant)| {
                let on = self.set.contains(variant);
                // The set after the change, in the enum's own order.
                let changed: Vec<V> = variants
                    .iter()
                    .filter(|other| (*other == variant) != self.set.contains(other))
                    .cloned()
                    .collect();
                let command = self.command.clone().with_value(changed.clone());
                debug_assert!(
                    command == (self.make)(changed),
                    "the `make` of the choices for {:?} does more than place its argument in the \
                     command's value field: it must make the same command for every set",
                    self.command
                );
                let (mark, role) = if self.segmented {
                    (Mark::Segment, Role::ToggleButton)
                } else {
                    (Mark::Check, Role::CheckBox)
                };
                let item = ItemKind {
                    mark,
                    role,
                    label: variant.label(),
                    act: Act::new(Rc::new(command), route),
                    gate: shown.clone(),
                    on,
                    place: Place::of(index, count),
                    description: None,
                    activation: None,
                };
                Element::new(Kind::Widget(Rc::new(item)), Vec::new(), false)
            })
            .collect();
        let shape = if self.segmented { Shape::Strip } else { Shape::Column };
        let raised = (0..count).filter(|&index| self.set.contains(&variants[index])).collect();
        let group = GroupKind::of_set(shown, shape, raised);
        Element::new(Kind::Widget(Rc::new(group)), items, false).made(self.made)
    }
}
