// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `actions box`: makes, starts, lists and removes the boxes of
//! [`actions::boxes`].
//!
//! It checks the folders, keeps the box, tells actionsd(8) that this
//! process is the box's, and becomes bundle(1), which builds what the
//! program sees and starts it. The process stays the same through that, so
//! actionsd finds the box above each client that runs in it.
//!
//! If clients in a box are asked about as "a program in this terminal", the
//! line that this program writes about it says why actionsd did not take
//! the box.

use std::io::{self, BufRead as _, BufReader, Read as _};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;

use actions::boxes::{self, Boxed, Boxes, Folder};
use actions::{BOX_KNOWN, Greeting};
use sysapi::deadline::Deadline;

use crate::args::BoxAsked;

/// The command that builds a box, and the word it knows it by.
const RUNNER: [&str; 2] = ["/system/commands/bundle", "run-box"];

/// How long actionsd has to answer. It asks the kernel alone.
const ANSWERS_WITHIN: Duration = Duration::from_secs(5);

/// The longest answer of actionsd's that is read.
const ANSWER_MOST: u64 = 1024;

/// Carries out `asked`.
///
/// # Errors
///
/// Why it is not done, in words for the person.
pub fn run(asked: BoxAsked) -> Result<ExitCode, String> {
    if Path::new(boxes::MARK).exists() {
        return Err("not from a box: a box is made and started outside of one".into());
    }
    let home = home()?;
    let kept = Boxes::of(&home);
    match asked {
        BoxAsked::Make { folders, internet, name, program } => {
            let folders = usable(&folders, &home)?;
            let boxed =
                named(&kept, name, Boxed { name: String::new(), folders, program, internet })?;
            kept.keep(&boxed)?;
            start(&boxed, &home)
        }
        BoxAsked::Start(name) => {
            let Some(boxed) = kept.load(&name)? else {
                return Err(format!(
                    "there is no box {name}: actions box list has those there are, and actions \
                     box --folder FOLDER makes one"
                ));
            };
            unchanged(&boxed, &home)?;
            start(&boxed, &home)
        }
        BoxAsked::List { json } => list(&kept, &home, json),
        BoxAsked::Remove(name) => {
            kept.remove(&name)?;
            say(&format!(
                "Removed the box “{name}”. Its folders stay as they are. What you allowed AI \
                 clients in it is in the list that actions prints, to be taken back.\n"
            ))
        }
    }
}

/// The person's home folder, by the real path that the box's folders have.
fn home() -> Result<String, String> {
    let home = std::env::home_dir().ok_or("you have no home folder")?;
    let real = std::fs::canonicalize(&home)
        .map_err(|err| format!("your home folder {}: {err}", home.display()))?;
    real.into_os_string().into_string().map_err(|_| "your home folder's name is no text".into())
}

/// The folders the person gave, each by its real path.
fn usable(given: &[(String, bool)], home: &str) -> Result<Vec<Folder>, String> {
    let real = given.iter().map(|(path, write)| {
        boxes::usable(Path::new(path), home).map(|path| Folder { path, write: *write })
    });
    real.collect()
}

/// `boxed` with its name: the one given, or that of its first folder. A box
/// that is there changes only when its name is given or its folders are the
/// same, so that two folders of one name do not share a box unasked.
fn named(kept: &Boxes, name: Option<String>, mut boxed: Boxed) -> Result<Boxed, String> {
    let given = name.is_some();
    let first = boxed.folders.first().map_or("", |folder| folder.path.as_str());
    boxed.name = name.unwrap_or_else(|| boxes::name_for(first));
    boxed.check()?;
    // A record that does not read is replaced: the person gives all of it.
    let old = kept.load(&boxed.name).unwrap_or_default();
    let Some(old) = old.filter(|old| *old != boxed) else { return Ok(boxed) };
    if !given && old.folders != boxed.folders {
        return Err(format!(
            "there is a box {} with other folders: give this one a name with --name",
            old.name
        ));
    }
    eprintln!("The box “{}” is changed, so AI clients in it are asked about anew.", boxed.name);
    Ok(boxed)
}

/// Checks that each folder of a box that was kept is what it was.
fn unchanged(boxed: &Boxed, home: &str) -> Result<(), String> {
    for folder in &boxed.folders {
        let real = boxes::usable(Path::new(&folder.path), home)
            .map_err(|why| format!("the box {} cannot start: {why}", boxed.name))?;
        if real != folder.path {
            return Err(format!(
                "the box {} cannot start: {} leads to {real} through a link, which it did not when \
                 the box was made",
                boxed.name, folder.path
            ));
        }
    }
    Ok(())
}

/// Tells actionsd of the box, and becomes its runner.
fn start(boxed: &Boxed, home: &str) -> Result<ExitCode, String> {
    if let Err(why) = register(boxed) {
        eprintln!("AI clients in this box are asked about as programs of this terminal: {why}");
    }
    eprintln!("{}", boxed.first_line(home));
    let [runner, word] = RUNNER;
    let err = Command::new(runner).arg(word).arg(boxed.json()?).exec();
    Err(format!("the box {} cannot start: {runner}: {err}", boxed.name))
}

/// Has actionsd name the clients in the box by it. Without a desktop there
/// is nobody to name them.
fn register(boxed: &Boxed) -> Result<(), String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Ok(());
    }
    let stream = crate::greeted(&Greeting::Box(Box::new(boxed.clone())))?;
    let failed = |err: io::Error| format!("actionsd does not answer: {err}");
    let answer = Deadline::new(&stream, ANSWERS_WITHIN).map_err(failed)?;
    let mut line = String::new();
    BufReader::new(answer.take(ANSWER_MOST)).read_line(&mut line).map_err(failed)?;
    match line.trim_end() {
        BOX_KNOWN => Ok(()),
        "" => Err("actionsd closed the connection".into()),
        why => Err(crate::call::printable(why)),
    }
}

/// Prints the boxes, a line each.
fn list(kept: &Boxes, home: &str, json: bool) -> Result<ExitCode, String> {
    let (found, failed) = kept.list();
    let mut text = String::new();
    for boxed in &found {
        if json {
            text.push_str(&boxed.json()?);
        } else {
            let started = format!(" It starts {}.", boxed.program_name());
            text.push_str(&crate::call::printable(&(boxed.first_line(home) + &started)));
        }
        text.push('\n');
    }
    if found.is_empty() && failed.is_empty() && !json {
        text = "There is no box. actions box --folder FOLDER makes one.\n".into();
    }
    for why in failed {
        eprintln!("actions: {why}");
    }
    say(&text)
}

fn say(text: &str) -> Result<ExitCode, String> {
    crate::write_out(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder for one test, which goes with it.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let path = std::env::temp_dir().join(format!("box-{}-{name}", std::process::id()));
            // It is there only after a run that was stopped.
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Scratch(std::fs::canonicalize(path).unwrap())
        }

        fn folder(&self, name: &str) -> String {
            let path = self.0.join(name);
            std::fs::create_dir_all(&path).unwrap();
            path.to_str().unwrap().into()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // What is left is in the system's folder for such files.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn of(folder: &str) -> Boxed {
        let folders = vec![Folder { path: folder.into(), write: true }];
        Boxed { name: String::new(), folders, program: vec![], internet: false }
    }

    #[test]
    fn a_box_of_other_folders_changes_only_by_its_name() {
        let home = Scratch::new("named");
        let kept = Boxes::of(home.0.to_str().unwrap());
        let (one, other) = (home.folder("a/Code"), home.folder("b/Code"));
        let first = named(&kept, None, of(&one)).unwrap();
        assert_eq!(first.name, "Code");
        kept.keep(&first).unwrap();
        assert_eq!(named(&kept, None, of(&one)), Ok(first));
        assert!(named(&kept, None, of(&other)).unwrap_err().contains("--name"));
        assert_eq!(named(&kept, Some("Code".into()), of(&other)).unwrap().folders[0].path, other);
        assert_eq!(named(&kept, Some("Two".into()), of(&other)).unwrap().name, "Two");
        let internet = Boxed { internet: true, ..of(&one) };
        assert!(named(&kept, None, internet).unwrap().internet);
    }

    #[test]
    fn a_box_whose_folder_moved_or_became_a_link_does_not_start() {
        let home = Scratch::new("moved");
        let path = home.0.to_str().unwrap();
        let code = home.folder("work/Code");
        let boxed = Boxed { name: "Code".into(), ..of(&code) };
        assert_eq!(unchanged(&boxed, path), Ok(()));
        std::fs::rename(home.0.join("work"), home.0.join("old")).unwrap();
        assert!(unchanged(&boxed, path).unwrap_err().contains("moved or removed"));
        std::os::unix::fs::symlink(home.0.join("old"), home.0.join("work")).unwrap();
        assert!(unchanged(&boxed, path).unwrap_err().contains("through a link"));
        std::fs::remove_file(home.0.join("work")).unwrap();
        let _ = home.folder("work");
        std::os::unix::fs::symlink(home.0.join("old/Code"), &code).unwrap();
        assert!(unchanged(&boxed, path).unwrap_err().contains("is a link"));
    }
}
