// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::Repository;

fn history() -> (Repository, String) {
    let repository = Repository::new();
    let first = repository.commit("Add the plan").file("trip/plan.txt", "Oslo\n").make();
    repository.tag("v1");
    repository.branch("north");
    repository.switch("north");
    repository.commit("Go on to Bergen").file("trip/north.txt", "Bergen\n").make();
    repository.switch("main");
    repository.commit("Drop the plan").without("trip/plan.txt").make();
    assert!(repository.merge("north"));
    (repository, first)
}

#[test]
fn the_same_steps_give_the_same_hashes() {
    let (one, first) = history();
    let (other, _) = history();
    assert_eq!(one.head(), other.head());
    assert_ne!(one.path(), other.path());
    // With a merge in it, of which each `git` writes the message.
    assert_eq!(first, "db872141e57ed0ed14f8350df1feea55ce1209af");
    assert_eq!(one.head(), "af01b3d86d4de4d47dba050668f070a2701caac3");
    let log = one.git(["log", "--first-parent", "--format=%an %ad %s", "--date=iso"]);
    assert!(log.contains("Robin Sample 2025-03-04"), "{log}");
}

#[test]
fn a_conflict_a_stash_and_a_second_work_tree_are_there_to_see() {
    let repository = Repository::new();
    repository.conflict("a.txt");
    assert_eq!(repository.git(["status", "--porcelain"]), "UU a.txt\n");
    repository.git(["merge", "--abort"]);
    repository.write("new.txt", "x");
    repository.stash("Half done");
    assert!(repository.git(["stash", "list"]).contains("Half done"));
    let second = repository.worktree("second");
    assert_eq!(second.git(["branch", "--show-current"]), "second\n");
}

#[test]
fn a_remote_and_a_second_copy_exchange_commits() {
    let repository = Repository::new();
    repository.commit("Start").file("a.txt", "one\n").make();
    let remote = repository.remote();
    let other = remote.clone_to("other");
    let made = other.commit("More").file("a.txt", "two\n").make();
    other.git(["push", "--quiet"]);
    repository.git(["fetch", "--quiet"]);
    assert_eq!(repository.git(["rev-parse", "origin/main"]).trim_end(), made);
}

#[test]
#[should_panic(expected = "did not match any")]
fn a_command_that_fails_says_what_git_said() {
    Repository::new().add("missing");
}

#[test]
fn nothing_of_the_persons_or_the_systems_settings_counts() {
    let repository = Repository::new();
    let set = repository.git(["config", "--list", "--show-origin"]);
    assert!(set.lines().all(|line| line.starts_with("file:.git/config")), "{set}");
    assert!(!repository.path().join(".git/hooks").exists());
    assert_eq!(repository.git(["rev-parse", "--git-path", "HEAD"]), ".git/HEAD\n");
}

#[test]
fn its_folder_goes_with_it_also_where_the_test_fails() {
    let (send, told) = std::sync::mpsc::channel();
    let failed = std::thread::spawn(move || {
        let repository = Repository::new();
        send.send(repository.path().to_owned()).unwrap();
        repository.add("missing");
    });
    assert!(failed.join().is_err());
    let path = told.recv().unwrap();
    assert!(!path.parent().unwrap().exists(), "{}", path.display());
}
