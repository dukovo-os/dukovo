// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The commands that the palette offers with no control to hold them: each
//! takes one value that a query of its owner lists (section 9.4 of the
//! design). Where one is missing from the palette, see that its owner's
//! `declare` lists its queries, and that the query is not sensitive.

use super::Runtime;
use crate::command::ErasedAsked;
use crate::element::Node;
use crate::ids::{Address, InstanceId};

impl Runtime {
    /// Each such command of the components and models that answer at
    /// `path`, the nearest first.
    pub(crate) fn asked_along(
        &mut self,
        root: InstanceId,
        view: &Node,
        path: &[usize],
    ) -> Vec<(Address, ErasedAsked)> {
        let mut found = Vec::new();
        for owner in self.answering_along(root, view, path) {
            let asked = match owner {
                Address::Instance(instance) => {
                    super::reach(&mut self.roots, &self.instances, instance, |component| {
                        component.asked()
                    })
                }
                Address::Model(model) => self.model(model).map(|model| model.asked()),
            };
            found.extend(asked.into_iter().flatten().map(|asked| (owner, asked)));
        }
        found
    }
}
