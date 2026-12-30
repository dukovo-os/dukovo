// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The licenses of what an app was built from, as its build wrote them:
//! an SPDX 2.3 document that lists each component, the text of each
//! license it names, and the notices that came with a component's source.
//!
//! A bundle holds them as `sbom.spdx` and `licenses/`, and the system as
//! `dukovo.spdx` in `/system/resources/licenses`. The build fails on a
//! component whose license it cannot find (`ob`'s `licenses.rs`), so
//! nothing is missing from the document; a component whose texts are
//! missing from the bundle shows what the document says of it.

use std::io;
use std::path::{Component, Path, PathBuf};

use crate::recording::kept::{own_lists, own_record};

/// Where the licenses of an app are.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Licenses {
    /// The SPDX document.
    document: PathBuf,
    /// The folder of the licenses' texts, `ID.txt` each.
    texts: PathBuf,
    /// The folder the document's paths are in.
    root: PathBuf,
}

/// A component an app was built from.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Part {
    pub(super) name: String,
    pub(super) version: Option<String>,
    /// Its license, as an SPDX expression.
    pub(super) license: String,
    /// The folder of the notices that came with it.
    notices: Option<String>,
}

own_record!(Part { name, version, license, notices });
own_lists!(Part);

impl Licenses {
    /// Those of the bundle in `folder`.
    pub(crate) fn of_bundle(folder: &Path) -> Licenses {
        Licenses {
            document: folder.join("sbom.spdx"),
            texts: folder.join("licenses/texts"),
            root: folder.to_owned(),
        }
    }

    /// The system's, for a program that is part of it.
    pub(crate) fn of_system() -> Licenses {
        let folder = Path::new("/system/resources/licenses");
        Licenses {
            document: folder.join("dukovo.spdx"),
            texts: folder.join("texts"),
            root: folder.to_owned(),
        }
    }

    /// Reads which components there are, the app itself first.
    pub(super) fn read(&self) -> io::Result<Vec<Part>> {
        Ok(parts(&std::fs::read_to_string(&self.document)?))
    }

    /// Reads all that is to be shown of `part`: its notices, and then the
    /// text of each license its expression names. Empty when the app came
    /// with neither.
    pub(super) fn text_of(&self, part: &Part) -> String {
        let mut files = Vec::new();
        if let Some(notices) = part.notices.as_ref().filter(|folder| is_inside(folder)) {
            let notices = std::fs::read_dir(self.root.join(notices));
            files.extend(notices.into_iter().flatten().flatten().map(|entry| entry.path()));
            files.sort();
        }
        files.extend(named(&part.license).map(|id| self.texts.join(format!("{id}.txt"))));
        let texts = files.iter().filter_map(|file| {
            let bytes = std::fs::read(file).ok()?;
            let title = file.file_stem()?.to_string_lossy().into_owned();
            let text = String::from_utf8_lossy(&bytes);
            Some(format!("{title}\n\n{}\n", text.trim_matches(['\r', '\n'])))
        });
        texts.collect::<Vec<_>>().join("\n\n")
    }
}

/// Whether `folder` leads nowhere but into the folder it is looked for in.
fn is_inside(folder: &str) -> bool {
    Path::new(folder).components().all(|part| matches!(part, Component::Normal(_)))
}

/// The licenses and exceptions `expression` names, each once.
fn named(expression: &str) -> impl Iterator<Item = &str> {
    let words = expression.split(|c: char| c.is_whitespace() || c == '(' || c == ')');
    let mut seen = Vec::new();
    words.filter(move |word| {
        let operator = ["", "AND", "OR", "WITH"].contains(&word.to_ascii_uppercase().as_str());
        // A file is named by it.
        let name = !operator && !word.contains('/') && !seen.contains(word);
        if name {
            seen.push(*word);
        }
        name
    })
}

/// The components `document` lists, in its order. Tags this does not know
/// are passed over, and so are texts of more than one line, whose lines
/// may look like tags.
fn parts(document: &str) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut lines = document.lines();
    while let Some(line) = lines.next() {
        let Some((tag, value)) = line.split_once(": ") else { continue };
        if value.starts_with("<text>") && !value.ends_with("</text>") {
            lines.by_ref().find(|line| line.trim_end().ends_with("</text>"));
            continue;
        }
        if tag == "PackageName" {
            parts.push(Part { name: value.to_owned(), ..Part::default() });
        }
        let Some(part) = parts.last_mut() else { continue };
        match tag {
            "PackageVersion" => part.version = Some(value.to_owned()),
            "PackageLicenseDeclared" => value.clone_into(&mut part.license),
            "PackageComment" => {
                let notices = value.strip_suffix(".</text>");
                let notices = notices.and_then(|text| text.rsplit_once("Notices: "));
                part.notices = notices.map(|(_, folder)| folder.to_owned());
            }
            _ => {}
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENT: &str = "\
SPDXVersion: SPDX-2.3
DocumentName: org.example.notes-1.2

PackageName: org.example.notes
SPDXID: SPDXRef-Package-bundle
PackageVersion: 1.2
PackageLicenseConcluded: NOASSERTION
PackageLicenseDeclared: MIT
PackageComment: <text>The bundle of Notes. Each component keeps its own license.</text>
Relationship: SPDXRef-DOCUMENT DESCRIBES SPDXRef-Package-bundle

PackageName: compiler_builtins
PackageDownloadLocation: NOASSERTION
PackageLicenseDeclared: MIT AND Apache-2.0 WITH LLVM-exception AND (MIT OR Apache-2.0)
PackageComment: <text>From crates.io. Notices: licenses/notices/compiler_builtins-0.1.</text>

LicenseID: LicenseRef-Notes
ExtractedText: <text>Terms that read
PackageName: like a component
end here.</text>
";

    #[test]
    fn a_document_lists_the_app_and_what_it_was_built_from() {
        let [app, builtins] = &parts(DOCUMENT)[..] else { panic!("two components") };
        assert_eq!((app.name.as_str(), app.version.as_deref()), ("org.example.notes", Some("1.2")));
        assert_eq!((app.license.as_str(), &app.notices), ("MIT", &None));
        assert_eq!((builtins.name.as_str(), &builtins.version), ("compiler_builtins", &None));
        assert_eq!(builtins.notices.as_deref(), Some("licenses/notices/compiler_builtins-0.1"));
        let ids: Vec<&str> = named(&builtins.license).collect();
        assert_eq!(ids, ["MIT", "Apache-2.0", "LLVM-exception"]);
    }

    #[test]
    fn no_license_leads_out_of_the_folder_of_the_texts() {
        assert_eq!(named("../../notes OR MIT").collect::<Vec<_>>(), ["MIT"]);
    }

    #[test]
    fn no_notices_are_read_from_outside_of_the_folder() {
        assert!(is_inside("licenses/notices/compiler_builtins-0.1"));
        for out in ["../notes", "licenses/../../notes", "/etc"] {
            assert!(!is_inside(out), "{out}");
        }
    }
}
