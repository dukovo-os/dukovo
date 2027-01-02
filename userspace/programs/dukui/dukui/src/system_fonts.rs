// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fonts an app can set text in, as `system::fonts()` lists them
//! (sections 12 and 20.4 of the design): the system's own and those the
//! app added to its fonts. The list holds no font that the person
//! installed, whose set tells one computer from another, and says that
//! there may be more until the person lets the app list them
//! (`PermissionKind::Fonts`). Where a family is missing, look for its
//! faces in the system's font index (dukovo-font-index(5)).

use std::cell::RefCell;

use dukui_text::Shaper;

use crate::{FontFamily, PermissionKind, PermissionState};

thread_local! {
    /// The fonts of the app on this thread, the UI thread.
    static SHAPER: RefCell<Option<Shaper>> = const { RefCell::new(None) };
}

/// Records the fonts that the app on this thread sets text in.
pub(crate) fn hold(shaper: &Shaper) {
    SHAPER.set(Some(shaper.clone()));
}

/// One family of fonts that the app can set text in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemFont {
    family: FontFamily,
    scripts: Vec<[u8; 4]>,
    faces: Vec<(u16, bool)>,
}

impl SystemFont {
    /// Its name, as a `font_field` holds it and a document writes it.
    #[must_use]
    pub fn family(&self) -> &FontFamily {
        &self.family
    }

    /// The scripts its letters write, as ISO 15924 tags such as `Latn`.
    #[must_use]
    pub fn scripts(&self) -> &[[u8; 4]] {
        &self.scripts
    }

    /// The faces it has, each a weight as CSS counts them (400 is regular,
    /// 700 bold) and whether its letters are italic or oblique, the
    /// lightest first and the upright before the slanted.
    #[must_use]
    pub fn faces(&self) -> &[(u16, bool)] {
        &self.faces
    }
}

/// What `system::fonts()` gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemFonts {
    fonts: Vec<SystemFont>,
    may_be_more: bool,
}

impl SystemFonts {
    /// The families, in the order of their names.
    #[must_use]
    pub fn families(&self) -> &[SystemFont] {
        &self.fonts
    }

    /// Whether the person may have installed fonts that the list leaves
    /// out, so that a menu of fonts can say so and offer to ask for them.
    #[must_use]
    pub fn may_be_more(&self) -> bool {
        self.may_be_more
    }
}

/// The fonts the app can set text in, for a menu of fonts of its own. A
/// `font_field` shows the same families. A font that the person installed
/// still works where text names it exactly.
#[must_use]
pub fn fonts() -> SystemFonts {
    let listed = SHAPER.with_borrow(|shaper| shaper.as_ref().map(Shaper::families));
    let mut fonts: Vec<SystemFont> = listed
        .unwrap_or_default()
        .into_iter()
        .map(|family| SystemFont {
            family: FontFamily::new(&*family.name),
            scripts: family.scripts,
            faces: family.faces,
        })
        .collect();
    fonts.sort_by(|one, other| one.family.name().cmp(other.family.name()));
    let granted = matches!(
        crate::permission::current(PermissionKind::Fonts),
        PermissionState::Granted | PermissionState::GrantedOnce
    );
    SystemFonts { fonts, may_be_more: !granted }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    #[test]
    fn the_list_has_the_fonts_of_the_app_and_says_there_may_be_more_without_a_grant() {
        hold(&Shaper::new(dukui_text::Fonts::for_tests()));
        let listed = fonts();
        let mono = listed
            .families()
            .iter()
            .find(|font| font.family() == &FontFamily::mono())
            .expect("the tests' fonts have the monospaced one");
        assert!(mono.scripts().contains(b"Latn"));
        assert_eq!(mono.faces(), [(400, false)]);
        assert!(listed.may_be_more());
        crate::permission::hold(PermissionKind::Fonts, PermissionState::Denied);
        assert!(fonts().may_be_more());
        crate::permission::hold(PermissionKind::Fonts, PermissionState::Granted);
        assert!(!fonts().may_be_more());
        crate::permission::hold(PermissionKind::Fonts, PermissionState::default());
    }
}
