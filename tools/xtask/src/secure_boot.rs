// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signing the boot programs of a build for Secure Boot (ADR 0966).
//!
//! Every build that is not the project's release signs the programs of
//! `system_release::secure_boot::SIGNED_BOOT_FILES` with the test key in
//! `tools/test-keys/secure-boot/`, so that a QEMU machine with the test
//! authority enrolled starts any image `ob` makes. [`image::stage_system`]
//! signs the boot manager and the memory test of the slot it stages,
//! [`image::restage_startup`] the startup images it makes, and the test
//! image's `boot/tests.efi` is signed where it is made. A signature by
//! this key is the same each time (PKCS #1 v1.5 has no randomness in it),
//! so two builds of one commit stay identical; `ob release sign` strips
//! these signatures and adds the release key's.
//!
//! When a start under Secure Boot is refused with `Security Violation`,
//! check the file with `sbverify --cert tools/test-keys/secure-boot/ca.pem`.
//!
//! [`image::stage_system`]: crate::image::stage_system
//! [`image::restage_startup`]: crate::image::restage_startup

use std::path::Path;

use authenticode::key::KeyFile;
use authenticode::{pe, pkcs7};

use crate::{Context, Ctx, Error, Result};

/// The test keys' folder, from the repository's root.
const TEST_KEYS: &str = "tools/test-keys/secure-boot";

/// The test key, with its certificate.
///
/// # Errors
///
/// When the key files cannot be read or are not a key and its certificate.
pub fn test_key(ctx: &Ctx) -> Result<KeyFile> {
    let read = |name: &str| {
        let path = ctx.root.join(TEST_KEYS).join(name);
        std::fs::read(&path).context(|| format!("reading {}", path.display()))
    };
    KeyFile::new(&read("signing-key.pk8")?, read("signing.der")?)
        .map_err(|why| Error::new(format!("the Secure Boot test key: {why}")))
}

/// The PE file `image`, signed with `key`.
///
/// # Errors
///
/// When `image` is a file the signature format cannot cover, say one with
/// sections that do not follow its headers end to end.
pub fn sign_image(key: &KeyFile, image: &[u8]) -> Result<Vec<u8>> {
    let refused = |why: authenticode::Error| Error::new(format!("signing a boot program: {why}"));
    let hash = pe::image_hash(image).map_err(refused)?;
    let signature = pkcs7::authenticode(&hash, key, &[]).map_err(refused)?;
    pe::add_signature(image, &signature).map_err(refused)
}

/// Signs the file at `path` where it is, keeping its mode and its time,
/// which a build's listing records.
///
/// # Errors
///
/// When the file cannot be read or written, or [`sign_image`] refuses it.
pub fn sign_file(key: &KeyFile, path: &Path) -> Result<()> {
    let shown = path.display();
    let image = std::fs::read(path).context(|| format!("reading {shown}"))?;
    let signed = sign_image(key, &image).map_err(|why| Error::new(format!("{shown}: {why}")))?;
    let modified = std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .context(|| format!("reading the time of {shown}"))?;
    std::fs::write(path, signed).context(|| format!("writing {shown}"))?;
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(modified))
        .context(|| format!("dating {shown}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use authenticode::cert::Certificate;
    use startup_image::pe::{test_stub, with_sections};

    fn key() -> KeyFile {
        let keys = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test-keys/secure-boot");
        let read = |name: &str| std::fs::read(keys.join(name)).unwrap();
        KeyFile::new(&read("signing-key.pk8"), read("signing.der")).unwrap()
    }

    fn ca() -> Vec<u8> {
        let ca = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test-keys/secure-boot/ca.der");
        std::fs::read(ca).unwrap()
    }

    fn program() -> Vec<u8> {
        with_sections(&test_stub(), &[(".sbat", b"sbat,1,SBAT Version,sbat,1,u\n")]).unwrap()
    }

    #[test]
    fn a_signed_program_verifies_against_the_test_authority_and_signing_again_is_the_same() {
        let signed = sign_image(&key(), &program()).unwrap();
        let ca = ca();
        let trusted = [Certificate::parse(&ca).unwrap()];
        pe::verify(&signed, &trusted).unwrap();
        assert_eq!(sign_image(&key(), &program()).unwrap(), signed);
        assert_eq!(pe::strip(&signed).unwrap(), program());
    }

    #[test]
    fn signing_a_file_keeps_its_time_and_mode() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("ob-secure-boot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("boot.efi");
        std::fs::write(&path, program()).unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        sign_file(&key(), &path).unwrap();
        let metadata = std::fs::metadata(&path).unwrap();
        assert_eq!(metadata.modified().unwrap(), time);
        assert_eq!(metadata.permissions().mode() & 0o7777, 0o644);
        assert_eq!(pe::signatures(&std::fs::read(&path).unwrap()).unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_is_not_a_program_is_refused_with_its_name() {
        let dir = std::env::temp_dir().join(format!("ob-secure-boot-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("memtest");
        std::fs::write(&path, b"not a program").unwrap();
        let why = sign_file(&key(), &path).unwrap_err().to_string();
        assert!(why.contains("memtest"), "{why}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
