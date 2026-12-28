// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::home::Home;
use crate::say::{Form, Say};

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

const ID: &str = "org.example.counter";

/// What a `bundle.toml` that names [`ID`] says.
fn named() -> Bundle {
    Bundle { id: ID.into(), ..Bundle::default() }
}

/// A bundle's folder with a program and a file of data.
fn bundle(folder: &Path) {
    let manifest = manifest::bundle::template(ID, "Counter", "Example", "MIT");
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
    sign_and_pack(&first, &named(), &secret, &one).unwrap();
    sign_and_pack(&second, &named(), &secret, &two).unwrap();
    assert_eq!(std::fs::read(&one).unwrap(), std::fs::read(&two).unwrap());
    let checked = dkv::signed::check_folder(&first).unwrap();
    assert_eq!(checked.key, secret.public());
}

#[test]
fn files_without_an_sdk_are_told_to_name_it() {
    let scratch = scratch("no-sdk");
    std::fs::write(
        scratch.0.join("bundle.toml"),
        "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\nversion = \"1.0.0\"\n\
         [files]\nfolders = [\"fonts\"]\n",
    )
    .unwrap();
    std::fs::create_dir(scratch.0.join("fonts")).unwrap();
    std::fs::write(scratch.0.join("fonts/one"), "1").unwrap();
    let env = Env {
        say: Say::uncolored(Form::Quiet),
        home: Home::in_folder(&scratch.0.join("home")),
        here: scratch.0.clone(),
        package: None,
        confined: None,
    };
    let error = stage_app(&env, Profile::Release, For::Pack).unwrap_err();
    assert_eq!(error.message, "1 to fix before the app can be packed");
    let finding = &check::of_project(&scratch.0).unwrap().findings[0];
    assert!(finding.fix.as_ref().unwrap().contains("sdk = "), "{finding:?}");
}

#[test]
fn a_file_that_an_install_would_refuse_leaves_the_one_there_was() {
    let secret = SecretKey::generate(&[9; 40]).unwrap();
    let scratch = scratch("refused");
    let folder = scratch.0.join("a");
    bundle(&folder);
    let out = scratch.0.join("out/one.dkv");
    sign_and_pack(&folder, &named(), &secret, &out).unwrap();
    let good = std::fs::read(&out).unwrap();
    // It unpacks to far more than its size: a reader takes it for a bomb.
    std::fs::write(folder.join("share/zeros"), vec![0; 32 << 20]).unwrap();
    let said = sign_and_pack(&folder, &named(), &secret, &out).unwrap_err();
    assert!(said.message.contains("an install would refuse"), "{said}");
    assert_eq!(std::fs::read(&out).unwrap(), good);
    let left = std::fs::read_dir(out.parent().unwrap()).unwrap().count();
    assert_eq!(left, 1, "nothing is left of what was refused");
}

#[test]
fn a_record_of_the_last_version_that_does_not_read_is_said_to_be_none() {
    let scratch = scratch("record");
    let env = Env {
        say: Say::uncolored(Form::Quiet),
        home: Home::in_folder(&scratch.0.join("home")),
        here: scratch.0.clone(),
        package: None,
        confined: None,
    };
    let manifest = manifest::bundle::template(ID, "Counter", "Example", "MIT");
    let last = || check::last_packed(&env, &scratch.0, "org.example.counter");
    assert_eq!(last(), None);
    let path = check::packed(&scratch.0, "org.example.counter");
    keep(&path, &manifest).unwrap();
    assert_eq!(last().as_deref(), Some(manifest.as_str()));
    std::fs::write(&path, &manifest[..manifest.len() / 2]).unwrap();
    assert_eq!(last(), None);
    keep(&path, &manifest).unwrap();
    assert_eq!(last().as_deref(), Some(manifest.as_str()), "the next one packed writes it anew");
}

#[test]
fn the_time_is_the_environments_or_the_start_of_1980() {
    assert_eq!(epoch(None).unwrap(), EPOCH);
    assert_eq!(epoch(Some("")).unwrap(), EPOCH);
    assert_eq!(epoch(Some("1700000000")).unwrap(), 1_700_000_000);
    assert!(epoch(Some("today")).is_err());
}

#[test]
fn a_bundle_whose_key_moved_is_signed_at_the_time_of_its_last_link() {
    let key = |seed: u8| SecretKey::generate(&[seed; 40]).unwrap();
    let (old, new) = (key(9), key(8));
    let since = i64::try_from(EPOCH).unwrap() + 5;
    let links = rollover::link(&old, ID, &new.public(), since);
    let time = |set| signing_time(&links, ID, Some(&new.public()), set).unwrap();
    assert_eq!(time(None), EPOCH + 5);
    assert_eq!(time(Some("1700000000")), 1_700_000_000);
    let said = signing_time(&links, ID, Some(&old.public()), None).unwrap_err();
    assert!(said.message.starts_with("rollover: its last link is not to the key"), "{said}");
    // One to try is signed with a key that the links say nothing of.
    assert_eq!(signing_time(&links, ID, None, None).unwrap(), EPOCH + 5);
    assert_eq!(signing_time("", ID, Some(&old.public()), None).unwrap(), EPOCH);
}

#[test]
fn a_new_version_says_what_it_asks_for_that_the_last_did_not() {
    assert_eq!(asks(&[]), None);
    assert_eq!(asks(&["notifications".into()]).unwrap(), "for one thing more: notifications");
    let two = ["notifications".to_string(), "network.outbound".to_string()];
    assert_eq!(asks(&two).unwrap(), "for two things more: notifications, network.outbound");
}
