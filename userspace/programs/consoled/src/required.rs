// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! prompt.toml(5), _/system/settings/console/prompt.toml_: whether a
//! password is typed only after the secure key (ADR 0846).
//!
//! ```toml
//! secure-key = "required"    # or "optional", as with no file
//! ```
//!
//! No program reads Ctrl+Alt+Delete (ADR 0708), so what shows after it
//! is consoled's own. With `required`, consoled's password prompt takes
//! no character until the key was pressed while it showed: a person who
//! always presses it first never types a password into a line that a
//! program drew to look like the prompt. consoled reads the file as it
//! starts and on SIGHUP (`service consoled reload`).

/// Where the setting is.
pub const SETTINGS: &str = "/system/settings/console/prompt.toml";

/// Whether prompt.toml(5)'s text says the secure key is required, and
/// what was wrong in it. A mistake leaves the key optional, as it is
/// with no file.
pub fn parse(text: &str) -> (bool, Vec<String>) {
    let table: toml::Table = match text.parse() {
        Ok(table) => table,
        Err(err) => return (false, vec![err.to_string().trim().replace('\n', " ")]),
    };
    let mut required = false;
    let mut problems = Vec::new();
    for (key, value) in &table {
        match (key.as_str(), value.as_str()) {
            ("secure-key", Some("required")) => required = true,
            ("secure-key", Some("optional")) => required = false,
            ("secure-key", _) => {
                problems.push("secure-key: not \"optional\" or \"required\"".to_owned());
            }
            (other, _) => problems.push(format!("{other}: no such key")),
        }
    }
    (required, problems)
}

/// Whether [`SETTINGS`] says the secure key is required, its mistakes
/// logged.
pub fn read() -> bool {
    let Ok(text) = std::fs::read_to_string(SETTINGS) else { return false };
    let (required, problems) = parse(&text);
    for problem in problems {
        eprintln!("consoled: {SETTINGS}: {problem}");
    }
    required
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_required_only_where_the_file_says_so() {
        assert_eq!(parse("secure-key = \"required\"\n"), (true, vec![]));
        assert_eq!(parse("# As it was.\nsecure-key = \"optional\"\n"), (false, vec![]));
        assert_eq!(parse(""), (false, vec![]));
    }

    #[test]
    fn a_mistake_is_said_and_leaves_the_key_optional() {
        let (required, problems) = parse("secure-key = true\n");
        assert_eq!((required, problems.len()), (false, 1));
        assert!(problems[0].starts_with("secure-key: "), "{problems:?}");
        let (required, problems) = parse("secure-key = \"always\"\nsecure_key = \"required\"\n");
        assert!(!required);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems.contains(&"secure_key: no such key".to_owned()), "{problems:?}");
        // What is no TOML at all is one problem, on one line.
        let (required, problems) = parse("secure-key = \n");
        assert!(!required);
        assert_eq!(problems.len(), 1);
        assert!(!problems[0].contains('\n'));
    }
}
