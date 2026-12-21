// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking what the machine can do (section 40.3 of the design).
//!
//! [`supports`] says whether the app can use a [`Feature`] here and now.
//! An app asks for the feature and never for DukUI's version, because code
//! that compares versions breaks when the version moves.
//!
//! The platform layer sets the answers it knows with `Answers::set` on
//! the process-wide table; nothing tells DukUI yet of a touch screen, a
//! GPU, a camera or the services, so every answer is false but
//! [`Feature::SeveralWindows`]. Once the launch PR tracks system values, a
//! view that reads an answer is rebuilt when it changes.

pub use crate::clipboard::current as clipboard;
pub use crate::time::settings::{now, time_settings, today};

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};
use std::time::Duration;

use unic_langid::LanguageIdentifier;

use crate::i18n;

#[cfg(any(test, feature = "testing"))]
use std::cell::RefCell;

/// The language the person reads this app in: their first, which is the
/// one they chose for this app alone if they did, and American English
/// where none was told. A view that reads it is built again when the
/// languages change.
#[must_use]
pub fn locale() -> LanguageIdentifier {
    i18n::locale()
}

/// A thing the machine may or may not offer, for [`supports`]. A feature
/// added later is false on an older DukUI, so an app built against a newer
/// one that runs on an older one sees `false` and never a crash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Feature {
    /// A touch screen is connected.
    Touch,
    /// A pen is connected.
    Pen,
    /// The system takes game controllers.
    Gamepad,
    /// A GPU with its driver is there.
    Gpu,
    /// The window's display can show HDR.
    Hdr,
    /// The window's display can show Display P3.
    WideColor,
    /// The window's display has variable refresh.
    VariableRefresh,
    /// The window may lock the pointer; false in a web browser that
    /// refuses it.
    PointerLock,
    /// A camera is connected and the camera service runs.
    Camera,
    /// The system WebView is installed and runs.
    WebView,
    /// The app may open more than one window; false in a web browser.
    SeveralWindows,
    /// notifyd runs and shows the app's notifications; false in a web
    /// browser.
    Notifications,
    /// Scripts and clients can reach the app's commands through actionsd;
    /// false in a web browser and where no desktop runs.
    Actions,
}

impl Feature {
    /// The answer before the platform layer reports one.
    const fn default_answer(self) -> bool {
        match self {
            // A web browser opens one window only.
            Self::SeveralWindows => !cfg!(all(target_arch = "wasm32", target_os = "unknown")),
            _ => false,
        }
    }
}

/// The answers the platform layer has reported; a feature it has not
/// reported keeps its default.
#[derive(Debug, Default)]
pub(crate) struct Answers(BTreeMap<Feature, bool>);

impl Answers {
    /// The answer for `feature`.
    pub(crate) fn get(&self, feature: Feature) -> bool {
        self.0.get(&feature).copied().unwrap_or_else(|| feature.default_answer())
    }

    /// Records the platform's answer for `feature`.
    pub(crate) fn set(&mut self, feature: Feature, value: bool) {
        self.0.insert(feature, value);
    }
}

/// What the platform layer reported, for the whole process.
static REPORTED: RwLock<Answers> = RwLock::new(Answers(BTreeMap::new()));

thread_local! {
    /// What the person's accessibility settings are for the windows of this
    /// thread: the UI thread, where the views run.
    static ACCESSIBILITY: Cell<Accessibility> = const { Cell::new(Accessibility::PLAIN) };
}

/// The person's accessibility settings that an app's own drawing or timers
/// must follow (sections 17.4 and 17.5 of the design).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accessibility {
    reduce_motion: bool,
    reduce_transparency: bool,
    /// How many times longer than DukUI's own the person asked things that
    /// go by themselves to stay.
    more_time: f64,
}

impl Accessibility {
    /// No setting asked for.
    const PLAIN: Accessibility =
        Accessibility { reduce_motion: false, reduce_transparency: false, more_time: 1.0 };

    /// Whether the person asked that nothing move or fade on the way: an
    /// app that animates on its own draws the end state at once.
    #[must_use]
    pub fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    /// Whether the person asked that translucent surfaces be solid: an app
    /// that draws its own translucency, as a canvas does, draws it solid.
    #[must_use]
    pub fn reduce_transparency(&self) -> bool {
        self.reduce_transparency
    }

    /// The time to use for something shown for `base`: `base` itself
    /// unless the person asked for more time, which WCAG 2.2.1 asks for.
    #[must_use]
    pub fn timeout(&self, base: Duration) -> Duration {
        if self.more_time <= 1.0 { base } else { base.mul_f64(self.more_time) }
    }
}

/// The person's accessibility settings, for a view and for a timer an app
/// keeps of its own. Every self-dismissing widget of DukUI's reads its time
/// from [`Accessibility::timeout`].
#[must_use]
pub fn accessibility() -> Accessibility {
    ACCESSIBILITY.with(Cell::get)
}

/// Records the settings the window server gave a window of this thread.
pub(crate) fn set_accessibility(reduce_motion: bool, reduce_transparency: bool) {
    ACCESSIBILITY.with(|settings| {
        settings.set(Accessibility { reduce_motion, reduce_transparency, ..settings.get() });
    });
}

/// Records how many times longer the person asked things to stay, from 1.
/// The look carries no such setting yet, so only a test sets it.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn set_more_time(factor: f64) {
    ACCESSIBILITY.with(|settings| {
        settings.set(Accessibility { more_time: factor.max(1.0), ..settings.get() });
    });
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// The answers a test sets on this thread, which win over the process's.
    pub(crate) static TEST_ANSWERS: RefCell<Answers> = RefCell::new(Answers::default());
}

/// Whether the app can use `feature` here and now: true only when the
/// machine has it and the DukUI the app runs on knows it.
#[must_use]
pub fn supports(feature: Feature) -> bool {
    #[cfg(any(test, feature = "testing"))]
    if let Some(value) = TEST_ANSWERS.with(|answers| answers.borrow().0.get(&feature).copied()) {
        return value;
    }
    REPORTED.read().unwrap_or_else(PoisonError::into_inner).get(feature)
}

/// Records the platform's answer for `feature` for the whole process.
#[expect(dead_code, reason = "the platform layer is the first caller")]
pub(crate) fn report(feature: Feature, value: bool) {
    REPORTED.write().unwrap_or_else(PoisonError::into_inner).set(feature, value);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_feature_is_false_before_the_platform_reports_but_several_windows() {
        let answers = Answers::default();
        for feature in [
            Feature::Touch,
            Feature::Pen,
            Feature::Gamepad,
            Feature::Gpu,
            Feature::Hdr,
            Feature::WideColor,
            Feature::VariableRefresh,
            Feature::PointerLock,
            Feature::Camera,
            Feature::WebView,
            Feature::Notifications,
            Feature::Actions,
        ] {
            assert!(!answers.get(feature), "{feature:?} is true");
        }
        assert!(answers.get(Feature::SeveralWindows));
    }

    #[test]
    fn a_reported_answer_replaces_the_default_for_that_feature_only() {
        let mut answers = Answers::default();
        answers.set(Feature::Touch, true);
        answers.set(Feature::SeveralWindows, false);
        assert!(answers.get(Feature::Touch));
        assert!(!answers.get(Feature::SeveralWindows));
        assert!(!answers.get(Feature::Pen));
    }

    #[test]
    fn more_time_lengthens_a_timeout_and_nothing_else_does() {
        let base = Duration::from_secs(4);
        set_accessibility(true, true);
        assert_eq!(accessibility().timeout(base), base);
        assert!(accessibility().reduce_motion() && accessibility().reduce_transparency());
        set_more_time(2.5);
        assert_eq!(accessibility().timeout(base), Duration::from_secs(10));
        set_more_time(0.2);
        assert_eq!(accessibility().timeout(base), base, "less time than DukUI's is never asked");
        set_accessibility(false, false);
        assert!(!accessibility().reduce_motion());
    }

    #[test]
    fn a_test_answer_wins_on_its_own_thread_only() {
        TEST_ANSWERS.with(|answers| answers.borrow_mut().set(Feature::Camera, true));
        assert!(supports(Feature::Camera));
        let other = std::thread::spawn(|| supports(Feature::Camera)).join().expect("it runs");
        assert!(!other);
        TEST_ANSWERS.with(|answers| *answers.borrow_mut() = Answers::default());
        assert!(!supports(Feature::Camera));
    }
}
