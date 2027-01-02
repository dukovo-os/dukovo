// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a row, a card and a sheet say of another computer and of a place on
//! it.

use dukui::format;
use dukui::{Text, t};
use file_work::network::{Address, Computer, Kind, Place, State, Typed, Why};

/// The icon of `computer`.
#[must_use]
pub fn icon(computer: &Computer) -> &'static str {
    if computer.is_windows { "computer-laptop" } else { crate::places::SERVER }
}

/// What `computer` offers, by what is easiest to use: "Shared folders".
#[must_use]
pub fn offers(computer: &Computer) -> Text {
    let kinds = computer.offers.iter().map(|(kind, _)| *kind);
    match kinds.min_by_key(|kind| rank(*kind)) {
        Some(Kind::Nfs) => t!("file-kit-network-offers-nfs"),
        Some(Kind::Sftp) => t!("file-kit-network-offers-sftp"),
        Some(Kind::Smb) | None => t!("file-kit-network-offers-smb"),
    }
}

/// Where opening `computer` leads: to what it offers that is easiest to
/// use.
#[must_use]
pub fn address(computer: &Computer) -> Address {
    let first = computer.offers.iter().min_by_key(|(kind, _)| rank(*kind));
    offered(computer, first.copied().unwrap_or((Kind::Smb, None)))
}

/// Where `computer` lets people in by SSH, if it does.
#[must_use]
pub fn by_ssh(computer: &Computer) -> Option<Address> {
    let ssh = computer.offers.iter().find(|(kind, _)| *kind == Kind::Sftp)?;
    Some(offered(computer, *ssh))
}

fn offered(computer: &Computer, (kind, port): (Kind, Option<u16>)) -> Address {
    let host = computer.host.clone();
    Address { kind, host, port, user: None, folder: Vec::new(), from_top: false }
}

/// Which way is taken first: shares are listed, and SSH asks nobody to set
/// something up as NFS does.
fn rank(kind: Kind) -> u8 {
    match kind {
        Kind::Smb => 0,
        Kind::Sftp => 1,
        Kind::Nfs => 2,
    }
}

/// A line on what was `typed` as an address, and whether something can be
/// connected to by it.
#[must_use]
pub fn understood(typed: &Typed) -> (Text, bool) {
    let shown = |name: &str| format::file_name(name).into_owned();
    match typed {
        Typed::Nothing => (t!("file-kit-network-example"), false),
        Typed::Computer(host) => (t!("file-kit-network-computer", computer = shown(host)), true),
        Typed::Folder(address) => (leads(address), true),
        Typed::Unknown(scheme) => (t!("file-kit-network-unknown", scheme = shown(scheme)), false),
        Typed::Password => (t!("file-kit-network-password"), false),
        Typed::Unclear => (t!("file-kit-network-unclear"), false),
    }
}

/// Where `address` leads, as a sentence says it.
fn leads(address: &Address) -> Text {
    let computer = format::file_name(&address.server()).into_owned();
    if address.folder.is_empty() {
        return match address.kind {
            Kind::Smb => t!("file-kit-network-smb", computer = computer),
            Kind::Nfs => t!("file-kit-network-nfs-computer", computer = computer),
            Kind::Sftp => t!("file-kit-network-sftp-computer", computer = computer),
        };
    }
    let folder = format::file_name(&address.folder.join("/")).into_owned();
    match address.kind {
        Kind::Smb => t!("file-kit-network-smb-folder", folder = folder, computer = computer),
        Kind::Nfs => t!("file-kit-network-nfs-folder", folder = folder, computer = computer),
        Kind::Sftp => t!("file-kit-network-sftp-folder", folder = folder, computer = computer),
    }
}

/// How `place` stands, but for one that is reached and has nothing to say.
#[must_use]
pub fn stands(place: &Place) -> Option<Text> {
    match place.state {
        State::Waiting => Some(t!("file-kit-network-waiting")),
        State::Unreachable => Some(t!("file-kit-network-unreachable")),
        State::AsksWho => Some(t!("file-kit-network-asks-who")),
        State::Connected => {
            let protocol = Text::data(place.protocol.as_deref()?);
            Some(if place.is_encrypted {
                t!("file-kit-network-encrypted", protocol = protocol)
            } else {
                protocol
            })
        }
    }
}

/// Why the computer called `computer` was not connected to, and what can be
/// done, if that is anything.
#[must_use]
pub fn why(why: &Why, computer: &str) -> (Text, Option<Text>) {
    let computer = format::file_name(computer).into_owned();
    match why {
        Why::NoComputer => (
            t!("file-kit-network-no-computer", computer = computer),
            Some(t!("file-kit-network-no-computer-how")),
        ),
        Why::NoAnswer => (
            t!("file-kit-network-no-answer", computer = computer),
            Some(t!("file-kit-network-no-answer-how")),
        ),
        Why::NotOffered => (t!("file-kit-network-not-offered", computer = computer), None),
        Why::NoFolder => (t!("file-kit-network-no-folder", computer = computer), None),
        Why::Refused => (
            t!("file-kit-network-refused", computer = computer),
            Some(t!("file-kit-network-refused-how")),
        ),
        Why::OnlyAdministrators => (
            t!("file-kit-network-administrators", computer = computer),
            Some(t!("file-kit-network-administrators-how")),
        ),
        Why::TooOld => (
            t!("file-kit-network-too-old", computer = computer),
            Some(t!("file-kit-network-too-old-how")),
        ),
        Why::OtherHostKey { file, line, .. } => (
            t!("file-kit-network-other-key", computer = computer.clone()),
            Some(t!(
                "file-kit-network-other-key-how",
                file = file.clone(),
                line = line.to_string()
            )),
        ),
        Why::NoPlace => (t!("file-kit-network-no-place"), None),
        Why::TurnedOff => (t!("file-kit-network-off"), None),
        Why::Other(why) => (
            t!("file-kit-network-failed", name = computer),
            Some(Text::from(format::file_name(why).into_owned())),
        ),
    }
}
