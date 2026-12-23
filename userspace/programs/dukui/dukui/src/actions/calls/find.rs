// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a call goes (sections 9.8 and 43.4 of the design): to the app's
//! model that has the action, or into a window that is not private. That is
//! the one the call names, or each in turn from the one used last. In a
//! window the nearest on the focus path takes it, then the only one that
//! can, and where several can the client is told of each.

use dukui_actions_protocol::{Arguments, Call, Target};

use super::Showing;
use crate::ids::Address;
use crate::runtime::Runtime;
use crate::runtime::takers::Taker;

/// What a call asks for, and where it says that it goes.
#[derive(Clone, Copy)]
pub(super) struct Sought<'a> {
    pub(super) action: &'a str,
    pub(super) arguments: &'a Arguments,
    pub(super) window: Option<u32>,
    pub(super) target: Option<u64>,
}

impl<'a> Sought<'a> {
    pub(super) fn of(call: &'a Call) -> Sought<'a> {
        Sought {
            action: &call.action,
            arguments: &call.arguments,
            window: call.window,
            target: call.target,
        }
    }
}

/// What the search came to.
pub(super) enum Found<'a> {
    /// This one takes it, in this window; a model of the app's is in none.
    At(Taker, Option<&'a Showing>),
    /// Several of one window could, two at least.
    Several(Vec<Target>),
    /// None does. A query of a document's goes here too, as no app has
    /// documents to name.
    Nowhere,
}

/// Finds who takes the call, through `windows`, the one used last first.
pub(super) fn find<'a>(
    runtime: &mut Runtime,
    windows: &'a [Showing],
    sought: Sought<'_>,
) -> Found<'a> {
    let Sought { action, arguments, window, target } = sought;
    if let Some(taker) = runtime.model_taking(action, arguments) {
        return Found::At(taker, None);
    }
    let windows =
        windows.iter().filter(|showing| window.is_none_or(|named| named == showing.number));
    for showing in windows {
        if let Some(target) = target {
            let mut takers = runtime.taking_in(showing.root, action, arguments).into_iter();
            if let Some(taker) = takers.find(|taker| number_of(taker.to) == target) {
                return Found::At(taker, Some(showing));
            }
            continue;
        }
        if let Some(view) = &showing.view
            && let Some(taker) =
                runtime.taking_along((showing.root, view, &showing.focus), action, arguments)
        {
            return Found::At(taker, Some(showing));
        }
        let mut takers = runtime.taking_in(showing.root, action, arguments);
        if takers.len() > 1 {
            return Found::Several(targets(&takers, showing.number));
        }
        if let Some(taker) = takers.pop() {
            return Found::At(taker, Some(showing));
        }
    }
    Found::Nowhere
}

/// The number that `to` has as a target, which no other part of the app has
/// while it runs.
fn number_of(to: Address) -> u64 {
    match to {
        Address::Instance(instance) => instance.number(),
        Address::Model(model) => model.number(),
    }
}

/// `takers` as a client is told of them: what each shows, and its place
/// among those of the window that show the same.
fn targets(takers: &[Taker], window: u32) -> Vec<Target> {
    let mut targets = Vec::new();
    for (at, taker) in takers.iter().enumerate() {
        let place = takers[..=at].iter().filter(|before| before.part == taker.part).count();
        let role = format!("{} {place}", taker.part);
        targets.push(Target { number: number_of(taker.to), window, role });
    }
    targets
}
