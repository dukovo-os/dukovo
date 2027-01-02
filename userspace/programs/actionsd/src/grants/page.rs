// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What clients may do as the page of Settings about AI assistants shows it,
//! by the kinds of thing there are to do in each app, and what the person
//! loosens and tightens there.
//!
//! Whether they may was looked at before it comes here
//! ([`broker::page`](crate::broker)).

use std::collections::{BTreeMap, BTreeSet};

use actions::page::{self, Actions, Client, Kind, Loosened, TITLES_MOST, Until};
use consent::plain;
use manifest::bundle::actions::{Action, ActionKind, Class};

use super::access::{Granted, Relaxed, TYPED_FOR};
use super::{Grants, risk, terms};
use crate::catalog::{App, Catalog};
use crate::now::Now;
use crate::who::{AppKey, Identity};

/// The most apps of one client that the page has. Its answer comes in one
/// line, and nobody looks through more: `actions` lists every one.
const APPS_MOST: usize = 100;

/// The queries for which a loosened answer holds in one conversation alone,
/// each by its app's ID and its own.
type Briefly = BTreeSet<(String, String)>;

/// What is asked about `action` of `app`.
fn class(app: &App, action: &Action, briefly: &Briefly) -> page::Class {
    let holds_briefly = || briefly.contains(&(app.key.id.clone(), action.id.0.clone()));
    match action.class_at(risk(app, action)) {
        Class::Looks => page::Class::Looks,
        Class::Reads | Class::Changes if holds_briefly() => page::Class::EachConversation,
        Class::Reads => page::Class::Reads,
        Class::Changes => page::Class::Changes,
        Class::AlwaysAsked => page::Class::AlwaysAsked,
        Class::NeverOffered => page::Class::NeverOffered,
    }
}

/// What a client can call in `app`. A prompt is the person's to choose in the
/// client, and is asked about by what it reads.
fn calls(app: &App) -> impl Iterator<Item = &Action> {
    app.actions.list.iter().filter(|action| action.kind != ActionKind::Prompt)
}

impl Grants {
    /// Whether each change is asked about, also one that the person said not
    /// to ask about.
    pub fn asks_each(&self) -> bool {
        self.asks_each
    }

    /// The person has each change asked about, or not. Returns whether that
    /// is another than it was.
    pub fn ask_each(&mut self, on: bool) -> bool {
        let turned = self.asks_each != on;
        self.asks_each = on;
        self.unsaved |= turned;
        turned
    }

    /// The clients that may use apps.
    pub fn who(&self) -> impl Iterator<Item = &Identity> {
        let clients = self.clients.iter().filter(|(_, access)| access.uses_apps.is_some());
        clients.map(|(who, _)| who)
    }

    /// The clients that may use apps, each without what the grants do not
    /// know: its key, its name as it is told apart, and what it does and did.
    pub fn page(&self, catalog: &Catalog, briefly: &Briefly, now: Now) -> Vec<(&Identity, Client)> {
        let clients = self.clients.iter().filter(|(_, access)| access.uses_apps.is_some());
        let client = |(identity, access): (&_, &super::Access)| Client {
            key: String::new(),
            name: plain(&access.name),
            kind: kind(identity, catalog),
            works: None,
            today: 0,
            used: access.called,
            apps: access
                .apps
                .iter()
                .take(APPS_MOST)
                .map(|granted| shown(identity, granted, catalog, briefly, now))
                .collect(),
            done: Vec::new(),
        };
        clients.map(|(identity, access)| (identity, client((identity, access)))).collect()
    }

    /// Has the client `who` ask about nothing of `class` in `app` again.
    /// Returns whether there was anything to loosen: the client has the app,
    /// and the app something of a class that the person may loosen.
    pub fn loosen(
        &mut self,
        who: &Identity,
        app: &App,
        class: page::Class,
        briefly: &Briefly,
        now: Now,
    ) -> bool {
        if !matches!(class, page::Class::Reads | page::Class::Changes) {
            return false;
        }
        let access = self.clients.get_mut(who).filter(|access| access.uses_apps.is_some());
        let Some(granted) = access.and_then(|access| access.app(&app.key)) else { return false };
        let mut any = false;
        for action in calls(app).filter(|action| self::class(app, action, briefly) == class) {
            granted.relax(Relaxed {
                action: action.id.0.clone(),
                resource: None,
                terms: terms(app, action),
                at: now.wall,
                tick: now.tick,
                conversation: None,
                read_since: false,
            });
            any = true;
        }
        self.unsaved |= any && who.lasts();
        any
    }

    /// Has the client `who` ask again about what is of `class` in `app`.
    pub fn tighten(&mut self, who: &Identity, app: &App, class: page::Class, briefly: &Briefly) {
        let access = self.clients.get_mut(who);
        let Some(granted) = access.and_then(|access| access.app(&app.key)) else { return };
        let is_of = |id: &str| {
            app.action(id).is_none_or(|action| self::class(app, action, briefly) == class)
        };
        granted.relaxed.retain(|relaxed| !is_of(&relaxed.action));
        granted.always.retain(|always| !is_of(&always.action));
        self.unsaved |= who.lasts();
    }

    /// Has the client `who` ask again about everything.
    pub fn tighten_all(&mut self, who: &Identity) {
        if let Some(access) = self.clients.get_mut(who) {
            access.unrelax();
            self.unsaved |= who.lasts();
        }
    }
}

fn kind(identity: &Identity, catalog: &Catalog) -> Kind {
    let name = |app: &AppKey| plain(catalog.name(app).unwrap_or(&app.id));
    match identity {
        // A page is asked about each time, so that no grant is one's.
        Identity::App(app) | Identity::Page { app, .. } => Kind::App { id: plain(&app.id) },
        Identity::Typed { .. } => Kind::Terminal,
        Identity::Process { .. } => Kind::Program,
        Identity::Plugin { app, .. } => Kind::Plugin { id: plain(&app.id), app: name(app) },
        Identity::Boxed(boxed) => Kind::Boxed {
            folders: boxed.folders.iter().map(|folder| plain(&folder.path)).collect(),
            program: boxed.program.iter().map(|word| plain(word)).collect(),
        },
    }
}

/// The app that is `granted` to `who`, with what there is to do in it now.
fn shown(
    who: &Identity,
    granted: &Granted,
    catalog: &Catalog,
    briefly: &Briefly,
    now: Now,
) -> page::App {
    let mut classes: BTreeMap<page::Class, Vec<&Action>> = BTreeMap::new();
    let app = catalog.app(&granted.app);
    for (app, action) in app.iter().flat_map(|app| calls(app).map(move |action| (app, action))) {
        classes.entry(class(app, action, briefly)).or_default().push(action);
    }
    let texts = catalog.texts(&granted.app);
    let title = |action: &&Action| plain(texts.title(&action.id.0).unwrap_or(&action.id.0));
    let classes = classes.into_iter().map(|(class, actions)| Actions {
        class,
        titles: actions.iter().take(TITLES_MOST).map(title).collect(),
        count: actions.len(),
        loosened: app.and_then(|app| loosened(who, granted, app, &actions, now)),
    });
    page::App {
        id: plain(&granted.app.id),
        name: plain(&granted.name),
        since: granted.at,
        used: granted.used,
        classes: classes.collect(),
    }
}

/// What of `actions` of `app` the client `who` does not ask about.
fn loosened(
    who: &Identity,
    granted: &Granted,
    app: &App,
    actions: &[&Action],
    now: Now,
) -> Option<Loosened> {
    let is_typed = matches!(who, Identity::Typed { .. });
    let holds = |one: &&Relaxed, action: &Action| {
        one.action == action.id.0
            && one.terms == terms(app, action)
            && (!is_typed || now.tick.saturating_sub(one.tick) < TYPED_FOR)
    };
    let of = actions.iter().filter_map(|action| {
        let mut of = granted.relaxed.iter().filter(|one| holds(one, action)).peekable();
        of.peek()?;
        Some(of)
    });
    let of: Vec<Vec<&Relaxed>> = of.map(Iterator::collect).collect();
    let all = || of.iter().flatten();
    let until = if all().all(|one| one.conversation.is_some()) {
        Until::ConversationEnds
    } else if is_typed {
        Until::Locks { at: all().map(|one| one.at).max()? + TYPED_FOR.as_secs() }
    } else if who.lasts() {
        Until::TakenBack
    } else {
        Until::ClientEnds
    };
    Some(Loosened { count: of.len(), since: all().map(|one| one.at).min()?, until })
}
