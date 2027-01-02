// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What authd is asked for a launcher the person chose on the desktop (ADR
//! 1203), and what it answers.
//!
//! A launcher's ID says whose it is: `BUNDLE/LAUNCHER` is an app's, and one
//! word is the system's own. authd takes from the bundle, or from the
//! system's file, what the launcher starts: the window server and sessiond
//! name it, and no more.

use accounts::request::{Launched, Opens, Request, StartedFor};
use display::screen_link::Launches;
use launchers::run::Command;

use crate::sessions::Number;

/// What asks authd for `launcher`, or its task `task`, in session `number`,
/// to start as `how` says, in `folder` if one was chosen, and to come forward
/// by the token `activation` if the window server gave one.
///
/// # Errors
///
/// For an app as the administrator or in a folder, in words for the person:
/// an app has no rights but its own, and its sandbox none of the folders.
pub fn request(
    number: Number,
    launcher: &str,
    task: Option<String>,
    folder: Option<String>,
    how: Launches,
    activation: Option<String>,
) -> Result<Request, &'static str> {
    let Some((id, launcher)) = launcher.split_once('/') else {
        let whom = match how {
            Launches::Administrator => StartedFor::Administrator,
            Launches::Windowless => StartedFor::Client,
            Launches::InFront | Launches::Behind | Launches::InTerminal => StartedFor::Person,
        };
        let name = launcher.to_owned();
        return Ok(Request::ScreenProgram { number, name, task, folder, whom, activation });
    };
    if folder.is_some() {
        return Err("An app does not start in a folder.");
    }
    let opens = match how {
        Launches::InFront => Opens::InFront,
        Launches::Behind => Opens::Behind,
        Launches::InTerminal => Opens::InTerminal,
        Launches::Windowless => Opens::Nothing,
        Launches::Administrator => return Err("An app does not run as the administrator."),
    };
    let launched = Some(Launched { launcher: launcher.to_owned(), task });
    Ok(Request::ScreenApp { number, id: id.to_owned(), opens, launched, activation })
}

/// What asks authd for `command`, one of the person's own, in session
/// `number`: in a terminal and as the administrator as asked. The person
/// asked for it, so its window opens in front, by the token `activation` if
/// the window server gave one.
pub fn run(
    number: Number,
    command: Command,
    (terminal, administrator): (bool, bool),
    activation: Option<String>,
) -> Request {
    let Command { folder, words } = command;
    Request::ScreenRun { number, shown: true, terminal, administrator, activation, folder, words }
}

/// What authd answered for a program it started: the number of its process,
/// and whether that is the system's terminal. Nothing for what is no such
/// answer.
pub fn started(answer: &str) -> Option<(u64, bool)> {
    let answer = answer.trim();
    let terminal = answer.strip_suffix(" terminal");
    Some((terminal.unwrap_or(answer).parse().ok()?, terminal.is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launcher_of_an_app_s_and_one_of_the_system_s_are_asked_for_by_their_own_requests() {
        for (how, opens, activation) in [
            (Launches::Behind, Opens::Behind, None),
            (Launches::InFront, Opens::InFront, Some("a1".to_owned())),
        ] {
            let (launcher, task) = ("org.dukovo.notes@2/main", Some("today".to_owned()));
            let asked = request(40, launcher, task.clone(), None, how, activation.clone());
            let launched = Some(Launched { launcher: "main".into(), task });
            let id = "org.dukovo.notes@2".to_owned();
            let app = Request::ScreenApp { number: 40, id, opens, launched, activation };
            assert_eq!(asked, Ok(app));
        }
        for (how, whom, activation) in [
            (Launches::InFront, StartedFor::Person, Some("a1".to_owned())),
            (Launches::Administrator, StartedFor::Administrator, None),
            (Launches::Windowless, StartedFor::Client, None),
        ] {
            let (name, folder) = ("logs".to_owned(), Some("/volumes/stick".to_owned()));
            let program = Request::ScreenProgram {
                number: 40,
                name,
                task: None,
                folder: folder.clone(),
                whom,
                activation: activation.clone(),
            };
            assert_eq!(request(40, "logs", None, folder, how, activation), Ok(program));
        }
        let app = "org.dukovo.notes/main";
        assert!(request(40, app, None, None, Launches::Administrator, None).is_err());
        assert!(request(40, app, None, Some("/".to_owned()), Launches::InFront, None).is_err());
    }

    #[test]
    fn a_command_of_the_person_s_is_asked_for_word_for_word() {
        let words = vec!["./back up.sh".to_owned(), "--to=a b".to_owned()];
        let folder = "/users/ana".to_owned();
        let command = Command { folder: folder.clone(), words: words.clone() };
        for (terminal, activation) in [(true, None), (false, Some("a1".to_owned()))] {
            let asked = Request::ScreenRun {
                number: 40,
                shown: true,
                terminal,
                administrator: false,
                activation: activation.clone(),
                folder: folder.clone(),
                words: words.clone(),
            };
            assert_eq!(run(40, command.clone(), (terminal, false), activation), asked);
        }
    }

    #[test]
    fn authd_says_which_process_it_started_and_whether_it_is_a_terminal() {
        assert_eq!(started("412\n"), Some((412, false)));
        assert_eq!(started("412 terminal\n"), Some((412, true)));
        for no_process in ["", "terminal", "-3", "4 1", "412 window"] {
            assert_eq!(started(no_process), None, "{no_process:?}");
        }
    }
}
