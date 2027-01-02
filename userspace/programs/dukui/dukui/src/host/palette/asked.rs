// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The values a query lists, as the palette offers them (section 9.4 of the
//! design): a command whose one field names a query (`#[arg(choices = ..)]`)
//! and that no control holds is listed once for each value, worded as a
//! consent card words it. The queries are asked when the palette opens; one
//! that answers later adds its entries then, and one that fails, answers
//! with nothing or never answers adds none.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dukui_actions_protocol::Arguments;
use dukui_platform::Platform;
use serde_json::Value;

use super::super::keys::{Reached, answering_within};
use super::super::{Common, WindowHost};
use super::{Entry, FEW_VALUES, MOST_VALUES, Mode, group_of};
use crate::actions::queries::Answer;
use crate::chain::Chain;
use crate::command::{AnyCommand, Called, ErasedAsked};
use crate::element::Node;
use crate::folder::Types;
use crate::i18n::Translations;
use crate::ids::Address;
use crate::{Attributes, CommandState, Origin, Text};

/// The query of one command's choices, until its answer is here.
pub(super) struct Waiting {
    answer: Rc<RefCell<Option<Result<Value, String>>>>,
    list: List,
    /// The chain the query runs in, by which it is ended.
    pub(super) chain: Arc<Chain>,
}

/// The command whose choices a query lists, and the query.
struct List {
    to: Address,
    query: String,
    asked: crate::command::Asked,
    read: Called,
}

impl WindowHost {
    /// Asks for the choices of the commands that no control holds, adds
    /// those in hand to `entries`, and returns those to come.
    pub(super) fn ask_choices<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        mode: Mode,
        entries: &mut Vec<Entry>,
    ) -> Vec<Waiting> {
        let mut waiting = Vec::new();
        if mode != Mode::Commands {
            return waiting;
        }
        let held: Vec<&str> = entries.iter().map(|entry| entry.id).collect();
        for (to, ErasedAsked { asked, read }) in self.asked_here(app, view) {
            if held.contains(&asked.id) {
                continue;
            }
            let Some(queries) = app.runtime.offering_of(to).and_then(|offering| offering.queries)
            else {
                continue;
            };
            let query = format!("{}.{}", queries.prefix, asked.query);
            if !app.runtime.lists_choices(to, &query) {
                continue;
            }
            let list = List { to, query, asked, read };
            match app.runtime.ask(to, &list.query, &Arguments::new()) {
                Ok(Answer::Now(Ok(answer))) => {
                    self.add_choices(app, &list, answer, entries);
                }
                Ok(Answer::Later(later)) => {
                    let answer = Rc::new(RefCell::new(None));
                    let slot = Rc::clone(&answer);
                    let chain =
                        Arc::new(Chain::new(Origin::Person, "dukui.palette", &Attributes::new()));
                    app.runtime.answer_later(to, &chain, later, move |answer| {
                        *slot.borrow_mut() = Some(answer);
                    });
                    waiting.push(Waiting { answer, list, chain });
                }
                Ok(Answer::Now(Err(_))) | Err(_) => {}
            }
        }
        waiting
    }

    /// Adds the choices that came since the palette was last shown, and
    /// shows them. Returns whether any did.
    pub(in crate::host) fn choices_arrived<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let Some(open) = &mut self.palette.open else { return false };
        let (came, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut open.waiting)
            .into_iter()
            .partition(|waiting| waiting.answer.borrow().is_some());
        open.waiting = waiting;
        if came.is_empty() {
            return false;
        }
        let mut entries = Vec::new();
        for Waiting { answer, list, .. } in came {
            if let Some(Ok(answer)) = answer.take() {
                self.add_choices(app, &list, answer, &mut entries);
            }
        }
        if entries.is_empty() {
            return false;
        }
        let Some(open) = &mut self.palette.open else { return false };
        // The person's choice stays where it is in the list.
        let chosen = open.shown.get(open.chosen).copied();
        open.entries.append(&mut entries);
        open.filter(&self.palette.recent);
        if let Some(place) = chosen.and_then(|kept| open.shown.iter().position(|&at| at == kept)) {
            open.chosen = place;
            open.arrange();
        }
        self.reshow(app);
        true
    }

    /// `was`, the command of an entry that a query listed, if its owner
    /// still answers where the focus is.
    pub(super) fn asked_again<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        was: Reached,
    ) -> Option<Reached> {
        let Reached::Keyed(to, _) = &was else { return None };
        let still = self.asked_here(app, view).iter().any(|(owner, _)| owner == to);
        still.then_some(was)
    }

    /// The commands a query lists the choices of, of those who answer where
    /// the focus is: inside a dialog that holds the keys, those in it.
    fn asked_here<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
    ) -> Vec<(Address, ErasedAsked)> {
        let focus = self.tree.focus().map_or_else(Vec::new, <[usize]>::to_vec);
        let scope = self.surfaces.key_scope().or_else(|| self.surfaces.scope_of(&focus));
        let inside = scope.map(|scope| answering_within(view, &focus, scope));
        let mut asked = app.runtime.asked_along(self.root, view, &focus);
        asked.retain(|(to, _)| inside.as_ref().is_none_or(|inside| inside.contains(to)));
        asked
    }

    /// Adds to `entries` the command of `list` once for each value of
    /// `answer`.
    fn add_choices<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        list: &List,
        answer: Value,
        entries: &mut Vec<Entry>,
    ) {
        // So many are searched in a control made for them. Their names are
        // not asked for either, which takes a call for each.
        if answer.as_array().is_none_or(|values| values.len() > MOST_VALUES) {
            return;
        }
        let ty = (list.asked.kind)(&mut Types::default());
        let values = app.runtime.named(list.to, &list.query, &ty, answer);
        let waits = values.len() > FEW_VALUES;
        let english = Translations::new(&["en-US"], &app.shared.catalog);
        let mut seen: Vec<Box<dyn AnyCommand>> = Vec::new();
        for (value, name) in values {
            let plain = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            let mut arguments = Arguments::new();
            arguments.insert(list.asked.arg.to_owned(), value);
            let Some(Ok(command)) = (list.read)(list.asked.id, &arguments) else { continue };
            if command.message().is_none() || seen.iter().any(|kept| kept.same(&*command)) {
                continue;
            }
            seen.push(command.clone_command());
            let state =
                app.runtime.state_at(list.to, &*command).unwrap_or_else(CommandState::available);
            let env = self.tree.env();
            let title =
                env.command_attribute(&*command, "title").unwrap_or_else(|| env.label(&*command));
            // A row is one line, whatever a file or a person is called.
            let choice = name.unwrap_or(plain).replace(char::is_control, " ");
            let words = Text::message("dukui-palette-choice")
                .arg("name", title)
                .arg("choice", choice.clone());
            let label = env.text(&words);
            entries.push(Entry {
                id: command.id(),
                haystack: self.haystack(&english, &*command, &label, Some(choice)),
                label,
                keys: Vec::new(),
                gamepad: Vec::new(),
                available: state.is_available(),
                is_value: true,
                waits,
                reason: self.reason_of(&state),
                group: group_of(command.id()),
                asked: true,
                reached: Some(Reached::Keyed(list.to, command)),
            });
        }
    }
}
