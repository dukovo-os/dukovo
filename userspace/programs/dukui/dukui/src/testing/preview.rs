// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the test beside each `#[dukui::preview]` does (ADR 1247): it opens
//! the preview as [`TestApp`] opens an app, waits until it rests or only
//! waits for something itself, and compares it with its golden pictures if
//! it keeps any.
//!
//! With the feature `preview` and the variable `DUKUI_PREVIEW` set, the same
//! test says what the preview is, runs it alive, or shows it in the variants
//! it is asked for (`crate::preview`).

use std::path::PathBuf;

use dukui_render::golden::Golden;

use super::{TestApp, Variants};
use crate::{App, Component};

/// What a function marked `#[dukui::preview]` returns: an [`App`], or the
/// component it shows, in a window of its own.
pub trait Preview {
    /// The app that shows it.
    #[doc(hidden)]
    fn into_app(self) -> App;
}

impl Preview for App {
    fn into_app(self) -> App {
        self
    }
}

impl<C: Component> Preview for C {
    fn into_app(self) -> App {
        TestApp::showing_as_app(self)
    }
}

/// What the attribute says of a preview, and where it is.
#[derive(Clone, Copy, Debug)]
pub struct Previewed {
    /// Its name as a person reads it.
    pub name: &'static str,
    /// The module of its test, which its function names.
    pub module: &'static str,
    /// Its file, as the compiler names it.
    pub file: &'static str,
    /// Its line there.
    pub line: u32,
    /// Its pictures are kept.
    pub golden: bool,
    /// The looks they are kept in.
    pub variants: Variants,
}

impl Previewed {
    /// The name of its test among those of its program, without the
    /// program's own name.
    #[cfg(feature = "preview")]
    pub(crate) fn test(&self) -> String {
        let below = self.module.split_once("::").map_or(self.module, |(_, below)| below);
        format!("{below}::dukui_preview")
    }

    /// What the files of its pictures are named with: `editor-long_titles`.
    pub(crate) fn stem(&self) -> String {
        let below = self.module.split_once("::").map_or(self.module, |(_, below)| below);
        below.replace("::", "-")
    }
}

/// Runs the test of the preview `what`, which `make` makes.
///
/// # Panics
///
/// When the preview does not open, never rests, or looks otherwise than its
/// golden pictures.
pub fn run_preview<P: Preview>(what: &Previewed, make: fn() -> P) {
    #[cfg(feature = "preview")]
    if crate::preview::asked(what, &|| make().into_app()) {
        return;
    }
    let mut app = TestApp::new(make().into_app());
    // It may show how the app waits for something that never comes.
    app.idle = Some(0);
    app.settle();
    if what.golden {
        let mut golden = Golden::new(picture_folder(), super::pictures::kept_folder());
        app.take(&mut golden, &what.stem(), what.variants, None);
        golden.finish();
    }
}

/// The folder of the previews' golden pictures: `tests/pictures/` beside the
/// project's `Cargo.toml`.
fn picture_folder() -> PathBuf {
    super::pictures::crate_folder().join("tests/pictures")
}

/// The test of a preview, which [`preview`](macro@crate::preview) puts beside
/// its function.
#[doc(hidden)]
#[macro_export]
macro_rules! __preview_test {
    ($function:ident $name:literal $golden:literal $variants:expr) => {
        #[cfg(test)]
        #[doc(hidden)]
        mod $function {
            #[allow(unused_imports)]
            use super::*;

            #[test]
            fn dukui_preview() {
                #[allow(unused_imports)]
                use $crate::testing::Variants;

                let what = $crate::testing::Previewed {
                    name: $name,
                    module: ::core::module_path!(),
                    file: ::core::file!(),
                    line: ::core::line!(),
                    golden: $golden,
                    variants: $variants,
                };
                $crate::testing::run_preview(&what, super::$function);
            }
        }
    };
}
