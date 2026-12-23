// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person can look at and take back: `actions` lists it, and
//! names what is to go by the same [`Which`].

use serde::{Deserialize, Serialize};

use super::access::Granted;
use super::{Against, Covers, Grants};
use crate::who::{AppKey, Identity};

/// One thing the person decided.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "which", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Which {
    /// That a client may use apps at all. Without it, it has none.
    Use {
        /// The client.
        client: Identity,
    },
    /// That a client may use an app.
    Grant {
        /// The client.
        client: Identity,
        /// The app.
        app: AppKey,
    },
    /// That a client may call an action with no card.
    Relaxed {
        /// The client.
        client: Identity,
        /// The app.
        app: AppKey,
        /// The action's ID.
        action: String,
        /// The address of the one resource of it, for a subscription.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource: Option<String>,
    },
    /// That what a client changed may always go out.
    Always {
        /// The client.
        client: Identity,
        /// The app.
        app: AppKey,
        /// The ID of the command it changed it through.
        action: String,
        /// The identifier of `uses` for how it goes out.
        sends: String,
    },
    /// A kept no.
    No {
        /// Against whom.
        against: Against,
        /// What it covers.
        covers: Covers,
    },
}

/// One thing the person decided, as a list shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    /// What it is.
    pub which: Which,
    /// What the client is called.
    pub client: String,
    /// The app's name, empty for what is about no app.
    pub app: String,
    /// When the person decided it, in seconds since 1970.
    pub at: u64,
    /// When the client last used it, for a grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<u64>,
}

impl Grants {
    /// Everything there is to take back: each client's grants and relaxed
    /// answers, and then the kept noes.
    pub fn list(&self) -> Vec<Listed> {
        let mut list = Vec::new();
        for (client, access) in &self.clients {
            let Some(at) = access.uses_apps else { continue };
            list.push(Listed {
                which: Which::Use { client: client.clone() },
                client: access.name.clone(),
                app: String::new(),
                at,
                used: Some(access.called),
            });
            list.extend(access.apps.iter().flat_map(|granted| {
                of_app(client, granted)
                    .map(|(which, at, used)| Listed {
                        which,
                        client: access.name.clone(),
                        app: granted.name.clone(),
                        at,
                        used,
                    })
                    .collect::<Vec<_>>()
            }));
        }
        list.extend(self.noes.0.iter().map(|no| Listed {
            which: Which::No { against: no.against.clone(), covers: no.covers.clone() },
            client: no.client.clone(),
            app: no.app.clone(),
            at: no.at,
            used: None,
        }));
        list
    }

    /// The person takes `which` back. Returns whether it was there. The
    /// client's open calls of an app it lost are the caller's to end.
    pub fn take_back(&mut self, which: &Which) -> bool {
        let taken = match which {
            Which::Use { client } => self.clients.get_mut(client).is_some_and(|access| {
                let used = access.uses_apps.is_some();
                access.take_back();
                used
            }),
            Which::Grant { client, app } => self
                .clients
                .get_mut(client)
                .is_some_and(|access| took(&mut access.apps, |granted| granted.app == *app)),
            Which::Relaxed { client, app, action, resource } => {
                self.granted_to(client, app).is_some_and(|granted| {
                    took(&mut granted.relaxed, |one| {
                        one.action == *action && one.resource == *resource
                    })
                })
            }
            Which::Always { client, app, action, sends } => {
                self.granted_to(client, app).is_some_and(|granted| {
                    took(&mut granted.always, |one| one.action == *action && one.sends == *sends)
                })
            }
            Which::No { against, covers } => {
                took(&mut self.noes.0, |no| no.against == *against && no.covers == *covers)
            }
        };
        self.unsaved |= taken;
        taken
    }

    fn granted_to(&mut self, client: &Identity, app: &AppKey) -> Option<&mut Granted> {
        self.clients.get_mut(client)?.app(app)
    }
}

/// A grant of `client`'s, and what is relaxed for it: each with when the
/// person decided it, and a grant with when it was used.
fn of_app<'a>(
    client: &'a Identity,
    granted: &'a Granted,
) -> impl Iterator<Item = (Which, u64, Option<u64>)> + 'a {
    let grant = Which::Grant { client: client.clone(), app: granted.app.clone() };
    let relaxed = granted.relaxed.iter().map(|one| {
        let which = Which::Relaxed {
            client: client.clone(),
            app: granted.app.clone(),
            action: one.action.clone(),
            resource: one.resource.clone(),
        };
        (which, one.at, None)
    });
    let always = granted.always.iter().map(|one| {
        let which = Which::Always {
            client: client.clone(),
            app: granted.app.clone(),
            action: one.action.clone(),
            sends: one.sends.clone(),
        };
        (which, one.at, None)
    });
    std::iter::once((grant, granted.at, Some(granted.used))).chain(relaxed).chain(always)
}

/// Takes what is `gone` out of `list`, and says whether there was any.
fn took<T>(list: &mut Vec<T>, gone: impl Fn(&T) -> bool) -> bool {
    let before = list.len();
    list.retain(|one| !gone(one));
    list.len() < before
}
