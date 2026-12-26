// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why something could not be done, and what to do about it.

use std::any::Any;
use std::fmt;
use std::path::Path;
use std::process::{Command, Output};

/// Why something could not be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// What went wrong, in a sentence without its full stop.
    pub message: String,
    /// What to do about it, for a line of its own.
    pub hint: Option<String>,
}

/// What may fail with an [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    /// An error that says `message`.
    pub fn new(message: impl Into<String>) -> Error {
        Error { message: message.into(), hint: None }
    }

    /// The error with a line on what to do about it.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Error {
        self.hint = Some(hint.into());
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// Says what was being done when something failed.
pub trait Context<T> {
    /// The value, or an error that begins with `what`. An [`Error`]'s hint
    /// stays.
    ///
    /// # Errors
    ///
    /// If there is no value.
    fn context(self, what: impl FnOnce() -> String) -> Result<T>;
}

impl<T, E: fmt::Display + 'static> Context<T> for std::result::Result<T, E> {
    fn context(self, what: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|why| {
            let hint = (&why as &dyn Any).downcast_ref::<Error>().and_then(|why| why.hint.clone());
            Error { message: format!("{}: {why}", what()), hint }
        })
    }
}

/// Reads the text of `path`.
pub(crate) fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).context(|| format!("reading {}", path.display()))
}

/// Writes `text` to `path`, and makes its folder if there is none.
pub(crate) fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(folder) = path.parent() {
        make_folder(folder)?;
    }
    std::fs::write(path, text).context(|| format!("writing {}", path.display()))
}

/// Makes the folder `path` and those above it.
pub(crate) fn make_folder(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).context(|| format!("making {}", path.display()))
}

/// Runs `cmd` and gives what it wrote, or an error with what it said.
///
/// # Errors
///
/// If the program is not there, or ends with a failure.
pub(crate) fn output(cmd: &mut Command) -> Result<Output> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let output = cmd.output().map_err(|err| not_run(&program, &err))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(Error::new(format!(
            "`{program}` failed ({}):\n{}",
            output.status,
            said.trim_end()
        )));
    }
    Ok(output)
}

/// Why `program` did not start.
pub(crate) fn not_run(program: &str, err: &std::io::Error) -> Error {
    if err.kind() == std::io::ErrorKind::NotFound {
        Error::new(format!("`{program}` is not installed"))
    } else {
        Error::new(format!("cannot run `{program}`: {err}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_to_do_about_an_error_stays_as_more_is_said_of_it() {
        let refused: Result<()> = Err(Error::new("it is shut").hint("Open it."));
        let error = refused.context(|| "going in".to_string()).unwrap_err();
        assert_eq!(error, Error::new("going in: it is shut").hint("Open it."));
        let other: std::result::Result<(), &str> = Err("no");
        assert_eq!(other.context(|| "asking".to_string()), Err(Error::new("asking: no")));
    }
}
