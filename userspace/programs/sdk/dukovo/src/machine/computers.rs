// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Dukovo computers `machine add` has named, kept in `machines.toml`
//! with the developer's choices.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use app_build::{Context, Error, Result};
use serde::{Deserialize, Serialize};

/// The file in the folder of the developer's choices.
const FILE: &str = "machines.toml";
/// The most computers a person keeps names for, and the largest file that
/// many of them make.
const COMPUTERS_MAX: usize = 100;
const FILE_MAX: u64 = 64 * 1024;

/// A computer that was added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Computer {
    /// `USER@HOST`, with the port where it is not SSH's own.
    pub address: String,
}

/// Every computer by its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Computers {
    /// The computers.
    #[serde(default)]
    pub machines: BTreeMap<String, Computer>,
}

impl Computers {
    /// Those kept in the folder `config` of the developer's choices, none if
    /// nothing was added.
    ///
    /// # Errors
    ///
    /// If the file cannot be read or is no list of computers.
    pub fn read(config: &Path) -> Result<Computers> {
        let path = config.join(FILE);
        let reading = || format!("reading {}", path.display());
        match fs::metadata(&path) {
            Ok(found) if found.len() > FILE_MAX => {
                Err(Error::new(format!("{} is too large", path.display())))
            }
            Ok(_) => toml::from_str(&fs::read_to_string(&path).context(reading)?).context(reading),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Computers::default()),
            Err(err) => Err(err).context(reading),
        }
    }

    /// Writes them.
    ///
    /// # Errors
    ///
    /// If there are too many or the file cannot be written.
    pub fn write(&self, config: &Path) -> Result<()> {
        if self.machines.len() > COMPUTERS_MAX {
            return Err(Error::new(format!("{COMPUTERS_MAX} computers are added already"))
                .hint("`dukovo machine remove NAME` takes one away."));
        }
        let path = config.join(FILE);
        let writing = || format!("writing {}", path.display());
        fs::create_dir_all(config).context(writing)?;
        let new = path.with_extension("new");
        fs::write(&new, toml::to_string(self).context(writing)?).context(writing)?;
        fs::rename(&new, &path).context(writing)
    }

    /// The computer `name`.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&Computer> {
        self.machines.get(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::testing::Folder;

    #[test]
    fn computers_are_kept_by_name_and_there_is_a_most() {
        let folder = Folder::new("computers");
        assert_eq!(Computers::read(folder.path()).unwrap(), Computers::default());
        let mut computers = Computers::default();
        computers.machines.insert("desk".into(), Computer { address: "alex@desk".into() });
        computers.write(folder.path()).unwrap();
        let read = Computers::read(folder.path()).unwrap();
        assert_eq!(read.find("desk").unwrap().address, "alex@desk");
        for n in 0..COMPUTERS_MAX {
            computers.machines.insert(format!("m{n}"), Computer { address: "a@b".into() });
        }
        assert!(computers.write(folder.path()).is_err());
        std::fs::write(folder.path().join(FILE), "x".repeat(70_000)).unwrap();
        assert!(Computers::read(folder.path()).unwrap_err().message.contains("too large"));
    }
}
