// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The commands the web console's follows and terminal panes run on
//! containers (ADRs 1150 and 1151), written from fields that are checked
//! first. authd writes them, so that admind sends it no command, and admind
//! checks the same fields, to refuse a wrong one by its name.

use accounts::console::Containers;

use super::cli::LINES_MAX;
use super::rules::check_name;

/// The field of `asked` that cannot work, and why, if there is one.
pub fn refusal(asked: &Containers) -> Option<(&'static str, String)> {
    if let Some(name) = &asked.name
        && let Err(failure) = check_name("container", name)
    {
        return Some(("name", failure.message));
    }
    if !asked.stats && !asked.logs {
        return Some(("stats", "a follow shows what containers use, a log, or both".into()));
    }
    if asked.logs && asked.name.is_none() {
        return Some(("logs", "a log is one container's: name it".into()));
    }
    if asked.lines > LINES_MAX {
        return Some(("lines", format!("a log starts with at most {LINES_MAX} lines")));
    }
    None
}

/// The command that follows `asked`, as words.
///
/// # Errors
///
/// The words of [`refusal`].
pub fn follow(asked: &Containers) -> Result<Vec<String>, String> {
    if let Some((_, why)) = refusal(asked) {
        return Err(why);
    }
    let mut words = vec!["containers".to_string(), "follow".to_string()];
    words.extend(asked.name.clone());
    if asked.stats {
        words.push("--stats".into());
    }
    if asked.logs {
        words.extend(["--logs".into(), "--lines".into(), asked.lines.to_string()]);
    }
    words.extend(["--output".into(), "json".into()]);
    Ok(words)
}

/// The command that opens a shell in the container `name`, as words.
///
/// # Errors
///
/// What is wrong with the name.
pub fn shell(name: &str) -> Result<Vec<String>, String> {
    check_name("container", name).map_err(|failure| failure.message)?;
    Ok(["containers", "shell", name].map(String::from).into())
}

/// The command that opens a shell in the devbox `name`, as words.
///
/// # Errors
///
/// What is wrong with the name.
pub fn devbox(name: &str) -> Result<Vec<String>, String> {
    check_name("devbox", name).map_err(|failure| failure.message)?;
    Ok(["devbox", "enter", name].map(String::from).into())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use accounts::console::Owner;

    use super::*;
    use crate::args::Args;
    use crate::containers::cli;

    fn asked(name: Option<&str>, stats: bool, logs: bool, lines: u32) -> Containers {
        Containers { owner: Owner::Mine, name: name.map(String::from), stats, logs, lines }
    }

    #[test]
    fn a_follow_is_json_lines_of_what_was_asked() {
        let words = |asked: &Containers| follow(asked).unwrap().join(" ");
        assert_eq!(words(&asked(None, true, false, 0)), "containers follow --stats --output json");
        assert_eq!(
            words(&asked(Some("web"), true, true, 200)),
            "containers follow web --stats --logs --lines 200 --output json"
        );
        assert_eq!(
            words(&asked(Some("web"), false, true, 0)),
            "containers follow web --logs --lines 0 --output json"
        );
    }

    #[test]
    fn the_commands_are_ones_that_containers_takes() {
        let taken = |words: Vec<String>| {
            let words = words.iter().skip(1).map(OsString::from).collect();
            cli::parse(&mut Args::new("containers", words)).is_ok()
        };
        for asked in [
            asked(None, true, false, 0),
            asked(Some("web"), true, false, 0),
            asked(Some("web"), true, true, LINES_MAX),
        ] {
            assert!(taken(follow(&asked).unwrap()), "{asked:?}");
        }
        assert!(taken(shell("web").unwrap()));
    }

    #[test]
    fn a_wrong_field_is_named_before_anything_runs() {
        let field = |asked: &Containers| refusal(asked).map(|(field, _)| field);
        for name in ["", "-x", "../x", "a b", "a/b", "web\n", ".web", "wëb"] {
            assert_eq!(field(&asked(Some(name), true, false, 0)), Some("name"), "{name:?}");
            assert!(shell(name).is_err() && devbox(name).is_err(), "{name:?}");
        }
        assert_eq!(field(&asked(Some("web"), false, false, 0)), Some("stats"));
        assert_eq!(field(&asked(None, true, true, 0)), Some("logs"));
        assert_eq!(field(&asked(Some("web"), false, true, LINES_MAX + 1)), Some("lines"));
        assert_eq!(field(&asked(Some("web"), false, true, LINES_MAX)), None);
    }

    #[test]
    fn a_shell_is_opened_by_its_container_s_or_its_devbox_s_command() {
        assert_eq!(shell("web").unwrap(), ["containers", "shell", "web"]);
        assert_eq!(devbox("dev").unwrap(), ["devbox", "enter", "dev"]);
    }
}
