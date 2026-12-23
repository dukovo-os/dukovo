// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let folder = std::env::temp_dir().join(format!("dukovo-pack-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    Scratch(folder)
}

/// A bundle's folder with a program and a file of data.
fn bundle(folder: &Path) {
    let manifest = manifest::bundle::template("org.example.counter", "Counter", "Example", "MIT");
    for (path, text) in [
        ("manifest.json", manifest.as_str()),
        ("bin/counter", "#!/bin/sh\n"),
        ("share/words", "words\n"),
    ] {
        let path = folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

#[test]
fn the_same_files_pack_to_the_same_bytes_whatever_their_modes_and_order() {
    let secret = SecretKey::generate(&[9; 40]).unwrap();
    let scratch = scratch("same");
    let (first, second) = (scratch.0.join("a"), scratch.0.join("b"));
    bundle(&first);
    bundle(&second);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o777);
        std::fs::set_permissions(second.join("share/words"), mode).unwrap();
    }
    let (one, two) = (scratch.0.join("out/one.dkv"), scratch.0.join("out/two.dkv"));
    sign_and_pack(&first, &secret, EPOCH, &one).unwrap();
    sign_and_pack(&second, &secret, EPOCH, &two).unwrap();
    assert_eq!(std::fs::read(&one).unwrap(), std::fs::read(&two).unwrap());
    let checked = dkv::signed::check_folder(&first).unwrap();
    assert_eq!(checked.key, secret.public());
}

#[test]
fn files_without_an_sdk_are_told_to_name_it() {
    let scratch = scratch("no-sdk");
    std::fs::write(
        scratch.0.join("bundle.toml"),
        "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    let env = Env {
        say: crate::say::Say::uncolored(crate::say::Form::Quiet),
        home: crate::home::Home::in_folder(&scratch.0.join("home")),
        here: scratch.0.clone(),
        package: None,
    };
    let error = stage_app(&env, Profile::Release, For::Pack).unwrap_err();
    assert!(error.message.ends_with("has no `sdk` line"), "{error}");
    assert!(error.hint.unwrap().contains("sdk = "));
}

#[test]
fn the_time_is_the_environments_or_the_start_of_1980() {
    assert_eq!(epoch(None).unwrap(), EPOCH);
    assert_eq!(epoch(Some("")).unwrap(), EPOCH);
    assert_eq!(epoch(Some("1700000000")).unwrap(), 1_700_000_000);
    assert!(epoch(Some("today")).is_err());
}

#[test]
fn a_new_version_says_what_it_asks_for_that_the_last_did_not() {
    assert_eq!(asks(&[]), None);
    assert_eq!(asks(&["notifications".into()]).unwrap(), "for one thing more: notifications");
    let two = ["notifications".to_string(), "network.outbound".to_string()];
    assert_eq!(asks(&two).unwrap(), "for two things more: notifications, network.outbound");
}
