// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `hull layer` against tar archives made in memory, in a
//! temporary folder, with the folders-and-a-map store.

use std::fs;
use std::io::Cursor;
use std::os::unix::fs::FileTypeExt;
use std::path::PathBuf;

use super::super::compress::Compression;
use super::super::layer::{apply as apply_layer, create as create_layer};
use super::super::{Error, remove_folder};
use super::support::{Entry, Folders, Scratch, compressed, tar};

const OVERRIDE_STAT: &str = "user.containers.override_stat";

/// A folder for layers and the store that makes them.
struct Home {
    scratch: Scratch,
    store: Folders,
}

impl Home {
    fn new(name: &str) -> Home {
        Home { scratch: Scratch::new(name), store: Folders::new() }
    }

    fn layer(&self, name: &str) -> PathBuf {
        self.scratch.path().join(name)
    }

    fn made(&self, name: &str) -> PathBuf {
        let path = self.layer(name);
        create_layer(&self.store, &path, None).unwrap();
        path
    }

    fn applied(&self, name: &str, diff: &[u8]) -> Result<u64, Error> {
        apply_layer(&self.store, &self.layer(name), Cursor::new(diff.to_vec()))
    }
}

#[test]
fn a_layer_is_an_empty_subvolume_or_a_snapshot_of_its_parent() {
    let home = Home::new("create");
    let first = home.made("first");
    assert!(first.is_dir() && fs::read_dir(&first).unwrap().next().is_none());
    home.applied("first", &tar(&[Entry::file("a", 0o644, "one")])).unwrap();
    let second = home.layer("second");
    create_layer(&home.store, &second, Some(&first)).unwrap();
    assert_eq!(fs::read_to_string(second.join("a")).unwrap(), "one");
    assert!(!home.store.is_read_only(&second));
    // The snapshot is a layer of its own: what it changes is its own.
    fs::write(second.join("a"), "two").unwrap();
    assert_eq!(fs::read_to_string(first.join("a")).unwrap(), "one");
}

#[test]
fn a_layer_is_refused_where_the_folder_is_not_btrfs_or_the_name_is_taken() {
    let home = Home { scratch: Scratch::new("refused"), store: Folders::not_btrfs() };
    let why = create_layer(&home.store, &home.layer("a"), None).unwrap_err().to_string();
    assert_eq!(
        why,
        format!(
            "{}: Hull's layers need a Btrfs folder; your home is on Btrfs by default",
            home.scratch.path().display()
        )
    );
    assert!(!home.layer("a").exists());
    let home = Home::new("taken");
    home.made("a");
    let taken = create_layer(&home.store, &home.layer("a"), None).unwrap_err();
    assert!(taken.to_string().starts_with(&home.layer("a").display().to_string()), "{taken}");
    let no_parent = create_layer(&home.store, &home.layer("b"), Some(&home.layer("missing")));
    assert!(no_parent.is_err());
}

#[test]
fn apply_unpacks_with_the_image_rules_and_gives_the_size_of_the_entries() {
    let home = Home::new("apply");
    let layer = home.made("l");
    let diff = tar(&[
        Entry::dir("d/", 0o755).owner(7, 8),
        Entry::file("d/run", 0o755, "12345").owner(7, 8),
        Entry::file("d/data", 0o640, "abc"),
        Entry::symlink("d/link", "data"),
    ]);
    assert_eq!(home.applied("l", &diff).unwrap(), 8);
    assert_eq!(fs::read_to_string(layer.join("d/data")).unwrap(), "abc");
    let stat = |name: &str| home.store.attribute(&layer.join(name), OVERRIDE_STAT);
    assert_eq!(stat("d").as_deref(), Some("7:8:0755:dir"));
    assert_eq!(stat("d/run").as_deref(), Some("7:8:0755:file"));
    assert_eq!(stat("d/data").as_deref(), Some("0:0:0640:file"));
    // An empty first layer gives its root the default record.
    assert_eq!(home.store.attribute(&layer, OVERRIDE_STAT).as_deref(), Some("0:0:0755:dir"));
}

#[test]
fn apply_reads_each_compression_and_a_plain_tar() {
    let archive = tar(&[Entry::file("a", 0o644, "hello")]);
    for how in [Compression::None, Compression::Gzip, Compression::Zstd] {
        let home = Home::new("compression");
        let layer = home.made("l");
        let size = home.applied("l", &compressed(&archive, how)).unwrap();
        assert_eq!(size, 5, "{how:?}");
        assert_eq!(fs::read_to_string(layer.join("a")).unwrap(), "hello", "{how:?}");
    }
}

#[test]
fn a_whiteout_and_an_opaque_folder_take_away_what_the_parent_had() {
    let home = Home::new("whiteout");
    let below = home.made("below");
    let base = tar(&[
        Entry::file("gone", 0o644, "x"),
        Entry::dir("d/", 0o755),
        Entry::file("d/old", 0o644, "old"),
        Entry::file("keep", 0o644, "k"),
    ]);
    home.applied("below", &base).unwrap();
    let above = home.layer("above");
    create_layer(&home.store, &above, Some(&below)).unwrap();
    let diff = tar(&[
        Entry::file(".wh.gone", 0o644, ""),
        Entry::dir("d/", 0o755),
        Entry::file("d/.wh..wh..opq", 0o644, ""),
        Entry::file("d/new", 0o644, "new"),
    ]);
    home.applied("above", &diff).unwrap();
    assert!(!above.join("gone").exists() && !above.join(".wh.gone").exists());
    assert!(above.join("keep").exists());
    assert!(!above.join("d/old").exists() && above.join("d/new").exists());
    assert!(below.join("gone").exists() && below.join("d/old").exists());
}

#[test]
fn an_opaque_folder_takes_away_what_was_below_whether_the_marker_comes_first_or_last() {
    let home = Home::new("opaque-last");
    let below = home.made("below");
    let base = tar(&[
        Entry::dir("d/", 0o755),
        Entry::dir("d/x/", 0o755),
        Entry::file("d/x/old", 0o644, "old"),
        Entry::file("d/y", 0o644, "y"),
        Entry::symlink("d/z", "x"),
    ]);
    home.applied("below", &base).unwrap();
    let above = home.layer("above");
    create_layer(&home.store, &above, Some(&below)).unwrap();
    let diff = tar(&[
        Entry::dir("d/", 0o755),
        Entry::dir("d/x/", 0o755),
        Entry::file("d/x/new", 0o644, "new"),
        Entry::file("d/.wh..wh..opq", 0o644, ""),
    ]);
    home.applied("above", &diff).unwrap();
    assert_eq!(fs::read_to_string(above.join("d/x/new")).unwrap(), "new");
    assert!(!above.join("d/x/old").exists());
    assert!(!above.join("d/y").exists() && fs::symlink_metadata(above.join("d/z")).is_err());
    assert!(below.join("d/x/old").exists() && below.join("d/y").exists());
}

#[test]
fn a_snapshot_of_a_layer_that_held_only_its_root_keeps_the_roots_record() {
    let home = Home::new("root-only");
    let below = home.made("below");
    home.applied("below", &tar(&[Entry::dir("./", 0o700).owner(5, 6)])).unwrap();
    assert!(fs::read_dir(&below).unwrap().next().is_none());
    let above = home.layer("above");
    create_layer(&home.store, &above, Some(&below)).unwrap();
    home.applied("above", &tar(&[Entry::file("b", 0o644, "")])).unwrap();
    assert_eq!(home.store.attribute(&above, OVERRIDE_STAT).as_deref(), Some("5:6:0700:dir"));
}

#[test]
fn a_parents_root_record_stays_when_the_diff_has_no_entry_for_the_root() {
    let home = Home::new("root-record");
    let below = home.made("below");
    home.applied(
        "below",
        &tar(&[Entry::dir("./", 0o700).owner(5, 6), Entry::file("a", 0o644, "")]),
    )
    .unwrap();
    let above = home.layer("above");
    create_layer(&home.store, &above, Some(&below)).unwrap();
    home.applied("above", &tar(&[Entry::file("b", 0o644, "")])).unwrap();
    assert_eq!(home.store.attribute(&above, OVERRIDE_STAT).as_deref(), Some("5:6:0700:dir"));
}

#[test]
fn a_hard_link_a_device_and_a_pipe_are_unpacked_as_the_image_rules_have_them() {
    let home = Home::new("special");
    let layer = home.made("l");
    let diff = tar(&[
        Entry::file("f", 0o644, "body"),
        Entry::hard_link("h", "f"),
        Entry::device(b'3', "null", 0o666, 1, 3),
        Entry::fifo("pipe", 0o600),
    ]);
    assert_eq!(home.applied("l", &diff).unwrap(), 4);
    let (file, link) = (fs::metadata(layer.join("f")).unwrap(), fs::metadata(layer.join("h")));
    assert_eq!(
        std::os::unix::fs::MetadataExt::ino(&file),
        std::os::unix::fs::MetadataExt::ino(&link.unwrap())
    );
    // The device is a regular file on disk, with its true type recorded.
    assert!(fs::metadata(layer.join("null")).unwrap().is_file());
    assert!(!fs::metadata(layer.join("pipe")).unwrap().file_type().is_fifo());
    assert_eq!(
        home.store.attribute(&layer.join("null"), OVERRIDE_STAT).as_deref(),
        Some("0:0:0666:char-1-3")
    );
    assert_eq!(
        home.store.attribute(&layer.join("pipe"), OVERRIDE_STAT).as_deref(),
        Some("0:0:0600:pipe")
    );
}

#[test]
fn a_name_that_leaves_the_layer_is_refused() {
    let home = Home::new("dotdot");
    home.made("l");
    let diff = tar(&[Entry::file("../evil", 0o644, "x")]);
    let why = home.applied("l", &diff).unwrap_err().to_string();
    assert_eq!(why, "../evil is outside the layer's folder");
    assert!(!home.scratch.path().join("evil").exists());
}

#[test]
fn links_on_the_way_lead_where_they_would_if_the_layer_were_the_root() {
    let home = Home::new("links");
    let layer = home.made("l");
    let diff = tar(&[
        // `..` at the root stays at the root.
        Entry::symlink("up", "../.."),
        Entry::file("up/evil", 0o644, "x"),
        // A link from `/` starts at the layer's root, as Debian's
        // `var/lock` to `/run/lock` does.
        Entry::symlink("abs", "/etc"),
        Entry::file("abs/passwd", 0o644, "x"),
    ]);
    home.applied("l", &diff).unwrap();
    assert_eq!(fs::read_to_string(layer.join("evil")).unwrap(), "x");
    assert_eq!(fs::read_to_string(layer.join("etc/passwd")).unwrap(), "x");
    let outside = home.scratch.path().parent().unwrap();
    assert!(!outside.join("evil").exists() && !home.scratch.path().join("evil").exists());
}

#[test]
fn a_folder_replaced_by_a_link_gives_its_time_to_nothing_beyond_it() {
    // The folders' times are set when the archive ends. A folder that a
    // later entry replaced with a link, or took away before a link came
    // in its place, must not lend its time to what the link leads to.
    for (name, replace) in [
        ("replaced", vec![Entry::symlink("d", "../../../../../../outside")]),
        (
            "whited-out",
            vec![Entry::file(".wh.d", 0o644, ""), Entry::symlink("d", "../../../../outside")],
        ),
    ] {
        let home = Home::new(name);
        let layer = home.made("l");
        let mut entries = vec![Entry::dir("d/", 0o755), Entry::dir("d/passwd/", 0o755)];
        entries.extend(replace);
        home.applied("l", &tar(&entries)).unwrap();
        assert!(fs::symlink_metadata(layer.join("d")).unwrap().file_type().is_symlink());
        // The link's own time is its entry's; nothing below it is timed.
        let link = layer.join("d");
        for timed in home.store.paths_timed() {
            assert!(timed == link || !timed.starts_with(&link), "{name}: {}", timed.display());
        }
    }
}

#[test]
fn a_diff_that_is_cut_short_names_the_file_it_stopped_in() {
    let home = Home::new("cut");
    home.made("l");
    let whole = tar(&[Entry::file("a", 0o644, &"x".repeat(2000))]);
    let why = home.applied("l", &whole[..700]).unwrap_err().to_string();
    assert!(why.ends_with("/l/a: unexpected end of file"), "{why}");
}

#[test]
fn apply_to_a_folder_that_is_not_there_names_it() {
    let home = Home::new("missing");
    let why = home.applied("nothing", &tar(&[])).unwrap_err().to_string();
    assert!(why.starts_with(&home.layer("nothing").display().to_string()), "{why}");
}

#[test]
fn remove_takes_the_layer_away_and_says_when_it_is_in_use() {
    let home = Home::new("remove");
    let layer = home.made("l");
    home.store.hold_open(&layer);
    let error = remove_folder(&home.store, &layer).unwrap_err();
    assert!(matches!(error, Error::InUse(_)));
    assert!(layer.exists());
    let other = home.made("m");
    remove_folder(&home.store, &other).unwrap();
    assert!(!other.exists());
    assert!(remove_folder(&home.store, &other).is_err());
}
