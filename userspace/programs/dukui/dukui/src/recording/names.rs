// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names a recording knows windows, components and models by, which are
//! the same in each run of the app that goes the same way.

use std::any::TypeId;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use super::batch::Name;
use crate::ids::{Address, InstanceId};
use crate::restore::kind_name;

/// The names given so far.
#[derive(Debug, Default)]
pub(crate) struct Names {
    /// The root of each window the app opened, in that order, or none once
    /// it closed.
    windows: Vec<Option<InstanceId>>,
    /// Each type by its name in the program: what it is called here, and how
    /// many of it there were.
    kinds: HashMap<&'static str, Arc<str>>,
    counts: HashMap<Arc<str>, u32>,
    called: HashMap<Address, (Arc<str>, u32)>,
    by_name: HashMap<(Arc<str>, u32), Address>,
}

/// Whether the component of type `kind` is a window's of DukUI's own, which
/// no recording tells of.
pub(crate) fn is_own_window(kind: TypeId) -> bool {
    crate::host::OWN_WINDOWS.iter().any(|own| own() == kind)
}

impl Names {
    /// A window of the app's opened, with the root `root`.
    pub(crate) fn add_window(&mut self, root: InstanceId) {
        self.windows.push(Some(root));
    }

    /// The window whose root is `root`, if it is one of the app's and open.
    pub(crate) fn window(&self, root: InstanceId) -> Option<usize> {
        // The windows that are open are among the last.
        self.windows.iter().rposition(|window| *window == Some(root))
    }

    /// The root of the `nth` window of the app's, while it is open.
    pub(crate) fn root(&self, nth: usize) -> Option<InstanceId> {
        self.windows.get(nth).copied().flatten()
    }

    /// Names `new`, a component or a model of the type `kind`.
    pub(crate) fn add(&mut self, new: Address, kind: &'static str) {
        let kind = self.kinds.entry(kind).or_insert_with(|| kind_name(kind).into());
        let kind = Arc::clone(kind);
        let count = self.counts.entry(Arc::clone(&kind)).or_default();
        let nth = *count;
        *count += 1;
        self.by_name.insert((Arc::clone(&kind), nth), new);
        self.called.insert(new, (kind, nth));
    }

    /// `gone` has ended, and with it the window it was the root of.
    pub(crate) fn remove(&mut self, gone: Address) {
        if let Some(name) = self.called.remove(&gone) {
            self.by_name.remove(&name);
        }
        if let Address::Instance(root) = gone
            && let Some(window) = self.window(root)
        {
            self.windows[window] = None;
        }
    }

    /// Whether `it` has a name: DukUI's own components have none.
    pub(crate) fn has(&self, it: Address) -> bool {
        self.called.contains_key(&it)
    }

    /// What `it` is called.
    pub(crate) fn name(&self, it: Address) -> Option<Name> {
        let (kind, nth) = self.called.get(&it)?;
        Some(Name { kind: Cow::Owned(kind.to_string()), nth: *nth })
    }

    /// What is called `name`.
    pub(crate) fn find(&self, name: &Name) -> Option<Address> {
        // An `Arc<str>` is made to look one up by: a recording that is
        // played looks once for each input.
        self.by_name.get(&(name.kind.as_ref().into(), name.nth)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_of_a_type_is_called_by_its_type_and_its_number() {
        let mut names = Names::default();
        let [one, two, other] = [(); 3].map(|()| Address::Instance(InstanceId::new()));
        names.add(one, "notes::list::Row");
        names.add(two, "notes::row::Row");
        names.add(other, "notes::Editor<alloc::string::String>");
        let row = |nth| Name { kind: "Row".into(), nth };
        assert_eq!(names.name(one), Some(row(0)));
        assert_eq!(names.name(two), Some(row(1)));
        assert_eq!(names.name(other).map(|name| name.kind), Some("Editor<String>".into()));
        assert_eq!(names.find(&row(1)), Some(two));

        // One that ended leaves its number to no other.
        names.remove(two);
        assert_eq!(names.find(&row(1)), None);
        let three = Address::Instance(InstanceId::new());
        names.add(three, "notes::list::Row");
        assert_eq!(names.name(three), Some(row(2)));
    }

    #[test]
    fn a_window_keeps_its_place_after_another_closed() {
        let mut names = Names::default();
        let [one, two] = [(); 2].map(|()| InstanceId::new());
        names.add_window(one);
        names.add_window(two);
        names.remove(Address::Instance(one));
        assert_eq!((names.window(one), names.window(two)), (None, Some(1)));
        assert_eq!((names.root(0), names.root(1), names.root(2)), (None, Some(two), None));
    }
}
