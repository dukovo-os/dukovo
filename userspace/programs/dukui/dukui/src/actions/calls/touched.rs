// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a call touched, for the log and for the cards that name it later:
//! the items its command names, with their names from before and after, and
//! those its chain changed in models that report their keys.

use dukui_actions_protocol::{ITEM_MOST, Item, Touched};

use crate::runtime::Runtime;
use crate::runtime::called::Work;

/// What the call of `work` touched, whose command named the items `before`
/// it ran and `after`. `views` says that the command changes only what a
/// window shows.
pub(super) fn touched(
    runtime: &mut Runtime,
    before: Vec<Item>,
    after: Vec<Item>,
    work: &Work,
    views: bool,
) -> Vec<Touched> {
    let mut touched: Vec<Touched> = Vec::new();
    for Item { kind, id, name } in before {
        if !touched.iter().any(|had| had.kind == kind && had.id == id) {
            touched.push(Touched { kind, id, before: Some(name), after: None, changed: false });
        }
    }
    for Item { kind, id, name } in after {
        match touched.iter_mut().find(|had| had.kind == kind && had.id == id) {
            Some(had) => had.after = Some(name),
            None => {
                let after = Some(name);
                touched.push(Touched { kind, id, before: None, after, changed: true });
            }
        }
    }
    for item in &mut touched {
        // A model that reports no keys leaves open what was changed, and
        // the command that names an item was called to change it.
        item.changed |= item.before != item.after || (work.touched.is_empty() && !views);
    }
    for (model, key, removed) in &work.touched {
        let (Some(kind), Some(id)) = (key.kind(), key.text()) else { continue };
        if let Some(had) = touched.iter_mut().find(|had| had.kind == kind && had.id == id) {
            had.changed = true;
            continue;
        }
        let after = if *removed { None } else { runtime.name_of_key(*model, &id) };
        touched.push(Touched { kind, id, before: None, after, changed: true });
    }
    for item in &mut touched {
        for name in [&mut item.before, &mut item.after].into_iter().flatten() {
            name.truncate(name.floor_char_boundary(ITEM_MOST));
        }
    }
    touched
}
