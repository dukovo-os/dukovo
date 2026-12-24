// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's version, by the line an app's report of a fault starts with.

use dukui::gates::{DUKUI, Version, VersionError};

// ANCHOR: DUKUI
fn report_header() -> String {
    format!("DukUI {}.{}", DUKUI.major, DUKUI.minor)
}
// ANCHOR_END: DUKUI

// ANCHOR: Version
// ANCHOR: VersionError
/// Whether a plugin that asks for `needed`, such as "0.1", can run.
fn supports_plugin(needed: &str) -> Result<bool, VersionError> {
    let needed: Version = needed.parse()?;
    Ok(needed <= DUKUI)
}
// ANCHOR_END: VersionError
// ANCHOR_END: Version

#[test]
fn a_plugin_of_this_version_runs() {
    assert!(report_header().starts_with("DukUI "));
    assert!(supports_plugin("0.1").unwrap());
    assert!(!supports_plugin("9.0").unwrap());
    assert!(supports_plugin("nine").is_err());
}
