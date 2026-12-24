// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's programs as the screen starts them, and the folder of all that
//! they leave.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::{fs, io};

use app_watch::alive::Alive;
use dukui_host::wire::Tell;

use super::Event;
use super::post::Post;
use super::screen::{Runs, Starts, Which};

/// How long the programs that were told to end are waited for as the window
/// closes. Each has a second and is killed after it, which a computer that is
/// busy takes a while for: one that still runs writes its files again.
const ENDS_MOST: Duration = Duration::from_secs(4);
/// How many folders of one process are tried before there is no place for
/// another.
const FOLDERS_MOST: u32 = 1000;

/// The threads that wait for a program to end.
type Ending = Arc<Mutex<Vec<JoinHandle<()>>>>;

/// Starts the app's programs.
pub struct Apps {
    folder: PathBuf,
    /// The number of the folder that the programs keep their files in.
    home: u64,
    /// Is told what comes from the programs.
    post: Post<Event>,
    ending: Ending,
}

impl Apps {
    /// Starts programs whose words go to `post`.
    ///
    /// # Errors
    ///
    /// When there is no folder for their files.
    pub fn new(post: Post<Event>) -> io::Result<Apps> {
        Ok(Apps { folder: folder()?, home: 0, post, ending: Ending::default() })
    }

    fn home(&self) -> PathBuf {
        self.folder.join(self.home.to_string())
    }
}

/// A folder of this window's own.
fn folder() -> io::Result<PathBuf> {
    let mut number = 0;
    loop {
        let name = format!("dukovo-preview-window-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            // A process that had this one's number left it.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && number < FOLDERS_MOST => {
                number += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

impl Starts for Apps {
    type Runs = App;

    fn start(&mut self, which: &Which, fresh: bool, number: u64) -> io::Result<App> {
        if fresh || self.home == 0 {
            self.home += 1;
            fs::create_dir(self.home())?;
        }
        let post = self.post.clone();
        let heard = move |one| post.put(Event::Heard(number, one));
        let alive = Alive::start(&which.program, which.test.as_deref(), &self.home(), heard)?;
        Ok(App { alive: Some(alive), ending: Arc::clone(&self.ending) })
    }

    fn recording(&self) -> PathBuf {
        self.folder.join("steps")
    }
}

impl Drop for Apps {
    /// Leaves nothing behind: neither a program nor its files.
    fn drop(&mut self) {
        let until = Instant::now() + ENDS_MOST;
        let ending = self.ending.lock().unwrap_or_else(PoisonError::into_inner);
        while ending.iter().any(|one| !one.is_finished()) && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        remove(&self.folder);
    }
}

fn remove(folder: &Path) {
    if let Err(error) = fs::remove_dir_all(folder) {
        eprintln!("{} stays: {error}", folder.display());
    }
}

/// A program of the app's that runs.
pub struct App {
    /// There until this is dropped.
    alive: Option<Alive>,
    ending: Ending,
}

impl Runs for App {
    fn tell(&self, tell: Tell) {
        if let Some(alive) = &self.alive {
            alive.tell(tell);
        }
    }

    fn printed(&self) -> Vec<String> {
        self.alive.as_ref().map_or_else(Vec::new, Alive::printed)
    }
}

impl Drop for App {
    /// Ends it, which nobody here waits for.
    fn drop(&mut self) {
        let Some(alive) = self.alive.take() else { return };
        // Where no thread starts, dropping it ends it all the same.
        if let Ok(ends) = thread::Builder::new().name("preview-ends".into()).spawn(|| alive.end()) {
            let mut ending = self.ending.lock().unwrap_or_else(PoisonError::into_inner);
            ending.retain(|one| !one.is_finished());
            ending.push(ends);
        }
    }
}
