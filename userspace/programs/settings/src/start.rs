// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a page starts another program: any command, and Atlas, the file
//! manager, at a folder or with a link that says what to do. Atlas is started
//! by the command of its launcher (launchers(5)), so what a task opens is said
//! in one place.
//!
//! All of it waits, so none is for the thread that draws.
//!
//! AI clients can use an Atlas that the person started, from the desktop or
//! from here, which bundled(8) sees by the programs above it (ADR 1266). That
//! holds only while the program that started it runs, so Settings goes on
//! without a window while an Atlas of its own does ([`Atlases`]).

use std::path::Path;
use std::process::{Child, Command, Stdio};

use dukui::prelude::*;
use dukui::{Attributes, ModelCommands};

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
pub fn begin(command: Command) -> Result<(), String> {
    let mut child = spawned(command)?;
    // Waited for, so that no ended process stays behind.
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn spawned(mut command: Command) -> Result<Child, String> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn().map_err(|why| why.to_string())
}

/// How many Atlases that Settings started run. One that hands what it was
/// started with to the Atlas that runs already ends at once.
#[derive(Debug, Default)]
pub struct Atlases(usize);

impl Atlases {
    /// Whether one does.
    #[must_use]
    pub fn run(&self) -> bool {
        self.0 > 0
    }
}

/// What [`Atlases`] hears.
#[derive(Clone, Debug, PartialEq)]
pub enum AtlasesCommand {
    /// Settings started this one.
    Began(Carried<Child>),
    /// One ended.
    Ended,
}

impl Commands for AtlasesCommand {
    fn id(&self) -> &'static str {
        match self {
            AtlasesCommand::Began(_) => "atlases.began",
            AtlasesCommand::Ended => "atlases.ended",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for AtlasesCommand {
    type Model = Atlases;
}

impl Model for Atlases {
    type Command = AtlasesCommand;

    fn run(&mut self, command: AtlasesCommand, cx: &mut ModelCx<Atlases>) {
        match command {
            AtlasesCommand::Began(atlas) => {
                self.0 += 1;
                let mut atlas = atlas.into_inner();
                // How it ended is Atlas's to say.
                cx.spawn_blocking(move || drop(atlas.wait()), |()| AtlasesCommand::Ended);
            }
            AtlasesCommand::Ended => self.0 -= 1,
        }
    }
}

/// Has Settings go on for as long as `atlas` runs, which a page started.
pub fn follow<C: Component>(atlas: Carried<Child>, cx: &mut Cx<C>) {
    cx.send(&Shared::<Atlases>::of_app(), AtlasesCommand::Began(atlas));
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
/// says: `atlas://connect`, or one of [`file_kit::asked::link`]. The page
/// [`follow`]s it.
///
/// # Errors
///
/// Why it did not start.
pub fn atlas_at(launchers: &Path, link: &str) -> Result<Carried<Child>, String> {
    spawned(link_command(launchers, link)?).map(Carried::new)
}

/// Opens `folder` in Atlas, whose launcher is in the folder `launchers`. The
/// page [`follow`]s it.
///
/// # Errors
///
/// Why it did not start.
pub fn atlas(launchers: &Path, shows: Shows, folder: &Path) -> Result<Carried<Child>, String> {
    spawned(atlas_command(launchers, shows, folder)?).map(Carried::new)
}

#[cfg(test)]
mod tests {
    use dukui::testing::TestApp;

    use super::*;
    use crate::tests::Folder;

    #[test]
    fn settings_goes_on_for_as_long_as_an_atlas_that_it_started_runs() {
        let folder = Folder::with("", "");
        let ended = folder.path().join("ended");
        let mut app = TestApp::new(crate::app(folder.files(), false));
        app.settle();
        let mut atlas = Command::new("sh");
        atlas.args(["-c", "sleep 0.5; : > \"$0\""]).arg(&ended);
        app.run(AtlasesCommand::Began(Carried::new(spawned(atlas).unwrap())));
        app.window(0).close();
        assert!(ended.exists(), "Settings did not wait for it");
        assert!(!app.is_running());
    }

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
