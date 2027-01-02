// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::thread::sleep;

use super::*;

mod random;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("tree-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        Folder(path)
    }

    fn path(&self, within: &str) -> PathBuf {
        self.0.join(within)
    }

    fn make(&self, folders: &str) {
        fs::create_dir_all(self.path(folders)).unwrap();
    }

    fn write(&self, file: &str, holds: &str) {
        fs::write(self.path(file), holds).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn nothing_left_out(_: &Path) -> bool {
    false
}

fn watch(folder: &Folder) -> WatchTree {
    WatchTree::new(&folder.0, nothing_left_out).unwrap()
}

/// What `tree` tells until it has nothing gathered.
fn heard(tree: &mut WatchTree) -> Vec<TreeChange> {
    let mut all = Vec::new();
    loop {
        all.extend(tree.changes().unwrap());
        match tree.due_in() {
            Some(wait) => sleep(wait),
            None => return all,
        }
    }
}

fn path(within: &str) -> TreeChange {
    TreeChange::Path(within.into())
}

#[test]
fn changes_are_gathered_and_each_path_is_told_once() {
    let folder = Folder::new("gathered");
    folder.make("a/b");
    let mut tree = watch(&folder);
    assert_eq!(tree.watched(), 3);
    assert_eq!(tree.due_in(), None);
    for round in 0..5 {
        folder.write("a/b/plans", &round.to_string());
    }
    assert_eq!(tree.changes().unwrap(), []);
    assert!(tree.due_in().unwrap() <= QUIET);
    assert_eq!(heard(&mut tree), [path("a/b/plans")]);
}

#[test]
fn changes_that_do_not_end_are_told_within_a_second() {
    let folder = Folder::new("endless");
    let mut tree = watch(&folder);
    let began = Instant::now();
    let told = loop {
        folder.write("log", "line");
        let told = tree.changes().unwrap();
        if !told.is_empty() {
            break told;
        }
        assert!(began.elapsed() < 3 * LONGEST);
        sleep(QUIET / 5);
    };
    assert_eq!(told, [path("log")]);
    assert!(began.elapsed() >= LONGEST - QUIET);
}

#[test]
fn what_is_unpacked_while_watched_is_told_and_watched() {
    let folder = Folder::new("unpacked");
    let mut tree = watch(&folder);
    // All of it is there before the first watch below the root.
    for one in 0..20 {
        folder.make(&format!("src/m{one}/deep"));
        folder.write(&format!("src/m{one}/deep/file"), "x");
    }
    let told = heard(&mut tree);
    for one in 0..20 {
        assert!(told.contains(&path(&format!("src/m{one}/deep/file"))), "{one}: {told:?}");
    }
    assert_eq!(tree.watched(), 42);
    folder.write("src/m7/deep/more", "x");
    assert_eq!(heard(&mut tree), [path("src/m7/deep/more")]);
}

#[test]
fn a_folder_renamed_in_the_tree_is_followed() {
    let folder = Folder::new("within");
    folder.make("a/b/c");
    folder.make("d");
    let mut tree = watch(&folder);
    fs::rename(folder.path("a/b"), folder.path("d/e")).unwrap();
    let told = heard(&mut tree);
    assert_eq!(told, [path("a/b"), path("d/e")]);
    assert_eq!(tree.watched(), 5);
    folder.write("d/e/c/file", "x");
    assert_eq!(heard(&mut tree), [path("d/e/c/file")]);
}

#[test]
fn a_folder_moved_out_is_forgotten_and_one_moved_in_is_watched() {
    let folder = Folder::new("in-out");
    let outside = Folder::new("in-out-other");
    folder.make("leaves/b");
    outside.make("comes/b");
    let mut tree = watch(&folder);
    fs::rename(folder.path("leaves"), outside.path("left")).unwrap();
    assert_eq!(heard(&mut tree), [path("leaves")]);
    assert_eq!(tree.watched(), 1);
    outside.write("left/b/file", "x");
    assert_eq!(heard(&mut tree), []);
    fs::rename(outside.path("comes"), folder.path("came")).unwrap();
    assert!(heard(&mut tree).contains(&path("came")));
    assert_eq!(tree.watched(), 3);
    folder.write("came/b/file", "x");
    assert_eq!(heard(&mut tree), [path("came/b/file")]);
}

#[test]
fn a_folder_deleted_and_made_again_is_watched_anew() {
    let folder = Folder::new("deleted");
    folder.make("a/b");
    let mut tree = watch(&folder);
    fs::remove_dir_all(folder.path("a")).unwrap();
    assert!(heard(&mut tree).contains(&path("a")));
    assert_eq!(tree.watched(), 1);
    folder.make("a/b");
    heard(&mut tree);
    fs::remove_dir_all(folder.path("a")).unwrap();
    folder.make("a");
    heard(&mut tree);
    folder.write("a/file", "x");
    assert_eq!(heard(&mut tree), [path("a/file")]);
}

#[test]
fn a_link_is_not_followed_even_in_a_circle() {
    let folder = Folder::new("circle");
    let outside = Folder::new("circle-other");
    folder.make("a");
    symlink("..", folder.path("a/up")).unwrap();
    symlink(&outside.0, folder.path("out")).unwrap();
    let mut tree = watch(&folder);
    assert_eq!(tree.watched(), 2);
    symlink(".", folder.path("a/itself")).unwrap();
    assert_eq!(heard(&mut tree), [path("a/itself")]);
    outside.write("file", "x");
    assert_eq!(heard(&mut tree), []);
    assert_eq!(tree.watched(), 2);
}

#[test]
fn what_is_left_out_is_not_watched_or_told() {
    let folder = Folder::new("left-out");
    folder.make("target/debug");
    let named = |path: &Path| path.file_name().is_some_and(|name| name == "target");
    let mut tree = WatchTree::new(&folder.0, named).unwrap();
    assert_eq!(tree.watched(), 1);
    folder.write("target/debug/built", "x");
    folder.make("sub/target/x");
    assert_eq!(heard(&mut tree), [path("sub")]);
    assert_eq!(tree.watched(), 2);
}

#[test]
fn without_room_for_watches_it_says_which_folders_to_look_at() {
    let folder = Folder::new("full");
    folder.make("a/deep");
    let mut tree = WatchTree::at_most(&folder.0, nothing_left_out, 2).unwrap();
    assert_eq!(heard(&mut tree), [TreeChange::Unwatched("a/deep".into())]);
    folder.make("b");
    assert_eq!(heard(&mut tree), [path("b"), TreeChange::Unwatched("b".into())]);
    // A watch comes free, and goes to a folder that had none.
    fs::remove_dir_all(folder.path("a")).unwrap();
    let told = heard(&mut tree);
    assert!(told.contains(&TreeChange::Again("b".into())), "{told:?}");
    folder.write("b/file", "x");
    assert_eq!(heard(&mut tree), [path("b/file")]);
}

#[test]
fn events_that_were_lost_become_look_again() {
    let folder = Folder::new("overflow");
    let mut tree = watch(&folder);
    // Linux holds 16,384 events; each file here makes two.
    for one in 0..9000 {
        folder.write(&format!("f{one}"), "x");
    }
    folder.make("late/b");
    let told = heard(&mut tree);
    assert!(told.contains(&TreeChange::Again(PathBuf::new())), "no overflow");
    assert_eq!(tree.watched(), 3);
    folder.write("late/b/file", "x");
    assert_eq!(heard(&mut tree), [path("late/b/file")]);
}

#[test]
fn the_root_gone_is_told() {
    let folder = Folder::new("root-gone");
    folder.make("repo/a");
    let mut tree = WatchTree::new(&folder.path("repo"), nothing_left_out).unwrap();
    fs::rename(folder.path("repo"), folder.path("other")).unwrap();
    assert_eq!(heard(&mut tree), [TreeChange::Gone]);
    assert_eq!(tree.watched(), 0);
}

#[test]
fn a_new_name_of_a_folder_above_the_root_is_told() {
    let folder = Folder::new("above-gone");
    folder.make("work/plans/repo/a");
    let mut tree = WatchTree::new(&folder.path("work/plans/repo"), nothing_left_out).unwrap();
    // Another folder above it is none of the tree's.
    fs::create_dir(folder.path("other")).unwrap();
    assert_eq!(heard(&mut tree), []);
    fs::rename(folder.path("work"), folder.path("play")).unwrap();
    assert_eq!(heard(&mut tree), [TreeChange::Gone]);
    assert_eq!(tree.watched(), 0);
}

#[test]
fn another_folder_in_the_place_of_the_root_is_not_taken_for_it() {
    let folder = Folder::new("root-other");
    folder.make("repo/a");
    let mut tree = WatchTree::new(&folder.path("repo"), nothing_left_out).unwrap();
    fs::remove_dir_all(folder.path("repo")).unwrap();
    folder.make("repo/b");
    assert!(heard(&mut tree).contains(&TreeChange::Gone));
    folder.write("repo/b/file", "x");
    assert_eq!(heard(&mut tree), []);
}

#[test]
fn what_is_written_to_a_file_that_stays_open_is_told() {
    let folder = Folder::new("open");
    let mut file = fs::File::create(folder.path("log")).unwrap();
    let mut tree = watch(&folder);
    for line in ["one", "two"] {
        file.write_all(line.as_bytes()).unwrap();
        assert_eq!(heard(&mut tree), [path("log")]);
    }
}

#[test]
fn an_unwatched_folder_made_again_is_told_as_unwatched_again() {
    let folder = Folder::new("unwatched-again");
    folder.make("a");
    let mut tree = WatchTree::at_most(&folder.0, nothing_left_out, 1).unwrap();
    assert_eq!(heard(&mut tree), [TreeChange::Unwatched("a".into())]);
    fs::remove_dir(folder.path("a")).unwrap();
    folder.make("a");
    assert_eq!(heard(&mut tree), [path("a"), TreeChange::Unwatched("a".into())]);
    // A program outside gave room back: the next event is a reason to ask.
    tree.most = 2;
    folder.write("file", "x");
    assert_eq!(heard(&mut tree), [path("file"), TreeChange::Again("a".into())]);
    folder.write("a/file", "x");
    assert_eq!(heard(&mut tree), [path("a/file")]);
}

#[test]
fn a_folder_moved_to_where_it_is_left_out_is_watched_no_more() {
    let folder = Folder::new("left-out-moved");
    folder.make("other/build/deep");
    let built = |path: &Path| path == Path::new("app/build");
    let mut tree = WatchTree::new(&folder.0, built).unwrap();
    assert_eq!(tree.watched(), 4);
    fs::rename(folder.path("other"), folder.path("app")).unwrap();
    assert_eq!(heard(&mut tree), [path("app"), path("other")]);
    assert_eq!(tree.watched(), 2);
    folder.write("app/build/deep/file", "x");
    assert_eq!(heard(&mut tree), []);
}

#[test]
fn a_folder_that_a_link_stands_in_for_is_watched_where_it_is() {
    let folder = Folder::new("link-on-the-way");
    folder.make("a/b");
    let mut tree = watch(&folder);
    // By the time the events are read, `a/b` leads to `b` again.
    fs::rename(folder.path("a/b"), folder.path("b")).unwrap();
    fs::remove_dir(folder.path("a")).unwrap();
    symlink(".", folder.path("a")).unwrap();
    heard(&mut tree);
    assert_eq!(tree.watched(), 2);
    folder.write("b/file", "x");
    assert_eq!(heard(&mut tree), [path("b/file")]);
}

#[test]
fn very_many_changes_at_once_are_told_as_one_look() {
    let folder = Folder::new("very-many");
    let outside = Folder::new("very-many-other");
    outside.make("come");
    for one in 0..=TOLD_MAX {
        outside.write(&format!("come/f{one}"), "x");
    }
    let mut tree = watch(&folder);
    fs::rename(outside.path("come"), folder.path("come")).unwrap();
    assert_eq!(heard(&mut tree), [TreeChange::Again(PathBuf::new())]);
}

#[test]
fn many_writers_do_not_keep_a_change_from_being_told() {
    let folder = Folder::new("writers");
    let mut tree = watch(&folder);
    let is_over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        for one in 0..3 {
            let (folder, is_over) = (&folder, &is_over);
            scope.spawn(move || {
                while !is_over.load(std::sync::atomic::Ordering::Relaxed) {
                    folder.write(&format!("log{one}"), "line");
                }
            });
        }
        let began = Instant::now();
        while tree.changes().unwrap().is_empty() && began.elapsed() < 5 * LONGEST {}
        is_over.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(began.elapsed() < 2 * LONGEST, "{:?}", began.elapsed());
    });
}

#[test]
fn five_thousand_folders_are_watched() {
    let folder = Folder::new("many");
    for one in 0..50 {
        for two in 0..100 {
            folder.make(&format!("d{one}/e{two}"));
        }
    }
    let began = Instant::now();
    let mut tree = watch(&folder);
    println!("5,051 folders watched in {:?}", began.elapsed());
    assert_eq!(tree.watched(), 5051);
    folder.write("d49/e99/file", "x");
    assert_eq!(heard(&mut tree), [path("d49/e99/file")]);
    let began = Instant::now();
    fs::rename(folder.path("d0"), folder.path("moved")).unwrap();
    assert_eq!(heard(&mut tree), [path("d0"), path("moved")]);
    println!("a folder of 100 renamed in {:?}", began.elapsed());
}

#[cfg(feature = "tokio")]
#[test]
fn a_task_hears_gathered_changes_one_after_another() {
    let folder = Folder::new("async");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let mut tree = AsyncWatchTree::new(watch(&folder)).unwrap();
        for name in ["one", "two", "three"] {
            folder.write(name, name);
            let heard = async {
                loop {
                    tree.ready().await.unwrap();
                    let changes = tree.changes().unwrap();
                    if !changes.is_empty() {
                        return changes;
                    }
                }
            };
            let heard = tokio::time::timeout(Duration::from_secs(20), heard).await;
            assert_eq!(heard.expect("it is heard"), [path(name)]);
        }
    });
}
