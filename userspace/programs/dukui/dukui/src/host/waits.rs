// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window host does for widgets that wait on it: it calls the
//! component's method that makes the suggestions a field lists, and it
//! tells the widgets whose time came (a slider's value tip going away).
//!
//! After each layout `answer_suggestions` asks the tree which fields want
//! suggestions for the text they hold, calls each field's method with the
//! component whose view holds the field, and gives the field what it
//! made. The method reads the component as `with_component` finds it, so
//! the models it reads join those the component's view reads. When a list
//! shows no suggestions, compare the path of the field with the owner the
//! log names.

use std::time::Duration;

use dukui_platform::Platform;

use super::keys::owner_at;
use super::{Common, WindowHost};
use crate::access::Politeness;
use crate::controls::{Offered, SuggestionsAsk, TokenLook};
use crate::log;

/// How many times one turn answers the fields that wait for suggestions:
/// an answer can make a field ask again (a token's look shows a new
/// query), and a field that keeps asking must not hold the turn.
const ROUNDS: usize = 4;

impl WindowHost {
    /// Answers the fields that wait for suggestions. Returns whether any
    /// was answered.
    pub(super) fn answer_suggestions<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let mut answered = false;
        for _ in 0..ROUNDS {
            let asks = self.tree.suggestions_asks();
            if asks.is_empty() {
                break;
            }
            for (path, ask) in asks {
                let (offered, looks) = self.suggestions_for(app, &path, &ask);
                for said in self.tree.suggestions_give(&path, offered, looks) {
                    let words = self.tree.env().text(&said);
                    self.tree.say(words, Politeness::Polite);
                }
                answered = true;
            }
        }
        answered
    }

    /// What the methods of `ask` give for the field at `path`: its
    /// suggestions for the text it asked about, and how its tokens look.
    /// Each is none when it was not asked for. When no method can answer
    /// (the component that holds the field has ended, or the field is in
    /// another component's view), each asked part is empty, so the field
    /// takes that as its answer and stops asking.
    fn suggestions_for<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        path: &[usize],
        ask: &SuggestionsAsk,
    ) -> (Option<Vec<Offered>>, Option<Vec<Option<TokenLook>>>) {
        let nothing = (ask.query.as_ref().map(|_| Vec::new()), ask.looks.then(Vec::new));
        let Some(view) = self.view.clone() else { return nothing };
        let Some(in_view) = self.view_path_of(path) else { return nothing };
        let owner = owner_at(&view, self.root, &in_view);
        let source = std::rc::Rc::clone(&ask.source);
        let (query, looks) = (ask.query.clone(), ask.looks);
        let made = app.runtime.with_component(owner, |component| {
            let offered = query.map(|query| source.build(component, &query));
            let looks = looks.then(|| source.looks(component));
            (offered, looks)
        });
        let Some((offered, looks)) = made else {
            log::debug(format_args!(
                "the suggestions of {} have no component to make them: it has ended",
                ask.source.owner_type()
            ));
            return nothing;
        };
        if matches!(offered, Some(None)) || matches!(looks, Some(None)) {
            log::bug(format_args!(
                "the suggestions of a field are made by {}, but the field is in the view of \
                 another component",
                ask.source.owner_type()
            ));
            return nothing;
        }
        (offered.flatten(), looks.flatten())
    }

    /// Tells the widgets whose time came that it did, on the window's
    /// clock. Returns whether any changed what it shows.
    pub(super) fn tick_widgets<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let now = app.runtime.time().since(self.started);
        let changed = self.tree.tick_widgets(now);
        if changed {
            self.lay_out(app);
        }
        changed
    }

    /// How long until the next widget is due, on the window's clock.
    pub(super) fn widgets_due_in<P: Platform>(&mut self, app: &mut Common<P>) -> Option<Duration> {
        let now = app.runtime.time().since(self.started);
        self.tree.widgets_due().map(|due| due.saturating_sub(now))
    }
}
