// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The packages against a repository made and signed as `ob sdk` makes it,
//! in a folder or behind a server of the test's own, with a rustup that is
//! a script.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sdk_index::make::{self, Keys, Target};
use sdk_index::{Channel, Entry, Number, Package, Program, Rust};

use super::commands::{install_on, list_on, remove_all, remove_one, use_on};
use super::outside::Outside;
use super::windows::of_window_on;
use super::{Part, bring, config, download, store, update};
use crate::Env;
use crate::home::Home;
use crate::say::{Form, Say};

const NIGHTLY: &str = "nightly-2026-10-15";

/// A folder of a test's own, with the repository, the person's folders and
/// an app in it.
struct Scene {
    dir: PathBuf,
}

impl Drop for Scene {
    fn drop(&mut self) {
        // What stays behind is in the folder for temporary files.
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn put(path: &Path, data: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

/// What a package in a test's repository is.
struct Made<'a> {
    sdk: &'a str,
    part: &'a str,
    files: &'a [(&'a str, &'a [u8])],
    dukovo: &'a str,
}

fn dev(sdk: &str) -> Made<'_> {
    Made { sdk, part: "dev", files: &[("icons/index.toml", b"icons")], dukovo: "1.0.0-alpha.1" }
}

const KIT: &[u8] = b"sdk = \"1.0\"\nrust = \"nightly-2026-10-15\"\ngiven = []\nchanged = []\n";

/// The files of a `rust` package that a toolchain is made of.
const RUST: [(&str, &[u8]); 4] = [
    ("kit.toml", KIT),
    ("target.json", b"{}"),
    ("lib/libstd.rlib", b"std"),
    ("include/stdio.h", b"stdio"),
];

fn rust_package(sdk: &str) -> Made<'_> {
    Made { sdk, part: "rust", files: &RUST, dukovo: "1.0.0-alpha.1" }
}

impl Scene {
    fn new(name: &str) -> Scene {
        let dir = std::env::temp_dir().join(format!("dukovo-sdk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Keys::throwaway(&dir.join("keys"), tuf::time::now()).unwrap();
        Scene { dir }
    }

    fn repository(&self) -> PathBuf {
        self.dir.join("repository")
    }

    fn publish_at(&self, now: i64, made: &[Made<'_>]) {
        let targets: Vec<Target> = made
            .iter()
            .enumerate()
            .map(|(number, made)| {
                let folder = self.dir.join(format!("made/{number}-{}-{}", made.sdk, made.part));
                let _ = std::fs::remove_dir_all(&folder);
                for (name, data) in made.files {
                    put(&folder.join(name), data);
                }
                let file = folder.with_extension("tar.zst");
                let unpacked = make::pack(&folder, &file).unwrap();
                let rust = (made.part == "rust")
                    .then(|| Rust { channel: NIGHTLY.into(), download: 1_000_000 });
                let entry = Entry::Package(Package {
                    sdk: made.sdk.parse().unwrap(),
                    part: made.part.into(),
                    unpacked,
                    dukovo: made.dukovo.into(),
                    rust,
                });
                Target { entry, file }
            })
            .collect();
        self.write(now, &targets);
    }

    fn write(&self, now: i64, targets: &[Target]) {
        let keys = Keys::read(&self.dir.join("keys")).unwrap();
        make::write(&self.repository(), targets, &keys, now).unwrap();
    }

    fn publish(&self, made: &[Made<'_>]) {
        self.publish_at(tuf::time::now(), made);
    }

    /// The computer with the repository's folder as its mirror.
    fn outside(&self) -> Outside {
        Outside {
            mirror: Some(self.repository().display().to_string()),
            root_file: Some(self.dir.join("keys/root.json")),
            first_root: None,
            rustup: self.dir.join("no-rustup"),
            rustup_home: self.dir.join("rustup-home"),
            cargo_home: None,
            program: self.dir.join("bin/dukovo"),
            version: "1.0.0",
            room: |_| Some(1 << 40),
        }
    }

    fn env(&self, yes: bool) -> Env {
        let here = self.dir.join("work");
        std::fs::create_dir_all(&here).unwrap();
        Env {
            say: Say::new(Form::Quiet, yes),
            home: Home::in_folder(&self.dir.join("home")),
            here,
            package: None,
            confined: None,
        }
    }

    fn sdk(&self, path: &str) -> PathBuf {
        self.dir.join("home/sdk").join(path)
    }

    /// A rustup that knows what its file `toolchains` lists, and keeps what
    /// it is asked in `asked`.
    #[cfg(unix)]
    fn rustup(&self, installed: &str) -> PathBuf {
        let folder = self.dir.join("rustup");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("toolchains"), installed).unwrap();
        let script = format!(
            r#"#!/bin/sh
cd '{}'
echo "$*" >> asked
[ "$2" = install ] || [ "$RUSTUP_AUTO_INSTALL" = 0 ] || echo "may fetch unasked" >> asked
case "$1 $2" in
"toolchain list") cat toolchains ;;
"component list") printf 'cargo-x\nrust-src\nclippy-x\nrustfmt-x\n' ;;
"toolchain install") echo "$3-x" >> toolchains ;;
"toolchain link") mkdir told && echo "$4" > told/folder && echo "$3" >> toolchains ;;
"run {NIGHTLY}") echo "$PWD/../nightly" ;;
run*) cat told/folder ;;
esac
"#,
            folder.display()
        );
        let path = folder.join("rustup");
        put_program(&path, &script);
        path
    }
}

/// Writes a program for the shell, by a process of its own: a test beside
/// this one that starts a program must not inherit it open for writing.
#[cfg(unix)]
fn put_program(path: &Path, script: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut writing = std::process::Command::new("sh")
        .args(["-c", "cat > \"$0\" && chmod +x \"$0\""])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    writing.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    assert!(writing.wait().unwrap().success());
}

fn one() -> Number {
    "1.0".parse().unwrap()
}

#[test]
fn what_is_fetched_once_is_not_asked_for_again() {
    let scene = Scene::new("once");
    scene.publish(&[dev("1.0")]);
    let env = scene.env(true);
    let folder = bring(&env, &scene.outside(), one(), &[Part::Dev]).unwrap();
    assert_eq!(folder, scene.sdk("1.0"));
    assert_eq!(std::fs::read(folder.join("dev/icons/index.toml")).unwrap(), b"icons");
    assert!(store::whole(&folder.join("dev")).is_some());
    let downloads = scene.dir.join("home/downloads");
    assert_eq!(std::fs::read_dir(downloads).unwrap().count(), 0);
    // With no repository left, a second start reads none.
    std::fs::remove_dir_all(scene.repository()).unwrap();
    bring(&env, &scene.outside(), one(), &[Part::Dev]).unwrap();
}

#[test]
fn nothing_is_fetched_without_a_yes() {
    let scene = Scene::new("no");
    scene.publish(&[dev("1.0")]);
    let why = bring(&scene.env(false), &scene.outside(), one(), &[Part::Dev]).unwrap_err();
    assert!(why.message.contains("not answered"), "{why}");
    assert!(!scene.sdk("1.0").exists());
}

#[cfg(unix)]
#[test]
fn the_nightly_comes_with_the_libraries_through_rustup() {
    let scene = Scene::new("nightly");
    scene.publish(&[rust_package("1.0")]);
    let outside = Outside { rustup: scene.rustup("stable-x (default)\n"), ..scene.outside() };
    let env = scene.env(true);
    bring(&env, &outside, one(), &[Part::Rust]).unwrap();
    let asked = std::fs::read_to_string(scene.dir.join("rustup/asked")).unwrap();
    let install = format!(
        "toolchain install {NIGHTLY} --profile minimal --component rust-src,clippy,rustfmt \
         --no-self-update"
    );
    assert!(asked.lines().any(|line| line == install), "{asked}");
    assert!(!asked.contains("unasked"), "{asked}");
    assert!(scene.dir.join("home/nightlies").join(NIGHTLY).is_file());
    // A second start asks rustup and installs nothing.
    bring(&env, &outside, one(), &[Part::Rust]).unwrap();
    let after = std::fs::read_to_string(scene.dir.join("rustup/asked")).unwrap();
    assert_eq!(after.matches("toolchain install").count(), 1);
    // Once the SDK's toolchain is made of it, rustup is not asked at all.
    let kit = app_build::kit::Kit::open(&scene.sdk("1.0/rust")).unwrap();
    put(&scene.dir.join("nightly/bin/rustc"), b"rustc");
    put(&scene.dir.join("nightly/bin").join(app_build::toolchain::cargo_name()), b"cargo");
    put(&outside.program, b"dukovo");
    let made = scene.dir.join("home/toolchains/dukovo-1.0");
    std::fs::create_dir_all(made.parent().unwrap()).unwrap();
    app_build::toolchain::make(&kit, &scene.dir.join("nightly"), &outside.program, &made).unwrap();
    bring(&env, &scene.outside(), one(), &[Part::Rust]).unwrap();
    // Of another package it has to be made again, which takes the nightly.
    put(&scene.sdk("1.0/rust/.whole"), "b".repeat(64).as_bytes());
    let why = bring(&env, &scene.outside(), one(), &[Part::Rust]).unwrap_err();
    assert!(why.message.contains("rustup is not installed"), "{why}");
}

#[cfg(unix)]
#[test]
fn several_at_once_make_one_toolchain_and_tell_rustup_once() {
    let scene = Scene::new("several");
    for (name, data) in RUST {
        put(&scene.sdk("1.0/rust").join(name), data);
    }
    put(&scene.dir.join("nightly/bin/rustc"), b"rustc");
    put(&scene.dir.join("nightly/bin").join(app_build::toolchain::cargo_name()), b"cargo");
    put(&scene.dir.join("bin/dukovo"), b"dukovo");
    let rustup = scene.rustup(&format!("{NIGHTLY}-x\n"));
    let kit = app_build::kit::Kit::open(&scene.sdk("1.0/rust")).unwrap();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let program = scene.dir.join("bin/dukovo");
                let made =
                    super::make_toolchain(&scene.env(true), &rustup, &kit, &program).unwrap();
                assert!(made.join("bin/rustc").is_file());
            });
        }
    });
    let asked = std::fs::read_to_string(scene.dir.join("rustup/asked")).unwrap();
    assert_eq!(asked.matches("toolchain link").count(), 1, "{asked}");
}

#[test]
fn a_computer_without_rustup_is_told_how_to_get_it_before_anything_is_fetched() {
    let scene = Scene::new("norustup");
    scene.publish(&[rust_package("1.0")]);
    let why = bring(&scene.env(true), &scene.outside(), one(), &[Part::Rust]).unwrap_err();
    assert!(why.message.contains("rustup is not installed"), "{why}");
    assert!(why.hint.unwrap().contains("rustup"));
    assert!(!scene.sdk("1.0/rust").exists());
}

#[test]
fn a_changed_byte_is_refused_and_thrown_away() {
    let scene = Scene::new("changed");
    scene.publish(&[dev("1.0")]);
    let release = scene.repository().join("1.0");
    let file = std::fs::read_dir(release).unwrap().next().unwrap().unwrap().path();
    let mut bytes = std::fs::read(&file).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&file, bytes).unwrap();
    let why = bring(&scene.env(true), &scene.outside(), one(), &[Part::Dev]).unwrap_err();
    assert!(why.message.contains("not what the index says"), "{why}");
    assert!(!scene.sdk("1.0/dev").exists());
    assert_eq!(std::fs::read_dir(scene.dir.join("home/downloads")).unwrap().count(), 0);
}

#[test]
fn an_index_older_than_one_seen_is_refused_and_so_is_an_expired_one() {
    let scene = Scene::new("old");
    let now = tuf::time::now();
    scene.publish_at(now - 100, &[dev("1.0")]);
    let index = scene.repository().join("index");
    let kept: Vec<(PathBuf, Vec<u8>)> = std::fs::read_dir(&index)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| (path.clone(), std::fs::read(path).unwrap()))
        .collect();
    scene.publish_at(now, &[dev("1.1")]);
    let env = scene.env(true);
    bring(&env, &scene.outside(), one(), &[Part::Dev]).unwrap();
    std::fs::remove_dir_all(&index).unwrap();
    for (path, data) in kept {
        put(&path, &data);
    }
    let other = "1.1".parse().unwrap();
    let why = bring(&env, &scene.outside(), other, &[Part::Dev]).unwrap_err();
    assert!(why.message.contains("version"), "{why}");

    let scene = Scene::new("expired");
    scene.publish_at(now - 400 * 86_400, &[dev("1.0")]);
    let why = bring(&scene.env(true), &scene.outside(), one(), &[Part::Dev]).unwrap_err();
    assert!(why.message.contains("expired"), "{why}");
    assert!(why.hint.unwrap().contains("clock"));
}

#[test]
fn a_package_that_wants_a_newer_dukovo_says_so() {
    let scene = Scene::new("newer");
    scene.publish(&[Made { dukovo: "99.0.0", ..dev("1.0") }]);
    let why = bring(&scene.env(true), &scene.outside(), one(), &[Part::Dev]).unwrap_err();
    assert!(why.message.contains("needs dukovo 99.0.0 or later, and this is 1.0.0"), "{why}");
    let missing = bring(&scene.env(true), &scene.outside(), one(), &[Part::Machine]).unwrap_err();
    assert!(missing.message.contains("no package `machine`"), "{missing}");
}

#[test]
fn a_disk_without_room_is_found_before_the_fetch() {
    let scene = Scene::new("room");
    scene.publish(&[dev("1.0")]);
    let outside = Outside { room: |_| Some(10), ..scene.outside() };
    let why = bring(&scene.env(true), &outside, one(), &[Part::Dev]).unwrap_err();
    assert!(why.message.contains("there is not room: it takes "), "{why}");
    assert!(why.message.ends_with(" has 10 B free"), "{why}");
    assert!(!scene.dir.join("home/downloads").exists());
}

#[test]
fn a_root_of_its_own_goes_with_a_mirror_and_a_build_without_one_says_so() {
    let scene = Scene::new("root");
    let env = scene.env(true);
    let none = Outside { root_file: None, ..scene.outside() };
    let why = bring(&env, &none, one(), &[Part::Dev]).unwrap_err();
    assert_eq!(
        why.message,
        "This build of dukovo has no index of its own; set DUKOVO_SDK_MIRROR and DUKOVO_SDK_ROOT"
    );
    // The way that is left leads to files that are there.
    let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let hint = why.hint.unwrap();
    for word in hint.split([' ', ',']).filter(|word| word.starts_with("userspace/")) {
        let path = word.trim_end_matches('.').replace("/NAME", "");
        assert!(tree.join(&path).exists(), "{path}");
    }
    let alone = Outside { mirror: None, ..scene.outside() };
    let why = bring(&env, &alone, one(), &[Part::Dev]).unwrap_err();
    assert!(why.message.contains("DUKOVO_SDK_MIRROR is not"), "{why}");
}

/// Serves the files of `folder`, honoring `Range`, and ends the first
/// answer to a package early. Gives its address and the requests' lines.
fn serve(folder: PathBuf) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    std::thread::spawn(move || {
        let mut cut = true;
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut from) = (String::new(), 0);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(range) = line.strip_prefix("Range: bytes=") {
                    from = range.trim().trim_end_matches('-').parse().unwrap();
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let path = first.split(' ').nth(1).unwrap().trim_start_matches('/').to_string();
            kept.lock().unwrap().push(format!("{path} {from}"));
            let Ok(data) = std::fs::read(folder.join(&path)) else {
                stream.write_all(b"HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n").unwrap();
                continue;
            };
            let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
            let rest = &data[from..];
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n", rest.len());
            stream.write_all(head.as_bytes()).unwrap();
            let package = path.ends_with(".tar.zst");
            let send =
                if package && std::mem::take(&mut cut) { rest.len() / 2 } else { rest.len() };
            stream.write_all(&rest[..send]).unwrap();
        }
    });
    (address, asked)
}

#[test]
fn a_cut_fetch_goes_on_where_it_stopped() {
    let scene = Scene::new("cut");
    let noise: Vec<u8> =
        (0..200_000_u32).map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes()[3]).collect();
    scene.publish(&[Made { files: &[("font", &noise)], ..dev("1.0") }]);
    let (address, asked) = serve(scene.repository());
    let outside = Outside { mirror: Some(address), ..scene.outside() };
    bring(&scene.env(true), &outside, one(), &[Part::Dev]).unwrap();
    assert_eq!(std::fs::read(scene.sdk("1.0/dev/font")).unwrap(), noise);
    let packages: Vec<String> =
        asked.lock().unwrap().iter().filter(|line| line.contains(".tar.zst")).cloned().collect();
    assert_eq!(packages.len(), 2, "{packages:?}");
    assert!(packages[0].ends_with(" 0") && !packages[1].ends_with(" 0"), "{packages:?}");
}

#[test]
fn what_an_earlier_run_fetched_of_a_file_is_not_fetched_again() {
    let scene = Scene::new("partial");
    put(&scene.dir.join("served/file.tar.zst"), b"0123456789");
    // Nothing is cut here: the first answer is the one to be cut.
    let (address, asked) = serve(scene.dir.join("served"));
    let url = tuf::Url::parse(&format!("{address}/file.tar.zst")).unwrap();
    let sha256 = "84d89877f0d4041efb6bf91a16f0248f2fd573e6af05c19f96bedb9f882f7882";
    let wanted = download::Wanted { url: &url, length: 10, sha256, what: "the file" };
    let partial = scene.dir.join("partial");
    std::fs::write(&partial, "0123").unwrap();
    download::fetch(&wanted, &partial, &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(&partial).unwrap(), b"0123456789");
    assert_eq!(asked.lock().unwrap()[0], "file.tar.zst 4");
}

#[test]
fn install_brings_what_the_index_has_another_of() {
    let scene = Scene::new("install");
    let now = tuf::time::now();
    scene.publish_at(now - 10, &[dev("1.0"), Made { part: "rust", ..dev("1.0") }]);
    let env = scene.env(true);
    let outside = scene.outside();
    // With no newer one, what is here stays.
    bring(&env, &outside, one(), &[Part::Dev]).unwrap();
    let before = store::whole(&scene.sdk("1.0/dev")).unwrap();
    scene.publish_at(now, &[Made { files: &[("new", b"file")], ..dev("1.0") }]);
    bring(&env, &outside, one(), &[Part::Dev]).unwrap();
    assert_eq!(store::whole(&scene.sdk("1.0/dev")).unwrap(), before);
    // A `rust` package with no kit would stop at rustup, so it is left out.
    super::bring_with(&env, &outside, one(), &[Part::Dev], super::Fresh::Yes, None).unwrap();
    assert!(scene.sdk("1.0/dev/new").is_file() && !scene.sdk("1.0/dev/icons").exists());
    let none = install_on(&env, &outside, Some("9.9".parse().unwrap()), false).unwrap_err();
    assert!(none.message.contains("there is no SDK 9.9"), "{none}");
}

#[cfg(unix)]
#[test]
fn the_sdk_of_a_beta_is_for_those_alone_who_follow_the_betas() {
    let scene = Scene::new("beta");
    let beta = Number::of_version("1.1.0-beta.1").unwrap().to_string();
    scene.publish(&[rust_package("1.0"), dev("1.0"), rust_package(&beta), dev(&beta)]);
    let outside = Outside { rustup: scene.rustup(&format!("{NIGHTLY}-x\n")), ..scene.outside() };
    let env = scene.env(true);
    install_on(&env, &outside, None, false).unwrap();
    assert_eq!(store::folders(&scene.dir.join("home/sdk")), ["1.0"]);
    use_on(&env, &outside, "beta").unwrap();
    install_on(&env, &outside, None, false).unwrap();
    assert_eq!(store::folders(&scene.dir.join("home/sdk")), ["1.0", "1.1-beta.1"]);
}

#[test]
fn use_changes_the_app_here_or_the_number_new_takes() {
    let scene = Scene::new("use");
    scene.publish(&[dev("1.0"), dev("1.1"), dev("1.2-beta.1")]);
    let env = scene.env(true);
    let outside = scene.outside();
    use_on(&env, &outside, "1.1").unwrap();
    assert_eq!(config::read(&env).unwrap().sdk, Some("1.1".parse().unwrap()));
    assert_eq!(super::chosen(&env).unwrap(), "1.1");
    let bundle = env.here.join("bundle.toml");
    put(&bundle, b"# mine\nid = \"a.b.c\"\nsdk = \"1.0\" # the release\nname = \"N\"\n");
    use_on(&env, &outside, "beta").unwrap();
    assert_eq!(
        std::fs::read_to_string(&bundle).unwrap(),
        "# mine\nid = \"a.b.c\"\nsdk = \"1.2-beta.1\" # the release\nname = \"N\"\n"
    );
    let choices = config::read(&env).unwrap();
    assert_eq!((choices.channel, choices.sdk), (Channel::Beta, Some("1.1".parse().unwrap())));
    let why = use_on(&env, &outside, "3.0").unwrap_err();
    assert!(why.message.contains("there is no SDK 3.0"), "{why}");
    assert!(use_on(&env, &outside, "../x").is_err());
    list_on(&env, &outside).unwrap();
}

#[test]
fn remove_takes_the_sdk_and_its_machines_and_leaves_the_others_and_the_key() {
    let scene = Scene::new("remove");
    scene.publish(&[dev("1.0"), dev("1.2"), dev("1.2-beta.1")]);
    let env = scene.env(true);
    let outside = scene.outside();
    for sdk in ["1.0", "1.2", "1.2-beta.1"] {
        bring(&env, &outside, sdk.parse().unwrap(), &[Part::Dev]).unwrap();
    }
    for machine in ["1.2", "1.2-desk", "1.2-beta.1"] {
        put(&scene.dir.join("home/machines").join(machine).join("disk"), b"disk");
    }
    let key = scene.dir.join("home/config/developer.key");
    put(&key, b"secret");
    // The machines go only with a yes, which nobody is there to give here.
    let why = remove_one(&scene.env(false), &outside, "1.2".parse().unwrap()).unwrap_err();
    assert!(why.message.contains("its test machines, which take 8 B?"), "{why}");
    assert!(scene.sdk("1.2").exists() && scene.dir.join("home/machines/1.2-desk/disk").exists());
    remove_one(&env, &outside, "1.2".parse().unwrap()).unwrap();
    assert!(!scene.sdk("1.2").exists() && scene.sdk("1.2-beta.1").exists());
    assert_eq!(store::folders(&scene.dir.join("home/machines")), ["1.2-beta.1"]);
    let why = remove_one(&env, &outside, "1.2".parse().unwrap()).unwrap_err();
    assert!(why.message.contains("is not on this computer"), "{why}");
    remove_all(&env, &outside).unwrap();
    assert!(!scene.dir.join("home/sdk").exists() && !scene.dir.join("home/machines").exists());
    assert!(key.is_file());
    remove_all(&env, &outside).unwrap();
}

#[cfg(unix)]
#[test]
fn a_nightly_dukovo_installed_goes_with_the_last_sdk_that_takes_it() {
    let scene = Scene::new("uninstall");
    scene.publish(&[rust_package("1.0")]);
    let outside = Outside { rustup: scene.rustup(""), ..scene.outside() };
    let env = scene.env(true);
    bring(&env, &outside, one(), &[Part::Rust]).unwrap();
    std::fs::create_dir_all(scene.dir.join("home/toolchains/dukovo-1.0")).unwrap();
    remove_one(&env, &outside, one()).unwrap();
    let asked = std::fs::read_to_string(scene.dir.join("rustup/asked")).unwrap();
    let uninstalled: Vec<&str> =
        asked.lines().filter(|line| line.starts_with("toolchain uninstall")).collect();
    let nightly = format!("toolchain uninstall {NIGHTLY}");
    assert_eq!(uninstalled, ["toolchain uninstall dukovo-1.0", nightly.as_str()]);
    assert!(!scene.dir.join("home/nightlies").join(NIGHTLY).exists());
}

/// What the index says of the program `name`, for this computer.
fn program_of(name: &str, version: &str) -> Entry {
    let (name, version) = (name.into(), version.into());
    Entry::Program(Program { name, version, system: sdk_index::system() })
}

#[test]
fn the_program_of_a_window_is_the_one_of_the_same_version_and_fetched_once() {
    let scene = Scene::new("windows");
    let targets: Vec<Target> = ["1.0.0", "99.0.0"]
        .into_iter()
        .map(|version| {
            let file = scene.dir.join(format!("window-{version}"));
            put(&file, version.as_bytes());
            Target { entry: program_of("dukovo-preview", version), file }
        })
        .collect();
    scene.write(tuf::time::now(), &targets);
    let (env, outside) = (scene.env(false), scene.outside());
    let old = scene.dir.join("home/windows/0.9.0");
    put(&old.join("dukovo-preview"), b"old");
    let why = of_window_on(&env, &outside, "dukovo-other").unwrap_err();
    assert!(why.message.contains("no dukovo-other 1.0.0"), "{why}");
    let program = of_window_on(&env, &outside, "dukovo-preview").unwrap();
    assert_eq!(std::fs::read(&program).unwrap(), b"1.0.0");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(&program).unwrap().permissions().mode() & 0o777, 0o755);
    }
    assert!(!old.exists());
    // No index is read for one that is here.
    let alone = Outside { mirror: None, root_file: None, ..scene.outside() };
    assert_eq!(of_window_on(&env, &alone, "dukovo-preview").unwrap(), program);
    // One beside `dukovo` is taken if it says that it is of this release.
    #[cfg(unix)]
    {
        let beside = outside.program.with_file_name(program.file_name().unwrap());
        for (version, wanted) in [("0.9.0", &program), ("1.0.0", &beside)] {
            put_program(&beside, &format!("#!/bin/sh\necho dukovo-preview {version}\n"));
            assert_eq!(&of_window_on(&env, &outside, "dukovo-preview").unwrap(), wanted);
        }
    }
}

#[test]
#[cfg_attr(
    target_os = "radix",
    ignore = "on Dukovo the program comes in a bundle, which `bundle update` replaces"
)]
fn update_replaces_a_downloaded_program_and_leaves_an_installed_one() {
    let scene = Scene::new("update");
    let file = scene.dir.join("newer");
    put(&file, b"the newer program");
    // Those of the windows are newer still, and no `dukovo`.
    let window = Target { entry: program_of("dukovo-preview", "99.1.0"), file: file.clone() };
    let entry = program_of("dukovo", "99.0.0");
    scene.write(tuf::time::now(), &[window, Target { entry, file }]);
    let env = scene.env(true);
    let outside = scene.outside();
    put(&outside.program, b"the old one");
    let cargo = Outside { cargo_home: Some(scene.dir.clone()), ..scene.outside() };
    let why = update::update(&env, &cargo).unwrap_err();
    assert!(why.hint.unwrap().contains("cargo install dukovo"));
    assert_eq!(std::fs::read(&outside.program).unwrap(), b"the old one");
    update::update(&env, &outside).unwrap();
    assert_eq!(std::fs::read(&outside.program).unwrap(), b"the newer program");
    let newest = Outside { version: "99.0.0", ..scene.outside() };
    update::update(&env, &newest).unwrap();
}
