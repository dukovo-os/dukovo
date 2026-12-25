// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program as the `cargo` of an SDK's toolchain, which an editor starts,
//! with a script of a shell in place of Rust's own.
#![forbid(unsafe_code)]
#![cfg(unix)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use app_build::{kit::Kit, toolchain};

/// Rust's Cargo: it writes down each line it is started with, says that the
/// workspace asks for DukUI, and locks it when it is given it.
const RUSTS: &str = r#"
echo "$*" >> "$COMPUTER/asked"
case "$*" in
*--no-deps*)
  echo "{\"workspace_root\":\"$COMPUTER/notes\",\"packages\":[{\"dependencies\":[
    {\"name\":\"dukui\",\"source\":\"registry+https://example.org\"}]}]}" ;;
metadata*) cp "$COMPUTER/locked" "$COMPUTER/notes/Cargo.lock" ;;
*) echo "$CARGO ${DUKOVO_CARGO_GIVEN-not said}" ;;
esac
"#;

/// A computer's files, in a folder that goes when the test ends.
struct Computer(PathBuf);

impl Computer {
    fn new(name: &str) -> Computer {
        let folder =
            std::env::temp_dir().join(format!("dukovo-cargo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        // As a program is told its own folder: with every link followed.
        Computer(folder.canonicalize().unwrap())
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.at(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Writes a script. The shell writes it: a file that this process has
    /// open for writing would be open in the programs that other tests
    /// start, and could not be run.
    fn program(&self, path: &str, script: &str) {
        let mut sh = Command::new("sh");
        sh.args(["-c", "cat > \"$0\" && chmod +x \"$0\""]).arg(self.at(path));
        let mut sh = sh.stdin(Stdio::piped()).spawn().unwrap();
        let mut to = sh.stdin.take().unwrap();
        to.write_all(format!("#!/bin/sh\n{script}\n").as_bytes()).unwrap();
        drop(to);
        assert!(sh.wait().unwrap().success());
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const LOCKED: &str = "version = 4\n\n\
    [[package]]\nname = \"notes\"\nversion = \"1.0.0\"\ndependencies = [\"dukui\"]\n\n\
    [[package]]\nname = \"dukui\"\nversion = \"1.1.0\"\n";

/// A computer with an SDK, whose toolchain's `cargo` is given, and with the
/// app `notes`, which has no lock yet.
fn with_toolchain(name: &str) -> (Computer, PathBuf) {
    let computer = Computer::new(name);
    let given = |name: &str, version: &str| {
        format!(
            "[[given]]\nname = \"{name}\"\nversion = \"{version}\"\nfolder = \"crates/{name}\"\n"
        )
    };
    let about = format!(
        "sdk = \"1.1\"\nrust = \"nightly-2026-10-15\"\nchanged = []\n{}{}",
        given("dukui", "1.1.0"),
        given("resvg", "0.50.0")
    );
    for (path, text) in [
        ("sdk/kit.toml", about.as_str()),
        ("sdk/target.json", "{}"),
        ("sdk/lib/libc.a", ""),
        ("sdk/include/stdio.h", ""),
        ("sdk/Cargo.lock", "version = 4\n"),
        ("locked", LOCKED),
        ("notes/Cargo.toml", "[package]\nname = \"notes\"\n"),
        ("rust/bin/rustc", ""),
    ] {
        computer.write(path, text);
    }
    computer.program("rust/bin/cargo", RUSTS);
    let made = computer.at("dukovo-1.1");
    let kit = Kit::open(&computer.at("sdk")).unwrap();
    let dukovo = Path::new(env!("CARGO_BIN_EXE_dukovo"));
    toolchain::make(&kit, &computer.at("rust"), dukovo, &made).unwrap();
    let cargo = made.join("bin").join(toolchain::cargo_name());
    (computer, cargo)
}

/// What `cargo`, started with the words of `line` in the app's folder,
/// writes, and the lines Rust's own was started with on the way.
fn run(computer: &Computer, cargo: &Path, line: &str, given: bool) -> (String, Vec<String>) {
    let mut cmd = Command::new(cargo);
    cmd.args(line.split(' ')).current_dir(computer.at("notes")).env("COMPUTER", &computer.0);
    cmd.env_remove("DUKOVO_CARGO_GIVEN");
    if given {
        cmd.env("DUKOVO_CARGO_GIVEN", "1");
    }
    let said = cmd.output().unwrap();
    assert!(said.status.success(), "{line}: {}", String::from_utf8_lossy(&said.stderr));
    let asked = std::fs::read_to_string(computer.at("asked")).unwrap();
    std::fs::remove_file(computer.at("asked")).unwrap();
    let said = String::from_utf8(said.stdout).unwrap();
    (said.trim_end().to_string(), asked.lines().map(ToString::to_string).collect())
}

#[test]
fn an_editors_cargo_is_given_the_crates_the_app_takes() {
    let (computer, cargo) = with_toolchain("given");
    let lock = computer.at("notes/Cargo.lock");
    let config = |name: &str, version: &str| {
        let table = format!("patch.crates-io.{name}-{}", version.replace('.', "_"));
        let folder = computer.at("sdk/crates").join(name);
        format!(
            "--config {table}.package=\"{name}\" --config {table}.path=\"{}\"",
            folder.display()
        )
    };
    let (dukui, resvg) = (config("dukui", "1.1.0"), config("resvg", "0.50.0"));

    // One that may not write a lock is given all there are, and none is
    // begun for it.
    let (_, asked) = run(&computer, &cargo, "check --locked", false);
    assert_eq!(asked.last().unwrap(), &format!("{dukui} {resvg} check --locked"));
    assert!(!lock.exists());

    // Any other has the lock made first, and is given what is in it. What it
    // starts comes back to this one.
    let (said, asked) = run(&computer, &cargo, "check --offline -- -D warnings", false);
    let settled = format!("metadata --offline --format-version 1 {dukui} {resvg}");
    assert!(asked.contains(&settled), "{asked:?}");
    assert_eq!(asked.last().unwrap(), &format!("{dukui} check --offline -- -D warnings"));
    assert_eq!(said, format!("{} not said", cargo.display()));

    // The lock stands: it is not made again.
    let (_, asked) = run(&computer, &cargo, "metadata --format-version 1", false);
    assert!(!asked.iter().any(|line| line.contains("resvg")), "{asked:?}");
}

#[test]
fn cargo_is_started_as_it_was_asked_where_nothing_is_missing() {
    let (computer, cargo) = with_toolchain("asked");
    // `dukovo` gives its own Cargo what it takes.
    let (said, asked) = run(&computer, &cargo, "check", true);
    assert_eq!(asked, ["check"]);
    assert!(said.ends_with(" not said"), "{said}");
    for line in ["fmt --check", "--version", "metadata --no-deps"] {
        assert_eq!(run(&computer, &cargo, line, false).1, [line]);
    }
    assert!(!computer.at("notes/Cargo.lock").exists());
}
