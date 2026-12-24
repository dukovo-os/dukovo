// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window server's settings file (windowd.json(5)) in the home folder
//! of the rows' desktop, which a row changes for as long as it needs to.

use std::fs;
use std::path::PathBuf;

use serde_json::{Map, Value};
use sysapi::Pid;

/// The file, which is again as it was once this is dropped.
#[derive(Debug)]
pub struct Settings {
    file: PathBuf,
    before: Option<Vec<u8>>,
    /// What the file said before.
    kept: Map<String, Value>,
    /// The process of the window server's that is told to read it again.
    server: u32,
}

impl Settings {
    /// The settings that the window server whose first process is `server`
    /// reads, as they are.
    ///
    /// # Errors
    ///
    /// When there is no folder for the file, or the file is not JSON.
    pub fn new(server: u32) -> Result<Settings, String> {
        let home = std::env::var_os("HOME").ok_or("there is no HOME for windowd.json")?;
        let folder = PathBuf::from(home).join(".config");
        fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        let file = folder.join("windowd.json");
        let before = match fs::read(&file) {
            Ok(before) => Some(before),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => None,
            Err(why) => return Err(format!("{}: {why}", file.display())),
        };
        let kept = match &before {
            Some(before) => serde_json::from_slice(before)
                .map_err(|why| format!("{}: {why}", file.display()))?,
            None => Map::new(),
        };
        Ok(Settings { file, before, kept, server })
    }

    /// Has the window server read the file with `value` for its part `part`,
    /// and the rest as it was.
    ///
    /// # Errors
    ///
    /// When the file cannot be written, or the window server is gone.
    pub fn set(&self, part: &str, value: Value) -> Result<(), String> {
        let mut settings = self.kept.clone();
        settings.insert(part.to_owned(), value);
        fs::write(&self.file, Value::Object(settings).to_string())
            .map_err(|why| format!("{}: {why}", self.file.display()))?;
        self.reload()
    }

    /// Has windowd read its settings again (SIGUSR1, windowd(1)).
    fn reload(&self) -> Result<(), String> {
        let server = Pid::try_from(self.server).map_err(|why| why.to_string())?;
        sysapi::process::kill(server, libc::SIGUSR1).map_err(|why| format!("windowd: {why}"))
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        let restored = match &self.before {
            Some(before) => fs::write(&self.file, before),
            None => fs::remove_file(&self.file),
        };
        // A row that changed nothing made no file. There is nothing else to
        // try if the person's file cannot be put back.
        if restored.is_ok() {
            let _ = self.reload();
        }
    }
}
