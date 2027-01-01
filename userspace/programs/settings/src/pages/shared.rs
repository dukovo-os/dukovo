// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shared folders: those of this computer that others can come to, and the
//! places on other computers that the person keeps.
//!
//! Sharing and connecting are Atlas's, whose sheets the page opens. What it
//! does itself is to end a share, to forget a place, and to set the password
//! that other computers sign in with ([`password`]). A folder that is shared
//! on the network is in shares.toml(5), which share(1) changes as an
//! administrator; what people of this computer may do with it are its
//! rights, which docd(8) changes as the person. `file_kit::sharing` has the
//! rules of both.
//!
//! A share that is missing here is missing in shares.toml(5), or in authd's
//! list of what the person shares, which the folder Shared with others in
//! Atlas shows too.

mod password;
mod shown;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use dukui::command::uses;
use dukui::format;
use dukui::prelude::*;
use dukui::{Attributes, SetsValue};
use file_kit::asked;
use file_kit::household::{self, Household};
use file_kit::menus::Does;
use file_kit::network::{self, Network};
use file_kit::places::Places;
use file_kit::sharing::{self, Found, FromHere};
use file_kit::work::{Docd, Step, UNDO_FOR, words};
use file_work::ask::Doing;
use file_work::network::{Ask, KeptList, Say};
use file_work::plan::{Act, Item};
use file_work::shared::Off;

use super::wallpaper::path_of;
use super::{Group, Page};
use crate::ai::Ai;
use crate::computer::{self, Outcome};
use crate::rows::own;
use crate::store::Store;
use password::{Asking, Field};

pub(super) const PAGE: Page = Page {
    id: "shared-folders",
    group: Group::Network,
    title: || t!("shared"),
    words: || t!("shared-words"),
    rows: || {
        let page = own("shared", [], Shares::new).ai(Ai::Read);
        vec![page.words(t!("shared-here")).words(t!("shared-places")).words(t!("shared-password"))]
    },
    ..Page::PLAIN
};

/// What is left for a folder to be shared no more, once it is off the
/// network.
#[derive(Clone, Debug, PartialEq)]
struct Rest {
    /// Whether it was on the network, where an undo does not bring it back.
    was_there: bool,
    /// What docd does about the people here, if they had any rights.
    work: Option<(Act, Vec<Item>)>,
}

/// What is told and done here.
#[derive(Clone, Debug, PartialEq)]
enum SharedCommand {
    /// Who is here and what they share, at first and after each change.
    Household(Arc<Household>),
    /// The person came back to Settings, or the system changed otherwise.
    System(SystemEvent),
    /// The folders that are shared from here.
    Here(Vec<FromHere>),
    /// The places that are kept.
    Places(Arc<KeptList>),
    /// Asks for a folder to share.
    Share,
    Chosen(Option<FileRef>),
    /// Atlas shows how the folder at this path is shared.
    Change(String),
    /// Atlas asks for another computer.
    Connect,
    /// Atlas started, or why not.
    Opened(Result<(), String>),
    /// The folder at this path is no longer to be shared.
    End(String),
    /// It is off the network, or was not on it, and this is left to do; or
    /// what came of asking.
    OffNetwork(String, Result<Rest, Outcome>),
    /// What docd says of the rights of the people here, and whether it was
    /// on the network.
    Rights(String, bool, Step),
    /// They are to be as they were: what docd did under this number.
    Undo(String, u64),
    Undone(String, Step),
    /// The place at this path is to be forgotten.
    Forget(String),
    Forgot(String, Say),
    /// Asks for a sharing password.
    Password,
    /// This was typed.
    Typed(Field, Secret),
    /// What was typed is to be the sharing password.
    SetPassword,
    /// It is, with what there is to say of it, or why not.
    WasSet(Result<Option<Text>, Text>),
    /// The person left the question.
    Leave,
    /// The person read what went wrong.
    Dismiss,
}

impl Commands for SharedCommand {
    fn id(&self) -> &'static str {
        match self {
            SharedCommand::Household(_) => "shared.household",
            SharedCommand::System(_) => "shared.system",
            SharedCommand::Here(_) => "shared.here",
            SharedCommand::Places(_) => "shared.places",
            SharedCommand::Share => "shared.share",
            SharedCommand::Chosen(_) => "shared.chosen",
            SharedCommand::Change(_) => "shared.change",
            SharedCommand::Connect => "shared.connect",
            SharedCommand::Opened(_) => "shared.opened",
            SharedCommand::End(_) => "shared.end",
            SharedCommand::OffNetwork(..) => "shared.off-network",
            SharedCommand::Rights(..) => "shared.rights",
            SharedCommand::Undo(..) => "shared.undo",
            SharedCommand::Undone(..) => "shared.undone",
            SharedCommand::Forget(_) => "shared.forget",
            SharedCommand::Forgot(..) => "shared.forgot",
            SharedCommand::Password => "shared.password",
            SharedCommand::Typed(..) => "shared.typed",
            SharedCommand::SetPassword => "shared.set-password",
            SharedCommand::WasSet(_) => "shared.was-set",
            SharedCommand::Leave => "shared.leave",
            SharedCommand::Dismiss => "shared.dismiss",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            SharedCommand::Household(_)
            | SharedCommand::System(_)
            | SharedCommand::Here(_)
            | SharedCommand::Places(_)
            | SharedCommand::Chosen(_)
            | SharedCommand::Opened(_)
            | SharedCommand::OffNetwork(..)
            | SharedCommand::Rights(..)
            | SharedCommand::Undone(..)
            | SharedCommand::Forgot(..)
            | SharedCommand::Typed(..)
            | SharedCommand::WasSet(_) => Attributes::new().internal(),
            // Taking a folder off the network asks an administrator.
            SharedCommand::End(_) => Attributes::new().uses(&[uses::SYSTEM_ELEVATE]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            SharedCommand::Share => Some(t!("shared-share")),
            SharedCommand::Change(_) => Some(t!("shared-change")),
            SharedCommand::Connect => Some(t!("shared-connect")),
            SharedCommand::End(_) => Some(t!("shared-end")),
            SharedCommand::Undo(..) => Some(t!("undo")),
            SharedCommand::Forget(_) => Some(t!("shared-forget")),
            SharedCommand::Password => Some(t!("shared-password")),
            SharedCommand::SetPassword => Some(t!("shared-password-set")),
            SharedCommand::Dismiss => Some(t!("dismiss")),
            _ => None,
        }
    }
}

impl SetsValue<Secret> for SharedCommand {
    fn with_value(self, value: Secret) -> SharedCommand {
        match self {
            SharedCommand::Typed(field, _) => SharedCommand::Typed(field, value),
            other => other,
        }
    }
}

/// The shares and the places.
struct Shares {
    store: Shared<Store>,
    docd: Docd,
    network: Network,
    household: Arc<Household>,
    /// The folders that are shared from here, once they were looked at.
    here: Option<Vec<FromHere>>,
    /// The places that are kept, once their file was read.
    places: Option<Arc<KeptList>>,
    /// The paths of the folders whose sharing ends now, and of the places
    /// that are being forgotten.
    going: HashSet<String>,
    asking: Option<Asking>,
    /// What went wrong last, until the person has read it.
    trouble: Option<Text>,
}

/// Takes the folder at `path` off the network, if it is on it, by way of
/// share(1), and gives what docd has to do then. `share` is its name there
/// as the page knew it, for a folder that cannot be looked at now. This
/// waits for the drive, and for an administrator.
fn off_network(
    path: &str,
    share: Option<&str>,
    household: &Household,
    computer: &computer::Computer,
) -> Result<Rest, Outcome> {
    let me = sysapi::process::uid();
    let found = Found::look(path, me, household, &computer.household.served);
    let (words, work) = match &found {
        Some(found) => {
            let nobody = found.with_nobody();
            (found.command(&nobody), found.work(&nobody))
        }
        None => (share.map(sharing::end), None),
    };
    let Some(words) = words else { return Ok(Rest { was_there: false, work }) };
    let words: Vec<String> = ["share".to_owned()].into_iter().chain(words).collect();
    match computer::as_administrator(&computer.elevate, &words) {
        Outcome::Done => Ok(Rest { was_there: true, work }),
        other => Err(other),
    }
}

impl Shares {
    fn new(store: Shared<Store>) -> Shares {
        let state = store.get();
        let docd = Docd::new(&state.computer().docd);
        let network = state.computer().network.clone();
        drop(state);
        Shares {
            store,
            docd,
            network,
            household: Arc::default(),
            here: None,
            places: None,
            going: HashSet::new(),
            asking: None,
            trouble: None,
        }
    }

    fn known_places(&self) -> Places {
        Places::new(self.store.get().home().to_string_lossy())
    }

    /// Why nothing can be done with the row of `path` now, if so.
    fn goes(&self, path: &str) -> Option<Text> {
        self.going.contains(path).then(|| t!("asking"))
    }

    /// Looks at the folders that are shared from here.
    fn look(&self, cx: &mut Cx<Shares>) {
        let household = Arc::clone(&self.household);
        let served: PathBuf = self.store.get().computer().household.served.clone();
        cx.spawn_blocking(move || sharing::from_here(&household, &served), SharedCommand::Here)
            .replacing("shared.look");
    }

    /// Has Atlas do what `link` says.
    fn atlas(&self, link: String, cx: &mut Cx<Shares>) {
        let launchers = self.store.get().launchers().to_owned();
        let starter = self.store.get().computer().starter.clone();
        cx.spawn_blocking(move || starter.atlas_at(&launchers, &link), SharedCommand::Opened);
    }

    /// Has Atlas show how the folder at `path` is shared.
    fn share(&self, path: String, cx: &mut Cx<Shares>) {
        if let Some(link) = asked::link(&Does::Share, &[path]) {
            self.atlas(link, cx);
        }
    }

    fn end(&mut self, path: String, cx: &mut Cx<Shares>) {
        let here = self.here.iter().flatten().find(|folder| folder.path == path);
        let Some(share) = here.map(|folder| folder.share.as_ref().map(|it| it.name.clone())) else {
            return;
        };
        self.going.insert(path.clone());
        if share.is_some() {
            cx.announce(t!("shared-asks"));
        }
        let household = Arc::clone(&self.household);
        let computer = self.store.get().computer().clone();
        let of = path.clone();
        cx.spawn_blocking(
            move || off_network(&path, share.as_deref(), &household, &computer),
            move |done| SharedCommand::OffNetwork(of, done),
        );
    }

    /// The folder at `path` is shared no more, which can be undone by the
    /// number `act`, if there is one.
    fn is_over(&mut self, path: &str, act: Option<u64>, cx: &mut Cx<Shares>) {
        self.going.remove(path);
        let note = cx.show_note(t!("shared-ended", folder = self.known_places().words(path)));
        if let Some(act) = act {
            note.stays(UNDO_FOR).command(SharedCommand::Undo(path.to_owned(), act));
        }
        self.look(cx);
    }

    fn off_network(&mut self, path: String, done: Result<Rest, Outcome>, cx: &mut Cx<Shares>) {
        match done {
            Ok(Rest { work: None, .. }) => self.is_over(&path, None, cx),
            Ok(Rest { was_there, work: Some((act, items)) }) => {
                cx.stream(self.docd.act(act, items), move |step| {
                    SharedCommand::Rights(path.clone(), was_there, step)
                });
            }
            Err(outcome) => {
                self.going.remove(&path);
                if let Outcome::Failed(why) = outcome {
                    let folder = self.known_places().words(&path);
                    self.trouble = Some(t!("shared-not-ended", folder = folder, why = why));
                }
            }
        }
    }

    /// Takes in what docd says of the rights of the folder at `path`. Gives
    /// the number to take it back by, once all of it is done.
    fn heard(&mut self, path: &str, step: Step) -> Option<Option<u64>> {
        match step {
            Step::Job(_) | Step::GoesOn | Step::Names { .. } | Step::Locked { .. } => return None,
            Step::Ended(end) if end.ended.left == 0 => return Some(end.act),
            Step::Ended(end) => {
                let act = Act::Share(BTreeMap::default());
                let (count, first) = (end.ended.of, path.to_owned());
                let doing = Doing { id: 0, act, count, first, from: None, to: None, client: None };
                self.trouble = Some(words::ended(&doing, &end, &self.known_places()));
            }
            Step::Refused(failure) if failure.is_canceled() => {}
            Step::Refused(failure) => {
                self.trouble = Some(words::refused(&failure, &self.known_places()));
            }
            Step::Lost => self.trouble = Some(words::lost()),
        }
        self.going.remove(path);
        None
    }

    fn forget(&mut self, path: String, cx: &mut Cx<Shares>) {
        self.going.insert(path.clone());
        let network = self.network.clone();
        let ask = Ask::Forget(path.clone());
        cx.spawn(async move { network.ask(ask).await }, move |said| {
            SharedCommand::Forgot(path, said)
        });
    }

    fn forgot(&mut self, path: &str, said: &Say) {
        self.going.remove(path);
        if let Say::Failed(why) = said {
            // `/network/nas/media` is on nas, and `/network/nas:` too.
            let computer = path.split('/').nth(2).unwrap_or(path).trim_end_matches(':');
            let (why, _) = network::words::why(why, computer);
            let place = format::file_name(computer).into_owned();
            self.trouble = Some(t!("shared-not-forgotten", computer = place, why = why));
        }
    }

    fn set_password(&mut self, cx: &mut Cx<Shares>) {
        let share = self.store.get().computer().share.clone();
        let Some(asking) = &mut self.asking else { return };
        if let Some((now, new)) = asking.begins() {
            cx.spawn_blocking(move || password::set(&share, &now, &new), SharedCommand::WasSet);
        }
    }
}

impl Component for Shares {
    type Command = SharedCommand;

    fn view(&self) -> Element<SharedCommand> {
        shown::page(self)
    }

    fn subscriptions(&self) -> Subscriptions<SharedCommand> {
        let files = self.store.get().computer().household.clone();
        subscriptions![
            household::news(&files, SharedCommand::Household),
            self.network.list(SharedCommand::Places),
            system::events(SharedCommand::System),
        ]
    }

    fn command_state(&self, command: &SharedCommand) -> CommandState {
        match command {
            SharedCommand::Connect if self.household.is_off(Off::Connecting) => {
                CommandState::unavailable(t!("fixed")).managed()
            }
            SharedCommand::SetPassword => {
                self.asking.as_ref().map_or_else(CommandState::available, Asking::state)
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: SharedCommand, cx: &mut Cx<Shares>) {
        match command {
            SharedCommand::Household(household) => {
                self.household = household;
                self.look(cx);
            }
            // A drive with a shared folder may have come or gone.
            SharedCommand::System(SystemEvent::Returned | SystemEvent::Wake) => self.look(cx),
            SharedCommand::System(_) => {}
            SharedCommand::Opened(Ok(())) => {}
            SharedCommand::Here(here) => self.here = Some(here),
            SharedCommand::Places(places) => self.places = Some(places),
            SharedCommand::Share => {
                let request = FolderRequest::new().title(t!("shared-share-title"));
                cx.choose_folder(request, SharedCommand::Chosen);
            }
            SharedCommand::Chosen(None) => {}
            SharedCommand::Chosen(Some(folder)) => match path_of(&folder) {
                Some(path) => self.share(path, cx),
                None => drop(cx.show_note(t!("slide-unnamed"))),
            },
            SharedCommand::Change(path) => self.share(path, cx),
            SharedCommand::Connect => self.atlas("atlas://connect".into(), cx),
            SharedCommand::Opened(Err(why)) => {
                self.trouble = Some(t!("shared-no-atlas", why = why));
            }
            SharedCommand::End(path) => self.end(path, cx),
            SharedCommand::OffNetwork(path, done) => self.off_network(path, done, cx),
            SharedCommand::Rights(path, was_there, step) => {
                if let Some(act) = self.heard(&path, step) {
                    self.is_over(&path, act.filter(|_| !was_there), cx);
                }
            }
            SharedCommand::Undo(path, act) => {
                cx.stream(self.docd.undo(act), move |step| {
                    SharedCommand::Undone(path.clone(), step)
                });
            }
            SharedCommand::Undone(path, step) => {
                if self.heard(&path, step).is_some() {
                    self.look(cx);
                }
            }
            SharedCommand::Forget(path) => self.forget(path, cx),
            SharedCommand::Forgot(path, said) => self.forgot(&path, &said),
            SharedCommand::Password => self.asking = Some(Asking::default()),
            SharedCommand::Typed(field, typed) => {
                if let Some(asking) = &mut self.asking {
                    asking.typed(field, typed);
                }
            }
            SharedCommand::SetPassword => self.set_password(cx),
            SharedCommand::WasSet(Ok(warning)) => {
                self.asking = None;
                cx.show_note(warning.unwrap_or_else(|| t!("shared-password-is-set")));
            }
            SharedCommand::WasSet(Err(why)) => match &mut self.asking {
                Some(asking) => asking.failed(why),
                None => self.trouble = Some(why),
            },
            SharedCommand::Leave => self.asking = None,
            SharedCommand::Dismiss => self.trouble = None,
        }
    }
}
