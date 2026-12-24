// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The image reader against images a fake checkpoint wrote, each file
//! changed byte by byte: never a panic, and every failure names its file.

use std::fs;
use std::path::Path;

use super::*;
use crate::hull::checkpoint::tests::{chain_image, read_and_restore, small_image};

fn open(path: &Path) -> Dir {
    Dir::open(path.to_str().unwrap()).unwrap()
}

/// The next number of a xorshift generator, so that a failure comes back
/// the same each run.
fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// Whether `why` starts with the name of an image's file.
fn names_a_file(why: &str) -> bool {
    let file = why.split(':').next().unwrap_or_default();
    [".json", ".rec", ".img"].iter().any(|end| file.ends_with(end)) && !file.contains(' ')
}

#[test]
fn a_range_parts_at_the_ends_of_the_mappings_that_hold_it() {
    let region = |start, end| Region {
        start,
        end,
        rights: 3,
        offset: 0,
        token: 0,
        kind: Mapping::PrivateAnonymous,
        flags: 0,
        path: None,
        name: None,
        runs: Vec::new(),
    };
    let regions = [region(10, 20), region(20, 30), region(40, 50)];
    let parts = |start, end| -> Vec<(u64, u64, Option<u64>)> {
        stretches(&regions, start, end)
            .map(|(start, end, held)| (start, end, held.map(|region| region.start)))
            .collect()
    };
    assert_eq!(parts(12, 18), [(12, 18, Some(10))]);
    assert_eq!(parts(20, 20), []);
    assert_eq!(
        parts(5, 60),
        [
            (5, 10, None),
            (10, 20, Some(10)),
            (20, 30, Some(20)),
            (30, 40, None),
            (40, 50, Some(40)),
            (50, 60, None)
        ]
    );
}

#[test]
fn a_parent_in_the_images_own_folder_or_past_the_longest_chain_is_refused() {
    let own = small_image("chain-own");
    let other = small_image("chain-other");
    check_chain(&open(&own), &[open(&other)]).unwrap();
    // The folder by another path, itself or as a parent's parent.
    let again = own.join("..").join(own.file_name().unwrap());
    for parents in [vec![open(&again)], vec![open(&other), open(&again)]] {
        let why = check_chain(&open(&own), &parents).unwrap_err();
        assert!(why.starts_with("it is the folder of --image-path"), "{why}");
    }
    let parents = |count| -> Vec<Dir> { (0..count).map(|_| open(&other)).collect() };
    check_chain(&open(&own), &parents(CHAIN_MAX)).unwrap();
    let why = check_chain(&open(&own), &parents(CHAIN_MAX + 1)).unwrap_err();
    assert_eq!(why, "with it the image has more than 16 parent images");
}

#[test]
fn an_image_reads_back_whole() {
    let dir = small_image("image-whole");
    let image = Image::read(&open(&dir)).unwrap();
    assert_eq!(image.header.format, FORMAT);
    assert_eq!(image.processes.len(), 1);
    assert_eq!(image.processes[0].threads.len(), 1);
    assert_eq!(image.processes[0].memory.regions.len(), 2);
    assert_eq!(image.files.len(), 2);
    assert_eq!(image.files[0].holders, [Holder { process: 1, fd: 3 }]);
    let netlink = file_record(&image.files[1]).unwrap();
    assert_eq!(image.linuxd.socket_of(&netlink), Some(1));
    assert!(image.process(1).is_some() && image.process(2).is_none());
}

#[test]
fn no_byte_truncated_grown_or_flipped_panics_the_reader() {
    let source = small_image("image-fuzz");
    let work =
        source.with_file_name(format!("{}-work", source.file_name().unwrap().to_string_lossy()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).unwrap();
    let mut names: Vec<String> = fs::read_dir(&source)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in &names {
        fs::copy(source.join(name), work.join(name)).unwrap();
    }
    let dir = open(&work);
    Image::read(&dir).unwrap();
    let mut seed = 0x5eed_cafe_u64;
    let read = names.iter().filter(|name| {
        let extension = Path::new(name).extension().and_then(std::ffi::OsStr::to_str);
        matches!(extension, Some("json" | "rec"))
    });
    let mut tried = 0;
    for name in read {
        let original = fs::read(source.join(name)).unwrap();
        for at in 0..original.len() {
            let truncated = original[..at].to_vec();
            let mut grown = original.clone();
            grown.insert(at, next(&mut seed).to_le_bytes()[0]);
            let mut flipped = original.clone();
            flipped[at] ^= 1 << (next(&mut seed) % 8);
            for bytes in [truncated, grown, flipped] {
                fs::write(work.join(name), &bytes).unwrap();
                match Image::read(&dir) {
                    Err(why) => assert!(names_a_file(&why), "{name} changed at {at}: {why}"),
                    // What the reader takes, a restore takes or refuses.
                    Ok(_) => drop(read_and_restore(&work, None)),
                }
                tried += 1;
            }
        }
        fs::write(work.join(name), &original).unwrap();
    }
    assert!(tried > 3000, "{tried}");
}

/// The places of the numbers in `value`, as JSON pointers.
fn numbers(value: &serde_json::Value, at: &str, found: &mut Vec<String>) {
    match value {
        serde_json::Value::Number(_) => found.push(at.to_string()),
        serde_json::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                numbers(item, &format!("{at}/{index}"), found);
            }
        }
        serde_json::Value::Object(fields) => {
            for (name, field) in fields {
                numbers(field, &format!("{at}/{name}"), found);
            }
        }
        _ => {}
    }
}

#[test]
fn no_number_of_a_chains_memory_at_its_edges_panics_the_reader_or_a_restore() {
    // A chain whose restore maps shared memory twice, makes a memory file
    // no process holds and takes a fork's pages from the parent: each of
    // those sums an image's numbers.
    let (dir, parent) = chain_image("memory-edges");
    read_and_restore(&dir, Some(&parent)).unwrap();
    let edges = [0, 1, PAGE_SIZE - 1, PAGE_SIZE, 1 << 63, u64::MAX - PAGE_SIZE + 1, u64::MAX];
    let mut tried = 0;
    for folder in [&dir, &parent] {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("memory-"))
            .collect();
        names.sort();
        for name in names {
            let path = folder.join(&name);
            let original = fs::read(&path).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&original).unwrap();
            let mut places = Vec::new();
            numbers(&value, "", &mut places);
            for place in &places {
                for edge in edges {
                    let mut changed = value.clone();
                    *changed.pointer_mut(place).unwrap() = edge.into();
                    fs::write(&path, serde_json::to_vec(&changed).unwrap()).unwrap();
                    if let Err(why) = read_and_restore(&dir, Some(&parent)) {
                        assert!(!why.is_empty(), "{name} {place} = {edge:#x}");
                    }
                    tried += 1;
                }
            }
            fs::write(&path, &original).unwrap();
        }
    }
    assert!(tried > 500, "{tried}");
}

#[test]
fn a_pages_file_shorter_than_its_runs_is_refused() {
    let dir = small_image("image-short-pages");
    let pages = dir.join(pages_name(1));
    let bytes = fs::read(&pages).unwrap();
    fs::write(&pages, &bytes[..bytes.len() - PAGE_SIZE as usize]).unwrap();
    let why = Image::read(&open(&dir)).unwrap_err();
    assert!(why.starts_with("memory-1.json: the run at"), "{why}");
    fs::write(&pages, &bytes[..bytes.len() - 1]).unwrap();
    let why = Image::read(&open(&dir)).unwrap_err();
    assert!(why.ends_with("are not whole pages"), "{why}");
}

#[test]
fn a_parent_other_than_a_folder_beside_the_image_is_refused() {
    let dir = small_image("image-parent-path");
    let path = dir.join(HEADER);
    let original = fs::read(&path).unwrap();
    for parent in ["/images/parent", "../a/b", "..", "../..", "../", "../.", "parent", "./../a"] {
        let mut header: serde_json::Value = serde_json::from_slice(&original).unwrap();
        header["parent"] = parent.into();
        fs::write(&path, serde_json::to_vec(&header).unwrap()).unwrap();
        assert_eq!(
            Image::read(&open(&dir)).unwrap_err(),
            format!("hull.json: its parent {parent:?} is not ../NAME, a folder beside the image's")
        );
    }
    assert!(is_sibling("../pre-checkpoint") && is_sibling("../..."));
}

#[test]
fn a_network_setting_no_bundle_may_set_is_refused() {
    let dir = small_image("image-settings");
    let path = dir.join(HEADER);
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let cases = [
        ("ip_unprivileged_port_start", "65536", "is \"65536\", which no bundle's linux.sysctl"),
        ("ip_local_port_range", "0\t10", "is \"0\\t10\", which no bundle's linux.sysctl"),
        ("ip_forward", "2", "is \"2\", which no bundle's linux.sysctl may set"),
        ("ping_group_range", "1", "is \"1\", which no bundle's linux.sysctl may set"),
        ("somaxconn", "1", "\"somaxconn\" is not one Hull sets"),
    ];
    for (name, value, said) in cases {
        let mut header = original.clone();
        header["settings"] = serde_json::json!([{"name": name, "value": value}]);
        fs::write(&path, serde_json::to_vec(&header).unwrap()).unwrap();
        let why = Image::read(&open(&dir)).unwrap_err();
        assert!(why.starts_with("hull.json: its network setting ") && why.contains(said), "{why}");
    }
}

#[test]
fn a_newer_format_is_refused_by_its_number() {
    let dir = small_image("image-newer");
    let path = dir.join(HEADER);
    let mut header: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    header["format"] = 2.into();
    header["lazy"] = true.into();
    fs::write(&path, serde_json::to_vec(&header).unwrap()).unwrap();
    assert_eq!(
        Image::read(&open(&dir)).unwrap_err(),
        "hull.json: the image is of format 2, which a newer Hull writes; this one reads format 1"
    );
    header["format"] = 0.into();
    header.as_object_mut().unwrap().remove("lazy");
    fs::write(&path, serde_json::to_vec(&header).unwrap()).unwrap();
    assert_eq!(Image::read(&open(&dir)).unwrap_err(), "hull.json: format 0 is no format");
}

#[test]
fn a_tree_out_of_order_is_refused() {
    let entry =
        |pid: u32, parent: u32| ProcessEntry { pid, parent, threads: vec![pid], machine: 9 };
    assert!(check_tree(&[entry(1, 0), entry(2, 1), entry(3, 2)]).is_ok());
    assert_eq!(
        check_tree(&[entry(1, 0), entry(3, 2), entry(2, 1)]).unwrap_err(),
        "process 3's parent 2 does not come before it"
    );
    assert_eq!(
        check_tree(&[entry(1, 0), entry(4, 0)]).unwrap_err(),
        "process 4's parent is outside the container"
    );
    assert_eq!(
        check_tree(&[entry(2, 0)]).unwrap_err(),
        "process 2's parent is outside the container"
    );
    assert_eq!(
        check_tree(&[entry(1, 0), entry(1, 0)]).unwrap_err(),
        "process 1 is not a number a process may have, or is twice"
    );
}

#[test]
fn a_parent_is_a_pre_dump_of_the_same_container() {
    let dir = small_image("image-parent");
    let mut header = read_header(&open(&dir)).unwrap();
    assert_eq!(
        check_parent("checkpoint-test", &header).unwrap_err(),
        "the parent image is no pre-dump"
    );
    header.options.pre_dump = true;
    assert!(check_parent("checkpoint-test", &header).is_ok());
    assert_eq!(
        check_parent("other", &header).unwrap_err(),
        "the parent image is of container checkpoint-test, and this one other"
    );
}
