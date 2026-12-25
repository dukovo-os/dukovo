// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a developer asks of an app through the environment of `bundle
//! develop`, which DukUI reads (`dukui`'s `app::past` and `app::desktop`):
//! that it keeps a recording of what enters it, that it begins with one,
//! that it opens its inspector, and that it says when it first shows.
//!
//! The sandbox of an installed app is given none of it, whoever starts it
//! with whatever environment: the app would write down what its person does
//! in it. A command that runs with the person's access has no sandbox, and
//! their whole environment.

use std::path::Path;

use crate::bundles::protocol::Found;
use crate::bundles::run::Sealed;

/// The recording an app begins with. A name that does not begin with `/` is
/// one in the app's folder, wherever the app sees that.
const REPLAY: &str = "DUKUI_REPLAY";
/// Everything a developer asks.
const ASKS: [&str; 5] = ["DUKUI_RECORD", "DUKUI_INSPECT", REPLAY, "DUKUI_REPLAY_TO", "DUKUI_TELL"];

/// What is asked of the app `found` in `caller`, the environment of who
/// starts it.
pub fn of(found: &Found, caller: &[(String, String)]) -> Vec<(String, String)> {
    if found.developed.is_none() {
        return Vec::new();
    }
    caller.iter().filter(|(name, _)| ASKS.contains(&name.as_str())).cloned().collect()
}

/// The settings that ask the same of the app in `sealed`, for its own
/// environment.
pub fn settings(sealed: &Sealed, caller: &[(String, String)]) -> Vec<String> {
    if sealed.developer.is_none() {
        return Vec::new();
    }
    let asked = caller.iter().filter(|(name, _)| ASKS.contains(&name.as_str()));
    let setting = |(name, value): &(String, String)| match name.as_str() {
        REPLAY => format!("{name}={}", Path::new(&sealed.path).join(value).display()),
        _ => format!("{name}={value}"),
    };
    asked.map(setting).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundles::developed::testing::{App, found, key, opened};

    fn environment(settings: &[(&str, &str)]) -> Vec<(String, String)> {
        settings.iter().map(|(name, value)| ((*name).into(), (*value).into())).collect()
    }

    #[test]
    fn an_app_that_runs_from_a_folder_hears_what_its_developer_asks_and_nothing_else() {
        let app = App::new("asks", &key(1));
        let found = found(&app);
        let caller = environment(&[
            ("DUKUI_RECORD", "1"),
            ("DUKUI_STARTED_FOR", "client"),
            ("DUKUI_REPLAY", "recording.jsonl"),
            ("LD_PRELOAD", "/tmp/x.so"),
            ("DUKUI_REPLAY_TO", "12"),
            ("DUKUI_INSPECT", "1"),
            ("DUKUI_TELL", "1"),
        ]);
        let asked = of(&found, &caller);
        let names: Vec<&str> = asked.iter().map(|(name, _)| name.as_str()).collect();
        let theirs =
            ["DUKUI_RECORD", "DUKUI_REPLAY", "DUKUI_REPLAY_TO", "DUKUI_INSPECT", "DUKUI_TELL"];
        assert_eq!(names, theirs);
        let sealed = opened(&found).unwrap();
        let theirs = [
            "DUKUI_RECORD=1",
            "DUKUI_REPLAY=/users/alex/applications/notes-dev/recording.jsonl",
            "DUKUI_REPLAY_TO=12",
            "DUKUI_INSPECT=1",
            "DUKUI_TELL=1",
        ];
        assert_eq!(settings(&sealed, &asked), theirs);
        assert_eq!(settings(&sealed, &caller), theirs);
        let elsewhere = environment(&[("DUKUI_REPLAY", "/users/alex/a.recording")]);
        assert_eq!(settings(&sealed, &elsewhere), ["DUKUI_REPLAY=/users/alex/a.recording"]);
    }

    #[test]
    fn an_installed_app_hears_nothing_of_it() {
        let app = App::new("asks-installed", &key(1));
        let mut found = found(&app);
        let mut sealed = opened(&found).unwrap();
        (found.developed, sealed.developer) = (None, None);
        let caller = environment(&ASKS.map(|name| (name, "1")));
        assert_eq!(of(&found, &caller), []);
        assert_eq!(settings(&sealed, &caller), [""; 0]);
    }
}
