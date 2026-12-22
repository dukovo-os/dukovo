// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows and the options they open with (sections 7.2 and 7.8 of the
//! design): [`Window`] around a component, [`IntoWindow`] for what a
//! window factory returns, and the [`WindowId`] that names an open window.
//!
//! These types only describe a window. The host opens it and asks windowd
//! for what the options say; when a window comes up with the wrong size or
//! shape, compare its options with what the headless platform's readers
//! report for it. What a window's view says about the window is read by
//! `window_tree::window_mods`.

use std::fmt;
use std::hash::Hash;
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::ids::InstanceId;
use crate::key::ElementKey;
use crate::runtime::Runtime;
use crate::{Component, Origin};

/// The shapes windowd keeps: a width over a height outside them it refuses.
const ASPECT_RATIOS: RangeInclusive<f64> = 0.05..=20.0;

/// Names one of the app's windows for as long as it is open (section 7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(u64);

impl WindowId {
    /// An ID that no other window of the process has.
    pub(crate) fn new() -> WindowId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        WindowId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What sort of window it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowKind {
    /// An ordinary window.
    #[default]
    Normal,
    /// A small window with no taskbar button of its own.
    Utility,
    /// A window whose title is a document's name, and which shows whether
    /// the document has unsaved changes.
    Document,
    /// Full screen when it opens, shown straight to the display, with the
    /// system's help for games while it is in front (section 22.10).
    Game,
}

/// Whether a window opens as a tab of another (section 7.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tabbing {
    /// Follows the person's setting for opening windows as tabs: never, in
    /// full screen, or always. The default of `Normal` and `Document`
    /// windows.
    Automatic,
    /// Opens as a tab of the window the person is working in.
    Preferred,
    /// Keeps the window alone. The default of `Utility` and `Game` windows.
    Never,
}

/// The key of a `.unique` window, held without its type. It equals only a
/// key of the same type and value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct UniqueKey(ElementKey);

impl UniqueKey {
    /// `key`, without its type.
    pub(crate) fn new<K: Hash + Eq + Clone + fmt::Debug + 'static>(key: K) -> UniqueKey {
        UniqueKey(ElementKey::new(key))
    }
}

/// The options of one window, as plain data. Sizes are width and height in
/// logical pixels.
#[derive(Clone, Debug)]
pub(crate) struct WindowSpec {
    pub(crate) size: Option<(f64, f64)>,
    pub(crate) min_size: Option<(f64, f64)>,
    pub(crate) max_size: Option<(f64, f64)>,
    /// Width over height.
    pub(crate) aspect_ratio: Option<f64>,
    pub(crate) keep_above: bool,
    pub(crate) kind: WindowKind,
    pub(crate) private: bool,
    pub(crate) extend_glass: bool,
    pub(crate) tabbing: Tabbing,
    /// The group it tabs with; none for the windows of its factory.
    pub(crate) tab_group: Option<String>,
    pub(crate) unique: Option<UniqueKey>,
    /// Whether it belongs to the window that opens it.
    pub(crate) owned: bool,
}

impl Default for WindowSpec {
    fn default() -> WindowSpec {
        WindowSpec {
            size: None,
            min_size: None,
            max_size: None,
            aspect_ratio: None,
            keep_above: false,
            kind: WindowKind::Normal,
            private: false,
            extend_glass: false,
            tabbing: Tabbing::Automatic,
            tab_group: None,
            unique: None,
            owned: false,
        }
    }
}

/// A window of a component, with the options it opens with (section 7.2):
/// `Window::new(Timer::new()).keep_above().aspect_ratio(2.0)`.
pub struct Window<C: Component> {
    component: C,
    options: WindowSpec,
    /// What `.tabbing` said; unsaid, the kind decides.
    tabbing: Option<Tabbing>,
}

impl<C: Component> Window<C> {
    /// A window of `component` with every option at its default.
    #[must_use]
    pub fn new(component: C) -> Window<C> {
        Window { component, options: WindowSpec::default(), tabbing: None }
    }

    /// The size the window starts at, in logical pixels, within its other
    /// options' limits and the screen.
    ///
    /// # Panics
    ///
    /// If `width` or `height` is not finite and positive.
    #[must_use]
    pub fn size(mut self, width: f64, height: f64) -> Window<C> {
        self.options.size = Some(size_of("size", width, height));
        self
    }

    /// The smallest the person can make the window, in logical pixels.
    ///
    /// # Panics
    ///
    /// If `width` or `height` is not finite and positive.
    #[must_use]
    pub fn min_size(mut self, width: f64, height: f64) -> Window<C> {
        self.options.min_size = Some(size_of("min_size", width, height));
        self
    }

    /// The largest the person can make the window, in logical pixels.
    ///
    /// # Panics
    ///
    /// If `width` or `height` is not finite and positive.
    #[must_use]
    pub fn max_size(mut self, width: f64, height: f64) -> Window<C> {
        self.options.max_size = Some(size_of("max_size", width, height));
        self
    }

    /// The content keeps this width to its height as the person resizes
    /// (section 7.8).
    ///
    /// # Panics
    ///
    /// If `ratio` is not from 0.05 to 20, the shapes windowd keeps.
    #[must_use]
    pub fn aspect_ratio(mut self, ratio: f64) -> Window<C> {
        assert!(
            ASPECT_RATIOS.contains(&ratio),
            "Window::aspect_ratio takes a width over height from 0.05 to 20, not {ratio}"
        );
        self.options.aspect_ratio = Some(ratio);
        self
    }

    /// The window stays above the person's other windows, as a timer or a
    /// call does (section 7.8).
    #[must_use]
    pub fn keep_above(mut self) -> Window<C> {
        self.options.keep_above = true;
        self
    }

    /// What sort of window it is; `Normal` unless this says otherwise.
    #[must_use]
    pub fn kind(mut self, kind: WindowKind) -> Window<C> {
        self.options.kind = kind;
        self
    }

    /// Taskbar previews and screen sharing show the app icon instead of the
    /// contents, and no script or client reaches the window.
    #[must_use]
    pub fn private(mut self) -> Window<C> {
        self.options.private = true;
        self
    }

    /// The window frame's glass continues down behind the app's command
    /// bar.
    #[must_use]
    pub fn extend_glass(mut self) -> Window<C> {
        self.options.extend_glass = true;
        self
    }

    /// Whether the window opens as a tab of another (section 7.8).
    #[must_use]
    pub fn tabbing(mut self, tabbing: Tabbing) -> Window<C> {
        self.tabbing = Some(tabbing);
        self
    }

    /// The group of windows this one tabs with, for an app that makes one
    /// kind of window from several factories. Without one, windows made by
    /// the same factory tab together.
    #[must_use]
    pub fn tab_group(mut self, name: impl Into<String>) -> Window<C> {
        self.options.tab_group = Some(name.into());
        self
    }

    /// At most one window of this component type is open with `key`:
    /// opening another brings the open one forward instead, and makes
    /// nothing. An ID gives one window for each item, `()` one window of
    /// its kind.
    #[must_use]
    pub fn unique<K: Hash + Eq + Clone + fmt::Debug + 'static>(mut self, key: K) -> Window<C> {
        self.options.unique = Some(UniqueKey::new(key));
        self
    }

    /// The window belongs to the window that opens it: it stays above that
    /// window, minimizes with it and closes with it, as an inspector does.
    #[must_use]
    pub fn owned(mut self) -> Window<C> {
        self.options.owned = true;
        self
    }

    /// The component and the options it opens with, its tabbing decided.
    pub(crate) fn into_parts(self) -> (C, WindowSpec) {
        let mut options = self.options;
        options.tabbing = self.tabbing.unwrap_or(match options.kind {
            WindowKind::Normal | WindowKind::Document => Tabbing::Automatic,
            WindowKind::Utility | WindowKind::Game => Tabbing::Never,
        });
        (self.component, options)
    }
}

impl<C: Component> fmt::Debug for Window<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Window")
            .field("options", &self.options)
            .field("tabbing", &self.tabbing)
            .finish_non_exhaustive()
    }
}

/// `width` by `height`, which `option` of a window takes.
fn size_of(option: &str, width: f64, height: f64) -> (f64, f64) {
    let fits = |length: f64| length.is_finite() && length > 0.0;
    assert!(
        fits(width) && fits(height),
        "Window::{option} takes a finite, positive width and height, not {width} by {height}"
    );
    (width, height)
}

/// Starts a window's root component in the app's runtime.
pub(crate) type MakeRoot = Box<dyn FnOnce(&mut Runtime) -> InstanceId>;

/// What a component asked of the app's windows, which the app host
/// carries out once the batch that asked has run.
pub(crate) enum WindowCall {
    /// Opens the window `id`, whose root `make` starts. Its owner, for an
    /// `.owned()` window, is the window of the component that asked.
    Open { id: WindowId, make: MakeRoot, spec: WindowSpec, origin: Origin },
    /// Brings the open window `id` forward.
    Focus { id: WindowId, origin: Origin },
    /// Closes the window `id` as the person's close does, through its
    /// Close command if it has one; or, with `None`, the asking
    /// component's own window, at once, as that command does.
    Close(Option<WindowId>),
}

impl fmt::Debug for WindowCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WindowCall::Open { id, spec, origin, .. } => f
                .debug_struct("Open")
                .field("id", id)
                .field("spec", spec)
                .field("origin", origin)
                .finish_non_exhaustive(),
            WindowCall::Focus { id, origin } => {
                f.debug_struct("Focus").field("id", id).field("origin", origin).finish()
            }
            WindowCall::Close(id) => f.debug_tuple("Close").field(id).finish(),
        }
    }
}

/// What a window factory returns: a component, or a [`Window`] around one
/// when the window needs options (section 7.1).
pub trait IntoWindow<C: Component> {
    /// The window to open.
    fn into_window(self) -> Window<C>;
}

impl<C: Component> IntoWindow<C> for C {
    fn into_window(self) -> Window<C> {
        Window::new(self)
    }
}

impl<C: Component> IntoWindow<C> for Window<C> {
    fn into_window(self) -> Window<C> {
        self
    }
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    use super::{IntoWindow, Tabbing, UniqueKey, Window, WindowId, WindowKind, WindowSpec};
    use crate::{Attributes, Commands, Component, Cx, Element};

    struct Timer;

    #[derive(Clone, Debug, PartialEq)]
    struct TimerCommand;

    impl Commands for TimerCommand {
        fn id(&self) -> &'static str {
            "timer.start"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    impl Component for Timer {
        type Command = TimerCommand;

        fn view(&self) -> Element<TimerCommand> {
            Element::empty()
        }

        fn run(&mut self, _command: TimerCommand, _cx: &mut Cx<Self>) {}
    }

    fn options(window: Window<Timer>) -> WindowSpec {
        window.into_parts().1
    }

    fn opened<C: Component>(window: impl IntoWindow<C>) -> WindowSpec {
        window.into_window().into_parts().1
    }

    #[test]
    fn a_window_starts_with_no_limits_and_tabs_as_the_person_says() {
        let spec = options(Window::new(Timer));
        assert_eq!((spec.size, spec.min_size, spec.max_size), (None, None, None));
        assert_eq!(spec.aspect_ratio, None);
        assert!(!spec.keep_above && !spec.private && !spec.extend_glass && !spec.owned);
        assert_eq!(spec.kind, WindowKind::Normal);
        assert_eq!(spec.tabbing, Tabbing::Automatic);
        assert_eq!((spec.tab_group, spec.unique), (None, None));
    }

    #[test]
    fn each_option_sets_what_it_names() {
        let spec = options(
            Window::new(Timer)
                .size(320.0, 200.0)
                .min_size(160.0, 100.0)
                .max_size(480.0, 240.0)
                .aspect_ratio(2.0)
                .keep_above()
                .kind(WindowKind::Utility)
                .private()
                .extend_glass()
                .tabbing(Tabbing::Preferred)
                .tab_group("timers")
                .unique(7_u32)
                .owned(),
        );
        assert_eq!(spec.size, Some((320.0, 200.0)));
        assert_eq!(spec.min_size, Some((160.0, 100.0)));
        assert_eq!(spec.max_size, Some((480.0, 240.0)));
        assert_eq!(spec.aspect_ratio, Some(2.0));
        assert!(spec.keep_above && spec.private && spec.extend_glass && spec.owned);
        assert_eq!(spec.kind, WindowKind::Utility);
        assert_eq!(spec.tabbing, Tabbing::Preferred);
        assert_eq!(spec.tab_group.as_deref(), Some("timers"));
        assert_eq!(spec.unique, Some(UniqueKey::new(7_u32)));
    }

    #[test]
    fn the_kind_decides_tabbing_unless_the_window_says_in_either_order() {
        let of_kind = |kind| options(Window::new(Timer).kind(kind)).tabbing;
        assert_eq!(of_kind(WindowKind::Document), Tabbing::Automatic);
        assert_eq!(of_kind(WindowKind::Utility), Tabbing::Never);
        assert_eq!(of_kind(WindowKind::Game), Tabbing::Never);
        let said = Window::new(Timer).tabbing(Tabbing::Automatic).kind(WindowKind::Utility);
        assert_eq!(options(said).tabbing, Tabbing::Automatic);
    }

    #[test]
    fn a_factory_may_give_a_component_or_a_window_around_it() {
        assert!(!opened(Timer).keep_above);
        assert!(opened(Window::new(Timer).keep_above()).keep_above);
    }

    #[test]
    fn unique_keys_are_equal_only_with_the_same_type_and_value() {
        let hash = |key: &UniqueKey| {
            let mut hasher = DefaultHasher::new();
            key.hash(&mut hasher);
            hasher.finish()
        };
        let seven = UniqueKey::new(7_u32);
        assert_eq!(seven, seven.clone());
        assert_eq!(seven, UniqueKey::new(7_u32));
        assert_eq!(hash(&seven), hash(&UniqueKey::new(7_u32)));
        assert_ne!(seven, UniqueKey::new(8_u32));
        assert_ne!(seven, UniqueKey::new(7_u64));
        assert_eq!(UniqueKey::new(()), UniqueKey::new(()));
        assert_eq!(format!("{seven:?}"), "UniqueKey(7)");
    }

    #[test]
    fn each_window_id_is_its_own() {
        let (first, second) = (WindowId::new(), WindowId::new());
        assert!(first < second);
    }

    #[test]
    #[should_panic(expected = "Window::size takes a finite, positive width and height")]
    fn a_size_of_zero_panics() {
        let _ = Window::new(Timer).size(0.0, 200.0);
    }

    #[test]
    #[should_panic(expected = "Window::min_size takes")]
    fn a_negative_smallest_size_panics() {
        let _ = Window::new(Timer).min_size(160.0, -1.0);
    }

    #[test]
    #[should_panic(expected = "Window::max_size takes")]
    fn an_endless_largest_size_panics() {
        let _ = Window::new(Timer).max_size(f64::INFINITY, 240.0);
    }

    #[test]
    fn the_narrowest_and_widest_shapes_windowd_keeps_are_taken() {
        assert_eq!(options(Window::new(Timer).aspect_ratio(0.05)).aspect_ratio, Some(0.05));
        assert_eq!(options(Window::new(Timer).aspect_ratio(20.0)).aspect_ratio, Some(20.0));
    }

    #[test]
    #[should_panic(expected = "Window::aspect_ratio takes")]
    fn a_shape_windowd_would_refuse_panics() {
        let _ = Window::new(Timer).aspect_ratio(21.0);
    }

    #[test]
    #[should_panic(expected = "Window::aspect_ratio takes")]
    fn a_shape_that_is_no_number_panics() {
        let _ = Window::new(Timer).aspect_ratio(f64::NAN);
    }
}
