// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is in the index and what is left out (ADR 1230).

use std::path::Path;

use file_work::{is_in, is_plain, join, split};

/// The folder of a person's own programs, in their home.
const DEVELOPMENT: &str = "development";

/// The folders in it that programs fill and anybody can have made again.
const MADE: [&str; 3] = ["build", "node_modules", "target"];

/// Where drives that can be taken out, other computers and phones are.
/// Whether they are there changes from one hour to the next, and nothing
/// says what changed on them meanwhile.
const AWAY: [&str; 3] = ["/network", "/phones", "/volumes"];

/// Which folders are in the index, as the person wants it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// Whether there is an index.
    pub on: bool,
    /// The person's home.
    pub home: String,
    /// Other folders the person wants in it.
    pub also: Vec<String>,
    /// Those the person left out.
    pub without: Vec<String>,
    /// Whether what is inside files is in it, too.
    pub inside: bool,
    /// Whether files are read while a battery runs down.
    pub on_battery: bool,
}

/// How a folder is looked through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enters {
    /// All of it is in the index.
    All,
    /// The names in it are, and nothing of what is inside the files.
    Names,
    /// It is found by its own name, and nothing in it is.
    Not,
}

impl Rules {
    /// The folders that are looked through from the top: the home, and
    /// those others that are in none of these.
    #[must_use]
    pub fn tops(&self) -> Vec<String> {
        let mut also: Vec<&String> =
            self.also.iter().filter(|path| self.may_be_top(path)).collect();
        also.sort_by_key(|path| path.len());
        let mut tops = vec![self.home.clone()];
        for path in also {
            if !tops.iter().any(|top| is_in(path, top)) {
                tops.push(path.clone());
            }
        }
        tops
    }

    fn may_be_top(&self, path: &str) -> bool {
        is_plain(path)
            && path != "/"
            && !AWAY.iter().any(|away| is_in(path, away))
            // Home and all before it stays one.
            && !is_in(&self.home, path)
    }

    /// How the folder at `path` is looked through.
    #[must_use]
    pub fn enters(&self, path: &str) -> Enters {
        let tops = self.tops();
        let Some(top) = tops.iter().find(|top| is_in(path, top)) else { return Enters::Not };
        let mut enters = Enters::All;
        let mut folder = path;
        while folder != top.as_str() {
            let Some((above, name)) = split(folder) else { return Enters::Not };
            if self.leaves_out(above, name) {
                return Enters::Not;
            }
            // Of a folder that is kept in versions, the files at its top say
            // what it is. All others are found by name, and a search for
            // what is inside them is one for the program that edits them.
            if Path::new(above).join(".git").exists() {
                enters = Enters::Names;
            }
            folder = above;
        }
        enters
    }

    /// Whether nothing is found that is in the folder `name` of `above`.
    fn leaves_out(&self, above: &str, name: &str) -> bool {
        name.starts_with('.')
            // An app is one thing, whatever files it is made of.
            || above == join(&self.home, "applications")
            || MADE.contains(&name) && is_in(above, &join(&self.home, DEVELOPMENT))
            || self.without.contains(&join(above, name))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Enters, Rules};

    fn rules() -> Rules {
        Rules {
            home: "/users/dana".into(),
            without: vec!["/users/dana/old".into()],
            on: true,
            inside: true,
            ..Rules::default()
        }
    }

    #[test]
    fn what_is_hidden_made_or_an_app_is_left_out() {
        for (path, enters) in [
            ("/users/dana", Enters::All),
            ("/users/dana/documents/a", Enters::All),
            ("/users/dana/.config", Enters::Not),
            ("/users/dana/.config/a/b", Enters::Not),
            ("/users/dana/old", Enters::Not),
            ("/users/dana/old/a", Enters::Not),
            ("/users/dana/older", Enters::All),
            ("/users/dana/development/site/target", Enters::Not),
            ("/users/dana/documents/target", Enters::All),
            ("/users/dana/applications", Enters::All),
            ("/users/dana/applications/Fable", Enters::Not),
            ("/users/sam", Enters::Not),
            ("/users/dana2", Enters::Not),
        ] {
            assert_eq!(rules().enters(path), enters, "{path}");
        }
    }

    #[test]
    fn no_folder_is_looked_through_twice() {
        let also = |paths: &[&str]| Rules {
            also: paths.iter().map(|path| (*path).to_owned()).collect(),
            ..rules()
        };
        let tops = |paths: &[&str]| also(paths).tops()[1..].to_vec();
        assert_eq!(tops(&["/shared/a/b", "/shared/a", "/shared/ab"]), ["/shared/a", "/shared/ab"]);
        assert_eq!(tops(&["/users/dana/x", "/users", "/", "a", "/volumes/STICK"]), [""; 0]);
        assert_eq!(also(&["/shared/a"]).enters("/shared/a/b"), Enters::All);
    }

    #[test]
    fn below_the_top_of_a_folder_with_versions_only_names_count() {
        let home = std::env::temp_dir().join(format!("findd-rules-{}", std::process::id()));
        fs::create_dir_all(home.join("site/.git")).unwrap();
        let home = home.to_str().unwrap();
        let rules = Rules { home: home.into(), ..rules() };
        let enters = |path: &str| rules.enters(&format!("{home}/{path}"));
        assert_eq!([rules.enters(home), enters("site")], [Enters::All; 2]);
        assert_eq!([enters("site/src"), enters("site/src/deep")], [Enters::Names; 2]);
        assert_eq!(enters("site/.git"), Enters::Not);
        fs::remove_dir_all(home).unwrap();
    }
}
