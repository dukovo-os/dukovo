// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;

use super::serve::Used;
use super::*;

fn rotated(name: &str) -> (std::path::PathBuf, Keys) {
    let folder =
        std::env::temp_dir().join(format!("key-server-view-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let mut keys = Keys::open(&folder).unwrap();
    keys.make().unwrap();
    // File times are no finer than a few milliseconds.
    std::thread::sleep(Duration::from_millis(30));
    keys.rotate().unwrap();
    let keys = Keys::open(&folder).unwrap();
    (folder, keys)
}

#[test]
fn forget_takes_an_old_pair_and_never_the_keys_in_use() {
    let (folder, keys) = rotated("forget");
    let list = listed(&keys, &Uses::new(), 0);
    assert_eq!((list.len(), list[0].in_use, list[1].in_use), (2, true, false));
    let taken = forgettable(&keys, &list[1].thumbprint).unwrap();
    assert_eq!(taken.len(), 2, "the key that signs and the one that is asked with");
    assert!(forgettable(&keys, &taken[1]).is_ok());
    assert!(forgettable(&keys, &list[0].thumbprint).is_err());
    assert!(forgettable(&keys, "nothing").is_err());
    let _ = fs::remove_dir_all(folder);
}

#[test]
fn an_old_key_that_is_still_asked_for_is_not_unused() {
    let (folder, keys) = rotated("unused");
    let old = unused(&keys, &Uses::new());
    assert_eq!(old.len(), 2);
    let uses = |last| {
        let used = serde_json::from_value::<Used>(
            serde_json::json!({ "last": last, "day": 0, "today": 1 }),
        );
        Uses::from([(old[1].clone(), used.unwrap())])
    };
    assert!(unused(&keys, &uses(serve::now() + 1)).is_empty());
    assert_eq!(unused(&keys, &uses(1)).len(), 2, "asked only before it was replaced");
    let _ = fs::remove_dir_all(folder);
}

#[test]
fn status_says_the_addresses_and_that_the_thumbprint_is_to_be_compared() {
    let status = Status {
        on: true,
        running: true,
        port: 7500,
        addresses: vec!["http://10.0.0.5:7500".into(), "http://[fd00::5]:7500".into()],
        complete: true,
        keys: vec![Key {
            thumbprint: "abc".into(),
            in_use: true,
            since: Some("2027-01-01T10:00:00Z".into()),
            last_used: None,
            asked_today: Some(0),
        }],
    };
    let text = words(&status);
    assert!(text.contains("http://[fd00::5]:7500\n"), "{text}");
    assert!(text.contains("compare this with what the other computer shows"), "{text}");
    assert!(text.contains("last used never, 0 today"), "{text}");
    let line = json::line(&status).unwrap();
    json::assert_golden(&line, include_str!("../../../tests/json/key-server-status.json"));
}
