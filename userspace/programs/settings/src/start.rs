// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a page starts another program: any command, and Atlas, the file
//! manager, at a folder or with a link that says what to do. Atlas is started by its launcher (launchers(5)), as
//! the desktop starts it, so what a task opens is said in one place.
//!
//! All of it waits, so none is for the thread that draws.

use std::path::Path;
use std::process::{Command, Stdio};

/// The ID of Atlas's launcher.
const ATLAS: &str = "atlas";

/// What Atlas is to show of the folder that it is started in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// Its files.
    Files,
    /// What takes the most room in it, first.
    BySize,
}

impl Shows {
    /// The task of the launcher that does it.
    fn task(self) -> &'static str {
        match self {
            Shows::Files => "here",
            Shows::BySize => "by-size",
        }
    }
}

/// Starts `command`, which goes on when Settings is closed.
///
/// # Errors
///
/// Why it did not start.
pub fn begin(mut command: Command) -> Result<(), String> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|why| why.to_string())?;
    // Waited for, so that no ended process stays behind.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The command that opens `folder` in Atlas, as the launcher has it.
fn atlas_command(launchers: &Path, shows: Shows, folder: &Path) -> Result<Command, String> {
    let launcher = launchers::system_launcher(launchers, ATLAS)?;
    let words = launcher.command(Some(shows.task())).unwrap_or_default();
    let (program, words) = words.split_first().ok_or("Atlas's launcher does not have the task")?;
    let mut command = Command::new(program);
    command.args(words).current_dir(folder);
    Ok(command)
}

/// The command that has Atlas do what `link` says, as the desktop hands it
/// such a link.
fn link_command(launchers: &Path, link: &str) -> Result<Command, String> {
    let words = launchers::system_launcher(launchers, ATLAS)?.command(None).unwrap_or_default();
    let mut command = Command::new(words.first().ok_or("Atlas's launcher has no command")?);
    command.arg(link);
    Ok(command)
}

/// Has Atlas, whose launcher is in the folder `launchers`, do what `link`
/// says: `atlas://connect`, or one of [`file_kit::asked::link`].
///
/// # Errors
///
/// Why it did not start.
pub fn atlas_at(launchers: &Path, link: &str) -> Result<(), String> {
    begin(link_command(launchers, link)?)
}

/// Opens `folder` in Atlas, whose launcher is in the folder `launchers`.
///
/// # Errors
///
/// Why it did not start.
pub fn atlas(launchers: &Path, shows: Shows, folder: &Path) -> Result<(), String> {
    begin(atlas_command(launchers, shows, folder)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_is_started_in_the_folder_by_a_task_that_its_launcher_has() {
        let launchers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let words = |shows| {
            let command = atlas_command(&launchers, shows, Path::new("/data")).unwrap();
            assert_eq!(command.get_program(), "/system/commands/atlas");
            assert_eq!(command.get_current_dir(), Some(Path::new("/data")));
            command.get_args().map(|word| word.to_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(words(Shows::Files), ["."]);
        assert_eq!(words(Shows::BySize), ["atlas://by-size", "."]);
        assert!(atlas(Path::new("/nowhere"), Shows::Files, Path::new("/")).is_err());
        let command = link_command(&launchers, "atlas://connect").unwrap();
        assert_eq!(command.get_program(), "/system/commands/atlas");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["atlas://connect"]);
    }
}
