// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shaper: layouts made on demand and kept in the layout cache, alone
//! or many at once on the CPU pool, one shaping context to each thread
//! (section 37, "Layout").

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use dukui_render::tiles::TileWorkers;

use crate::cache::{Cache, Key};
use crate::fonts::{Family, Fonts, Stack};
use crate::laid::Laid;
use crate::setting::{self, Context};
use crate::style::{Options, TextStyle};

/// The bytes of layouts the cache keeps. A row of a list lays out in a
/// few kilobytes, so this holds every text of a few windows, scrolled
/// back and forth, and stays small beside the glyph cache's 8 MiB.
const CACHE_BYTES: usize = 4 << 20;

/// Lays text out, and keeps what it laid out until its text, style,
/// options, width or scale change. Clones share the fonts and the cache.
#[derive(Clone)]
pub struct Shaper {
    shared: Arc<Shared>,
}

struct Shared {
    fonts: Fonts,
    cache: Mutex<Cache>,
    /// Shaping contexts not in use, taken by whichever thread shapes next.
    contexts: Mutex<Vec<Context>>,
}

/// A text to lay out, as [`Shaper::layout`] takes it.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    /// The text.
    pub text: &'a str,
    /// Its style.
    pub style: &'a TextStyle,
    /// How it is set.
    pub options: &'a Options,
    /// The width it is laid out for, in logical pixels, or none for one
    /// line a paragraph.
    pub width: Option<f64>,
    /// The screen's scale times the person's text size.
    pub scale: f64,
}

impl Shaper {
    /// A shaper that sets text in `fonts`.
    #[must_use]
    pub fn new(fonts: Fonts) -> Shaper {
        Shaper::with_cache_bytes(fonts, CACHE_BYTES)
    }

    /// A shaper with the same fonts, those added later included, and a cache
    /// of its own, for a long text that no window shows: what the windows
    /// keep stays kept.
    #[must_use]
    pub fn apart(&self) -> Shaper {
        Shaper::new(self.shared.fonts.clone())
    }

    pub(crate) fn with_cache_bytes(fonts: Fonts, bytes: usize) -> Shaper {
        let shared = Shared {
            fonts,
            cache: Mutex::new(Cache::new(bytes)),
            contexts: Mutex::new(Vec::new()),
        };
        Shaper { shared: Arc::new(shared) }
    }

    /// The families of its fonts, as [`Fonts::families`] gives them.
    #[must_use]
    pub fn families(&self) -> Vec<Family> {
        self.shared.fonts.families()
    }

    /// Whether its fonts have a family called `name`.
    #[must_use]
    pub fn has_family(&self, name: &str) -> bool {
        self.shared.fonts.has_family(name)
    }

    /// Lays `text` out for `width` logical px (none: one line per paragraph),
    /// at `scale` (screen scale x text size). Kept until text, style,
    /// options, width or scale change.
    #[must_use]
    pub fn layout(
        &self,
        text: &str,
        style: &TextStyle,
        options: &Options,
        width: Option<f64>,
        scale: f64,
    ) -> Arc<Laid> {
        let fonts = &self.shared.fonts;
        let key = Key::new(text, style, options, width, scale);
        if let Some(laid) = self.kept(&key) {
            return laid;
        }
        let generation = fonts.generation();
        let stack = fonts.prepare(&key.text, &key.style, &key.options);
        let laid = Arc::new(self.set(&stack, &key));
        self.keep(key, Arc::clone(&laid), generation);
        laid
    }

    /// Many at once on `workers`, one shaping context each; the same
    /// results with any number of workers.
    #[must_use]
    pub fn layout_many(
        &self,
        requests: &[Request<'_>],
        workers: &dyn TileWorkers,
    ) -> Vec<Arc<Laid>> {
        let fonts = &self.shared.fonts;
        let keys: Vec<Key> = requests
            .iter()
            .map(|request| {
                Key::new(request.text, request.style, request.options, request.width, request.scale)
            })
            .collect();
        let mut found: Vec<Option<Arc<Laid>>> = keys.iter().map(|key| self.kept(key)).collect();
        let missing: Vec<usize> = (0..keys.len()).filter(|&at| found[at].is_none()).collect();
        let generation = fonts.generation();
        // Every face the texts need is read before any is shaped, so each
        // shapes among the same faces however the work is shared out.
        let stacks: Vec<Stack> = missing
            .iter()
            .map(|&at| {
                let key = &keys[at];
                fonts.prepare(&key.text, &key.style, &key.options)
            })
            .collect();
        let made: Vec<OnceLock<Laid>> = missing.iter().map(|_| OnceLock::new()).collect();
        workers.run(missing.len(), &|piece| {
            let laid = self.set(&stacks[piece], &keys[missing[piece]]);
            // Each piece is run once, so its cell is empty.
            let _ = made[piece].set(laid);
        });
        for (piece, (cell, &at)) in made.into_iter().zip(&missing).enumerate() {
            // A piece the workers left undone is laid out here.
            let laid = cell.into_inner().unwrap_or_else(|| self.set(&stacks[piece], &keys[at]));
            let laid = Arc::new(laid);
            self.keep(keys[at].clone(), Arc::clone(&laid), generation);
            found[at] = Some(laid);
        }
        found.into_iter().flatten().collect()
    }

    /// The layout kept for `key`, if it was set in the fonts there are.
    fn kept(&self, key: &Key) -> Option<Arc<Laid>> {
        let mut cache = self.cache();
        cache.fonts_at(self.shared.fonts.generation());
        cache.get(key)
    }

    /// Keeps `laid`, set in the fonts of `generation`, unless a
    /// `Fonts::add` came since: a layout set before an app's font arrived
    /// may lack it, and a cache already emptied for the new fonts would
    /// keep it for good. The fonts' generation is read with the cache held,
    /// so no thread can empty the cache in between.
    pub(crate) fn keep(&self, key: Key, laid: Arc<Laid>, generation: u64) {
        let mut cache = self.cache();
        if self.shared.fonts.generation() == generation {
            cache.fonts_at(generation);
            cache.insert(key, laid);
        }
    }

    /// Sets `key`'s text in `stack` with a shaping context no other thread
    /// is using.
    fn set(&self, stack: &Stack, key: &Key) -> Laid {
        let fonts = &self.shared.fonts;
        let mut context = self.contexts().pop().unwrap_or_else(|| Context::new(fonts));
        let laid = setting::set(&mut context, fonts, stack, key);
        self.contexts().push(context);
        laid
    }

    /// Drops the layouts nothing shows, as when memory is low.
    pub fn trim(&self) {
        self.cache().trim();
        self.contexts().clear();
    }

    fn cache(&self) -> MutexGuard<'_, Cache> {
        // A panic while the cache was held leaves it whole: each change to
        // it is made before the counts that follow it.
        self.shared.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn contexts(&self) -> MutexGuard<'_, Vec<Context>> {
        self.shared.contexts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The bytes the layouts it keeps count for, and those of the layouts
    /// nothing shows, which [`Shaper::trim`] drops.
    #[must_use]
    pub fn cached_bytes(&self) -> (usize, usize) {
        self.cache().held()
    }
}
