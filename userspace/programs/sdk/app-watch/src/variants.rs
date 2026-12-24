// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each preview is looked at in: the themes, languages and sizes that
//! show what the developer's own look hides.

use dukui_host::report::Variant;
use dukui_host::shown::{Allowed, LONG_WORDS, Shown};
use dukui_platform::{Scheme, Size};

/// The size of a small window, in points.
const SMALL: Size = Size { width: 400, height: 640 };

/// The nine variants, by the names their pictures' files have.
#[must_use]
pub fn variants() -> Vec<Variant> {
    let usual = Shown::default;
    let light = || Shown { scheme: Scheme::Light, ..usual() };
    let language = |tag: &str| Shown { language: tag.to_owned(), ..usual() };
    let german = Shown { region: "DE".into(), ..language("de-DE") };
    let arabic = Shown { region: "EG".into(), ..language("ar-EG") };
    let all = [
        ("dark", usual()),
        ("light", light()),
        ("high-contrast", Shown { scheme: Scheme::HighContrast, ..usual() }),
        ("german", german),
        ("long-words", language(LONG_WORDS)),
        ("arabic", arabic),
        ("text-200", Shown { text: 200, ..usual() }),
        ("small", Shown { size: Some(SMALL), ..usual() }),
        ("no-network", Shown { allowed: Allowed::NoNetwork, ..light() }),
    ];
    all.map(|(name, shown)| Variant { name: name.to_owned(), shown }).to_vec()
}
