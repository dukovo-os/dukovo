// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the battery gate's script that compares (`lab/battery`, ADR
//! 1187): nothing else runs it before a person has a laptop's results to
//! hold against each other.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A result as `measure.sh` writes it.
fn result(run: &str, system: &str, machine: &str, used_mwh: u32) -> String {
    format!(
        "run = {run}\nsystem = {system}\nmachine = {machine}\nseconds = 3600\nused_mwh = \
         {used_mwh}\nfull_mwh = 42000\nnaps = 0\n"
    )
}

/// What `compare.sh` prints for `results`, both streams, and its status.
fn compare(name: &str, results: &[String]) -> (String, Option<i32>) {
    let folder = std::env::temp_dir().join(format!("battery-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let files: Vec<PathBuf> = results
        .iter()
        .enumerate()
        .map(|(at, text)| {
            let file = folder.join(format!("{at}.txt"));
            std::fs::write(&file, text).unwrap();
            file
        })
        .collect();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lab/battery/compare.sh");
    let output = Command::new("sh").arg(script).args(files).output().unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let text = [output.stdout, output.stderr].concat();
    (String::from_utf8(text).unwrap(), output.status.code())
}

#[test]
fn dukovo_may_draw_no_more_than_linux() {
    let ours = result("idle", "Dukovo 1.3.0", "Dell Inc. Test", 5000);
    let linux = result("idle", "Ubuntu 26.04.1 LTS", "Dell Inc. Test", 5600);
    // Windows ends its lines with CR and LF, and does not decide.
    let windows = result("idle", "Windows 11 Pro", "Dell Inc. Test", 4100).replace('\n', "\r\n");
    let (text, status) = compare("passes", &[ours.clone(), linux.clone(), windows]);
    assert_eq!(status, Some(0), "{text}");
    assert!(text.contains("Dukovo 1.3.0                       5.00 W     8.4 h"), "{text}");
    assert!(text.contains("Windows 11 Pro                     4.10 W"), "{text}");

    // One run that draws more fails the gate, whatever the others say.
    let asleep = [
        result("asleep", "Dukovo 1.3.0", "Dell Inc. Test", 500),
        result("asleep", "Ubuntu 26.04.1 LTS", "Dell Inc. Test", 300),
    ];
    let (text, status) = compare("fails", &[&[ours, linux][..], &asleep].concat());
    assert_eq!(status, Some(1), "{text}");
    assert!(
        text.contains("FAILED: asleep: Dukovo draws 0.50 W, more than Ubuntu 26.04.1 LTS"),
        "{text}"
    );
    assert!(!text.contains("FAILED: idle"), "{text}");
}

#[test]
fn what_cannot_be_compared_is_refused() {
    let ours = result("idle", "Dukovo 1.3.0", "Dell Inc. Test", 5000);
    let (text, status) = compare("alone", std::slice::from_ref(&ours));
    assert_eq!(status, Some(1), "{text}");
    assert!(text.contains("Nothing to compare"), "{text}");

    let other = result("idle", "Ubuntu 26.04.1 LTS", "LENOVO Test", 5600);
    let (text, status) = compare("laptops", &[ours.clone(), other]);
    assert_eq!(status, Some(2), "{text}");
    assert!(text.contains("it is of another laptop, LENOVO Test"), "{text}");

    let (text, status) = compare("twice", &[ours.clone(), ours.clone()]);
    assert_eq!(status, Some(2), "{text}");
    assert!(text.contains("there is a result of idle on Dukovo 1.3.0 already"), "{text}");

    let newer = result("idle", "Dukovo 1.3.1", "Dell Inc. Test", 5000);
    let (text, status) = compare("two-of-ours", &[ours.clone(), newer]);
    assert_eq!(status, Some(2), "{text}");
    assert!(text.contains("there is a result of idle on another Dukovo already"), "{text}");

    let (text, status) = compare("torn", &[ours, "run = idle\n".into()]);
    assert_eq!(status, Some(2), "{text}");
    assert!(text.contains("it says no "), "{text}");
}
