// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a model's command changed, as `changed_keys` reports it (section
//! 18.2).

use crate::Keys;

/// The keys a model's commands touched, which a `changed_keys`
/// subscription hands a component's command, so a window updates only the
/// rows that changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed<K> {
    keys: Keys<K>,
    all: bool,
    own: bool,
    undo: bool,
}

impl<K> Changed<K> {
    /// The keys touched, once each, in the order touched; none when
    /// [`is_all`](Changed::is_all).
    #[must_use]
    pub fn keys(&self) -> Keys<K> {
        self.keys.clone()
    }

    /// Whether any key may have changed: `run` called `cx.touched_all()`,
    /// as a load that replaces every note does, or the model has not said
    /// that it reports the keys it touches and named none.
    #[must_use]
    pub fn is_all(&self) -> bool {
        self.all
    }

    /// Whether the change was this window's: its command, or its undo or
    /// redo.
    #[must_use]
    pub fn is_own(&self) -> bool {
        self.own
    }

    /// Whether the change was an undo or a redo step, so the window where
    /// the person pressed Ctrl+Z can select what came back.
    #[must_use]
    pub fn is_undo(&self) -> bool {
        self.undo
    }
}

impl<K> Changed<K> {
    /// A change of the keys `keys`.
    #[cfg_attr(not(test), expect(dead_code, reason = "the runtime reports changes from step 2b"))]
    pub(crate) fn touched(keys: Keys<K>, own: bool, undo: bool) -> Changed<K> {
        Changed { keys, all: false, own, undo }
    }

    /// A change that may have touched every key.
    #[cfg_attr(not(test), expect(dead_code, reason = "the runtime reports changes from step 2b"))]
    pub(crate) fn everything(own: bool, undo: bool) -> Changed<K> {
        Changed { keys: Keys::new(), all: true, own, undo }
    }
}

#[cfg(test)]
mod tests {
    use super::Changed;
    use crate::Keys;

    #[test]
    fn a_change_names_its_keys_or_all_of_them() {
        let some = Changed::touched(Keys::from([2_u64, 8]), true, true);
        assert_eq!(&some.keys()[..], [2, 8]);
        assert!(!some.is_all() && some.is_own() && some.is_undo());
        let all = Changed::<u64>::everything(false, false);
        assert!(all.is_all() && all.keys().is_empty());
        assert!(!all.is_own() && !all.is_undo());
    }
}
