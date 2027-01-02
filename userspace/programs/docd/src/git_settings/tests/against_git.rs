// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd reads of git's settings, held against what the git of this
//! computer reads of the same files.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::files::{Files, Setting, Values, plain};
use super::super::format::{Value, parse};
use super::{Dice, Home};

/// A home and a repository in it, by which git judges the conditions.
struct Against {
    home: Home,
    repository: PathBuf,
}

/// How a file, or a set of them, came out. Where both read it, both read the
/// same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Came {
    Same,
    /// git reads it and this does not.
    RefusedAlone,
    /// As [`Came::RefusedAlone`], for a value in which releases of git
    /// differ.
    Unsure,
    RefusedByBoth,
}

impl Against {
    fn new() -> Against {
        let home = Home::new();
        let repository = home.0.join("work");
        let made = Command::new("git").args(["init", "-q"]).arg(&repository).status().unwrap();
        assert!(made.success());
        fs::write(repository.join(".git/config"), "").unwrap();
        Against { home, repository }
    }

    /// The condition that holds in the repository.
    fn holding(&self) -> String {
        format!("gitdir:{}/", self.repository.display())
    }

    /// What `git config` with `rest` prints for a person whose home is
    /// `home`, if it does not fail.
    fn git(&self, home: &Path, rest: &[&OsStr]) -> Option<Vec<u8>> {
        let output = Command::new("git")
            .arg("config")
            .args(rest)
            .current_dir(&self.repository)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        output.status.success().then_some(output.stdout)
    }

    /// Holds every key and value of one file against git's list.
    fn parse(&self, text: &[u8]) -> Came {
        self.home.write("one", text);
        let file = self.home.0.join("one");
        let list = ["--no-includes", "--list", "-z", "--file"].map(OsStr::new);
        // git reads the person's settings too, which are to say nothing here.
        let git = self.git(&self.repository, &[&list[..], &[file.as_os_str()]].concat());
        let (mut listed, mut is_unsure) = (Vec::new(), false);
        let parsed = parse(text, &mut |key, value| {
            listed.extend(key);
            match value {
                Value::Bare => {}
                Value::Text(text) => listed.extend([b"\n", &text[..]].concat()),
                Value::Unsure => is_unsure = true,
            }
            listed.push(0);
        });
        let shown = String::from_utf8_lossy(text);
        match (git, parsed) {
            (Some(_), Ok(())) if is_unsure => Came::Unsure,
            (Some(git), Ok(())) => {
                let told = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
                assert_eq!(told(&listed), told(&git), "{shown:?}");
                assert_eq!(listed, git, "{shown:?}");
                Came::Same
            }
            (Some(_), Err(_)) => Came::RefusedAlone,
            (None, Err(_)) => Came::RefusedByBoth,
            (None, Ok(())) => panic!("git refuses {shown:?}"),
        }
    }

    /// Writes the files, and holds the value of each key that is told of in
    /// the repository against git's.
    fn values(&self, files: &[(&str, &[u8])]) -> Came {
        for name in [".gitconfig", ".config/git/config", "a.inc", "b.inc"] {
            let _ = fs::remove_file(self.home.0.join(name));
        }
        for (name, text) in files {
            self.home.write(name, text);
        }
        let git = self.git(&self.home.0, &["--includes", "--list", "-z"].map(OsStr::new));
        let ours = Files::new(&self.home.0, &plain).values(Some(self.holding().as_bytes()));
        let has_unsure = || {
            files.iter().any(|(_, text)| {
                let mut is_unsure = false;
                let _ = parse(text, &mut |_, value| is_unsure |= value == Value::Unsure);
                is_unsure
            })
        };
        match (git, ours) {
            (Some(git), Ok((ours, _))) if ours == listed(&git) => Came::Same,
            (Some(_), _) if has_unsure() => Came::Unsure,
            (Some(git), Ok((ours, _))) => {
                panic!("{ours:?} is not {:?} in {files:?}", listed(&git))
            }
            (Some(_), Err(_)) => Came::RefusedAlone,
            (None, Err(_)) => Came::RefusedByBoth,
            (None, Ok(_)) => panic!("git refuses {files:?}"),
        }
    }
}

/// The values in what `git config --list -z` prints.
fn listed(list: &[u8]) -> Values {
    let mut values = Values::default();
    for entry in list.split(|byte| *byte == 0) {
        let at = entry.iter().position(|byte| *byte == b'\n');
        let key = Setting::of(&entry[..at.unwrap_or(entry.len())]);
        let value = at.map_or(Value::Bare, |at| Value::Text(entry[at + 1..].into()));
        key.into_iter().for_each(|key| values.set(key, value.clone()));
    }
    values
}

#[test]
fn chosen_files_read_as_git_reads_them_or_not_at_all() {
    let git = Against::new();
    let chosen: &[&[u8]] = &[
        b"",
        b"\n\n",
        b"# only\n; comments\n",
        b"[user]\n\tname = Ada Lovelace\n\temail = ada@example.org\n",
        b"[User]\nNaMe=Ada\n",
        b"[user] name = Ada\n",
        b"[user]\r\nname = Ada\r\nemail = \"a\" \r\n",
        b"[user]\r\nname = a \\\r\n b\r\n[x \"y\"]\r\nz\r\n",
        b"[user]\nname = \"a\r\n\"\n",
        b"[user]\nname = a\r",
        b"\xef\xbb\xbf[user]\nname = Ada\n",
        b"\xef\xbb[user]\nname = Ada\n",
        b"\xef\xbb\xbf\xef\xbb\xbf[user]\nname = Ada\n",
        b"[user]\nname = \xff\xfe\n",
        b"[user]\nname = \"  Ada  \" # her\n",
        b"[user]\nname = Ada#her\nemail = a;b\n",
        b"[user]\nname = \"Ada#\"her # \"\n",
        b"[user]\nname = Ada \"and\" co ; x\n",
        b"[user]\nname = Ada # a comment goes on \\\nemail = x\n",
        b"[user]\nname = \"\"  a\n",
        b"[user]\nname = a   b   \n",
        b"[user]\n\t name\t=\ta\t\n",
        b"[user]\nname = \"a\tb\"\n",
        b"[user]\nname = a\\\nb\n",
        b"[user]\nname = a \\\n   b\n",
        b"[user]\nname = a\\",
        b"[user]\nname = \\t\\n\\b\\\\\\\"\n",
        b"[user]\nname = \\q\n",
        b"[user]\nname = \"open\n",
        b"[user]\nname\n",
        b"[user]\nname =\n",
        b"[user]\nname # no\n",
        b"[user]\nname",
        b"[user]\nname = last",
        b"[branch \"Main \\\"x\\\" \\y\"]\nmerge = z\n",
        b"[section \"sub\\\"section\"]\nkey = 1\n",
        b"[section \"a]b\\\\\"]\nkey = 1\n",
        b"[section \"a\nb\"]\nkey = 1\n",
        b"[section \"a\\\nb\"]\nkey = 1\n",
        b"[section \"a\"x]\nkey = 1\n",
        b"[section\t \"a\"]\nkey = 1\n",
        b"[section \"\"]\nkey = 1\n",
        b"[a.B]\nc = 1\n",
        b"[a.B \"C\"]\nc = 1\n",
        b"[.]\nc = 1\n",
        b"[ \"x\"]\nc = 1\n",
        b"[]\nc = 1\n",
        b"[a \"b\" ]\nc = 1\n",
        b"[a\nb]\n",
        b"[a",
        b"name = no section\n",
        b"[a]\n1 = no name\n",
        b"[a]\na_b = no name\n",
        b"[a]\na = 1\n[a]\na = 2\n[b]\nc = 3\n",
        b"[alias]\nlg = log --format=\"%h %s\"\n",
    ];
    for text in chosen {
        let came = git.parse(text);
        let may_be = [Came::Same, Came::RefusedByBoth];
        assert!(may_be.contains(&came), "{came:?}: {:?}", String::from_utf8_lossy(text));
    }
    // What is refused on purpose: a later git gives the tab.
    assert_eq!(git.parse(b"[user]\nname = a\tb\n"), Came::Unsure);
    assert_eq!(git.parse(b"[user]\nname = a\rb\n"), Came::Unsure);
}

#[test]
fn includes_are_followed_as_git_follows_them() {
    let git = Against::new();
    let under = format!(
        "[user]\nname = before\n[includeIf \"{}\"]\npath = a.inc\n[user]\nemail = after\n",
        git.holding()
    );
    let chosen: &[&[u8]] = &[
        b"[include]\npath = a.inc\n[user]\nname = after\n",
        b"[user]\nname = before\n[include]\npath = ~/a.inc\n",
        b"[include]\npath = missing\npath = a.inc/below\n",
        b"[include]\npath = ./a.inc\npath = .config/../a.inc\n",
        b"[include \"x\"]\npath = a.inc\n",
        b"[include]\npath = \" a.inc\"\n",
        b"[Include]\nPATH = a.inc\n",
        under.as_bytes(),
        b"[includeIf \"gitdir:/nowhere/\"]\npath = a.inc\n[user]\nname = x\n",
    ];
    let included: &[u8] = b"[user]\nname = included\nemail = included\n";
    for text in chosen {
        let came = git.values(&[(".gitconfig", text), ("a.inc", included)]);
        assert_eq!(came, Came::Same, "{}", String::from_utf8_lossy(text));
    }
    for text in [&b"[include]\npath\n"[..], b"[include]\npath = .gitconfig\n"] {
        assert_eq!(git.values(&[(".gitconfig", text)]), Came::RefusedByBoth);
    }
    let both = git.values(&[
        (".config/git/config", b"[user]\nname = first\nemail = a@b\n"),
        (".gitconfig", b"[user]\nname = second\n"),
    ]);
    assert_eq!(both, Came::Same);
    // git has no most.
    let many = "[include]\npath = a.inc\n".repeat(300);
    let came = git.values(&[(".gitconfig", many.as_bytes()), ("a.inc", included)]);
    assert_eq!(came, Came::RefusedAlone);
}

impl Dice {
    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.of(of.len())]
    }

    /// A file of lines that are mostly in git's format.
    fn file(&mut self, holding: &str, includes: &[&str]) -> Vec<u8> {
        let mut text = String::new();
        for _ in 0..self.of(9) {
            match self.of(10) {
                0 | 1 => text.push_str(self.one(&[
                    "[user]",
                    "[User]",
                    "[user]",
                    "[a \"B c\"]",
                    "[a.b]",
                    "[gpg]",
                    "[ core ]",
                    "[x \"q\\\"\\z\"]",
                    "[commit]",
                ])),
                2 if !includes.is_empty() => {
                    let condition = self.one(&["", "gitdir:/nowhere/", holding, "onbranch:no"]);
                    let named = self.one(includes);
                    if condition.is_empty() {
                        text += &format!("[include]\n\tpath = {named}");
                    } else {
                        text += &format!("[includeIf \"{condition}\"]\n\tpath = {named}");
                    }
                }
                _ => {
                    text += self.one(&["name", "Email", "a-1", "signingKey", "\tx", "gpgSign"]);
                    text += self.one(&[" = ", "=", " =", "  =  ", " = ", "=", ""]);
                    for _ in 0..self.of(6) {
                        text += self.one(&[
                            "a", "b c", "d", "ef", "g h", " ", "  ", "\"q r\"", "\"#;\"", "#", ";",
                            "\\n", "\\\"", "k", "l", "m n", "o", "p", "q", "r s", "t", "u", "\\\\",
                            "\\\n", "é", "@", "[", "]", "=", "\t", "x", "y", "z",
                        ]);
                    }
                }
            }
            let ends = ["\n", "\n", "\n", "\n", "\n", "\n", "\n", "\n", "\r\n", " ", ""];
            text += self.one(&ends);
        }
        // A byte out of place is rare, as most such files are refused.
        let mut text = text.into_bytes();
        if self.of(30) == 0 && !text.is_empty() {
            let at = self.of(text.len());
            text[at] = b"[]\"\\\n= \r."[self.of(9)];
        }
        text
    }
}

/// How often each of `all` came, of which none is refused here alone.
fn counted(all: &[Came]) -> [usize; 3] {
    let count = |which| all.iter().filter(|came| **came == which).count();
    assert_eq!(count(Came::RefusedAlone), 0);
    let counts = [Came::Same, Came::Unsure, Came::RefusedByBoth].map(count);
    println!("the same, unsure, refused by both: {counts:?}");
    counts
}

#[test]
fn random_files_read_as_git_reads_them_or_not_at_all() {
    let git = Against::new();
    let holding = git.holding();
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let (mut parsed, mut values) = (Vec::new(), Vec::new());
    for _ in 0..300 {
        let top = dice.file(&holding, &["a.inc", "b.inc"]);
        let first = dice.file(&holding, &["a.inc", "b.inc"]);
        let a = dice.file(&holding, &["b.inc"]);
        let b = dice.file(&holding, &[]);
        parsed.extend([&top, &first].map(|text| git.parse(text)));
        let files: &[(&str, &[u8])] =
            &[(".gitconfig", &top), (".config/git/config", &first), ("a.inc", &a), ("b.inc", &b)];
        values.push(git.values(files));
    }
    assert!(counted(&parsed)[0] >= 300);
    assert!(counted(&values)[0] >= 100);
}

#[test]
fn files_that_git_wrote_read_as_git_reads_them() {
    let git = Against::new();
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    let parts: [&[u8]; 24] = [
        b"a",
        b"B c",
        b" ",
        b"  ",
        b"\t",
        b"\n",
        b"\r",
        b"\r\n",
        b"\"",
        b"\\",
        b"#",
        b";",
        b"=",
        b"[",
        b"]",
        b"\\n",
        b"\x08",
        b"\x01",
        b"\xff",
        b"\xef\xbb\xbf",
        b"\xc3\xa9",
        b"-",
        b"~/",
        b"%",
    ];
    let text = |dice: &mut Dice, most: usize| -> Vec<u8> {
        (0..dice.of(most)).flat_map(|_| parts[dice.of(parts.len())]).copied().collect()
    };
    let file = git.home.0.join("made");
    let mut came = Vec::new();
    for _ in 0..150 {
        let _ = fs::remove_file(&file);
        for _ in 0..=dice.of(4) {
            let mut subsection = text(&mut dice, 5);
            subsection.retain(|byte| *byte != b'\n');
            let key = match dice.of(4) {
                0 => b"user.name".to_vec(),
                1 => b"gpg.Format".to_vec(),
                2 => [b"includeIf.gitdir:", &subsection[..], b".path"].concat(),
                _ => [b"a.", &subsection[..], b".b-1"].concat(),
            };
            let value = text(&mut dice, 9);
            let [key, value] = [&key, &value].map(|bytes| OsString::from(OsStr::from_bytes(bytes)));
            let add: [&OsStr; 5] =
                ["--file".as_ref(), file.as_ref(), "--add".as_ref(), &key, &value];
            git.git(&git.repository, &add).expect("git adds the line");
        }
        came.push(git.parse(&fs::read(&file).unwrap()));
    }
    assert!(counted(&came)[0] >= 100);
}
