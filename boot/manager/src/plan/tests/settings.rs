// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use slots::envblock;

use super::*;

fn block(variables: &[(&str, &str)]) -> [u8; envblock::BLOCK] {
    envblock::write(&[], variables).unwrap()
}

#[test]
fn start_env_of_an_installed_system_reads() {
    let settings = Settings::decode(&block(&[
        ("start_kind", "installed"),
        ("start_root", ROOT),
        ("start_console", " console=ttyS0"),
        ("start_cmdline", "nokaslr"),
        ("start_timeout", "5"),
    ]))
    .unwrap();
    assert_eq!(settings, World::new().settings);
}

#[test]
fn start_env_of_a_test_image_holds_its_extra_entries() {
    let settings = Settings::decode(&block(&[
        ("start_kind", "tests"),
        ("start_timeout", "0"),
        ("start_extra1_title", "Dukovo disk check: erases the disk with serial X1"),
        ("start_extra1_flags", "selftest=bench"),
    ]))
    .unwrap();
    assert_eq!(settings.kind, Kind::Tests);
    assert_eq!(settings.timeout, 0);
    assert_eq!(settings.extras.len(), 1);
    assert_eq!(settings.extras[0].flags, "selftest=bench");
}

#[test]
fn a_broken_start_env_is_none() {
    assert_eq!(Settings::decode(b"not a block"), None);
    assert_eq!(
        Settings::decode(&block(&[("start_kind", "installed"), ("start_timeout", "5")])),
        None
    );
    assert_eq!(Settings::decode(&block(&[("start_kind", "other"), ("start_timeout", "5")])), None);
    let mut bad = [("start_kind", "live"), ("start_timeout", "ten")];
    assert_eq!(Settings::decode(&block(&bad)), None);
    bad[1].1 = "99999";
    assert_eq!(Settings::decode(&block(&bad)), None);
    let flags_without_title =
        [("start_kind", "tests"), ("start_timeout", "1"), ("start_extra2_flags", "x")];
    assert_eq!(Settings::decode(&block(&flags_without_title)), None);
}

#[test]
fn a_stick_default_is_install_or_try() {
    let stick = |default| {
        let mut variables = vec![("start_kind", "live"), ("start_timeout", "3")];
        variables.extend(default);
        Settings::decode(&block(&variables))
    };
    assert_eq!(stick(None).unwrap().default, LiveDefault::Install);
    assert_eq!(stick(Some(("start_default", "try"))).unwrap().default, LiveDefault::Try);
    assert_eq!(stick(Some(("start_default", "boot"))), None);
}
