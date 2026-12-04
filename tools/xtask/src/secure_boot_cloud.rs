// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Secure Boot files beside a cloud image: the folder `secure-boot/`
//! that `ob image --cloud` writes next to the image (ADR 0967).
//!
//! A cloud starts a machine with the keys its image carries, so the
//! image's keys are Dukovo's: Dukovo's certificate as PK, KEK and db, and
//! Microsoft's two KEK certificates, so that Microsoft's signed updates of
//! db and dbx still apply. The revocation list is Microsoft's. Google Cloud
//! takes each key as a file (`pk.der`, `kek-*.der`, `db-dukovo.der`,
//! `dbx.bin`) named in `gcloud.txt`'s command. AWS takes all four
//! variables in one blob that its own tool, `uefivars.py` of
//! python-uefivars, makes from signature lists (`pk.esl`, `kek.esl`,
//! `db.esl` and `dbx.bin`); `aws.txt` gives that step and the command that
//! registers the image with the blob.
//!
//! Everything is read from the system tree the image was made from, never
//! from the repository, so the folder holds what the image starts: Dukovo's
//! certificate at `boot/secure-boot/dukovo-ca.der` and Microsoft's carried
//! files with their `manifest.json` ([`crate::secure_boot_objects`]). A tree
//! with no certificate (a release before the key ceremony) gets no folder.
//!
//! The blob itself is left to AWS's tool: AWS documents how to make it
//! with `uefivars.py`, not how it is laid out, and a blob written here
//! could not be checked against what AWS reads.
//!
//! When a cloud refuses an image's keys, read the folder's files with
//! `openssl x509 -inform der -in FILE -noout -subject` and compare them with
//! the system's `/system/boot/secure-boot/`.

use std::path::Path;

use authenticode::cert::Certificate;
use authenticode::esl::{self, CERT_X509, Entry, Guid};
use system_release::secure_boot::OWNER;

use crate::process::step;
use crate::{Context, Error, Result, bail};

/// Where the system tree carries Dukovo's certificate.
const CA: &str = "boot/secure-boot/dukovo-ca.der";

/// Where it carries Microsoft's files, with their manifest.
const MICROSOFT: &str = "boot/secure-boot/microsoft";

/// Microsoft's owner GUID, which its KEK certificates carry in the
/// variable.
const MICROSOFT_OWNER: Guid = Guid::from_fields(
    0x77fa_9abd,
    0x0359,
    0x4d32,
    [0xbd, 0x60, 0x28, 0xf4, 0xe7, 0x8f, 0x78, 0x4b],
);

/// The years of Microsoft's KEK certificates a cloud image carries: the
/// 2011 one signs the updates Microsoft has published, the 2023 one the
/// updates that follow.
const KEK_YEARS: [&str; 2] = ["2011", "2023"];

/// The size of an `EFI_TIME`.
const TIME_SIZE: usize = 16;

/// The size of a `WIN_CERTIFICATE_UEFI_GUID` before its signature: its
/// length, revision, type and the type's GUID.
const CERTIFICATE_HEADER: usize = 24;

/// What `write` made.
#[derive(Debug, PartialEq, Eq)]
pub enum Folder {
    /// The files are in the folder.
    Written,
    /// The system tree carries no certificate of Dukovo's, so there is
    /// nothing to enroll and no folder.
    NoCertificate,
}

/// The files of the tree that a cloud's variables are made of.
struct Keys {
    ca: Vec<u8>,
    /// Microsoft's KEKs, as (year, DER) in [`KEK_YEARS`]' order.
    microsoft: Vec<(&'static str, Vec<u8>)>,
    /// The revocation list's signature lists, without the signed write's
    /// header and signature.
    dbx: Vec<u8>,
}

/// Writes the folder `folder` for the cloud image named `image`
/// (`dukovo-VERSION-x86_64-cloud.img`) from the system tree `system`. The
/// files hold no date, so the same tree makes the same files.
///
/// # Errors
///
/// When a file the tree must carry is missing or is not what it should be
/// (Microsoft's KEK of a year, the revocation list, a certificate), or the
/// folder cannot be written.
pub fn write(system: &Path, folder: &Path, image: &str) -> Result<Folder> {
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("removing {}", folder.display()))?;
    }
    let ca_path = system.join(CA);
    if !ca_path.exists() {
        return Ok(Folder::NoCertificate);
    }
    let keys = read_keys(system, &ca_path)?;
    let [pk, kek, db] = signature_lists_of(&keys)?;
    std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    let put = |name: &str, bytes: &[u8]| {
        let path = folder.join(name);
        std::fs::write(&path, bytes).context(|| format!("writing {}", path.display()))
    };
    put("pk.der", &keys.ca)?;
    put("kek-dukovo.der", &keys.ca)?;
    for (year, der) in &keys.microsoft {
        put(&format!("kek-microsoft-{year}.der"), der)?;
    }
    put("db-dukovo.der", &keys.ca)?;
    put("dbx.bin", &keys.dbx)?;
    put("gcloud.txt", gcloud_command(image).as_bytes())?;
    put("pk.esl", &pk)?;
    put("kek.esl", &kek)?;
    put("db.esl", &db)?;
    put("aws.txt", aws_command(image).as_bytes())?;
    Ok(Folder::Written)
}

/// Reads the certificates and the revocation list from the tree.
fn read_keys(system: &Path, ca_path: &Path) -> Result<Keys> {
    let read = |path: &Path| std::fs::read(path).context(|| format!("reading {}", path.display()));
    let ca = read(ca_path)?;
    Certificate::parse(&ca).map_err(|why| {
        Error::new(format!("{} is not a certificate in DER: {why}", ca_path.display()))
    })?;
    let directory = system.join(MICROSOFT);
    let manifest_path = directory.join("manifest.json");
    let manifest: serde_json::Value = serde_json::from_slice(&read(&manifest_path)?)
        .map_err(|why| Error::new(format!("reading {}: {why}", manifest_path.display())))?;
    let entries = manifest["files"]
        .as_array()
        .ok_or_else(|| Error::new(format!("{} lists no files", manifest_path.display())))?;
    let named = |kind: &str, variable: &str| -> Vec<&str> {
        entries
            .iter()
            .filter(|entry| entry["kind"] == kind && entry["variable"] == variable)
            .filter_map(|entry| entry["name"].as_str())
            .collect()
    };
    let mut microsoft = Vec::new();
    for year in KEK_YEARS {
        let name = named("certificate", "kek")
            .into_iter()
            .find(|name| year_of(name) == Some(year))
            .ok_or_else(|| {
                Error::new(format!(
                    "{} lists no Microsoft KEK certificate of {year}, which a cloud image's keys \
                     carry",
                    manifest_path.display()
                ))
            })?;
        let path = directory.join(name);
        let der = read(&path)?;
        Certificate::parse(&der).map_err(|why| {
            Error::new(format!("{} is not a certificate in DER: {why}", path.display()))
        })?;
        microsoft.push((year, der));
    }
    let [name] = named("update", "dbx")[..] else {
        bail!("{} must list one revocation list of dbx", manifest_path.display());
    };
    let dbx = signature_lists(&read(&directory.join(name))?)
        .map_err(|why| Error::new(format!("{name}: {why}")))?;
    Ok(Keys { ca, microsoft, dbx })
}

/// The year a carried certificate's name ends with, as in
/// `kek-2k-ca-2023.der`.
fn year_of(name: &str) -> Option<&str> {
    let year = name.strip_suffix(".der")?.rsplit('-').next()?;
    (year.len() == 4 && year.bytes().all(|byte| byte.is_ascii_digit())).then_some(year)
}

/// The signature lists of a signed write of a key variable (an
/// `EFI_VARIABLE_AUTHENTICATION_2` payload, which is what Microsoft
/// publishes): what follows its time and its certificate.
fn signature_lists(payload: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let length = payload
        .get(TIME_SIZE..TIME_SIZE + 4)
        .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize)
        .filter(|length| *length >= CERTIFICATE_HEADER)
        .ok_or("is not a signed write: its certificate is missing")?;
    let lists = payload
        .get(TIME_SIZE + length..)
        .ok_or("is not a signed write: its certificate runs past its end")?;
    let parsed = esl::parse(lists).map_err(|why| format!("holds no signature lists: {why}"))?;
    if parsed.is_empty() {
        return Err("holds no signature lists".into());
    }
    Ok(lists.to_vec())
}

/// `gcloud.txt`: the command that makes the image, run from the folder
/// the image and `secure-boot/` are in.
///
/// Google Cloud's image names take lowercase letters, digits and hyphens,
/// so the version's dots become hyphens.
fn gcloud_command(image: &str) -> String {
    let name: String = image
        .trim_end_matches(".img")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let archive = image.replace(".img", ".tar.gz");
    format!(
        "# Google Cloud takes a raw disk as disk.raw in a tar.gz file in a bucket:\n\
         #   cp {image} disk.raw && tar --format=oldgnu -Sczf {archive} disk.raw\n\
         #   gcloud storage cp {archive} gs://BUCKET/\n\
         gcloud compute images create {name} --source-uri=gs://BUCKET/{archive} \
         --guest-os-features=UEFI_COMPATIBLE \
         --platform-key-file=secure-boot/pk.der \
         --key-exchange-key-file=secure-boot/kek-dukovo.der,secure-boot/kek-microsoft-2011.der,\
         secure-boot/kek-microsoft-2023.der \
         --signature-database-file=secure-boot/db-dukovo.der \
         --forbidden-database-file=secure-boot/dbx.bin\n"
    )
}

/// `aws.txt`: the step that makes AWS's blob of the variables, and the
/// command that registers the image from its snapshot with it, both run
/// from the folder the image and `secure-boot/` are in.
fn aws_command(image: &str) -> String {
    let name = image.trim_end_matches(".img");
    format!(
        "# AWS takes the variables in one blob, which uefivars.py of AWS's\n\
         # python-uefivars (https://github.com/awslabs/python-uefivars) makes:\n\
         uefivars.py -i none -o aws -O {BLOB} -P secure-boot/pk.esl -K secure-boot/kek.esl \
         --db secure-boot/db.esl --dbx secure-boot/dbx.bin\n\
         # Import {image} as a snapshot, as the handbook's AWS section shows, and\n\
         # register it with the blob and the snapshot's ID:\n\
         aws ec2 register-image --name {name} --architecture x86_64 --virtualization-type hvm \
         --ena-support --root-device-name /dev/xvda \
         --block-device-mappings 'DeviceName=/dev/xvda,Ebs={{SnapshotId=snap-...}}' \
         --boot-mode uefi --uefi-data \"$(cat {BLOB})\"\n"
    )
}

/// Where `aws.txt` has `uefivars.py` write the blob.
const BLOB: &str = "secure-boot/uefi-data.bin";

/// `pk.esl`, `kek.esl` and `db.esl`: the keys as the signature lists the
/// variables hold, each certificate with its owner's GUID, which is what
/// AWS's `uefivars.py` takes for PK, KEK and db.
fn signature_lists_of(keys: &Keys) -> Result<[Vec<u8>; 3]> {
    let owned = |der: &[u8], owner| {
        esl::write(CERT_X509, &[Entry { owner, data: der }])
            .map_err(|why| Error::new(format!("making a signature list: {why}")))
    };
    let pk = owned(&keys.ca, OWNER)?;
    let mut kek = owned(&keys.ca, OWNER)?;
    for (_, der) in &keys.microsoft {
        kek.extend(owned(der, MICROSOFT_OWNER)?);
    }
    let db = owned(&keys.ca, OWNER)?;
    Ok([pk, kek, db])
}

/// Says in `ob`'s output what `write` made.
pub fn report(folder: &Folder, path: &Path) {
    match folder {
        Folder::Written => {
            step(&format!("Secure Boot files for the clouds are in {}", path.display()));
        }
        Folder::NoCertificate => step(
            "No Secure Boot folder: the system carries no certificate of Dukovo's (a release \
             before its key ceremony), so the image has nothing to enroll",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use authenticode::auth2::{self, KEY_VARIABLE, Time, Write};
    use authenticode::esl::CERT_SHA256;

    const IMAGE: &str = "dukovo-1.0.0-alpha.1-x86_64-cloud.img";

    fn test_key(name: &str) -> Vec<u8> {
        let keys = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test-keys/secure-boot");
        std::fs::read(keys.join(name)).unwrap()
    }

    /// The revocation list as Microsoft publishes it: a signed write whose
    /// signature is the fixture's own, and two hashes.
    fn revocation_list() -> (Vec<u8>, Vec<u8>) {
        let hashes = [[1u8; 32], [2u8; 32]];
        let entries: Vec<Entry<'_>> =
            hashes.iter().map(|hash| Entry { owner: MICROSOFT_OWNER, data: hash }).collect();
        let lists = esl::write(CERT_SHA256, &entries).unwrap();
        let time = Time { year: 2026, month: 9, day: 9, hour: 0, minute: 0, second: 0 };
        let write = Write {
            name: "dbx",
            vendor: auth2::IMAGE_SECURITY_DATABASE,
            attributes: KEY_VARIABLE,
            time,
            data: &lists,
        };
        (auth2::unsigned(&write), lists)
    }

    /// A system tree as a release carries it, with the manifest's two
    /// KEKs (the test authority's certificates stand in for Microsoft's)
    /// and the revocation list; `ca` is whether Dukovo's certificate is
    /// there.
    fn tree(name: &str, ca: bool) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("ob-cloud-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let secure = root.join("system/boot/secure-boot");
        let microsoft = secure.join("microsoft");
        std::fs::create_dir_all(&microsoft).unwrap();
        if ca {
            std::fs::write(secure.join("dukovo-ca.der"), test_key("ca.der")).unwrap();
        }
        std::fs::write(microsoft.join("kek-ca-2011.der"), test_key("signing.der")).unwrap();
        std::fs::write(microsoft.join("kek-2k-ca-2023.der"), test_key("ca.der")).unwrap();
        std::fs::write(microsoft.join("dbx-x64.auth"), revocation_list().0).unwrap();
        let manifest = serde_json::json!({"format": 1, "files": [
            {"name": "kek-ca-2011.der", "kind": "certificate", "variable": "kek"},
            {"name": "kek-2k-ca-2023.der", "kind": "certificate", "variable": "kek"},
            {"name": "db-microsoft-uefi-ca-2023.der", "kind": "certificate", "variable": "db"},
            {"name": "dbx-x64.auth", "kind": "update", "variable": "dbx"},
        ]});
        std::fs::write(microsoft.join("manifest.json"), manifest.to_string()).unwrap();
        root
    }

    fn written(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let root = tree(name, true);
        let folder = root.join("secure-boot");
        assert_eq!(write(&root.join("system"), &folder, IMAGE).unwrap(), Folder::Written);
        (root, folder)
    }

    #[test]
    fn every_file_is_there_and_holds_what_it_should() {
        let (root, folder) = written("files");
        let ca = test_key("ca.der");
        let read = |name: &str| std::fs::read(folder.join(name)).unwrap();
        assert_eq!(read("pk.der"), ca);
        assert_eq!(read("kek-dukovo.der"), ca);
        assert_eq!(read("db-dukovo.der"), ca);
        assert_eq!(read("kek-microsoft-2011.der"), test_key("signing.der"));
        assert_eq!(read("kek-microsoft-2023.der"), ca);
        assert_eq!(read("dbx.bin"), revocation_list().1);
        let mut names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "aws.txt",
                "db-dukovo.der",
                "db.esl",
                "dbx.bin",
                "gcloud.txt",
                "kek-dukovo.der",
                "kek-microsoft-2011.der",
                "kek-microsoft-2023.der",
                "kek.esl",
                "pk.der",
                "pk.esl",
            ]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_command_lines_name_the_files_as_written() {
        let (root, folder) = written("commands");
        let gcloud = std::fs::read_to_string(folder.join("gcloud.txt")).unwrap();
        let line = gcloud.lines().find(|line| line.starts_with("gcloud ")).unwrap();
        assert!(
            line.starts_with("gcloud compute images create dukovo-1-0-0-alpha-1-x86-64-cloud "),
            "{line}"
        );
        assert!(line.contains("--guest-os-features=UEFI_COMPATIBLE"), "{line}");
        let mut named = 0;
        for flag in line.split(' ').filter(|word| word.contains("-file=")) {
            let (_, files) = flag.split_once('=').unwrap();
            for file in files.split(',') {
                let path = root.join(file);
                assert!(path.exists(), "{file} is named by {flag} and is not written");
                named += 1;
            }
        }
        assert_eq!(named, 6);
        let aws = std::fs::read_to_string(folder.join("aws.txt")).unwrap();
        let make = aws.lines().find(|line| line.starts_with("uefivars.py ")).unwrap();
        let words: Vec<&str> = make.split(' ').collect();
        let after = |flag: &str| words[words.iter().position(|word| *word == flag).unwrap() + 1];
        for flag in ["-P", "-K", "--db", "--dbx"] {
            assert!(
                root.join(after(flag)).exists(),
                "{flag} names {} and it is not written",
                after(flag)
            );
        }
        assert_eq!((after("-i"), after("-o"), after("-O")), ("none", "aws", BLOB));
        let line = aws.lines().find(|line| line.starts_with("aws ")).unwrap();
        assert!(line.contains("--boot-mode uefi"), "{line}");
        assert!(line.contains(&format!("--uefi-data \"$(cat {BLOB})\"")), "{line}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dbx_bin_is_the_signature_lists_without_the_signed_writes_header() {
        let (root, folder) = written("dbx");
        let bin = std::fs::read(folder.join("dbx.bin")).unwrap();
        let lists = esl::parse(&bin).unwrap();
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].kind, CERT_SHA256);
        assert_eq!(lists[0].entries.len(), 2);
        assert_eq!(lists[0].entries[1].data, [2u8; 32]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_signature_lists_for_aws_hold_each_certificate_with_its_owner() {
        let (root, folder) = written("lists");
        let ca = test_key("ca.der");
        let certificates = |name: &str| -> Vec<(Guid, Vec<u8>)> {
            let bytes = std::fs::read(folder.join(name)).unwrap();
            esl::parse(&bytes)
                .unwrap()
                .iter()
                .inspect(|list| assert_eq!(list.kind, CERT_X509))
                .flat_map(|list| list.entries.iter().map(|e| (e.owner, e.data.to_vec())))
                .collect()
        };
        assert_eq!(certificates("pk.esl"), [(OWNER, ca.clone())]);
        assert_eq!(
            certificates("kek.esl"),
            [
                (OWNER, ca.clone()),
                (MICROSOFT_OWNER, test_key("signing.der")),
                (MICROSOFT_OWNER, ca.clone())
            ]
        );
        assert_eq!(certificates("db.esl"), [(OWNER, ca)]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_tree_without_a_certificate_gets_no_folder_and_loses_an_older_one() {
        let root = tree("none", false);
        let folder = root.join("secure-boot");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("pk.der"), b"left by an earlier image").unwrap();
        let made = write(&root.join("system"), &folder, IMAGE).unwrap();
        assert_eq!(made, Folder::NoCertificate);
        assert!(!folder.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_missing_microsoft_kek_is_refused_by_its_year() {
        let root = tree("year", true);
        let manifest = root.join("system/boot/secure-boot/microsoft/manifest.json");
        let text = std::fs::read_to_string(&manifest).unwrap().replace("kek-2k-ca-2023", "x-2024");
        std::fs::write(&manifest, text).unwrap();
        let why =
            write(&root.join("system"), &root.join("secure-boot"), IMAGE).unwrap_err().to_string();
        assert!(why.contains("KEK certificate of 2023"), "{why}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_revocation_list_that_is_not_a_signed_write_is_refused() {
        let root = tree("bad-dbx", true);
        let list = root.join("system/boot/secure-boot/microsoft/dbx-x64.auth");
        std::fs::write(&list, b"short").unwrap();
        let why =
            write(&root.join("system"), &root.join("secure-boot"), IMAGE).unwrap_err().to_string();
        assert!(why.contains("dbx-x64.auth"), "{why}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_kek_is_named_by_the_year_its_file_ends_with() {
        assert_eq!(year_of("kek-ca-2011.der"), Some("2011"));
        assert_eq!(year_of("kek-2k-ca-2023.der"), Some("2023"));
        assert_eq!(year_of("kek-2k-ca.der"), None);
        assert_eq!(year_of("kek-2011"), None);
    }
}
