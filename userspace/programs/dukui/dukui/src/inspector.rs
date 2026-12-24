// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The inspector (section 24.1 of the design): a window of the app itself,
//! made of DukUI's own controls, which shows what one of the app's other
//! windows is made of and what the app does. Ctrl+Shift+I opens it in a
//! debug build, and in any build of an app run with `DUKUI_INSPECT=1`; a
//! shipped app opened as usual has no way to it.
//!
//! - `window` is the inspector's window, a component that knows nothing of
//!   the app: it shows a [`seen::Seen`] and puts what the person wants in
//!   [`seen::Asks`].
//! - The host (`host/inspecting.rs`) takes the asks, and makes a `Seen` from
//!   the app when something happened.
//! - Each of the other modules makes one panel's [`seen::Outline`] from what
//!   the app keeps anyway, and from the [`record`], which is kept only while
//!   an inspector is open.
//!
//! So a panel that shows costs the app a look at itself, and one that does
//! not costs nothing.

mod accessibility;
pub(crate) mod changes;
pub(crate) mod check;
mod elements;
mod frames;
mod memory;
pub(crate) mod network;
pub(crate) mod read;
pub(crate) mod record;
pub(crate) mod seen;
pub(crate) mod steps;
mod switches;
mod window;

pub(crate) use accessibility::accessibility;
pub(crate) use elements::{Around, elements, path_to};
pub(crate) use frames::frames;
pub(crate) use memory::{Cache, LEVELS, Weight, Weights, memory};
pub(crate) use network::network;
pub(crate) use steps::steps;
pub(crate) use switches::Switches;
pub(crate) use window::{Cmd, Inspector};

use crate::keymap::{self, Shortcut};

/// Whether `key` is one of the inspector's: `false` for Ctrl+Shift+I, which
/// opens it, and `true` for Ctrl+Shift+C, which picks an element.
pub(crate) fn key(key: &dukui_platform::KeyEvent) -> Option<bool> {
    let is = |written: &str| {
        Shortcut::parse(written).is_ok_and(|shortcut| keymap::matches(&shortcut, key))
    };
    match () {
        () if is("Ctrl+Shift+I") => Some(false),
        () if is("Ctrl+Shift+C") => Some(true),
        () => None,
    }
}

/// Whether the app may be inspected: a debug build, or one the person ran
/// with `DUKUI_INSPECT=1`.
pub(crate) fn allowed() -> bool {
    cfg!(debug_assertions) || asked_for()
}

/// Whether the app was run to be inspected, so that the inspector opens
/// with its first window.
pub(crate) fn asked_for() -> bool {
    std::env::var_os("DUKUI_INSPECT").is_some_and(|value| value == "1")
}

#[cfg(test)]
mod tests {
    use super::seen::Panel;
    use super::switches::Switch;
    use crate::i18n::Translations;

    /// The words the inspector's code names, each file as its author wrote
    /// it.
    const SOURCES: [&str; 12] = [
        include_str!("inspector/accessibility.rs"),
        include_str!("inspector/changes.rs"),
        include_str!("inspector/elements.rs"),
        include_str!("inspector/frames.rs"),
        include_str!("inspector/memory.rs"),
        include_str!("inspector/network.rs"),
        include_str!("inspector/seen.rs"),
        include_str!("inspector/steps.rs"),
        include_str!("inspector/switches.rs"),
        include_str!("inspector/window.rs"),
        include_str!("host/inspecting.rs"),
        include_str!("runtime/looking.rs"),
    ];

    /// What `source` gives, in a literal, right after `call`.
    fn given<'a>(source: &'a str, call: &'a str) -> impl Iterator<Item = &'a str> {
        source.split(call).skip(1).filter_map(|rest| rest.split('"').next())
    }

    #[test]
    fn every_message_the_inspector_shows_has_its_english() {
        let english = include_str!("../i18n/en-US/dukui.ftl");
        let mut missing = Vec::new();
        let mut look = |name: &str| {
            let line = format!("\ndukui-inspector-{name} =");
            if !english.contains(&line) {
                missing.push(name.to_owned());
            }
        };
        for source in SOURCES {
            given(source, " message(\"").for_each(&mut look);
            given(source, "(message(\"").for_each(&mut look);
            given(source, "Fact::new(\"").for_each(|name| look(&format!("fact-{name}")));
        }
        for panel in Panel::ALL {
            look(panel.name());
            look(&format!("no-{}", panel.name()));
        }
        assert!(missing.is_empty(), "{missing:?}");
        let translations = Translations::english();
        for switch in Switch::all() {
            let texts = switch.options().into_iter().chain([switch.label()]);
            for text in texts.chain(switch.unavailable()) {
                let shown = translations.format(&text);
                assert!(!shown.contains("dukui-inspector-"), "{shown}");
            }
        }
    }
}
