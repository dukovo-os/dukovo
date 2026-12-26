// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The examples of the reference: the parts of the files of
//! `dukui-examples`, in its folder `src/reference`, between `ANCHOR: button` and `ANCHOR_END: button`,
//! each named after the item whose page shows it. An item without one of
//! its own is shown in the first that uses its name.

use std::collections::BTreeSet;
use std::path::Path;

use super::super::{apps, picture_of};
use crate::site::include;
use crate::{Context, Ctx, Result};

/// A part of an example file.
#[derive(Clone, Debug, PartialEq)]
pub struct Example {
    /// The file, from the top of the tree.
    pub file: String,
    pub text: String,
    /// The function that draws it.
    pub picture: Option<String>,
}

/// Every example, by its name.
pub struct Examples(Vec<(String, Example)>);

impl Examples {
    pub fn read(ctx: &Ctx) -> Result<Examples> {
        let mut found = Vec::new();
        collect(&ctx.root, &Path::new(apps::EXAMPLES).join("src/reference"), &mut found)?;
        Ok(Examples(found))
    }

    /// The example of an item, by the names it may have.
    pub fn of(&self, keys: &[String]) -> Option<Example> {
        let own = keys.iter().find_map(|key| self.0.iter().find(|(name, _)| name == key));
        let name = keys.last()?;
        let uses = |(_, example): &&(String, Example)| {
            let mut words = example.text.split(|c: char| !c.is_alphanumeric() && c != '_');
            words.any(|word| word == name)
        };
        // The shortest says the least about something else.
        let in_another =
            || self.0.iter().filter(uses).min_by_key(|(_, example)| example.text.len());
        own.or_else(in_another).map(|(_, example)| example.clone())
    }

    /// The examples named after nothing that has a page.
    pub fn unused(&self, keys: &BTreeSet<String>) -> Vec<String> {
        self.0
            .iter()
            .filter(|(name, _)| !keys.contains(name))
            .map(|(name, example)| {
                format!("{} has an example of {name}, which is not public", example.file)
            })
            .collect()
    }
}

fn collect(root: &Path, folder: &Path, found: &mut Vec<(String, Example)>) -> Result<()> {
    let reading = || format!("reading {}", folder.display());
    let mut entries: Vec<_> = std::fs::read_dir(root.join(folder))
        .context(reading)?
        .map(|entry| entry.map(|entry| entry.file_name()).context(reading))
        .collect::<Result<_>>()?;
    entries.sort();
    for name in entries {
        let path = folder.join(name);
        if root.join(&path).is_dir() {
            collect(root, &path, found)?;
            continue;
        }
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(root.join(&path)).context(reading)?;
        found.extend(parts(&path.to_string_lossy(), &text));
    }
    Ok(())
}

/// The named parts of one file.
fn parts(file: &str, text: &str) -> Vec<(String, Example)> {
    text.lines()
        .filter_map(|line| include::anchor(line, "ANCHOR:"))
        .filter_map(|name| {
            let example = Example {
                file: file.to_string(),
                text: include::part(text, name)?,
                picture: picture_of(text, name),
            };
            Some((name.to_string(), example))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_without_an_example_is_shown_where_it_is_used() {
        let text = "// ANCHOR: button\nrow![button(A)].gap(Gap::Wide);\n// ANCHOR_END: button\n\
                    // ANCHOR: list\nlist(rows).gap(Gap::Wide).more();\n// ANCHOR_END: list\n\
                    #[dukui::preview]\nfn button_picture() {}\n";
        let examples = Examples(parts("a.rs", text));
        let button = examples.of(&["button".into()]).unwrap();
        assert_eq!(button.picture.as_deref(), Some("button_picture"));
        assert_eq!(examples.of(&["layout-Gap".into(), "Gap".into()]), Some(button));
        assert_eq!(examples.of(&["Grid".into()]), None);
        assert_eq!(examples.unused(&BTreeSet::from(["button".into()])).len(), 1);
    }
}
