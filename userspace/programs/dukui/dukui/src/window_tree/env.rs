// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Env`: what one window's widgets read as they lay out, paint and answer
//! events: the screen's scale and the person's text size, the reading
//! direction, the scheme and its tokens, the desktop style, the shaper
//! that lays text out, the person's languages, the icon set, and what a
//! command shows of itself.
//!
//! Text is laid out by the window's `dukui_text::Shaper`; the tests give
//! it `Fonts::for_tests`, whose fonts are the same on every machine. A
//! command's label and attributes are read through [`Env::label`] and
//! [`Env::command_attribute`], and whether it can run through
//! [`Env::command_state`], which the window's host answers from the
//! component that holds it.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::WindowColor;
use dukui_render::geometry::Point;
use dukui_render::icon::{IconSet, SYSTEM_ICONS};
use dukui_text::Shaper;
use dukui_tokens::Resolved;

use crate::CommandState;
use crate::Text;
use crate::access_keys::AccessKey;
use crate::command::{AnyCommand, label_message};
use crate::controls::color::UsedColors;
use crate::i18n::{self, Catalog, Translations};
use crate::image::{DEFAULT_BUDGET, Pictures};
use crate::keymap::{self, Keymap};
use crate::style::{ControlSize, DataColor, Ground, Scheme, built_in};
use crate::time::settings::locale_and_extensions;

/// Answers whether a command can run now, as the component holding it
/// does (`command_state`).
pub(crate) type CommandStates = Rc<dyn Fn(&dyn AnyCommand) -> CommandState>;

/// What every environment of a window shares from one look to the next:
/// the shaper and its cache, the app's messages, the person's
/// translations of them, and the icon set.
#[derive(Clone)]
pub(crate) struct Shared {
    pub(crate) shaper: Shaper,
    /// The app's messages and its libraries', which `translations` are
    /// made from when the person's languages change.
    pub(crate) catalog: Arc<Catalog>,
    pub(crate) translations: Rc<Translations>,
    pub(crate) icons: Rc<IconSet>,
    /// The app's pictures and their cache.
    pub(crate) pictures: Rc<Pictures>,
    /// The colors the person used last in the app.
    pub(crate) used_colors: Rc<UsedColors>,
}

impl Shared {
    /// `shaper` and `catalog`, in English until the look names the
    /// person's languages, with the system's icons. A machine without the
    /// set draws none, and a debug build says so at the first icon a view
    /// names.
    pub(crate) fn new(shaper: Shaper, catalog: Catalog) -> Shared {
        i18n::carry(&catalog);
        crate::system_fonts::hold(&shaper);
        let icons = IconSet::system().unwrap_or_else(|_| IconSet::empty(SYSTEM_ICONS));
        let catalog = Arc::new(catalog);
        let translations = Rc::new(Translations::english());
        i18n::pieces::set_current(Rc::clone(&translations), Arc::clone(&catalog));
        Shared {
            shaper,
            catalog,
            translations,
            icons: Rc::new(icons),
            pictures: Rc::new(Pictures::new(None, DEFAULT_BUDGET)),
            used_colors: Rc::default(),
        }
    }

    /// The tests' fonts, `catalog`, in English, and the icon set of the
    /// source tree.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn for_tests_of(catalog: Catalog) -> Shared {
        i18n::carry(&catalog);
        let mut shared = Shared { catalog: Arc::new(catalog), ..Shared::for_tests() };
        shared.translate(&[], None);
        shared
    }

    /// The tests' fonts, English, and the icon set of the source tree.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn for_tests() -> Shared {
        let shaper = Shaper::new(dukui_text::Fonts::for_tests());
        crate::system_fonts::hold(&shaper);
        Shared {
            shaper,
            catalog: Arc::new(Catalog::new()),
            translations: Rc::new(Translations::english()),
            icons: Rc::new(IconSet::for_tests()),
            pictures: Rc::new(Pictures::new(None, DEFAULT_BUDGET)),
            used_colors: Rc::default(),
        }
    }

    /// Has the app's words be `catalog`'s, in the same languages, and its
    /// pictures be read anew.
    pub(crate) fn read_again(&mut self, catalog: Catalog) {
        i18n::carry(&catalog);
        self.catalog = Arc::new(catalog);
        let languages: Vec<String> =
            self.translations.languages().iter().map(ToString::to_string).collect();
        self.translate(&languages, self.translations.formats().cloned());
        self.pictures = Rc::new(self.pictures.anew());
    }

    /// Translates into `languages` (BCP 47, most wanted first), unless
    /// they are the languages of the translations already made.
    pub(crate) fn set_languages(&mut self, languages: &[String]) {
        let wanted: Vec<unic_langid::LanguageIdentifier> =
            languages.iter().filter_map(|tag| tag.parse().ok()).collect();
        if wanted != self.translations.languages() {
            self.translate(languages, self.translations.formats().cloned());
        }
    }

    /// Writes numbers and dates in the locale `formats` names, the person's
    /// choice in Settings; an empty or unreadable tag leaves them to the
    /// first language. Its extensions, which are no part of the locale's
    /// name, are for [`report`](crate::time::settings::report).
    pub(crate) fn set_formats(&mut self, formats: &str) {
        let wanted = locale_and_extensions(formats).0.parse().ok();
        if wanted.as_ref() != self.translations.formats() {
            let languages: Vec<String> =
                self.translations.languages().iter().map(ToString::to_string).collect();
            self.translate(&languages, wanted);
        }
    }

    /// Makes the translations of `languages` with numbers and dates in
    /// `formats`, and tells the system values that read them.
    fn translate(
        &mut self,
        languages: &[String],
        formats: Option<unic_langid::LanguageIdentifier>,
    ) {
        let tags: Vec<&str> = languages.iter().map(String::as_str).collect();
        let translations = Translations::formatted_in(&tags, formats, &self.catalog);
        i18n::set_person(translations.languages());
        self.translations = Rc::new(translations);
        i18n::pieces::set_current(Rc::clone(&self.translations), Arc::clone(&self.catalog));
    }
}

/// Which way text and rows run in a region of the window: the text
/// shaper's own type, so a region's direction is the one its text is set
/// in.
pub use dukui_text::Direction;

/// The desktop's style (section 15.4), which orders a row of buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum DesktopStyle {
    /// Menus in the window, the default button first.
    #[default]
    Horizon,
    /// As Horizon.
    Zenith,
    /// Tiled windows, ordered as Horizon.
    Quadrant,
    /// Menus across the top of the screen, the default button last.
    Meridian,
}

impl DesktopStyle {
    /// Whether a row of buttons, listed default first, shows the default
    /// last.
    pub(crate) fn default_button_last(self) -> bool {
        self == DesktopStyle::Meridian
    }
}

/// What one window's widgets read.
#[derive(Clone)]
pub(crate) struct Env {
    /// The screen's device pixels a point.
    pub(crate) scale: f64,
    /// The person's text size, 1 for 100 percent: it scales every control.
    pub(crate) text_size: f64,
    pub(crate) direction: Direction,
    pub(crate) scheme: Scheme,
    tokens: Rc<Resolved>,
    /// Tokens of other schemes that a test has in place of the built-in
    /// theme's.
    #[cfg(test)]
    others: Vec<(Scheme, Rc<Resolved>)>,
    pub(crate) style: DesktopStyle,
    pub(crate) shaper: Shaper,
    /// The person's languages; replacing it re-formats every `Text` the
    /// widgets read, so a change of language needs no other step.
    pub(crate) translations: Rc<Translations>,
    /// The icons `icon(..)` names.
    pub(crate) icons: Rc<IconSet>,
    /// The app's pictures and their cache.
    pub(crate) pictures: Rc<Pictures>,
    /// The colors the person used last in the app.
    pub(crate) used_colors: Rc<UsedColors>,
    /// The keys that reach the commands.
    pub(crate) keymap: Keymap,
    /// How many pictures of windows and desktops the window's tree holds
    /// (`shell::pictures`), which stays with the tree when its environment
    /// changes.
    #[cfg(any(test, feature = "shell"))]
    pub(crate) picture_widgets: Rc<std::cell::Cell<usize>>,
    /// How many places for a Terminal the window's tree holds
    /// (`terminal_pane`), which stays with the tree as that count does.
    pub(crate) pane_widgets: Rc<std::cell::Cell<usize>>,
    states: Option<CommandStates>,
    /// The access key of each button's command, by its ID.
    access_keys: Rc<HashMap<&'static str, AccessKey>>,
    /// Whether Alt is held, so buttons underline their access keys.
    access_keys_shown: bool,
    /// The window color, which the desktop's panels take.
    pub(crate) window_color: WindowColor,
    /// Whether the person reduces motion (section 19).
    pub(crate) reduce_motion: bool,
    /// Translucent surfaces draw solid.
    pub(crate) reduce_transparency: bool,
}

impl Env {
    /// A window's environment at scale 1 and 100 percent text, in
    /// `scheme` with its `tokens`, with `shared`'s shaper, translations and
    /// icons, reading the way the translations' first language reads.
    pub(crate) fn new(scheme: Scheme, tokens: Rc<Resolved>, shared: &Shared) -> Env {
        Env {
            scale: 1.0,
            text_size: 1.0,
            direction: shared.translations.direction(),
            scheme,
            tokens,
            #[cfg(test)]
            others: Vec::new(),
            style: DesktopStyle::Horizon,
            shaper: shared.shaper.clone(),
            translations: Rc::clone(&shared.translations),
            icons: Rc::clone(&shared.icons),
            pictures: Rc::clone(&shared.pictures),
            used_colors: Rc::clone(&shared.used_colors),
            keymap: Keymap::default(),
            #[cfg(any(test, feature = "shell"))]
            picture_widgets: Rc::default(),
            pane_widgets: Rc::default(),
            states: None,
            access_keys: Rc::new(HashMap::new()),
            access_keys_shown: false,
            window_color: WindowColor::default(),
            reduce_motion: false,
            reduce_transparency: false,
        }
    }

    /// This environment with the counts of picture widgets and of places for
    /// a Terminal that `held` has, for the tree that holds those widgets.
    pub(crate) fn counting_with(mut self, held: &Env) -> Env {
        #[cfg(any(test, feature = "shell"))]
        {
            self.picture_widgets = Rc::clone(&held.picture_widgets);
        }
        self.pane_widgets = Rc::clone(&held.pane_widgets);
        self
    }

    /// The environment of the tests: the built-in dark tokens, the fonts
    /// of the tests and the icon set of the source tree.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn for_tests() -> Env {
        Env::new(Scheme::Dark, Rc::new(Resolved::built_in().clone()), &Shared::for_tests())
    }

    /// Gives the answers of `command_state` to the commands widgets hold;
    /// until then every command can run.
    pub(crate) fn set_command_states(&mut self, states: CommandStates) {
        self.states = Some(states);
    }

    /// Gives the buttons their access keys, by their commands' IDs.
    pub(crate) fn set_access_keys(&mut self, keys: HashMap<&'static str, AccessKey>) {
        self.access_keys = Rc::new(keys);
    }

    /// Whether Alt is held, so access keys show.
    pub(crate) fn set_access_keys_shown(&mut self, shown: bool) {
        self.access_keys_shown = shown;
    }

    /// Whether the access keys show.
    pub(crate) fn access_keys_shown(&self) -> bool {
        self.access_keys_shown
    }

    /// The access key of the button that sends the command `id`, while
    /// they show.
    pub(crate) fn shown_access_key(&self, id: &str) -> Option<&AccessKey> {
        self.access_keys.get(id).filter(|_| self.access_keys_shown)
    }

    /// Whether `command` can run now, and why not.
    pub(crate) fn command_state(&self, command: &dyn AnyCommand) -> CommandState {
        self.states.as_ref().map_or_else(CommandState::available, |states| states(command))
    }

    /// `text` as the person reads it, in their languages as they are now.
    pub(crate) fn text(&self, text: &Text) -> String {
        self.translations.format(text)
    }

    /// The same of a text that nobody else needs, whose data is not copied:
    /// a search reads a million names.
    pub(crate) fn text_of(&self, text: Text) -> String {
        text.into_data().unwrap_or_else(|text| self.text(&text))
    }

    /// The BCP 47 tag of the person's first language, which text that
    /// names none is set in.
    pub(crate) fn language(&self) -> Option<String> {
        self.translations.languages().first().map(ToString::to_string)
    }

    /// `command`'s label: its message's value, the same words its
    /// accessibility node is named with. A command with no message reads
    /// as its message's ID (`note-pin`).
    pub(crate) fn label(&self, command: &dyn AnyCommand) -> String {
        self.text(&label_message(command))
    }

    /// The first shortcut of `command` as the screen reader says it after a
    /// control's role ("Increment, button, Control+Up", section 5).
    pub(crate) fn spoken_shortcut(&self, command: &dyn AnyCommand) -> Option<String> {
        self.keymap.first(command).map(|keys| keymap::spoken(&keys))
    }

    /// `command`'s attribute `name` (`tooltip`, `keywords`, `undo`,
    /// `card`, `title`, `confirm`), if the message has it in any language.
    pub(crate) fn command_attribute(&self, command: &dyn AnyCommand, name: &str) -> Option<String> {
        self.translations.attribute(&command.message()?, name)
    }

    /// Device pixels a logical pixel: the screen's scale times the text
    /// size (section 11.1).
    pub(crate) fn device_scale(&self) -> f64 {
        self.scale * self.text_size
    }

    /// The tokens of the scheme that shows.
    pub(crate) fn tokens(&self) -> &Resolved {
        &self.tokens
    }

    /// The tokens of a `.scheme(asked)` region of the window's own.
    pub(crate) fn tokens_in(&self, asked: Scheme) -> &Resolved {
        self.region(self.scheme, asked).map_or(&*self.tokens, |(_, tokens)| tokens)
    }

    /// Has `.scheme(scheme)` regions use these tokens.
    #[cfg(test)]
    pub(crate) fn add_scheme(&mut self, scheme: Scheme, tokens: Rc<Resolved>) {
        self.others.retain(|(known, _)| *known != scheme);
        self.others.push((scheme, tokens));
    }

    /// The tokens a `.scheme(asked)` region resolves in, inside a region in
    /// `around`. High contrast wins: inside it every region is high
    /// contrast. Those of another scheme than the window's are the built-in
    /// theme's, which is read when the first region wants it: most windows
    /// have none.
    pub(crate) fn region(&self, around: Scheme, asked: Scheme) -> Option<(Scheme, &Resolved)> {
        if around == Scheme::HighContrast || asked == around {
            return None;
        }
        if asked == self.scheme {
            return Some((asked, &self.tokens));
        }
        #[cfg(test)]
        if let Some((_, tokens)) = self.others.iter().find(|(scheme, _)| *scheme == asked) {
            return Some((asked, tokens));
        }
        Some((asked, built_in(asked)))
    }
}

/// What lies under a part of the view, whose words are in the ink that
/// reads on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Under {
    /// The region's own grounds, which every token of ink reads on.
    Region,
    /// A selected item.
    Selected,
    /// The theme's highlight, which a prominent button is filled with.
    Highlight,
}

/// What a node's subtree inherits from the regions above it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Inherited<'a> {
    pub(crate) scheme: Scheme,
    pub(crate) tokens: &'a Resolved,
    pub(crate) direction: Direction,
    pub(crate) control_size: ControlSize,
    /// What is drawn lies on this.
    pub(crate) under: Under,
    /// Whether the nearest context menu around is open.
    pub(crate) menu_open: bool,
    /// Where in the window the press was that opened that menu last.
    pub(crate) menu_press: Option<Point>,
    /// The color of the data that icons are drawn in, as the nearest
    /// `.tint(..)` asks.
    pub(crate) tint: Option<DataColor>,
    /// The top and the bottom of the list's row around, for what is drawn
    /// from one row into the next.
    pub(crate) row_extent: Option<(f64, f64)>,
}

impl<'a> Inherited<'a> {
    /// What the window's root inherits.
    pub(crate) fn root(env: &'a Env) -> Inherited<'a> {
        Inherited {
            scheme: env.scheme,
            tokens: env.tokens(),
            direction: env.direction,
            control_size: ControlSize::Regular,
            under: Under::Region,
            menu_open: false,
            menu_press: None,
            tint: None,
            row_extent: None,
        }
    }

    /// What lies on an item's ground inherits: that it is a `selected`
    /// one's, or what the item itself lies on.
    pub(crate) fn on_item(self, selected: bool) -> Inherited<'a> {
        Inherited { under: if selected { Under::Selected } else { self.under }, ..self }
    }

    /// What the content of a node with `modifiers` inherits.
    pub(crate) fn inside(
        self,
        env: &'a Env,
        modifiers: &crate::modifiers::Modifiers,
    ) -> Inherited<'a> {
        let mut inside = self;
        if let Some((scheme, tokens)) =
            modifiers.scheme.and_then(|asked| env.region(self.scheme, asked))
        {
            inside.scheme = scheme;
            inside.tokens = tokens;
        }
        if modifiers.keep_direction {
            inside.direction = Direction::LeftToRight;
        }
        if let Some(size) = modifiers.control_size {
            inside.control_size = size;
        }
        match modifiers.ground {
            Some(Ground::Pane) => inside.under = Under::Region,
            Some(Ground::Chosen) => inside.under = Under::Selected,
            None => {}
        }
        inside.tint = modifiers.tint.or(inside.tint);
        inside
    }
}

#[cfg(test)]
mod tests {
    use dukui_tokens::Resolved;

    use super::{DesktopStyle, Env};
    use crate::style::Scheme;

    #[test]
    fn high_contrast_wins_over_a_region_scheme() {
        let env = Env::for_tests();
        let (scheme, tokens) = env.region(Scheme::Dark, Scheme::Light).unwrap();
        assert_eq!((scheme, tokens), (Scheme::Light, Resolved::built_in_light()));
        assert!(env.region(Scheme::Dark, Scheme::HighContrast).is_some());
        assert!(env.region(Scheme::Dark, Scheme::Dark).is_none());
        assert!(env.region(Scheme::HighContrast, Scheme::Light).is_none());
    }

    #[test]
    fn the_device_scale_is_the_screen_scale_times_the_text_size() {
        let mut env = Env::for_tests();
        env.scale = 1.25;
        env.text_size = 2.0;
        assert_eq!(env.device_scale(), 2.5);
    }

    #[test]
    fn only_meridian_puts_the_default_button_last() {
        let last: Vec<bool> = [
            DesktopStyle::Horizon,
            DesktopStyle::Zenith,
            DesktopStyle::Quadrant,
            DesktopStyle::Meridian,
        ]
        .map(DesktopStyle::default_button_last)
        .to_vec();
        assert_eq!(last, [false, false, false, true]);
    }
}
