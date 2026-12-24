// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sizes that are found by measuring, such as from how many pixels a frame
//! is drawn by several threads. They are constants, and a measuring build
//! takes others from `DUKUI_TUNE=NAME=VALUE,..`, so that a sweep over them
//! (`dukui-speed sweep`, ADR 1050) finds the best for a machine without
//! building the app again.

/// The size called `name`, which is `chosen`.
#[cfg(not(feature = "measure"))]
#[must_use]
#[inline]
pub const fn tuned(_name: &str, chosen: u64) -> u64 {
    chosen
}

/// The size called `name`: what `DUKUI_TUNE` sets it to, else `chosen`.
#[cfg(feature = "measure")]
#[must_use]
pub fn tuned(name: &str, chosen: u64) -> u64 {
    static TOLD: std::sync::OnceLock<Vec<(String, u64)>> = std::sync::OnceLock::new();
    let told = TOLD.get_or_init(|| {
        let words = std::env::var("DUKUI_TUNE").unwrap_or_default();
        sizes(&words).collect()
    });
    told.iter().find(|(told, _)| told == name).map_or(chosen, |(_, size)| *size)
}

/// The sizes in `words`, each `NAME=VALUE` with a comma between two.
/// Anything else among them sets nothing.
#[cfg(feature = "measure")]
fn sizes(words: &str) -> impl Iterator<Item = (String, u64)> {
    words.split(',').filter_map(|word| {
        let (name, size) = word.split_once('=')?;
        Some((name.to_owned(), size.parse().ok()?))
    })
}

#[cfg(all(test, feature = "measure"))]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_names_with_numbers() {
        let sizes: Vec<_> = sizes("alone=2,threads=x,,glyphs=16").collect();
        assert_eq!(sizes, [("alone".to_owned(), 2), ("glyphs".to_owned(), 16)]);
    }

    #[test]
    fn a_size_nobody_sets_is_the_one_chosen() {
        assert_eq!(tuned("no such size", 7), 7);
    }
}
