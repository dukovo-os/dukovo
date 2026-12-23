// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `hull image flaws` on image folders made in a temporary folder
//! and OSV exports made in memory: no test reaches the network.
//!
//! The advisories are small and hand-made, in the shape of OSV's own: an
//! Alpine one names the origin package for each release with an
//! `ECOSYSTEM` range, a Debian one the source package, as the real exports
//! checked for ADR 0647 do.

use std::cell::Cell;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use dkv::zip::{Input, Writer};

use super::*;

/// A folder of the test's own, removed after it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("hull-flaws-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn put(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const ALPINE_OS_RELEASE: &str = "NAME=\"Alpine Linux\"\nID=alpine\nVERSION_ID=3.22.1\n";
const ALPINE_DATABASE: &str = "P:libcurl\nV:8.14.1-r1\no:curl\n\nP:busybox\nV:1.37.0-r18\n\nP:musl\nV:1.2.5-r10\n\nP:zlib\nV:1.3.1-r2\n\n";
const DEBIAN_OS_RELEASE: &str =
    "PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nID=debian\nVERSION_ID=\"13\"\n";
const DEBIAN_STATUS: &str = "Package: libc6\nStatus: install ok installed\nSource: glibc (2.41-12)\nVersion: 2.41-12+b1\n\nPackage: libc-bin\nStatus: install ok installed\nSource: glibc (2.41-12)\nVersion: 2.41-12+b1\n\nPackage: bash\nStatus: install ok installed\nVersion: 5.2.37-2\n\nPackage: old\nStatus: deinstall ok config-files\nVersion: 1.0-1\n\n";

/// The image whose root folder is `folder`, as the caller's own store has it.
fn read_image(folder: &Path) -> Result<Image, String> {
    super::read_image(&open_root(&Store::Own, folder)?)
}

fn alpine_image() -> Scratch {
    let image = Scratch::new("alpine");
    image.put("etc/os-release", ALPINE_OS_RELEASE);
    image.put("lib/apk/db/installed", ALPINE_DATABASE);
    image
}

/// An OSV export with the files `files` holds, as a zip.
fn export(files: &[(&str, String)]) -> Vec<u8> {
    let mut writer = Writer::new(Vec::new());
    for (path, text) in files {
        writer.add(&Input { path, executable: false, data: text.as_bytes() }).unwrap();
    }
    writer.finish().unwrap()
}

fn advisory(id: &str, ecosystem: &str, package: &str, fixed: Option<&str>, score: &str) -> String {
    let fixed = fixed.map_or(String::new(), |f| format!(r#", {{"fixed": "{f}"}}"#));
    let severity = if score.is_empty() {
        String::new()
    } else {
        format!(r#""severity": [{{"type": "CVSS_V3", "score": "{score}"}}],"#)
    };
    format!(
        r#"{{"id": "{id}", "upstream": ["{}"], "summary": "A flaw in {package}.", {severity}
           "affected": [{{"package": {{"name": "{package}", "ecosystem": "{ecosystem}"}},
             "ranges": [{{"type": "ECOSYSTEM", "events": [{{"introduced": "0"}}{fixed}]}}]}}]}}"#,
        id.replace("ALPINE-", "").replace("DEBIAN-", "")
    )
}

const CRITICAL: &str = "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H";
const MEDIUM: &str = "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:L";

fn alpine_export() -> Vec<u8> {
    export(&[
        (
            "ALPINE-CVE-2026-0001.json",
            advisory("ALPINE-CVE-2026-0001", "Alpine:v3.22", "curl", Some("8.14.1-r4"), CRITICAL),
        ),
        (
            "ALPINE-CVE-2026-0002.json",
            advisory("ALPINE-CVE-2026-0002", "Alpine:v3.22", "curl", Some("8.14.1-r10"), MEDIUM),
        ),
        (
            "ALPINE-CVE-2026-0003.json",
            advisory("ALPINE-CVE-2026-0003", "Alpine:v3.22", "zlib", Some("1.3.1-r2"), MEDIUM),
        ),
        (
            "ALPINE-CVE-2026-0004.json",
            advisory("ALPINE-CVE-2026-0004", "Alpine:v3.21", "busybox", None, MEDIUM),
        ),
        (
            "ALPINE-CVE-2026-0005.json",
            advisory("ALPINE-CVE-2026-0005", "Alpine:v3.22", "musl", None, ""),
        ),
    ])
}

fn copy(made: u64) -> Copy {
    Copy {
        path: PathBuf::from("/cache/Alpine.zip"),
        made: UNIX_EPOCH + Duration::from_secs(made),
        not_fetched: None,
    }
}

#[test]
fn an_alpine_images_packages_are_matched_by_origin_and_release() {
    let image = read_image(alpine_image().path()).unwrap();
    assert_eq!(image.release.ecosystem, "Alpine:v3.22");
    assert_eq!(image.packages.len(), 4);
    let report = check(&image, alpine_export().as_slice()).unwrap();
    assert_eq!(report.packages, 4);
    assert_eq!(report.advisories, 5);
    assert!(report.unreadable.is_empty());
    // zlib's fix is the installed version; busybox's advisory is another
    // release's.
    let found: Vec<(&str, Vec<&str>)> = report
        .rows
        .iter()
        .map(|r| (r.source.as_str(), r.findings.iter().map(|f| f.id.as_str()).collect()))
        .collect();
    assert_eq!(
        found,
        [
            ("curl", vec!["ALPINE-CVE-2026-0001", "ALPINE-CVE-2026-0002"]),
            ("musl", vec!["ALPINE-CVE-2026-0005"]),
        ]
    );
    assert_eq!(report.rows[0].installed, ["libcurl"]);
    assert_eq!(report.rows[0].version, "8.14.1-r1");
    // The newest fix of the two, by apk's order: r10 is after r4.
    assert_eq!(
        flaws::fixed_in(&report.ecosystem, &report.rows[0].findings).as_deref(),
        Some("8.14.1-r10")
    );
}

#[test]
fn the_table_names_the_package_its_fix_its_severity_and_its_advisories() {
    let image = read_image(alpine_image().path()).unwrap();
    let report = check(&image, alpine_export().as_slice()).unwrap();
    let shown = text(&copy(1_793_000_000), &report);
    assert_eq!(
        shown,
        "Alpine:v3.22: 2 of 4 source packages have known flaws, by OSV's list of 2026-10-26.\n\
         PACKAGE         VERSION    FIXED       SEVERITY  ADVISORIES\n\
         curl (libcurl)  8.14.1-r1  8.14.1-r10  critical  ALPINE-CVE-2026-0001, ALPINE-CVE-2026-0002\n\
         musl            1.2.5-r10  -           unknown   ALPINE-CVE-2026-0005\n"
    );
}

#[test]
fn an_image_with_no_known_flaws_says_so() {
    let image = read_image(alpine_image().path()).unwrap();
    let empty = export(&[("README.json", "{\"id\": \"X\", \"affected\": []}".into())]);
    let report = check(&image, empty.as_slice()).unwrap();
    assert!(report.rows.is_empty());
    assert_eq!(
        text(&copy(1_793_000_000), &report),
        "No known flaws in 4 source packages of Alpine:v3.22, by OSV's list of 2026-10-26.\n"
    );
}

#[test]
fn the_json_holds_each_package_with_its_advisories() {
    let image = read_image(alpine_image().path()).unwrap();
    let report = check(&image, alpine_export().as_slice()).unwrap();
    let mut copy = copy(1_793_000_000);
    copy.not_fetched = Some("no route to host".into());
    let line = json::line(&document("alpine:3.22", &copy, &report)).unwrap();
    json::assert_golden(&line, include_str!("../../../tests/json/image-flaws.json"));
}

#[test]
fn a_debian_image_is_matched_by_source_package_and_its_version() {
    let image = Scratch::new("debian");
    // The usual Debian layout: etc/os-release is a link, which is not
    // followed, and usr/lib/os-release is the file.
    image.put("usr/lib/os-release", DEBIAN_OS_RELEASE);
    fs::create_dir_all(image.path().join("etc")).unwrap();
    symlink("../usr/lib/os-release", image.path().join("etc/os-release")).unwrap();
    image.put("var/lib/dpkg/status", DEBIAN_STATUS);
    let image = read_image(image.path()).unwrap();
    assert_eq!(image.release.ecosystem, "Debian:13");
    assert_eq!(image.packages.len(), 3);
    let zip = export(&[
        (
            "DEBIAN-CVE-2026-0010.json",
            advisory("DEBIAN-CVE-2026-0010", "Debian:13", "glibc", Some("2.41-13"), ""),
        ),
        (
            "DEBIAN-CVE-2026-0011.json",
            advisory("DEBIAN-CVE-2026-0011", "Debian:13", "bash", Some("5.2.37-2"), ""),
        ),
        (
            "DEBIAN-CVE-2026-0012.json",
            advisory("DEBIAN-CVE-2026-0012", "Debian:12", "bash", None, ""),
        ),
    ]);
    let report = check(&image, zip.as_slice()).unwrap();
    assert_eq!(report.rows.len(), 1);
    let row = &report.rows[0];
    assert_eq!((row.source.as_str(), row.version.as_str()), ("glibc", "2.41-12"));
    assert_eq!(row.installed, ["libc-bin", "libc6"]);
    assert_eq!(package_column(row), "glibc (libc-bin, libc6)");
}

#[test]
fn a_distroless_image_keeps_its_packages_in_status_d() {
    let image = Scratch::new("distroless");
    image.put("etc/os-release", DEBIAN_OS_RELEASE);
    image.put(
        "var/lib/dpkg/status.d/base-files",
        "Package: base-files\nStatus: install ok installed\nVersion: 13.8\n",
    );
    image.put(
        "var/lib/dpkg/status.d/base-files.md5sums",
        "d41d8cd98f00b204e9800998ecf8427e  etc/issue\n",
    );
    image.put(
        "var/lib/dpkg/status.d/libc6",
        "Package: libc6\nStatus: install ok installed\nSource: glibc (2.41-12)\nVersion: 2.41-12\n",
    );
    let image = read_image(image.path()).unwrap();
    let names: Vec<&str> = image.packages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["base-files", "libc6"]);
}

#[test]
fn a_status_folder_over_the_count_is_refused_without_being_listed_whole() {
    let listed = Cell::new(0usize);
    let endless = std::iter::repeat_with(|| {
        listed.set(listed.get() + 1);
        format!("package-{}", listed.get())
    });
    let why = packages_of_files("status.d", endless, |_| panic!("no file is read")).unwrap_err();
    assert!(why.contains("more than 100000 names"), "{why}");
    assert_eq!(listed.get(), STATUS_NAMES_MAX + 1);
}

#[test]
fn the_files_of_a_status_folder_give_their_packages_and_the_checksums_none() {
    let files = [
        ("b", "Package: b\nStatus: install ok installed\nVersion: 1\n"),
        ("a", "Package: a\nStatus: install ok installed\nVersion: 1\n"),
        ("a.md5sums", "d41d8cd98f00b204e9800998ecf8427e  etc/issue\n"),
    ];
    let listing = files.iter().map(|(name, _)| (*name).to_string());
    let read = |name: &str| {
        let (_, text) = files.iter().find(|(file, _)| *file == name).unwrap();
        Ok(text.as_bytes().to_vec())
    };
    let packages = packages_of_files("status.d", listing, read).unwrap().unwrap();
    let names: Vec<&str> = packages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert!(packages_of_files("status.d", std::iter::empty(), read).unwrap().is_none());
}

#[test]
fn the_files_of_a_status_folder_may_take_only_so_many_bytes_together() {
    let listing = ["a", "b", "c"].map(String::from);
    let half = usize::try_from(STATUS_BYTES_MAX / 2).unwrap();
    let why =
        packages_of_files("status.d", listing.into_iter(), |_| Ok(vec![b' '; half])).unwrap_err();
    assert!(why.contains(&format!("more than {STATUS_BYTES_MAX} bytes")), "{why}");
}

#[test]
fn what_is_not_an_images_database_is_refused_with_the_reason() {
    let refused = |image: &Scratch| read_image(image.path()).err().unwrap();
    let nothing = Scratch::new("nothing");
    assert!(refused(&nothing).starts_with("no etc/os-release"), "{}", refused(&nothing));
    let fedora = Scratch::new("fedora");
    fedora.put("etc/os-release", "ID=fedora\nVERSION_ID=42\n");
    assert!(refused(&fedora).starts_with("fedora: "), "{}", refused(&fedora));
    let bare = Scratch::new("bare-alpine");
    bare.put("etc/os-release", ALPINE_OS_RELEASE);
    assert!(refused(&bare).contains("lib/apk/db/installed"), "{}", refused(&bare));
    let bare = Scratch::new("bare-debian");
    bare.put("etc/os-release", DEBIAN_OS_RELEASE);
    assert!(refused(&bare).contains("dpkg"), "{}", refused(&bare));
}

#[test]
fn a_link_inside_an_image_is_never_followed() {
    let outside = Scratch::new("outside");
    outside.put("installed", "P:evil\nV:1\n\n");
    // The database itself is a link out of the folder.
    let image = Scratch::new("linked-file");
    image.put("etc/os-release", ALPINE_OS_RELEASE);
    fs::create_dir_all(image.path().join("lib/apk/db")).unwrap();
    symlink(outside.path().join("installed"), image.path().join("lib/apk/db/installed")).unwrap();
    let why = read_image(image.path()).err().unwrap();
    assert!(why.contains("lib/apk/db/installed: a link"), "{why}");
    // A folder on the way to it is.
    let image = Scratch::new("linked-folder");
    image.put("etc/os-release", ALPINE_OS_RELEASE);
    fs::create_dir_all(image.path().join("lib/apk")).unwrap();
    symlink(outside.path(), image.path().join("lib/apk/db")).unwrap();
    let why = read_image(image.path()).err().unwrap();
    assert!(why.contains("lib/apk/db/installed: a link"), "{why}");
    // So is a status.d entry, and os-release outside the image.
    let image = Scratch::new("linked-status");
    image.put("etc/os-release", DEBIAN_OS_RELEASE);
    fs::create_dir_all(image.path().join("var/lib/dpkg/status.d")).unwrap();
    symlink(outside.path().join("installed"), image.path().join("var/lib/dpkg/status.d/evil"))
        .unwrap();
    let why = read_image(image.path()).err().unwrap();
    assert!(why.contains("status.d/evil: a link"), "{why}");
    let image = Scratch::new("linked-os-release");
    fs::create_dir_all(image.path().join("etc")).unwrap();
    symlink(outside.path().join("installed"), image.path().join("etc/os-release")).unwrap();
    assert!(read_image(image.path()).err().unwrap().starts_with("no etc/os-release"));
    // The folder given may not be a link either.
    let target = Scratch::new("link-to-folder");
    symlink(alpine_image().path(), target.path().join("root")).unwrap();
    let why = read_image(&target.path().join("root")).err().unwrap();
    assert!(why.starts_with("a link (or no folder)"), "{why}");
}

#[test]
fn a_file_over_the_size_limit_is_refused() {
    let image = Scratch::new("big");
    image.put("etc/os-release", ALPINE_OS_RELEASE);
    let file = image.path().join("lib/apk/db");
    fs::create_dir_all(&file).unwrap();
    let big = fs::File::create(file.join("installed")).unwrap();
    big.set_len(FILE_MAX + 1).unwrap();
    let why = read_image(image.path()).err().unwrap();
    assert!(why.contains("too large"), "{why}");
}

#[test]
fn an_export_that_is_cut_short_is_refused() {
    let image = read_image(alpine_image().path()).unwrap();
    let zip = alpine_export();
    for cut in [0, 20, zip.len() / 2, zip.len() - 1] {
        assert!(check(&image, &zip[..cut]).is_err(), "cut at {cut}");
    }
}

#[test]
fn an_argument_is_a_folder_when_it_starts_like_a_path() {
    for folder in ["/var/lib/x", "./root", "../root", ".", ".."] {
        assert!(is_folder(folder), "{folder}");
    }
    for image in ["alpine", "alpine:3.22", "docker.io/library/alpine", "localhost/x", "3f2a9c"] {
        assert!(!is_folder(image), "{image}");
    }
}

/// `podman image inspect` of an image on the btrfs driver: libimage's
/// `DriverData` is `Name` and `Data`, and `Data` is what the driver's
/// `Metadata` returns, which is the layer's `Dir` alone.
#[test]
fn podmans_layer_folder_is_graph_driver_data_dir() {
    let inspect = br#"[{"Id": "abc", "GraphDriver": {"Name": "btrfs",
        "Data": {"Dir": "/home/alice/.local/share/containers/storage/btrfs/subvolumes/abc"}}}]"#;
    assert_eq!(
        layer_folder(inspect, "alpine").unwrap(),
        Path::new("/home/alice/.local/share/containers/storage/btrfs/subvolumes/abc")
    );
    let overlay = br#"[{"GraphDriver": {"Name": "overlay", "Data": {"UpperDir": "/x"}}}]"#;
    assert!(layer_folder(overlay, "alpine").unwrap_err().contains("btrfs"));
    let none = br#"[{"GraphDriver": {"Name": "btrfs", "Data": null}}]"#;
    assert!(layer_folder(none, "alpine").unwrap_err().contains("names no layer folder"));
    assert!(layer_folder(b"[]", "alpine").is_err());
    assert!(layer_folder(b"not json", "alpine").unwrap_err().starts_with("alpine: "));
}

#[test]
fn the_cache_is_roots_in_the_system_and_a_persons_in_their_home() {
    assert_eq!(cache_dir(0, Some("/root")).unwrap(), Path::new("/system/state/hull/osv"));
    assert_eq!(
        cache_dir(1000, Some("/users/alice")).unwrap(),
        Path::new("/users/alice/.cache/hull/osv")
    );
}

/// A cache folder with `Alpine.zip` made `age` seconds before `now`.
fn kept(age: u64, now: SystemTime) -> (Scratch, PathBuf) {
    let scratch = Scratch::new("cache");
    let file = scratch.path().join("Alpine.zip");
    fs::write(&file, b"old").unwrap();
    let made = now - Duration::from_secs(age);
    fs::File::options().write(true).open(&file).unwrap().set_modified(made).unwrap();
    (scratch, file)
}

#[test]
fn a_copy_under_a_day_old_is_used_without_fetching() {
    let now = SystemTime::now();
    let (_scratch, file) = kept(23 * 3600, now);
    let fetched = Cell::new(false);
    let copy = obtain(&file, now, Fetch::WhenOld, &mut |_| {
        fetched.set(true);
        Ok(())
    })
    .unwrap();
    assert!(!fetched.get());
    assert!(copy.not_fetched.is_none());
    assert_eq!(fs::read(&copy.path).unwrap(), b"old");
}

#[test]
fn a_copy_a_day_old_or_a_refresh_fetches_a_new_one() {
    let now = SystemTime::now();
    for (age, asked) in [(24 * 3600, Fetch::WhenOld), (60, Fetch::Always)] {
        let (_scratch, file) = kept(age, now);
        let copy =
            obtain(&file, now, asked, &mut |to| fs::write(to, b"new").map_err(|e| e.to_string()))
                .unwrap();
        assert_eq!(fs::read(&copy.path).unwrap(), b"new", "{age} {asked:?}");
        assert!(copy.not_fetched.is_none());
    }
}

#[test]
fn with_no_network_an_older_copy_is_used_and_says_why() {
    let now = SystemTime::now();
    let (_scratch, file) = kept(5 * 24 * 3600, now);
    let copy = obtain(&file, now, Fetch::WhenOld, &mut |_| Err("no route to host".into())).unwrap();
    assert_eq!(fs::read(&copy.path).unwrap(), b"old");
    assert_eq!(copy.not_fetched.as_deref(), Some("no route to host"));
    assert_eq!(copy.made, now - Duration::from_hours(5 * 24));
}

#[test]
fn with_no_network_and_no_copy_the_command_fails() {
    let scratch = Scratch::new("no-copy");
    let file = scratch.path().join("Alpine.zip");
    let fetch = &mut |_: &Path| Err("no route to host".into());
    let why = obtain(&file, SystemTime::now(), Fetch::WhenOld, fetch).err().unwrap();
    assert_eq!(why, "cannot fetch OSV's list and there is no copy: no route to host");
}

#[test]
fn the_kept_copy_is_read_whatever_its_age_and_nothing_is_fetched() {
    let now = SystemTime::now();
    let never = &mut |_: &Path| -> Result<(), String> { panic!("it fetched") };
    let (_scratch, file) = kept(400 * 24 * 3600, now);
    let copy = obtain(&file, now, Fetch::Never, never).unwrap();
    assert_eq!(fs::read(&copy.path).unwrap(), b"old");
    assert_eq!((copy.made, copy.not_fetched), (now - Duration::from_hours(400 * 24), None));
    let none = Scratch::new("none-kept");
    let why = obtain(&none.path().join("Alpine.zip"), now, Fetch::Never, never).err().unwrap();
    assert_eq!(why, "no list of known flaws is kept: check the image first");
}

#[test]
fn a_fetch_that_was_ended_leaves_no_file_past_the_next_one() {
    let folder = Scratch::new("abandoned");
    // A process that has ended and been waited for, so that no process has
    // its number.
    let mut ended = Command::new("true").spawn().unwrap();
    ended.wait().unwrap();
    let gone = format!("Alpine.zip.part{}", ended.id());
    let own = format!("Debian.zip.part{}", std::process::id());
    for name in [gone.as_str(), &own, "Alpine.zip", "Alpine.zip.partial"] {
        folder.put(name, "");
    }
    remove_abandoned(folder.path());
    assert!(!folder.path().join(gone).exists());
    for name in [own.as_str(), "Alpine.zip", "Alpine.zip.partial"] {
        assert!(folder.path().join(name).exists(), "{name}");
    }
}

#[test]
fn the_command_exits_3_with_flaws_and_0_without_reading_the_file_it_is_given() {
    let image = alpine_image();
    let scratch = Scratch::new("osv");
    let zip = scratch.path().join("alpine.zip");
    fs::write(&zip, alpine_export()).unwrap();
    let options = |osv: &Path| ImageFlaws {
        target: image.path().to_str().unwrap().into(),
        json: true,
        fetch: Fetch::WhenOld,
        osv: Some(osv.to_str().unwrap().into()),
        service: None,
    };
    assert_eq!(run(&options(&zip)).unwrap(), 3);
    let clean = scratch.path().join("clean.zip");
    fs::write(&clean, export(&[("a.json", "{\"id\": \"A\", \"affected\": []}".into())])).unwrap();
    assert_eq!(run(&options(&clean)).unwrap(), 0);
    let why = run(&options(&scratch.path().join("missing.zip"))).err().unwrap();
    assert!(why.message.contains("missing.zip"), "{}", why.message);
    assert_eq!(why.code, 1);
}

#[test]
fn an_accounts_layer_is_read_in_its_folder_alone_and_through_no_link() {
    // A name no account has is never the caller's.
    let store = Store::Service { name: "web".into(), account: Some("no-such-account".into()) };
    let why = open_root(&store, alpine_image().path()).err().unwrap();
    assert!(why.ends_with("/services/web"), "{why}");

    let state = Scratch::new("state");
    let top = state.path().to_str().unwrap();
    state.put("storage/layer/etc/os-release", ALPINE_OS_RELEASE);
    state.put("storage/layer/lib/apk/db/installed", ALPINE_DATABASE);
    let root = open_beneath(top, &format!("{top}/storage/layer")).unwrap();
    assert_eq!(super::read_image(&root).unwrap().packages.len(), 4);
    let elsewhere = alpine_image();
    symlink(elsewhere.path(), state.path().join("storage/link")).unwrap();
    symlink(state.path().join("storage"), state.path().join("moved")).unwrap();
    for path in ["storage/link", "moved/layer"] {
        let why = open_beneath(top, &format!("{top}/{path}")).err().unwrap();
        assert!(why.starts_with("a link"), "{path}: {why}");
    }
    for path in [top.to_string(), format!("{top}-other/x"), format!("{top}/../web/x")] {
        assert!(open_beneath(top, &path).is_err(), "{path}");
    }
}

#[test]
fn a_package_name_from_the_image_cannot_move_the_cursor() {
    let image = alpine_image();
    image.put("lib/apk/db/installed", "P:curl\x1b[2J\nV:8.14.1-r1\no:curl\n\n");
    let image = read_image(image.path()).unwrap();
    let report = check(&image, alpine_export().as_slice()).unwrap();
    let shown = text(&copy(1_793_000_000), &report);
    assert!(shown.contains("curl (curl?[2J)"), "{shown}");
    assert!(!shown.contains('\x1b'), "{shown}");
}
