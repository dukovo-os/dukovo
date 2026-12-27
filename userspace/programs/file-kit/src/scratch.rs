// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What tests share: a folder that goes with the test, rows without a disk,
//! and what a text says in English.

use std::fs;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use dukui::Text;
use dukui::i18n::{Catalog, Translations};
use file_work::plan::Moment;
use futures_core::Stream;

use crate::language::Language;
use crate::list::{Facts, Item, What};

/// A row called `name` that is a `what`, of which no more is known, in
/// English.
pub(crate) fn item(name: &str, what: What) -> Item {
    Item {
        key: name.into(),
        name: name.into(),
        what,
        kind: crate::kinds::of(name, what, None),
        hidden: name.starts_with('.'),
        facts: None,
        inside: None,
        trashed: None,
        opened: None,
        found: None,
        sort_key: Language::new("en-US").sort_key(name).into(),
    }
}

/// What is known of a file of `size` bytes that was changed `modified`
/// seconds after 1970 began.
pub(crate) fn facts(size: u64, modified: i64) -> Facts {
    Facts {
        size,
        on_drive: size,
        modified: Moment(modified, 0),
        made: None,
        mode: 0o100_644,
        owner: (1000, 1000),
        owner_name: "dana".into(),
        leads: None,
        seen: None,
        access: None,
    }
}

/// What `text` says in English, without the marks around its parts.
pub(crate) fn said(text: &Text) -> String {
    let translations = Translations::new(&["en-US"], &Catalog::new());
    translations.format(text).replace(['\u{2068}', '\u{2069}'], "")
}

/// What `stream` tells next. A test that waits for more than 20 seconds
/// has failed.
pub(crate) fn next<S: Stream + Unpin>(stream: &mut S) -> S::Item {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    let news = std::future::poll_fn(|context| Pin::new(&mut *stream).poll_next(context));
    let news = async { tokio::time::timeout(Duration::from_secs(20), news).await };
    runtime.block_on(news).expect("nothing was told").expect("the stream ended")
}

/// Counts the folders of this process, so that no two tests share one.
static MADE: AtomicU32 = AtomicU32::new(0);

/// A folder that is there while this is.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> Scratch {
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("file-kit-{}-{number}", std::process::id());
        // The folder's own path, since the one of the temporary files may
        // be a link.
        let folder = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&folder).unwrap();
        Scratch(folder)
    }

    /// Its path, with `rest` behind it.
    pub(crate) fn path(&self, rest: &str) -> String {
        let path = if rest.is_empty() { self.0.clone() } else { self.0.join(rest) };
        path.into_os_string().into_string().unwrap()
    }

    /// Writes `text` to the file `name`.
    pub(crate) fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    /// Makes the folder `name`, and those above it.
    pub(crate) fn folder(&self, name: &str) {
        fs::create_dir_all(self.0.join(name)).unwrap();
    }

    pub(crate) fn remove(&self, name: &str) {
        let path = self.0.join(name);
        if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }.unwrap();
    }

    pub(crate) fn rename(&self, from: &str, to: &str) {
        fs::rename(self.0.join(from), self.0.join(to)).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
