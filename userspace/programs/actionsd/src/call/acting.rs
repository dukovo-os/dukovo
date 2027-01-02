// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person sees of clients while they act: the line of each in the
//! status area, and the marks on the windows their calls are for.

use std::collections::{BTreeMap, BTreeSet};

use window_protocols::consent::{CLIENTS_MOST, TEXT_MOST};

use super::fit;
use crate::catalog::Catalog;
use crate::state::{ClientNumber, Does, State};
use crate::who::AppKey;

/// How many apps a line names before it counts the others.
const NAMED_MOST: usize = 3;

/// What a client does with an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Doing {
    /// It calls it.
    Uses,
    /// It is told of its changes.
    Follows,
    /// The app runs for it, with no window.
    Keeps,
}

/// What every client does.
#[derive(Debug, Default)]
pub(super) struct Acting {
    clients: BTreeMap<ClientNumber, Acts>,
    /// The lines the window server has.
    said: BTreeMap<ClientNumber, String>,
    /// The clients whose line may be another.
    turned: BTreeSet<ClientNumber>,
    /// How many calls of a client's are for a window.
    windows: BTreeMap<(ClientNumber, u64, u32), usize>,
    /// The marks on windows that came and went.
    marks: Vec<Does>,
}

#[derive(Debug, Default)]
struct Acts {
    name: String,
    /// How many times it does each thing.
    doing: BTreeMap<(Doing, AppKey), usize>,
}

impl Acting {
    /// The app that `client` works in now, if it does: one that it calls
    /// before one that it only follows.
    pub(super) fn works_in(&self, client: ClientNumber) -> Option<&AppKey> {
        self.clients.get(&client)?.doing.keys().next().map(|(_, app)| app)
    }

    /// `client`, whose name is `name`, does one of `does` more and one of
    /// `did` less.
    pub(super) fn turn(
        &mut self,
        client: ClientNumber,
        name: &str,
        did: Option<(Doing, AppKey)>,
        does: Option<(Doing, AppKey)>,
    ) {
        if client == 0 || did == does {
            return;
        }
        let acts = self.clients.entry(client).or_default();
        if acts.name.is_empty() {
            name.clone_into(&mut acts.name);
        }
        if let Some(does) = does {
            *acts.doing.entry(does).or_default() += 1;
        }
        if let Some(did) = did
            && let Some(count) = acts.doing.get_mut(&did)
        {
            *count -= 1;
            if *count == 0 {
                acts.doing.remove(&did);
            }
        }
        if acts.doing.is_empty() {
            self.clients.remove(&client);
        }
        self.turned.insert(client);
    }

    /// A call of `client`'s is for the `window` of a process.
    pub(super) fn act(&mut self, client: ClientNumber, (process, surface): (u64, u32)) {
        let count = self.windows.entry((client, process, surface)).or_default();
        *count += 1;
        if *count == 1 {
            self.marks.push(Does::Acts { client, process, surface });
        }
    }

    /// A call of `client`'s for that window is over.
    pub(super) fn done(&mut self, client: ClientNumber, (process, surface): (u64, u32)) {
        let of = (client, process, surface);
        let Some(count) = self.windows.get_mut(&of) else { return };
        *count -= 1;
        if *count == 0 {
            self.windows.remove(&of);
            self.marks.push(Does::Done { client, process, surface });
        }
    }

    /// Has the window server show what is another since the last time. A
    /// client is named before its windows are marked, and goes after.
    pub(super) fn say(&mut self, state: &mut State) {
        let turned = std::mem::take(&mut self.turned);
        let gone = turned.iter().filter(|client| !self.clients.contains_key(client));
        let gone: Vec<ClientNumber> =
            gone.filter(|client| self.said.contains_key(client)).copied().collect();
        for client in turned {
            self.say_one(state, client);
        }
        state.does.append(&mut self.marks);
        if gone.is_empty() {
            return;
        }
        for client in gone {
            self.said.remove(&client);
            state.does.push(Does::ClientGone { client });
        }
        // One there was no room for has it now.
        let unsaid = self.clients.keys().filter(|client| !self.said.contains_key(client));
        for client in unsaid.copied().collect::<Vec<_>>() {
            self.say_one(state, client);
        }
    }

    #[cfg(test)]
    pub(super) fn named(&self) -> usize {
        self.said.len()
    }

    fn say_one(&mut self, state: &mut State, client: ClientNumber) {
        let Some(acts) = self.clients.get(&client) else { return };
        let is_said = self.said.contains_key(&client);
        if !is_said && self.said.len() >= CLIENTS_MOST {
            return;
        }
        let doing = fit(&doing(&state.catalog, &acts.doing), TEXT_MOST);
        if self.said.get(&client) != Some(&doing) {
            let name = fit(&super::card::name(&acts.name), TEXT_MOST);
            state.does.push(Does::Client { client, name, doing: doing.clone() });
            if !is_said && let Some(named) = state.clients.get(client).map(|its| &its.named) {
                let key = state.clients.key(&named.identity);
                state.does.push(Does::ClientKey { client, key });
            }
            self.said.insert(client, doing);
        }
    }
}

/// The line that says what a client does, such as "Using Notes and Mail;
/// following changes in Calendar".
fn doing(catalog: &Catalog, doing: &BTreeMap<(Doing, AppKey), usize>) -> String {
    let apps = |what: Doing| {
        let of = doing.keys().filter(move |(does, _)| *does == what);
        of.map(|(_, app)| catalog.app(app).map_or(app.id.as_str(), |app| app.name.as_str()))
            .collect::<Vec<_>>()
    };
    let parts = [
        (apps(Doing::Uses), uses as fn(&str) -> String),
        (apps(Doing::Follows), follows),
        (apps(Doing::Keeps), keeps),
    ];
    let parts = parts.iter().filter(|(apps, _)| !apps.is_empty());
    let line: Vec<String> = parts.map(|(apps, says)| says(&listed(apps))).collect();
    let line = line.join("; ");
    let mut letters = line.chars();
    letters.next().map_or_default(|first| first.to_uppercase().chain(letters).collect())
}

fn uses(apps: &str) -> String {
    format!("using {apps}")
}

fn follows(apps: &str) -> String {
    format!("following changes in {apps}")
}

fn keeps(apps: &str) -> String {
    format!("keeping {apps} running")
}

/// The names of `apps`, and of many the first and how many others there
/// are.
fn listed(apps: &[&str]) -> String {
    match apps {
        [] => String::new(),
        [app] => (*app).to_owned(),
        [first @ .., last] if apps.len() <= NAMED_MOST => {
            format!("{} and {last}", first.join(", "))
        }
        _ => {
            let named = NAMED_MOST - 1;
            format!("{} and {} more", apps[..named].join(", "), apps.len() - named)
        }
    }
}
