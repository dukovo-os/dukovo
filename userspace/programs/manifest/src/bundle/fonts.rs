// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `entries.fonts` of a manifest (manifest.json(5), ADR 1313): that a
//! bundle brings fonts, which every program sets text in.
//!
//! Every program reads what such a bundle brings, so it brings nothing
//! else: a manifest with `entries.fonts` that names a program, asks for a
//! permission or offers something is refused, with the field to take out.
//! What the folder may hold is the `dkv` crate's to check, which has the
//! files.

use super::*;

/// The fonts a bundle brings for every program.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Fonts {
    /// The folder of the bundle that holds them, with their index.
    pub folder: BundlePath,
}

impl Manifest {
    /// The folder of the fonts that the bundle brings for every program, if
    /// it brings any.
    #[must_use]
    pub fn fonts(&self) -> Option<&str> {
        let fonts = self.entries.as_ref()?.fonts.as_ref()?;
        Some(&fonts.folder.0)
    }

    /// Whatever stands beside `entries.fonts` that a bundle of fonts has no
    /// use for.
    pub(super) fn fonts_problems(&self, fail: &mut impl FnMut(&[Step<'_>], String)) {
        use Step::Key;
        let Some(entries) = &self.entries else { return };
        if entries.fonts.is_none() {
            return;
        }
        let more: [(&[Step<'_>], bool); 19] = [
            (&[Key("programs")], !self.programs.is_empty()),
            (&[Key("commands")], !self.commands.is_empty()),
            (&[Key("services")], !self.services.is_empty()),
            (&[Key("permissions")], self.permissions.iter().next().is_some()),
            (&[Key("data")], self.data != Data::default()),
            (&[Key("provides")], !self.provides.is_empty()),
            (&[Key("uses")], !self.uses.is_empty()),
            (&[Key("actions")], self.actions.is_some()),
            (&[Key("add_ons")], self.add_ons.is_some()),
            // Two lines of one bundle would bring the same fonts twice.
            (&[Key("line")], self.line.is_some()),
            (&[Key("entries"), Key("launchers")], !entries.launchers.is_empty()),
            (&[Key("entries"), Key("opens")], !entries.opens.is_empty()),
            (&[Key("entries"), Key("types")], !entries.types.is_empty()),
            (&[Key("entries"), Key("settings")], !entries.settings.is_empty()),
            (&[Key("entries"), Key("file_actions")], !entries.file_actions.is_empty()),
            (&[Key("entries"), Key("start")], entries.start.is_some()),
            (&[Key("entries"), Key("search")], entries.search.is_some()),
            (&[Key("entries"), Key("notices")], !entries.notices.is_empty()),
            (&[Key("entries"), Key("shortcuts")], !entries.shortcuts.is_empty()),
        ];
        for (path, _) in more.iter().filter(|(_, there)| *there) {
            let Some(Key(name)) = path.last() else { continue };
            fail(
                path,
                format!(
                    "a bundle that brings fonts brings nothing else, as every program reads it: \
                     take {name} out, or put it in a bundle of its own"
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests;
