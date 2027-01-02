// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The handbook's page on programs with less than the app, by an app that
//! looks after projects that other people write too.

use std::error::Error;
use std::time::Duration;

use dukui::child::{Ended, Less, Net};
use dukui::testing::{PlayedChild, TestChildren};
use dukui::{Access, FileRef};

type Failed = Box<dyn Error + Send + Sync>;

// ANCHOR: check
/// Runs the project's own check, which somebody else may have written. It
/// gets the project's folder to read, and nothing else.
async fn check(project: FileRef) -> Result<String, Failed> {
    let mut child = Less::new("/system/commands/sh")
        .arg("check.sh")
        .starts_in(project.path().to_string_lossy())
        .folder(&project, Access::Read)
        .within(Duration::from_secs(60))
        .start()
        .await?;
    let said = child.read_to_end().await?;
    match child.wait().await? {
        Ended::Status(0) => Ok(String::from_utf8_lossy(&said.output).into_owned()),
        ended => Err(format!("the check ended with {ended:?}").into()),
    }
}
// ANCHOR_END: check

// ANCHOR: secret
/// Fetches a project with the person's `token` for `server`. The child gets
/// the folder of the project's objects alone, so no setting in the project
/// says where the token goes.
fn fetch(objects: &FileRef, server: &str, project: &str, token: &str) -> Less {
    Less::new("/system/commands/git")
        .args(["-c", "credential.helper="])
        .args(["-c", "credential.helper=store --file=/tmp/answers"])
        .args(["fetch", &format!("https://{server}/{project}")])
        .arg("+refs/heads/*:refs/remotes/origin/*")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_DIR", "/tmp/fetch")
        .env("GIT_OBJECT_DIRECTORY", objects.path().to_string_lossy())
        .file("/tmp/fetch/HEAD", "ref: refs/heads/main\n")
        .file("/tmp/fetch/config", "[core]\n\tbare = true\n")
        .file("/tmp/fetch/packed-refs", "")
        .file("/tmp/fetch/refs/heads/.keep", "")
        .file("/tmp/answers", format!("https://me:{token}@{server}\n"))
        .folder(objects, Access::ReadWrite)
        .net(Net::AsThisApp)
}
// ANCHOR_END: secret

// ANCHOR: test
#[test]
fn the_token_is_where_no_other_program_reads_it() {
    let mut children = TestChildren::new(|_| Ok(PlayedChild::ends(Ended::Status(0))));
    let objects = FileRef::at("/work/boat/.git/objects");
    let less = fetch(&objects, "git.example.org", "boat", "secret-1");
    less.start_blocking().unwrap();

    let asked = children.take_asked().remove(0);
    assert!(!asked.shows("secret-1"));
    assert!(asked.file("/tmp/answers").unwrap().contains("secret-1"));
}
// ANCHOR_END: test

#[test]
fn a_check_reads_its_project_and_nothing_else() {
    let mut children =
        TestChildren::new(|_| Ok(PlayedChild::ends(Ended::Status(0)).output("3 tests passed")));
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    let said = runtime.block_on(check(FileRef::at("/work/boat"))).unwrap();
    assert_eq!(said, "3 tests passed");
    let asked = children.take_asked().remove(0);
    assert_eq!(asked.folders(), [("/work/boat".into(), Access::Read)]);
    assert_eq!((asked.net(), asked.starts_in()), (Net::None, Some("/work/boat")));
}
