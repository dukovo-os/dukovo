// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where `dukovo` keeps things on a developer's computer.
//!
//! | | Linux and Dukovo | macOS | Windows |
//! |---|---|---|---|
//! | SDKs, toolchains, machines | `~/.local/share/dukovo` | `~/Library/Application Support/dukovo` | `%LOCALAPPDATA%\dukovo` |
//! | The developer's choices, and the key | `~/.config/dukovo` | the same | `%APPDATA%\dukovo` |
//!
//! On Dukovo the key is bundle(1)'s own, in `~/.local/share/bundle`, so that
//! an app packed with either is signed by one key.
//!
//! `XDG_DATA_HOME` and `XDG_CONFIG_HOME` move the two on Linux and Dukovo,
//! unless they hold no whole path, which their specification has ignored.
//! `DUKOVO_HOME` puts everything in one folder on every system.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use app_build::Error;

/// The folder of ours in each of the system's.
const OURS: &str = "dukovo";

/// The folders `dukovo` keeps things in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    /// What can be fetched or made again: SDKs, toolchains, machines.
    data: PathBuf,
    /// The developer's own choices.
    config: PathBuf,
    /// The developer's key.
    key: PathBuf,
}

impl Home {
    /// The folders of the person who runs this.
    ///
    /// # Errors
    ///
    /// If the system does not say where the person's home is.
    pub fn find() -> Result<Home, Error> {
        Home::of(std::env::consts::OS, std::env::home_dir(), &|name| {
            std::env::var_os(name).filter(|value| !value.is_empty())
        })
        .ok_or_else(|| {
            Error::new("this system does not say where your home folder is")
                .hint("Set DUKOVO_HOME to a folder for the SDK.")
        })
    }

    fn of(
        system: &str,
        home: Option<PathBuf>,
        variable: &dyn Fn(&str) -> Option<OsString>,
    ) -> Option<Home> {
        let folder = |name: &str| variable(name).map(PathBuf::from);
        if let Some(all) = folder("DUKOVO_HOME") {
            // rustup and Cargo are told of folders below it, and look for
            // them from elsewhere.
            let all = std::path::absolute(&all).ok()?;
            return Some(Home::all_in(all));
        }
        let (data, config) = match system {
            "windows" => (folder("LOCALAPPDATA")?, folder("APPDATA")?),
            "macos" => {
                let home = home?;
                (home.join("Library/Application Support"), home.join(".config"))
            }
            _ => {
                let at = |name: &str, usual: &str| {
                    let set = folder(name).filter(|folder| folder.is_absolute());
                    set.or_else(|| Some(home.as_ref()?.join(usual)))
                };
                (at("XDG_DATA_HOME", ".local/share")?, at("XDG_CONFIG_HOME", ".config")?)
            }
        };
        let config = config.join(OURS);
        let key = if system == "radix" { data.join("bundle") } else { config.clone() };
        Some(Home { data: data.join(OURS), config, key })
    }

    /// Every folder in `all`.
    fn all_in(all: PathBuf) -> Home {
        let config = all.join("config");
        Home { key: config.clone(), config, data: all }
    }

    /// Every folder in `all`, as `DUKOVO_HOME` puts them, for a test.
    #[cfg(test)]
    pub(crate) fn in_folder(all: &Path) -> Home {
        Home::all_in(all.to_path_buf())
    }

    /// The folder of everything that can be fetched or made again.
    #[must_use]
    pub fn data(&self) -> &Path {
        &self.data
    }

    /// The folder of the SDK `sdk`, with a folder for each of its packages.
    #[must_use]
    pub fn sdk(&self, sdk: &str) -> PathBuf {
        self.sdks().join(sdk)
    }

    /// The folder of every SDK.
    #[must_use]
    pub fn sdks(&self) -> PathBuf {
        self.data.join("sdk")
    }

    /// The folder of the toolchains made for the SDKs.
    #[must_use]
    pub fn toolchains(&self) -> PathBuf {
        self.data.join("toolchains")
    }

    /// The folder of the test machines and the names of other machines.
    #[must_use]
    pub fn machines(&self) -> PathBuf {
        self.data.join("machines")
    }

    /// The folder of the developer's choices.
    #[must_use]
    pub fn config(&self) -> &Path {
        &self.config
    }

    /// The folder of the developer's key.
    #[must_use]
    pub fn key(&self) -> &Path {
        &self.key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(system: &str, set: &[(&str, &str)]) -> Option<Home> {
        Home::of(system, Some("/home/alex".into()), &|name| {
            set.iter().find(|(known, _)| *known == name).map(|(_, value)| (*value).into())
        })
    }

    #[test]
    fn each_system_has_its_own_places() {
        let linux = of("linux", &[]).unwrap();
        assert_eq!(linux.sdk("1.1"), Path::new("/home/alex/.local/share/dukovo/sdk/1.1"));
        assert_eq!(linux.config(), Path::new("/home/alex/.config/dukovo"));
        let moved = of("radix", &[("XDG_DATA_HOME", "/big")]).unwrap();
        assert_eq!(moved.machines(), Path::new("/big/dukovo/machines"));
        let mac = of("macos", &[]).unwrap();
        assert!(mac.toolchains().starts_with("/home/alex/Library/Application Support/dukovo"));
        assert!(of("windows", &[]).is_none(), "Windows says where, or nobody does");
        let windows = of("windows", &[("LOCALAPPDATA", "/l"), ("APPDATA", "/r")]).unwrap();
        assert_eq!(windows.config(), Path::new("/r/dukovo"));
        let one = of("windows", &[("DUKOVO_HOME", "/one")]).unwrap();
        assert_eq!((one.sdks(), one.config()), ("/one/sdk".into(), Path::new("/one/config")));
    }

    #[test]
    fn on_dukovo_the_key_is_bundles_and_elsewhere_with_the_choices() {
        let key = |system: &str, set: &[(&str, &str)]| of(system, set).unwrap().key;
        assert_eq!(key("radix", &[]), Path::new("/home/alex/.local/share/bundle"));
        assert_eq!(key("radix", &[("XDG_DATA_HOME", "/big")]), Path::new("/big/bundle"));
        assert_eq!(key("linux", &[]), Path::new("/home/alex/.config/dukovo"));
        let all = [("DUKOVO_HOME", "/one")];
        for system in ["radix", "linux"] {
            assert_eq!(key(system, &all), Path::new("/one/config"));
        }
    }

    #[test]
    fn no_place_depends_on_the_folder_a_command_is_typed_in() {
        let set = of("linux", &[("DUKOVO_HOME", "kits")]).unwrap();
        assert_eq!(set.data(), std::env::current_dir().unwrap().join("kits"));
        let ignored = of("linux", &[("XDG_DATA_HOME", "share")]).unwrap();
        assert_eq!(ignored.data(), Path::new("/home/alex/.local/share/dukovo"));
    }
}
