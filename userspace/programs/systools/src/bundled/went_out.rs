// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What bundled(8) reads on the internet, for a person who asks for it and by
//! itself.
//!
//! By itself it goes out once a day, for the catalogs and the makers' feeds of
//! the apps that are installed, and as updated(8) looks for updates each day.
//! `check = "off"` in updates.toml(5) ends both ([`by_itself`]): what a person
//! asks for still goes. Each server that is asked so is noted, by name
//! ([`settings_file::went_out`]), and Settings' Overview shows the notes. One
//! that a person asks for is not noted, as they know of it.
//!
//! The note is written before the server is asked, so that no way out of the
//! read leaves it out. When an app's server is missing in Settings, look in the
//! log for `went-out`: a file that cannot be written is said there.

use std::path::Path;

use settings_file::went_out::{self, What};

use super::state;
use crate::bundles::catalogs::{self, Catalog, Open};
use crate::bundles::registry::Place;
use crate::bundles::{feeds, python_index};
use crate::sysupdate::online::{Check, Settings};
use crate::util;

/// Why a server is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Goes {
    /// A person asked for it.
    Asked,
    /// bundled, or updated through it, does so each day.
    ByItself,
}

/// Whether bundled goes to the internet by itself. Settings that cannot be
/// read may say that it does not, and then it does not.
pub(super) fn by_itself() -> bool {
    #[cfg(not(test))]
    let settings = Settings::load();
    #[cfg(test)]
    let settings = Settings::load_from(Path::new(&state("updates.toml")));
    match settings {
        Ok(settings) => settings.check != Check::Off,
        Err(why) => {
            eprintln!("bundled: nothing is looked for by itself: {}", why.message);
            false
        }
    }
}

/// Reads `catalog` anew, and what it offers pip.
///
/// # Errors
///
/// As [`catalogs::open`].
pub(super) fn catalog(catalog: &Catalog, goes: Goes) -> Result<Open, String> {
    note(goes, Place::Everyone, &catalog.url);
    catalogs::open(catalog, Path::new(&state("catalogs")), Path::new(python_index::PUBLIC))
}

/// Reads anew the feed at `address`, rooted in `key`, of the bundle `id` that
/// is installed in `place`.
///
/// # Errors
///
/// As [`feeds::open`].
pub(super) fn feed(
    (place, id): (Place, &str),
    address: &str,
    key: &str,
    goes: Goes,
) -> Result<Open, String> {
    note(goes, place, address);
    feeds::open(Path::new(&state("feeds")), place, id, address, key)
}

/// Notes the server of `address`, which is asked for the apps of `place`, if
/// nobody asked for it.
fn note(goes: Goes, place: Place, address: &str) {
    if goes == Goes::Asked {
        return;
    }
    let clock = crate::timed::clock_of_notes();
    let noted = tuf::Url::parse(address).map_err(|why| why.to_string()).and_then(|url| {
        let host = url.host();
        let noted = match place {
            Place::Everyone => went_out::note(&file(None), What::Apps, host, clock),
            Place::User(uid) => went_out::note_for(uid, &file(Some(uid)), What::Apps, host, clock),
        };
        noted.map_err(|why| util::strip_os_error(&why))
    });
    if let Err(why) = noted {
        eprintln!("bundled: went-out: a server that is asked is not noted: {why}");
    }
}

/// Forgets what was asked for the apps of the person `uid`, who is removed.
pub(super) fn forget_person(uid: u32) {
    // There may be none.
    let _ = std::fs::remove_file(file(Some(uid)));
}

/// The file of the servers that everybody may know of, or of those that the
/// apps of one person are from.
fn file(of: Option<u32>) -> std::path::PathBuf {
    let file = of.map_or_else(|| went_out::APPS.into(), went_out::apps_of);
    #[cfg(test)]
    let file = Path::new(&state("went-out")).join(file.file_name().unwrap());
    file
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{Shared, daily};
    use super::*;
    use crate::bundles::minisign::SecretKey;
    use crate::bundles::registry::Installed;

    /// The servers noted for everybody, or for the person `of`.
    pub(in super::super) fn noted(of: Option<u32>) -> Vec<String> {
        went_out::read(&file(of)).unwrap().into_iter().map(|went| went.to).collect()
    }

    #[test]
    fn a_server_that_nobody_asked_for_is_noted_and_the_maker_s_of_one_person_for_them_alone() {
        use std::os::unix::fs::MetadataExt;
        let uid = sysapi::process::uid();
        for goes in [Goes::Asked, Goes::ByItself] {
            // No server is there: each is noted as it is asked.
            let key = "not a key";
            let everyone = (Place::Everyone, "org.example.notes");
            assert!(feed(everyone, "http://all.invalid/feed", key, goes).is_err());
            let one = (Place::User(uid), "org.example.jot");
            assert!(feed(one, "http://one.invalid/feed", key, goes).is_err());
            if goes == Goes::Asked {
                assert_eq!((noted(None), noted(Some(uid))), (Vec::new(), Vec::new()));
            }
        }
        assert_eq!(noted(None), ["all.invalid"]);
        assert_eq!(noted(Some(uid)), ["one.invalid"]);
        assert_eq!(std::fs::metadata(file(Some(uid))).unwrap().mode() & 0o777, 0o600);
        forget_person(uid);
        assert_eq!(noted(Some(uid)), Vec::<String>::new());
    }
    /// A computer with an app for everyone from the catalog of catalog.invalid,
    /// which updates by itself.
    fn from_a_catalog() -> Shared {
        let set = state("catalogs-set/example");
        std::fs::create_dir_all(&set).unwrap();
        std::fs::write(format!("{set}/url"), "https://catalog.invalid/c/\n").unwrap();
        std::fs::write(format!("{set}/root.json"), "no root, so nothing is connected to").unwrap();
        let shared = Shared::empty();
        let key = SecretKey::generate(&[7; 40]).unwrap().public();
        let (id, version, list) = ("org.example.notes".into(), "1.0".into(), "ab".repeat(32));
        let one = Installed { place: Place::Everyone, id, version, key, list, when: 1 };
        let mut registry = shared.lock();
        registry.record(one, Some("example"));
        registry.automatic.push((Place::Everyone, 1));
        drop(registry);
        shared
    }

    #[test]
    fn with_checks_off_a_day_passes_and_no_server_is_asked() {
        let shared = from_a_catalog();
        // What does not read may say off.
        for text in ["check = \"off\"\n", "check = \n"] {
            std::fs::write(state("updates.toml"), text).unwrap();
            assert!(!by_itself(), "{text}");
            daily(&shared, by_itself());
            assert_eq!(noted(None), Vec::<String>::new(), "{text}");
        }
        std::fs::write(state("updates.toml"), "check = \"notify\"\n").unwrap();
        daily(&shared, by_itself());
        assert_eq!(noted(None), ["catalog.invalid"]);
        std::fs::remove_file(state("updates.toml")).unwrap();
        assert!(by_itself(), "as it is without the file");
    }
}
