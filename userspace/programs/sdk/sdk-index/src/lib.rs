// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The signed index of an SDK's packages (ADR 1240): what `dukovo` reads
//! and `ob sdk` writes, so that the two cannot differ.
//!
//! The index is a TUF repository, made and checked with the `tuf` crate.
//! Each package of each SDK is one target, `1.1/rust.tar.zst`, and each
//! build of a program to download is one, `dukovo/1.2.0/linux-x86_64`: of
//! `dukovo` itself, and of those that draw its windows. What a
//! target's `custom` fields say is an [`Entry`]. A field that an older
//! `dukovo` does not know is ignored, and so is an entry of a kind it does
//! not know.
//!
//! The files are those of the releases of `dukovo-os/sdk`, which have one
//! flat name each. A mirror, and the folder `ob sdk --local` writes, lie
//! out in the same way:
//!
//! | Below the repository | What it holds |
//! |---|---|
//! | [`INDEX_TAG`]`/` | `N.root.json`, `N.targets.json`, `N.snapshot.json`, `timestamp.json` |
//! | `1.1/` | The packages of SDK 1.1, `SHA256.rust.tar.zst` |
//! | `dukovo-1.2.0/` | The programs of `dukovo` 1.2.0, `SHA256.dukovo-linux-x86_64` and others |
//!
//! [`make`] packs and signs, with the feature of that name.
#![forbid(unsafe_code)]

#[cfg(feature = "make")]
pub mod make;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Where the SDK's releases are.
pub const REPOSITORY: &str = "https://github.com/dukovo-os/sdk/releases/download";

/// The release the index's files are on, which moves with each signing.
pub const INDEX_TAG: &str = "index";

/// What a package's file name ends with.
pub const ARCHIVE: &str = ".tar.zst";

/// The number of an SDK: that of the Dukovo it belongs to, `1.1`, or of
/// one that is to come, `1.2-beta.1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Number {
    /// The release's first number.
    pub major: u16,
    /// Its second.
    pub minor: u16,
    /// Which beta of the release it is, if it is one.
    pub beta: Option<u16>,
}

impl Number {
    /// The number of the SDK that belongs to the version `version` of Dukovo:
    /// `1.1` of 1.1.0 and of what mends it, and `1.1-beta.2` of 1.1.0-beta.2,
    /// which must not be taken for the SDK of the release. Any other version
    /// before a release has that of the release.
    ///
    /// # Errors
    ///
    /// If `version` is no version.
    pub fn of_version(version: &str) -> Result<Number, BadNumber> {
        let version = version.split('+').next().unwrap_or(version);
        let (release, before) = version.split_once('-').unwrap_or((version, ""));
        let mut parts = release.splitn(3, '.');
        let (major, minor) = parts.next().zip(parts.next()).ok_or(BadNumber)?;
        match before.strip_prefix("beta.") {
            Some(beta) => format!("{major}.{minor}-beta.{beta}").parse(),
            None => format!("{major}.{minor}").parse(),
        }
    }

    /// The release a number is of, or is a beta of, such as `1.1`.
    #[must_use]
    pub fn release(self) -> Number {
        Number { beta: None, ..self }
    }

    /// The channel a number belongs to.
    #[must_use]
    pub fn channel(self) -> Channel {
        if self.beta.is_some() { Channel::Beta } else { Channel::Stable }
    }

    fn order(self) -> (u16, u16, bool, u16) {
        (self.major, self.minor, self.beta.is_none(), self.beta.unwrap_or(0))
    }
}

impl Ord for Number {
    /// A release comes after its betas.
    fn cmp(&self, other: &Number) -> std::cmp::Ordering {
        self.order().cmp(&other.order())
    }
}

impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Number) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// The text is not an SDK's number. It names a folder and a release, so
/// nothing but the form `1.1` or `1.2-beta.1` is taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadNumber;

impl fmt::Display for BadNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an SDK's number is like 1.1, or 1.2-beta.1")
    }
}

impl std::error::Error for BadNumber {}

impl FromStr for Number {
    type Err = BadNumber;

    fn from_str(text: &str) -> Result<Number, BadNumber> {
        let part = |text: &str| {
            let plain = !text.is_empty()
                && text.len() <= 4
                && text.bytes().all(|b| b.is_ascii_digit())
                && (text == "0" || !text.starts_with('0'));
            plain.then(|| text.parse().ok()).flatten().ok_or(BadNumber)
        };
        let (release, beta) = match text.split_once("-beta.") {
            Some((release, beta)) => (release, Some(part(beta)?)),
            None => (text, None),
        };
        let (major, minor) = release.split_once('.').ok_or(BadNumber)?;
        Ok(Number { major: part(major)?, minor: part(minor)?, beta })
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Number { major, minor, beta } = self;
        // Padded as text is, for a list of them.
        match beta {
            Some(beta) => f.pad(&format!("{major}.{minor}-beta.{beta}")),
            None => f.pad(&format!("{major}.{minor}")),
        }
    }
}

impl TryFrom<String> for Number {
    type Error = BadNumber;

    fn try_from(text: String) -> Result<Number, BadNumber> {
        text.parse()
    }
}

impl From<Number> for String {
    fn from(number: Number) -> String {
        number.to_string()
    }
}

impl Serialize for Number {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Number, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
    }
}

/// Which releases of Dukovo a person follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// The releases.
    #[default]
    Stable,
    /// The betas of the releases to come as well.
    Beta,
}

/// What the index says of a target besides its length and hash.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Entry {
    /// A package of an SDK.
    Package(Package),
    /// A build of a program to download.
    Program(Program),
}

/// A package of an SDK.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Package {
    /// The SDK's number.
    pub sdk: Number,
    /// The package's name, `rust`, `dev` or `machine`.
    pub part: String,
    /// The bytes of its files once they are unpacked.
    pub unpacked: u64,
    /// The oldest `dukovo` that can read it.
    pub dukovo: String,
    /// For `rust`: the toolchain of Rust's it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rust: Option<Rust>,
}

/// The toolchain of Rust's a package belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Rust {
    /// rustup's name for it, `nightly-2026-10-15`.
    pub channel: String,
    /// The bytes rustup fetches for it.
    pub download: u64,
}

/// The program that all else comes through.
pub const DUKOVO: &str = "dukovo";

/// A build of a program to download.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Program {
    /// Which one: [`DUKOVO`], or one that draws a window for the `dukovo` of
    /// the same version, `dukovo-preview`.
    pub name: String,
    /// Its version.
    pub version: String,
    /// The system it runs on, as [`system`] names one.
    pub system: String,
}

/// The name of the system this is built for, `linux-x86_64`.
#[must_use]
pub fn system() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

impl Entry {
    /// Its path among the index's targets.
    #[must_use]
    pub fn path(&self) -> String {
        match self {
            Entry::Package(package) => format!("{}/{}{ARCHIVE}", package.sdk, package.part),
            Entry::Program(program) => {
                format!("{}/{}/{}", program.name, program.version, program.system)
            }
        }
    }

    /// Where its file is below the repository: the release, and the name
    /// there of the file whose SHA-256 is `sha256`, in hex. A release has
    /// no folders, and a hash keeps a package signed again from the one
    /// before. None for an entry whose words would not make a name.
    #[must_use]
    pub fn file(&self, sha256: &str) -> Option<(String, String)> {
        let (release, name) = match self {
            Entry::Package(package) => {
                (package.sdk.to_string(), format!("{}{ARCHIVE}", package.part))
            }
            Entry::Program(program) => {
                let suffix = if program.system.starts_with("windows") { ".exe" } else { "" };
                let release = format!("{DUKOVO}-{}", program.version);
                (release, format!("{}-{}{suffix}", program.name, program.system))
            }
        };
        let plain = |word: &str| {
            !word.is_empty()
                && word.len() <= NAME_MAX
                && !word.starts_with('.')
                && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b))
        };
        let file = format!("{sha256}.{name}");
        (plain(&release) && plain(&file)).then_some((release, file))
    }
}

/// The longest a release's or a file's name may be: a file system's usual
/// limit, which a hash and a package's name stay far below.
const NAME_MAX: usize = 255;

/// The longest a name in a package, and the deepest its folders go: within
/// what every system takes.
const PATH_MAX: usize = 512;
const DEPTH_MAX: usize = 32;

/// Whether `name`, of parts with `/` between them, names a file or a folder
/// of a package: below its folder, and on every system. A package is the
/// same for all of them, so what one cannot hold is refused as it is
/// packed, and again as it is unpacked.
#[must_use]
pub fn is_name(name: &str) -> bool {
    name.len() <= PATH_MAX && name.split('/').count() <= DEPTH_MAX && name.split('/').all(is_part)
}

/// Whether `part` is a plain file's name. `\` and `:` separate and name
/// drives and streams on Windows, which also takes none of `<>"|?*` and
/// drops a dot or a space at an end.
fn is_part(part: &str) -> bool {
    !part.is_empty()
        && !part.ends_with(['.', ' '])
        && !part.chars().any(|c| c.is_control() || "\\:<>\"|?*".contains(c))
        && !is_device(part)
}

/// Whether Windows takes `name` for a device, whatever follows its first
/// dot.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_comes_after_its_betas_and_nothing_else_is_a_number() {
        let number = |text: &str| text.parse::<Number>();
        let ordered = ["1.0", "1.2-beta.1", "1.2-beta.2", "1.2", "1.10", "2.0-beta.1"];
        let numbers: Vec<Number> = ordered.iter().map(|text| number(text).unwrap()).collect();
        assert!(numbers.is_sorted());
        assert_eq!(numbers.iter().map(ToString::to_string).collect::<Vec<_>>(), ordered);
        assert_eq!(format!("{:<4}|{:>11}|", numbers[0], numbers[1]), "1.0 | 1.2-beta.1|");
        for bad in ["", "1", "1.", "1.2.3", "01.2", "1.2-rc.1", "1.2/..", "../1.2", "-1.0", "beta"]
        {
            assert_eq!(number(bad), Err(BadNumber), "{bad}");
        }
    }

    #[test]
    fn a_beta_has_an_sdk_of_its_own_and_what_mends_a_release_has_the_releases() {
        for (version, number) in [
            ("1.1.0", "1.1"),
            ("1.1.3", "1.1"),
            ("1.10.0+build.5", "1.10"),
            ("1.1.0-beta.1", "1.1-beta.1"),
            ("2.0.0-beta.12+build.5", "2.0-beta.12"),
            ("1.0.0-alpha.1", "1.0"),
            ("1.0.0-rc.2", "1.0"),
        ] {
            assert_eq!(Number::of_version(version).unwrap().to_string(), number, "{version}");
        }
        for bad in ["", "1", "1.x.0", "1.1.0-beta.", "1.1.0-beta.1.2", "../1.1.0"] {
            assert_eq!(Number::of_version(bad), Err(BadNumber), "{bad}");
        }
        assert_eq!("1.1-beta.1".parse::<Number>().unwrap().release().to_string(), "1.1");
    }

    #[test]
    fn a_target_has_a_flat_name_on_its_release() {
        let package = Entry::Package(Package {
            sdk: "1.1".parse().unwrap(),
            part: "rust".into(),
            unpacked: 1,
            dukovo: "1.0.0".into(),
            rust: None,
        });
        assert_eq!(package.path(), "1.1/rust.tar.zst");
        assert_eq!(package.file("ab"), Some(("1.1".into(), "ab.rust.tar.zst".into())));
        let program = |name: &str, version: &str| {
            let (name, version) = (name.into(), version.into());
            Entry::Program(Program { name, version, system: "windows-x86_64".into() })
        };
        let window = program("dukovo-preview", "1.2.0");
        assert_eq!(window.path(), "dukovo-preview/1.2.0/windows-x86_64");
        assert_eq!(
            window.file("cd"),
            Some(("dukovo-1.2.0".into(), "cd.dukovo-preview-windows-x86_64.exe".into()))
        );
        let outside = program(DUKOVO, "1/..");
        assert_eq!(outside.file("cd"), None, "a word of the index leads nowhere else");
    }

    #[test]
    fn a_name_in_a_package_is_one_on_every_system_and_leads_nowhere_else() {
        for name in ["kit.toml", "lib/libstd-0a1b.rlib", ".whole", "a b/c+d", "console.rs"] {
            assert!(is_name(name), "{name}");
        }
        let deep = "a/".repeat(DEPTH_MAX) + "a";
        let bad = [
            "",
            ".",
            "..",
            "../x",
            "a/../../x",
            "/x",
            "a//x",
            "a/",
            "a\\..\\x",
            "C:x",
            "x.",
            "x ",
            "a/\u{1}",
            "what?",
            "aux.rs",
            "src/COM1",
            &deep,
        ];
        for name in bad {
            assert!(!is_name(name), "{name:?}");
        }
    }

    #[test]
    fn an_entry_reads_back_and_takes_fields_it_does_not_know() {
        let text = r#"{"kind":"package","sdk":"1.2-beta.1","part":"rust","channel":"beta",
            "unpacked":5,"dukovo":"1.0.0","rust":{"channel":"nightly-2026-10-15","download":9},
            "later":true}"#;
        let Entry::Package(package) = serde_json::from_str(text).unwrap() else { panic!() };
        assert_eq!(package.sdk.channel(), Channel::Beta);
        assert_eq!(package.rust.unwrap().download, 9);
        assert!(serde_json::from_str::<Entry>(r#"{"kind":"c"}"#).is_err());
    }
}
