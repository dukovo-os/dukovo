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
//! `dbx.bin`) named in `gcloud.txt`'s command; AWS takes all four
//! variables in one blob, `uefi-data.bin`, named in `aws.txt`'s.
//!
//! Everything is read from the system tree the image was made from, never
//! from the repository, so the folder holds what the image starts: Dukovo's
//! certificate at `boot/secure-boot/dukovo-ca.der` and Microsoft's carried
//! files with their `manifest.json` ([`crate::secure_boot_objects`]). A tree
//! with no certificate (a release before the key ceremony) gets no folder.
//!
//! AWS publishes the blob's envelope only through the user guide's pages on
//! `python-uefivars`: the file is Base64 text of a binary envelope with
//! the magic `AMZNUEFI`, a CRC-32C, a version and a zlib stream of the
//! variables. How a variable is laid out in that stream is not published
//! beyond the tool's own output; [`aws_blob`] says which layout it writes.
//! The tests read the blob back with a reader of their own and, when
//! `uefivars` is installed, with the tool.
//!
//! When a cloud refuses an image's keys, read the folder's files with
//! `openssl x509 -inform der -in FILE -noout -subject` and compare them with
//! the system's `/system/boot/secure-boot/`.

use std::path::Path;

use authenticode::auth2::{self, Time};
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
/// (`dukovo-VERSION-x86_64-cloud.img`) from the system tree `system`.
/// `time` is the day the variables are dated, seconds since 1970; a build
/// with `SOURCE_DATE_EPOCH` set makes the same files each time.
///
/// # Errors
///
/// When a file the tree must carry is missing or is not what it should be
/// (Microsoft's KEK of a year, the revocation list, a certificate), or the
/// folder cannot be written.
pub fn write(system: &Path, folder: &Path, image: &str, time: u64) -> Result<Folder> {
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("removing {}", folder.display()))?;
    }
    let ca_path = system.join(CA);
    if !ca_path.exists() {
        return Ok(Folder::NoCertificate);
    }
    let keys = read_keys(system, &ca_path)?;
    let time = Time::from_unix(i64::try_from(time).unwrap_or(0))
        .ok_or_else(|| Error::new("the image's date is outside the years an EFI_TIME holds"))?;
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
    put("uefi-data.bin", &aws_blob(&keys, time)?)?;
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

/// `aws.txt`: the command that registers the image from its snapshot,
/// run from the folder the image and `secure-boot/` are in.
fn aws_command(image: &str) -> String {
    let name = image.trim_end_matches(".img");
    format!(
        "# Import {image} as a snapshot first, as the handbook's AWS section shows.\n\
         aws ec2 register-image --name {name} --architecture x86_64 --virtualization-type hvm \
         --ena-support --root-device-name /dev/xvda \
         --block-device-mappings 'DeviceName=/dev/xvda,Ebs={{SnapshotId=snap-...}}' \
         --boot-mode uefi --uefi-data \"$(cat secure-boot/uefi-data.bin)\"\n"
    )
}

/// A variable of the blob.
struct Variable<'a> {
    name: &'static str,
    vendor: Guid,
    contents: &'a [u8],
}

/// The four variables of a cloud machine, in the order the firmware
/// lists them.
fn variables<'a>(pk: &'a [u8], kek: &'a [u8], db: &'a [u8], dbx: &'a [u8]) -> [Variable<'a>; 4] {
    [
        Variable { name: "PK", vendor: auth2::GLOBAL_VARIABLE, contents: pk },
        Variable { name: "KEK", vendor: auth2::GLOBAL_VARIABLE, contents: kek },
        Variable { name: "db", vendor: auth2::IMAGE_SECURITY_DATABASE, contents: db },
        Variable { name: "dbx", vendor: auth2::IMAGE_SECURITY_DATABASE, contents: dbx },
    ]
}

/// The bytes of `uefi-data.bin`: the Base64 text of the blob's envelope.
///
/// The envelope is AWS's, as the user guide's tool writes it: the magic
/// `AMZNUEFI`, the CRC-32C of what follows it (version and stream), a
/// version of 0, and a zlib stream. The stream holds the number of
/// variables (u64) and each variable as: its name's length (u64) and
/// UTF-8 bytes, its vendor GUID (16 bytes), its attributes (u32), its
/// contents' length (u64) and bytes, and for a variable written with
/// time-based authentication, the `EFI_TIME` of the write and the SHA-256
/// of its signer's certificate, which is zeros for a write that is not
/// signed. All integers are little-endian. The stream is stored, not
/// compressed: a zlib reader takes it all the same.
fn aws_blob(keys: &Keys, time: Time) -> Result<Vec<u8>> {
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
    let all = variables(&pk, &kek, &db, &keys.dbx);
    let mut stream = (all.len() as u64).to_le_bytes().to_vec();
    for variable in &all {
        stream.extend((variable.name.len() as u64).to_le_bytes());
        stream.extend(variable.name.as_bytes());
        stream.extend(variable.vendor.0);
        stream.extend(auth2::KEY_VARIABLE.to_le_bytes());
        stream.extend((variable.contents.len() as u64).to_le_bytes());
        stream.extend(variable.contents);
        stream.extend(efi_time(time));
        stream.extend([0; 32]);
    }
    let mut checked = 0u32.to_le_bytes().to_vec();
    checked.extend(zlib_stored(&stream));
    let mut blob = b"AMZNUEFI".to_vec();
    blob.extend(crc32c(&checked).to_le_bytes());
    blob.extend(checked);
    Ok(base64(&blob).into_bytes())
}

/// The `EFI_TIME` of `time`: nanoseconds, time zone and daylight saving
/// zero, as the specification asks of these writes.
fn efi_time(time: Time) -> [u8; TIME_SIZE] {
    let mut bytes = [0; TIME_SIZE];
    bytes[..2].copy_from_slice(&time.year.to_le_bytes());
    bytes[2..7].copy_from_slice(&[time.month, time.day, time.hour, time.minute, time.second]);
    bytes
}

/// `data` as a zlib stream of stored blocks (RFC 1950 and 1951).
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    // The block length field holds 16 bits.
    const BLOCK: usize = 0xffff;
    let mut out = vec![0x78, 0x01];
    let mut blocks = data.chunks(BLOCK).peekable();
    if blocks.peek().is_none() {
        out.extend([1, 0, 0, 0xff, 0xff]);
    }
    while let Some(block) = blocks.next() {
        let length = u16::try_from(block.len()).expect("a block is at most 0xffff bytes");
        out.push(u8::from(blocks.peek().is_none()));
        out.extend(length.to_le_bytes());
        out.extend((!length).to_le_bytes());
        out.extend(block);
    }
    out.extend(adler32(data).to_be_bytes());
    out
}

/// The Adler-32 checksum that ends a zlib stream.
fn adler32(data: &[u8]) -> u32 {
    let (mut low, mut high) = (1u32, 0u32);
    for byte in data {
        low = (low + u32::from(*byte)) % 65_521;
        high = (high + low) % 65_521;
    }
    high << 16 | low
}

/// CRC-32C (Castagnoli), bit by bit: the blob is a few kilobytes.
fn crc32c(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { crc >> 1 ^ 0x82f6_3b78 } else { crc >> 1 };
        }
    }
    !crc
}

/// Base64's alphabet (RFC 4648).
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `data` as Base64 text with padding.
fn base64(data: &[u8]) -> String {
    let mut text = String::with_capacity(data.len().div_ceil(3) * 4);
    for group in data.chunks(3) {
        let word = group
            .iter()
            .enumerate()
            .fold(0u32, |word, (at, byte)| word | u32::from(*byte) << (16 - 8 * at));
        for at in 0..4 {
            if at <= group.len() {
                text.push(char::from(ALPHABET[(word >> (18 - 6 * at) & 63) as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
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
    use authenticode::auth2::{KEY_VARIABLE, Write};
    use authenticode::esl::CERT_SHA256;

    const IMAGE: &str = "dukovo-1.0.0-alpha.1-x86_64-cloud.img";
    const TIME: u64 = 1_790_000_000;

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
        assert_eq!(write(&root.join("system"), &folder, IMAGE, TIME).unwrap(), Folder::Written);
        (root, folder)
    }

    fn base64_decode(text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let mut word = 0u32;
        let mut count = 0;
        for c in text.bytes().filter(|c| *c != b'=') {
            let value = ALPHABET.iter().position(|a| *a == c).expect("Base64 text");
            word = word << 6 | u32::try_from(value).unwrap();
            count += 1;
            if count == 4 {
                out.extend(&word.to_be_bytes()[1..]);
                (word, count) = (0, 0);
            }
        }
        match count {
            2 => out.push((word >> 4) as u8),
            3 => out.extend(&((word >> 2) as u16).to_be_bytes()),
            _ => {}
        }
        out
    }

    fn inflate_stored(stream: &[u8]) -> Vec<u8> {
        let (mut out, mut at) = (Vec::new(), 2);
        loop {
            let last = stream[at] & 1 == 1;
            assert_eq!(stream[at] & 6, 0, "a stored block");
            let length = usize::from(u16::from_le_bytes([stream[at + 1], stream[at + 2]]));
            let complement = u16::from_le_bytes([stream[at + 3], stream[at + 4]]);
            assert_eq!(complement, !u16::try_from(length).unwrap());
            out.extend(&stream[at + 5..at + 5 + length]);
            at += 5 + length;
            if last {
                break;
            }
        }
        assert_eq!(stream[at..], adler32(&out).to_be_bytes());
        out
    }

    /// The blob's variables as (name, vendor, attributes, contents, time,
    /// digest), read back from a file's text.
    type Read = (String, Guid, u32, Vec<u8>, Vec<u8>, Vec<u8>);

    fn read_blob(text: &[u8]) -> Vec<Read> {
        let blob = base64_decode(std::str::from_utf8(text).unwrap());
        assert_eq!(&blob[..8], b"AMZNUEFI");
        assert_eq!(u32::from_le_bytes(blob[8..12].try_into().unwrap()), crc32c(&blob[12..]));
        assert_eq!(blob[12..16], [0; 4]);
        let stream = inflate_stored(&blob[16..]);
        let mut at = 0;
        let mut take = |length: usize| {
            at += length;
            &stream[at - length..at]
        };
        let number = |bytes: &[u8]| usize::try_from(u64::from_le_bytes(bytes.try_into().unwrap()));
        let count = number(take(8)).unwrap();
        let mut variables = Vec::new();
        for _ in 0..count {
            let name_length = number(take(8)).unwrap();
            let name = String::from_utf8(take(name_length).to_vec()).unwrap();
            let vendor = Guid(take(16).try_into().unwrap());
            let attributes = u32::from_le_bytes(take(4).try_into().unwrap());
            let contents_length = number(take(8)).unwrap();
            let contents = take(contents_length).to_vec();
            let time = take(16).to_vec();
            let digest = take(32).to_vec();
            variables.push((name, vendor, attributes, contents, time, digest));
        }
        assert_eq!(at, stream.len());
        variables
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
                "dbx.bin",
                "gcloud.txt",
                "kek-dukovo.der",
                "kek-microsoft-2011.der",
                "kek-microsoft-2023.der",
                "pk.der",
                "uefi-data.bin",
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
        let line = aws.lines().find(|line| line.starts_with("aws ")).unwrap();
        assert!(line.contains("--boot-mode uefi"), "{line}");
        assert!(line.contains("--uefi-data \"$(cat secure-boot/uefi-data.bin)\""), "{line}");
        assert!(root.join("secure-boot/uefi-data.bin").exists());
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
    fn the_aws_blob_reads_back_with_all_four_variables() {
        let (root, folder) = written("blob");
        let variables = read_blob(&std::fs::read(folder.join("uefi-data.bin")).unwrap());
        let names: Vec<_> = variables.iter().map(|variable| variable.0.as_str()).collect();
        assert_eq!(names, ["PK", "KEK", "db", "dbx"]);
        let ca = test_key("ca.der");
        let certificates = |at: usize| -> Vec<(Guid, Vec<u8>)> {
            esl::parse(&variables[at].3)
                .unwrap()
                .iter()
                .flat_map(|list| list.entries.iter().map(|e| (e.owner, e.data.to_vec())))
                .collect()
        };
        assert_eq!(certificates(0), [(OWNER, ca.clone())]);
        assert_eq!(
            certificates(1),
            [
                (OWNER, ca.clone()),
                (MICROSOFT_OWNER, test_key("signing.der")),
                (MICROSOFT_OWNER, ca.clone())
            ]
        );
        assert_eq!(certificates(2), [(OWNER, ca)]);
        assert_eq!(variables[3].3, revocation_list().1);
        for variable in &variables {
            assert_eq!(variable.2, KEY_VARIABLE);
            assert_eq!(variable.4[..7], [0xea, 0x07, 9, 21, 14, 13, 20]);
            assert_eq!(variable.5, [0; 32]);
        }
        assert_eq!(variables[0].1, auth2::GLOBAL_VARIABLE);
        assert_eq!(variables[2].1, auth2::IMAGE_SECURITY_DATABASE);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_blob_is_what_uefivars_reads_when_it_is_installed() {
        let (root, folder) = written("oracle");
        let output = std::process::Command::new("uefivars")
            .args(["-o", "json", "-i", "aws", "-I"])
            .arg(folder.join("uefi-data.bin"))
            .output();
        let Ok(output) = output else {
            eprintln!(
                "uefivars is not installed: the blob is checked with this file's reader only"
            );
            std::fs::remove_dir_all(root).unwrap();
            return;
        };
        let json = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "uefivars refused the blob: {json}");
        for name in ["PK", "KEK", "db", "dbx"] {
            assert!(json.contains(&format!("\"{name}\"")), "uefivars found no {name}: {json}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_tree_without_a_certificate_gets_no_folder_and_loses_an_older_one() {
        let root = tree("none", false);
        let folder = root.join("secure-boot");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("pk.der"), b"left by an earlier image").unwrap();
        let made = write(&root.join("system"), &folder, IMAGE, TIME).unwrap();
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
        let why = write(&root.join("system"), &root.join("secure-boot"), IMAGE, TIME)
            .unwrap_err()
            .to_string();
        assert!(why.contains("KEK certificate of 2023"), "{why}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_revocation_list_that_is_not_a_signed_write_is_refused() {
        let root = tree("bad-dbx", true);
        let list = root.join("system/boot/secure-boot/microsoft/dbx-x64.auth");
        std::fs::write(&list, b"short").unwrap();
        let why = write(&root.join("system"), &root.join("secure-boot"), IMAGE, TIME)
            .unwrap_err()
            .to_string();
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

    #[test]
    fn the_checksums_and_text_encoding_match_their_published_test_values() {
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        let long: Vec<u8> = (0..70_000u32).map(|n| (n % 251) as u8).collect();
        assert_eq!(inflate_stored(&zlib_stored(&long)), long);
        assert_eq!(inflate_stored(&zlib_stored(b"")), b"");
    }
}
