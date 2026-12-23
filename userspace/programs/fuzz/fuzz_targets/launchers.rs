// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps in the desktop's menus (ADR 1203), from both sides. Any bytes
//! are read as bundled(8)'s list of launchers, and a list that is one is
//! written as it was and read again. Any text is taken as the launchers of
//! a bundle's manifest, which a publisher wrote: what a manifest may hold
//! has a name that a person sees whole, and goes through the list as it is.

#![forbid(unsafe_code)]
#![no_main]

use launchers::{Launcher, Task, read, write};
use libfuzzer_sys::fuzz_target;
use manifest::bundle;
use manifest::bundle::launchers::Launcher as Named;
use manifest::unseen::hides_characters;

/// A manifest whose launchers are `launchers`, a JSON array.
fn manifest_with(launchers: &str) -> String {
    format!(
        r#"{{"manifest_version": 3, "id": "org.example.app", "name": "App", "summary": "Does",
        "version": "1.0", "publisher": {{"name": "Example"}}, "license": "MIT",
        "requires_os": "1.0", "architectures": ["x86_64"],
        "programs": {{"app": {{"path": {{"x86_64": "bin/app"}}}}}},
        "permissions": {{"display": {{"need": "required"}}}},
        "entries": {{"launchers": {launchers}}}}}"#
    )
}

/// `launcher` of a manifest as the list has it.
fn listed(launcher: &Named) -> Launcher {
    let words =
        |line: &Option<bundle::Line>| line.as_ref().map_or_else(String::new, |l| l.0.clone());
    Launcher {
        id: format!("org.example.app/{}", launcher.id),
        name: launcher.name.as_ref().map_or_else(String::new, |name| name.0.clone()),
        summary: words(&launcher.summary),
        keywords: launcher.keywords.iter().map(|word| word.0.clone()).collect(),
        icon: launcher.icon.as_ref().map_or_else(String::new, |icon| icon.0.clone()),
        terminal: launcher.terminal,
        tasks: launcher
            .tasks
            .iter()
            .map(|task| Task { id: task.id.to_string(), name: task.name.0.clone() })
            .collect(),
        listed: true,
        ..Launcher::default()
    }
}

fuzz_target!(|data: &[u8]| {
    let mut input = data;
    while let Ok(Some(list)) = read(&mut input) {
        let written = write(&list);
        assert_eq!(read(&mut &*written).ok(), Some(Some(list)));
    }

    let text = String::from_utf8_lossy(data);
    let Ok(manifest) = bundle::from_json(&manifest_with(&text)) else { return };
    let list: Vec<Launcher> = manifest.launchers().iter().map(listed).collect();
    for launcher in &list {
        assert!(!launcher.name.trim().is_empty(), "{launcher:?}");
        assert!(!hides_characters(&launcher.name), "{launcher:?}");
    }
    assert_eq!(read(&mut &*write(&list)).ok(), Some(Some(list)));
});
