// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The file of a trace: read, saved elsewhere, and written for Perfetto.

use std::fs::{self, File};
use std::io::{self, BufReader, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use dukui::format;
use dukui::prelude::*;
use trace_model::{Trace, read};

use super::command::TraceCommand;
use super::{Window, words};
use crate::look::Look;

/// A trace that was read.
pub struct Loaded {
    /// What of it shows.
    pub look: Look,
    /// Its file, which stays open: `dukovo trace` writes the next trace of
    /// the app in its place.
    pub file: TraceFile,
    /// The folder of the app's project, whose lines the trace names.
    pub project: Option<PathBuf>,
}

/// The open file of a trace.
#[derive(Clone)]
pub struct TraceFile(Arc<Mutex<File>>);

impl TraceFile {
    /// Copies all of it into the file `to`.
    pub fn copy(&self, to: &Path) -> io::Result<()> {
        whole(to, |mut new| {
            let mut file = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            file.rewind()?;
            io::copy(&mut *file, &mut new).map(|_| ())
        })
    }
}

/// Where a trace is read from.
#[derive(Clone)]
pub struct From {
    /// Its file.
    pub file: PathBuf,
    /// The folder of the app's project, if that is at hand.
    pub project: Option<PathBuf>,
}

impl From {
    /// Reads it beside the window's own work.
    pub fn read(self, cx: &mut Cx<Window>) {
        let read = move || Carried::new(load(&self.file, self.project));
        cx.spawn_blocking(read, TraceCommand::Loaded).replacing("load");
    }
}

/// Reads the trace in the file at `path`, of the app whose project is in
/// `project`.
pub fn load(path: &Path, project: Option<PathBuf>) -> Result<Loaded, Text> {
    let open = || {
        let file = File::open(path)?;
        let trace = read(BufReader::new(&file))?;
        Ok((file, trace))
    };
    let (file, trace) = open().map_err(|error: io::Error| {
        let name = words::clean(&path.file_name().unwrap_or_default().to_string_lossy());
        t!("files-not-read", name = name, reason = error.to_string())
    })?;
    let file = TraceFile(Arc::new(Mutex::new(file)));
    Ok(Loaded { look: Look::new(Arc::new(trace)), file, project })
}

/// Writes `trace` into the file `to` as Perfetto reads it.
pub fn export(trace: &Trace, to: &Path) -> io::Result<()> {
    whole(to, |file| trace_model::chrome::write(trace, file))
}

/// Has `write` write the file `to`, which is there whole or not at all.
fn whole(to: &Path, write: impl FnOnce(File) -> io::Result<()>) -> io::Result<()> {
    let beside = app_build::beside(to);
    let written = File::create(&beside).and_then(write).and_then(|()| fs::rename(&beside, to));
    written.inspect_err(|_| {
        // What is left of it is of no use. The first error is the one to say.
        _ = fs::remove_file(&beside);
    })
}

/// The title of the window that shows `trace` on the day `today`.
pub fn title(trace: &Trace, today: Option<Date>) -> Text {
    let name = words::clean(&trace.about.name);
    let length = words::time(trace.ran_ns());
    if trace.began.unix_ms == 0 {
        return t!("trace-window-title-of", name = name, length = length);
    }
    let began = SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(trace.began.unix_ms));
    let began = DateTime::from(began.unwrap_or(SystemTime::UNIX_EPOCH));
    let time = began.time();
    let minutes = i64::from(time.hour()) * 60 + i64::from(time.minute());
    let at = minutes * 60_000;
    if today.is_none_or(|today| began.date() == today) {
        t!("trace-window-title-at", name = name, at = at, length = length)
    } else {
        let day = format::date(began.date(), format::DateStyle::Medium);
        t!("trace-window-title-on", name = name, day = day, at = at, length = length)
    }
}

/// The name a file of `trace` has at first, with the ending `ending`.
pub fn file_name(trace: &Trace, ending: &str) -> String {
    let name = words::clean(&trace.about.name).to_lowercase();
    let name: String =
        name.chars().map(|one| if one.is_alphanumeric() { one } else { '-' }).collect();
    let name = name.trim_matches('-');
    format!("{}.{ending}", if name.is_empty() { "app" } else { name })
}

#[cfg(test)]
mod tests {
    use trace_model::sample;

    use super::*;

    #[test]
    fn a_trace_is_copied_whole_after_its_file_was_taken_away() {
        let folder = std::env::temp_dir().join(format!("trace-view-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("latest.dktrace"), folder.join("saved.dktrace"));
        fs::write(&from, sample::bytes()).unwrap();
        let loaded = load(&from, None).unwrap();
        fs::remove_file(&from).unwrap();
        for _ in 0..2 {
            loaded.file.copy(&to).unwrap();
            assert!(fs::read(&to).unwrap() == sample::bytes());
        }
        let missing = load(&from, None).err().expect("there is no such file");
        assert!(missing.in_english().contains("latest.dktrace"));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "nothing half written stays");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_is_named_for_the_app_and_never_for_a_folder() {
        let mut trace = sample::notes();
        assert_eq!(file_name(&trace, "dktrace"), "notes.dktrace");
        trace.about.name = "../My Notes/".into();
        assert_eq!(file_name(&trace, "json"), "my-notes.json");
        trace.about.name = "///".into();
        assert_eq!(file_name(&trace, "json"), "app.json");
    }
}
