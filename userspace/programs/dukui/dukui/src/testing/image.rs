// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of what an app draws apart from its windows: a view that
//! `render::picture` draws, or a page of what it prints (section 23.3 of the
//! design).

use dukui_render::golden::Picture;
use dukui_render::kept;

use super::pictures::golden;
use crate::image::Image;

/// Compares `image` with `tests/golden/<name>.png`, as
/// [`TestApp::snapshot`](super::TestApp::snapshot) compares a window.
///
/// ```no_run
/// use dukui::prelude::*;
/// use dukui::render::{self, PictureOptions};
/// use dukui::testing;
///
/// let options = PictureOptions::new(Size::new(320.0, 200.0)).scheme(Scheme::Light);
/// let chart = render::picture(|| text(Text::data("chart")).into_element(), options);
/// testing::snapshot_image("exported-chart", &chart);
/// ```
///
/// # Panics
///
/// When `image` has other pixels than the file, naming both; `DUKUI_BLESS=1`
/// writes the file instead.
pub fn snapshot_image(name: &str, image: &Image) {
    let mut golden = golden(kept::Kind::Golden);
    // The image is drawn already, so there is nothing to draw on threads.
    golden.check_with(name, &[], |_, _| Picture {
        width: image.width(),
        height: image.height(),
        data: image.drawn_pixels().to_vec(),
    });
    golden.finish();
}
