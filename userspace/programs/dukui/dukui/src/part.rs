// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Parts: components inside components (section 8.5 of the design).
//!
//! A holder keeps each part in a `Part<T>` field and shows it with
//! `part!`. A part has an identity and a life of its own: it starts when
//! its holder's view first shows it, and ends when its `Part` is dropped.
//! The runtime reaches a part through its holder, with the function
//! `part!` gives it, so the holder owns its parts as plain fields. That is
//! no reading of them: only the app's own is noted, in what runs for a
//! chain ([`context::start_reads`]).

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use crate::Component;
use crate::command::AnyCommand;
use crate::component::AnyComponent;
use crate::context;
use crate::element::{Element, IntoElement, Kind, MadeAt};
use crate::ids::InstanceId;

/// A component held by another, with an identity: replacing it with a new
/// `Part` is a new life, so work the old one started never reaches the
/// new one. It derefs to the component, so the holder reads it like a
/// field and may set its plain data in its own `run`. A command that reads
/// a part, if only to look for one among several, has met what a client
/// changed there (section 8.4).
pub struct Part<T> {
    id: InstanceId,
    component: T,
}

impl<T: Component> Part<T> {
    /// `component`, as a part with an identity of its own.
    #[must_use]
    pub fn new(component: T) -> Part<T> {
        let id = InstanceId::new();
        // Commands sent to it before its first view wait for it.
        context::part_born(id);
        Part { id, component }
    }

    pub(crate) fn id(&self) -> InstanceId {
        self.id
    }
}

impl<T> Deref for Part<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // What the holder reads here may be what a client left in the part.
        context::note_part(self.id);
        &self.component
    }
}

impl<T> DerefMut for Part<T> {
    fn deref_mut(&mut self) -> &mut T {
        context::note_part(self.id);
        &mut self.component
    }
}

impl<T> Drop for Part<T> {
    fn drop(&mut self) {
        context::part_ended(self.id);
    }
}

impl<T: fmt::Debug> fmt::Debug for Part<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Part").field(&**self).finish()
    }
}

/// A part whose type the runtime does not know.
pub(crate) trait AnyPart {
    fn part_id(&self) -> InstanceId;
    fn component_mut(&mut self) -> &mut dyn AnyComponent;
}

impl<T: Component> AnyPart for Part<T> {
    fn part_id(&self) -> InstanceId {
        self.id
    }

    fn component_mut(&mut self) -> &mut dyn AnyComponent {
        &mut self.component
    }
}

/// How the runtime reaches a part from its holder.
pub(crate) type Reach = Rc<dyn for<'a> Fn(&'a mut dyn Any) -> Option<&'a mut dyn AnyPart>>;

/// How a holder hears of its part's commands.
pub(crate) type OnCommand = Rc<dyn Fn(&dyn AnyCommand) -> Option<Box<dyn AnyCommand>>>;

/// A part as its holder's view shows it.
#[derive(Clone)]
pub(crate) struct PartNode {
    pub(crate) id: InstanceId,
    pub(crate) type_name: &'static str,
    /// The type of its group of commands.
    pub(crate) group: TypeId,
    pub(crate) reach: Reach,
    pub(crate) on_command: Option<OnCommand>,
}

fn erase_reach<F>(reach: F) -> Reach
where
    F: for<'a> Fn(&'a mut dyn Any) -> Option<&'a mut dyn AnyPart> + 'static,
{
    Rc::new(reach)
}

/// Shows `part` in the view of its holder `H`, which `reach` finds it in.
/// `part!(self.folders)` writes this call; the function form is for what
/// the macro does not cover, such as a part found by key in a map:
/// `part(&self.tabs[&id], move |this: &mut Self| this.tabs.get_mut(&id))`.
#[track_caller]
pub fn part<H, P, F>(part: &Part<P>, reach: F) -> PartElement<H, P>
where
    H: Component,
    P: Component,
    F: for<'a> Fn(&'a mut H) -> Option<&'a mut Part<P>> + 'static,
{
    let reach = erase_reach(move |holder| {
        let holder = holder.downcast_mut::<H>()?;
        reach(holder).map(|part| part as &mut dyn AnyPart)
    });
    PartElement {
        node: PartNode {
            id: part.id,
            type_name: std::any::type_name::<P>(),
            group: TypeId::of::<P::Command>(),
            reach,
            on_command: None,
        },
        made: MadeAt::here(),
        _types: PhantomData,
    }
}

/// A part in its holder's view, which `part!` gives.
pub struct PartElement<H, P> {
    node: PartNode,
    /// Where the app's code made it.
    made: MadeAt,
    _types: PhantomData<fn() -> (H, P)>,
}

impl<H: Component, P: Component> PartElement<H, P> {
    /// Hears each of the part's commands after the part has run it, and
    /// may answer with a command for the holder. A button of the part that
    /// is there for a command of the holder needs none of this: with
    /// `#[commands(uses(HolderCommand))]` on the part's commands it holds
    /// the holder's own.
    #[must_use]
    pub fn on_command(
        mut self,
        hear: impl Fn(&P::Command) -> Option<H::Command> + 'static,
    ) -> PartElement<H, P> {
        self.node.on_command = Some(Rc::new(move |command: &dyn AnyCommand| {
            let command = command.as_any().downcast_ref::<P::Command>()?;
            hear(command).map(|answer| Box::new(answer) as Box<dyn AnyCommand>)
        }));
        self
    }
}

impl<H: Component, P: Component> PartElement<H, P> {
    /// The part as a picture of itself, for a component that shows another
    /// state of the app's own: without the bars at the top of its view, and with
    /// nothing in it that the person can change.
    pub(crate) fn still(self) -> Element<H::Command> {
        self.into_element().modified(|modifiers| modifiers.still = true)
    }

    /// The part with `message` under the command bar of its view
    /// (`runtime/under_bar.rs`).
    pub(crate) fn under_bar(self, message: Element<H::Command>) -> Element<H::Command> {
        Element::new(Kind::Part(self.node), vec![message], false).made(self.made)
    }
}

impl<H: Component, P: Component> IntoElement<H::Command> for PartElement<H, P> {
    fn into_element(self) -> Element<H::Command> {
        let made = self.made;
        Element::new(Kind::Part(self.node), Vec::new(), false).made(made)
    }
}

impl<H: Component, P: Component> From<PartElement<H, P>> for Element<H::Command> {
    fn from(part: PartElement<H, P>) -> Element<H::Command> {
        part.into_element()
    }
}

/// A field that holds a part, which `part!` shows: a `Part<T>`, or an
/// `Option<Part<T>>` that `part!` shows as an `Option` of its element.
#[doc(hidden)]
pub trait PartField {
    /// The part's component.
    type Component: Component;
    /// What `part!` gives for it.
    type Shown<H: Component>;

    /// The part, if the field holds one.
    fn reach_part(&mut self) -> Option<&mut Part<Self::Component>>;

    /// The field shown with `show`.
    fn shown<H: Component>(
        &self,
        show: impl FnOnce(&Part<Self::Component>) -> PartElement<H, Self::Component>,
    ) -> Self::Shown<H>;
}

impl<T: Component> PartField for Part<T> {
    type Component = T;
    type Shown<H: Component> = PartElement<H, T>;

    fn reach_part(&mut self) -> Option<&mut Part<T>> {
        Some(self)
    }

    fn shown<H: Component>(
        &self,
        show: impl FnOnce(&Part<T>) -> PartElement<H, T>,
    ) -> PartElement<H, T> {
        show(self)
    }
}

impl<T: Component> PartField for Option<Part<T>> {
    type Component = T;
    type Shown<H: Component> = Option<PartElement<H, T>>;

    fn reach_part(&mut self) -> Option<&mut Part<T>> {
        self.as_mut()
    }

    fn shown<H: Component>(
        &self,
        show: impl FnOnce(&Part<T>) -> PartElement<H, T>,
    ) -> Option<PartElement<H, T>> {
        self.as_ref().map(show)
    }
}

/// A collection of parts found by key: a `HashMap` or `BTreeMap` of
/// `Part<T>`, or a `Vec` of them found by index. `part!(self.tabs[id])`
/// reads and reaches the part through it.
#[doc(hidden)]
pub trait PartCollection<K> {
    /// The parts' component.
    type Component: Component;

    /// The part at `key`, if there is one.
    fn part_at(&self, key: &K) -> Option<&Part<Self::Component>>;

    /// The part at `key`, if there is one, to reach it from its holder.
    fn part_at_mut(&mut self, key: &K) -> Option<&mut Part<Self::Component>>;
}

impl<K: Hash + Eq, T: Component> PartCollection<K> for HashMap<K, Part<T>> {
    type Component = T;

    fn part_at(&self, key: &K) -> Option<&Part<T>> {
        self.get(key)
    }

    fn part_at_mut(&mut self, key: &K) -> Option<&mut Part<T>> {
        self.get_mut(key)
    }
}

impl<K: Ord, T: Component> PartCollection<K> for BTreeMap<K, Part<T>> {
    type Component = T;

    fn part_at(&self, key: &K) -> Option<&Part<T>> {
        self.get(key)
    }

    fn part_at_mut(&mut self, key: &K) -> Option<&mut Part<T>> {
        self.get_mut(key)
    }
}

impl<T: Component> PartCollection<usize> for Vec<Part<T>> {
    type Component = T;

    fn part_at(&self, index: &usize) -> Option<&Part<T>> {
        self.get(*index)
    }

    fn part_at_mut(&mut self, index: &usize) -> Option<&mut Part<T>> {
        self.get_mut(*index)
    }
}

/// Shows a part in its holder's view and routes its commands to it:
/// `part!(self.folders)`. For an `Option<Part<T>>`, it gives an `Option`
/// of the part's element, `None` while the part is gone. `part!(self.tabs[id])`
/// shows the part keyed `id` in a map, or at index `id` in a `Vec`, and
/// panics when there is none, as indexing does.
#[macro_export]
macro_rules! part {
    ($this:ident . $field:ident [ $key:expr ]) => {{
        let key = $key.clone();
        let shown = $crate::PartCollection::part_at(&$this.$field, &key).unwrap_or_else(|| {
            ::std::panic!("`{}` holds no part for the key given to `part!`", ::std::stringify!($field))
        });
        $crate::part(shown, move |this: &mut Self| {
            $crate::PartCollection::part_at_mut(&mut this.$field, &key)
        })
    }};
    ($this:ident . $($field:tt)+) => {
        $crate::PartField::shown(&$this.$($field)+, |shown| {
            $crate::part(shown, |this: &mut Self| $crate::PartField::reach_part(&mut this.$($field)+))
        })
    };
}

#[cfg(test)]
mod holder_tests;

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use super::{Part, PartNode};
    use crate::element::Kind;
    use crate::ids::InstanceId;
    use crate::{Attributes, Commands, Component, Cx, Element, context};

    struct Tab;

    #[derive(Clone, Debug, PartialEq)]
    struct TabCommand;

    impl Commands for TabCommand {
        fn id(&self) -> &'static str {
            "tab.close"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    impl Component for Tab {
        type Command = TabCommand;

        fn view(&self) -> Element<TabCommand> {
            Element::empty()
        }

        fn run(&mut self, _: TabCommand, _: &mut Cx<Tab>) {}
    }

    struct Window {
        by_name: HashMap<String, Part<Tab>>,
        by_number: BTreeMap<u8, Part<Tab>>,
        in_order: Vec<Part<Tab>>,
    }

    impl Window {
        fn new() -> Window {
            Window {
                by_name: HashMap::from([("one".to_owned(), Part::new(Tab))]),
                by_number: BTreeMap::from([(7, Part::new(Tab))]),
                in_order: vec![Part::new(Tab), Part::new(Tab)],
            }
        }
    }

    impl Component for Window {
        type Command = TabCommand;

        fn view(&self) -> Element<TabCommand> {
            Element::empty()
        }

        fn run(&mut self, _: TabCommand, _: &mut Cx<Window>) {}
    }

    impl Window {
        fn shown_by_name(&self, name: &str) -> Element<TabCommand> {
            let name = name.to_owned();
            part!(self.by_name[name]).into()
        }

        fn shown_by_number(&self, number: u8) -> Element<TabCommand> {
            part!(self.by_number[number]).into()
        }

        fn shown_at(&self, index: usize) -> Element<TabCommand> {
            part!(self.in_order[index]).into()
        }
    }

    /// The part's identity as the element shows it, and the identity of
    /// the part its reach finds in `window`.
    fn shown_and_reached(
        element: &Element<TabCommand>,
        window: &mut Window,
    ) -> (InstanceId, Option<InstanceId>) {
        let Kind::Part(PartNode { id, reach, .. }) = &element.node.kind else {
            panic!("a part's element holds a part node");
        };
        (*id, reach(window).map(|part| part.part_id()))
    }

    #[test]
    fn a_part_in_a_hash_map_is_shown_and_reached_by_its_key() {
        let mut window = Window::new();
        let element = window.shown_by_name("one");
        let (shown, reached) = shown_and_reached(&element, &mut window);
        assert_eq!(reached, Some(shown));
        assert_eq!(shown, window.by_name["one"].id());
    }

    #[test]
    fn a_part_in_a_btree_map_is_shown_and_reached_by_its_key() {
        let mut window = Window::new();
        let element = window.shown_by_number(7);
        let (shown, reached) = shown_and_reached(&element, &mut window);
        assert_eq!(reached, Some(shown));
        assert_eq!(shown, window.by_number[&7].id());
    }

    #[test]
    fn a_part_in_a_vec_is_shown_and_reached_by_its_index() {
        let mut window = Window::new();
        let element = window.shown_at(1);
        let (shown, reached) = shown_and_reached(&element, &mut window);
        assert_eq!(reached, Some(shown));
        assert_eq!(shown, window.in_order[1].id());
        assert_ne!(shown, window.in_order[0].id());
    }

    #[test]
    fn a_holder_that_looks_into_a_part_reads_it_and_a_view_does_not() {
        let tabs = [Part::new(Tab), Part::new(Tab)];
        let look = || {
            let _: &Tab = std::hint::black_box(&tabs[1]);
        };
        context::begin();
        context::start_reads();
        look();
        assert_eq!(context::stop_reads().parts, [tabs[1].id()]);
        context::start_view_reads();
        look();
        assert!(context::stop_reads().is_empty());
        // Nor is the runtime's own way to it a reading.
        context::start_reads();
        context::unnoted(look);
        assert!(context::stop_reads().is_empty());
        context::end();
    }

    #[test]
    fn a_part_that_left_its_map_is_no_longer_reached() {
        let mut window = Window::new();
        let element = window.shown_by_number(7);
        window.by_number.clear();
        assert_eq!(shown_and_reached(&element, &mut window).1, None);
    }

    #[test]
    #[should_panic(expected = "`by_number` holds no part for the key given to `part!`")]
    fn a_missing_key_panics_naming_the_field() {
        let _ = Window::new().shown_by_number(8);
    }

    #[test]
    #[should_panic(expected = "`in_order` holds no part")]
    fn an_index_past_the_end_panics_naming_the_field() {
        let _ = Window::new().shown_at(2);
    }
}
