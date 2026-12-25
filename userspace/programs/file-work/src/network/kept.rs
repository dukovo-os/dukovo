// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The places that a person keeps, as remote-files(8) writes them down.
//! They can be shown from here without a server that runs only to be asked.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use super::{Address, Place, State};

/// The file with the places that are kept, in the person's home.
pub const KEPT: &str = ".local/state/remote-files/places.json";

/// A place that is kept. It has no password.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// Where it leads.
    pub address: Address,
    /// Where the computer said it is, if it was found and not typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<IpAddr>,
    /// Whether it is signed in to as nobody in particular.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_guest: bool,
    /// Whether its password is in the person's keyring, and does not have to
    /// be typed at each sign-in. None for one that takes no password: it is
    /// NFS's, is come to as a guest, or knows the person by an SSH key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_password: Option<bool>,
    /// The name the person gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Kept {
    /// The place as it stands before anybody looks into it. None for an
    /// address that leads to no place.
    #[must_use]
    pub fn place(&self) -> Option<Place> {
        Some(Place {
            path: self.address.path()?,
            address: self.address.clone(),
            name: self.name.clone(),
            is_kept: true,
            state: State::Waiting,
            protocol: None,
            is_encrypted: false,
        })
    }
}

/// What is in [`KEPT`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptList {
    /// The places, in the order in which they were first kept.
    pub places: Vec<Kept>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_that_is_kept_waits_at_its_path() {
        let text = r#"{"places":[{"address":{"kind":"smb","host":"nas","folder":["media"]},
            "name":"Films"},{"address":{"kind":"smb","host":"nas"}}]}"#;
        let list: KeptList = serde_json::from_str(text).unwrap();
        let place = list.places[0].place().unwrap();
        assert_eq!(place.path, "/network/nas/media");
        assert_eq!((place.name.as_deref(), place.state), (Some("Films"), State::Waiting));
        assert_eq!(list.places[1].place(), None);
    }
}
