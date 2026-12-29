// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Colors and gradients (section 15.6), the theme's tokens, the colors from
//! the person's data (section 15.3) and those of an app's own, and an
//! element's outline, ground, border, shadow, scheme and control size (section 15).
//! Motion comes with a later PR.

mod colors;
mod data;
mod outline;

use dukui_tokens::Resolved;

pub use colors::{ByScheme, ColorFile};
pub use data::DataColor;
pub use dukui_platform::Scheme;
pub use dukui_render::color::{Color, ColorError, ColorSpace};
pub use dukui_render::gradient::Gradient;
pub use dukui_tokens::{NamedColor, Token};
pub use outline::{Border, ControlSize, Corner, Elevation, Ground, Outline};

pub(crate) use outline::token_size;

/// The built-in theme's tokens in `scheme`.
pub(crate) fn built_in(scheme: Scheme) -> &'static Resolved {
    match scheme {
        Scheme::Dark => Resolved::built_in(),
        Scheme::Light => Resolved::built_in_light(),
        Scheme::HighContrast => Resolved::built_in_high_contrast(),
    }
}
