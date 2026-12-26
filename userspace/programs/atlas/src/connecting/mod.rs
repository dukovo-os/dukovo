// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet that connects to a folder of another computer: it takes the
//! address, and asks what that computer asks: who the person is, the
//! passphrase of a key, and whether a computer that is new is the right one.
//!
//! remote-files(8) is asked again after each answer, with all that was
//! answered, until it says that the folder is there; the pane then goes to
//! it. A place that waits is connected to the same way before the pane goes
//! there. Then nothing shows at all if it is quick and asks nothing.
//!
//! No answer of a computer is taken for one to another question: each
//! question has a number, and one that was given up is not heard any more.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui::Subscription;
use dukui::prelude::*;
use file_kit::network::words::{address, why};
use file_kit::places::{Where, computer_of};
use file_work::network::{
    Address, Ask, Computer, Connect, Kind, Place, Say, SignIn, State, Typed, Why,
};

use crate::commands::{About, AtlasCommand};
use crate::pane::{Left, PaneId};
use crate::window::{Atlas, QUIET, Sheet};

mod view;

/// What is said in the sheet, or to it.
#[derive(Clone, Debug, PartialEq)]
pub enum OnConnecting {
    /// The pane is to connect to this address, as it was typed elsewhere.
    To(PaneId, String),
    /// The pane is to connect again to the place that it is at.
    Again(PaneId),
    /// This was typed as the address.
    Typed(String),
    /// Whether the place is to be kept.
    Keep(bool),
    /// Connects to what was typed.
    Go,
    /// The person's name there.
    Name(String),
    /// The password, or the passphrase of the key.
    Password(Secret),
    /// Whether that goes into the person's keyring.
    Remember(bool),
    /// Goes on with the name and the password, or with the passphrase.
    SignIn,
    /// Goes on as a guest.
    Guest,
    /// The new computer is the right one.
    Same,
    /// The new computer may not be the right one.
    NotSame,
    /// Tries once more what failed.
    TryAgain,
    /// Nothing was heard for a while.
    Waits,
    /// Escape, or Cancel.
    Leave,
    /// This was answered to the question with this number.
    Said(u64, Say),
}

impl OnConnecting {
    /// The words of the button or the field that says it.
    #[must_use]
    pub fn words(&self) -> Option<Text> {
        Some(match self {
            OnConnecting::Typed(_) => t!("atlas-connect-address"),
            OnConnecting::Keep(_) => t!("atlas-connect-keep"),
            OnConnecting::Go => t!("atlas-connect-go"),
            OnConnecting::Name(_) => t!("atlas-connect-name"),
            OnConnecting::Password(_) => t!("atlas-connect-password"),
            OnConnecting::Remember(_) => t!("atlas-connect-remember"),
            OnConnecting::SignIn => t!("atlas-connect-sign-in"),
            OnConnecting::Guest => t!("atlas-connect-guest"),
            OnConnecting::Same => t!("atlas-connect-same"),
            OnConnecting::NotSame => t!("atlas-connect-not-same"),
            OnConnecting::TryAgain | OnConnecting::Again(_) => t!("atlas-connect-again"),
            OnConnecting::Leave => t!("atlas-reply-cancel"),
            OnConnecting::To(..) | OnConnecting::Waits | OnConnecting::Said(..) => return None,
        })
    }
}

/// What the sheet asks for, or says.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// Nothing: a place is connected to that was pressed.
    Nothing,
    /// The address is asked for. What went wrong with the last one, and what
    /// can be done, stands under it.
    Address(Option<(Text, Option<Text>)>),
    /// The computer asks who the person is.
    Who {
        name: String,
        password: Secret,
        /// Whether the password goes into the keyring.
        keep: bool,
        is_wrong: bool,
        guests: bool,
    },
    /// The key in the file `key` is sealed.
    Sealed { key: String, passphrase: Secret, keep: bool, is_wrong: bool },
    /// The person has not met the computer, or has met it by another key.
    New { fingerprint: String, kind: String, has_another: bool },
    /// It did not come about, and why.
    Failed(Text, Option<Text>),
}

/// Whether remote-files works on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waits {
    /// It does not.
    No,
    /// It was asked only now, and nothing shows of that.
    Quietly,
    /// It takes a while, which shows.
    Long,
}

/// The sheet while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct Connecting {
    /// The pane that goes there.
    pane: PaneId,
    /// What was typed. None for a place or a computer that was pressed.
    typed: Option<String>,
    /// Whether the place is to be kept that is typed.
    keep: bool,
    /// What remote-files is asked for, with all that was answered.
    connect: Option<Connect>,
    /// Other ways to try to reach the computer if it does not offer the
    /// first one.
    ways: VecDeque<Kind>,
    /// Where the pane goes, if that is not the folder that is connected to.
    then: Option<(Where, Left)>,
    step: Step,
    waits: Waits,
    /// The number of the question that is open.
    question: u64,
    /// The number of the one whose answer shows.
    heard: u64,
}

/// A question that is open, for its task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Open;

fn next_question() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Whether `address` is a computer, whose folders are to be listed, and not
/// one of them. The others have a folder that they begin with.
fn is_computer(address: &Address) -> bool {
    address.kind == Kind::Smb && address.folder.is_empty()
}

impl Connecting {
    /// The sheet that asks for an address, with `typed` in its field, for the
    /// pane `pane`.
    fn asking(pane: PaneId, typed: String) -> Connecting {
        let question = next_question();
        Connecting {
            pane,
            typed: Some(typed),
            keep: true,
            connect: None,
            ways: VecDeque::new(),
            then: None,
            step: Step::Address(None),
            waits: Waits::No,
            question,
            heard: question,
        }
    }

    /// The one that connects to `to`, which was found at `at`, and has the
    /// pane go to `then` or else to what is connected.
    fn to(
        pane: PaneId,
        to: Address,
        at: Option<std::net::IpAddr>,
        then: Option<(Where, Left)>,
    ) -> Connecting {
        let connect = Connect { to, at, sign_in: None, host_key: None, keep: false };
        Connecting {
            typed: None,
            keep: false,
            connect: Some(connect),
            then,
            step: Step::Nothing,
            ..Connecting::asking(pane, String::new())
        }
    }

    /// Where what was typed leads, among the `known` computers.
    fn reads(&mut self, known: &[Computer]) -> Option<Connect> {
        let (to, at) = match Typed::read(self.typed.as_deref()?) {
            Typed::Folder(to) => {
                let known = known.iter().find(|computer| computer.host == to.host);
                (to, known.and_then(|computer| computer.at))
            }
            Typed::Computer(host) => {
                if let Some(computer) = known.iter().find(|computer| computer.host == host) {
                    (address(computer), computer.at)
                } else {
                    // It did not say what it offers, so each is tried.
                    self.ways = [Kind::Sftp, Kind::Nfs].into();
                    let (user, folder) = (None, Vec::new());
                    let kind = Kind::Smb;
                    (Address { kind, host, port: None, user, folder, from_top: false }, None)
                }
            }
            _ => return None,
        };
        let keep = self.keep && !is_computer(&to);
        Some(Connect { to, at, sign_in: None, host_key: None, keep })
    }

    /// Whether what was typed is a place that can be kept: of a computer
    /// alone it is not known yet which of its folders the person wants.
    fn can_keep(&self) -> bool {
        matches!(
            self.typed.as_deref().map(Typed::read),
            Some(Typed::Folder(address)) if !is_computer(&address)
        )
    }

    /// The name of the computer.
    fn computer(&self) -> &str {
        self.connect.as_ref().map_or("", |connect| &connect.to.host)
    }

    /// Whether `said` can be said now.
    #[must_use]
    pub fn state(&self, said: &OnConnecting) -> CommandState {
        let goes_on = matches!(
            said,
            OnConnecting::Go
                | OnConnecting::SignIn
                | OnConnecting::Guest
                | OnConnecting::Same
                | OnConnecting::TryAgain
        );
        let refusal = match (said, &self.step) {
            _ if goes_on && self.waits != Waits::No => Some(t!("atlas-connect-waits-already")),
            (OnConnecting::Go, _) => {
                let typed = self.typed.as_deref().map_or(Typed::Nothing, Typed::read);
                let (line, leads) = file_kit::network::words::understood(&typed);
                (!leads).then_some(line)
            }
            (OnConnecting::Keep(_), _) if !self.can_keep() => Some(t!("atlas-connect-keep-which")),
            (OnConnecting::SignIn, Step::Who { name, .. }) if name.trim().is_empty() => {
                Some(t!("atlas-connect-no-name"))
            }
            _ => None,
        };
        refusal.map_or_else(CommandState::available, CommandState::unavailable)
    }

    /// Takes in the answer `say`.
    fn hear(&mut self, say: Say) -> Heard {
        self.waits = Waits::No;
        self.step = match say {
            Say::Connected(path) => return Heard::There(path),
            Say::Shares(_) => {
                let folder = self.connect.as_ref().and_then(|connect| connect.to.computer());
                return folder.map_or(Heard::Shown, Heard::There);
            }
            Say::SignIn { name, is_wrong, guests } => {
                Step::Who { name, password: Secret::default(), keep: true, is_wrong, guests }
            }
            Say::Passphrase { key, is_wrong } => {
                Step::Sealed { key, passphrase: Secret::default(), keep: true, is_wrong }
            }
            Say::HostKey { fingerprint, kind, has_another } => {
                Step::New { fingerprint, kind, has_another }
            }
            Say::Failed(Why::NotOffered) if !self.ways.is_empty() => {
                if let Some((connect, kind)) = self.connect.as_mut().zip(self.ways.pop_front()) {
                    connect.to.kind = kind;
                    // What was typed for the way before is not said on this
                    // one, where whoever answers might be told it in clear.
                    (connect.sign_in, connect.host_key) = (None, None);
                }
                return Heard::Asks;
            }
            Say::Failed(failed) => {
                let (said, how) = why(&failed, self.computer());
                match self.typed {
                    Some(_) => Step::Address(Some((said, how))),
                    None => Step::Failed(said, how),
                }
            }
            // Neither is an answer to what was asked.
            Say::Places(_) | Say::Done => return Heard::Shown,
        };
        Heard::Shown
    }

    /// Takes what the sheet holds into the next question, for the button
    /// `said`. False for one that is not there now.
    fn answer(&mut self, said: &OnConnecting) -> bool {
        let Some(connect) = &mut self.connect else { return false };
        match (said, &self.step) {
            (OnConnecting::SignIn, Step::Who { name, password, keep, .. }) => {
                let (name, password) = (name.trim().to_owned(), shown(password));
                connect.sign_in = Some(SignIn::Name { name, password, keep: *keep });
            }
            (OnConnecting::SignIn, Step::Sealed { key, passphrase, keep, .. }) => {
                let (key, passphrase) = (key.clone(), shown(passphrase));
                connect.sign_in = Some(SignIn::Key { key, passphrase, keep: *keep });
            }
            (OnConnecting::Guest, Step::Who { .. }) => connect.sign_in = Some(SignIn::Guest),
            (OnConnecting::Same, Step::New { fingerprint, .. }) => {
                connect.host_key = Some(fingerprint.clone());
            }
            (OnConnecting::TryAgain, Step::Failed(..)) => {}
            _ => return false,
        }
        true
    }

    /// Something was typed into a field, or a box was ticked. While it is
    /// connected with what they hold, they stay as they are.
    fn fill(&mut self, said: OnConnecting) {
        if self.waits != Waits::No {
            return;
        }
        match (said, &mut self.step) {
            (OnConnecting::Typed(text), Step::Address(trouble)) => {
                (self.typed, *trouble) = (Some(text), None);
            }
            (OnConnecting::Keep(keep), Step::Address(_)) => self.keep = keep,
            (OnConnecting::Name(typed), Step::Who { name, .. }) => *name = typed,
            (
                OnConnecting::Password(typed),
                Step::Who { password, .. } | Step::Sealed { passphrase: password, .. },
            ) => *password = typed,
            (OnConnecting::Remember(kept), Step::Who { keep, .. } | Step::Sealed { keep, .. }) => {
                *keep = kept;
            }
            _ => {}
        }
    }

    /// It has waited for a while.
    fn still_waits(&mut self) {
        if self.waits == Waits::Quietly {
            self.waits = Waits::Long;
        }
    }

    /// What tells the sheet that it takes a while.
    #[must_use]
    pub fn waits(&self) -> Option<Subscription<AtlasCommand>> {
        let waits = after(QUIET, |_| AtlasCommand::Connecting(OnConnecting::Waits));
        // Each question has a while of its own.
        (self.waits == Waits::Quietly).then(|| waits.key(self.question))
    }
}

fn shown(secret: &Secret) -> file_work::network::Secret {
    file_work::network::Secret(secret.expose_secret().to_owned())
}

/// What comes of an answer.
enum Heard {
    /// The sheet shows it.
    Shown,
    /// remote-files is asked for something else.
    Asks,
    /// The folder is at this path.
    There(String),
}

impl Atlas {
    /// Opens the sheet that asks for an address.
    pub(crate) fn connect(&mut self) {
        self.sheet = Some(Sheet::Connect(Connecting::asking(self.used().id(), String::new())));
    }

    /// Whether the pane `id` waits to go to `to` until a place is connected
    /// that `to` is on, or a computer said what it shares.
    pub(crate) fn connects_first(
        &mut self,
        id: PaneId,
        to: &Where,
        coming: &Left,
        cx: &mut Cx<Atlas>,
    ) -> bool {
        let Where::Folder(path) = to else { return false };
        let Some((address, at)) = self.leads_to(path) else { return false };
        let then = Some((to.clone(), coming.clone()));
        self.ask_to_connect(Connecting::to(id, address, at, then), cx);
        true
    }

    /// The address that the folder `path` is reached by, unless it is there
    /// already or no place is known there.
    fn leads_to(&self, path: &str) -> Option<(Address, Option<std::net::IpAddr>)> {
        let common = self.common.get();
        let others = common.others();
        if let Some(Place { address, state, .. }) = others.place_of(path) {
            return (*state != State::Connected).then(|| (address.clone(), None));
        }
        let host = computer_of(path)?;
        let Typed::Folder(address) = Typed::read(&format!("smb://{host}")) else { return None };
        let at = others.computer(&address.host).and_then(|computer| computer.at);
        Some((address, at))
    }

    /// Opens the computer that `about` is: the folder with what it shares,
    /// or the one it begins with.
    pub(crate) fn open_computer(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        let Some(address) = self.computer_of(about) else { return };
        let at = {
            let common = self.common.get();
            common.others().computer(&address.host).and_then(|computer| computer.at)
        };
        self.ask_to_connect(Connecting::to(self.used().id(), address, at, None), cx);
    }

    fn ask_to_connect(&mut self, sheet: Connecting, cx: &mut Cx<Atlas>) {
        self.sheet = Some(Sheet::Connect(sheet));
        self.ask_other(cx);
    }

    /// Asks remote-files for what the sheet says.
    fn ask_other(&mut self, cx: &mut Cx<Atlas>) {
        let network = self.common.get().others().network().clone();
        let Some(Sheet::Connect(sheet)) = &mut self.sheet else { return };
        let Some(connect) = sheet.connect.clone() else { return };
        sheet.question = next_question();
        sheet.waits = Waits::Quietly;
        let question = sheet.question;
        let ask =
            if is_computer(&connect.to) { Ask::Shares(connect) } else { Ask::Connect(connect) };
        cx.spawn(async move { network.ask(ask).await }, move |say| {
            AtlasCommand::Connecting(OnConnecting::Said(question, say))
        })
        .replacing(Open);
    }

    /// Something was said in the sheet that connects, or to it.
    pub(crate) fn connecting(&mut self, said: OnConnecting, cx: &mut Cx<Atlas>) {
        match said {
            OnConnecting::To(pane, typed) => {
                self.sheet = Some(Sheet::Connect(Connecting::asking(pane, typed)));
                return self.connecting(OnConnecting::Go, cx);
            }
            OnConnecting::Again(pane) => return self.connect_again(pane, cx),
            _ => {}
        }
        let Some(Sheet::Connect(sheet)) = &mut self.sheet else { return };
        match said {
            OnConnecting::Go => {
                let common = self.common.get();
                let connect = sheet.reads(common.others().computers().unwrap_or_default());
                drop(common);
                if connect.is_some() {
                    sheet.connect = connect;
                    sheet.step = Step::Address(None);
                    self.ask_other(cx);
                }
            }
            OnConnecting::SignIn
            | OnConnecting::Guest
            | OnConnecting::Same
            | OnConnecting::TryAgain => {
                if sheet.answer(&said) {
                    self.ask_other(cx);
                }
            }
            OnConnecting::Leave | OnConnecting::NotSame => {
                self.sheet = None;
                cx.cancel(Open);
            }
            OnConnecting::Waits => sheet.still_waits(),
            OnConnecting::Said(question, _) if question != sheet.question => {}
            OnConnecting::Said(_, say) => match sheet.hear(say) {
                Heard::Shown => sheet.heard = sheet.question,
                Heard::Asks => self.ask_other(cx),
                Heard::There(path) => self.connected(path, cx),
            },
            said => sheet.fill(said),
        }
    }

    /// The folder at `path` is there, and the pane goes to it.
    fn connected(&mut self, path: String, cx: &mut Cx<Atlas>) {
        let Some(Sheet::Connect(sheet)) = self.sheet.take() else { return };
        let (to, coming) = sheet.then.unwrap_or((Where::Folder(path), Left::default()));
        let is_there = self.pane(sheet.pane).is_some_and(|pane| *pane.place() == to);
        self.arrive(sheet.pane, to, coming, cx);
        if is_there {
            // It could not be read before.
            self.on_pane(sheet.pane, |pane, _| {
                if let Some(rows) = pane.rows_mut() {
                    rows.read_again();
                }
            });
        }
    }

    /// Connects to the place that the pane `id` is at, which went or asks
    /// who the person is.
    fn connect_again(&mut self, id: PaneId, cx: &mut Cx<Atlas>) {
        let Some(at) = self.pane(id).map(|pane| pane.place().clone()) else { return };
        let Some(path) = at.path() else { return };
        let address = {
            let common = self.common.get();
            common.others().place_of(path).map(|place| place.address.clone())
        };
        let found = address.map(|address| (address, None)).or_else(|| self.leads_to(path));
        if let Some((address, found)) = found {
            let then = Some((at, Left::default()));
            self.ask_to_connect(Connecting::to(id, address, found, then), cx);
        }
    }
}

#[cfg(test)]
mod tests;
