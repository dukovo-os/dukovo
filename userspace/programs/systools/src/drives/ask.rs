// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! unlock(8) and label(1) without an administrator: what the person at the
//! screen has done with a drive of theirs from a terminal there. authd(8)
//! does it, as for Atlas, and asks on the trusted prompt for what it needs.

use accounts::request::{Answer, Request};
use file_work::drives::{Ask, List, PATH, Refused, User};

use crate::account;
use crate::util::{Fail, fail};

/// The name of the drive `what`, a name in volumed's list or that of a
/// device in `/devices`, for a program that does not run as root. None for
/// root, which needs nobody, and for what is in no list.
pub(crate) fn asks_for(what: &str) -> Option<String> {
    if sysapi::process::euid() == 0 {
        return None;
    }
    let list = std::fs::read_to_string(PATH).ok()?;
    named(&List::read(&list).ok()?, what)
}

fn named(list: &List, what: &str) -> Option<String> {
    let device = what.strip_prefix("/devices/").unwrap_or(what);
    let place = what.strip_prefix("/volumes/").unwrap_or(what).trim_end_matches('/');
    let by_name = list.drives.iter().find(|drive| drive.name.as_deref() == Some(place));
    let drive = by_name.or_else(|| list.drives.iter().find(|drive| drive.device == device))?;
    drive.name.clone()
}

/// Has authd do `ask` with the drive `name`.
///
/// # Errors
///
/// Why it did not, in words.
pub(crate) fn have_done(ask: &Ask, name: &str) -> Result<(), Fail> {
    let asked = serde_json::to_string(ask).map_err(|err| fail(err.to_string()))?;
    match account::ask(&Request::Drives { asked, typed: None })? {
        Answer::Done(_) => Ok(()),
        Answer::Refused(why) => {
            let refused = serde_json::from_str(&why).unwrap_or(Refused::Failed(why));
            Err(fail(format!("{name}: {}", words(&refused))))
        }
    }
}

/// Why nothing was done with a drive.
fn words(refused: &Refused) -> String {
    match refused {
        Refused::InUse(users) => {
            let user = |user: &User| format!("{} (process {})", user.name, user.process);
            format!("in use by {}", users.iter().map(user).collect::<Vec<_>>().join(", "))
        }
        Refused::Gone => "there is no such drive any more, or it is not locked".into(),
        Refused::NotAllowed => {
            "only the person at the screen whose drive it is may do this without elevate".into()
        }
        Refused::Canceled => "left as it was".into(),
        Refused::TooLong(fit) => {
            format!("the name is too long: its format has room for {fit} characters")
        }
        Refused::Character(c) => format!("its format cannot have {c:?} in a name"),
        Refused::ReadOnly => "it can only be read".into(),
        Refused::Failed(why) => why.clone(),
    }
}

#[cfg(test)]
mod tests {
    use file_work::drives::{Drive, Kind, State, Whose};

    use super::*;

    #[test]
    fn a_drive_is_found_by_its_name_its_place_and_its_device() {
        let drive = |name: Option<&str>, device: &str| Drive {
            name: name.map(str::to_owned),
            device: device.into(),
            place: None,
            kind: Kind::Usb,
            state: State::Locked,
            format: None,
            size: 1,
            maker: None,
            number: None,
            whose: Whose::Files,
        };
        // A label can be another drive's device.
        let drives =
            vec![drive(None, "sda2"), drive(Some("HOLIDAY"), "sdb1"), drive(Some("sdb1"), "sdc")];
        let list = List { drives };
        for (what, name) in [
            ("HOLIDAY", Some("HOLIDAY")),
            ("/volumes/HOLIDAY/", Some("HOLIDAY")),
            ("/devices/sdc", Some("sdb1")),
            ("sdb1", Some("sdb1")),
            ("/devices/sdb1", Some("HOLIDAY")),
            ("sda2", None),
            ("", None),
        ] {
            assert_eq!(named(&list, what).as_deref(), name, "{what}");
        }
    }

    #[test]
    fn whoever_uses_a_drive_is_named() {
        let user = |name: &str, process| User { name: name.into(), process, window: false };
        let refused = Refused::InUse(vec![user("Terminal", 412), user("cp", 500)]);
        assert_eq!(words(&refused), "in use by Terminal (process 412), cp (process 500)");
    }
}
