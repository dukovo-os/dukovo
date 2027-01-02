// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the log gets of the calls, the cards and what chains set going.
//!
//! A record has nothing a query answered. What an app says it touched is
//! held to the types of ID its manifest has, since the cards and the
//! judgment of later calls go by it.

use std::collections::BTreeMap;
use std::io;
use std::time::Duration;

use consent::NAME_MOST;
use dukui_actions_protocol::{
    By as NotedBy, CallNumber, End as Ended, Held, Noted, Piece, Shown, Touched,
};
use window_protocols::consent::Answer;

use super::app::BEGAN_MOST;
use super::{About, Calls, Due, Kind, Number, Open, Stage, fit};
use crate::catalog::Catalog;
use crate::grants::Needs;
use crate::log::{self, Argument, By, End, InApp, Known, Record, Said, What};
use crate::marks;
use crate::now::Now;
use crate::places::ID_MOST;
use crate::state::{ClientNumber, Does, State};
use crate::who::{AppKey, Identity, Named, Owner};

/// How many things of its chains one app has logged in a minute: more than
/// a client's commands run into there. Past that one record says that there
/// were more, so that an app does not fill the disk.
const NOTED_MOST: u32 = 1000;

/// The time that is counted for.
const MINUTE: Duration = Duration::from_mins(1);

/// How many items a card names that are logged when its call never ran.
const NAMED_MOST: usize = 128;

/// A command whose end was logged with no word on what it touched.
#[derive(Clone, Debug)]
pub(super) struct Untold {
    by: By,
    action: String,
    end: End,
}

/// The app `key` as a record names it.
fn in_app(catalog: &Catalog, key: &AppKey) -> InApp {
    let name = catalog.app(key).map_or(&key.id, |app| &app.name);
    InApp { key: key.clone(), name: name.clone() }
}

/// The items `shown` names, as ones a call named and did not change.
pub(super) fn named(catalog: &Catalog, app: &AppKey, shown: &Shown) -> Vec<Touched> {
    let items = shown.items.iter().take(NAMED_MOST).map(|item| Touched {
        kind: item.kind.clone(),
        id: item.id.clone(),
        before: Some(item.name.clone()),
        after: Some(item.name.clone()),
        changed: false,
    });
    touched(catalog, app, items.collect())
}

/// Those of `items` that `app` may say it touched: with an ID of a type it
/// has.
pub(super) fn touched(catalog: &Catalog, app: &AppKey, mut items: Vec<Touched>) -> Vec<Touched> {
    let ids = catalog.app(app).map_or(&[][..], |app| &app.actions.ids);
    items.retain(|item| item.id.len() <= ID_MOST && ids.contains(&item.kind));
    items
}

/// How a command ended by what its app says after it was given up, which
/// was logged, or is to be, as `given_up`.
pub(super) fn end_of(said: Ended, given_up: &End) -> End {
    match said {
        Ended::Done { undo } => End::Done { undo },
        Ended::Value { .. } => End::Gave,
        Ended::Failed { why } => End::Not { why },
        _ => given_up.clone(),
    }
}

impl Open {
    /// Its arguments as the log has them: an ID by the name its item has on
    /// the card, or had when a client changed it last.
    pub(super) fn summary(&self, state: &State, now: Now) -> Vec<Argument> {
        if let Some(summed) = &self.summed {
            return summed.clone();
        }
        let (Some((app, action)), Some(arguments)) =
            (self.action(&state.catalog), self.arguments())
        else {
            return Vec::new();
        };
        let mut names = BTreeMap::new();
        for item in &self.touched {
            if let Some(name) = item.before.as_ref().or(item.after.as_ref()) {
                names.entry((item.kind.as_str(), item.id.as_str())).or_insert(name);
            }
        }
        log::summary(app, action, arguments, &|kind, id| {
            if let Some(name) = names.get(&(kind, id)) {
                return Some((*name).clone());
            }
            match state.log.items().known(&app.key, kind, id, now) {
                Known::Changed(item) => Some(item.name.clone()),
                Known::Untouched | Known::Unsure => None,
            }
        })
    }

    /// What the log has of it, which ended as `end` says.
    fn record(&self, state: &State, end: End, now: Now) -> Option<What> {
        let answer = self.answer.map(Into::into);
        match &self.kind {
            Kind::Access { words } => Some(What::Access { words: words.clone(), answer }),
            // One that gave nothing told nobody anything.
            Kind::Complete { action, argument, .. } => (end == End::Gave).then(|| What::Read {
                what: format!(
                    "what {} of {} may be",
                    fit(argument, NAME_MOST),
                    fit(action, NAME_MOST),
                ),
            }),
            Kind::Call(_) | Kind::Watch { .. } | Kind::Prompt { .. } => Some(What::Call {
                action: self.called().map_or_default(|(action, _)| action.to_owned()),
                arguments: self.summary(state, now),
                targets: self.touched.clone(),
                answer,
                end,
                said: if self.is_untold(&state.catalog) { Said::Nothing } else { Said::AtEnd },
            }),
            Kind::Work(_) => None,
        }
    }
}

/// Whether nobody was asked about `what`, which came of `open`, and it changed
/// nothing: a client may have as many of those as it likes.
fn is_quiet(open: &Open, catalog: &Catalog, what: &What) -> bool {
    match what {
        What::Read { .. } | What::Access { answer: None, .. } => true,
        What::Call { answer: None, targets, end, said: Said::AtEnd, .. } => {
            let ran = matches!(end, End::Done { .. });
            !(targets.iter().any(|item| item.changed) || ran && open.may_change(catalog))
        }
        _ => false,
    }
}

impl Calls {
    fn write(&mut self, state: &mut State, by: By, app: Option<InApp>, what: What, now: Now) {
        let written = state.log.write(Record { at: now.wall, by, app, what });
        self.wrote(state, written);
    }

    /// The same of what [`is_quiet`].
    fn write_quiet(&mut self, state: &mut State, by: By, app: Option<InApp>, what: What, now: Now) {
        let written = state.log.write_quiet(Record { at: now.wall, by, app, what }, now);
        self.wrote(state, written);
    }

    fn wrote(&mut self, state: &mut State, written: io::Result<()>) {
        match written {
            Ok(()) => self.unlogged = false,
            Err(error) => {
                // It is written once it can be. A disk that is full stays
                // so for a while, and each call would say it.
                if !std::mem::replace(&mut self.unlogged, true) {
                    let why = format!("the log cannot be written: {error}");
                    state.does.push(Does::Report { why });
                }
            }
        }
    }

    /// `open`, which is out of the table, ended as `end` says.
    pub(super) fn note_end(&mut self, state: &mut State, open: &Open, end: End, now: Now) {
        // A subscription was logged as it came to stand. Its end is news
        // only if it is what the person answered.
        if open.stood && open.answer.is_none() {
            return;
        }
        let Some(what) = open.record(state, end, now) else { return };
        let by = state.by(&open.who);
        self.keep_untold(open, &by, &what);
        let app = open.chose.as_ref().or(open.app.as_ref());
        let app = app.map(|app| in_app(&state.catalog, app));
        if is_quiet(open, &state.catalog, &what) {
            return self.write_quiet(state, by, app, what, now);
        }
        self.write(state, by, app, what, now);
    }

    /// Keeps the command `open` that was called `by` a client, of which `what`
    /// is logged, for when its app says what it touched, if it has not and is
    /// still there.
    fn keep_untold(&mut self, open: &Open, by: &By, what: &What) {
        let What::Call { action, end, said: Said::Nothing, .. } = what else { return };
        let peer = open.app.as_ref().and_then(|app| self.apps.get_mut(app));
        if let (Some(call), Some(peer)) = (open.untold, peer) {
            let (action, end) = (action.clone(), end.clone());
            peer.untold.insert(call, Untold { by: by.clone(), action, end });
            if peer.untold.len() > BEGAN_MOST {
                peer.untold.pop_first();
            }
        }
    }

    /// `app` says how the call `call` ended and what it touched, of which
    /// no open one waits to hear. It is logged if the record of that call
    /// has no word on it.
    pub(super) fn note_late(
        &mut self,
        state: &mut State,
        app: &AppKey,
        call: CallNumber,
        (end, items): (Ended, Vec<Touched>),
        now: Now,
    ) {
        let untold = self.apps.get_mut(app).and_then(|peer| peer.untold.remove(&call));
        let Some(Untold { by, action, end: given_up }) = untold else { return };
        let what = What::Call {
            action,
            arguments: Vec::new(),
            targets: touched(&state.catalog, app, items),
            answer: None,
            end: end_of(end, &given_up),
            said: Said::Later,
        };
        let app = in_app(&state.catalog, app);
        self.write(state, by, Some(app), what, now);
    }

    /// The subscription `number` stands, or stands again after the person
    /// was asked.
    pub(super) fn note_stands(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get_mut(&number) else { return };
        if open.stood && open.answer.is_none() {
            return;
        }
        let Some(what) = open.record(state, End::Gave, now) else { return };
        let is_quiet = is_quiet(open, &state.catalog, &what);
        open.answer = None;
        let (by, app) = (state.by(&open.who), open.app.as_ref());
        let app = app.map(|app| in_app(&state.catalog, app));
        if is_quiet {
            return self.write_quiet(state, by, app, what, now);
        }
        self.write(state, by, app, what, now);
    }

    /// The client of the subscription `number` hears of a change, which is a
    /// read of its own when it is to what is the person's.
    pub(super) fn note_change(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        let (Kind::Watch { address, .. }, Some(app)) = (&open.kind, &open.app) else { return };
        if open.is_personal(&state.catalog) {
            let what = What::Read { what: format!("that {address} changed") };
            let (by, app) = (state.by(&open.who), in_app(&state.catalog, app));
            self.write_quiet(state, by, Some(app), what, now);
        }
    }

    /// The person said yes to a first card of the open one `number`, which
    /// goes on: what they said is in no other record.
    pub(super) fn note_first(
        &mut self,
        state: &mut State,
        number: Number,
        needs: &Needs,
        answer: Answer,
        now: Now,
    ) {
        let Some(open) = self.open.get_mut(&number) else { return };
        open.answer = None;
        let (asked, app) = match needs {
            Needs::Use { .. } => ("to use the person's apps".to_owned(), None),
            _ => ("to use the app".to_owned(), open.app.as_ref()),
        };
        let app = app.map(|app| in_app(&state.catalog, app));
        let by = state.by(&open.who);
        self.write(state, by, app, What::Card { asked, answer: answer.into() }, now);
    }

    /// The person answered the card of the open one `number`, if an app
    /// asked for it: a client's own call has the answer in its record.
    pub(super) fn note_work(
        &mut self,
        state: &mut State,
        number: Number,
        answer: Answer,
        now: Now,
    ) {
        let Some(open) = self.open.get(&number) else { return };
        let (Kind::Work(work), Some(app)) = (&open.kind, &open.app) else { return };
        let (by, asked) = match &work.held {
            Held::Command { action, shown, .. } | Held::PageCommand { action, shown, .. } => {
                (state.by(&open.who), format!("{action}: {}", sentence(&shown.says)))
            }
            Held::Link { address, .. } | Held::PageLink { address, .. } => {
                (state.by(&open.who), format!("to open {address}"))
            }
            Held::Marked { wants, address, .. } => {
                // What the card says of the marks, which may be others since.
                let kept = match &open.stage {
                    Stage::Card { about, .. } => match &**about {
                        About::Own(own) => &own.marks[..],
                        _ => &[],
                    },
                    _ => &[],
                };
                let items = kept.iter().map(|kept| {
                    let who = marks::name(&kept.mark);
                    format!("{}, which {who} changed", kept.mark.item)
                });
                let items: Vec<String> = items.collect();
                let address =
                    address.as_ref().map_or_default(|address| format!(" {address}, after"));
                (By::App, format!("{wants:?}:{address} {}", items.join("; ")))
            }
        };
        let app = in_app(&state.catalog, app);
        self.write(state, by, Some(app), What::Card { asked, answer: answer.into() }, now);
    }

    /// The calls of `client` that were refused as too many in the last
    /// while: one record for all of them.
    pub(super) fn note_refused(&mut self, state: &mut State, client: ClientNumber, now: Now) {
        let Some(refused) = self.refused.remove(&client) else { return };
        self.due.remove(&(refused.until, Due::Refused(client)));
        let what = format!("{} calls, refused as too many came at once", refused.calls);
        let by = state.by(&refused.who);
        self.write(state, by, None, What::Lost { what }, now);
    }

    /// What `who` had relaxed in `app` ended with an administrator's
    /// prompt.
    pub(super) fn note_elevated(&mut self, state: &mut State, who: &Named, app: &AppKey, now: Now) {
        let app = in_app(&state.catalog, app);
        let what = format!("what {} may do in {} with no card", who.name, app.name);
        self.write(state, By::Service, Some(app), What::TakenBack { what }, now);
    }

    /// `app` says what a chain of a client's or a page's did, or was
    /// refused. It is a client's only if the app ran that client's command,
    /// and the app's own where two clients of one name called it.
    pub(super) fn note_chain(&mut self, state: &mut State, app: &AppKey, noted: Noted, now: Now) {
        let Some(peer) = self.apps.get_mut(app) else { return };
        if peer.noted.0 + MINUTE <= now.tick {
            peer.noted = (now.tick, 0);
        }
        peer.noted.1 = peer.noted.1.saturating_add(1);
        let count = peer.noted.1;
        if count > NOTED_MOST + 1 {
            return;
        }
        let by = match &noted.by {
            NotedBy::Client { name } => peer.caller(name, &noted.first).map(|who| state.by(who)),
            NotedBy::Page { site } => {
                let page = Identity::Page { app: app.clone(), site: site.clone() };
                Some(By::Client {
                    name: fit(site, NAME_MOST),
                    owner: Owner::App(app.clone()),
                    key: state.clients.key(&page),
                })
            }
            NotedBy::Program { .. } => None,
        };
        let what = if count > NOTED_MOST {
            What::Lost { what: format!("more than {NOTED_MOST} notes of its chains in a minute") }
        } else {
            What::Chain { first: noted.first, action: noted.action, what: noted.what }
        };
        let app = in_app(&state.catalog, app);
        let by = by.unwrap_or(By::App);
        // That there were more is said once in a minute, whatever was counted.
        if let What::Lost { .. } = what {
            return self.write(state, by, Some(app), what, now);
        }
        self.write_quiet(state, by, Some(app), what, now);
    }
}

fn sentence(pieces: &[Piece]) -> String {
    let texts = pieces.iter().map(|piece| match piece {
        Piece::Words(text) | Piece::Name(text) => text.as_str(),
    });
    texts.collect()
}
