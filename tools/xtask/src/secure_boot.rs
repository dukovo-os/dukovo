// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signing the boot programs of a build for Secure Boot (ADR 0966).
//!
//! Every build that is not the project's release signs the programs of
//! `system_release::secure_boot::SIGNED_BOOT_FILES` with the test key in
//! `tools/test-keys/secure-boot/`, so that a QEMU machine with the test
//! authority enrolled starts any image `ob` makes. The programs are signed
//! at their source, as copies beside what cargo and the memory test's
//! build wrote ([`sign_copy`]), so that every file made from them is signed
//! and the originals stay as they were built: signing those in place would
//! make the next build sign them again and stack a second signature. The
//! startup images are signed as they are made, and the test key's
//! signature is the same each time (PKCS #1 v1.5 has no randomness in
//! it), so two builds of one commit stay identical. `ob release sign`
//! strips these signatures and adds the release key's.
//!
//! When a start under Secure Boot is refused with `Security Violation`,
//! check the file with `sbverify --cert tools/test-keys/secure-boot/ca.pem`.

use std::path::{Path, PathBuf};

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

/// Where a release carries Dukovo's certificate authority, which
/// `secureboot enroll dukovo` writes to a machine's firmware.
const CA_PATH: &str = "system/boot/secure-boot/dukovo-ca.der";

/// The project's authority, in the repository, once the key ceremony made it.
const PRODUCTION_CA: &str = "releases/keys/secure-boot/ca.der";

/// The authority `root`'s tree carries: the project's when the build
/// trusts the production root (`production`) and the ceremony made the
/// file, none when it did not yet, and the test authority for every other
/// build, which is signed with the test key.
fn dukovo_ca(root: &Path, production: bool) -> Option<PathBuf> {
    if !production {
        return Some(root.join(TEST_KEYS).join("ca.der"));
    }
    Some(root.join(PRODUCTION_CA)).filter(|path| path.is_file())
}

/// The file the system tree carries at `system/boot/secure-boot/dukovo-ca.der`,
/// if there is one for this build.
#[must_use]
pub fn carried_ca(ctx: &Ctx) -> Option<(String, PathBuf)> {
    let production = crate::release::trusts_production_root(ctx);
    dukovo_ca(&ctx.root, production).map(|path| (CA_PATH.to_string(), path))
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

/// Writes a signed copy of the unsigned program `from` at `to`, with the
/// folders above it. `from` is left as it is, so the copy can be made again
/// from it.
///
/// # Errors
///
/// When `from` cannot be read or the copy written, or [`sign_image`]
/// refuses the program.
pub fn sign_copy(key: &KeyFile, from: &Path, to: &Path) -> Result<()> {
    let image = std::fs::read(from).context(|| format!("reading {}", from.display()))?;
    let signed =
        sign_image(key, &image).map_err(|why| Error::new(format!("{}: {why}", from.display())))?;
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    }
    std::fs::write(to, signed).context(|| format!("writing {}", to.display()))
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
    fn a_build_that_trusts_the_production_root_carries_the_projects_authority_when_it_exists() {
        let root = std::env::temp_dir().join(format!("ob-secure-boot-ca-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("releases/keys/secure-boot")).unwrap();
        assert_eq!(dukovo_ca(&root, true), None, "the ceremony has not made it");
        std::fs::write(root.join(PRODUCTION_CA), b"ca").unwrap();
        assert_eq!(dukovo_ca(&root, true), Some(root.join(PRODUCTION_CA)));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn any_other_build_carries_the_test_authority() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let found = dukovo_ca(&root, false).unwrap();
        assert!(found.ends_with("tools/test-keys/secure-boot/ca.der"));
        assert_eq!(std::fs::read(found).unwrap(), ca());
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
    fn a_signed_copy_has_one_signature_and_making_it_again_does_not_add_another() {
        let dir = std::env::temp_dir().join(format!("ob-secure-boot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("boot-manager.efi"), dir.join("signed/boot.efi"));
        std::fs::write(&from, program()).unwrap();
        sign_copy(&key(), &from, &to).unwrap();
        let first = std::fs::read(&to).unwrap();
        assert_eq!(pe::signatures(&first).unwrap().len(), 1);
        sign_copy(&key(), &from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), first);
        assert_eq!(std::fs::read(&from).unwrap(), program());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_is_not_a_program_is_refused_with_its_name() {
        let dir = std::env::temp_dir().join(format!("ob-secure-boot-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("memtest");
        std::fs::write(&path, b"not a program").unwrap();
        let why = sign_copy(&key(), &path, &dir.join("out")).unwrap_err().to_string();
        assert!(why.contains("memtest"), "{why}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
