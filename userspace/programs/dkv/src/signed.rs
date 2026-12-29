// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signing a bundle and checking one (ADR 0222), as a folder or a `.dkv`
//! file.
//!
//! A signed bundle has `files.sha256`, the SHA-256 of each of its other
//! files, and `signature`, minisign's signature of that list, whose first
//! line names the key that made it. Checking one reads the signature, the
//! list and the manifest, and then every file against the list: nothing
//! more, nothing less, and each byte as the list says. The key is the one
//! the signature names: whether to trust it is the installer's question.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

use manifest::bundle::{self, Manifest};

use crate::minisign::{PublicKey, SecretKey, Signature};
use crate::sums::{self, Entry, Hasher, LIST, SIGNATURE};
use crate::zip::{self, Archive, Source};
use crate::{MANIFEST, fonts, portable, sbom, size};

/// The prefix of the signature's first line, before the key that made it.
pub const SIGNED_BY: &str = "signed by key ";
/// The biggest manifest a bundle carries.
pub const MANIFEST_MAX: u64 = 1 << 20;
/// The biggest list: a million files' lines.
pub const LIST_MAX: u64 = 128 << 20;
/// The biggest signature file.
pub const SIGNATURE_MAX: u64 = 16 << 10;

/// What checking a bundle found: it is signed by `key`, and is `manifest`'s.
#[derive(Debug)]
pub struct Checked {
    /// The key the signature proves made it.
    pub key: PublicKey,
    /// The signature's trusted comment.
    pub trusted: String,
    /// Its manifest, read and checked.
    pub manifest: Manifest,
    /// How many files its list holds: all but the list and the signature.
    pub files: usize,
    /// The bytes they take.
    pub bytes: u64,
}

/// The trusted comment a bundle's signature carries: minisign's, and the
/// bundle's ID and version.
pub fn trusted_comment(manifest: &Manifest, timestamp: i64) -> String {
    format!(
        "timestamp:{timestamp}\tfile:{LIST}\thashed\tbundle:{} {}",
        manifest.id.0, manifest.version.0
    )
}

impl Checked {
    /// When it was signed, as its trusted comment says.
    pub fn signed_at(&self) -> Option<i64> {
        self.trusted.split('\t').find_map(|field| field.strip_prefix("timestamp:")?.parse().ok())
    }
}

/// Reads a manifest the list names, checking its hash.
pub fn manifest_of(bytes: &[u8], listed: &[Entry]) -> Result<Manifest, String> {
    let entry = listed
        .iter()
        .find(|e| e.path == MANIFEST)
        .ok_or_else(|| format!("its signed list has no {MANIFEST}"))?;
    if sums::sha256(bytes) != entry.sha256 {
        return Err(format!("{MANIFEST}: changed since it was signed"));
    }
    parse_manifest(bytes)
}

/// Reads a manifest, saying what is wrong with it as `bundle check` does.
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest, String> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| format!("{MANIFEST}: it is not UTF-8 text"))?;
    bundle::from_json(text).map_err(|errors| {
        let shown: Vec<String> = errors
            .iter()
            .take(3)
            .map(|e| match e.line {
                Some(line) => format!("{MANIFEST}:{line}: {}", e.message),
                None => format!("{MANIFEST}: {}", e.message),
            })
            .collect();
        shown.join("; ")
    })
}

/// Checks the skills the manifest lists against the bundle's own files:
/// each has the SHA-256 that `listed` has for it and the size `size` gives.
/// An AI client is told of a skill by the manifest, and served its files.
///
/// # Errors
///
/// For the first skill file that is not there, or is another.
pub fn check_skills(
    manifest: &Manifest,
    listed: &[Entry],
    size: impl Fn(&str) -> Option<u64>,
) -> Result<(), String> {
    let skills = manifest.actions.iter().flat_map(|actions| &actions.skills);
    for (path, file) in skills.flat_map(|s| s.files.iter().map(|file| (s.path_of(file), file))) {
        let entry = listed
            .iter()
            .find(|entry| entry.path == path)
            .ok_or_else(|| format!("{path}: {MANIFEST} lists it, and it is not there"))?;
        if sums::hex(&entry.sha256) != file.sha256.0 || size(&path) != Some(file.size) {
            return Err(format!(
                "{path}: it is not the file {MANIFEST} lists, by its SHA-256 or its size"
            ));
        }
    }
    Ok(())
}

/// The key a signature names on its first line, and the signature.
pub fn read_signature(bytes: &[u8]) -> Result<(PublicKey, Signature), String> {
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{SIGNATURE}: not text"))?;
    let signature = Signature::read(text).map_err(|why| format!("{SIGNATURE}: {why}"))?;
    let key = signature
        .untrusted
        .strip_prefix(SIGNED_BY)
        .ok_or_else(|| format!("{SIGNATURE}: it does not name its key"))
        .and_then(|key| PublicKey::decode(key).map_err(|why| format!("{SIGNATURE}: {why}")))?;
    Ok((key, signature))
}

/// Checks the signature of `list` and reads the list.
pub fn check_list(
    list: &[u8],
    signature: &[u8],
) -> Result<(PublicKey, String, Vec<Entry>), String> {
    let (key, signature) = read_signature(signature)?;
    let trusted = key.verify(list, &signature).map_err(|why| format!("{SIGNATURE}: {why}"))?;
    let text = std::str::from_utf8(list).map_err(|_| format!("{LIST}: not text"))?;
    let entries = sums::read(text)?;
    Ok((key, trusted, entries))
}

/// The files of a bundle's folder, by path, with their sizes: regular
/// files only, and none a bundle may not hold.
pub fn folder_files(folder: &Path) -> Result<Vec<(String, u64, bool)>, String> {
    let mut files = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(prefix) = pending.pop() {
        let dir = folder.join(&prefix);
        let entries = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| format!("{}: a name that is not UTF-8", entry.path().display()))?;
            let path =
                if prefix.is_empty() { name.to_string() } else { format!("{prefix}/{name}") };
            sums::check_path(&path)?;
            let meta = fs::symlink_metadata(entry.path())
                .map_err(|e| format!("{}: {e}", entry.path().display()))?;
            let kind = meta.file_type();
            if kind.is_symlink() {
                return Err(format!("{path}: a symbolic link, which a bundle may not hold"));
            } else if kind.is_dir() {
                pending.push(path);
            } else if !kind.is_file() {
                return Err(format!(
                    "{path}: a device file, pipe or socket, which a bundle may not hold"
                ));
            } else if portable::has_set_id(&meta) {
                return Err(format!(
                    "{path}: it has set-ID bits, which a bundle's files may not have"
                ));
            } else {
                let runs =
                    portable::runs(&meta, &entry.path()).map_err(|e| format!("{path}: {e}"))?;
                files.push((path, meta.len(), runs));
            }
        }
    }
    files.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    Ok(files)
}

/// The SHA-256 of a file, read a piece at a time.
fn hash_file(path: &Path) -> Result<[u8; 32], String> {
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Hasher::default();
    let mut buffer = vec![0u8; 64 << 10];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(hasher.finish()),
            Ok(n) => hasher.update(&buffer[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
}

/// Signs the bundle in `folder` with `key`: writes its SBOM if it has none
/// (made at `created`), the index of the fonts it brings, its list and its
/// signature. Returns its manifest and how many files the list holds.
pub fn sign_folder(
    folder: &Path,
    key: &SecretKey,
    timestamp: i64,
    created: &str,
) -> Result<(Manifest, usize), String> {
    let text = fs::read(folder.join(MANIFEST))
        .map_err(|e| format!("{}: {e}", folder.join(MANIFEST).display()))?;
    let manifest = parse_manifest(&text)?;
    let sbom_path = folder.join(sbom::SBOM);
    match fs::read_to_string(&sbom_path) {
        Ok(text) if text.len() as u64 > sbom::SBOM_MAX => {
            return Err(format!("{}: bigger than an SBOM may be, 16 MiB", sbom::SBOM));
        }
        Ok(text) => sbom::check(&text)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::write(&sbom_path, sbom::write(&manifest, created))
                .map_err(|e| format!("{}: {e}", sbom_path.display()))?;
        }
        Err(e) => return Err(format!("{}: {e}", sbom_path.display())),
    }
    if let Some(into) = manifest.fonts() {
        let files = folder_files(folder)?;
        let read = |path: &str| fs::read(folder.join(path)).map_err(|e| e.to_string());
        let index = fonts::index_of(&manifest, &files, &read).map_err(|flaws| {
            let shown: Vec<String> = flaws.iter().take(3).map(ToString::to_string).collect();
            shown.join("; ")
        })?;
        let path = folder.join(into).join(fonts::INDEX);
        fs::write(&path, index.unwrap_or_default())
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let mut entries = Vec::new();
    let files = folder_files(folder)?;
    for (path, _, _) in &files {
        if path == LIST || path == SIGNATURE {
            continue;
        }
        entries.push(Entry { sha256: hash_file(&folder.join(path))?, path: path.clone() });
    }
    check_skills(&manifest, &entries, |path| size_in(&files, path))?;
    if entries.len() > zip::ENTRIES_MAX - 2 {
        return Err(format!("more files than a bundle holds: {}", zip::ENTRIES_MAX - 2));
    }
    let list = sums::write(&mut entries);
    let signature = key.sign(
        list.as_bytes(),
        &format!("{SIGNED_BY}{}", key.public().encoded()),
        &trusted_comment(&manifest, timestamp),
    );
    for (name, text) in [(LIST, list.as_str()), (SIGNATURE, &signature.file())] {
        let path = folder.join(name);
        fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok((manifest, entries.len()))
}

/// Checks the bundle in `folder`: its signature, its list against its
/// files, and its manifest. Of the fonts it brings it opens none: that they
/// are what their index says is checked as the bundle is packed and as it is
/// unpacked.
pub fn check_folder(folder: &Path) -> Result<Checked, String> {
    let read = |name: &str, max: u64| -> Result<Vec<u8>, String> {
        let path = folder.join(name);
        let meta = fs::symlink_metadata(&path).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound if name == SIGNATURE => {
                "it is not signed: sign it with `bundle sign`".to_string()
            }
            _ => format!("{}: {e}", path.display()),
        })?;
        if !meta.is_file() || meta.len() > max {
            return Err(format!("{name}: not a file of at most {max} bytes"));
        }
        fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let signature = read(SIGNATURE, SIGNATURE_MAX)?;
    let list = read(LIST, LIST_MAX)?;
    let (key, trusted, listed) = check_list(&list, &signature)?;
    let manifest = manifest_of(&read(MANIFEST, MANIFEST_MAX)?, &listed)?;
    let files = folder_files(folder)?;
    let mut bytes = 0;
    let mut unlisted = Vec::new();
    let mut wanted: BTreeSet<&str> = listed.iter().map(|e| e.path.as_str()).collect();
    for (path, size, _) in &files {
        bytes += size;
        if path == LIST || path == SIGNATURE {
            continue;
        }
        if !wanted.remove(path.as_str()) {
            unlisted.push(path.as_str());
        }
    }
    if let Some(path) = unlisted.first() {
        return Err(format!("{path}: not in its signed list: it was added after signing"));
    }
    if let Some(path) = wanted.first() {
        return Err(format!("{path}: in its signed list, but not there"));
    }
    for entry in &listed {
        if hash_file(&folder.join(&entry.path))? != entry.sha256 {
            return Err(format!("{}: changed since it was signed", entry.path));
        }
    }
    check_skills(&manifest, &listed, |path| size_in(&files, path))?;
    fonts::Check::new(&manifest, files.iter().map(|(path, size, runs)| (&**path, *size, *runs)))?;
    Ok(Checked { key, trusted, manifest, files: listed.len(), bytes })
}

/// The size of the file `path` of `files`, what [`folder_files`] gave.
fn size_in(files: &[(String, u64, bool)], path: &str) -> Option<u64> {
    files.iter().find(|(name, _, _)| name == path).map(|(_, size, _)| *size)
}

/// What takes a file's bytes as they come.
pub type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> Result<(), String>;
/// What hands a file's bytes to a sink.
pub type Fill<'a> = &'a mut dyn FnMut(Sink<'_>) -> Result<(), String>;

/// Where unpacked files go: a folder, through whatever reaches it.
pub trait Target {
    /// Makes a folder; its parent is there.
    fn make_folder(&mut self, path: &str) -> Result<(), String>;
    /// Makes a file, which must not be there, and writes it as `fill`
    /// hands it bytes.
    fn write_file(&mut self, path: &str, executable: bool, fill: Fill<'_>) -> Result<(), String>;
    /// The bytes its filesystem has free, if it says. One that lets go of
    /// what was removed only later does so first where `wanted` do not fit.
    fn free(&self, wanted: u64) -> Option<u64>;
}

/// A folder this program reaches by path, as tests, the build machine and
/// `dukovo` do. bundled, which installs what others made, reaches its folder
/// by capability alone.
pub struct FolderTarget<'a>(pub &'a Path);

impl Target for FolderTarget<'_> {
    fn make_folder(&mut self, path: &str) -> Result<(), String> {
        #[cfg(windows)]
        portable::check_below(self.0, path)?;
        fs::create_dir(self.0.join(path)).map_err(|e| format!("{path}: {e}"))
    }

    fn write_file(&mut self, path: &str, executable: bool, fill: Fill<'_>) -> Result<(), String> {
        #[cfg(windows)]
        portable::check_below(self.0, path)?;
        let mut file = portable::create_new(&self.0.join(path), executable)
            .map_err(|e| format!("{path}: {e}"))?;
        fill(&mut |bytes| file.write_all(bytes).map_err(|e| format!("{path}: {e}")))
    }

    fn free(&self, _wanted: u64) -> Option<u64> {
        None
    }
}

/// Checks a `.dkv` archive without unpacking it to a folder: the zip, the
/// signature, the list against the archive's files, the manifest, and
/// every file's bytes against the list.
pub fn check_archive<S: Source + ?Sized>(source: &S) -> Result<Checked, String> {
    unpack(source, None)
}

/// Checks a `.dkv` archive and unpacks it into `target`, which is empty.
/// A program the manifest names is executable, and so is a file the
/// archive marks so; nothing else is. Fails at the first problem, leaving
/// what it unpacked so far for the caller to remove.
pub fn unpack<S: Source + ?Sized>(
    source: &S,
    mut target: Option<&mut dyn Target>,
) -> Result<Checked, String> {
    let archive = Archive::read(source)?;
    let small = |name: &str, max: u64, missing: &str| -> Result<Vec<u8>, String> {
        let entry = archive.file(name).ok_or_else(|| missing.to_string())?;
        archive.read_small(entry, max)
    };
    let signature = small(SIGNATURE, SIGNATURE_MAX, NO_SIGNATURE)?;
    let list = small(LIST, LIST_MAX, &format!("it has no {LIST}, the list its signature signs"))?;
    let (key, trusted, listed) = check_list(&list, &signature)?;
    let manifest =
        manifest_of(&small(MANIFEST, MANIFEST_MAX, &format!("it has no {MANIFEST}"))?, &listed)?;
    // The archive holds the list's files, and only those, with the list and
    // the signature; its folders need not be named.
    let mut wanted: BTreeSet<&str> = listed.iter().map(|e| e.path.as_str()).collect();
    for entry in archive.entries.iter().filter(|e| !e.folder) {
        if entry.path != LIST && entry.path != SIGNATURE && !wanted.remove(entry.path.as_str()) {
            return Err(format!(
                "{}: not in its signed list: it was added after signing",
                entry.path
            ));
        }
    }
    if let Some(path) = wanted.first() {
        return Err(format!("{path}: in its signed list, but not in the archive"));
    }
    check_skills(&manifest, &listed, |path| archive.file(path).map(|entry| entry.size))?;
    let held = archive.entries.iter().filter(|e| !e.folder);
    let mut fonts = fonts::Check::new(&manifest, held.map(|e| (&*e.path, e.size, e.executable)))?;
    let bytes: u64 = archive.entries.iter().map(|e| e.size).sum();
    if let Some(free) = target.as_ref().and_then(|t| t.free(bytes))
        && bytes > free
    {
        let [bytes, free] = [bytes, free].map(size);
        return Err(format!("it needs {bytes}, and the disk has {free} free"));
    }
    let programs: BTreeSet<&str> = manifest
        .programs
        .iter()
        .flat_map(|(_, program)| program.path.iter().map(|(_, path)| path.0.as_str()))
        .collect();
    let mut folders: BTreeSet<String> = BTreeSet::new();
    let mut files = 0;
    for listed in &listed {
        let Some(entry) = archive.file(&listed.path) else { continue };
        let mut hasher = Hasher::default();
        let mut whole = fonts.wants(&listed.path).then(Vec::new);
        let mut read = |chunk: &[u8]| {
            hasher.update(chunk);
            if let Some(whole) = &mut whole {
                whole.extend_from_slice(chunk);
            }
        };
        match target.as_deref_mut() {
            Some(target) => {
                let mut parent = String::new();
                for part in
                    listed.path.split('/').rev().skip(1).collect::<Vec<_>>().into_iter().rev()
                {
                    if !parent.is_empty() {
                        parent.push('/');
                    }
                    parent.push_str(part);
                    if folders.insert(parent.clone()) {
                        target.make_folder(&parent)?;
                    }
                }
                let executable = entry.executable || programs.contains(listed.path.as_str());
                target.write_file(&listed.path, executable, &mut |write| {
                    archive.unpack(entry, &mut |chunk| {
                        read(chunk);
                        write(chunk)
                    })
                })?;
            }
            None => archive.unpack(entry, &mut |chunk| {
                read(chunk);
                Ok(())
            })?,
        }
        if hasher.finish() != listed.sha256 {
            return Err(format!("{}: changed since it was signed", listed.path));
        }
        if let Some(whole) = whole {
            fonts.take(&listed.path, whole)?;
        }
        files += 1;
    }
    fonts.finish()?;
    if let Some(target) = target {
        for (name, bytes) in [(LIST, &list), (SIGNATURE, &signature)] {
            target.write_file(name, false, &mut |write| write(bytes))?;
        }
    }
    Ok(Checked { key, trusted, manifest, files, bytes })
}

/// Why a `.dkv` archive with no signature at all is refused: the one
/// refusal `bundle install --unsigned` overrides (ADR 0391).
pub const NO_SIGNATURE: &str = "it is not signed: it has no signature";

/// Signs a `.dkv` archive that carries no signature and no list, as `bundle
/// install --unsigned` does (ADR 0391): reads its manifest and every file,
/// adds an SBOM if it has none (made at `created`), and writes to `out` the
/// archive signed with `key`, laid out as [`pack`] lays one out, a file at
/// a time. An archive that carries either is refused: what this signs must
/// be what nobody signed, never what someone signed and another changed.
pub fn sign_archive<S: Source + Sync + ?Sized>(
    source: &S,
    key: &SecretKey,
    timestamp: i64,
    created: &str,
    out: impl Write,
) -> Result<Checked, String> {
    let archive = Archive::read(source)?;
    if archive.file(SIGNATURE).is_some() || archive.file(LIST).is_some() {
        return Err(format!(
            "it carries a {SIGNATURE} or a {LIST}: only a bundle with neither is signed here"
        ));
    }
    let manifest_entry = archive.file(MANIFEST).ok_or_else(|| format!("it has no {MANIFEST}"))?;
    let manifest_bytes = archive.read_small(manifest_entry, MANIFEST_MAX)?;
    let manifest = parse_manifest(&manifest_bytes)?;
    let sbom_text = match archive.file(sbom::SBOM) {
        Some(entry) => {
            let bytes = archive.read_small(entry, sbom::SBOM_MAX)?;
            let text =
                std::str::from_utf8(&bytes).map_err(|_| format!("{}: not text", sbom::SBOM))?;
            sbom::check(text)?;
            None
        }
        None => Some(sbom::write(&manifest, created)),
    };
    let files: Vec<&zip::Entry> = archive.entries.iter().filter(|e| !e.folder).collect();
    if files.len() + usize::from(sbom_text.is_some()) > zip::ENTRIES_MAX - 2 {
        return Err(format!("more files than a bundle holds: {}", zip::ENTRIES_MAX - 2));
    }
    let read = |entry: &zip::Entry| -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        archive.unpack(entry, &mut |chunk| {
            bytes.extend_from_slice(chunk);
            Ok(())
        })?;
        Ok(bytes)
    };
    let mut listed = Vec::with_capacity(files.len() + 1);
    let mut bytes = 0;
    for entry in &files {
        sums::check_path(&entry.path)?;
        let mut hasher = Hasher::default();
        archive.unpack(entry, &mut |chunk| {
            hasher.update(chunk);
            Ok(())
        })?;
        bytes += entry.size;
        listed.push(Entry { path: entry.path.clone(), sha256: hasher.finish() });
    }
    check_skills(&manifest, &listed, |path| archive.file(path).map(|entry| entry.size))?;
    if let Some(text) = &sbom_text {
        bytes += text.len() as u64;
        listed.push(Entry { path: sbom::SBOM.into(), sha256: sums::sha256(text.as_bytes()) });
    }
    let list = sums::write(&mut listed);
    let trusted = trusted_comment(&manifest, timestamp);
    let signature = key
        .sign(list.as_bytes(), &format!("{SIGNED_BY}{}", key.public().encoded()), &trusted)
        .file();
    let programs: BTreeSet<&str> = manifest
        .programs
        .iter()
        .flat_map(|(_, program)| program.path.iter().map(|(_, path)| path.0.as_str()))
        .collect();
    let mut writer = zip::Writer::new(out);
    let first = [
        (MANIFEST, &manifest_bytes[..]),
        (SIGNATURE, signature.as_bytes()),
        (LIST, list.as_bytes()),
    ];
    for (path, data) in first {
        writer.add(&zip::Input { path, executable: false, data }).map_err(|e| e.to_string())?;
    }
    for listed in listed.iter().filter(|e| e.path != MANIFEST) {
        let (data, executable) = match archive.file(&listed.path) {
            Some(entry) if entry.size > zip::LARGE => {
                let executable = entry.executable || programs.contains(listed.path.as_str());
                streamed(&mut writer, &archive, entry, executable, listed)?;
                continue;
            }
            Some(entry) => {
                let data = read(entry)?;
                // As it was hashed: the archive is read twice.
                if sums::sha256(&data) != listed.sha256 {
                    return Err(format!("{}: changed while it was signed", listed.path));
                }
                (data, entry.executable || programs.contains(listed.path.as_str()))
            }
            None => (sbom_text.as_deref().unwrap_or_default().as_bytes().to_vec(), false),
        };
        writer
            .add(&zip::Input { path: &listed.path, executable, data: &data })
            .map_err(|e| e.to_string())?;
    }
    writer.finish().map_err(|e| e.to_string())?;
    Ok(Checked { key: key.public(), trusted, manifest, files: listed.len(), bytes })
}

/// Adds a file of the archive that `listed` names, too big to hold, to
/// `writer`: unpacked twice, the second time hashing, so that bytes that
/// are not the list's fail as they do for a file held whole.
fn streamed<S: Source + Sync + ?Sized, W: Write>(
    writer: &mut zip::Writer<W>,
    archive: &Archive<'_, S>,
    entry: &zip::Entry,
    executable: bool,
    listed: &Entry,
) -> Result<(), String> {
    let calls = AtomicU8::new(0);
    let contents = |give: &mut dyn FnMut(&[u8]) -> io::Result<()>| -> io::Result<()> {
        let hashing = calls.fetch_add(1, Ordering::Relaxed) > 0;
        let mut hasher = Hasher::default();
        archive
            .unpack(entry, &mut |chunk| {
                if hashing {
                    hasher.update(chunk);
                }
                give(chunk).map_err(|e| e.to_string())
            })
            .map_err(io::Error::other)?;
        if hashing && hasher.finish() != listed.sha256 {
            return Err(io::Error::other(format!("{}: changed while it was signed", listed.path)));
        }
        Ok(())
    };
    writer.add_streamed(&listed.path, executable, entry.size, &contents).map_err(|e| e.to_string())
}

/// Hands the bytes of the file at `path` to `give`, in pieces, from its
/// start.
fn read_pieces(path: &Path, give: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0u8; 64 << 10];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => give(&buffer[..n])?,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// Packs the signed bundle in `folder` into a `.dkv` archive written to
/// `out`, its files deflated: the manifest, the signature and the list
/// first, then the rest in the list's order. Checks the folder first.
pub fn pack(folder: &Path, out: impl Write) -> Result<Checked, String> {
    pack_with(folder, out, zip::Method::Deflate)
}

/// [`pack`], packing its files with `method`. A file of more than
/// [`zip::LARGE`] bytes is read twice from the folder, not held.
pub fn pack_with(folder: &Path, out: impl Write, method: zip::Method) -> Result<Checked, String> {
    pack_files(folder, out, method, false)
}

/// [`pack`], marking a file as one that runs by what it holds
/// ([`portable::runs_by_content`]) and never by its mode, so that every
/// computer packs the same bytes from the same files.
pub fn pack_by_content(folder: &Path, out: impl Write) -> Result<Checked, String> {
    pack_files(folder, out, zip::Method::Deflate, true)
}

fn pack_files(
    folder: &Path,
    out: impl Write,
    method: zip::Method,
    by_content: bool,
) -> Result<Checked, String> {
    let checked = check_folder(folder)?;
    let list = fs::read_to_string(folder.join(LIST)).map_err(|e| format!("{LIST}: {e}"))?;
    let listed = sums::read(&list)?;
    let files = folder_files(folder)?;
    let mut writer = zip::Writer::with_method(out, method);
    let mut order = vec![MANIFEST.to_string(), SIGNATURE.into(), LIST.into()];
    order.extend(listed.into_iter().map(|e| e.path).filter(|p| p != MANIFEST));
    for path in &order {
        let file = files.iter().find(|(p, _, _)| p == path);
        let full = folder.join(path);
        let executable = if by_content {
            portable::runs_by_content(&full).map_err(|e| format!("{path}: {e}"))?
        } else {
            file.is_some_and(|(_, _, x)| *x)
        };
        match file {
            Some((_, size, _)) if *size > zip::LARGE => {
                let contents =
                    |give: &mut dyn FnMut(&[u8]) -> io::Result<()>| read_pieces(&full, give);
                writer
                    .add_streamed(path, executable, *size, &contents)
                    .map_err(|e| format!("{path}: {e}"))?;
            }
            _ => {
                let data = fs::read(&full).map_err(|e| format!("{path}: {e}"))?;
                writer
                    .add(&zip::Input { path, executable, data: &data })
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    writer.finish().map_err(|e| e.to_string())?;
    Ok(checked)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn key(seed: u8) -> SecretKey {
        let mut random = [seed; 40];
        random[0] = seed.wrapping_add(1);
        SecretKey::generate(&random).unwrap()
    }

    /// A bundle's folder in a new temporary folder, with one program.
    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("bundle-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("hello/bin")).unwrap();
        let manifest = bundle::template("org.example.hello", "Hello", "Example", "MIT");
        fs::write(dir.join("hello/manifest.json"), manifest).unwrap();
        fs::write(dir.join("hello/bin/hello"), b"#!/bin/sh\necho hello\n").unwrap();
        fs::set_permissions(dir.join("hello/bin/hello"), fs::Permissions::from_mode(0o755))
            .unwrap();
        fs::create_dir_all(dir.join("hello/share/doc")).unwrap();
        fs::write(dir.join("hello/share/doc/README"), "Hello.\n".repeat(100)).unwrap();
        dir
    }

    #[test]
    fn packing_by_content_marks_programs_whatever_their_modes_say() {
        let dir = folder("content");
        let bundle = dir.join("hello");
        let readme = bundle.join("share/doc/README");
        fs::set_permissions(&readme, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(bundle.join("bin/hello"), fs::Permissions::from_mode(0o644)).unwrap();
        sign_folder(&bundle, &key(1), 0, "1970-01-01T00:00:00Z").unwrap();
        let mut bytes = Vec::new();
        pack_by_content(&bundle, &mut bytes).unwrap();
        let archive = Archive::read(&bytes[..]).unwrap();
        assert!(archive.file("bin/hello").unwrap().executable, "a script");
        assert!(!archive.file("share/doc/README").unwrap().executable, "text");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A disk whose removed files leave `0` bytes free, or `1` once it was
    /// asked for more than that.
    struct Disk(u64, u64, Vec<String>);

    impl Target for Disk {
        fn make_folder(&mut self, _path: &str) -> Result<(), String> {
            Ok(())
        }

        fn write_file(&mut self, path: &str, _is_run: bool, _fill: Fill<'_>) -> Result<(), String> {
            self.2.push(path.to_owned());
            Err("stops here".into())
        }

        fn free(&self, wanted: u64) -> Option<u64> {
            Some(if wanted > self.0 { self.1 } else { self.0 })
        }
    }

    #[test]
    fn a_bundle_that_the_disk_has_no_room_for_is_refused_before_a_file_is_made() {
        let dir = folder("room");
        let bundle = dir.join("hello");
        sign_folder(&bundle, &key(1), 0, "1970-01-01T00:00:00Z").unwrap();
        let mut bytes = Vec::new();
        pack(&bundle, &mut bytes).unwrap();
        let _ = fs::remove_dir_all(&dir);
        let mut full = Disk(9, 10, Vec::new());
        let why = unpack(&bytes[..], Some(&mut full)).unwrap_err();
        assert!(why.starts_with("it needs ") && why.ends_with(", and the disk has 10 bytes free"));
        assert_eq!(full.2, [""; 0]);
        // What was removed counts once the disk gave its room back.
        let mut has_room = Disk(9, 1 << 20, Vec::new());
        assert_eq!(unpack(&bytes[..], Some(&mut has_room)).unwrap_err(), "stops here");
        assert_eq!(has_room.2.len(), 1);
    }

    #[test]
    fn a_signed_folder_checks_and_packs_to_an_archive_that_checks() {
        let dir = folder("pack");
        let bundle = dir.join("hello");
        let key = key(1);
        assert!(check_folder(&bundle).unwrap_err().contains("not signed"));
        let (manifest, files) =
            sign_folder(&bundle, &key, 1_761_912_000, "2026-10-31T12:00:00Z").unwrap();
        assert_eq!(manifest.id.0, "org.example.hello");
        // The manifest, the program, the README and the SBOM it wrote.
        assert_eq!(files, 4);
        assert!(fs::read_to_string(bundle.join(sbom::SBOM)).unwrap().starts_with("SPDXVersion"));
        let checked = check_folder(&bundle).unwrap();
        assert_eq!(checked.key, key.public());
        assert!(checked.trusted.ends_with("\tbundle:org.example.hello 0.1.0"));
        assert_eq!(checked.signed_at(), Some(1_761_912_000));
        let mut bytes = Vec::new();
        pack(&bundle, &mut bytes).unwrap();
        let checked = check_archive(&bytes[..]).unwrap();
        assert_eq!(checked.key, key.public());
        assert_eq!(checked.files, 4);
        // Unpacked, it is the folder again, and checks as one.
        let out = dir.join("out");
        fs::create_dir(&out).unwrap();
        unpack(&bytes[..], Some(&mut FolderTarget(&out))).unwrap();
        check_folder(&out).unwrap();
        let mode = fs::metadata(out.join("bin/hello")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        let mode = fs::metadata(out.join("share/doc/README")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o644);
        // The archive is the same each time.
        let mut again = Vec::new();
        pack(&bundle, &mut again).unwrap();
        assert_eq!(again, bytes);
        // minisign reads the signature, as `minisign -Vm files.sha256 -x
        // signature -P KEY` would.
        let signature = fs::read_to_string(bundle.join(SIGNATURE)).unwrap();
        assert!(signature.starts_with(&format!("untrusted comment: {SIGNED_BY}RW")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_changed_bundle_does_not_check() {
        let dir = folder("changed");
        let bundle = dir.join("hello");
        sign_folder(&bundle, &key(2), 0, "2026-10-31T12:00:00Z").unwrap();
        fs::write(bundle.join("share/doc/README"), "Changed.\n").unwrap();
        assert!(check_folder(&bundle).unwrap_err().contains("changed since it was signed"));
        sign_folder(&bundle, &key(2), 0, "2026-10-31T12:00:00Z").unwrap();
        fs::write(bundle.join("extra"), "x").unwrap();
        assert!(check_folder(&bundle).unwrap_err().contains("added after signing"));
        fs::remove_file(bundle.join("extra")).unwrap();
        fs::remove_file(bundle.join("share/doc/README")).unwrap();
        assert!(check_folder(&bundle).unwrap_err().contains("not there"));
        sign_folder(&bundle, &key(2), 0, "2026-10-31T12:00:00Z").unwrap();
        // A signature by another key over the same list is that key's.
        let list = fs::read(bundle.join(LIST)).unwrap();
        let other = key(3);
        let forged = key(2).sign(&list, &format!("{SIGNED_BY}{}", other.public().encoded()), "x");
        fs::write(bundle.join(SIGNATURE), forged.file()).unwrap();
        assert!(check_folder(&bundle).unwrap_err().contains("signed by key"));
        std::os::unix::fs::symlink("/etc/passwd", bundle.join("link")).unwrap();
        assert!(sign_folder(&bundle, &key(2), 0, "x").unwrap_err().contains("symbolic link"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_skill_is_the_file_the_manifest_lists() {
        let dir = folder("skill");
        let bundle = dir.join("hello");
        let skill = "---\nname: hello-greet\ndescription: Greets.\n---\n";
        fs::create_dir_all(bundle.join("skills/hello-greet")).unwrap();
        fs::write(bundle.join("skills/hello-greet/SKILL.md"), skill).unwrap();
        let list = |sha256: &str, size: usize| {
            let template = bundle::template("org.example.hello", "Hello", "Example", "MIT");
            let mut manifest: serde_json::Value = serde_json::from_str(&template).unwrap();
            manifest["manifest_version"] = 2.into();
            manifest["actions"] = serde_json::json!({"skills": [{
                "name": "hello-greet",
                "description": "Greets.",
                "files": [{"path": "SKILL.md", "sha256": sha256, "size": size}]
            }]});
            fs::write(bundle.join(MANIFEST), manifest.to_string()).unwrap();
        };
        let sha256 = sums::hex(&sums::sha256(skill.as_bytes()));
        let sign = || sign_folder(&bundle, &key(6), 0, "2026-10-31T12:00:00Z").map(|_| ());
        list(&sha256, skill.len());
        sign().unwrap();
        check_folder(&bundle).unwrap();
        let mut bytes = Vec::new();
        pack(&bundle, &mut bytes).unwrap();
        check_archive(&bytes[..]).unwrap();
        for wrong in [("0".repeat(64), skill.len()), (sha256, skill.len() + 1)] {
            list(&wrong.0, wrong.1);
            assert!(sign().unwrap_err().contains("is not the file manifest.json lists"));
            for name in [LIST, SIGNATURE] {
                let _ = fs::remove_file(bundle.join(name));
            }
            let archive = unsigned(&bundle);
            let said = sign_archive(&archive[..], &key(6), 7, "x", Vec::new()).unwrap_err();
            assert!(said.contains("is not the file manifest.json lists"), "{said}");
        }
        fs::remove_file(bundle.join("skills/hello-greet/SKILL.md")).unwrap();
        assert!(sign().unwrap_err().contains("lists it, and it is not there"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_changed_archive_does_not_check() {
        let dir = folder("archive");
        let bundle = dir.join("hello");
        sign_folder(&bundle, &key(4), 0, "2026-10-31T12:00:00Z").unwrap();
        let mut bytes = Vec::new();
        pack(&bundle, &mut bytes).unwrap();
        // Every byte changed in turn: none checks with other content and
        // none panics.
        let original = check_archive(&bytes[..]).unwrap();
        for i in 0..bytes.len() {
            let mut damaged = bytes.clone();
            damaged[i] ^= 0x20;
            if let Ok(checked) = check_archive(&damaged[..]) {
                assert_eq!(checked.key, original.key, "byte {i}");
                assert_eq!(checked.bytes, original.bytes, "byte {i}");
            }
        }
        // A file added to the archive, unsigned.
        let mut writer = zip::Writer::new(Vec::new());
        let archive = Archive::read(&bytes[..]).unwrap();
        for entry in &archive.entries {
            let data = archive.read_small(entry, u64::MAX).unwrap();
            writer
                .add(&zip::Input { path: &entry.path, executable: entry.executable, data: &data })
                .unwrap();
        }
        writer.add(&zip::Input { path: "bin/extra", executable: true, data: b"x" }).unwrap();
        let added = writer.finish().unwrap();
        assert!(check_archive(&added[..]).unwrap_err().contains("added after signing"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// The `.dkv` archive of the files in `bundle`, as another zip tool
    /// would make it, with neither list nor signature.
    fn unsigned(bundle: &Path) -> Vec<u8> {
        let mut writer = zip::Writer::new(Vec::new());
        for (path, _, executable) in folder_files(bundle).unwrap() {
            let data = fs::read(bundle.join(&path)).unwrap();
            writer.add(&zip::Input { path: &path, executable, data: &data }).unwrap();
        }
        writer.finish().unwrap()
    }

    #[test]
    fn an_archive_with_no_signature_is_signed_only_whole() {
        let dir = folder("unsigned");
        let bundle = dir.join("hello");
        let bytes = unsigned(&bundle);
        assert_eq!(check_archive(&bytes[..]).unwrap_err(), NO_SIGNATURE);
        let mut signed = Vec::new();
        let made =
            sign_archive(&bytes[..], &key(5), 7, "2026-11-04T00:00:00Z", &mut signed).unwrap();
        // Its three files and the SBOM it lacked.
        assert_eq!(made.files, 4);
        let checked = check_archive(&signed[..]).unwrap();
        assert_eq!(checked.key, key(5).public());
        assert_eq!(checked.signed_at(), Some(7));
        assert_eq!(checked.manifest.id.0, "org.example.hello");
        let archive = Archive::read(&signed[..]).unwrap();
        assert!(archive.file("bin/hello").unwrap().executable);
        assert!(archive.file(sbom::SBOM).is_some());
        // One signed already, or with a list left in it, is not signed again.
        let err = sign_archive(&signed[..], &key(5), 7, "x", Vec::new()).unwrap_err();
        assert!(err.contains("only a bundle with neither"), "{err}");
        // Nor one without a good manifest.
        fs::write(bundle.join(MANIFEST), "{}").unwrap();
        let err = sign_archive(&unsigned(&bundle)[..], &key(5), 7, "x", Vec::new()).unwrap_err();
        assert!(err.starts_with(MANIFEST), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }
}
