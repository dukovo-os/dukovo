// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::os::unix::fs::symlink;

use super::*;
use crate::ai::settings;
use crate::tests::Folder;

#[test]
fn each_setting_of_the_computer_is_what_the_system_s_files_say_or_as_built() {
    let folder = Folder::with("", "");
    let computer = folder.files().computer;
    fs::create_dir_all(folder.path().join("machine")).unwrap();
    let is = |key: &str| now(&computer, key);
    let word = |word: &str| Some(word.to_owned());
    for (key, built) in SESSION {
        assert_eq!(is(&format!("power.{key}")), word(built), "{key}");
    }
    assert_eq!(is("keyboard.layout"), word("us"));
    assert_eq!(is("reader.voice"), word("en"));
    assert_eq!(is("time.automatic"), word("false"));
    assert_eq!(is("time.zone"), None);
    assert_eq!(is("developers.allow"), None);

    let session = "sleep = 1800 # half an hour\nscreen-off = 0\nlid-close = \"lock\"\n";
    fs::write(&computer.session_settings, session).unwrap();
    fs::write(&computer.keyboard, keymap::setting_text("de")).unwrap();
    fs::write(&computer.timed, format!("{}\n", std::process::id())).unwrap();
    fs::write(&computer.snap, "daily = 14\n").unwrap();
    symlink("/system/resources/zoneinfo/Europe/Berlin", &computer.localtime).unwrap();
    for (key, says) in [
        ("power.sleep", "1800"),
        ("power.screen-off", "off"),
        ("power.lid-close", "lock"),
        ("power.power-button", "shut-down"),
        ("keyboard.layout", "de"),
        ("time.automatic", "true"),
        ("copies.daily", "14"),
        ("time.zone", "Europe/Berlin"),
    ] {
        assert_eq!(is(key), word(says), "{key}");
    }
}

/// What sessiond(8) and `session settings` have without a key is what a client
/// hears of it: a table that is another one's too is held to it here.
#[test]
fn what_session_toml_does_not_say_is_as_the_system_has_it() {
    let table = include_str!("../../../systools/src/session_settings.rs");
    let table: String = table.split_whitespace().collect::<Vec<_>>().join(" ");
    for (key, built) in SESSION {
        let its = table.split_once(&format!("name: \"{key}\"")).unwrap_or_else(|| panic!("{key}"));
        let its = its.1.split_once("built_in: Value::").unwrap().1;
        let value = match built.parse::<u32>() {
            Ok(number) => format!("Number({number})"),
            Err(_) if built == "off" => "Number(0)".to_owned(),
            Err(_) => format!("Word(\"{built}\")"),
        };
        assert!(its.starts_with(&value), "{key} is not {built}: {}", &its[..30]);
    }
}

/// A key that authd does not list is one that a client is offered and never
/// gets, after an administrator's password.
#[test]
fn every_setting_of_the_computer_is_one_that_authd_sets_and_can_be_read_here() {
    let list = include_str!("../../../systools/src/authd/plans/kinds.rs");
    let folder = Folder::with("", "");
    let whole: Vec<_> = settings().into_iter().filter(|its| its.whole).collect();
    assert_eq!(whole.len(), 15, "{whole:?}");
    for its in whole {
        assert!(list.contains(&format!("key: \"{}\"", its.name)), "{}", its.name);
        let read = now(&folder.files().computer, &its.name);
        assert!(read.is_some() || its.name == "time.zone", "{}", its.name);
    }
}

/// These let more run or keep fewer out. A client that asked for them would be
/// told that there are none.
#[test]
fn what_lets_more_in_is_not_among_the_settings_of_the_computer() {
    let names: Vec<String> = settings().into_iter().map(|its| its.name).collect();
    assert!(!names.iter().any(|name| name.starts_with("developers.")), "{names:?}");
}
