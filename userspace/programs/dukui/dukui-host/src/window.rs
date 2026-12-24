// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window of the developer's own system, Linux, macOS or Windows, that
//! shows a stage.
//!
//! [`show`] keeps the thread it is called on for the window, as macOS wants
//! the program's first, and runs the app on a second one. The window is
//! asleep until the system or the stage has something: it holds no timer
//! while nothing changes.
//!
//! What the person does here, the app is told as Dukovo tells it, so that a
//! preview is worked as the app will be: `keys` and `pointer` say what each
//! system does otherwise, and `typing`, `clipboard`, `reader` and `links`
//! join the app to the person's own input method, clipboard, screen reader
//! and browser. Dukovo has no pinch, no touch screen and no files dropped
//! from another program for its apps yet, and neither has this.
//!
//! winit does not tell everything of each system. On macOS, Quit in the
//! Dock and logging out end the program without asking the app, and what
//! the emoji panel and dictation insert does not arrive. On Windows a pen
//! is a touch, which is not heard. High contrast is followed on Linux
//! alone.

use std::cell::Cell;
use std::panic;
use std::path::PathBuf;
use std::rc::Rc;
use std::thread;

use dukui_platform::{Look, Size};
use winit::event_loop::EventLoopProxy;

use crate::desk::Dress;
use crate::stage::Stage;
use run::Wake;

pub use error::ShowError;

mod canvas;
mod clipboard;
mod error;
mod keys;
mod links;
mod pace;
mod pointer;
mod reader;
mod run;
mod scheme;
mod sight;
mod size;
mod typing;
mod view;

/// How a stage is shown.
#[derive(Clone, Debug)]
pub struct Show {
    /// The ID its window has for the system: Wayland's app ID, X11's class.
    pub id: String,
    /// What the app's windows are shown in. The wallpaper of
    /// [`Dress::Dukovo`] shows a little around the app's first window.
    pub dress: Dress,
    /// The look the app is told. With `follow`, its scheme is the system's,
    /// and changes with it.
    pub look: Look,
    /// The app is light or dark as the developer's system is.
    pub follow: bool,
    /// Where Dukovo's fonts are, for the titles in frames.
    pub fonts: Option<PathBuf>,
    /// The size its window opens with until the app's first window says
    /// one, in points.
    pub size: Size,
}

/// The systems whose windows differ in what they tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum System {
    Linux,
    Mac,
    Windows,
}

impl System {
    /// The one this program is built for.
    const HERE: System = if cfg!(target_os = "macos") {
        System::Mac
    } else if cfg!(windows) {
        System::Windows
    } else {
        System::Linux
    };
}

/// Tells the window that the app's thread ended, however it did.
struct Ended(EventLoopProxy<Wake>);

impl Drop for Ended {
    fn drop(&mut self) {
        // The loop may have ended first, over an error.
        let _ = self.0.send_event(Wake::Ended);
    }
}

/// Runs `app` on a second thread with a stage, and shows the stage in a
/// window of this system on this one, which must be the program's first. It
/// returns once `app` did.
///
/// The app begins once there is a window, which shows once the app drew
/// something. A program can do this once.
///
/// # Errors
///
/// [`ShowError`], whose words are for the person at the terminal. After
/// [`ShowError::Lost`] the app still runs on its thread, with nobody to see
/// it: the program is to end.
///
/// # Panics
///
/// As `app` does.
pub fn show<T: Send + 'static>(
    show: Show,
    app: impl FnOnce(Stage) -> T + Send + 'static,
) -> Result<T, ShowError> {
    let (events, look) = run::begin(&show)?;
    let stage = Stage::new(show.dress, look.clone());
    let desk = stage.desk();
    let ended = Ended(events.create_proxy());
    let running = Rc::new(Cell::new(None));
    let begun = Rc::clone(&running);
    let start = move || {
        let app = move || {
            let _ended = ended;
            app(stage)
        };
        thread::Builder::new().name("app".into()).spawn(app).map(|thread| begun.set(Some(thread)))
    };
    let shown = run::run(events, Show { look, ..show }, desk, Box::new(start));
    shown?;
    match running.take().map(thread::JoinHandle::join) {
        Some(Ok(done)) => Ok(done),
        Some(Err(panic)) => panic::resume_unwind(panic),
        // The loop ends without an error at the end of the app alone.
        None => Err(ShowError::Lost("it closed before the app began".into())),
    }
}
