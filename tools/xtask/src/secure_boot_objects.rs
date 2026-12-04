// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Microsoft's Secure Boot objects, carried by every release in
//! `system/boot/secure-boot/microsoft/` (ADR 0967): the public
//! certificates of Microsoft's KEK and db authorities, the signed updates
//! that add the 2023 authorities to db, and the signed revocation list of
//! dbx for x64. `secureboot add-microsoft-2023`, `secureboot update-dbx`
//! and `secureboot enroll` write them to a machine's firmware.
//!
//! They come from Microsoft's `secureboot_objects` repository, at the
//! commit [`COMMIT`], which holds each file of [`OBJECTS`] with the
//! SHA-256 pinned here; a build refuses a file that differs. The
//! repository's `License.txt` is the BSD-2-Clause-Patent license, whose
//! first condition asks that redistributions keep its notice: the file
//! travels with the objects. The manifest, `manifest.json`, is written
//! from [`OBJECTS`], so what a machine reads names the source, the
//! commit and each file's SHA-256 as the build checked them; `secureboot`
//! checks the same hashes before it writes a file.
//!
//! When a build stops at a hash here, the repository's file at the pinned
//! commit is not the one pinned: check the commit before changing a hash.

use std::path::PathBuf;

use sha2::{Digest, Sha256};

use crate::{Context, Ctx, Error, Result, ports};

/// The repository the objects are from.
pub const GIT: &str = "https://github.com/microsoft/secureboot_objects";

/// The commit of it the objects are taken at.
pub const COMMIT: &str = "81b51ff1a4bcbba9f61464df6c2d9413b86f687d";

/// Where a release carries them, in the boot archive.
const DIR: &str = "system/boot/secure-boot/microsoft";

/// The repository's license, which stays with the files.
const LICENSE: (&str, &str) =
    ("License.txt", "840a8918b28ff140fa720bd3d1b4845a74047914d16883ea74df6977234845fb");

/// The folders of the repository the objects are in.
const FOLDERS: [&str; 4] = [
    "PostSignedObjects/DBX/amd64",
    "PostSignedObjects/Optional/DB",
    "PreSignedObjects/KEK/Certificates",
    "PreSignedObjects/DB/Certificates",
];

/// One object: its name in the release, its path in the repository, the
/// SHA-256 of its bytes, what it is (`certificate` or `update`), the
/// variable it belongs to, and for a revocation list the day of the
/// repository's last change to it.
struct Object {
    name: &'static str,
    path: &'static str,
    sha256: &'static str,
    kind: &'static str,
    variable: &'static str,
    date: Option<&'static str>,
}

/// Every object a release carries.
const OBJECTS: [Object; 11] = [
    Object {
        name: "kek-ca-2011.der",
        path: "PreSignedObjects/KEK/Certificates/MicCorKEKCA2011_2011-06-24.der",
        sha256: "a1117f516a32cefcba3f2d1ace10a87972fd6bbe8fe0d0b996e09e65d802a503",
        kind: "certificate",
        variable: "kek",
        date: None,
    },
    Object {
        name: "kek-2k-ca-2023.der",
        path: "PreSignedObjects/KEK/Certificates/microsoft corporation kek 2k ca 2023.der",
        sha256: "3cd3f0309edae228767a976dd40d9f4affc4fbd5218f2e8cc3c9dd97e8ac6f9d",
        kind: "certificate",
        variable: "kek",
        date: None,
    },
    Object {
        name: "db-microsoft-uefi-ca-2011.der",
        path: "PreSignedObjects/DB/Certificates/MicCorUEFCA2011_2011-06-27.der",
        sha256: "48e99b991f57fc52f76149599bff0a58c47154229b9f8d603ac40d3500248507",
        kind: "certificate",
        variable: "db",
        date: None,
    },
    Object {
        name: "db-windows-production-pca-2011.der",
        path: "PreSignedObjects/DB/Certificates/MicWinProPCA2011_2011-10-19.der",
        sha256: "e8e95f0733a55e8bad7be0a1413ee23c51fcea64b3c8fa6a786935fddcc71961",
        kind: "certificate",
        variable: "db",
        date: None,
    },
    Object {
        name: "db-microsoft-uefi-ca-2023.der",
        path: "PreSignedObjects/DB/Certificates/microsoft uefi ca 2023.der",
        sha256: "f6124e34125bee3fe6d79a574eaa7b91c0e7bd9d929c1a321178efd611dad901",
        kind: "certificate",
        variable: "db",
        date: None,
    },
    Object {
        name: "db-windows-uefi-ca-2023.der",
        path: "PreSignedObjects/DB/Certificates/windows uefi ca 2023.der",
        sha256: "076f1fea90ac29155ebf77c17682f75f1fdd1be196da302dc8461e350a9ae330",
        kind: "certificate",
        variable: "db",
        date: None,
    },
    Object {
        name: "db-microsoft-option-rom-uefi-ca-2023.der",
        path: "PreSignedObjects/DB/Certificates/microsoft option rom uefi ca 2023.der",
        sha256: "e5be3e64c6e66a281457ecdece0d6d0787577aad2a3a0144262c10c14ba8d8f1",
        kind: "certificate",
        variable: "db",
        date: None,
    },
    Object {
        name: "db-update-windows-uefi-ca-2023.auth",
        path: "PostSignedObjects/Optional/DB/DBUpdate2024.bin",
        sha256: "ddade5c1354808438e33a565190f4d70ac71a933b15f8cdbec0f04c54f39e23f",
        kind: "update",
        variable: "db",
        date: None,
    },
    Object {
        name: "db-update-microsoft-uefi-ca-2023.auth",
        path: "PostSignedObjects/Optional/DB/DBUpdate3P2023.bin",
        sha256: "7a8fdc1e88638f4299221ca559e4e11c9d960a5b3ae47c92ca4fb11df96fd3ae",
        kind: "update",
        variable: "db",
        date: None,
    },
    Object {
        name: "db-update-microsoft-option-rom-uefi-ca-2023.auth",
        path: "PostSignedObjects/Optional/DB/DBUpdateOROM2023.bin",
        sha256: "73c1c7a90e321ffd3aff105d903d991ee344b353b945c7b5f9093014afc88ad2",
        kind: "update",
        variable: "db",
        date: None,
    },
    Object {
        name: "dbx-x64.auth",
        path: "PostSignedObjects/DBX/amd64/DBXUpdate.bin",
        sha256: "2089e3125e611376cb44326b5765674255443b2484f88de97251939d18055f68",
        kind: "update",
        variable: "dbx",
        date: Some("2026-09-09"),
    },
];

/// `manifest.json`: where the files are from and what each is, in the
/// format `secureboot` reads.
fn manifest() -> String {
    let files: Vec<_> = OBJECTS
        .iter()
        .map(|object| {
            serde_json::json!({
                "name": object.name,
                "sha256": object.sha256,
                "kind": object.kind,
                "variable": object.variable,
                "date": object.date,
            })
        })
        .collect();
    let manifest = serde_json::json!({
        "format": 1,
        "source": GIT,
        "commit": COMMIT,
        "license": "BSD-2-Clause-Patent",
        "files": files,
    });
    let mut text = serde_json::to_string_pretty(&manifest).expect("a manifest of strings is JSON");
    text.push('\n');
    text
}

/// Checks that the file at `path` holds the bytes whose SHA-256 is `pinned`.
fn check(path: &std::path::Path, pinned: &str) -> Result<()> {
    let bytes = std::fs::read(path).context(|| format!("reading {}", path.display()))?;
    let found = format!("{:x}", Sha256::digest(&bytes));
    if found == pinned {
        return Ok(());
    }
    Err(Error::new(format!(
        "{} has SHA-256 {found} at commit {COMMIT} of {GIT}, not the {pinned} pinned in \
         secure_boot_objects.rs",
        path.display()
    )))
}

/// The objects fetched at the pinned commit and checked, each with its
/// path in the boot archive, and the manifest and the license beside them.
///
/// # Errors
///
/// If the repository cannot be fetched, or a file is not the one pinned.
pub fn carried(ctx: &Ctx) -> Result<Vec<(String, PathBuf)>> {
    let source = source(ctx)?;
    let mut files = Vec::new();
    for object in &OBJECTS {
        let path = source.join(object.path);
        check(&path, object.sha256)?;
        files.push((format!("{DIR}/{}", object.name), path));
    }
    files.push((format!("{DIR}/{}", LICENSE.0), license_in(&source)?));
    let folder = ctx.target.join("secure-boot-objects");
    std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
    let path = folder.join("manifest.json");
    std::fs::write(&path, manifest()).context(|| format!("writing {}", path.display()))?;
    files.push((format!("{DIR}/manifest.json"), path));
    Ok(files)
}

/// The repository at the pinned commit, as `./ob` fetched it.
fn source(ctx: &Ctx) -> Result<PathBuf> {
    let folders: Vec<String> = FOLDERS.iter().map(ToString::to_string).collect();
    ports::fetch(ctx, "secureboot-objects", GIT, COMMIT, &folders)
}

/// The repository's license file in `source`, checked.
fn license_in(source: &std::path::Path) -> Result<PathBuf> {
    let (name, pinned) = LICENSE;
    let license = source.join(name);
    check(&license, pinned)?;
    Ok(license)
}

/// The repository's license file, for the image's license manifest.
///
/// # Errors
///
/// As [`carried`].
pub fn license(ctx: &Ctx) -> Result<PathBuf> {
    license_in(&source(ctx)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_lists_every_object_with_a_pinned_hash_once() {
        let manifest: serde_json::Value = serde_json::from_str(&manifest()).unwrap();
        assert_eq!(manifest["format"], 1);
        assert_eq!(manifest["commit"], COMMIT);
        let files = manifest["files"].as_array().unwrap();
        assert_eq!(files.len(), OBJECTS.len());
        let mut names: Vec<&str> = files.iter().map(|f| f["name"].as_str().unwrap()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), OBJECTS.len());
        for object in &OBJECTS {
            assert_eq!(object.sha256.len(), 64, "{}", object.name);
            assert!(
                object.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            );
            assert!(["kek", "db", "dbx"].contains(&object.variable));
            assert!(["certificate", "update"].contains(&object.kind));
            let folder = object.path.rsplit_once('/').unwrap().0;
            assert!(FOLDERS.contains(&folder), "{} is in no fetched folder", object.path);
        }
    }

    #[test]
    fn only_the_revocation_list_has_a_date() {
        for object in &OBJECTS {
            assert_eq!(object.date.is_some(), object.variable == "dbx", "{}", object.name);
        }
    }

    #[test]
    fn a_file_that_is_not_the_pinned_one_is_refused_with_both_hashes() {
        let dir = std::env::temp_dir().join(format!("ob-objects-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("update.bin");
        std::fs::write(&path, b"abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        check(&path, abc).unwrap();
        let why = check(&path, &"0".repeat(64)).unwrap_err().to_string();
        assert!(why.contains(abc) && why.contains(&"0".repeat(64)), "{why}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
