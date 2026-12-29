// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scripts of the GitHub Action (`../setup-dukovo`), run as a job runs
//! them, with `dukovo` built here. What a runner has besides, its caches and
//! its artifacts, is GitHub's: CI uses the Action itself.
#![forbid(unsafe_code)]
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const PROGRAM: &str = env!("CARGO_BIN_EXE_dukovo");
const ACTION: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../setup-dukovo");

/// A runner with a job on it: a repository with an app of files, and the
/// files through which the job's steps speak to each other.
struct Runner {
    folder: PathBuf,
}

impl Drop for Runner {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Runner {
    fn new(name: &str) -> Runner {
        let folder =
            std::env::temp_dir().join(format!("dukovo-action-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for name in ["repository/app/share", "temp", "home", "bin"] {
            fs::create_dir_all(folder.join(name)).unwrap();
        }
        let runner = Runner { folder };
        runner.write(
            "repository/app/bundle.toml",
            "id = \"org.example.dunes\"\nname = \"Dunes\"\nkind = \"files\"\n\
             version = \"1.0.0\"\nsdk = \"1.0\"\n[files]\nfolders = [\"share\"]\n",
        );
        runner.write("repository/app/share/dunes.txt", "sand\n");
        for name in ["path", "env", "output", "summary"] {
            runner.write(name, "");
        }
        runner
    }

    fn at(&self, path: &str) -> PathBuf {
        self.folder.join(path)
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.at(path), text).unwrap();
    }

    /// Writes a program. A shell writes it: what this process has open for
    /// writing is open for a moment in whatever another test starts just
    /// then, and does not run.
    fn program(&self, path: &str, script: &str) {
        let write = r#"printf '%s' "$1" > "$0" && chmod 755 "$0""#;
        let wrote = Command::new("sh").args(["-c", write]).arg(self.at(path)).arg(script).status();
        assert!(wrote.unwrap().success());
    }

    /// What the job's steps wrote to `path`, as pairs of a name and a value.
    fn pairs(&self, path: &str) -> Vec<(String, String)> {
        let text = fs::read_to_string(self.at(path)).unwrap();
        let pair =
            |line: &str| line.split_once('=').map(|(name, value)| (name.into(), value.into()));
        text.lines().map(|line| pair(line).unwrap_or_else(|| panic!("{line}"))).collect()
    }

    fn output(&self, name: &str) -> Option<String> {
        self.pairs("output")
            .into_iter()
            .rev()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value)
    }

    /// A step of the job, with what the steps before it set.
    fn step(&self, program: impl AsRef<Path>) -> Command {
        let mut step = Command::new(program.as_ref());
        let added = fs::read_to_string(self.at("path")).unwrap();
        let mut path: Vec<&str> = added.lines().rev().collect();
        let bin = self.at("bin").display().to_string();
        let system = std::env::var("PATH").unwrap();
        path.extend([bin.as_str(), system.as_str()]);
        step.current_dir(self.at("repository"))
            .stdin(Stdio::null())
            .env_clear()
            .env("PATH", path.join(":"))
            .env("HOME", self.at("home"))
            .env("CI", "true")
            .env("RUNNER_OS", "Linux")
            .env("RUNNER_ARCH", "X64")
            .env("RUNNER_TEMP", self.at("temp"))
            .env("GITHUB_PATH", self.at("path"))
            .env("GITHUB_ENV", self.at("env"))
            .env("GITHUB_OUTPUT", self.at("output"))
            .env("GITHUB_STEP_SUMMARY", self.at("summary"))
            .envs(self.pairs("env"));
        step
    }

    /// Runs `setup.sh` of the Action in the folder `action`.
    fn set_up(&self, action: &Path, program: &str, machine: &str) -> Output {
        let mut step = self.step("bash");
        step.arg(action.join("setup.sh")).env("APP", "app").env("MACHINE", machine);
        step.env("PROGRAM", program).output().unwrap()
    }

    fn report(&self, what: &str) -> Command {
        let mut step = self.step("bash");
        step.arg(Path::new(ACTION).join("report/report.sh")).arg(what);
        step.env("APP", "app").env("PULL", "12").env("BRANCH", "main");
        step
    }
}

/// What `output` said, which must have ended well.
fn said(output: &Output) -> String {
    let text = all(output);
    assert!(output.status.success(), "{text}");
    text
}

fn all(output: &Output) -> String {
    [&output.stdout, &output.stderr].map(|bytes| String::from_utf8_lossy(bytes)).concat()
}

#[test]
fn a_job_is_set_up_and_its_report_names_what_it_made() {
    let runner = Runner::new("job");
    said(&runner.set_up(Path::new(ACTION), PROGRAM, "auto"));
    assert_eq!(runner.output("sdk").as_deref(), Some("1.0"));
    let home = runner.at("temp/dukovo").display().to_string();
    assert_eq!(runner.output("home"), Some(home.clone()));
    assert!(runner.pairs("env").contains(&("DUKOVO_HOME".to_string(), home)));

    let mut pack = runner.step(runner.at("temp/dukovo-bin/dukovo"));
    said(&pack.current_dir(runner.at("repository/app")).args(["pack", "--yes"]).output().unwrap());
    said(&runner.report("gather").output().unwrap());
    let package = runner.output("package").unwrap();
    assert!(package.ends_with("/dunes-1.0.0-pr12.dkv"), "{package}");
    assert!(Path::new(&package).is_file());
    let built = runner.output("built").unwrap();
    assert!(Path::new(&built).join("dunes-1.0.0.dkv").is_file(), "{built}");
    assert_eq!(runner.output("pictures"), None);

    let mut say = runner.report("say");
    said(&say.env("PACKAGE", "https://example.org/12").env("PICTURES", "").output().unwrap());
    let summary = fs::read_to_string(runner.at("summary")).unwrap();
    assert!(summary.contains("https://example.org/12"), "{summary}");
    assert!(summary.contains("dunes-1.0.0-pr12.dkv"), "{summary}");
}

#[test]
fn a_job_whose_set_up_failed_has_no_report_and_no_second_error() {
    let runner = Runner::new("none");
    let mut path = runner.report("gather");
    // Neither is there one of the computer that runs the tests.
    let left = said(&path.env("PATH", "/usr/bin:/bin").output().unwrap());
    assert!(left.contains("dukovo was not set up"), "{left}");
    fs::remove_file(runner.at("repository/app/bundle.toml")).unwrap();
    let why = all(&runner.set_up(Path::new(ACTION), PROGRAM, "auto"));
    assert!(why.contains("::error title=setup-dukovo::there is no bundle.toml in app"), "{why}");
    runner.write("repository/app/bundle.toml", "sdk = \"1.0\"\n");
    let why = all(&runner.set_up(Path::new(ACTION), PROGRAM, "yes"));
    assert!(why.contains("machine: is auto, true or false"), "{why}");
}

#[test]
fn only_the_dukovo_that_the_action_names_is_run() {
    let runner = Runner::new("download");
    let action = runner.at("action");
    fs::create_dir(&action).unwrap();
    fs::copy(Path::new(ACTION).join("setup.sh"), action.join("setup.sh")).unwrap();
    // What it asks for goes to a file, and what it gets is the one here.
    runner.program(
        "bin/curl",
        "#!/bin/sh\nfor last; do :; done\necho \"$last\" >\"$HOME/asked\"\n\
         while [ \"$1\" != --output ]; do shift; done\ncp \"$HOME/served\" \"$2\"\n",
    );
    fs::copy(PROGRAM, runner.at("home/served")).unwrap();
    let none = "# Nothing is released yet.\n";
    runner.write("action/programs", none);
    let why = all(&runner.set_up(&action, "", "false"));
    assert!(why.contains("has no dukovo for linux-x86_64"), "{why}");

    let hash = dkv::sums::hex(&dkv::sums::sha256(&fs::read(PROGRAM).unwrap()));
    let other = "0".repeat(64);
    runner.write(
        "action/programs",
        &format!("{none}1.0.0 linux-x86_64 {hash}\n1.0.0 linux-aarch64 {other}\n"),
    );
    said(&runner.set_up(&action, "", "false"));
    let asked = fs::read_to_string(runner.at("home/asked")).unwrap();
    let release = "https://github.com/dukovo-os/sdk/releases/download/dukovo-1.0.0";
    assert_eq!(asked, format!("{release}/{hash}.dukovo-linux-x86_64\n"));

    runner.write("home/served", "#!/bin/sh\necho ran >\"$HOME/ran\"\n");
    let refused = runner.set_up(&action, "", "false");
    assert!(!refused.status.success() && all(&refused).contains("is not the one"), "{refused:?}");
    assert!(!runner.at("home/ran").exists() && !runner.at("temp/dukovo-bin/dukovo").exists());
}
