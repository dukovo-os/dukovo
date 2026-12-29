// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a client has the desktop itself do (ADR 1271). The desktop's own app
//! runs with the session and has no window of its own: the window server hands
//! its connection over, and nobody is asked to reach or to start it. When a
//! client hears that the desktop cannot be used now, that connection is gone,
//! and comes again as the desktop starts anew.
//!
//! It answers a call with [acts](Act), which name the very windows and values
//! they are for. The window server does them, and only under a serial that it
//! gave out itself: with the person's yes to a card that has the acts, or for
//! acts of which it knows that the person need not be asked each time. The
//! serial goes to the app with its call. This service cannot make one up, and
//! takes acts from no other app.

use std::num::NonZeroU32;
use std::sync::Arc;

use consent::{Act, DESKTOP};
use dukui_actions_protocol::{CallNumber, Digest, Shown, Stricter, ToApp};

use super::app::Peer;
use super::decide::Judges;
use super::{Calls, Number, Open, Stage};
use crate::grants::Before;
use crate::now::Now;
use crate::state::{CardNumber, Does, Link, State};
use crate::told::Told;
use crate::who::AppKey;

/// The command of the desktop's with which a client asks the person for a
/// picture of the screen.
const ASK_FOR_PICTURE: &str = "desktop.ask-for-picture";

/// A call whose acts the window server was asked for, with no card.
#[derive(Debug)]
pub(super) struct Loosened {
    /// The number of the question.
    request: u32,
    /// The app's number for the call.
    call: CallNumber,
    /// The digest of what the app said it would do.
    digest: Digest,
}

/// The desktop's own app.
fn desktop() -> AppKey {
    AppKey { id: DESKTOP.to_owned(), key: String::new() }
}

/// Whether `app` is the desktop's own. One that somebody signed is another,
/// whatever its ID.
pub(super) fn is_desktop(app: &AppKey) -> bool {
    app.id == DESKTOP && app.key.is_empty()
}

impl Calls {
    /// The desktop's app is at `link`, in the place of the one before.
    pub fn desktop_came(&mut self, state: &mut State, link: Link, now: Now) {
        let app = desktop();
        if let Some(before) = self.apps.get(&app).and_then(Peer::link) {
            state.does.push(Does::Leave { link: before });
        }
        self.app_ended(state, &app, false, now);
        self.app_due(&app, None);
        self.apps.insert(app.clone(), Peer::greets(link));
        self.links.insert(link, app);
        self.settle(state, now);
    }

    /// The app was told to run the call `number`, and says which acts it is,
    /// for which it needs a serial. The window server gives one without a
    /// card for acts that may do without, while the person does not want to
    /// be asked about the call; any other has a card.
    pub(super) fn acts_came(
        &mut self,
        state: &mut State,
        number: Number,
        call: CallNumber,
        shown: &Shown,
        now: Now,
    ) {
        self.did_not_run(number, call);
        if let Some(open) = self.open.get_mut(&number)
            && !shown.acts.iter().all(Act::may_be_loosened)
        {
            open.stricter = Some(Stricter::AlwaysAsked);
        }
        if self.before(state, number, Judges::Call, now) != Before::Go {
            return self.look_again(state, number);
        }
        let request = state.new_serial();
        let Some(open) = self.open.get_mut(&number) else { return };
        open.loosened = Some(Loosened { request, call, digest: shown.digest() });
        let acts = shown.acts.clone();
        state.does.push(Does::Loosened { request, client: open.client, acts });
    }

    /// The window server answers the question `request`: the acts may be done
    /// under `serial`, or not at all.
    pub fn may_act_loosened(
        &mut self,
        state: &mut State,
        request: u32,
        serial: Option<NonZeroU32>,
        now: Now,
    ) {
        let asked = self.open.iter_mut().find_map(|(number, open)| {
            open.loosened.take_if(|asked| asked.request == request).map(|asked| (*number, asked))
        });
        if let Some((number, Loosened { call, digest, .. })) = asked {
            // One that was given up meanwhile has nothing to run.
            let runs = self.open.get(&number).filter(
                |open| matches!(open.stage, Stage::Runs { call: runs, .. } if runs == call),
            );
            match (runs.and_then(|open| open.app.clone()), serial) {
                (Some(app), Some(_)) => {
                    let run = ToApp::Run { call, said_yes_to: digest, may_act: serial };
                    self.say(state, &app, run);
                    self.begin(number, call, now);
                }
                (Some(_), None) => self.tell(state, number, Told::TheSystemDoesNot, now),
                (None, _) => {}
            }
        }
        self.settle(state, now);
    }

    /// The person's yes to `card`, which follows, is worth `serial`.
    pub fn may_act(&mut self, card: CardNumber, serial: NonZeroU32) {
        let number = self.cards.get(&card);
        if let Some(open) = number.and_then(|number| self.open.get_mut(number)) {
            open.may_act = Some(serial);
        }
    }

    /// The person sent the picture `png` for the call whose yes was worth
    /// `serial`. It goes with the end of that call, and with none if that is
    /// over.
    pub fn pictured(&mut self, serial: u32, png: Arc<[u8]>) {
        let is_its = |open: &&mut Open| open.may_act.is_some_and(|its| its.get() == serial);
        if let Some(open) = self.open.values_mut().find(is_its) {
            open.picture = Some(png);
        }
    }

    /// Whether the call `open` is one that asks the person for a picture.
    pub(super) fn asks_for_picture(open: &Open) -> bool {
        open.app.as_ref().is_some_and(is_desktop)
            && open.called().is_some_and(|(action, _)| action == ASK_FOR_PICTURE)
    }
}
