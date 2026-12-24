// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What opens a file, from what others wrote (ADRs 0760 and 1228): a file's
//! name, marks and first bytes, what a publisher says that an app opens and
//! brings, and bundled(8)'s answer.
//!
//! Whatever they are, nothing that acts goes to an app as what it is, what
//! came from elsewhere is asked about until somebody said yes, a host that is
//! shown is plainly a name, and no app opens a scheme that is kept.

#![forbid(unsafe_code)]
#![no_main]

use std::sync::LazyLock;

use file_types::marks::{Origin, trusted};
use file_types::{ANYTHING, Acts, Kind, Kinds, Look, Opening, TEXT};
use launchers::openers::{read, write};
use libfuzzer_sys::fuzz_target;
use manifest::bundle;
use manifest::bundle::opens::SCHEMES_KEPT;

/// The system's list.
static KINDS: LazyLock<Kinds> = LazyLock::new(|| {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../types");
    Kinds::read(folder.as_ref()).expect("the system's list of types")
});

/// A manifest whose app has `entries`, the rest of a JSON object after its
/// launcher.
fn manifest_with(entries: &str) -> String {
    format!(
        r#"{{"manifest_version": 3, "id": "org.example.app", "name": "App", "summary": "Does",
        "version": "1.0", "publisher": {{"name": "Example"}}, "license": "MIT",
        "requires_os": "1.0", "architectures": ["x86_64"],
        "programs": {{"app": {{"path": {{"x86_64": "bin/app"}}}}}},
        "permissions": {{"display": {{"need": "required"}}}},
        "entries": {{"launchers": [{{"id": "main", "program": "app"}}], {entries}}}}}"#
    )
}

/// The value of a mark, unless a file has none.
fn mark(value: &[u8]) -> Option<&[u8]> {
    (!value.is_empty()).then_some(value)
}

/// A file called `name` that begins with `head` and has these marks.
fn look(name: &str, url: &[u8], zone: &[u8], head: &[u8]) {
    let origin = Origin::of_values(mark(url), mark(zone));
    for shown in origin.iter().flat_map(|origin| [&origin.host, &origin.app]).flatten() {
        assert!(!shown.is_empty() && shown.bytes().all(|b| b.is_ascii_graphic()), "{shown:?}");
    }
    let asks_first = origin.as_ref().is_some_and(Origin::asks_first);
    if asks_first {
        let zone = trusted(&String::from_utf8_lossy(zone));
        let origin = Origin::of_values(mark(url), Some(zone.as_bytes()));
        assert!(!origin.expect("it has its marks still").asks_first(), "{zone:?}");
    }

    for may_run in [false, true] {
        let look = Look::of(&KINDS, (name, head), may_run, origin.clone());
        let acts = look.kind.and_then(Kind::acts);
        if look.opening == Opening::App {
            let is_quiet = match acts {
                None | Some(Acts::Launcher) => true,
                Some(Acts::Script) => !may_run && !asks_first,
                Some(_) => false,
            };
            assert!(is_quiet, "{name:?} is {acts:?}");
        }
        if acts.is_some() {
            let kind = look.kind.map_or("", Kind::name);
            assert!(look.opened_as() == TEXT || look.opened_as() == kind);
        }
        if let Some(link) = look.link {
            assert!(!link.is_empty() && !link.contains(char::is_control), "{link:?}");
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let mut parts = data.splitn(4, |&byte| byte == 0);
    let [name, url, zone, head] = [(); 4].map(|()| parts.next().unwrap_or_default());
    look(&String::from_utf8_lossy(name), url, zone, head);

    let mut input = data;
    if let Ok(answer) = read(&mut input) {
        assert_eq!(read(&mut &*write(&answer)).ok(), Some(answer));
    }

    let text = String::from_utf8_lossy(data);
    let Ok(manifest) = bundle::from_json(&manifest_with(&text)) else { return };
    let brought = manifest.entries.as_ref().map_or(&[][..], |entries| &entries.types);
    let parent = |name: &str| {
        let own = brought.iter().find(|own| own.name.0 == name)?;
        own.parent.as_ref().map(|parent| &*parent.0)
    };
    // A type of the system's is no app's to bring, which bundled sees to.
    for own in brought.iter().filter(|own| KINDS.by_type(&own.name.0).is_none()) {
        let types = KINDS.opened_as_brought(&own.name.0, parent);
        assert_eq!(types.first(), Some(&own.name.0));
        assert_eq!(types.last().map(String::as_str), Some(ANYTHING));
    }
    for opens in manifest.opens() {
        assert!(opens.launcher.is_some());
        assert!(opens.schemes.iter().all(|scheme| !SCHEMES_KEPT.contains(&&*scheme.0)));
    }
});
