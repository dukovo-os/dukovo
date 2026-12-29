// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The other programs a window starts: the terminal, for text and for
//! programs without a window of their own, an app by its bundle, and the
//! settings.
//!
//! Each runs on by itself. What it says goes nowhere, and only one that
//! could not be started at all is said here.

use std::fs::File;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use dukui::{Text, t};
use file_work::apps::Start;
use file_work::network::Address;

use crate::apps::{Installed, Starts};

/// The command that runs an app's programs, bundle(1).
const BUNDLE: &str = "/system/commands/bundle";

/// Opens a terminal in `folder` that runs `program` with `arguments`, or a
/// shell without one.
pub fn terminal(folder: &str, program: &[&str]) -> Result<(), Text> {
    let mut terminal = Command::new("terminal");
    terminal.current_dir(folder).args(program);
    start(terminal, |why| t!("atlas-no-terminal", why = why))
}

/// Opens a terminal that signs in by SSH to the computer of `address`. It
/// stays, so that why that failed can be read.
pub fn sign_in(address: &Address) -> Result<(), Text> {
    let command = ssh(address);
    let command = ["--stay"].into_iter().chain(command.iter().map(String::as_str));
    terminal("/", &command.collect::<Vec<_>>())
}

/// The command that signs in to the computer of `address`. It looks for the
/// names that remote-files(8) looks for, and has its key under the same one,
/// so that nobody compares a key twice.
fn ssh(address: &Address) -> Vec<String> {
    let mut command = vec!["ssh".to_owned()];
    let mut option = |option: &str| command.extend(["-o".to_owned(), option.to_owned()]);
    option(&format!("HostKeyAlias={}", address.known_name()));
    if !address.host.contains(['.', ':']) {
        option("CanonicalizeHostname=yes");
        option("CanonicalDomains=local");
    }
    if let Some(port) = address.port {
        option(&format!("Port={port}"));
    }
    let host = &address.host;
    let whom = address.user.as_ref().map_or_else(|| host.clone(), |user| format!("{user}@{host}"));
    command.extend(["--".to_owned(), whom]);
    command
}

/// Lets the program at `path` be run by whoever may read it. One that came
/// from elsewhere is asked about no more.
pub fn allow(path: &str) -> Result<(), Text> {
    let give = || {
        let file = File::open(path)?;
        file_types::marks::trust(&file)?;
        let mut rights = file.metadata()?.permissions();
        let mode = rights.mode();
        // Each who may read it may run it too.
        let run = mode | (mode & 0o444) >> 2;
        if run != mode {
            rights.set_mode(run);
            file.set_permissions(rights)?;
        }
        std::io::Result::Ok(())
    };
    give().map_err(|why| t!("atlas-not-allowed-to-run", why = why.to_string()))
}

/// Opens the page `name` of the manual.
pub fn manual(name: &str) -> Result<(), Text> {
    terminal("/", &["man", name])
}

/// Starts `app`, or says how it is used if it has nothing to show.
pub fn app(app: &Installed) -> Result<(), Text> {
    let name = Text::data(&app.name);
    match &app.starts {
        Starts::Launcher { id, terminal: false } => {
            let mut bundle = Command::new(BUNDLE);
            bundle.args(["run", "--launcher", id, &app.id]);
            start(bundle, |why| t!("atlas-no-app", why = why))
        }
        Starts::Launcher { id, terminal: true } => {
            terminal("/", &[BUNDLE, "run", "--launcher", id, &app.id])
        }
        Starts::Command(command) => {
            Err(t!("atlas-app-of-terminal", app = name, command = Text::data(command)))
        }
        Starts::Nothing => Err(t!("atlas-app-without-window", app = name)),
    }
}

/// The page of the settings that says what is copied, and how often.
pub const STORAGE_PAGE: &str = "storage";

/// The page of the settings that says whether files opened lately are listed.
pub const SUPER_MENU_PAGE: &str = "super-menu";

/// Opens the page `page` of the settings.
pub fn settings(page: &str) -> Result<(), Text> {
    let mut settings = Command::new("settings");
    settings.arg(page);
    start(settings, |why| t!("atlas-no-settings", why = why))
}

/// Starts the app of `start` with the files that docd handed it.
pub fn open(app: &Start) -> Result<(), Text> {
    file_kit::opening::start(app).map_err(|why| t!("atlas-no-app", why = why))
}

fn start(program: Command, or: impl FnOnce(String) -> Text) -> Result<(), Text> {
    file_kit::opening::leave(program).map_err(|why| or(why.to_string()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use file_types::marks::Origin;
    use file_work::network::Typed;

    use super::{allow, ssh};
    use crate::scratch::Scratch;

    #[test]
    fn a_terminal_signs_in_to_the_computer_that_was_met() {
        let command = |typed: &str| match Typed::read(typed) {
            Typed::Folder(address) => ssh(&address).join(" "),
            other => panic!("{other:?}"),
        };
        let local = "-o CanonicalizeHostname=yes -o CanonicalDomains=local";
        assert_eq!(
            command("sftp://dana@nas/films"),
            format!("ssh -o HostKeyAlias=nas {local} -- dana@nas")
        );
        assert_eq!(
            command("sftp://nas:2222"),
            format!("ssh -o HostKeyAlias=[nas]:2222 {local} -o Port=2222 -- nas")
        );
        assert_eq!(
            command("sftp://dana@studio.example.com"),
            "ssh -o HostKeyAlias=studio.example.com -- dana@studio.example.com"
        );
        assert_eq!(command("sftp://-v@[::1]"), "ssh -o HostKeyAlias=::1 -- -v@::1");
    }

    #[test]
    fn who_may_read_a_program_may_run_it_then() {
        let scratch = Scratch::new();
        scratch.write("a.sh", "echo a");
        let path = scratch.path("a.sh");
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        allow(&path).unwrap();
        assert_eq!(mode(), 0o750);
        allow(&path).unwrap();
        assert_eq!(mode(), 0o750);
        assert!(allow(&scratch.path("gone")).is_err());
    }

    #[test]
    fn a_program_from_elsewhere_is_asked_about_until_it_was_allowed() {
        let scratch = Scratch::new();
        scratch.write("a.sh", "echo a");
        let path = scratch.path("a.sh");
        let file = fs::File::open(&path).unwrap();
        file_types::marks::mark_saved(&file, "org.example.app").unwrap();
        // The filesystem of the temporary files may keep no such mark.
        let asks = || Origin::of(&file).map(|origin| origin.asks_first());
        if asks().is_some() {
            assert_eq!(asks(), Some(true));
            allow(&path).unwrap();
            assert_eq!(asks(), Some(false));
        }
    }
}
