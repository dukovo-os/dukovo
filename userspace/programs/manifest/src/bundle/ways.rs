// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ways to start an app that its manifest adds beside the tasks of its
//! launchers (ADR 1291): the start at sign-in and the lines of the menu of
//! files.
//!
//! Whoever starts one names the launcher and, in the place of a task, the
//! way: [`AT_SIGN_IN`] or what [`of_file_action`] gives. The arguments come
//! from the manifest of the version that runs, as it starts
//! ([`Manifest::arguments_of`]), so nothing that asks for a start says what a
//! program is given. The `@` at a way's beginning is in no task's ID.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::Manifest;
use super::launchers::{Argument, Launcher, LauncherId, check_launcher_id};

/// The start of an app by itself, when the person signs in.
pub const AT_SIGN_IN: &str = "@sign-in";

/// What the way of a line of the menu of files begins with.
const FILE_ACTION: &str = "@file-";

/// The way of the line `id` of an app's in the menu of files.
#[must_use]
pub fn of_file_action(id: &str) -> String {
    format!("{FILE_ACTION}{id}")
}

/// `id`, `BUNDLE/LAUNCHER` or that with a way right behind it, as the launcher
/// and the way. The ID of a bundle can have an `@` of its own.
#[must_use]
pub fn split(id: &str) -> (&str, Option<&str>) {
    let slash = id.find('/').unwrap_or(id.len());
    let at = id[slash..].find('@');
    at.map_or((id, None), |at| (&id[..slash + at], Some(&id[slash + at..])))
}

/// Checks `way`: the ID of a task, or one of the ways of this module.
///
/// # Errors
///
/// When it is neither, saying what an ID is.
pub fn check_way(way: &str) -> Result<(), String> {
    if way == AT_SIGN_IN {
        return Ok(());
    }
    check_launcher_id(way.strip_prefix(FILE_ACTION).unwrap_or(way))
}

/// Whether `named`, the launcher of a start at sign-in or of a line of the
/// menu of files, is `launcher`, one of `launchers`: the first of these where
/// none is named.
fn starts(named: Option<&LauncherId>, launcher: &Launcher, launchers: &[Launcher]) -> bool {
    let first = || launchers.first().map(|first| &first.id);
    named.or_else(first) == Some(&launcher.id)
}

impl Manifest {
    /// The arguments that `launcher`, one of the bundle's, starts with by
    /// `way`, if it has that way. At sign-in an app that says nothing of it
    /// starts as it always does: the person has it start.
    #[must_use]
    pub fn arguments_of(&self, launcher: &Launcher, way: &str) -> Option<Vec<Argument>> {
        let launchers = self.launchers();
        let entries = self.entries.as_ref();
        if way == AT_SIGN_IN {
            let start = entries.and_then(|entries| entries.start.as_ref());
            let its = start.filter(|its| starts(its.launcher.as_ref(), launcher, &launchers));
            return Some(
                its.map_or_else(|| launcher.arguments.clone(), |its| its.arguments.clone()),
            );
        }
        if let Some(id) = way.strip_prefix(FILE_ACTION) {
            let action = entries?.file_actions.iter().find(|action| action.id == *id)?;
            let is_its = starts(action.launcher.as_ref(), launcher, &launchers);
            return is_its.then(|| action.arguments.clone());
        }
        let task = launcher.tasks.iter().find(|task| task.id.0 == *way)?;
        Some(task.arguments.clone())
    }
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::vec;

    use serde_json::{Value, json};

    use super::*;
    use crate::bundle::{from_json, template};

    #[test]
    fn a_way_stands_behind_the_launcher_and_no_bundle_s_own_sign_is_one() {
        let line = "org.example.write@2/main@file-count";
        assert_eq!(split(line), ("org.example.write@2/main", Some("@file-count")));
        for plain in ["org.example.write@2/main", "org.example.write@2", "nano", ""] {
            assert_eq!(split(plain), (plain, None));
        }
    }

    fn manifest(entries: &Value) -> Manifest {
        let text = template("org.example.write", "Write", "Example", "MIT");
        let mut manifest: Value = serde_json::from_str(&text).unwrap();
        manifest["permissions"] = json!({"display": {"why": "To show it", "need": "required"}});
        manifest["entries"] = entries.clone();
        from_json(&format!("{manifest:#}")).unwrap()
    }

    #[test]
    fn a_way_is_a_task_s_id_or_one_of_the_system_s_and_nothing_else() {
        for way in ["new", AT_SIGN_IN, &of_file_action("count")] {
            assert_eq!(check_way(way), Ok(()), "{way}");
        }
        let wrong =
            ["", "@", "@file-", "@sign-out", "@file-../x", "@file---x y", "--help", "@@file-a"];
        for way in wrong {
            assert!(check_way(way).is_err(), "{way}");
        }
    }

    #[test]
    fn the_arguments_of_a_way_are_the_manifest_s_and_only_for_the_launcher_it_names() {
        let manifest = manifest(&json!({
            "launchers": [
                {"id": "main", "program": "write", "arguments": ["--window"],
                 "tasks": [{"id": "new", "name": "New", "arguments": ["--new"]}]},
                {"id": "list", "program": "write"},
            ],
            "start": {"arguments": ["--hidden"]},
            "file_actions": [{"id": "count", "name": "Count", "types": ["text/*"],
                              "launcher": "list", "arguments": ["--count"]}],
        }));
        let launchers = manifest.launchers();
        let given = |at: usize, way: &str| {
            let its = manifest.arguments_of(&launchers[at], way)?;
            Some(its.into_iter().map(|argument| argument.0).collect::<Vec<_>>())
        };
        assert_eq!(given(0, "new"), Some(vec!["--new".to_owned()]));
        assert_eq!(given(0, AT_SIGN_IN), Some(vec!["--hidden".to_owned()]));
        // Another launcher of its that the person has start does as always.
        assert_eq!(given(1, AT_SIGN_IN), Some(vec![]));
        assert_eq!(given(1, "@file-count"), Some(vec!["--count".to_owned()]));
        assert_eq!(given(0, "@file-count"), None);
        assert_eq!(given(1, "@file-other"), None);
        assert_eq!(given(1, "new"), None);
    }

    #[test]
    fn an_app_that_says_nothing_of_sign_in_starts_then_as_it_always_does() {
        let manifest = manifest(&json!({}));
        let launchers = manifest.launchers();
        assert_eq!(manifest.arguments_of(&launchers[0], AT_SIGN_IN), Some(vec![]));
        assert_eq!(manifest.arguments_of(&launchers[0], "@file-count"), None);
    }
}
