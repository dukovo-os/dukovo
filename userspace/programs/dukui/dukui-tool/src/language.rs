// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The nine languages `dukui new --lang` names (section 26.4 of the
//! design), and when each one's template arrives.

/// Each language other than Rust, as `--lang` spells it, and when its
/// project template comes: the phase of the language's projection, or what
/// it waits for.
const ARRIVES: &[(&str, &str)] = &[
    ("c", "Phase 24"),
    ("cpp", "Phase 24"),
    ("zig", "when Zig is ported"),
    ("go", "Phase 24"),
    ("python", "Phase 24"),
    ("swift", "when Swift is ported"),
    ("csharp", "when .NET is ported"),
    ("typescript", "when a JavaScript runtime is built for Radix"),
];

/// What `dukui new` prints for `--lang language` when it writes nothing:
/// `None` for Rust, whose template exists.
pub fn arrival(language: &str) -> Result<Option<String>, String> {
    if language == "rust" {
        return Ok(None);
    }
    match ARRIVES.iter().find(|(name, _)| *name == language) {
        Some((_, when)) => Ok(Some(format!(
            "the {language} template arrives {when}; only `--lang rust` writes a project today"
        ))),
        None => Err(format!(
            "`{language}` is not one of the nine languages: rust, c, cpp, zig, go, python, swift, \
             csharp and typescript"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_has_a_template_and_each_other_language_names_when_it_comes() {
        assert_eq!(arrival("rust"), Ok(None));
        for (name, _) in ARRIVES {
            let said = arrival(name).unwrap().unwrap();
            assert!(said.contains(name) && said.contains("arrives"), "{said}");
        }
        assert!(arrival("python").unwrap().unwrap().contains("Phase 24"));
        assert!(arrival("swift").unwrap().unwrap().contains("when Swift is ported"));
    }

    #[test]
    fn a_word_that_is_no_language_is_refused_with_the_nine() {
        let said = arrival("cobol").unwrap_err();
        assert!(said.contains("cobol") && said.contains("typescript"));
        assert!(arrival("Rust").is_err());
    }
}
