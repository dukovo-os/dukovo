// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's trusted prompt in the place of a card (ADR 1272). A change of
//! an administrator's always has that prompt, which names the client and what
//! is changed, so a card before it would be a second question about the same.
//!
//! That the prompt asks is a word of the app's ([`Shown::by_prompt`]), and so
//! is the person's no there. Both are taken from a program of the sealed image
//! alone, and only for an action that uses an administrator's rights: every
//! other app says it in vain, and its calls have their cards. authd(8) asks no
//! person for a program that may not have such work done, so an app that said
//! it falsely would only be refused there.
//!
//! What a card has and the prompt has not is said on a card all the same: that
//! the client read something of the person's, that it named an item, or that an
//! update let the app do more. When a client hears that the person declined and
//! they saw nothing, authd's log says who was asked.

use dukui_actions_protocol::{CallNumber, End, Shown, ToApp};
use window_protocols::consent::Answer;

use super::decide::{Judges, changes};
use super::held::ELEVATES;
use super::note::named;
use super::{ANSWERABLE_AFTER, CARD_WITHIN, Calls, Kind, Number, ROUNDS_MOST, Stage};
use crate::catalog::From;
use crate::grants::{Asked, Before, Needs};
use crate::now::Now;
use crate::state::State;
use crate::told::Told;

impl Calls {
    /// Whether the trusted prompt asks about the call `number` in the place of
    /// the card that `asked` is about, as `shown` of its app's says.
    pub(super) fn asks_by_prompt(
        &self,
        state: &State,
        number: Number,
        shown: &Shown,
        asked: &Asked,
    ) -> bool {
        let Some(open) = self.open.get(&number) else { return false };
        let elevates = open.action(&state.catalog).is_some_and(|(app, action)| {
            app.from == From::Sealed && action.uses.iter().any(|used| used.0 == ELEVATES)
        });
        let has_more =
            !asked.notes.is_empty() || !asked.added.is_empty() || !shown.items.is_empty();
        shown.by_prompt && elevates && !has_more && matches!(open.kind, Kind::Call(_))
    }

    /// Has the app run the call `number`, which it calls `call`, once the
    /// person said yes at the trusted prompt. Until it says how that ended,
    /// the client has no card before the person either.
    pub(super) fn ask_by_prompt(
        &mut self,
        state: &mut State,
        number: Number,
        call: CallNumber,
        shown: &Shown,
        round: u32,
        now: Now,
    ) {
        // Nobody is there to answer, and the prompt would wait on the screen
        // that they come back to.
        if state.locked {
            return self.tell(state, number, Told::Away, now);
        }
        let Some(open) = self.open.get_mut(&number) else { return };
        let logs = |(app, action)| !changes(app, action) || state.log.takes(now);
        if !open.action(&state.catalog).is_some_and(logs) {
            return self.tell(state, number, Told::NotNow, now);
        }
        let Some(app) = open.app.clone() else { return };
        open.touched = named(&state.catalog, &app, shown);
        self.say(state, &app, ToApp::Run { call, said_yes_to: shown.digest(), may_act: None });
        self.begin(number, call, now);
        let stage = Stage::Prompt { call, since: now.tick, round };
        self.enter(number, stage, Some(now.tick + CARD_WITHIN));
    }

    /// What the call `number` does is no longer what its app said it would ask
    /// at the prompt, which was not shown.
    pub(super) fn prompt_changed(
        &mut self,
        state: &mut State,
        number: Number,
        call: CallNumber,
        shown: &Shown,
        round: u32,
        now: Now,
    ) {
        self.did_not_run(number, call);
        if round > ROUNDS_MOST {
            return self.tell(state, number, Told::Changed, now);
        }
        match self.before(state, number, Judges::Call, now) {
            Before::Card(Needs::Call(asked))
                if self.asks_by_prompt(state, number, shown, &asked) =>
            {
                self.ask_by_prompt(state, number, call, shown, round, now);
            }
            Before::Card(Needs::Call(asked)) => {
                self.show_call(state, number, Some(call), shown, asked, round, now);
            }
            _ => self.look_again(state, number),
        }
    }

    /// Counts what the person said at the prompt, as `end` of the call
    /// `number` tells: a no there is one like to any card.
    pub(super) fn prompt_ended(&mut self, state: &mut State, number: Number, end: &End, now: Now) {
        let answer = match end {
            End::Done { .. } | End::Value { .. } => Answer::Allowed,
            End::Declined => Answer::Refused,
            // Nobody was asked, or it is not known what they said.
            _ => return,
        };
        self.count_prompt(state, number, answer, now);
    }

    /// The client gives the call `number` up while the prompt may show. As with
    /// a card, one that the person had the time to answer counts as one that
    /// they did not.
    pub(super) fn count_prompt_taken_back(&mut self, state: &mut State, number: Number, now: Now) {
        if let Some(open) = self.open.get(&number)
            && let Stage::Prompt { since, .. } = open.stage
            && now.tick >= since + ANSWERABLE_AFTER
        {
            self.count_prompt(state, number, Answer::Unanswered, now);
        }
    }

    fn count_prompt(&mut self, state: &mut State, number: Number, answer: Answer, now: Now) {
        let Some(open) = self.open.get_mut(&number) else { return };
        if let Stage::Prompt { .. } = open.stage {
            open.answer = Some(answer);
            state.grants.counted(&open.who, answer, now);
        }
    }
}
