// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients can do with the settings: find one, read it, change some
//! of them, show one to the person, and take back what they changed.
//!
//! A person lets a client use Settings as they let it use an app
//! (actionsd(8)). There are six actions and not one for each setting, since a
//! client that got hundreds would be slow and confused. What a client may do
//! with a setting is its class ([`crate::ai`]), and the strictest of a call
//! counts for all of it.
//!
//! What everyone on the computer lives with has an action of its own,
//! `settings.set-for-everyone`: that an action uses an administrator's rights
//! is true of each of its calls or of none. Its question is the system's
//! trusted prompt, which names the client and has a line for each setting,
//! with no card before it (ADR 1272), also while the person has a page unlocked:
//! a page is unlocked for their own hand. authd(8) makes the prompt's words
//! and does the plan, by its own list of the settings.
//!
//! A setting that is never offered is not there for a client: every way to it
//! goes through [`Clients::offered`], which gives nothing for it as for a name
//! that never was one, after the same work and with the same words.
//!
//! No window is needed. A change is written to the person's files and noted
//! as the client's, and a window that is open shows it, as it shows any change
//! of the files. If a client is told that somebody changed a setting since,
//! the file held something else than the card said when the person answered.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeSet, VecDeque};

use dukui::command::uses;
use dukui::prelude::*;
use dukui::{ActsOn, AdministratorPlan, Arguments, NotAdministered, Origin, Stricter};
use file_work::administrator::SETTINGS_MAX;
use serde_json::{Value, json};
use settings_file::lately::{self, Lately, Note, OfComputer, Who};

use crate::ai::{Ai, Can, Setting, settings};
use crate::change::{self, NotSet, Sets};
use crate::changed::{in_effect, setting_of};
use crate::key::{Files, word_of};
use crate::last::Last;
use crate::pages::Page;
use crate::search::nearest;
use crate::store::{FILTER, FILTERS_ON, OnDisk, Store, StoreCommand};
use crate::whole::{self, Changing};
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
    /// Change it for everyone, after an administrator's password.
    ChangeForEveryone,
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
    /// The number of the change, by which settings.undo takes it back. It is
    /// that of the call and not of its notes: those are counted one after the
    /// other, whoever makes them, and would tell a client how much the person
    /// and other clients change.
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
    /// Changes settings of the whole computer. The system asks an administrator.
    #[command(local, long, uses(uses::SYSTEM_ELEVATE))]
    SetForEveryone {
        /// 1 to 4 settings.
        settings: Vec<NewValue>,
    },
    /// Shows the person the page of a setting.
    #[command(local)]
    Show {
        /// Its name.
        setting: String,
    },
    /// Takes back what you changed, unless somebody changed it since.
    #[command(local, returns = ClientChange)]
    Undo {
        /// What settings.set gave.
        changes: Vec<u64>,
    },
    /// The files were written, or not, and why, as the store had counted so
    /// many changes and readings, and what they hold after it.
    #[command(internal)]
    Wrote(Result<Vec<u64>, Text>, u64, Box<OnDisk>),
    /// The settings of the computer are changed, or not, and why.
    #[command(internal)]
    Allowed(Result<Changing, NotAdministered>),
    /// That is noted.
    #[command(internal)]
    Noted,
}

/// The settings, as AI clients can use them.
pub struct Clients {
    store: Shared<Store>,
    /// Every setting of the pages, once a client asked for one.
    all: OnceCell<Vec<Setting>>,
    /// What an administrator was last asked to change for clients, each with
    /// what the settings were until then: the command that notes it runs once
    /// it is done.
    asked: RefCell<VecDeque<Asked>>,
}

/// What a client would have changed for everyone, and the same with what each
/// setting was as the administrator was asked.
type Asked = (Vec<NewValue>, Vec<OfComputer>);

/// How many of those are kept: the prompt asks one question at a time, and a
/// client that is refused meanwhile is not noted.
const KEPT_MOST: usize = 8;

/// One setting that a call changes.
struct Changes<'a> {
    its: &'a Setting,
    from: Value,
    to: Value,
}

impl Clients {
    /// The settings of `store`.
    #[must_use]
    pub fn new(store: Shared<Store>) -> Clients {
        Clients { store, all: OnceCell::new(), asked: RefCell::default() }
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
    /// that is offered, that no manager fixed and that takes the value. They
    /// are all of the whole computer, if `whole`, or all of the person's.
    fn changes(
        &self,
        settings: &[NewValue],
        whole: bool,
    ) -> Result<Vec<Changes<'_>>, CommandState> {
        let most = if whole { SETTINGS_MAX } else { MOST };
        if settings.is_empty() || settings.len() > most {
            return Err(CommandState::unavailable(t!("client-how-many", most = most as u32)));
        }
        let store = self.store.get();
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
            if by_hand(its) {
                return no(t!("client-by-hand", title = its.title.clone()));
            }
            if its.key.is_some_and(|key| store.is_fixed(key)) {
                return no(t!("client-fixed"));
            }
            if its.whole != whole {
                let of_whole = t!("client-for-everyone", setting = Text::data(&its.name));
                let of_one = t!("client-for-one", setting = Text::data(&its.name));
                return no(if its.whole { of_whole } else { of_one });
            }
            let to = its.can.read(its.key, value);
            let is_there = |_: &Value| !whole || whole::has(store.computer(), &its.name, value);
            let Some(to) = to.filter(is_there) else {
                let takes = Text::data(&its.can.takes());
                return no(t!("client-takes", setting = Text::data(&its.name), takes = takes));
            };
            let from = its.key.map_or_else(|| its.now(&store), |key| store.value(key));
            changes.push(Changes { its, from, to });
        }
        let is_so = |change: &Changes<'_>| change.its.can.now(&change.from) == change.to;
        // What a client is to ask for before it hears it, it does not hear by
        // trying either: the person sees that nothing would change.
        if changes.iter().all(|change| is_so(change) && !change.its.reads) {
            return no(t!("client-is-so"));
        }
        Ok(changes)
    }

    /// `settings` of the whole computer as authd takes them, each by its key.
    /// None where one is no setting that a client can change.
    fn of_computer(&self, settings: &[NewValue]) -> Option<Vec<(String, String)>> {
        let one = |NewValue { setting, value }: &NewValue| {
            let its = self.offered(setting).filter(|its| its.whole)?;
            Some((its.name.clone(), word_of(&its.can.read(None, value)?)))
        };
        settings.iter().map(one).collect()
    }

    /// Keeps what `settings` are, which an administrator is asked to change.
    fn keep(&self, settings: &[NewValue]) {
        let of_computer = self.of_computer(settings).unwrap_or_default();
        let were = whole::with_now(&self.store.get(), of_computer);
        let mut asked = self.asked.borrow_mut();
        asked.retain(|(kept, _)| kept != settings);
        asked.truncate(KEPT_MOST - 1);
        asked.push_front((settings.to_vec(), were));
    }

    /// What [`Clients::keep`] kept of `settings`, or else what they are to be
    /// alone.
    fn kept(&self, settings: &[NewValue], sets: Vec<(String, String)>) -> Vec<OfComputer> {
        let mut asked = self.asked.borrow_mut();
        let at = asked.iter().position(|(kept, _)| kept == settings);
        let kept = at.and_then(|at| asked.remove(at)).map(|(_, were)| were);
        let unknown = |(key, to)| OfComputer { key, from: None, to };
        kept.unwrap_or_else(|| sets.into_iter().map(unknown).collect())
    }

    /// What an administrator is asked to allow for `settings`, whatever they
    /// are now: once it is done they are what they were to be. None as for
    /// [`Clients::of_computer`].
    fn plan(&self, settings: &[NewValue]) -> Option<AdministratorPlan> {
        let mut sets = self.of_computer(settings)?.into_iter();
        let (key, value) = sets.next()?;
        let first = AdministratorPlan::setting(key, value);
        Some(sets.fold(first, |plan, (key, value)| plan.and_setting(key, value)))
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
        let may = if its.key.is_some_and(|key| store.is_fixed(key)) {
            ClientMay::Nothing
        } else if by_hand(its) {
            ClientMay::ShowOnly
        } else if its.whole {
            ClientMay::ChangeForEveryone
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

    /// The notes of the calls `changes`, if there are any of each: whose they
    /// are comes out as they are taken back.
    fn notes(&self, changes: &[u64]) -> Option<Vec<Note>> {
        let store = self.store.get();
        of_calls(store.lately(), changes, |_| true)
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
                let call = Some(lately::call_number());
                Who::Client { key: key.to_owned(), name: client.name().to_owned(), call }
            }
            _ => Who::Person,
        }
    }

    /// Has a thread `write` what a client asked for, and read what the files
    /// hold after it.
    fn write(
        store: &Store,
        cx: &mut ModelCx<Clients>,
        write: impl FnOnce(&Files) -> Result<Vec<u64>, Text> + Send + 'static,
    ) {
        let (files, stamp) = (store.at().clone(), store.stamp());
        let work = move || (write(&files), Box::new(OnDisk::of(&files)));
        cx.spawn_blocking(work, move |(done, read)| SettingsCommand::Wrote(done, stamp, read));
    }
}

/// The notes of the calls `calls` of clients whose key is one that `is_of`
/// finds, or none if a call has no note.
fn of_calls(lately: &Lately, calls: &[u64], is_of: impl Fn(&str) -> bool) -> Option<Vec<Note>> {
    let mut all = Vec::new();
    for asked in calls {
        let is_its = |note: &&Note| match &note.who {
            Who::Client { key, .. } => call_of(&note.who) == Some(*asked) && is_of(key),
            _ => false,
        };
        let before = all.len();
        all.extend(lately.notes().iter().filter(is_its).cloned());
        if all.len() == before {
            return None;
        }
    }
    Some(all)
}

/// Whether only the person sets `its`, on its page.
fn by_hand(its: &Setting) -> bool {
    its.ai == Ai::Read || matches!(its.can, Can::ByHand)
}

/// The number of the call that `who` made a change with.
const fn call_of(who: &Who) -> Option<u64> {
    match who {
        Who::Client { call, .. } => *call,
        _ => None,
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
                self.changes(settings, false).err().unwrap_or_else(CommandState::available)
            }
            SettingsCommand::SetForEveryone { settings } => {
                self.changes(settings, true).err().unwrap_or_else(CommandState::available)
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
                // Whose a change is is not known here, so one of another's
                // that somebody changed since has the words of one that never
                // was: a client could count them else.
                let goes = self.notes(changes).is_some_and(|notes| !self.backs(&notes).is_empty());
                if goes {
                    CommandState::available()
                } else {
                    CommandState::gone(t!("client-no-change"))
                }
            }
            SettingsCommand::Wrote(..) | SettingsCommand::Allowed(_) | SettingsCommand::Noted => {
                CommandState::available()
            }
        }
    }

    fn acts_on(&self, command: &SettingsCommand, on: &mut ActsOn) {
        match command {
            SettingsCommand::Set { settings } => {
                on.instead_of("settings");
                for Changes { its, from, to } in self.changes(settings, false).unwrap_or_default() {
                    Clients::say(its, &from, &to, on);
                }
            }
            SettingsCommand::SetForEveryone { settings } => {
                on.instead_of("settings");
                // For the card that comes before the prompt where the prompt
                // cannot say all.
                for Changes { its, from, to } in self.changes(settings, true).unwrap_or_default() {
                    Clients::say(its, &from, &to, on);
                }
                if let Some(plan) = self.plan(settings) {
                    self.keep(settings);
                    on.administrator(plan);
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
            SettingsCommand::Wrote(..) | SettingsCommand::Allowed(_) | SettingsCommand::Noted => {}
        }
    }

    /// Which aids a person uses says something of them, so a client that wants
    /// to know what they are set to is asked about. The card calls each setting
    /// what the pages call it. A name that is none stands there as the client
    /// wrote it, and so does that of a setting that is never offered.
    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn) {
        let names = arguments.get("settings").and_then(Value::as_array);
        // Of more than that nothing is read.
        let Some(names) = names.filter(|names| query == "settings.get" && names.len() <= MOST)
        else {
            return;
        };
        let asked: Vec<(&str, Option<&Setting>)> =
            names.iter().filter_map(Value::as_str).map(|name| (name, self.offered(name))).collect();
        if asked.iter().any(|(_, its)| its.is_some_and(|its| its.reads)) {
            on.stricter(Stricter::Reads);
        }
        on.instead_of("settings");
        for (name, its) in asked {
            let called =
                its.map_or_else(|| Text::data(&as_written(name)), |its| its.called.clone());
            on.text(t!("client-setting"), called);
        }
    }

    fn run(&mut self, command: SettingsCommand, cx: &mut ModelCx<Clients>) {
        match command {
            SettingsCommand::Set { settings } => {
                let set =
                    |Changes { its, from, to }: Changes<'_>| Some(Sets { key: its.key?, from, to });
                let mut sets: Vec<Sets> = match self.changes(&settings, false) {
                    Ok(changes) => changes.into_iter().filter_map(set).collect(),
                    // It could when the person was asked.
                    Err(_) => return cx.fail(t!("client-since")),
                };
                let store = self.store.get();
                // A filter that is chosen is to show, as from its row.
                if sets.iter().any(|set| set.key == FILTER && set.to != "none") {
                    let from = store.value(FILTERS_ON);
                    sets.push(Sets { key: FILTERS_ON, from, to: json!(true) });
                }
                let (built, who) = (store.as_built(), Clients::who(cx));
                Clients::write(&store, cx, move |files| {
                    let noted = change::set_all(files, &built, &sets, &who).map_err(not_set)?;
                    // Nothing is noted where all of it was so before.
                    Ok(call_of(&who).filter(|_| !noted.is_empty()).into_iter().collect())
                });
            }
            SettingsCommand::SetForEveryone { settings } => {
                let plan = self.plan(&settings).zip(self.of_computer(&settings));
                let Some((plan, sets)) = plan else {
                    return cx.fail(t!("client-none"));
                };
                let who = match Clients::who(cx) {
                    Who::Person => None,
                    client => Some(client),
                };
                let store = self.store.get();
                let changing = match who {
                    Some(client) => Changing::new(&store, client, self.kept(&settings, sets)),
                    None => Changing::by_administrator(&store, sets),
                };
                // For a client the prompt asked about it before, and it is done.
                cx.as_administrator(plan, |done| SettingsCommand::Allowed(done.map(|()| changing)));
            }
            SettingsCommand::Allowed(Ok(changing)) => {
                cx.spawn_blocking(move || changing.note(), |()| SettingsCommand::Noted);
            }
            SettingsCommand::Allowed(Err(why)) => cx.fail(why.reason()),
            SettingsCommand::Noted => {}
            SettingsCommand::Undo { changes } => {
                let who = Clients::who(cx);
                Clients::write(&self.store.get(), cx, move |files| {
                    let home = &files.home;
                    let notes = Lately::read(home).ok().and_then(|lately| {
                        let is_of = |key: &str| match &who {
                            Who::Client { key: its, .. } => key == its,
                            _ => true,
                        };
                        of_calls(&lately, &changes, is_of)
                    });
                    // With the same words for one that is another's.
                    let notes = notes.ok_or_else(|| t!("client-no-change"))?;
                    let numbers: Vec<u64> = notes.iter().map(|note| note.number).collect();
                    match lately::put_back(home, &numbers, &who, change::now()) {
                        Ok(done) if done.back.is_empty() => Err(t!("client-changed-since")),
                        Ok(_) => Ok(Vec::new()),
                        Err(_) => Err(t!("client-no-change")),
                    }
                });
            }
            SettingsCommand::Show { setting } => {
                let Some((page, row)) = self.offered(&setting).map(|its| (its.page, its.row))
                else {
                    return cx.fail(t!("client-none"));
                };
                cx.send(&self.store, StoreCommand::Lead(page, row));
                cx.open_window(Frame::window(self.store.clone(), Shared::<Last>::of_app()));
            }
            SettingsCommand::Wrote(done, stamp, read) => {
                // Before the answer, after which the client may ask for it.
                cx.send(&self.store, StoreCommand::Heard(stamp, read));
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
    /// Finds settings by words, such as "text size": what each can be and what
    /// you may do with it.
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

/// The name `name` of a client's for a card: a longer one than any setting has
/// ends after [`ASKED_MOST`] characters.
fn as_written(name: &str) -> String {
    match name.char_indices().nth(ASKED_MOST) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_owned(),
    }
}

/// What `its` is, unless only its page shows it.
fn now(its: &Setting, store: &Store) -> Option<String> {
    let shows = !matches!(its.can, Can::ByHand);
    shows.then(|| its.can.plain(&its.now(store)))
}

#[cfg(test)]
mod tests;
