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
pub use crate::deferred::{Idiom, SizeClass};
pub use crate::network::current as network;
pub use crate::permission::current as permission;
pub use crate::power::current as power;
pub use crate::subscription::events;
pub use crate::system_fonts::fonts;
pub use crate::time::settings::{now, time_settings, today, week_of};

use dukui_text::edit::Movement;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};
use std::time::Duration;

use unic_langid::LanguageIdentifier;

use crate::i18n;
use crate::window::WindowId;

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
    /// The app's notifications are shown; false in a web browser, and
    /// while Dukovo's service for them does not run.
    Notifications,
    /// Scripts and clients can reach the app's commands through actionsd;
    /// false in a web browser and where no desktop runs.
    Actions,
}

impl Feature {
    /// Every feature, for the inspector's switches.
    pub(crate) const ALL: [Self; 13] = [
        Self::Touch,
        Self::Pen,
        Self::Gamepad,
        Self::Gpu,
        Self::Hdr,
        Self::WideColor,
        Self::VariableRefresh,
        Self::PointerLock,
        Self::Camera,
        Self::WebView,
        Self::SeveralWindows,
        Self::Notifications,
        Self::Actions,
    ];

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
    /// Whether a view has read something of [`WINDOW`], which is when a
    /// change of it builds every view again.
    static READ: Cell<bool> = const { Cell::new(false) };

    /// The window whose view is being built or laid out, as the runtime or
    /// the window host last put in place.
    static WINDOW: Cell<WindowTraits> = const { Cell::new(WindowTraits::PLAIN) };

    /// What the person's accessibility settings are for the windows of this
    /// thread: the UI thread, where the views run.
    static ACCESSIBILITY: Cell<Accessibility> = const { Cell::new(Accessibility::PLAIN) };
}

/// What a window is to the views in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowTraits {
    pub(crate) class: SizeClass,
    pub(crate) idiom: Idiom,
    pub(crate) full_screen: bool,
    /// The logical pixels covered at the window's foot.
    pub(crate) covered: u32,
}

impl WindowTraits {
    /// A window before its first layout says what it is.
    pub(crate) const PLAIN: WindowTraits = WindowTraits {
        class: SizeClass::Regular,
        idiom: Idiom::Desk,
        full_screen: false,
        covered: 0,
    };
}

/// The person's accessibility settings that an app's own drawing or timers
/// must follow (sections 17.4 and 17.5 of the design).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accessibility {
    reduce_motion: bool,
    reduce_transparency: bool,
    /// The size the person has text at, 1 for its own.
    text_size: f64,
    /// How many times longer than DukUI's own the person asked things that
    /// go by themselves to stay.
    more_time: f64,
}

impl Accessibility {
    /// No setting asked for.
    const PLAIN: Accessibility = Accessibility {
        reduce_motion: false,
        reduce_transparency: false,
        text_size: 1.0,
        more_time: 1.0,
    };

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

    /// How many times its own size the person has text at. DukUI sizes a
    /// view by it as it is: only what is counted in a screen's points, as
    /// the place of a panel of the desktop's is, needs it.
    #[must_use]
    pub fn text_size(&self) -> f64 {
        self.text_size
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

/// The size class of the window the component shows in, by its width at
/// the person's text size. A view that reads it is built again when the
/// class changes, not at every pixel of a resize.
#[must_use]
pub fn size_class() -> SizeClass {
    READ.with(|read| read.set(true));
    WINDOW.with(|window| window.get().class)
}

/// What of the window the component shows in is covered, as by the keyboard
/// on the screen. A view that reads it is built again when it changes.
///
/// The content of a window is laid out in the room that is left, so only a
/// view that draws beyond its room, or says something of the keyboard, reads
/// this.
#[must_use]
pub fn insets() -> Insets {
    READ.with(|read| read.set(true));
    Insets { bottom: f64::from(WINDOW.with(|window| window.get().covered)) }
}

/// How many logical pixels are covered at the edges of a window. Only its
/// foot is covered by anything.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    bottom: f64,
}

impl Insets {
    /// The logical pixels covered at the window's foot.
    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.bottom
    }
}

/// Whether the window the component shows in is full screen, where no frame is
/// around it and a game or a video has all of the screen: a view that puts its
/// controls over the picture there reads this. It is built again when the
/// window goes in or out of full screen, by the app or by the person.
#[must_use]
pub fn is_full_screen() -> bool {
    READ.with(|read| read.set(true));
    WINDOW.with(|window| window.get().full_screen)
}

/// How the person uses the machine: at a desk or from the couch. A view
/// that reads it is built again when it changes.
#[must_use]
pub fn idiom() -> Idiom {
    READ.with(|read| read.set(true));
    WINDOW.with(|window| window.get().idiom)
}

/// Whether the window `id` is open, which `cx.open_window` returned: a
/// view that reads it is built again when a window opens or closes,
/// so a Show Inspector item can carry a check mark (section 7.2).
#[must_use]
pub fn window_is_open(id: WindowId) -> bool {
    crate::context::window_is_open(id)
}

/// The idiom of the window of this thread, read by the window host, which
/// is no view's reading.
pub(crate) fn window_idiom() -> Idiom {
    WINDOW.with(|window| window.get().idiom)
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// The idiom a test chose for the windows of this thread.
    static CHOSEN: Cell<Idiom> = const { Cell::new(Idiom::Desk) };
}

/// How the person uses the machine, which the windows of this thread
/// show: always the desk until the game session of Phase 45, apart from
/// the idiom a test chose.
pub(crate) fn chosen_idiom() -> Idiom {
    #[cfg(any(test, feature = "testing"))]
    return CHOSEN.with(Cell::get);
    #[cfg(not(any(test, feature = "testing")))]
    Idiom::Desk
}

/// Makes the windows of this thread show `idiom`, as a person at the couch would.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn choose_idiom(idiom: Idiom) {
    CHOSEN.with(|chosen| chosen.set(idiom));
}

/// Puts the window whose view is built, laid out or handed input next in
/// place for what reads it.
pub(crate) fn enter_window(traits: WindowTraits) {
    WINDOW.with(|window| window.set(traits));
}

/// Whether a view has read what its window is, which is when a change of
/// that builds the window's views again.
pub(crate) fn window_class_read() -> bool {
    READ.with(Cell::get)
}

/// Records the settings the window server gave a window of this thread.
pub(crate) fn set_accessibility(reduce_motion: bool, reduce_transparency: bool, text_size: f64) {
    ACCESSIBILITY.with(|settings| {
        let more_time = settings.get().more_time;
        settings.set(Accessibility { reduce_motion, reduce_transparency, text_size, more_time });
    });
}

thread_local! {
    /// Whether Left and Right move the text cursor through the text's
    /// order, for the text controls of this thread: the UI thread.
    static LOGICAL_CURSOR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How Left and Right move the cursor, as the person has it.
pub(crate) fn cursor_movement() -> Movement {
    if LOGICAL_CURSOR.get() { Movement::Logical } else { Movement::Visual }
}

pub(crate) fn set_logical_cursor(logical: bool) {
    LOGICAL_CURSOR.set(logical);
}

/// Records how many times longer the person asked things to stay, from 1.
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

thread_local! {
    /// The answers the inspector's switches give the app's views and
    /// commands, which win over every other.
    static SWITCHED: RefCell<BTreeMap<Feature, bool>> = const { RefCell::new(BTreeMap::new()) };
}

/// Has [`supports`] answer as `features` say, on this thread, and for
/// every other feature as it does.
pub(crate) fn switch_features(features: impl Iterator<Item = (Feature, bool)>) {
    SWITCHED.set(features.collect());
}

/// Whether the app can use `feature` here and now: true only when the
/// machine has it and the DukUI the app runs on knows it.
#[must_use]
pub fn supports(feature: Feature) -> bool {
    if let Some(value) = SWITCHED.with_borrow(|switched| switched.get(&feature).copied()) {
        return value;
    }
    #[cfg(any(test, feature = "testing"))]
    if let Some(value) = TEST_ANSWERS.with(|answers| answers.borrow().0.get(&feature).copied()) {
        return value;
    }
    if feature == Feature::WebView {
        // It comes and goes with its bundle, so it is looked for each time.
        return crate::web::engine::is_there();
    }
    REPORTED.read().unwrap_or_else(PoisonError::into_inner).get(feature)
}

/// Records the platform's answer for `feature` for the whole process.
pub(crate) fn report(feature: Feature, value: bool) {
    REPORTED.write().unwrap_or_else(PoisonError::into_inner).set(feature, value);
}

/// Has the person's accessibility settings be `settings`, as a recording
/// that is played had them.
pub(crate) fn hold_accessibility(settings: Accessibility) {
    ACCESSIBILITY.with(|held| held.set(settings));
}

crate::recording::kept::own_record!(Accessibility {
    reduce_motion,
    reduce_transparency,
    text_size,
    more_time
});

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
        set_accessibility(true, true, 1.5);
        assert_eq!(accessibility().timeout(base), base);
        assert!(accessibility().reduce_motion() && accessibility().reduce_transparency());
        set_more_time(2.5);
        assert_eq!(accessibility().timeout(base), Duration::from_secs(10));
        set_more_time(0.2);
        assert_eq!(accessibility().timeout(base), base, "less time than DukUI's is never asked");
        set_accessibility(false, false, 1.0);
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
