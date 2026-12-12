// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Parts: components inside components (section 8.5 of the design).
//!
//! A holder keeps each part in a `Part<T>` field and shows it with
//! `part!`. A part has an identity and a life of its own: it starts when
//! its holder's view first shows it, and ends when its `Part` is dropped.
//! The runtime reaches a part through its holder, with the function
//! `part!` gives it, so the holder owns its parts as plain fields.

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use crate::Component;
use crate::command::AnyCommand;
use crate::component::AnyComponent;
use crate::context;
use crate::element::{Element, IntoElement, Kind};
use crate::ids::InstanceId;

/// A component held by another, with an identity: replacing it with a new
/// `Part` is a new life, so work the old one started never reaches the
/// new one. It derefs to the component, so the holder reads it like a
/// field and may set its plain data in its own `run`.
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
        &self.component
    }
}

impl<T> DerefMut for Part<T> {
    fn deref_mut(&mut self) -> &mut T {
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
        f.debug_tuple("Part").field(&self.component).finish()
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
            reach,
            on_command: None,
        },
        _types: PhantomData,
    }
}

/// A part in its holder's view, which `part!` gives.
pub struct PartElement<H, P> {
    node: PartNode,
    _types: PhantomData<fn() -> (H, P)>,
}

impl<H: Component, P: Component> PartElement<H, P> {
    /// Hears each of the part's commands after the part has run it, and
    /// may answer with a command for the holder.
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

impl<H: Component, P: Component> IntoElement<H::Command> for PartElement<H, P> {
    fn into_element(self) -> Element<H::Command> {
        Element::new(Kind::Part(self.node), Vec::new(), false)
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

/// Shows a part in its holder's view and routes its commands to it:
/// `part!(self.folders)`. For an `Option<Part<T>>`, it gives an `Option`
/// of the part's element, `None` while the part is gone.
#[macro_export]
macro_rules! part {
    ($this:ident . $($field:tt)+) => {
        $crate::PartField::shown(&$this.$($field)+, |shown| {
            $crate::part(shown, |this: &mut Self| $crate::PartField::reach_part(&mut this.$($field)+))
        })
    };
}
