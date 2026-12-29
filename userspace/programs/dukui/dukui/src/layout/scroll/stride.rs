// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How far a key scrolls (section 11.6 of the design): Page Up, Page Down
//! and Space a page, the arrows as far as the wheel, and Home and End to an
//! end. A key does so that no control and no shortcut took, and moves the
//! innermost scroll around the keyboard's place that can go on that way, or
//! else the largest of the window (`window_tree/scrolls.rs`).

use crate::widget::{Key, Named, notch};

/// How much of a view goes by with a page: what was at its end is still
/// there to read on from.
const PAGE: f64 = 0.9;

/// How far a key scrolls, and whether back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stride {
    /// As far as a notch of the wheel.
    Notch { back: bool },
    /// A page.
    Page { back: bool },
    /// To the end, or the start.
    End { back: bool },
}

impl Stride {
    /// What `key` asks for, with Shift held or not. While the keyboard is in
    /// a text field, `in_text`, the keys that move in a text or write are
    /// the field's, also where it has no use for them.
    pub(crate) fn of(key: &Key, shift: bool, in_text: bool) -> Option<Stride> {
        let Key::Named(named) = key else { return None };
        match named {
            Named::Space if !in_text => Some(Stride::Page { back: shift }),
            _ if shift => None,
            Named::PageUp => Some(Stride::Page { back: true }),
            Named::PageDown => Some(Stride::Page { back: false }),
            _ if in_text => None,
            Named::Up => Some(Stride::Notch { back: true }),
            Named::Down => Some(Stride::Notch { back: false }),
            Named::Home => Some(Stride::End { back: true }),
            Named::End => Some(Stride::End { back: false }),
            _ => None,
        }
    }

    /// Where it takes what is at `from`, of which `view` shows and which
    /// scrolls as far as `limit`.
    pub(super) fn to(self, from: f64, view: f64, limit: f64) -> f64 {
        let (by, back) = match self {
            Stride::Notch { back } => (notch(), back),
            Stride::Page { back } => (view * PAGE, back),
            Stride::End { back } => (limit, back),
        };
        (if back { from - by } else { from + by }).clamp(0.0, limit.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_keeps_the_keys_that_move_in_a_text_and_shift_turns_space_alone() {
        let of = |named, shift, in_text| Stride::of(&Key::Named(named), shift, in_text);
        let page = |back| Some(Stride::Page { back });
        assert_eq!(of(Named::Space, false, false), page(false));
        assert_eq!(of(Named::Space, true, false), page(true));
        assert_eq!(of(Named::PageDown, true, false), None, "it chooses in a list");
        for named in [Named::Space, Named::Up, Named::Down, Named::Home, Named::End] {
            assert!(of(named, false, false).is_some(), "{named:?}");
            assert_eq!(of(named, false, true), None, "{named:?}");
        }
        assert_eq!(of(Named::PageDown, false, true), page(false));
        assert_eq!(of(Named::PageUp, false, true), page(true));
        assert_eq!(of(Named::Left, false, false), None);
    }

    #[test]
    fn a_stride_ends_where_the_content_does() {
        let page = |back| Stride::Page { back };
        assert_eq!(page(false).to(0.0, 200.0, 1_000.0), 180.0);
        assert_eq!(page(false).to(900.0, 200.0, 1_000.0), 1_000.0);
        assert_eq!(page(true).to(100.0, 200.0, 1_000.0), 0.0);
        assert_eq!(Stride::Notch { back: false }.to(10.0, 200.0, 1_000.0), 10.0 + notch());
        assert_eq!(Stride::End { back: false }.to(10.0, 200.0, 1_000.0), 1_000.0);
        assert_eq!(Stride::End { back: true }.to(10.0, 200.0, 1_000.0), 0.0);
    }
}
