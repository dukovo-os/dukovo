// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use app_build::stage::{self, Stage};
use dkv::minisign::SecretKey;
use dkv::zip;

use super::*;
use crate::check;
use crate::home::Home;
use crate::outside::Scratch;
use crate::say::{Form, Say};

fn env(folder: &Scratch) -> Env {
    Env {
        say: Say::uncolored(Form::Quiet),
        home: Home::in_folder(&folder.0.join("home")),
        here: folder.0.clone(),
        package: None,
        confined: None,
    }
}

fn manifest() -> String {
    manifest::bundle::template("org.example.counter", "Counter", "Example", "MIT")
}

/// A package of a program, signed with `secret`.
fn signed_package(folder: &Scratch, secret: &SecretKey) -> PathBuf {
    folder.write("bundle/manifest.json", &manifest());
    folder.write("bundle/bin/counter", "#!/bin/sh\n");
    let bundle = folder.0.join("bundle");
    crate::pack::sign(&bundle, secret, 0).unwrap();
    let path = folder.0.join("counter.dkv");
    signed::pack_by_content(&bundle, File::create(&path).unwrap()).unwrap();
    path
}

/// The same, with no signature.
fn unsigned_package(folder: &Scratch) -> PathBuf {
    let path = folder.0.join("unsigned.dkv");
    let mut writer = zip::Writer::new(File::create(&path).unwrap());
    let manifest = manifest();
    for (name, data) in [("manifest.json", manifest.as_str()), ("bin/counter", "#!/bin/sh\n")] {
        let input = zip::Input { path: name, executable: false, data: data.as_bytes() };
        writer.add(&input).unwrap();
    }
    writer.finish().unwrap();
    path
}

#[test]
fn a_package_is_unpacked_with_the_key_that_signed_it() {
    let folder = Scratch::new("package-signed");
    let env = env(&folder);
    let other = SecretKey::generate(&[7; 40]).unwrap();
    let file = signed_package(&folder, &other);
    let key = key::signing(&env).unwrap();
    let (_, package) = Package::unpack(&env, &key, &file).unwrap();
    assert_eq!(package.signer, Some(other.public().encoded()));
    assert_eq!(package.what, FromFolder::Package);
    assert_eq!((package.id.as_str(), package.name.as_str()), ("org.example.counter", "Counter"));
    assert!(package.folder.starts_with(env.home.data()));
    assert_eq!(fs::read_to_string(package.folder.join("bin/counter")).unwrap(), "#!/bin/sh\n");
    // A second run of it begins from an empty folder.
    fs::write(package.folder.join("left"), "over").unwrap();
    let (_, again) = Package::unpack(&env, &key, &file).unwrap();
    assert!(!again.folder.join("left").exists());
}

#[test]
fn a_package_that_nobody_signed_is_unpacked_and_said_to_be_so() {
    let folder = Scratch::new("package-unsigned");
    let env = env(&folder);
    let file = unsigned_package(&folder);
    let key = key::signing(&env).unwrap();
    let (_, package) = Package::unpack(&env, &key, &file).unwrap();
    assert_eq!((package.signer, package.what), (None, FromFolder::Package));
    let checked = signed::check_folder(&package.folder).unwrap();
    assert_eq!(checked.key, key.public());
    let left: Vec<_> = fs::read_dir(env.home.data().join("run"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("signed-"))
        .collect();
    assert!(left.is_empty(), "the signed copy is removed: {left:?}");
}

#[test]
fn a_package_of_ones_own_is_unpacked_where_the_ones_of_others_are_not() {
    let folder = Scratch::new("package-own-key");
    let env = env(&folder);
    let key = key::signing(&env).unwrap();
    let file = signed_package(&folder, &key);
    let (_own, own) = Package::unpack(&env, &key, &file).unwrap();
    assert_eq!(own.what, FromFolder::Build);
    let file = signed_package(&folder, &SecretKey::generate(&[7; 40]).unwrap());
    // Neither waits for the other.
    let (_others, others) = Package::unpack(&env, &key, &file).unwrap();
    assert_eq!(own.id, others.id);
    assert_ne!(own.folder, others.folder);
    assert_ne!(own.target, others.target);
}

#[test]
fn a_package_of_somebody_else_never_runs_under_the_id_of_its_release() {
    let folder = Scratch::new("package-release-id");
    let env = env(&folder);
    let file = signed_package(&folder, &SecretKey::generate(&[7; 40]).unwrap());
    let line = ["run", "--release-id", "counter.dkv"].map(String::from);
    let (_, given) = crate::cli::read(crate::commands::COMMANDS, &line).unwrap();
    let error = run(&env, &given, &file).unwrap_err();
    // On Dukovo an app runs on the computer itself, which never gives it the
    // ID of its release.
    let why = if cfg!(target_os = "radix") {
        "--release-id works on the test machine only"
    } else {
        "--release-id is for a build of your own"
    };
    assert_eq!(error.message, why);
}

/// The package of the project in `project`, staged, signed and packed as
/// `dukovo pack` does it, with a script for the program it would build.
fn packed(folder: &Scratch, project: &Path) -> PathBuf {
    let read = check::of_project(project).unwrap();
    assert_eq!(check::errors(&read.findings), 0, "{:?}", read.findings);
    let project = read.project.unwrap();
    folder.write("program", "#!/bin/sh\n");
    let program = folder.0.join("program");
    let (defaults, id) = (check::defaults(), project.bundle.id.clone());
    let stage = Stage {
        project: &project,
        program: (project.bundle.kind != Kind::Files).then_some(program.as_path()),
        icons: &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dukui/dukui-render/icons"),
        defaults: &defaults,
        licenses: None,
    };
    let bundle = folder.0.join(&id);
    stage::stage(&stage, &bundle, &|_| {}).unwrap();
    crate::pack::sign(&bundle, &SecretKey::generate(&[7; 40]).unwrap(), 0).unwrap();
    let path = folder.0.join(format!("{id}.dkv"));
    signed::pack_by_content(&bundle, File::create(&path).unwrap()).unwrap();
    path
}

#[test]
fn a_package_of_each_kind_is_run_as_its_kind_and_files_are_not() {
    let folder = Scratch::new("package-kinds");
    let env = env(&folder);
    let key = key::signing(&env).unwrap();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples");
    for (sample, kind) in
        [("counter", Kind::App), ("wordcount", Kind::Command), ("hello-http", Kind::Service)]
    {
        let file = packed(&folder, &samples.join(sample));
        let (_, package) = Package::unpack(&env, &key, &file).unwrap();
        assert_eq!(package.kind, kind, "{sample}");
    }
    folder.write(
        "fonts/bundle.toml",
        "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\nversion = \"1.0.0\"\n\
         sdk = \"1.1\"\n[files]\nfolders = [\"fonts\"]\n",
    );
    folder.write("fonts/fonts/one.ttf", "font");
    let file = packed(&folder, &folder.0.join("fonts"));
    let line = ["run", "--here", "fonts.dkv"].map(String::from);
    let (_, given) = crate::cli::read(crate::commands::COMMANDS, &line).unwrap();
    let error = run(&env, &given, &file).unwrap_err();
    assert!(error.message.ends_with("it has nothing to run"), "{error}");
}

#[test]
fn a_file_that_is_no_package_is_refused_by_its_name() {
    let folder = Scratch::new("package-broken");
    let env = env(&folder);
    folder.write("a.dkv", "not a zip file");
    let key = key::signing(&env).unwrap();
    let error = Package::unpack(&env, &key, &folder.0.join("a.dkv")).unwrap_err();
    assert!(error.message.contains("a.dkv cannot be run: "), "{error}");
}

#[test]
fn whose_signature_it_is_is_said_in_words() {
    assert_eq!(signer_words(None, "RWme"), "signed by nobody");
    assert_eq!(signer_words(Some("RWme"), "RWme"), "signed with your key");
    assert_eq!(signer_words(Some("RWother"), "RWme"), "signed by key RWother");
}

#[cfg(unix)]
#[test]
fn what_dukovo_unpacks_by_itself_keeps_what_may_be_run() {
    use std::os::unix::fs::PermissionsExt as _;

    let folder = Scratch::new("package-own");
    let secret = SecretKey::generate(&[7; 40]).unwrap();
    let source = File::open(signed_package(&folder, &secret)).unwrap();
    let out = folder.0.join("out");
    fs::create_dir(&out).unwrap();
    signed::unpack(&source, Some(&mut OwnFolder(&out))).unwrap();
    signed::check_folder(&out).unwrap();
    let mode = |name: &str| fs::metadata(out.join(name)).unwrap().permissions().mode() & 0o111;
    assert_ne!(mode("bin/counter"), 0);
    assert_eq!(mode("manifest.json"), 0);
}
