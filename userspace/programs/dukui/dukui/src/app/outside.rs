// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's folder for a program of the app that has no window, such as a
//! command in a terminal.

use std::path::PathBuf;

use super::{Folders, checked_bundle, made};
use crate::error::Result;

/// The folder [`data_folder`](super::data_folder) gives the app `id`, made
/// if it is not there, for a program that runs no [`App`](super::App).
/// [`stored`](crate::stored) reads and writes the files in it.
///
/// # Errors
///
/// The program is in a bundle whose manifest cannot be read or is another
/// app's.
pub fn data_folder_of(id: &str) -> Result<PathBuf> {
    let in_bundle = match std::env::current_exe() {
        Ok(program) => checked_bundle(id, &program)?.is_some(),
        Err(_) => false,
    };
    let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    Ok(made(Folders::of(id, &home, in_bundle).data))
}
