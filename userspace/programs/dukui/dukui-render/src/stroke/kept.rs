// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The outlines of a stroke that is drawn over and over, as those of an
//! icon are in every row of a list. Finding the outline of a curve takes
//! many times what filling it does, so the last few are kept.

use std::sync::{Arc, Mutex, PoisonError};

use kurbo::BezPath;

use super::{StrokeStyle, stroke};

/// How many outlines are kept: one for each size that an app shows an icon
/// in at once, with some to spare while the person changes a size.
const KEPT: usize = 6;

/// The outlines of one path in one style, by how far each may stray from
/// the true one, the last one found at the end.
#[derive(Debug, Default)]
pub(crate) struct Outlines(Mutex<Vec<(f64, Arc<BezPath>)>>);

impl Outlines {
    /// What [`stroke`] gives for `path` in `style`, which are the same at
    /// every call, with `tolerance`.
    pub(crate) fn within(
        &self,
        tolerance: f64,
        path: impl FnOnce() -> BezPath,
        style: &StrokeStyle,
    ) -> Arc<BezPath> {
        // A panic leaves the list whole: it changes once an outline is made.
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let same = |(at, _): &&(f64, Arc<BezPath>)| at.to_bits() == tolerance.to_bits();
        if let Some((_, outline)) = kept.iter().find(same) {
            return Arc::clone(outline);
        }
        let outline = Arc::new(stroke(&path(), style, tolerance));
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push((tolerance, Arc::clone(&outline)));
        outline
    }
}
