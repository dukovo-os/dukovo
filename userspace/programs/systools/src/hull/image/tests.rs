// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `hull image unpack` on layouts made in memory, in a temporary
//! folder, with the folders-and-a-map store.

mod layer;
mod support;

use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::PathBuf;
use std::time::Duration;

use support::{Built, Entry, Folders, Image, Packed, Scratch, layout};

use super::store::Store;
use super::{Error, Unpacked, chain_id, create_container, remove_container, split_spec, unpack};
use crate::hull::image::compress::Compression;

/// A layout of one image, an output folder and a store.
struct World {
    scratch: Scratch,
    store: Folders,
    built: Built,
}

impl World {
    fn new(name: &str, layers: &[Packed]) -> World {
        let scratch = Scratch::new(name);
        fs::create_dir(scratch.path().join("layout")).unwrap();
        let image = Image { tag: None, architecture: "amd64", docker: false, layers };
        let built = layout(&scratch.path().join("layout"), &[image]);
        World { scratch, store: Folders::new(), built }
    }

    fn spec(&self) -> String {
        self.scratch.path().join("layout").display().to_string()
    }

    fn out(&self) -> PathBuf {
        self.scratch.path().join("out")
    }

    fn unpack(&self) -> Result<Unpacked, Error> {
        unpack(&self.store, &self.spec(), &self.out())
    }

    fn layer(&self, unpacked: &Unpacked, index: usize) -> PathBuf {
        self.out().join("layers").join(&unpacked.chain[index])
    }
}

fn error_of(world: &World) -> String {
    world.unpack().unwrap_err().to_string()
}

fn mode(path: &std::path::Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn chain_ids_are_the_digest_of_the_parent_a_space_and_the_diff_id() {
    let a = "sha256:ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb";
    let b = "sha256:3e23e8160039594a33894f6564e1b1348bbd7a0088d42c4acb73eeaed59c009d";
    let c = "sha256:2e7d2c03a9507ae265ecf5b5356885a53393a2029d241394997265a1a25aefc6";
    let first = chain_id(None, a);
    assert_eq!(first, "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb");
    let second = chain_id(Some(&first), b);
    assert_eq!(second, "51c0c8ace48498d6f5fee6b0592cc06f2da0f3cbe09c5a34a97dce85c3889676");
    let third = chain_id(Some(&second), c);
    assert_eq!(third, "2fce7f8ce91bcf0a1428b36e1024639fdbd9469eea762dba98aa749631885106");
}

#[test]
fn a_spec_splits_at_the_last_colon_unless_a_slash_follows() {
    assert_eq!(
        split_spec("/images/alpine:3.20"),
        (std::path::Path::new("/images/alpine"), Some("3.20"))
    );
    assert_eq!(split_spec("/images/alpine"), (std::path::Path::new("/images/alpine"), None));
    assert_eq!(split_spec("./a:b/c"), (std::path::Path::new("./a:b/c"), None));
}

#[test]
fn layers_of_each_compression_unpack_and_the_top_wins() {
    let world = World::new(
        "compressions",
        &[
            Packed::gzip(&[Entry::file("etc/os", 0o644, "one"), Entry::file("gone", 0o644, "x")]),
            Packed::zstd(&[Entry::file("etc/os", 0o644, "two")]),
            Packed::plain(&[Entry::file("new", 0o644, "three")]),
        ],
    );
    let unpacked = world.unpack().unwrap();
    assert_eq!(unpacked.chain.len(), 3);
    assert_eq!(read(world.layer(&unpacked, 0).join("etc/os")), "one");
    assert_eq!(read(world.layer(&unpacked, 1).join("etc/os")), "two");
    let top = world.layer(&unpacked, 2);
    assert_eq!(read(top.join("etc/os")), "two");
    assert_eq!(read(top.join("gone")), "x");
    assert_eq!(read(top.join("new")), "three");
    assert!(!world.layer(&unpacked, 0).join("new").exists());
}

#[test]
fn every_finished_layer_is_read_only_and_no_partial_is_left() {
    let world = World::new("finished", &[Packed::gzip(&[Entry::file("a", 0o644, "a")])]);
    let unpacked = world.unpack().unwrap();
    assert!(world.store.is_read_only(&world.layer(&unpacked, 0)));
    let names: Vec<_> =
        fs::read_dir(world.out().join("layers")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, [std::ffi::OsString::from(&unpacked.chain[0])]);
}

#[test]
fn real_modes_are_forced_and_the_true_ones_are_recorded() {
    let world = World::new(
        "modes",
        &[Packed::gzip(&[
            Entry::dir("etc/", 0o755).owner(5, 6),
            Entry::file("etc/passwd", 0o644, "root").owner(1000, 100),
            Entry::dir("bin/", 0o755),
            Entry::file("bin/sh", 0o755, "#!"),
            Entry::file("bin/su", 0o4755, "su"),
            Entry::file("bin/odd", 0o601, "x"),
            Entry::dir("tmp/", 0o1777),
            Entry::dir("spool/", 0o2750),
        ])],
    );
    let layer = world.layer(&world.unpack().unwrap(), 0);
    let record =
        |path: &str| world.store.attribute(&layer.join(path), "user.containers.override_stat");
    assert_eq!(mode(&layer.join("etc")), 0o700);
    assert_eq!(mode(&layer.join("etc/passwd")), 0o600);
    assert_eq!(mode(&layer.join("bin/sh")), 0o700);
    assert_eq!(mode(&layer.join("bin/su")), 0o700);
    assert_eq!(mode(&layer.join("bin/odd")), 0o700);
    assert_eq!(mode(&layer.join("tmp")), 0o700);
    assert_eq!(record("etc").as_deref(), Some("5:6:0755:dir"));
    assert_eq!(record("etc/passwd").as_deref(), Some("1000:100:0644:file"));
    assert_eq!(record("bin/sh").as_deref(), Some("0:0:0755:file"));
    assert_eq!(record("bin/su").as_deref(), Some("0:0:4755:file"));
    assert_eq!(record("bin/odd").as_deref(), Some("0:0:0601:file"));
    assert_eq!(record("tmp").as_deref(), Some("0:0:1777:dir"));
    assert_eq!(record("spool").as_deref(), Some("0:0:2750:dir"));
}

#[test]
fn entries_get_the_time_of_their_headers_and_folders_get_theirs_after_their_contents() {
    let world = World::new(
        "times",
        &[Packed::gzip(&[
            Entry::dir("d/", 0o755).modified(1_000),
            Entry::file("d/f", 0o644, "f").modified(2_000),
            Entry::symlink("d/l", "f").modified(3_000),
            Entry::dir("d/e/", 0o755).modified(4_000),
            Entry::file("d/e/g", 0o755, "g").modified(5_000),
            Entry::hard_link("d/h", "d/f").modified(6_000),
        ])],
    );
    let layer = world.layer(&world.unpack().unwrap(), 0);
    let seconds = |path: &str| {
        world.store.times_set(&layer.join(path)).iter().map(Duration::as_secs).collect::<Vec<_>>()
    };
    assert_eq!(seconds("d/f"), [2_000]);
    assert_eq!(seconds("d/l"), [3_000]);
    assert_eq!(seconds("d/e/g"), [5_000]);
    assert_eq!(seconds("d/e"), [4_000]);
    assert_eq!(seconds("d"), [1_000]);
    // A hard link is the file it links to, whose own entry gave the time.
    assert!(seconds("d/h").is_empty());
    let order = world.store.paths_timed();
    let at = |path: &str| order.iter().position(|timed| *timed == layer.join(path)).unwrap();
    assert!(at("d/e/g") < at("d/e"));
    assert!(at("d/e") < at("d"));
}

#[test]
fn devices_and_pipes_become_empty_files_that_the_record_names() {
    let world = World::new(
        "special",
        &[Packed::gzip(&[
            Entry::dir("dev/", 0o755),
            Entry::device(b'3', "dev/null", 0o666, 1, 3),
            Entry::device(b'4', "dev/sda", 0o660, 8, 0).owner(0, 6),
            Entry::fifo("dev/log", 0o600),
        ])],
    );
    let layer = world.layer(&world.unpack().unwrap(), 0);
    let record =
        |path: &str| world.store.attribute(&layer.join(path), "user.containers.override_stat");
    for name in ["null", "sda", "log"] {
        let meta = fs::symlink_metadata(layer.join("dev").join(name)).unwrap();
        assert!(
            meta.is_file() && !meta.file_type().is_char_device() && !meta.file_type().is_fifo()
        );
        assert_eq!(meta.len(), 0);
        assert_eq!(meta.mode() & 0o7777, 0o600);
    }
    assert_eq!(record("dev/null").as_deref(), Some("0:0:0666:char-1-3"));
    assert_eq!(record("dev/sda").as_deref(), Some("0:6:0660:block-8-0"));
    assert_eq!(record("dev/log").as_deref(), Some("0:0:0600:pipe"));
}

#[test]
fn links_get_no_record_and_a_hard_link_shares_its_file() {
    let world = World::new(
        "links",
        &[Packed::gzip(&[
            Entry::dir("etc/", 0o755),
            Entry::file("etc/passwd", 0o644, "root"),
            Entry::symlink("etc/pw", "passwd"),
            Entry::hard_link("etc/passwd2", "etc/passwd"),
            Entry::hard_link("etc/passwd3", "/etc/passwd"),
        ])],
    );
    let layer = world.layer(&world.unpack().unwrap(), 0);
    assert_eq!(fs::read_link(layer.join("etc/pw")).unwrap(), PathBuf::from("passwd"));
    let inode = |name: &str| fs::symlink_metadata(layer.join(name)).unwrap().ino();
    assert_eq!(inode("etc/passwd"), inode("etc/passwd2"));
    assert_eq!(inode("etc/passwd"), inode("etc/passwd3"));
    assert!(world.store.attribute_names(&layer.join("etc/pw")).is_empty());
    assert!(world.store.attribute_names(&layer.join("etc/passwd2")).is_empty());
}

#[test]
fn the_root_folder_gets_the_archives_record_or_a_default() {
    let plain = World::new("root-default", &[Packed::gzip(&[Entry::file("a", 0o644, "a")])]);
    let layer = plain.layer(&plain.unpack().unwrap(), 0);
    let stat = |world: &World, path: &PathBuf| {
        world.store.attribute(path, "user.containers.override_stat")
    };
    assert_eq!(stat(&plain, &layer).as_deref(), Some("0:0:0755:dir"));

    let named = World::new(
        "root-named",
        &[Packed::gzip(&[Entry::dir("./", 0o750).owner(7, 8), Entry::file("a", 0o644, "a")])],
    );
    let layer = named.layer(&named.unpack().unwrap(), 0);
    assert_eq!(stat(&named, &layer).as_deref(), Some("7:8:0750:dir"));
}

/// An image with a file that has capabilities and other attributes.
fn attributed(name: &str) -> World {
    World::new(
        name,
        &[Packed::gzip(&[Entry::file("ping", 0o755, "ping")
            .xattr(
                "security.capability",
                &[1, 0, 0, 2, 0, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            )
            .xattr("trusted.overlay.opaque", b"y")
            .xattr("system.posix_acl_access", &[2, 0, 0, 0])
            .xattr("user.note", b"hello")
            .xattr("security.selinux", b"system_u:object_r:bin_t:s0")])],
    )
}

#[test]
fn root_keeps_the_attributes_but_selinux_and_access_lists() {
    let mut world = attributed("xattrs-root");
    world.store = Folders::of_root();
    let layer = world.layer(&world.unpack().unwrap(), 0);
    assert_eq!(
        world.store.attribute_names(&layer.join("ping")),
        [
            "security.capability",
            "trusted.overlay.opaque",
            "user.containers.override_stat",
            "user.note"
        ]
    );
    assert_eq!(world.store.attribute(&layer.join("ping"), "user.note").as_deref(), Some("hello"));
}

#[test]
fn a_person_unpacks_a_file_with_capabilities_and_it_has_none() {
    let world = attributed("xattrs-person");
    let layer = world.layer(&world.unpack().unwrap(), 0);
    assert_eq!(
        world.store.attribute_names(&layer.join("ping")),
        ["user.containers.override_stat", "user.note"]
    );
}

#[test]
fn folders_that_no_entry_made_are_recorded_as_roots_and_open_to_all() {
    let world = World::new("implied", &[Packed::gzip(&[Entry::file("a/b/f", 0o644, "f")])]);
    let layer = world.layer(&world.unpack().unwrap(), 0);
    for folder in ["a", "a/b"] {
        assert_eq!(
            world.store.attribute(&layer.join(folder), "user.containers.override_stat").as_deref(),
            Some("0:0:0755:dir"),
            "{folder}"
        );
    }
}

#[test]
fn an_unpack_waits_for_another_run_into_the_same_folder() {
    let world = World::new("locked", &[Packed::gzip(&[Entry::file("a", 0o644, "a")])]);
    let layers = world.out().join("layers");
    fs::create_dir_all(&layers).unwrap();
    let held = fs::File::open(&layers).unwrap();
    sysapi::fs::lock(&held, sysapi::fs::Lock::Exclusive, true).unwrap();
    std::thread::scope(|scope| {
        let run = scope.spawn(|| world.unpack().map(drop));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!run.is_finished() && world.store.log().is_empty());
        drop(held);
        run.join().unwrap().unwrap();
    });
}

#[test]
fn long_names_and_big_owner_numbers_from_extension_headers_are_read() {
    let pax_name = format!("{}/{}", "d".repeat(60), "p".repeat(60));
    let gnu_name = format!("{}/{}", "d".repeat(60), "g".repeat(60));
    let world = World::new(
        "long-names",
        &[Packed::gzip(&[
            Entry::dir(&"d".repeat(60), 0o755),
            Entry::file(&pax_name, 0o644, "pax").owner(4_000_000, 0),
            Entry::file(&gnu_name, 0o644, "gnu").gnu_long(),
        ])],
    );
    let layer = world.layer(&world.unpack().unwrap(), 0);
    assert_eq!(read(layer.join(&pax_name)), "pax");
    assert_eq!(read(layer.join(&gnu_name)), "gnu");
    let stat = world.store.attribute(&layer.join(&pax_name), "user.containers.override_stat");
    assert_eq!(stat.as_deref(), Some("4000000:0:0644:file"));
}

#[test]
fn a_whiteout_removes_the_name_from_the_layers_below() {
    let world = World::new(
        "whiteout",
        &[
            Packed::gzip(&[
                Entry::dir("d/", 0o755),
                Entry::file("d/old", 0o644, "old"),
                Entry::file("d/keep", 0o644, "keep"),
                Entry::dir("tree/", 0o755),
                Entry::file("tree/leaf", 0o644, "leaf"),
            ]),
            Packed::gzip(&[
                Entry::file("d/.wh.old", 0o644, ""),
                Entry::file(".wh.tree", 0o644, ""),
            ]),
        ],
    );
    let unpacked = world.unpack().unwrap();
    let top = world.layer(&unpacked, 1);
    assert!(!top.join("d/old").exists());
    assert!(!top.join("d/.wh.old").exists());
    assert!(!top.join("tree").exists());
    assert!(top.join("d/keep").exists());
    let below = world.layer(&unpacked, 0);
    assert!(below.join("d/old").exists() && below.join("tree/leaf").exists());
}

#[test]
fn an_opaque_folder_keeps_only_what_its_own_layer_made() {
    let world = World::new(
        "opaque",
        &[
            Packed::gzip(&[
                Entry::dir("d/", 0o755),
                Entry::file("d/a", 0o644, "a"),
                Entry::dir("d/sub/", 0o755),
                Entry::file("d/sub/b", 0o644, "b"),
                Entry::file("other", 0o644, "o"),
            ]),
            Packed::gzip(&[
                Entry::dir("d/", 0o755),
                Entry::file("d/c", 0o644, "c"),
                Entry::file("d/.wh..wh..opq", 0o644, ""),
                Entry::file("d/deep/er/f", 0o644, "f"),
            ]),
        ],
    );
    let unpacked = world.unpack().unwrap();
    let top = world.layer(&unpacked, 1);
    let mut names: Vec<_> = fs::read_dir(top.join("d"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["c", "deep"]);
    assert!(top.join("d/deep/er/f").exists());
    assert!(top.join("other").exists());
}

#[test]
fn a_file_and_a_folder_replace_each_other_without_touching_the_layer_below() {
    let world = World::new(
        "replace",
        &[
            Packed::gzip(&[
                Entry::file("a", 0o644, "file"),
                Entry::dir("d/", 0o755),
                Entry::file("d/x", 0o644, "x"),
                Entry::symlink("l", "a"),
            ]),
            Packed::gzip(&[
                Entry::dir("a/", 0o755),
                Entry::file("a/b", 0o644, "b"),
                Entry::file("d", 0o644, "now a file"),
                Entry::file("l", 0o644, "now a file too"),
            ]),
        ],
    );
    let unpacked = world.unpack().unwrap();
    let top = world.layer(&unpacked, 1);
    assert_eq!(read(top.join("a/b")), "b");
    assert_eq!(read(top.join("d")), "now a file");
    assert_eq!(read(top.join("l")), "now a file too");
    let below = world.layer(&unpacked, 0);
    assert_eq!(read(below.join("a")), "file");
    assert_eq!(read(below.join("d/x")), "x");
}

#[test]
fn a_symbolic_link_in_a_path_is_followed_inside_the_layer() {
    let world = World::new(
        "inside",
        &[Packed::gzip(&[
            Entry::dir("real/", 0o755),
            Entry::dir("x/", 0o755),
            Entry::symlink("x/via", "../real"),
            Entry::file("x/via/f", 0o644, "f"),
            Entry::hard_link("copy", "x/via/f"),
        ])],
    );
    let layer = world.layer(&world.unpack().unwrap(), 0);
    assert_eq!(read(layer.join("real/f")), "f");
    assert_eq!(read(layer.join("copy")), "f");
}

#[test]
fn paths_that_leave_the_layer_are_refused_and_leave_no_layer() {
    // Links on the way are followed as if the layer were the root, so
    // they lead nowhere outside it (tests/layer.rs); names and hard links
    // that leave it are refused.
    let cases: [(&str, Vec<Entry>, &str); 5] = [
        ("dotdot", vec![Entry::file("../evil", 0o644, "x")], "outside the layer's folder"),
        (
            "deep-dotdot",
            vec![Entry::file("a/../../evil", 0o644, "x")],
            "outside the layer's folder",
        ),
        ("hard-link-out", vec![Entry::hard_link("h", "../outside")], "outside the layer's folder"),
        (
            "hard-link-through-link",
            vec![Entry::symlink("abs", "/etc"), Entry::hard_link("h", "abs/passwd")],
            "a hard link to abs/passwd, which the layer's folder does not hold",
        ),
        ("hard-link-missing", vec![Entry::hard_link("h", "nothing")], "does not hold"),
    ];
    for (name, entries, expected) in cases {
        let world = World::new(name, &[Packed::gzip(&entries)]);
        let why = error_of(&world);
        assert!(why.contains(expected), "{name}: {why}");
        let left: Vec<_> = fs::read_dir(world.out().join("layers")).unwrap().collect();
        assert!(left.is_empty(), "{name}: {left:?}");
        assert!(!world.scratch.path().join("evil").exists());
    }
}

#[test]
fn a_file_cannot_be_the_archives_root() {
    let world = World::new("root-file", &[Packed::gzip(&[Entry::file("./", 0o644, "x")])]);
    assert!(error_of(&world).contains("root is not a folder"));
}

#[test]
fn a_blob_with_the_wrong_digest_or_size_is_refused_before_anything_is_made() {
    let world = World::new("tampered", &[Packed::gzip(&[Entry::file("a", 0o644, "a")])]);
    let blob = &world.built.layer_blobs[0];
    let mut bytes = fs::read(blob).unwrap();
    bytes[12] ^= 1;
    fs::write(blob, &bytes).unwrap();
    let why = error_of(&world);
    assert!(why.contains("its digest is not sha256:"), "{why}");
    assert!(fs::read_dir(world.out().join("layers")).unwrap().next().is_none());

    bytes.push(0);
    fs::write(blob, &bytes).unwrap();
    assert!(error_of(&world).contains("but the manifest says"));
}

#[test]
fn a_manifest_with_the_wrong_digest_is_refused() {
    let world = World::new("manifest", &[Packed::gzip(&[Entry::file("a", 0o644, "a")])]);
    let index = fs::read_to_string(world.scratch.path().join("layout/index.json")).unwrap();
    let digest = index.split("sha256:").nth(1).unwrap().split('"').next().unwrap();
    let path = world.scratch.path().join("layout/blobs/sha256").join(digest);
    let mut text = fs::read_to_string(&path).unwrap();
    text = text.replace("\"schemaVersion\":2", "\"schemaVersion\":3");
    fs::write(&path, text).unwrap();
    assert!(error_of(&world).contains("its digest is not"));
}

#[test]
fn a_tar_that_is_not_the_diff_id_is_refused() {
    let mut layer = Packed::gzip(&[Entry::file("a", 0o644, "a")]);
    layer.claimed_diff_id = Some(format!("sha256:{}", "0".repeat(64)));
    let world = World::new("diff-id", &[layer]);
    let why = error_of(&world);
    assert!(why.contains("not the diff id"), "{why}");
    assert!(fs::read_dir(world.out().join("layers")).unwrap().next().is_none());
}

#[test]
fn a_layer_media_type_hull_does_not_read_is_refused() {
    let mut layer = Packed::plain(&[Entry::file("a", 0o644, "a")]);
    layer.media_type = "application/vnd.oci.image.layer.v1.tar+bzip2";
    let world = World::new("media-type", &[layer]);
    assert!(error_of(&world).contains("not a layer media type hull reads"));
}

#[test]
fn docker_manifests_and_layers_are_read() {
    let scratch = Scratch::new("docker");
    fs::create_dir(scratch.path().join("layout")).unwrap();
    let layers = [Packed::gzip(&[Entry::file("a", 0o644, "docker")])];
    let image = Image { tag: Some("v1"), architecture: "amd64", docker: true, layers: &layers };
    layout(&scratch.path().join("layout"), &[image]);
    let spec = format!("{}:v1", scratch.path().join("layout").display());
    let store = Folders::new();
    let unpacked = unpack(&store, &spec, &scratch.path().join("out")).unwrap();
    let file = scratch.path().join("out/layers").join(&unpacked.chain[0]).join("a");
    assert_eq!(read(file), "docker");
}

#[test]
fn the_tag_chooses_the_image_and_no_tag_needs_a_single_one() {
    let scratch = Scratch::new("tags");
    let layout_dir = scratch.path().join("layout");
    fs::create_dir(&layout_dir).unwrap();
    let one = [Packed::gzip(&[Entry::file("which", 0o644, "one")])];
    let two = [Packed::gzip(&[Entry::file("which", 0o644, "two")])];
    let images = [
        Image { tag: Some("one"), architecture: "amd64", docker: false, layers: &one },
        Image {
            tag: Some("registry.example/app:two"),
            architecture: "amd64",
            docker: false,
            layers: &two,
        },
    ];
    layout(&layout_dir, &images);
    let store = Folders::new();
    let out = scratch.path().join("out");
    let top = |tag: &str| {
        let unpacked = unpack(&store, &format!("{}:{tag}", layout_dir.display()), &out).unwrap();
        read(out.join("layers").join(unpacked.top()).join("which"))
    };
    assert_eq!(top("one"), "one");
    assert_eq!(top("two"), "two");
    let why = unpack(&store, &layout_dir.display().to_string(), &out).unwrap_err().to_string();
    assert!(why.contains("name one as LAYOUT:TAG"), "{why}");
    let why =
        unpack(&store, &format!("{}:three", layout_dir.display()), &out).unwrap_err().to_string();
    assert!(why.contains("no image tagged three"), "{why}");
}

#[test]
fn an_image_for_another_processor_is_refused() {
    let scratch = Scratch::new("arch");
    fs::create_dir(scratch.path().join("layout")).unwrap();
    let layers = [Packed::gzip(&[Entry::file("a", 0o644, "a")])];
    let image = Image { tag: None, architecture: "arm64", docker: false, layers: &layers };
    layout(&scratch.path().join("layout"), &[image]);
    let spec = scratch.path().join("layout").display().to_string();
    let why = unpack(&Folders::new(), &spec, &scratch.path().join("out")).unwrap_err().to_string();
    assert!(why.contains("linux/amd64"), "{why}");
}

#[test]
fn a_folder_that_is_not_btrfs_is_refused_with_the_designs_words() {
    let mut world = World::new("not-btrfs", &[Packed::gzip(&[Entry::file("a", 0o644, "a")])]);
    world.store = Folders::not_btrfs();
    let why = error_of(&world);
    assert_eq!(
        why,
        format!(
            "{}: Hull's layers need a Btrfs folder; your home is on Btrfs by default",
            world.out().display()
        )
    );
}

#[test]
fn a_partial_layer_is_removed_and_made_again() {
    let world = World::new("partial", &[Packed::gzip(&[Entry::file("a", 0o644, "right")])]);
    let id = world.built.diff_ids[0].strip_prefix("sha256:").unwrap().to_string();
    let partial = world.out().join("layers").join(format!("{id}.partial"));
    fs::create_dir_all(world.out().join("layers")).unwrap();
    world.store.make_subvolume(&partial).unwrap();
    fs::write(partial.join("junk"), "half").unwrap();
    let unpacked = world.unpack().unwrap();
    assert!(!partial.exists());
    let layer = world.layer(&unpacked, 0);
    assert_eq!(read(layer.join("a")), "right");
    assert!(!layer.join("junk").exists());
}

#[test]
fn a_layer_already_unpacked_is_used_as_it_is() {
    let world = World::new(
        "reuse",
        &[
            Packed::gzip(&[Entry::file("a", 0o644, "a")]),
            Packed::zstd(&[Entry::file("b", 0o644, "b")]),
        ],
    );
    let first = world.unpack().unwrap();
    assert_eq!(
        world.store.log(),
        ["make", "snapshot read-only", "remove", "snapshot", "snapshot read-only", "remove"]
    );
    world.store.clear_log();
    // The blobs are not read for a layer that is there.
    for blob in &world.built.layer_blobs {
        fs::remove_file(blob).unwrap();
    }
    let second = world.unpack().unwrap();
    assert_eq!(first, second);
    assert!(world.store.log().is_empty());
}

#[test]
fn an_image_that_shares_its_first_layer_reuses_it() {
    let scratch = Scratch::new("shared");
    let layout_dir = scratch.path().join("layout");
    fs::create_dir(&layout_dir).unwrap();
    let image = |top: &str| {
        vec![
            Packed::gzip(&[Entry::file("base", 0o644, "base")]),
            Packed::gzip(&[Entry::file(top, 0o644, top)]),
        ]
    };
    let (first, second) = (image("x"), image("y"));
    let images = [
        Image { tag: Some("x"), architecture: "amd64", docker: false, layers: &first },
        Image { tag: Some("y"), architecture: "amd64", docker: false, layers: &second },
    ];
    layout(&layout_dir, &images);
    let store = Folders::new();
    let out = scratch.path().join("out");
    let x = unpack(&store, &format!("{}:x", layout_dir.display()), &out).unwrap();
    store.clear_log();
    let y = unpack(&store, &format!("{}:y", layout_dir.display()), &out).unwrap();
    assert_eq!(x.chain[0], y.chain[0]);
    assert_ne!(x.chain[1], y.chain[1]);
    assert_eq!(store.log(), ["snapshot", "snapshot read-only", "remove"]);
}

#[test]
fn a_container_is_a_writable_snapshot_of_the_top_layer_and_goes_away() {
    let world = World::new(
        "container",
        &[
            Packed::gzip(&[Entry::file("a", 0o644, "a")]),
            Packed::gzip(&[Entry::file("b", 0o644, "b")]),
        ],
    );
    let unpacked = world.unpack().unwrap();
    let path = create_container(&world.store, &world.out(), unpacked.top(), "web").unwrap();
    assert_eq!(path, world.out().join("containers/web"));
    assert!(!world.store.is_read_only(&path));
    assert_eq!(read(path.join("b")), "b");
    assert_eq!(
        world.store.attribute(&path.join("b"), "user.containers.override_stat").as_deref(),
        Some("0:0:0644:file")
    );
    remove_container(&world.store, &world.out(), "web").unwrap();
    assert!(!path.exists());
    assert!(world.layer(&unpacked, 1).exists());
}

#[test]
fn removing_a_container_that_is_open_says_it_is_in_use() {
    let world = World::new("in-use", &[Packed::gzip(&[Entry::file("a", 0o644, "a")])]);
    let unpacked = world.unpack().unwrap();
    let path = create_container(&world.store, &world.out(), unpacked.top(), "db").unwrap();
    world.store.hold_open(&path);
    let error = remove_container(&world.store, &world.out(), "db").unwrap_err();
    assert!(matches!(error, Error::InUse(_)));
    assert_eq!(
        error.to_string(),
        format!(
            "{}: in use; stop the container that runs from it, then remove it again",
            path.display()
        )
    );
    assert!(path.exists());
}

#[test]
fn a_container_name_cannot_leave_the_containers_folder() {
    let world = World::new("names", &[Packed::gzip(&[Entry::file("a", 0o644, "a")])]);
    for id in ["", "..", "../x", "a/b", ".hidden"] {
        assert!(remove_container(&world.store, &world.out(), id).is_err(), "{id}");
    }
}

#[test]
fn gzip_members_one_after_the_other_read_as_one_stream() {
    let first = Packed::gzip(&[Entry::file("a", 0o644, "a")]).tar;
    let (head, tail) = first.split_at(512);
    let mut joined = support::compressed(head, Compression::Gzip);
    joined.extend(support::compressed(tail, Compression::Gzip));
    let mut out = Vec::new();
    let mut reader =
        super::compress::reader(std::io::Cursor::new(joined), Compression::Gzip).unwrap();
    std::io::Read::read_to_end(&mut reader, &mut out).unwrap();
    assert_eq!(out, first);
}
