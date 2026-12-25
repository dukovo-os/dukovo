// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's programs as the screen starts them, and the folder of all that
//! they leave.

use std::path::PathBuf;
use std::time::Duration;
use std::{fs, io, thread};

use app_watch::alive::Alive;
use dukui_host::folder::Folder;
use dukui_host::wire::Tell;

use super::Event;
use super::post::Post;
use super::screen::{Runs, Starts, Which};
use super::work::AtWork;

/// How long the programs that were told to end are waited for as the window
/// closes. Each has a second and is killed after it, which a computer that is
/// busy takes a while for: one that still runs writes its files again.
const ENDS_MOST: Duration = Duration::from_secs(4);

/// Starts the app's programs.
pub struct Apps {
    /// Of all that the programs leave, which goes with this.
    folder: Folder,
    /// The number of the folder that the programs keep their files in.
    home: u64,
    /// Is told what comes from the programs.
    post: Post<Event>,
    /// The programs that were told to end.
    ending: AtWork,
}

impl Apps {
    /// Starts programs whose words go to `post`.
    ///
    /// # Errors
    ///
    /// When there is no folder for their files.
    pub fn new(post: Post<Event>) -> io::Result<Apps> {
        let folder = Folder::new("dukovo-preview-window")?;
        Ok(Apps { folder, home: 0, post, ending: AtWork::default() })
    }

    fn home(&self) -> PathBuf {
        self.folder.path().join(self.home.to_string())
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
        Ok(App { alive: Some(alive), ending: self.ending.clone() })
    }

    fn recording(&self) -> PathBuf {
        self.folder.path().join("steps")
    }
}

impl Drop for Apps {
    /// Leaves nothing behind: neither a program nor its files.
    fn drop(&mut self) {
        self.ending.wait(ENDS_MOST);
    }
}

/// A program of the app's that runs.
pub struct App {
    /// There until this is dropped.
    alive: Option<Alive>,
    ending: AtWork,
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
        let ending = self.ending.begin();
        let ends = move || {
            alive.end();
            drop(ending);
        };
        // Where no thread starts, dropping it ends it all the same.
        let _ = thread::Builder::new().name("preview-ends".into()).spawn(ends);
    }
}
