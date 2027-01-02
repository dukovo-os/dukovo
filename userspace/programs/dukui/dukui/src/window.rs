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

use dukui_platform::Claim;
use dukui_platform::shell::Panel;
use serde::{Deserialize, Serialize};

use crate::file::uri;
use crate::ids::InstanceId;
use crate::key::{ElementKey, encoded};
use crate::runtime::Runtime;
use crate::{Component, FileRef, Origin};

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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowKind {
    /// An ordinary window.
    #[default]
    Normal,
    /// A small window with no taskbar button of its own.
    Utility,
    /// A window whose title is a document's name, and which shows whether
    /// the document has unsaved changes.
    Document,
    /// A game's: it opens full screen, or in a window when it has a
    /// [`size`](Window::size), and from then on as the person left it
    /// (section 22.10). [`full_screen_when`](Window::full_screen_when) says
    /// otherwise.
    Game,
}

/// What the press that gives a window the keyboard does in it: the click with
/// which a person comes back from another program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FirstClick {
    /// What every other press does.
    #[default]
    Acts,
    /// Nothing but that.
    Ignored,
}

/// Whether a window opens as a tab of another (section 7.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tabbing {
    /// Follows the person: the window has a frame of its own until they open
    /// a new tab beside it or merge the app's windows. The default of
    /// `Normal` and `Document` windows.
    Automatic,
    /// Opens as a tab of the window the person is working in.
    Preferred,
    /// Keeps the window alone. The default of `Utility` and `Game` windows.
    Never,
}

/// What [`Window::unique`] takes: a [`FileRef`], or any value with serde's
/// `Serialize`, as an ID and `()` have, that can be compared and hashed. A
/// window that the app's last run left open is known by the stored form of
/// its key, since how a value prints may not tell it from another: a file
/// prints its name alone.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be the key of a `.unique` window",
    note = "derive `Hash`, `Eq`, `Clone`, `Debug` and serde's `Serialize` for it"
)]
pub trait WindowKey: Hash + Eq + Clone + fmt::Debug + 'static {
    /// The text that no other value of the type has, or none for a value
    /// with no stored form.
    #[doc(hidden)]
    fn exact_text(&self) -> Option<String>;
}

impl<K: Serialize + Hash + Eq + Clone + fmt::Debug + 'static> WindowKey for K {
    fn exact_text(&self) -> Option<String> {
        encoded(self)
    }
}

/// A file is known by where it is, as its [`FileToken`](crate::FileToken).
impl WindowKey for FileRef {
    fn exact_text(&self) -> Option<String> {
        Some(uri::escaped(self.path().as_os_str().as_encoded_bytes()))
    }
}

/// The key of a `.unique` window, held without its type. It equals only a
/// key of the same type and value.
#[derive(Clone, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub(crate) enum UniqueKey {
    /// One given in this run, with what gives its type and exact text. They
    /// are asked for as they are needed, since a file may move meanwhile.
    Given(ElementKey, fn(&ElementKey) -> Option<String>),
    /// The type and text of one given in the app's last run. They are empty
    /// for a key that had no stored form, which equals no key.
    Saved(String),
}

impl UniqueKey {
    /// `key`, without its type.
    pub(crate) fn new<K: WindowKey>(key: K) -> UniqueKey {
        UniqueKey::Given(ElementKey::new(key), |key| {
            let text = key.downcast::<K>()?.exact_text()?;
            Some(format!("{}:{text}", std::any::type_name::<K>()))
        })
    }

    fn text(&self) -> Option<String> {
        match self {
            UniqueKey::Given(key, text) => text(key),
            UniqueKey::Saved(text) => (!text.is_empty()).then(|| text.clone()),
        }
    }
}

impl PartialEq for UniqueKey {
    fn eq(&self, other: &UniqueKey) -> bool {
        match (self, other) {
            (UniqueKey::Given(key, _), UniqueKey::Given(other, _)) => key == other,
            _ => self.text().is_some_and(|text| other.text() == Some(text)),
        }
    }
}

impl fmt::Debug for UniqueKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UniqueKey::Given(key, _) => write!(f, "UniqueKey({key:?})"),
            // Its text may hold a file's path, which is not for a log.
            UniqueKey::Saved(_) => f.write_str("UniqueKey(saved)"),
        }
    }
}

impl From<String> for UniqueKey {
    fn from(text: String) -> UniqueKey {
        UniqueKey::Saved(text)
    }
}

impl From<UniqueKey> for String {
    fn from(key: UniqueKey) -> String {
        key.text().unwrap_or_default()
    }
}

/// The options of one window, as plain data. Sizes are width and height in
/// logical pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct WindowSpec {
    pub(crate) size: Option<(f64, f64)>,
    pub(crate) min_size: Option<(f64, f64)>,
    pub(crate) max_size: Option<(f64, f64)>,
    /// Width over height.
    pub(crate) aspect_ratio: Option<f64>,
    pub(crate) keep_above: bool,
    pub(crate) kind: WindowKind,
    /// Whether it opens full screen, if the app says.
    pub(crate) full_screen: Option<bool>,
    /// Never saved, as no private window is.
    #[serde(skip)]
    pub(crate) private: bool,
    pub(crate) first_click: FirstClick,
    pub(crate) extend_glass: bool,
    pub(crate) tabbing: Tabbing,
    /// The group it tabs with; none for the windows of its component.
    pub(crate) tab_group: Option<String>,
    /// Whether the bar of tabs shows for one tab too.
    pub(crate) tab_bar: bool,
    pub(crate) unique: Option<UniqueKey>,
    /// Whether it belongs to the window that opens it.
    pub(crate) owned: bool,
    /// The page of Help that says what the window does.
    pub(crate) help: Option<String>,
    /// Where it is on a screen, for a panel of the desktop's, which is
    /// never saved.
    #[serde(skip)]
    pub(crate) panel: Option<Box<Panel>>,
    /// The name of another program's window that it is a dialog of, which
    /// means nothing in another run.
    #[serde(skip)]
    pub(crate) over: Option<String>,
}

impl WindowSpec {
    /// The options as they were saved, without a size or a shape that
    /// `Window` would refuse: a file may hold anything.
    pub(crate) fn sound(self) -> WindowSpec {
        let fits = |size: Option<(f64, f64)>| {
            size.filter(|(width, height)| is_length(*width) && is_length(*height))
        };
        WindowSpec {
            size: fits(self.size),
            min_size: fits(self.min_size),
            max_size: fits(self.max_size),
            aspect_ratio: self.aspect_ratio.filter(|ratio| ASPECT_RATIOS.contains(ratio)),
            ..self
        }
    }

    /// Whether the window opens full screen, where the last one the person
    /// left was full screen or not as `kept` says. One that is `back` from
    /// the app's last run is as it was, whatever the app says of a new one.
    pub(crate) fn opens_full(&self, kept: Option<bool>, back: bool) -> bool {
        let said = if back { kept.or(self.full_screen) } else { self.full_screen.or(kept) };
        said.unwrap_or(self.kind == WindowKind::Game && self.size.is_none())
    }
}

impl Default for WindowSpec {
    fn default() -> WindowSpec {
        WindowSpec {
            size: None,
            min_size: None,
            max_size: None,
            aspect_ratio: None,
            keep_above: false,
            full_screen: None,
            kind: WindowKind::Normal,
            private: false,
            first_click: FirstClick::Acts,
            extend_glass: false,
            tabbing: Tabbing::Automatic,
            tab_group: None,
            tab_bar: false,
            unique: None,
            owned: false,
            help: None,
            panel: None,
            over: None,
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
    /// options' limits and the room beside the taskbar.
    ///
    /// # Panics
    ///
    /// If `width` or `height` is not finite and positive.
    #[must_use]
    pub fn size(mut self, width: f64, height: f64) -> Window<C> {
        self.options.size = Some(size_of("size", width, height));
        self
    }

    /// The page that says what the window does, as the manual names it:
    /// `"backup(8)"`. F1 and Help in the menus open it, where the component
    /// does not answer [`Standard::Help`](crate::Standard::Help) itself. A
    /// name without a section, as `"backups"`, is a topic of Help.
    #[must_use]
    pub fn help(mut self, page: impl Into<String>) -> Window<C> {
        self.options.help = Some(page.into());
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
    /// If `ratio` is not from 0.05 to 20, the shapes a window can keep.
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

    /// Whether the window opens full screen, for an app that keeps the
    /// person's choice in its preferences. Without this a game's window opens
    /// as the person left the last one, and every other in a window. F11 and
    /// Escape lead out of full screen whatever this says.
    #[must_use]
    pub fn full_screen_when(mut self, value: bool) -> Window<C> {
        self.options.full_screen = Some(value);
        self
    }

    /// What the press does that brings the window back from behind another
    /// program's: [`FirstClick::Ignored`] has it give the window the keyboard
    /// and nothing else, for a window in which a press in a wrong place costs
    /// something, as it opens a tile or fires. Every press acts unless this
    /// says otherwise. A finger's touch is a press.
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// # #[derive(Commands)]
    /// # enum BoardCommand {}
    /// # struct Board;
    /// # impl Component for Board {
    /// #     type Command = BoardCommand;
    /// #     fn view(&self) -> Element<BoardCommand> { text(Text::verbatim("Nine")).into_element() }
    /// #     fn run(&mut self, _command: BoardCommand, _cx: &mut Cx<Self>) {}
    /// # }
    /// let window = Window::new(Board).first_click(FirstClick::Ignored);
    /// ```
    #[must_use]
    pub fn first_click(mut self, does: FirstClick) -> Window<C> {
        self.options.first_click = does;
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

    /// The group of windows this one tabs with, for an app whose windows of
    /// several components go together. Without one, windows of the same
    /// component tab together.
    #[must_use]
    pub fn tab_group(mut self, name: impl Into<String>) -> Window<C> {
        self.options.tab_group = Some(name.into());
        self
    }

    /// The bar of tabs shows while the window is the only tab of its frame
    /// too, for an app whose windows are the documents of one place, as an
    /// editor's are: its button for a new tab is there from the first, and
    /// the window goes among others by its tab.
    #[must_use]
    pub fn tab_bar(mut self) -> Window<C> {
        self.options.tab_bar = true;
        self
    }

    /// At most one window of this component type is open with `key`:
    /// opening another brings the open one forward instead, and makes
    /// nothing. An ID gives one window for each item, `()` one window of
    /// its kind. A window that comes back after a restart
    /// ([`Restore`](crate::Restore)) has its key still.
    #[must_use]
    pub fn unique<K: WindowKey>(mut self, key: K) -> Window<C> {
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

    /// The window is a modal dialog of another program's window, which the
    /// window server gave that program the name `name` for, as the desktop's
    /// chooser of files is of the app that asks (ADR 1226). It lies under
    /// that window's title bar and has neither a frame nor a ground: its view
    /// is a [`sheet`](crate::sheet).
    ///
    /// For half a second after it shows and has the keyboard, what the
    /// person presses and types runs no command: it was meant for the other
    /// program. What they type into a control stays, and Escape works.
    ///
    /// The window server takes this from the person's own programs, and from
    /// no app in a sandbox. Without it, and once the other window is gone,
    /// the window stands by itself. One of a name that no window has is asked
    /// to close, as with its close button.
    #[must_use]
    pub fn over(mut self, name: impl Into<String>) -> Window<C> {
        self.options.over = Some(name.into());
        self
    }

    /// The window is a panel of the desktop's, fixed to a screen as `panel`
    /// says: it has no frame and no ground of its own, and `.panel_place`
    /// in its view moves it. Its lengths are the screen's points, as
    /// [`Screen::size`](crate::shell::Screen::size) is, which the person's
    /// text size does not change
    /// ([`Accessibility::text_size`](crate::system::Accessibility::text_size)).
    /// One whose width is given is as high as its view where its height is
    /// 0, unless it lies at both the top and the bottom.
    ///
    /// It closes with its screen. One that has `dismiss` closes when the
    /// person is done with it, or at an Escape that nothing in it took, as
    /// a window does that they close; any other is never the person's to
    /// close.
    #[cfg(any(test, feature = "shell"))]
    #[must_use]
    pub fn panel(mut self, panel: Panel) -> Window<C> {
        self.options.panel = Some(Box::new(panel));
        self
    }

    /// The window of `component` with `options`, whose tabbing is decided.
    pub(crate) fn with_spec(component: C, options: WindowSpec) -> Window<C> {
        let tabbing = Some(options.tabbing);
        Window { component, options, tabbing }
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

/// Whether a window can be `length` logical pixels wide or high.
fn is_length(length: f64) -> bool {
    length.is_finite() && length > 0.0
}

/// `width` by `height`, which `option` of a window takes.
fn size_of(option: &str, width: f64, height: f64) -> (f64, f64) {
    assert!(
        is_length(width) && is_length(height),
        "Window::{option} takes a finite, positive width and height, not {width} by {height}"
    );
    (width, height)
}

/// Starts a window's root component in the app's runtime.
pub(crate) type MakeRoot = Box<dyn FnOnce(&mut Runtime) -> InstanceId>;

/// What a component or a model asked of the app's windows, which the app host
/// carries out once the batch that asked has run.
pub(crate) enum WindowCall {
    /// Opens the window `id`, whose root `make` starts. Its owner, for an
    /// `.owned()` window, is the window of the component that asked; a
    /// model has none.
    Open { id: WindowId, make: MakeRoot, spec: Box<WindowSpec>, origin: Origin },
    /// Brings the open window `id` forward. In front only in a chain
    /// the person began, as a window that opens
    /// ([`claim_of`]).
    Focus { id: WindowId, origin: Origin },
    /// Gives the keyboard to the panel the call came from.
    TakeKeyboard { origin: Origin },
    /// Opens the command palette over the asking component's window.
    Palette,
    /// Has the asking component's window found by this `.unique` key from
    /// now on, as a document's is by its file.
    Rekey(Option<UniqueKey>),
    /// Undoes the last step of the asking component's window, as the
    /// person's Undo does.
    Undo,
    /// Runs a standard command where the keyboard is in the asking
    /// component's window, as its key does.
    Standard(crate::Standard),
    /// Closes the window `id` as the person's close does, through its
    /// Close command if it has one; or, with `None`, the asking
    /// component's own window, at once, as that command does.
    Close(Option<WindowId>),
}

/// On whose behalf a window comes forward that a chain begun by `origin`
/// opens or focuses: in a client's or a page's chain, or in the app's own
/// work, it takes nothing of what the person types (section 7.2).
pub(crate) fn claim_of(origin: &Origin) -> Claim {
    if origin.is_person() { Claim::Person } else { Claim::Nobody }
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
            WindowCall::Palette => f.write_str("Palette"),
            WindowCall::Rekey(key) => f.debug_tuple("Rekey").field(key).finish(),
            WindowCall::Undo => f.write_str("Undo"),
            WindowCall::Standard(standard) => f.debug_tuple("Standard").field(standard).finish(),
            WindowCall::TakeKeyboard { origin } => {
                f.debug_struct("TakeKeyboard").field("origin", origin).finish()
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
    use std::collections::BTreeMap;
    use std::fmt;

    use serde::Serialize;

    use super::{IntoWindow, Tabbing, UniqueKey, Window, WindowId, WindowKind, WindowSpec};
    use crate::{Attributes, Commands, Component, Cx, Element, FileRef};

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
        let seven = UniqueKey::new(7_u32);
        assert_eq!(seven, seven.clone());
        assert_eq!(seven, UniqueKey::new(7_u32));
        assert_ne!(seven, UniqueKey::new(8_u32));
        assert_ne!(seven, UniqueKey::new(7_u64));
        assert_eq!(UniqueKey::new(()), UniqueKey::new(()));
        assert_eq!(format!("{seven:?}"), "UniqueKey(7)");
    }

    fn saved(key: UniqueKey) -> UniqueKey {
        UniqueKey::from(String::from(key))
    }

    #[test]
    fn a_saved_unique_key_is_the_one_of_its_type_and_value() {
        let chart = saved(UniqueKey::new(("chart", 7_u32)));
        assert_eq!(chart, UniqueKey::new(("chart", 7_u32)));
        assert_eq!(chart, saved(chart.clone()));
        assert_ne!(chart, UniqueKey::new(("chart", 8_u32)));
        // Both are written as the digits.
        assert_ne!(saved(UniqueKey::new(7_u64)), UniqueKey::new("7"));
    }

    /// A key that prints as every other, as one that hides what it holds.
    #[derive(Clone, PartialEq, Eq, Hash, Serialize)]
    struct Account(BTreeMap<(u8, u8), u8>);

    impl fmt::Debug for Account {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("Account(..)")
        }
    }

    #[test]
    fn a_saved_unique_key_with_no_stored_form_is_no_key() {
        // A map keyed by something with no text has no stored form.
        let account = Account(BTreeMap::from([((1, 2), 3)]));
        let key = saved(UniqueKey::new(account.clone()));
        assert_ne!(key, UniqueKey::new(account));
        assert_ne!(key, UniqueKey::new(Account(BTreeMap::new())));
        let empty = saved(UniqueKey::new(Account(BTreeMap::new())));
        assert_eq!(empty, UniqueKey::new(Account(BTreeMap::new())));
    }

    #[test]
    fn a_saved_file_is_the_one_at_its_path_and_no_other_of_its_name() {
        let first = saved(UniqueKey::new(FileRef::at("/home/kim/a/README.md")));
        assert_eq!(first, UniqueKey::new(FileRef::at("/home/kim/a/README.md")));
        assert_ne!(first, UniqueKey::new(FileRef::at("/home/kim/b/README.md")));
        assert!(!format!("{first:?}").contains("kim"));
    }

    #[test]
    fn saved_options_lose_only_what_a_window_cannot_have() {
        let spec = WindowSpec {
            size: Some((f64::NAN, 200.0)),
            min_size: Some((160.0, 100.0)),
            max_size: Some((480.0, -1.0)),
            aspect_ratio: Some(900.0),
            keep_above: true,
            ..WindowSpec::default()
        };
        let sound = WindowSpec {
            min_size: Some((160.0, 100.0)),
            keep_above: true,
            ..WindowSpec::default()
        };
        assert_eq!(spec.sound(), sound);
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
