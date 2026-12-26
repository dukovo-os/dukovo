// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window with a trace of the notes in it, for the tests and the
//! previews.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use dukui::prelude::*;
use trace_model::window::Opening;

use super::table::{self, Listing};
use super::viewing::{View, Viewing};
use super::{FIRST_SIZE, Has, ID, Link, Shows, Window, load, with_window};
use crate::look::Look;

/// A folder with the files of a window, which goes when this does.
pub struct Files(PathBuf);

impl Files {
    /// One with `bytes` as its trace.
    pub fn with(bytes: &[u8]) -> Files {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("dukovo-trace-stand-{}-{number}", std::process::id());
        let files = Files(std::env::temp_dir().join(name));
        fs::create_dir_all(&files.0).unwrap();
        files.write("trace.dktrace", bytes);
        files
    }

    /// Writes the file `name`.
    pub fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// Where they are.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The trace as the window shows it, or why it cannot, with `looks`
    /// having moved what is looked at.
    fn shows(&self, looks: fn(&mut Look)) -> Has {
        let Opening { trace, project, .. } = self.opening();
        let load::Loaded { mut look, file, project } = match load::load(&trace, project) {
            Ok(loaded) => loaded,
            Err(why) => return Has::Failed(why),
        };
        looks(&mut look);
        let mut listing = Listing::default();
        listing.take(table::listed(look.rows(), &look.below(), listing.sorts()));
        listing.select(look.thing());
        Has::Trace(Box::new(Shows { look, file, project, listing }))
    }

    /// What a window begins with that shows the trace.
    pub fn opening(&self) -> Opening {
        Opening {
            trace: self.0.join("trace.dktrace"),
            project: Some("/work/notes".into()),
            again: true,
            data: self.0.clone(),
        }
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        // What is left is in the folder for such things.
        _ = fs::remove_dir_all(&self.0);
    }
}

/// The window's app, which shows the trace of `bytes` as soon as it opens:
/// as large as `size`, with `view` below the lanes, after `looks` has moved
/// what is looked at.
pub fn app(bytes: &[u8], view: View, size: Size, looks: fn(&mut Look)) -> App {
    let files = Files::with(bytes);
    let link = Link::new(|_| Ok(()), std::sync::mpsc::channel().1);
    let open = move || {
        let mut window = Window::new(&files.opening(), Some(link.clone()));
        window.has = files.shows(looks);
        window
    };
    with_window(App::new(ID).model(Viewing { view, ..Viewing::default() }), size, open)
}

/// The same as large as it is at first, looking at what it does then.
pub fn app_at_first(bytes: &[u8], view: View) -> App {
    app(bytes, view, FIRST_SIZE, |_| {})
}
