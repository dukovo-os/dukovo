// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which folders can be in the index, for findd(8), which keeps it, and for
//! who asks a person for one.

use file_work::{is_in, is_plain};

/// Where drives that can be taken out, other computers and phones are.
/// Whether they are there changes from one hour to the next, and nothing
/// says what changed on them meanwhile.
const AWAY: [&str; 3] = ["/network", "/phones", "/volumes"];

/// Whether what is at `path` can be gone at any time, and is walked through
/// for each search instead.
#[must_use]
pub fn is_away(path: &str) -> bool {
    AWAY.iter().any(|away| is_in(path, away))
}

/// Whether the folder at `path` can be in the index beside the home of the
/// person, `home`, which always is.
#[must_use]
pub fn can_be_added(path: &str, home: &str) -> bool {
    // Home and all before it stays one.
    is_plain(path) && path != "/" && !is_away(path) && !is_in(home, path)
}

#[cfg(test)]
mod tests {
    use super::{can_be_added, is_away};

    #[test]
    fn what_can_be_gone_and_what_home_is_in_is_not_added() {
        for (path, can) in [
            ("/shared/plans", true),
            ("/volumes2", true),
            ("/volumes/STICK/plans", false),
            ("/users/dana", false),
            ("/users", false),
            ("/", false),
            ("plans", false),
        ] {
            assert_eq!(can_be_added(path, "/users/dana"), can, "{path}");
        }
        assert!(is_away("/phones/pixel") && !is_away("/shared"));
    }
}
