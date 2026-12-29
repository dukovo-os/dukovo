// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients can do with the settings: find one, read it, change some
//! of them, show one to the person, and take back what they changed.
//!
//! A person lets a client use Settings as they let it use an app
//! (actionsd(8)). There are five actions and not one for each setting, since a
//! client that got hundreds would be slow and confused. What a client may do
//! with a setting is its class ([`crate::ai`]), and the strictest of a call
//! counts for all of it.
//!
//! A setting that is never offered is not there for a client: every way to it
//! goes through [`Clients::offered`], which gives nothing for it as for a name
//! that never was one, after the same work and with the same words.
//!
//! No window is needed. A change is written to the person's files and noted
//! as the client's, and a window that is open shows it, as it shows any change
//! of the files. If a client is told that somebody changed a setting since,
//! the file held something else than the card said when the person answered.

use std::cell::OnceCell;
use std::collections::BTreeSet;

use dukui::prelude::*;
use dukui::{ActsOn, Arguments, Origin, Stricter};
use serde_json::{Value, json};
use settings_file::lately::{self, Note, Who};

use crate::ai::{Ai, Can, Setting, settings};
use crate::change::{self, NotSet, Sets};
use crate::changed::{in_effect, setting_of};
use crate::key::Key;
use crate::last::Last;
use crate::pages::Page;
use crate::search::nearest;
use crate::store::{FILTER, FILTERS_ON, Store, StoreCommand};
use crate::window::Frame;

/// The most settings that one call changes or reads: as many as a person reads
/// on one card.
const MOST: usize = 20;

/// The most settings that one search gives. A client reads them all, and what
/// is further down is seldom what it looked for.
const FOUND_MOST: usize = 12;

/// The most characters of a search or of a name that are looked at, more than
/// any setting's has.
const ASKED_MOST: usize = 200;

/// The most words of a search that are looked for, each of which reads every
/// setting: a client that says more than this describes no setting.
const WORDS_MOST: usize = 10;

/// What a client may do with a setting that it found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, QueryValue)]
pub enum ClientMay {
    /// Change it, as the person let the client.
    Change,
    /// Change it, after a question each time.
    ChangeAfterAsking,
    /// Show it to the person, who changes it.
    ShowOnly,
    /// Only show it: a manager set it for good.
    Nothing,
}

/// A setting that was found.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientSetting {
    /// Its name for the other actions.
    pub setting: String,
    /// What the person sees it called.
    pub title: String,
    /// The page it is on.
    pub page: String,
    /// What it can be.
    pub takes: String,
    /// What you may do with it.
    pub may: ClientMay,
    /// What it is; none where settings.get tells it after a question.
    pub now: Option<String>,
}

/// What a setting is.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientValue {
    /// Its name.
    pub setting: String,
    /// What it is, as settings.set takes it; none if only its page shows it.
    pub now: Option<String>,
}

/// What came of a change.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientChange {
    /// The numbers of the change, by which settings.undo takes it back.
    pub changes: Vec<u64>,
}

/// A setting and what it is to be.
#[derive(Clone, Debug, PartialEq, CommandArg)]
pub struct NewValue {
    /// Its name, as settings.find gave it.
    pub setting: String,
    /// What it is to be, as settings.find says that it takes it.
    pub value: String,
}

/// What a client can do with the settings.
#[derive(Commands)]
#[commands(prefix = "settings", model = Clients)]
pub enum SettingsCommand {
    /// Changes settings, all of them or none.
    #[command(local, returns = ClientChange)]
    Set {
        /// 1 to 20 settings.
        settings: Vec<NewValue>,
    },
    /// Opens the page of a setting for the person to change it.
    #[command(local)]
    Show {
        /// Its name.
        setting: String,
    },
    /// Takes back what you changed, unless somebody changed it since.
    #[command(local, returns = ClientChange)]
    Undo {
        /// The numbers that settings.set gave.
        changes: Vec<u64>,
    },
    /// The files were written, or not, and why.
    #[command(internal)]
    Wrote(Result<Vec<u64>, Text>),
}

/// The settings, as AI clients can use them.
pub struct Clients {
    store: Shared<Store>,
    /// Every setting of the pages, once a client asked for one.
    all: OnceCell<Vec<Setting>>,
}

/// One setting that a call changes.
struct Changes<'a> {
    its: &'a Setting,
    key: Key,
    from: Value,
    to: Value,
}

impl Clients {
    /// The settings of `store`.
    #[must_use]
    pub fn new(store: Shared<Store>) -> Clients {
        Clients { store, all: OnceCell::new() }
    }

    fn all(&self) -> &[Setting] {
        self.all.get_or_init(settings)
    }

    /// The setting of the name `name`, if a client may know of it: the one
    /// way to a setting from what a client says.
    fn offered(&self, name: &str) -> Option<&Setting> {
        let store = self.store.get();
        self.all().iter().filter(|its| its.is_offered(&store)).find(|its| its.name == name)
    }

    /// What `settings` would change, or why none of it can be: each is one
    /// that is offered, that no manager fixed and that takes the value.
    fn changes(&self, settings: &[NewValue]) -> Result<Vec<Changes<'_>>, CommandState> {
        if settings.is_empty() || settings.len() > MOST {
            return Err(CommandState::unavailable(t!("client-how-many", most = MOST as u32)));
        }
        let no = |why| Err(CommandState::unavailable(why));
        let mut names = BTreeSet::new();
        let mut changes = Vec::new();
        for NewValue { setting, value } in settings {
            let Some(its) = self.offered(setting) else {
                return Err(CommandState::gone(t!("client-none")));
            };
            if !names.insert(&its.name) {
                return no(t!("client-twice", setting = Text::data(&its.name)));
            }
            let (Some(key), false) =
                (its.key, its.ai == Ai::Read || matches!(its.can, Can::ByHand))
            else {
                return no(t!("client-by-hand", title = its.title.clone()));
            };
            let store = self.store.get();
            if store.is_fixed(key) {
                return no(t!("client-fixed"));
            }
            let Some(to) = its.can.read(key, value) else {
                let takes = Text::data(&its.can.takes());
                return no(t!("client-takes", setting = Text::data(&its.name), takes = takes));
            };
            changes.push(Changes { its, key, from: store.value(key), to });
        }
        if changes.iter().all(|change| change.its.can.now(&change.from) == change.to) {
            return no(t!("client-is-so"));
        }
        Ok(changes)
    }

    /// Says one setting's change on the card, and how strictly it is asked
    /// about.
    fn say(its: &Setting, from: &Value, to: &Value, on: &mut ActsOn) {
        let words = t!("client-from-to", from = its.can.said(from), to = its.can.said(to));
        on.text(its.called.clone(), words);
        if its.class(from, to) > Ai::Change {
            on.stricter(Stricter::AlwaysAsked);
        }
    }

    /// `its` as a search tells of it.
    fn told(its: &Setting, store: &Store) -> ClientSetting {
        let by_hand = its.ai == Ai::Read || matches!(its.can, Can::ByHand);
        let may = if its.key.is_some_and(|key| store.is_fixed(key)) {
            ClientMay::Nothing
        } else if by_hand {
            ClientMay::ShowOnly
        } else if its.ai == Ai::Ask {
            ClientMay::ChangeAfterAsking
        } else {
            ClientMay::Change
        };
        let page =
            Page::named(its.page).map_or_else(String::new, |page| (page.title)().in_english());
        ClientSetting {
            setting: its.name.clone(),
            // Without the marks that keep the direction of each part apart on
            // the screen.
            title: its.called.in_english().replace(['\u{2068}', '\u{2069}'], ""),
            page,
            takes: its.can.takes(),
            may,
            now: now(its, store).filter(|_| !its.reads),
        }
    }

    /// The notes `changes`, if each is a client's: whose it is comes out as it
    /// is taken back.
    fn notes(&self, changes: &[u64]) -> Option<Vec<Note>> {
        let store = self.store.get();
        let notes = store.lately().notes();
        let of = |number: &u64| {
            let note = notes.iter().find(|note| note.number == *number)?;
            matches!(note.who, Who::Client { .. }).then(|| note.clone())
        };
        changes.iter().map(of).collect()
    }

    /// What taking `notes` back changes: each setting with what it is and what
    /// it goes back to. One that somebody changed since is not there.
    fn backs(&self, notes: &[Note]) -> Vec<(&Setting, Value, Value)> {
        let store = self.store.get();
        let mut backs: Vec<(&Setting, Value, Value)> = Vec::new();
        for note in notes {
            for changed in &note.keys {
                let Some(values) = &changed.values else { continue };
                let Some((its, key)) = setting_of(self.all(), note.file, &changed.key) else {
                    continue;
                };
                let (from, to) = in_effect(&store, key, values);
                match backs.iter_mut().find(|(other, ..)| other.name == its.name) {
                    Some((_, now, _)) => *now = to,
                    None => backs.push((its, to, from)),
                }
            }
        }
        backs.retain(|(its, now, _)| its.key.is_some_and(|key| store.value(key) == *now));
        backs
    }

    /// Who `cx` changes something for.
    fn who(cx: &ModelCx<Clients>) -> Who {
        match (cx.origin(), cx.client_key()) {
            (Origin::Client(client), Some(key)) => {
                Who::Client { key: key.to_owned(), name: client.name().to_owned() }
            }
            _ => Who::Person,
        }
    }
}

/// Why nothing was changed, for the client.
fn not_set(why: NotSet) -> Text {
    match why {
        NotSet::Since => t!("client-since"),
        NotSet::Failed(why) => t!("client-failed", why = Text::data(&why)),
    }
}

impl Model for Clients {
    type Command = SettingsCommand;

    fn declare(d: &mut Declare<Clients>) {
        d.queries();
    }

    /// Before the person is asked: a card for what cannot be done would tell
    /// them of a setting that the client does not hear of.
    fn command_state(&self, command: &SettingsCommand) -> CommandState {
        match command {
            SettingsCommand::Set { settings } => {
                self.changes(settings).err().unwrap_or_else(CommandState::available)
            }
            SettingsCommand::Show { setting } => match self.offered(setting) {
                Some(_) => CommandState::available(),
                None => CommandState::gone(t!("client-none")),
            },
            SettingsCommand::Undo { changes } => {
                if changes.is_empty() || changes.len() > MOST {
                    let why = t!("client-how-many", most = MOST as u32);
                    return CommandState::unavailable(why);
                }
                match self.notes(changes) {
                    None => CommandState::gone(t!("client-no-change")),
                    Some(notes) if self.backs(&notes).is_empty() => {
                        CommandState::gone(t!("client-changed-since"))
                    }
                    Some(_) => CommandState::available(),
                }
            }
            SettingsCommand::Wrote(_) => CommandState::available(),
        }
    }

    fn acts_on(&self, command: &SettingsCommand, on: &mut ActsOn) {
        match command {
            SettingsCommand::Set { settings } => {
                on.instead_of("settings");
                for Changes { its, from, to, .. } in self.changes(settings).unwrap_or_default() {
                    Clients::say(its, &from, &to, on);
                }
            }
            SettingsCommand::Show { setting } => {
                if let Some(its) = self.offered(setting) {
                    on.instead_of("setting");
                    on.text(t!("settings"), its.called.clone());
                }
            }
            SettingsCommand::Undo { changes } => {
                on.instead_of("changes");
                let notes = self.notes(changes).unwrap_or_default();
                for (its, from, to) in self.backs(&notes) {
                    Clients::say(its, &from, &to, on);
                }
            }
            SettingsCommand::Wrote(_) => {}
        }
    }

    /// Which aids a person uses says something of them, so a client that wants
    /// to know what they are set to is asked about.
    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn) {
        if query != "settings.get" {
            return;
        }
        let names = arguments.get("settings").and_then(Value::as_array).into_iter().flatten();
        let mut asked = names.filter_map(Value::as_str).filter_map(|name| self.offered(name));
        if asked.any(|its| its.reads) {
            on.stricter(Stricter::Reads);
        }
    }

    fn run(&mut self, command: SettingsCommand, cx: &mut ModelCx<Clients>) {
        match command {
            SettingsCommand::Set { settings } => {
                let mut sets: Vec<Sets> = match self.changes(&settings) {
                    Ok(changes) => changes
                        .into_iter()
                        .map(|Changes { key, from, to, .. }| Sets { key, from, to })
                        .collect(),
                    // It could when the person was asked.
                    Err(_) => return cx.fail(t!("client-since")),
                };
                let store = self.store.get();
                // A filter that is chosen is to show, as from its row.
                if sets.iter().any(|set| set.key == FILTER && set.to != "none") {
                    let from = store.value(FILTERS_ON);
                    sets.push(Sets { key: FILTERS_ON, from, to: json!(true) });
                }
                let (files, built, who) = (store.at().clone(), store.as_built(), Clients::who(cx));
                let work = move || change::set_all(&files, &built, &sets, &who).map_err(not_set);
                cx.spawn_blocking(work, SettingsCommand::Wrote);
            }
            SettingsCommand::Undo { changes } => {
                let (home, who) = (self.store.get().home().to_owned(), Clients::who(cx));
                let work = move || match lately::put_back(&home, &changes, &who, change::now()) {
                    Ok(done) if done.back.is_empty() => Err(t!("client-changed-since")),
                    Ok(_) => Ok(Vec::new()),
                    // With the same words for one that is another's.
                    Err(_) => Err(t!("client-no-change")),
                };
                cx.spawn_blocking(work, SettingsCommand::Wrote);
            }
            SettingsCommand::Show { setting } => {
                let Some((page, row)) = self.offered(&setting).map(|its| (its.page, its.row))
                else {
                    return cx.fail(t!("client-none"));
                };
                cx.send(&self.store, StoreCommand::Lead(page, row));
                cx.open_window(Frame::window(self.store.clone(), Shared::<Last>::of_app()));
            }
            SettingsCommand::Wrote(done) => {
                cx.send(&self.store, StoreCommand::Reread);
                match done {
                    Ok(changes) => cx.reply(ClientChange { changes }),
                    Err(why) => cx.fail(why),
                }
            }
        }
    }
}

#[queries]
impl Clients {
    /// Finds settings by words, such as "text size": what each can be, what
    /// you may do with it, and mostly what it is now.
    #[query(local)]
    fn find(&self, words: String) -> Result<Vec<ClientSetting>, Text> {
        let mut words = words;
        if let Some((end, _)) = words.char_indices().nth(ASKED_MOST) {
            words.truncate(end);
        }
        let asked: Vec<&str> = words.split_whitespace().take(WORDS_MOST).collect();
        if asked.is_empty() {
            return Err(t!("client-no-words"));
        }
        let store = self.store.get();
        let offered = self.all().iter().filter(|its| its.is_offered(&store));
        let found = nearest(&asked, offered).into_iter().take(FOUND_MOST);
        Ok(found.map(|its| Clients::told(its, &store)).collect())
    }

    /// What settings are now.
    #[query(local)]
    fn get(&self, settings: Vec<String>) -> Result<Vec<ClientValue>, Text> {
        if settings.is_empty() || settings.len() > MOST {
            return Err(t!("client-how-many", most = MOST as u32));
        }
        let store = self.store.get();
        let one = |name: String| {
            let its = self.offered(&name).ok_or_else(|| t!("client-none"))?;
            Ok(ClientValue { setting: its.name.clone(), now: now(its, &store) })
        };
        settings.into_iter().map(one).collect()
    }
}

/// What `its` is, unless only its page shows it.
fn now(its: &Setting, store: &Store) -> Option<String> {
    let shows = !matches!(its.can, Can::ByHand);
    shows.then(|| its.can.plain(&its.now(store)))
}

#[cfg(test)]
mod tests;
