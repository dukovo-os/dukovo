// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The second look at a profile's texts (ADR 0750). The first is the form:
//! no field of it is a serial number or a name. But a maker may write a
//! serial number into a field for a model, and an owner may set a model's
//! name to their own, so each text is held against every serial number,
//! asset tag and hardware address of this machine, and against the names
//! on it, before a person sees it. One that has any of them is not sent,
//! and the person is told which. Where some of what is looked for cannot
//! be read, there is no profile: nobody else would see what was missed.

use std::fs;
use std::io;
use std::path::Path;

use crate::ip;
use crate::reports::redact::{self, Lists, Redactor};

/// The fewest letters and digits a serial number has to be looked for
/// inside other texts: a shorter one is in too many of them.
const SECRET_MIN: usize = 5;

/// What no text of a profile may have in it.
pub struct Private {
    /// Finds the names, as whole words, and what looks like an address.
    redactor: Redactor,
    /// The names in lowercase, for a text that is one and nothing else: a
    /// name may be too short to be looked for as a word.
    names: Vec<String>,
    /// The serial numbers and addresses, their letters and digits alone.
    secrets: Vec<String>,
}

impl Private {
    /// What `lists` names, and the hardware addresses `addresses`.
    pub fn new(mut lists: Lists, addresses: &[String]) -> Private {
        let secrets = lists.serials.iter().chain(&lists.machine).chain(addresses);
        let secrets: Vec<String> =
            secrets.map(|secret| squeezed(secret)).filter(|s| s.len() >= SECRET_MIN).collect();
        // `Liddell's tower` names Alice Liddell.
        let words: Vec<String> = lists
            .users
            .iter()
            .filter(|name| name.contains(' '))
            .flat_map(|name| name.split_whitespace().map(str::to_string))
            .collect();
        lists.users.extend(words);
        let names = lists.users.iter().chain(&lists.hosts).chain(&lists.wifi);
        let names = names.map(|name| name.to_lowercase()).collect();
        Private { redactor: Redactor::new(lists), names, secrets }
    }

    /// This machine's.
    ///
    /// # Errors
    ///
    /// What cannot be read of it, in words.
    pub fn of_machine() -> Result<Private, String> {
        let lists = Lists::complete()?;
        let addresses = hardware_addresses(Path::new(ip::INTERFACES))
            .map_err(|_| "the network cards' addresses")?;
        Ok(Private::new(lists, &addresses))
    }

    /// Whether `text` has one of them in it. A version such as 1.23.0.4
    /// looks like an IPv4 address and is none here, where no field has one.
    pub fn is_in(&self, text: &str) -> bool {
        // A name is found as a whole word, and `_` joins words into one.
        let named = [text, &text.replace('_', " ")].iter().any(|text| {
            let found = redact::marks_in(&self.redactor.redact(text).0);
            found.total() > found.ipv4
        });
        let whole = text.trim().to_lowercase();
        let squeezed = squeezed(text);
        named
            || self.names.contains(&whole)
            || self.secrets.iter().any(|secret| squeezed.contains(secret))
    }
}

/// The letters and digits of `text`, in lowercase: a serial number is the
/// same with and without its spaces and dashes.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The files of an interface that hold a hardware address: the one it uses,
/// and a card's own while it is a bond's port and uses the bond's.
const ADDRESSES: [&str; 2] = ["address", "bonding_slave/perm_hwaddr"];

/// The hardware addresses of the network cards in `interfaces`, but the
/// loopback's, which is all zeros.
fn hardware_addresses(interfaces: &Path) -> io::Result<Vec<String>> {
    let mut addresses = Vec::new();
    for entry in fs::read_dir(interfaces)? {
        let interface = entry?.path();
        for file in ADDRESSES {
            match fs::read_to_string(interface.join(file)) {
                Ok(address) => addresses.push(address.trim().to_string()),
                // An interface that has none, or went just now.
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
    }
    addresses.retain(|address| address.bytes().any(|b| b.is_ascii_hexdigit() && b != b'0'));
    Ok(addresses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn private() -> Private {
        let lists = Lists {
            users: vec!["ann".into(), "Ann van Liddell".into(), "Bo".into()],
            hosts: vec!["pinetree".into(), "pinetree.example.org".into()],
            wifi: vec!["Lindenhof 7".into()],
            serials: vec!["7XK-19 Q2".into(), "44454c4c-3700-1058-804b-b7c04f4e4432".into()],
            machine: Some("8c2f1e5a90d34b6f".into()),
        };
        Private::new(lists, &["52:54:00:12:34:56".into()])
    }

    #[test]
    fn a_text_with_a_serial_number_or_an_address_in_it_is_found_however_it_is_written() {
        let private = private();
        for text in [
            "7XK-19 Q2",
            "Model S 7xk19q2",
            "Board/7XK 19-Q2/rev 3",
            "44454C4C37001058804BB7C04F4E4432",
            "NIC 525400123456",
            "NIC 52:54:00:12:34:56",
            "NIC 52-54-00-12-34-57", // no card's, but an address all the same
            "id 8C2F1E5A90D34B6F",
            "made for ann@example.org",
        ] {
            assert!(private.is_in(text), "{text}");
        }
    }

    #[test]
    fn a_name_is_found_as_a_whole_word_in_any_case() {
        let private = private();
        for text in [
            "PineTree tower",
            "Ann",
            "Ann's PC",
            "ANN_PC",
            "board_pinetree_2",
            "Tower of liddell",
            "lindenhof 7 router",
            " BO ",
        ] {
            assert!(private.is_in(text), "{text}");
        }
        for text in ["Channel board", "Pinetrees", "Bo 2", "Lindenhof 70", "OptiPlex 7040"] {
            assert!(!private.is_in(text), "{text}");
        }
    }

    #[test]
    fn a_version_that_looks_like_an_address_is_none() {
        assert!(!private().is_in("1.23.0.4"));
        assert!(!private().is_in("2B2QEXM7"));
    }

    #[test]
    fn a_short_serial_number_is_not_looked_for_inside_other_texts() {
        let lists = Lists { serials: vec!["1-2".into()], ..Lists::default() };
        assert!(!Private::new(lists, &[]).is_in("Model 512"));
    }

    #[test]
    fn the_addresses_are_the_cards_without_the_loopbacks() {
        let dir = std::env::temp_dir().join(format!("profile-private-{}", std::process::id()));
        for (name, address) in [("lo", "00:00:00:00:00:00\n"), ("net0", "52:54:00:12:34:56\n")] {
            fs::create_dir_all(dir.join(name)).unwrap();
            fs::write(dir.join(name).join("address"), address).unwrap();
        }
        // One that has no address.
        fs::create_dir_all(dir.join("tun0")).unwrap();
        assert_eq!(hardware_addresses(&dir).unwrap(), ["52:54:00:12:34:56"]);
        // A bond's port uses the bond's address, and has its own still.
        fs::create_dir_all(dir.join("net0/bonding_slave")).unwrap();
        fs::write(dir.join("net0/bonding_slave/perm_hwaddr"), "52:54:00:ab:cd:ef\n").unwrap();
        assert_eq!(hardware_addresses(&dir).unwrap(), ["52:54:00:12:34:56", "52:54:00:ab:cd:ef"]);
        // One whose address cannot be read is not passed over.
        fs::create_dir_all(dir.join("net1/address")).unwrap();
        assert!(hardware_addresses(&dir).is_err());
        fs::remove_dir_all(&dir).unwrap();
        assert!(hardware_addresses(&dir).is_err());
    }
}
