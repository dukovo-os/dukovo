// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Writes the seed corpus of each fuzz target into `corpus/<target>/`
//! from the fixtures of the crates' unit tests: `cargo run --bin seeds`
//! in this folder. The corpus is kept in git, and `ob test fuzz` copies
//! it into the cache the targets grow it in.
//!
//! The seeds of `authenticode-parse` are signed with the test keys of
//! `tools/test-keys/secure-boot/`; RSA PKCS #1 v1.5 signatures are the
//! same each time, so a run writes the bytes the last one did.
//!
//! The FAT volume of `fatmap-locate` is made the way fatmap's tests make
//! one, with `mkfs.fat` and `mcopy` (dosfstools and mtools), and its
//! directory entries are given a fixed date, so that a run writes the
//! bytes the last one did.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use authenticode::esl::{self, CERT_SHA256, CERT_X509, Entry as ListEntry, Guid};
use authenticode::key::KeyFile;
use authenticode::{pe as signed_pe, pkcs7};
use font_index::{Face, Index, Style};
use moxcms::ColorProfile;
use radix_bpf::seccomp::AUDIT_ARCH_X86_64;
use serde_json::json;
use slots::state::{Slot, State};
use slots::trial::Trial;
use startup_image::about::{self, About, Kind as ImageKind};
use startup_image::cmdline::{self, SlotStart};
use startup_image::modules::{self, FileRef, Module, Modules};
use startup_image::pe;
use startup_image::request;
use system_release::list::{Entry, FORMAT, Kind, Release};
use update_fuzz::{canary_report, root, root_of_version, snapshot, targets, timestamp};

/// The test keys of `tools/test-keys/secure-boot/`, which `ob` signs
/// test builds with.
const TEST_KEYS: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tools/test-keys/secure-boot");

/// The example advisory the tests of system-release read.
const ADVISORY: &str = include_str!("../../../system-release/tests/fixtures/DKSA-2026-0001.json");

/// The allow list radix-bpf's tests run, as libseccomp compiled it.
const ALLOW_LIST: &[u8] =
    include_bytes!("../../../../../kernel/lib/bpf/src/fixtures/allow-list.bpf");

/// The fonts dukui-text's tests set text in, each with the path an index
/// gives it.
const TEST_FONTS: [(&str, &[u8]); 3] = [
    (
        "noto-sans/NotoSans-Ascii.ttf",
        include_bytes!("../../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf"),
    ),
    (
        "noto-sans-arabic/NotoSansArabic-Subset.ttf",
        include_bytes!("../../../dukui/dukui-text/testdata/NotoSansArabic-Subset.ttf"),
    ),
    (
        "jetbrains-mono/JetBrainsMono-Subset.ttf",
        include_bytes!("../../../dukui/dukui-text/testdata/JetBrainsMono-Subset.ttf"),
    ),
];

fn put(target: &str, name: &str, bytes: &[u8]) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus").join(target);
    std::fs::create_dir_all(&dir).expect("the corpus folder is made");
    std::fs::write(dir.join(name), bytes).expect("the seed is written");
}

fn entry(path: &str, kind: Kind, mode: &str) -> Entry {
    Entry {
        path: path.into(),
        kind,
        mode: mode.into(),
        size: (kind == Kind::File).then_some(9),
        sha256: (kind == Kind::File).then(|| "ab".repeat(32)),
        target: (kind == Kind::Link).then(|| "bin/dukovo".into()),
    }
}

/// A netlink request datagram: the header of `kind` and `payload`.
fn netlink_request(kind: u16, flags: u16, seq: u32, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(16 + payload.len()).expect("the request is short");
    let mut bytes = length.to_ne_bytes().to_vec();
    bytes.extend_from_slice(&kind.to_ne_bytes());
    bytes.extend_from_slice(&flags.to_ne_bytes());
    bytes.extend_from_slice(&seq.to_ne_bytes());
    bytes.extend_from_slice(&0u32.to_ne_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// The input of `bpf-filter`: call `nr` with `args`, as `struct
/// seccomp_data` lays it out, and the program.
fn bpf_filter(nr: i32, args: [u64; 6], program: &[u8]) -> Vec<u8> {
    let mut bytes = nr.to_ne_bytes().to_vec();
    bytes.extend_from_slice(&AUDIT_ARCH_X86_64.to_ne_bytes());
    bytes.extend_from_slice(&0x40_1000u64.to_ne_bytes());
    for arg in args {
        bytes.extend_from_slice(&arg.to_ne_bytes());
    }
    bytes.extend_from_slice(program);
    bytes
}

/// The bytes of a classic BPF instruction.
fn instruction(code: u16, jt: u8, jf: u8, k: u32) -> Vec<u8> {
    [&code.to_ne_bytes()[..], &[jt, jf], &k.to_ne_bytes()].concat()
}

fn release(version: &str, files: Vec<Entry>) -> Release {
    Release {
        format: FORMAT,
        version: version.into(),
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
        toolchain: "nightly-2026-10-15".into(),
        built: "2026-11-06T00:00:00Z".into(),
        updates_from: "0.14.0".into(),
        files,
    }
}

/// The 512-byte sector of every volume here.
const SECTOR: usize = 512;

/// `FAT date 2026-01-01`, which the volume's entries are given: 46 years
/// after 1980, month 1, day 1.
const FAT_DATE: u16 = (46 << 9) | (1 << 5) | 1;

/// A tool of dosfstools or mtools. dosfstools put theirs in the sbin
/// directories, which a user's `PATH` may lack.
fn tool(name: &str) -> Command {
    let path = ["/usr/sbin", "/sbin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from(name));
    let mut command = Command::new(path);
    // mtools otherwise compares an image's size with a disk's geometry.
    command.env("MTOOLS_SKIP_CHECK", "1");
    command
}

fn run(command: &mut Command) {
    let output = command.output().unwrap_or_else(|error| {
        panic!("{command:?}: {error}; the FAT seed needs dosfstools and mtools")
    });
    assert!(output.status.success(), "{command:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// A GRUB environment block as the slot state keeps them: 1024 bytes,
/// padded with `#`.
fn env_block(name: &str) -> Vec<u8> {
    let mut block =
        format!("# GRUB Environment Block\nname={name}\nsaved_entry=dukovo\n").into_bytes();
    block.resize(1024, b'#');
    block
}

/// A FAT12 volume of 64 KiB with the three files the boot manager looks
/// for in `boot/grub`.
fn fat_volume() -> Vec<u8> {
    let scratch = std::env::temp_dir().join(format!("update-fuzz-seeds-{}", std::process::id()));
    // A folder of this name is only there if a run of the same process id
    // died part way; it is usually not there at all.
    let _ = std::fs::remove_dir_all(&scratch);
    let folder = scratch.join("stage/boot/grub");
    std::fs::create_dir_all(&folder).expect("the staging folder is made");
    for name in ["grubenv", "state", "once"] {
        std::fs::write(folder.join(name), env_block(name)).expect("the file is staged");
    }
    // `mcopy -m` keeps these times, in the files and the folders.
    let fixed = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_767_225_600);
    let stage = scratch.join("stage/boot");
    let files = ["grubenv", "state", "once"].map(|name| folder.join(name));
    for path in [&stage, &folder].into_iter().chain(&files) {
        std::fs::File::open(path).and_then(|file| file.set_modified(fixed)).expect("a time is set");
    }
    let image = scratch.join("volume.img");
    std::fs::File::create(&image)
        .and_then(|file| file.set_len(64 << 10))
        .expect("the image is made");
    run(tool("mkfs.fat").args(["-F", "12", "-S", "512", "-s", "1", "-i", "44554B4F"]).arg(&image));
    run(tool("mcopy")
        .args(["-s", "-m", "-n", "-i"])
        .arg(&image)
        .arg(scratch.join("stage/boot"))
        .arg("::"));
    let mut bytes = std::fs::read(&image).expect("the image is read");
    // The seed is read; a folder left in the temporary directory harms
    // nothing.
    let _ = std::fs::remove_dir_all(&scratch);
    fix_root_dates(&mut bytes);
    bytes
}

/// Gives the entries of the root directory the date every other entry has:
/// `mcopy` stamps the folder it makes in the root with the time of the
/// run.
fn fix_root_dates(volume: &mut [u8]) {
    let word = |at: usize| usize::from(u16::from_le_bytes([volume[at], volume[at + 1]]));
    let (reserved, fats, fat_sectors) = (word(14), usize::from(volume[16]), word(22));
    let root = (reserved + fats * fat_sectors) * SECTOR;
    let entries = word(17);
    for entry in volume[root..root + entries * 32].as_chunks_mut::<32>().0 {
        // Not free, not deleted, not a part of a long name.
        if entry[0] == 0 || entry[0] == 0xe5 || entry[11] == 0x0f {
            continue;
        }
        // Creation time, creation date, last access, write time, write date.
        for (at, value) in
            [(0x0e, 0), (0x10, FAT_DATE), (0x12, FAT_DATE), (0x16, 0), (0x18, FAT_DATE)]
        {
            entry[at..at + 2].copy_from_slice(&u16::to_le_bytes(value));
        }
    }
}

/// The `.sbat` section of a startup image as `ob` writes it.
const SBAT: &str = "sbat,1,SBAT Version,sbat,1,https://github.com/rhboot/shim/blob/main/SBAT.md\n\
                    dukovo-stub,1,Dukovo,dukovo-stub,1.2.0,https://dukovo.org\n";

/// A startup image as `ob` makes one from the stub: `.about`, `.flags`,
/// `.modules` and `.sbat` added.
fn startup_image() -> Vec<u8> {
    let about = About {
        name: Some("Dukovo".into()),
        version: Some("1.2.0".into()),
        date: Some("2026-12-01".into()),
        kind: ImageKind::Slot,
        other: Vec::new(),
    };
    let file = |name: &str| FileRef { sha256: [7; 32], name: name.into() };
    let modules = Modules {
        kernel: file("radix"),
        modules: vec![Module { word: "bootfs".into(), file: file("bootfs.img") }],
    };
    let about = about::write(&about).expect("the about is written");
    let modules = modules::write(&modules).expect("the modules are written");
    let sections: [(&str, &[u8]); 4] = [
        (".about", about.as_bytes()),
        (".flags", b"quiet console=ttyS0"),
        (".modules", modules.as_bytes()),
        (".sbat", SBAT.as_bytes()),
    ];
    pe::with_sections(&pe::test_stub(), &sections).expect("the sections are added")
}

/// A file of the test keys.
fn test_key(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(TEST_KEYS).join(name)).expect("the test key is read")
}

/// The startup image signed with the test signing key, as `ob` signs a
/// test build.
fn signed_startup_image() -> Vec<u8> {
    let key = KeyFile::new(&test_key("signing-key.pk8"), test_key("signing.der"))
        .expect("the test key matches its certificate");
    let image = startup_image();
    let hash = signed_pe::image_hash(&image).expect("the image hashes");
    let signature = pkcs7::authenticode(&hash, &key, &[]).expect("the image is signed");
    signed_pe::add_signature(&image, &signature).expect("the signature is added")
}

/// A db with the test CA in it and a dbx with two hashes, as their
/// variables hold them.
fn key_variables() -> (Vec<u8>, Vec<u8>) {
    let owner = Guid::from_fields(
        0x96c9_6c7b,
        0xf041,
        0x4575,
        [0x9b, 0x13, 0x5a, 0xb2, 0xe0, 0xf5, 0x28, 0xae],
    );
    let ca = test_key("ca.der");
    let db = esl::write(CERT_X509, &[ListEntry { owner, data: &ca }]).expect("db is written");
    let hashes = [[0x11; 32], [0x22; 32]];
    let entries: Vec<ListEntry<'_>> =
        hashes.iter().map(|hash| ListEntry { owner, data: hash }).collect();
    let dbx = esl::write(CERT_SHA256, &entries).expect("dbx is written");
    (db, dbx)
}

fn main() {
    put("release-list", "empty", &release("0.15.0", Vec::new()).to_bytes());
    let files = vec![
        entry("bin", Kind::Directory, "0755"),
        entry("bin/dukovo", Kind::File, "0755"),
        entry("bin/dk", Kind::Link, "0777"),
    ];
    put("release-list", "tree", &release("0.15.1", files).to_bytes());
    put("release-list", "newer-format", br#"{"format": 2, "version": "1.0.0"}"#);

    put("tuf-root", "root", &root());
    put("tuf-root", "next-root", &root_of_version(2));
    put("tuf-timestamp", "timestamp", &timestamp());
    put("tuf-snapshot", "snapshot", &snapshot());
    put("tuf-targets", "targets", &targets());

    let withdrawal = json!({ "release": "0.15.0", "reason": "a flaw", "advice": "stay" });
    put("rollout", "withdrawal", withdrawal.to_string().as_bytes());
    let plans = json!({
        "releases": { "0.15.0": { "released": 1_700_000_000, "open": 1 } },
        "red": ["fixture"],
    });
    put("rollout", "plans", plans.to_string().as_bytes());
    put("rollout", "root", &root());

    put("advisories", "advisory", ADVISORY.as_bytes());
    let index = json!({ "advisories": [{
        "id": "DKSA-2026-0001",
        "modified": "2026-11-15T09:30:00Z",
        "severity": "high",
        "summary": "Example",
        "sha256": "cd".repeat(32),
    }] });
    put("advisories", "index", index.to_string().as_bytes());

    put("canary-report", "report", &canary_report("0.15.0"));

    let installed = State::installed();
    put("slot-state", "installed", &installed.encode());
    let staged = installed.stage(Slot::A).expect("the default stages").next();
    put("slot-state", "staged", &staged.encode());
    let trial = Trial::new(1, Slot::B, "quiet console=ttyS0,115200n8").expect("a try is valid");
    put("slot-state", "trial", &trial.encode());

    put("fatmap-locate", "volume", &fat_volume());

    put("startup-image", "image", &startup_image());
    put("startup-image", "sbat", SBAT.as_bytes());
    let start = cmdline::slot_start(&SlotStart {
        word: "",
        root: "0b6e5c4e-9bd9-4f0e-8a5c-1f6d2f5b7a11",
        slot: "a",
        quiet: true,
        console: "console=ttyS0",
        machine_flags: "",
    });
    put("startup-image", "request", &request::encode(&start).expect("the request is written"));

    put("authenticode-parse", "signed-image", &signed_startup_image());
    put("authenticode-parse", "certificate", &test_key("ca.der"));
    let (db, dbx) = key_variables();
    put("authenticode-parse", "db", &db);
    put("authenticode-parse", "dbx", &dbx);

    // RTM_GETLINK, RTM_GETADDR and RTM_GETROUTE as the C library's
    // getifaddrs and Go's NetlinkRIB send them, which differ in the
    // padding of the body; then one interface by name and by number, and
    // a request to change an address, which is refused.
    let dump = 0x301;
    let link = netlink_request(18, dump, 1, &[0; 4]);
    let addr = netlink_request(22, dump, 2, &[0; 4]);
    put("linuxd-netlink", "libc-links", &link);
    put("linuxd-netlink", "go-routes", &netlink_request(26, dump, 1, &[2]));
    put("linuxd-netlink", "libc-links-then-addresses", &[link, addr].concat());
    let mut by_name = vec![0; 16];
    by_name.extend_from_slice(&[7, 0, 3, 0, b'n', b'e', b't', 0]);
    put("linuxd-netlink", "link-by-name", &netlink_request(18, 5, 3, &by_name));
    let mut by_number = vec![0; 16];
    by_number[4..8].copy_from_slice(&2i32.to_ne_bytes());
    put("linuxd-netlink", "link-by-number", &netlink_request(18, 1, 4, &by_number));
    put(
        "linuxd-netlink",
        "new-address",
        &netlink_request(20, 0x105, 5, &[2, 24, 0, 0, 2, 0, 0, 0]),
    );

    // The allow list on a call it allows by number and on one it judges by
    // its arguments; and the filter of userspace/posix/linux/seccomp.c
    // that reads both halves of an argument, the record's length and a
    // memory word, and returns the value it computed.
    put("bpf-filter", "allow-list-getppid", &bpf_filter(110, [0; 6], ALLOW_LIST));
    put("bpf-filter", "allow-list-ioctl", &bpf_filter(16, [1, 0x5401, 0, 0, 0, 0], ALLOW_LIST));
    let arguments = [
        instruction(0x20, 0, 0, 4),
        instruction(0x15, 1, 0, AUDIT_ARCH_X86_64),
        instruction(0x06, 0, 0, 0x8000_0000),
        instruction(0x20, 0, 0, 0),
        instruction(0x15, 1, 0, 110),
        instruction(0x06, 0, 0, 0x7fff_0000),
        instruction(0x80, 0, 0, 0),
        instruction(0x15, 1, 0, 64),
        instruction(0x06, 0, 0, 0x0005_0001),
        instruction(0x20, 0, 0, 20),
        instruction(0x15, 1, 0, 0x1234),
        instruction(0x06, 0, 0, 0x7fff_0000),
        instruction(0x20, 0, 0, 16),
        instruction(0x02, 0, 0, 3),
        instruction(0x60, 0, 0, 3),
        instruction(0x44, 0, 0, 0x0005_0000),
        instruction(0x16, 0, 0, 0),
    ]
    .concat();
    put("bpf-filter", "arguments", &bpf_filter(110, [0x1234_0000_0007, 0, 0, 0, 0, 0], &arguments));

    // Profiles as JSON, which a target reads when its input starts with a
    // brace: the example of the runtime specification, one that tests
    // arguments at the edges of their halves, and one that Dukovo refuses.
    let example = json!({
        "defaultAction": "SCMP_ACT_ALLOW",
        "architectures": ["SCMP_ARCH_X86", "SCMP_ARCH_X32"],
        "syscalls": [{ "names": ["getcwd", "chmod"], "action": "SCMP_ACT_ERRNO" }],
    });
    put("seccomp-profile", "specification-example", example.to_string().as_bytes());
    let edges = json!({
        "defaultAction": "SCMP_ACT_ERRNO",
        "defaultErrnoRet": 38,
        "flags": ["SECCOMP_FILTER_FLAG_LOG", "SECCOMP_FILTER_FLAG_TSYNC"],
        "syscalls": [
            { "names": ["read", "write", "open"], "action": "SCMP_ACT_ALLOW" },
            { "names": ["socket"], "action": "SCMP_ACT_ERRNO", "errnoRet": 97, "args": [
                { "index": 0, "value": 4_294_967_296u64, "op": "SCMP_CMP_GT" },
                { "index": 2, "value": 4_294_967_295u64, "op": "SCMP_CMP_LE" },
            ] },
            { "names": ["clone"], "action": "SCMP_ACT_ALLOW", "args": [
                { "index": 0, "value": 0x7e02_0000u64, "valueTwo": 0, "op": "SCMP_CMP_MASKED_EQ" },
            ] },
        ],
    });
    put("seccomp-profile", "argument-edges", edges.to_string().as_bytes());
    let notify = json!({ "defaultAction": "SCMP_ACT_NOTIFY", "listenerPath": "/run/agent.sock" });
    put("seccomp-profile", "user-notification", notify.to_string().as_bytes());

    // Any other bytes make a profile: its default action, its arches and
    // its rules, each choosing from a list by a byte.
    put(
        "seccomp-profile",
        "bytes-a-few-rules",
        &[3, 1, 6, 0, 0, 3, 1, 5, 1, 2, 0, 0, 3, 0, 1, 4, 9],
    );
    put(
        "seccomp-profile",
        "bytes-wide-rules",
        &[5, 3, 40, 3, 1, 2, 3, 5, 0, 7, 3, 4, 2, 255, 5, 6, 3],
    );

    let p3 = ColorProfile::new_display_p3().encode().expect("the profile encodes");
    put("color-profile", "srgb", &ColorProfile::new_srgb().encode().expect("the profile encodes"));
    put("color-profile", "display-p3", &p3);
    put(
        "color-profile",
        "adobe-rgb",
        &ColorProfile::new_adobe_rgb().encode().expect("the profile encodes"),
    );
    put("color-profile", "header-only", &p3[..128]);

    put("font-index", "empty", &Index::default().write());
    let faces = TEST_FONTS
        .iter()
        .flat_map(|(path, bytes)| {
            font_index::describe(bytes, Path::new(path)).expect("the test font reads")
        })
        .collect();
    put("font-index", "test-fonts", &Index::new(faces).write());
    let face = |style, weight, file: &str, index| Face {
        family: "Noto Sans CJK JP".into(),
        style,
        weight,
        width: 5,
        scripts: vec![*b"Hani", *b"Hira", *b"Kana", *b"Latn"],
        file: PathBuf::from(file),
        index,
        monospace: false,
    };
    let collection = Index::new(vec![
        face(Style::Normal, 400, "noto-cjk/NotoSansCJK-Regular.ttc", 0),
        face(Style::Normal, 700, "noto-cjk/NotoSansCJK-Bold.ttc", 0),
        face(Style::Italic, 400, "noto-cjk/NotoSansCJK-Regular.ttc", 1),
    ]);
    put("font-index", "collection", &collection.write());

    // Each seed is a Fluent file, then the arguments of `m`, divided by
    // the byte 0x1e.
    let seed = |parts: &[&str]| parts.join("\x1e").into_bytes();
    let plural = "m = { $count ->\n    [one] { $count } file by { $name }\n   *[other] { $count } files by { $name }\n}\n    .a = { NUMBER($n, minimumFractionDigits: 2) } of { $user }\n";
    put("fluent-args", "plural", &seed(&[plural, "count=i1", "name=tAda", "n=f1.5", "user=tLin"]));
    put("fluent-args", "plural-many", &seed(&[plural, "count=i2", "name=tAda", "n=fNaN"]));
    put(
        "fluent-args",
        "isolation",
        &seed(&[
            "m = Saved { $name } to { $user }\n",
            "name=t\u{5e9}\u{5dc}\u{5d5}\u{5dd}",
            "user=t",
        ]),
    );
    let functions = "-app = Notes\nm = { -app } has { DATETIME($n) } and { $missing } { NUMBER($count) }\n    .a = { m }\n";
    put(
        "fluent-args",
        "terms-and-functions",
        &seed(&[functions, "n=i9223372036854775807", "count=finf"]),
    );
    put("fluent-args", "broken-file", &seed(&["m = { $count -> [one] x\n  .a = {", "count=i2"]));
    put("fluent-args", "no-arguments", b"m = Hello\n");

    for (name, written) in [
        ("chord", "Ctrl+Shift+Z"),
        ("plus-key", "Ctrl++"),
        ("sequence", "Ctrl+K Ctrl+C"),
        ("spaced-sequence", "Ctrl + K Ctrl + C"),
        ("function-key", "Alt+F24"),
        ("three-chords", "Ctrl+A Ctrl+B Ctrl+C"),
        ("unknown-modifier", "Hyper+Up"),
        ("twice", "Ctrl+Ctrl+X"),
        ("empty-between-plus", "Ctrl++X"),
        ("cyrillic", "Ctrl+\u{44f}"),
    ] {
        put("shortcut-parse", name, written.as_bytes());
    }

    // dukui-text-edit: a flags byte, a text of pieces, then intents, each
    // a byte naming it and the bytes of its arguments (see the target).
    for (name, seed) in [
        ("typing", &[0, 6, 0, 1, 2, 3, 4, 13, 10, 0, 2, 0, 1, 10, 1, 2, 1, 5, 0][..]),
        (
            "bidi-wrapped",
            &[3, 40, 8, 6, 7, 8, 9, 10, 11, 12, 10, 11, 1, 0, 10, 12, 0, 0, 10, 11, 2, 1][..],
        ),
        ("emoji-backspace", &[0, 5, 13, 14, 15, 16, 16, 0, 5, 0, 0, 5, 0, 0, 6, 1][..]),
        ("composing", &[4, 2, 0, 0, 0, 4, 2, 21, 21, 0, 0, 3, 1, 21, 0, 4, 0, 0, 0][..]),
        (
            "selecting",
            &[0, 8, 0, 2, 1, 17, 0, 18, 23, 22, 0, 13, 1, 3, 0, 14, 40, 5, 1, 0, 15, 1, 90, 30][..],
        ),
    ] {
        put("dukui-text-edit", name, seed);
    }
}
