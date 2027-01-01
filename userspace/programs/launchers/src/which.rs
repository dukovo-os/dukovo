// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which app a process is of, for what a person is shown: System monitor's
//! list and the desktop's list of what uses the battery.
//!
//! The kernel names the path that a program was started by, as the process
//! sees the files, and the files that it runs code from. A process in a view
//! of its own may have any program at any path, so a path counts only where
//! the file that the reader sees there is one that the process runs. Where the
//! kernel does not give a process's files, as of another person's, the path
//! is all there is ([`Sure::Path`]). No name is ever taken from a folder's
//! name or from what a program says of itself.
//!
//! Nothing that a program may do rests on this: the window server has its own
//! answer for that. When a program is not named as expected, compare the
//! `maps` of its process in `/processes` with the file's number
//! (`ls -i`).

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use manifest::bundle;

/// The program of the system's that is many, each started by a link to it.
const MANY: &str = "/system/commands/coreutils";

/// Where the system's programs are.
const COMMANDS: &str = "/system/commands/";

/// The most bytes read of a bundle's manifest.
const MANIFEST_MOST: u64 = 1024 * 1024;

/// What the kernel says of a process.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    /// The file name of its program.
    pub name: &'a str,
    /// The path that its program was started by.
    pub program: Option<&'a str>,
    /// The node numbers of the files that it runs code from, empty where the
    /// kernel does not give them.
    pub files: &'a [u64],
}

/// How sure an answer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sure {
    /// The process runs the very file at the path.
    File,
    /// The kernel gives the path alone.
    Path,
}

/// Where the program of a process is from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// An installed bundle, by its folder.
    Bundle(PathBuf),
    /// A program by its path, or by its name where the kernel gives no path.
    Program(String),
    /// A path at which there is another file than the one it runs: nothing
    /// that goes by the path is true of it.
    Another(String),
}

/// An app, as its launcher or its bundle's manifest has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// The launcher's ID, or the bundle's.
    pub id: String,
    /// What people call it.
    pub name: String,
    /// The file of its icon.
    pub icon: Option<PathBuf>,
    /// The folder of its program, which tells it from another of its name.
    pub folder: PathBuf,
}

/// The system's launchers and where bundles are installed.
#[derive(Clone, Debug, Default)]
pub struct Apps {
    /// The launchers of the system's programs, by the path of the program.
    launchers: HashMap<String, crate::Launcher>,
    applications: Vec<PathBuf>,
}

impl Apps {
    /// The launchers in the folder `launchers` and the bundles below each of
    /// `applications`, with why any launcher was passed over.
    #[must_use]
    pub fn read(launchers: &Path, applications: Vec<PathBuf>) -> (Apps, Vec<String>) {
        let (all, passed) = crate::system(launchers);
        // Of two launchers of one program the first that menus list counts.
        let mut by_program = HashMap::new();
        for system in all.iter().filter(|system| system.launcher.listed).chain(&all) {
            by_program.entry(system.program.clone()).or_insert_with(|| system.launcher.clone());
        }
        (Apps { launchers: by_program, applications }, passed)
    }

    /// Whether a launcher of the system's has the name `name`, in any case of
    /// letters.
    #[must_use]
    pub fn is_systems_name(&self, name: &str) -> bool {
        let name = name.trim().to_lowercase();
        self.launchers.values().any(|launcher| launcher.name.to_lowercase() == name)
    }

    /// Where the program of the process that `facts` are of is from, and how
    /// sure that is.
    #[must_use]
    pub fn origin(&self, facts: &Facts<'_>) -> (Origin, Sure) {
        let Some(path) = facts.program else {
            return (Origin::Program(facts.name.to_owned()), Sure::Path);
        };
        let sure = if facts.files.is_empty() {
            Sure::Path
        } else if fs::metadata(path).is_ok_and(|file| facts.files.contains(&file.ino())) {
            Sure::File
        } else {
            return (Origin::Another(path.to_owned()), Sure::File);
        };
        // One file is all of coreutils(1), and a process of it is named as
        // the link that it was started by. The name of a program with a
        // launcher is not taken from the process's own name.
        let link = format!("{COMMANDS}{}", facts.name);
        let path = if path == MANY && !self.launchers.contains_key(&link) { &link } else { path };
        let folder = self.applications.iter().find_map(|all| folder_in(all, path));
        (folder.map_or_else(|| Origin::Program(path.to_owned()), Origin::Bundle), sure)
    }

    /// The app of `origin`, if a launcher or a bundle's manifest names one.
    #[must_use]
    pub fn app(&self, origin: &Origin) -> Option<App> {
        match origin {
            Origin::Bundle(folder) => {
                let text = read_file(&folder.join("manifest.json"))?;
                let manifest = bundle::from_json(&text).ok()?;
                Some(App {
                    id: manifest.id.to_string(),
                    name: manifest.name.to_string(),
                    icon: manifest.icon.map(|file| folder.join(file.to_string())),
                    folder: folder.clone(),
                })
            }
            Origin::Program(path) => self.launchers.get(path).map(|launcher| App {
                id: launcher.id.clone(),
                name: launcher.name.clone(),
                icon: Some(PathBuf::from(&launcher.icon)),
                folder: Path::new(path).parent().map_or_else(PathBuf::new, Path::to_path_buf),
            }),
            Origin::Another(_) => None,
        }
    }
}

/// The text of the file `path`. What a person's own folder has in a file's
/// place, such as a pipe that nobody writes to, is not waited for.
fn read_file(path: &Path) -> Option<String> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
    file.metadata().ok().filter(fs::Metadata::is_file)?;
    let mut text = String::new();
    file.take(MANIFEST_MOST).read_to_string(&mut text).ok()?;
    Some(text)
}

/// The folder of the bundle in `all` that `program` is of.
fn folder_in(all: &Path, program: &str) -> Option<PathBuf> {
    let mut parts = Path::new(program).strip_prefix(all).ok()?.components();
    let folder = parts.next()?;
    // `commands` holds links to the runner and no bundle, and a path that
    // climbs out leads anywhere.
    let climbs = parts.clone().any(|part| !matches!(part, Component::Normal(_)));
    let bundles = folder.as_os_str() != "commands" && parts.next().is_some() && !climbs;
    bundles.then(|| all.join(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("which-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("apps/one/bin")).unwrap();
        folder
    }

    #[test]
    fn a_path_counts_only_where_the_process_runs_the_file_that_is_there() {
        let folder = folder("path");
        let program = folder.join("apps/one/bin/one");
        fs::write(&program, "x").unwrap();
        let node = fs::metadata(&program).unwrap().ino();
        let apps = Apps { applications: vec![folder.join("apps")], ..Apps::default() };
        let path = program.to_str().unwrap();
        fn facts<'a>(path: &'a str, files: &'a [u64]) -> Facts<'a> {
            Facts { name: "one", program: Some(path), files }
        }
        let bundle = Origin::Bundle(folder.join("apps/one"));
        assert_eq!(apps.origin(&facts(path, &[node])), (bundle.clone(), Sure::File));
        assert_eq!(apps.origin(&facts(path, &[])), (bundle, Sure::Path));
        let another = Origin::Another(path.to_owned());
        assert_eq!(apps.origin(&facts(path, &[node + 1])), (another.clone(), Sure::File));
        assert_eq!(apps.app(&another), None);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_bundle_is_called_by_its_manifest_and_never_by_its_folder() {
        let folder = folder("manifest");
        let apps = Apps { applications: vec![folder.join("apps")], ..Apps::default() };
        assert_eq!(apps.app(&Origin::Bundle(folder.join("apps/one"))), None);
        fs::remove_dir_all(folder).unwrap();
    }
}
