// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app says of a word of its document. The app gives a method of
//! its component, `fn(&Self, at: usize) -> Option<Element<C>>`. The editor
//! tells the window which place the person rests on
//! ([`AnyWidget::about_ask`](crate::widget::AnyWidget::about_ask)), and the
//! window calls the method with the component and hands back what it gave
//! (`host::waits`).

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use crate::element::{Element, Node};

/// What an editor asks the window for: what the app says of the place at
/// `at`.
pub(crate) struct AboutAsk {
    pub(crate) source: Rc<dyn AboutSource>,
    /// The byte of the document.
    pub(crate) at: usize,
}

/// A component's method that says what is at a place, with the component's
/// type hidden.
pub(crate) trait AboutSource {
    /// The name of the component type the method belongs to, for the log.
    fn owner_type(&self) -> &'static str;

    /// What `owner`'s method says of the place at `at`; none when `owner`
    /// is another type.
    fn build(&self, owner: &dyn Any, at: usize) -> Option<Option<Rc<Node>>>;
}

/// An [`AboutSource`] that calls `method` of the component `T`.
struct Method<T, F> {
    method: F,
    _owner: PhantomData<fn(&T)>,
}

impl<T: 'static, C, F: Fn(&T, usize) -> Option<Element<C>>> AboutSource for Method<T, F> {
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any, at: usize) -> Option<Option<Rc<Node>>> {
        let owner = owner.downcast_ref::<T>()?;
        Some((self.method)(owner, at).map(|element| element.node))
    }
}

/// The source that calls `method`.
pub(super) fn source<T, C, F>(method: F) -> Rc<dyn AboutSource>
where
    T: 'static,
    C: 'static,
    F: Fn(&T, usize) -> Option<Element<C>> + 'static,
{
    Rc::new(Method { method, _owner: PhantomData })
}
