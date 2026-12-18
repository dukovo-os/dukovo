// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The DukUI an app was built against, and the behavior changes that wait
//! for a rebuild (section 40.3 of the design, ADR 1059).
//!
//! DukUI's API version is its own: it moves with DukUI and not with
//! Dukovo's release. A Rust app carries its own copy of DukUI, but the
//! record still matters for what lives outside the app (windowd, actionsd,
//! the system's dialogs), so an app is read as built against [`DUKUI`].
//! A test runs as another version with `TestApp::set_built_against` in
//! `dukui::testing`.
//!
//! A minor version that changes what an existing app shows or does adds a
//! [`Switch`] in the [`switches!`] list below, and the runtime asks
//! [`is_on`] at the one place the behavior differs, never comparing
//! versions itself. Each switch is a row of `docs/dukui/behavior-changes.md`,
//! which a test renders from the list and fails on any difference, so a
//! switch without its row does not pass the tests.

use std::fmt;
use std::str::FromStr;

#[cfg(any(test, feature = "testing"))]
use std::cell::Cell;

/// A DukUI API version: its major and minor numbers, ordered by major and
/// then minor. It is written `major.minor`, as `1.2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// The major number, which changes only when the API breaks.
    pub major: u16,
    /// The minor number, which changes when DukUI adds to the API.
    pub minor: u16,
}

impl Version {
    /// The version `major.minor`.
    #[must_use]
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}.{}", self.major, self.minor)
    }
}

/// The text given for a version is not `major.minor` of two whole numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionError(String);

impl fmt::Display for VersionError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{:?} is not a DukUI version such as \"1.2\"", self.0)
    }
}

impl std::error::Error for VersionError {}

impl FromStr for Version {
    type Err = VersionError;

    fn from_str(text: &str) -> Result<Self, VersionError> {
        let number = |part: &str| {
            let plain = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
            if plain { part.parse().ok() } else { None }
        };
        text.split_once('.')
            .and_then(|(major, minor)| Some(Self::new(number(major)?, number(minor)?)))
            .ok_or_else(|| VersionError(text.to_owned()))
    }
}

/// This DukUI's API version. It is 0.x until the SDK preview (ADR 1027).
pub const DUKUI: Version = Version::new(0, 1);

/// One change in behavior that apps built against an older DukUI do not
/// see. The five fields are the columns of the behavior-changes table.
#[derive(Debug)]
pub(crate) struct Switch {
    /// The first version whose apps see the change.
    pub(crate) version: Version,
    /// What changes, in a sentence.
    pub(crate) change: &'static str,
    /// Which apps see it.
    pub(crate) seen_by: &'static str,
    /// How a test shows the old behavior.
    pub(crate) how_to_test: &'static str,
    /// Why the change is worth the wait.
    pub(crate) why: &'static str,
}

/// Declares the switches and the list of all of them the table is made
/// from, so a switch cannot be left out of it:
///
/// ```ignore
/// switches! {
///     LIST_TYPE_AHEAD = Switch {
///         version: Version::new(0, 3),
///         change: "Typing letters in a focused list moves to the first row that starts with them",
///         seen_by: "Apps built against 0.3 or later",
///         how_to_test: "`set_built_against(\"0.2\")` shows the old behavior",
///         why: "Lists on other systems do so, and an app may have used those keys itself",
///     };
/// }
/// ```
macro_rules! switches {
    ($($name:ident = Switch { $($field:ident: $value:expr),* $(,)? };)*) => {
        $(pub(crate) const $name: Switch = Switch { $($field: $value),* };)*

        /// Every switch, in the order the table lists them.
        pub(crate) const ALL: &[&Switch] = &[$(&$name),*];
    };
}

// No change is gated yet; the first row comes with the first gated change.
switches! {}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// The version a test runs as on this thread, when it sets one.
    pub(crate) static BUILT_AGAINST: Cell<Option<Version>> = const { Cell::new(None) };
}

/// The DukUI version the running app was built against.
fn built_against() -> Version {
    #[cfg(any(test, feature = "testing"))]
    if let Some(version) = BUILT_AGAINST.with(Cell::get) {
        return version;
    }
    DUKUI
}

/// Whether `switch`'s behavior applies to the running app: it was built
/// against the switch's version or a later one.
#[cfg_attr(not(test), expect(dead_code, reason = "the first gated change is the first caller"))]
pub(crate) fn is_on(switch: &Switch) -> bool {
    built_against() >= switch.version
}

/// The page that explains the table, and the table, for `switches`.
fn page(switches: &[&Switch]) -> String {
    let mut text = String::from(PAGE_HEAD);
    for switch in switches {
        let cells = [
            switch.version.to_string(),
            switch.change.to_owned(),
            switch.seen_by.to_owned(),
            switch.how_to_test.to_owned(),
            switch.why.to_owned(),
        ];
        let cells: Vec<String> = cells.iter().map(|cell| cell.replace('|', "\\|")).collect();
        text.push_str(&format!("| {} |\n", cells.join(" | ")));
    }
    text
}

const PAGE_HEAD: &str = "\
<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# DukUI behavior changes

This page is generated from the switches in `gates.rs`; do not edit it by
hand. Each row is a change in what an existing app shows or does, such as a
default, a layout rule, a key's meaning in a widget, or the order in which
something happens. Apps built against an older DukUI keep the old behavior
until they are built again, and a test shows it with
`set_built_against(\"<version>\")`.

Not gated: a fix that makes DukUI do what the design says it does, a
security fix, an accessibility fix, and the system's look, which the
theme's tokens carry. Each still gets a line in the change log.

| Version | Change | Seen by | How to test it | Why |
| --- | --- | --- | --- | --- |
";

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: Switch = Switch {
        version: Version::new(0, 3),
        change: "Typing letters in a focused list moves to a row",
        seen_by: "Apps built against 0.3 or later",
        how_to_test: "`set_built_against(\"0.2\")`",
        why: "Lists elsewhere do so",
    };

    fn run_as(version: &str, work: impl FnOnce()) {
        BUILT_AGAINST.with(|slot| slot.set(Some(version.parse().expect("a version"))));
        work();
        BUILT_AGAINST.with(|slot| slot.set(None));
    }

    #[test]
    fn a_version_is_read_from_major_dot_minor_and_printed_the_same() {
        let version: Version = "1.12".parse().expect("a version");
        assert_eq!(version, Version::new(1, 12));
        assert_eq!(version.to_string(), "1.12");
    }

    #[test]
    fn text_that_is_not_two_whole_numbers_is_refused() {
        for text in ["", "1", "1.", ".2", "1.2.3", "a.b", "1.-2", "+1.2", "1. 2", "70000.1"] {
            assert!(text.parse::<Version>().is_err(), "{text:?} was taken");
        }
    }

    #[test]
    fn versions_are_ordered_by_major_and_then_minor() {
        assert!(Version::new(0, 9) < Version::new(1, 0));
        assert!(Version::new(1, 2) < Version::new(1, 10));
        assert_eq!(Version::new(1, 2), Version::new(1, 2));
    }

    #[test]
    fn an_app_is_built_against_this_dukui_unless_a_test_says_otherwise() {
        assert_eq!(built_against(), DUKUI);
        run_as("0.9", || assert_eq!(built_against(), Version::new(0, 9)));
        assert_eq!(built_against(), DUKUI);
    }

    #[test]
    fn a_switch_is_on_for_apps_built_against_its_version_or_later() {
        run_as("0.2", || assert!(!is_on(&EXAMPLE)));
        run_as("0.3", || assert!(is_on(&EXAMPLE)));
        run_as("1.0", || assert!(is_on(&EXAMPLE)));
    }

    #[test]
    fn a_switch_makes_one_row_of_the_table() {
        let text = page(&[&EXAMPLE]);
        let rows: Vec<&str> = text.lines().filter(|line| line.starts_with("| 0.3")).collect();
        assert_eq!(
            rows,
            ["| 0.3 | Typing letters in a focused list moves to a row | Apps built against 0.3 \
                 or later | `set_built_against(\"0.2\")` | Lists elsewhere do so |"]
        );
    }

    #[test]
    fn a_bar_inside_a_cell_does_not_split_it() {
        let switch = Switch { change: "a | b", ..EXAMPLE };
        assert!(page(&[&switch]).contains("| a \\| b |"));
    }

    #[test]
    fn the_behavior_changes_page_matches_the_switches() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../docs/dukui/behavior-changes.md");
        let wanted = page(ALL);
        if std::env::var_os("DUKUI_BLESS").is_some() {
            std::fs::write(&path, &wanted).expect("the page is written");
        }
        let found = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            found,
            wanted,
            "{} does not match the switches in gates.rs; run the tests again with DUKUI_BLESS=1",
            path.display()
        );
    }
}
