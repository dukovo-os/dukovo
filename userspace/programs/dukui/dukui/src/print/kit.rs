// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page is made with away from the windows: the fonts, the person's
//! languages with the app's messages, the icons, the colors and the app's
//! pictures.
//!
//! A window has them on the UI thread, in values that stay there. Pages are
//! laid out and drawn on the CPU pool, so a [`Kit`] holds the same in a form
//! that any thread may have, and each thread makes the translations of it
//! once ([`Kit::enter`]). The app's work on the pool takes the kit of the
//! thread that started it along ([`carried`]), so a PDF written in a task
//! has the fonts and the language of the windows.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use dukui_render::icon::{IconSet, SYSTEM_ICONS};
use dukui_text::{Direction, Fonts, Shaper};
use dukui_tokens::Resolved;
use unic_langid::LanguageIdentifier;

use crate::i18n::{Catalog, Translations, pieces};
use crate::image::Pictures;
use crate::style::Scheme;
use crate::text::Text;
use crate::window_tree::env::{Env, Shared};

/// The fonts, words, icons and pictures that pages are made with.
#[derive(Clone)]
pub(crate) struct Kit {
    words: Arc<Words>,
    /// What the app draws with, or none for the system's, which are read
    /// only once a page or a picture needs them.
    drawn: Option<Drawn>,
}

/// The fonts and the look that an app draws with.
type Drawn = (Shaper, Arc<Look>);

/// The messages and the languages they are read in.
struct Words {
    catalog: Arc<Catalog>,
    languages: Vec<LanguageIdentifier>,
    formats: Option<LanguageIdentifier>,
    direction: Direction,
}

/// What the windows draw with, besides fonts and words.
pub(crate) struct Look {
    /// The folder the icons are read from.
    icons: PathBuf,
    /// The app's bundle, whose `images` folder pictures are read from.
    pub(crate) bundle: Option<PathBuf>,
    /// The person's scheme, with its colors.
    pub(crate) scheme: Scheme,
    pub(crate) tokens: Resolved,
}

thread_local! {
    /// The fonts and the look of the app whose UI thread this is.
    static WINDOWS: RefCell<Option<Drawn>> = const { RefCell::new(None) };
    /// The kit last made here, with the translations it was made from.
    static MADE: RefCell<Option<(Rc<Translations>, Kit)>> = const { RefCell::new(None) };
    /// The kit that work of the app's runs with on this pool thread.
    static CARRIED: RefCell<Option<Kit>> = const { RefCell::new(None) };
    /// The words this thread last made the translations of.
    static ENTERED: RefCell<Option<Arc<Words>>> = const { RefCell::new(None) };
}

/// Takes what the windows of this thread's app draw with from `env`, that of
/// one of them or, before the first, of one it would open.
pub(crate) fn looks_as(env: &Env) {
    let look = Look {
        icons: env.icons.directory().to_owned(),
        bundle: env.pictures.bundle(),
        scheme: env.scheme,
        tokens: env.tokens().clone(),
    };
    WINDOWS.set(Some((env.shaper.clone(), Arc::new(look))));
    MADE.set(None);
}

/// `work` as it runs on another thread, with this thread's kit. It costs a
/// few counted pointers: the thread makes the translations when a page needs
/// them.
pub(crate) fn carried<A, R>(
    work: impl FnOnce(A) -> R + Send + 'static,
) -> impl FnOnce(A) -> R + Send + 'static {
    /// Takes the kit back when the work ends or panics.
    struct Ends(Option<Kit>);
    impl Drop for Ends {
        fn drop(&mut self) {
            CARRIED.set(self.0.take());
        }
    }
    let kit = Kit::current();
    move |argument| {
        let _ends = Ends(CARRIED.replace(Some(kit)));
        work(argument)
    }
}

impl Kit {
    /// The kit of the app this thread works for. A program that is no app
    /// with windows has the system's fonts and speaks English.
    pub(crate) fn current() -> Kit {
        if let Some(kit) = CARRIED.with_borrow(Clone::clone) {
            return kit;
        }
        let (translations, catalog) = pieces::current();
        let made = MADE.with_borrow(|made| {
            let made = made.as_ref().filter(|(from, _)| Rc::ptr_eq(from, &translations));
            made.map(|(_, kit)| kit.clone())
        });
        if let Some(kit) = made {
            return kit;
        }
        let words = Arc::new(Words {
            catalog: Arc::clone(&catalog),
            languages: translations.languages().to_vec(),
            formats: translations.formats().cloned(),
            direction: translations.direction(),
        });
        let kit = Kit { words: Arc::clone(&words), drawn: WINDOWS.with_borrow(Clone::clone) };
        // They are this thread's words already, so it need not make them.
        ENTERED.set(Some(words));
        pieces::set_current(Rc::clone(&translations), catalog);
        MADE.set(Some((translations, kit.clone())));
        kit
    }

    /// The same with a cache of its own for the text it lays out, so a long
    /// print pushes nothing out of what the windows keep.
    pub(crate) fn apart(self) -> Kit {
        let (shaper, look) = self.drawn();
        let drawn = Some((shaper.apart(), Arc::clone(look)));
        Kit { drawn, ..self }
    }

    /// The fonts it lays text out with.
    pub(crate) fn shaper(&self) -> &Shaper {
        &self.drawn().0
    }

    /// Has this thread format words, numbers and dates as the app's windows
    /// do, until it enters another kit.
    pub(crate) fn enter(&self) {
        let words = &self.words;
        let entered = |entered: &Option<Arc<Words>>| {
            entered.as_ref().is_some_and(|entered| Arc::ptr_eq(entered, words))
        };
        if ENTERED.with_borrow(entered) {
            return;
        }
        let languages: Vec<String> = words.languages.iter().map(ToString::to_string).collect();
        let tags: Vec<&str> = languages.iter().map(String::as_str).collect();
        let made = Translations::formatted_in(&tags, words.formats.clone(), &words.catalog);
        pieces::set_current(Rc::new(made), Arc::clone(&words.catalog));
        ENTERED.set(Some(Arc::clone(words)));
    }

    /// `text` as the person reads it.
    pub(crate) fn text(&self, text: &Text) -> String {
        self.enter();
        pieces::current().0.format(text)
    }

    /// The person's first language, as a BCP 47 tag.
    pub(crate) fn language(&self) -> Option<String> {
        self.words.languages.first().map(ToString::to_string)
    }

    /// Which way the person's language reads.
    pub(crate) fn direction(&self) -> Direction {
        self.words.direction
    }

    /// What the windows draw with.
    pub(crate) fn look(&self) -> &Look {
        &self.drawn().1
    }

    fn drawn(&self) -> &Drawn {
        self.drawn.as_ref().unwrap_or_else(|| without_windows())
    }

    /// What a view needs that this thread lays out, with its pictures from
    /// `pictures`.
    pub(crate) fn shared(&self, pictures: Pictures) -> Shared {
        self.enter();
        let (translations, catalog) = pieces::current();
        // Read anew, as a set stays on the thread that draws with it.
        let folder = &self.look().icons;
        let icons = IconSet::open(folder).unwrap_or_else(|_| IconSet::empty(folder));
        Shared {
            shaper: self.shaper().clone(),
            catalog,
            translations,
            icons: Rc::new(icons),
            pictures: Rc::new(pictures),
            used_colors: Rc::default(),
        }
    }
}

/// The fonts and the look of a program that is no app with windows: the
/// system's.
fn without_windows() -> &'static Drawn {
    static SYSTEM: OnceLock<Drawn> = OnceLock::new();
    SYSTEM.get_or_init(|| {
        let (fonts, icons) = fonts_and_icons();
        let look = Look {
            icons,
            bundle: None,
            scheme: Scheme::default(),
            tokens: Resolved::built_in().clone(),
        };
        (Shaper::new(fonts), Arc::new(look))
    })
}

/// The system's fonts and the folder of its icons. A test has the tests' own,
/// which are where it was built: a program for tests that runs elsewhere has
/// the system's, as any other.
fn fonts_and_icons() -> (Fonts, PathBuf) {
    #[cfg(any(test, feature = "testing"))]
    if let Some(icons) = IconSet::tests_folder() {
        return (Fonts::for_tests(), icons);
    }
    (Fonts::system(), PathBuf::from(SYSTEM_ICONS))
}
