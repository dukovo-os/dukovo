// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a stroke that is drawn time and again, such as an icon's, was
//! expanded to.

use std::sync::{Arc, Mutex, PoisonError};

use kurbo::BezPath;

/// How many outlines of one stroke are kept: an icon is drawn in few sizes.
const KEPT: usize = 4;

/// What a stroke that is drawn time and again was expanded to, at each of
/// the tolerances it was last drawn with.
#[derive(Debug, Default)]
pub(crate) struct Expanded(Mutex<Vec<(f64, Arc<BezPath>)>>);

impl Expanded {
    /// The outline at `tolerance`, which `expand` makes if it is not kept.
    pub(crate) fn get(
        &self,
        tolerance: f64,
        expand: impl FnOnce(f64) -> Arc<BezPath>,
    ) -> Arc<BezPath> {
        // The lock holds nothing a panic could leave half changed.
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, outline)) = kept.iter().find(|(at, _)| *at == tolerance) {
            return Arc::clone(outline);
        }
        let outline = expand(tolerance);
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push((tolerance, Arc::clone(&outline)));
        outline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outline_is_expanded_once_for_each_of_the_last_tolerances() {
        let kept = Expanded::default();
        let made = std::cell::Cell::new(0);
        let get = |tolerance| {
            kept.get(tolerance, |_| {
                made.set(made.get() + 1);
                Arc::default()
            })
        };
        let first = get(1.0);
        assert!(Arc::ptr_eq(&first, &get(1.0)));
        assert_eq!(made.get(), 1);
        for tolerance in [2.0, 3.0, 4.0] {
            get(tolerance);
        }
        assert!(Arc::ptr_eq(&first, &get(1.0)));
        assert_eq!(made.get(), 4);
        // A fifth takes the place of the first.
        get(5.0);
        assert!(!Arc::ptr_eq(&first, &get(1.0)));
        assert_eq!(made.get(), 6);
    }
}
