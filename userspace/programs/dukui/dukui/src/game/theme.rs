// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The theme and the fonts of a game's view, as its loop has them on the
//! render thread: `frame.theme()`, and the text a loop draws.
//!
//! A window's environment stays on the UI thread. Each time the window
//! paints the view it makes these plain values of it, for the region the view
//! is in, and the loop takes them with its next frame. So a loop that rests
//! draws again when the person turns to the light scheme.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use dukui_text::{Options, Shaper, TextStyle};

use crate::Text;
use crate::controls::look::text_options;
use crate::i18n::render_thread::Words;
use crate::style::{Color, Scheme, Token};
use crate::widget::TextLayout;
use crate::window_tree::env::{Direction, Env, Inherited};
use crate::window_tree::paint;

/// The theme around a game's view, as a loop reads it from a frame
/// ([`RenderFrame::theme`](super::RenderFrame::theme)): the same values the
/// controls beside the view are drawn with.
///
/// A field of play has colors of its own. What a game writes and marks over
/// it takes the theme's, so that they read in the person's scheme.
///
/// It is a backdrop's key where the backdrop is drawn in the theme's colors,
/// alone or beside the game's own: `painter.backdrop((level, &theme), ..)`.
#[derive(Clone)]
pub struct GameTheme {
    /// The colors of the tokens, in the order of [`Token::ALL`].
    colors: Arc<[Color]>,
    scheme: Scheme,
    reduce_motion: bool,
    shaper: Shaper,
    /// How its text is set: the way it runs, and its language.
    text: Arc<Options>,
    /// The person's languages and the app's messages.
    words: Arc<Words>,
}

impl std::fmt::Debug for GameTheme {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GameTheme")
            .field("scheme", &self.scheme)
            .field("reduce_motion", &self.reduce_motion)
            .field("text", &self.text)
            .finish_non_exhaustive()
    }
}

/// The shaper is the app's one, so it tells no two apart.
impl PartialEq for GameTheme {
    fn eq(&self, other: &GameTheme) -> bool {
        self.colors == other.colors
            && self.scheme == other.scheme
            && self.reduce_motion == other.reduce_motion
            && self.text == other.text
            && self.words == other.words
    }
}

/// Two themes that are equal hash alike; how text is set and what it says are
/// left out.
impl Hash for GameTheme {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.colors.hash(state);
        self.scheme.hash(state);
        self.reduce_motion.hash(state);
    }
}

impl GameTheme {
    /// That of a view in the region `around` of a window with `env`.
    pub(crate) fn of(env: &Env, around: Inherited<'_>) -> GameTheme {
        GameTheme {
            colors: Token::ALL.map(|token| paint::color(around.tokens.color(token))).into(),
            scheme: around.scheme,
            reduce_motion: env.reduce_motion,
            shaper: env.shaper.clone(),
            text: Arc::new(text_options(env, around.direction, &Options::default())),
            words: Arc::new(Words::of_windows()),
        }
    }

    /// That of a view in a window of the tests, in `look`.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn for_tests(look: &dukui_platform::Look) -> GameTheme {
        use crate::window_tree::env::Shared;
        let env = crate::host::look::env(look, 1.0, &mut Shared::for_tests());
        GameTheme::of(&env, Inherited::root(&env))
    }

    /// It, with text that runs in `direction` around the view.
    #[cfg(feature = "testing")]
    pub(crate) fn running(mut self, direction: Direction) -> GameTheme {
        Arc::make_mut(&mut self.text).direction = direction;
        self
    }

    /// The color of `token`: `theme.color(Token::Text)` for words on the
    /// window's own ground.
    #[must_use]
    pub fn color(&self, token: Token) -> Color {
        let place = Token::ALL.iter().position(|one| *one == token);
        place.map_or(Color::rgb8(0, 0, 0), |place| self.colors[place])
    }

    /// The scheme the view shows in.
    #[must_use]
    pub fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// Whether the view shows in high contrast, where a game gives what
    /// matters an outline, or a plain ground.
    #[must_use]
    pub fn high_contrast(&self) -> bool {
        self.scheme == Scheme::HighContrast
    }

    /// Whether the person reduces motion. A game still moves what is played.
    /// It leaves out what only decorates: shakes of the view, flashes,
    /// grounds that drift.
    #[must_use]
    pub fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    /// Whether the text around the view runs from right to left.
    #[must_use]
    pub fn right_to_left(&self) -> bool {
        self.text.direction == Direction::RightToLeft
    }

    /// What `text` says in the person's language.
    pub(super) fn words(&self, text: &Text) -> String {
        self.words.of(text)
    }

    /// `text` in `style`, wrapped at `width` when there is one, for `scale`
    /// device pixels a logical pixel.
    pub(super) fn layout_text(
        &self,
        text: &str,
        style: &TextStyle,
        width: Option<f64>,
        scale: f64,
    ) -> TextLayout {
        TextLayout::new(&self.shaper, &self.text, scale, (text, style, width))
    }
}

#[cfg(test)]
mod tests {
    use std::hash::BuildHasher;

    use dukui_platform::Look;

    use super::*;

    #[test]
    fn a_ground_in_the_theme_s_colors_is_drawn_again_when_they_change() {
        let hashes = std::hash::RandomState::new();
        let theme = |scheme| GameTheme::for_tests(&Look { scheme, ..Look::default() });
        let dark = hashes.hash_one(theme(Scheme::Dark));
        assert_eq!(dark, hashes.hash_one(theme(Scheme::Dark)));
        assert_ne!(dark, hashes.hash_one(theme(Scheme::Light)));
    }
}
