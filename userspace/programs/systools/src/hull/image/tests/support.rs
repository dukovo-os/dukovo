// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests build with: a store that works in a temporary folder
//! and keeps attributes in a map, tar archives and OCI layouts made in
//! memory, and the folder they live in.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::hull::image::compress::Compression;
use crate::hull::image::digest;
use crate::hull::image::store::Store;

static COUNT: AtomicU32 = AtomicU32::new(0);

/// A folder of its own that goes when the test ends.
pub(super) struct Scratch(pub PathBuf);

impl Scratch {
    pub(super) fn new(name: &str) -> Scratch {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("hull-image-{name}-{}-{count}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct State {
    attributes: HashMap<PathBuf, BTreeMap<String, Vec<u8>>>,
    /// Each time set, in the order they were set.
    times: Vec<(PathBuf, Duration)>,
    read_only: HashSet<PathBuf>,
    open: HashSet<PathBuf>,
    log: Vec<String>,
}

/// Subvolumes as folders and attributes in a map, for the build machine.
/// A read-only snapshot refuses attributes, and a subvolume marked open
/// refuses removal, as Btrfs does.
pub(super) struct Folders {
    btrfs: bool,
    /// Whether it takes the names the kernel keeps for root.
    root: bool,
    state: Mutex<State>,
}

impl Folders {
    pub(super) fn new() -> Folders {
        Folders { btrfs: true, root: false, state: Mutex::default() }
    }

    pub(super) fn not_btrfs() -> Folders {
        Folders { btrfs: false, root: false, state: Mutex::default() }
    }

    /// A store as root has it.
    pub(super) fn of_root() -> Folders {
        Folders { btrfs: true, root: true, state: Mutex::default() }
    }

    pub(super) fn attribute(&self, path: &Path, name: &str) -> Option<String> {
        let state = self.state.lock().unwrap();
        let value = state.attributes.get(path)?.get(name)?;
        Some(String::from_utf8_lossy(value).into_owned())
    }

    /// The modification times set on `path`, in the order they were set.
    pub(super) fn times_set(&self, path: &Path) -> Vec<Duration> {
        let state = self.state.lock().unwrap();
        state.times.iter().filter(|(set, _)| set == path).map(|&(_, time)| time).collect()
    }

    /// Every path a time was set on, in the order they were set.
    pub(super) fn paths_timed(&self) -> Vec<PathBuf> {
        self.state.lock().unwrap().times.iter().map(|(path, _)| path.clone()).collect()
    }

    pub(super) fn attribute_names(&self, path: &Path) -> Vec<String> {
        let state = self.state.lock().unwrap();
        state.attributes.get(path).map_or_default(|map| map.keys().cloned().collect())
    }

    pub(super) fn is_read_only(&self, path: &Path) -> bool {
        self.state.lock().unwrap().read_only.contains(path)
    }

    pub(super) fn hold_open(&self, path: &Path) {
        self.state.lock().unwrap().open.insert(path.to_path_buf());
    }

    pub(super) fn log(&self) -> Vec<String> {
        self.state.lock().unwrap().log.clone()
    }

    pub(super) fn clear_log(&self) {
        self.state.lock().unwrap().log.clear();
    }
}

/// Copies a folder, keeping files that share an inode shared, as a
/// snapshot does.
fn copy_tree(from: &Path, to: &Path, shared: &mut HashMap<u64, PathBuf>) -> io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        return symlink(fs::read_link(from)?, to);
    }
    if meta.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()), shared)?;
        }
        return fs::set_permissions(to, meta.permissions());
    }
    if meta.nlink() > 1 {
        if let Some(first) = shared.get(&meta.ino()) {
            return fs::hard_link(first, to);
        }
        shared.insert(meta.ino(), to.to_path_buf());
    }
    fs::copy(from, to).map(|_| ())
}

impl Store for Folders {
    fn is_btrfs(&self, _dir: &Path) -> io::Result<bool> {
        Ok(self.btrfs)
    }

    fn make_subvolume(&self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)?;
        self.state.lock().unwrap().log.push("make".into());
        Ok(())
    }

    fn snapshot(&self, from: &Path, to: &Path, read_only: bool) -> io::Result<()> {
        copy_tree(from, to, &mut HashMap::new())?;
        let mut state = self.state.lock().unwrap();
        let copies: Vec<_> = state
            .attributes
            .iter()
            .filter_map(|(path, map)| Some((to.join(path.strip_prefix(from).ok()?), map.clone())))
            .collect();
        state.attributes.extend(copies);
        let timed: Vec<_> = state
            .times
            .iter()
            .filter_map(|(path, time)| Some((to.join(path.strip_prefix(from).ok()?), *time)))
            .collect();
        state.times.extend(timed);
        if read_only {
            state.read_only.insert(to.to_path_buf());
        }
        state.log.push(if read_only { "snapshot read-only" } else { "snapshot" }.into());
        Ok(())
    }

    fn remove_subvolume(&self, path: &Path) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.open.contains(path) {
            return Err(io::Error::from_raw_os_error(libc::EBUSY));
        }
        fs::remove_dir_all(path)?;
        state.attributes.retain(|key, _| !key.starts_with(path));
        state.read_only.remove(path);
        state.log.push("remove".into());
        Ok(())
    }

    fn set_attribute(&self, path: &Path, name: &str, value: &[u8]) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if path.ancestors().any(|folder| state.read_only.contains(folder)) {
            return Err(io::Error::from_raw_os_error(libc::EROFS));
        }
        // As the kernel answers a caller without the bypass right.
        if !self.root && (name.starts_with("security.") || name.starts_with("trusted.")) {
            return Err(io::Error::from_raw_os_error(libc::EPERM));
        }
        state.attributes.entry(path.to_path_buf()).or_default().insert(name.into(), value.to_vec());
        Ok(())
    }

    fn set_modified(&self, path: &Path, modified: Duration) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if path.ancestors().any(|folder| state.read_only.contains(folder)) {
            return Err(io::Error::from_raw_os_error(libc::EROFS));
        }
        state.times.push((path.to_path_buf(), modified));
        Ok(())
    }
}

/// One tar entry.
pub(super) struct Entry {
    name: String,
    kind: u8,
    mode: u32,
    uid: u64,
    gid: u64,
    link: String,
    major: u32,
    minor: u32,
    body: Vec<u8>,
    xattrs: Vec<(String, Vec<u8>)>,
    gnu_long: bool,
    modified: u64,
}

impl Entry {
    fn new(name: &str, kind: u8, mode: u32) -> Entry {
        Entry {
            name: name.into(),
            kind,
            mode,
            uid: 0,
            gid: 0,
            link: String::new(),
            major: 0,
            minor: 0,
            body: Vec::new(),
            xattrs: Vec::new(),
            gnu_long: false,
            modified: 0,
        }
    }

    pub(super) fn file(name: &str, mode: u32, body: &str) -> Entry {
        Entry { body: body.as_bytes().to_vec(), ..Entry::new(name, b'0', mode) }
    }

    pub(super) fn dir(name: &str, mode: u32) -> Entry {
        Entry::new(name, b'5', mode)
    }

    pub(super) fn symlink(name: &str, target: &str) -> Entry {
        Entry { link: target.into(), ..Entry::new(name, b'2', 0o777) }
    }

    pub(super) fn hard_link(name: &str, target: &str) -> Entry {
        Entry { link: target.into(), ..Entry::new(name, b'1', 0o644) }
    }

    pub(super) fn device(kind: u8, name: &str, mode: u32, major: u32, minor: u32) -> Entry {
        Entry { major, minor, ..Entry::new(name, kind, mode) }
    }

    pub(super) fn fifo(name: &str, mode: u32) -> Entry {
        Entry::new(name, b'6', mode)
    }

    pub(super) fn owner(mut self, uid: u64, gid: u64) -> Entry {
        self.uid = uid;
        self.gid = gid;
        self
    }

    /// Gives the entry a modification time, in seconds since 1970.
    pub(super) fn modified(mut self, seconds: u64) -> Entry {
        self.modified = seconds;
        self
    }

    /// Writes the name as a GNU long name entry, not a pax record.
    pub(super) fn gnu_long(mut self) -> Entry {
        self.gnu_long = true;
        self
    }

    pub(super) fn xattr(mut self, name: &str, value: &[u8]) -> Entry {
        self.xattrs.push((name.into(), value.to_vec()));
        self
    }
}

fn octal(value: u64, width: usize) -> Vec<u8> {
    format!("{value:0w$o}\0", w = width - 1).into_bytes()
}

/// A header block and the padded body.
fn block(name: &[u8], kind: u8, mode: u32, uid: u64, gid: u64, body: &[u8], link: &str) -> Vec<u8> {
    let mut header = [0u8; 512];
    let name = &name[..name.len().min(100)];
    header[..name.len()].copy_from_slice(name);
    header[100..108].copy_from_slice(&octal(u64::from(mode), 8));
    header[108..116].copy_from_slice(&octal(uid, 8));
    header[116..124].copy_from_slice(&octal(gid, 8));
    header[124..136].copy_from_slice(&octal(body.len() as u64, 12));
    header[136..148].copy_from_slice(&octal(0, 12));
    header[148..156].copy_from_slice(b"        ");
    header[156] = kind;
    header[157..157 + link.len()].copy_from_slice(link.as_bytes());
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let sum: u64 = header.iter().map(|&byte| u64::from(byte)).sum();
    header[148..155].copy_from_slice(&octal(sum, 7));
    header[155] = b' ';
    let mut out = header.to_vec();
    out.extend_from_slice(body);
    out.resize(out.len().next_multiple_of(512), 0);
    out
}

/// A pax record, `LENGTH KEY=VALUE\n`, whose length counts itself.
fn pax_record(key: &str, value: &[u8]) -> Vec<u8> {
    let rest = key.len() + value.len() + 3;
    let mut length = rest;
    while length != rest + length.to_string().len() {
        length = rest + length.to_string().len();
    }
    let mut record = format!("{length} {key}=").into_bytes();
    record.extend_from_slice(value);
    record.push(b'\n');
    record
}

/// The bytes of a tar archive with `entries`.
pub(super) fn tar(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in entries {
        let mut records = Vec::new();
        for (name, value) in &entry.xattrs {
            records.extend(pax_record(&format!("SCHILY.xattr.{name}"), value));
        }
        if entry.name.len() > 100 && entry.gnu_long {
            let mut name = entry.name.clone().into_bytes();
            name.push(0);
            out.extend(block(b"././@LongLink", b'L', 0, 0, 0, &name, ""));
        } else if entry.name.len() > 100 {
            records.extend(pax_record("path", entry.name.as_bytes()));
        }
        if entry.uid >= 1 << 21 {
            records.extend(pax_record("uid", entry.uid.to_string().as_bytes()));
        }
        if !records.is_empty() {
            out.extend(block(b"pax", b'x', 0o644, 0, 0, &records, ""));
        }
        let mut header = block(
            entry.name.as_bytes(),
            entry.kind,
            entry.mode,
            if entry.uid >= 1 << 21 { 0 } else { entry.uid },
            entry.gid,
            &entry.body,
            &entry.link,
        );
        if entry.major != 0 || entry.minor != 0 || entry.modified != 0 {
            header[136..148].copy_from_slice(&octal(entry.modified, 12));
            header[329..337].copy_from_slice(&octal(u64::from(entry.major), 8));
            header[337..345].copy_from_slice(&octal(u64::from(entry.minor), 8));
            header[148..156].copy_from_slice(b"        ");
            let sum: u64 = header[..512].iter().map(|&byte| u64::from(byte)).sum();
            header[148..155].copy_from_slice(&octal(sum, 7));
            header[155] = b' ';
        }
        out.extend(header);
    }
    out.extend([0u8; 1024]);
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

pub(super) fn compressed(tar: &[u8], how: Compression) -> Vec<u8> {
    match how {
        Compression::None => tar.to_vec(),
        Compression::Gzip => {
            let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
            out.extend(miniz_oxide::deflate::compress_to_vec(tar, 6));
            out.extend(crc32(tar).to_le_bytes());
            out.extend((tar.len() as u32).to_le_bytes());
            out
        }
        Compression::Zstd => zstd::encode_all(tar, 3).unwrap(),
    }
}

/// How a layer is written into a layout.
pub(super) struct Packed {
    pub tar: Vec<u8>,
    pub how: Compression,
    pub media_type: &'static str,
    /// A diff id to give in the config in place of the tar's own.
    pub claimed_diff_id: Option<String>,
}

impl Packed {
    pub(super) fn gzip(entries: &[Entry]) -> Packed {
        Packed {
            tar: tar(entries),
            how: Compression::Gzip,
            media_type: "application/vnd.oci.image.layer.v1.tar+gzip",
            claimed_diff_id: None,
        }
    }

    pub(super) fn zstd(entries: &[Entry]) -> Packed {
        Packed {
            tar: tar(entries),
            how: Compression::Zstd,
            media_type: "application/vnd.oci.image.layer.v1.tar+zstd",
            claimed_diff_id: None,
        }
    }

    pub(super) fn plain(entries: &[Entry]) -> Packed {
        Packed {
            tar: tar(entries),
            how: Compression::None,
            media_type: "application/vnd.oci.image.layer.v1.tar",
            claimed_diff_id: None,
        }
    }
}

fn blob(layout: &Path, bytes: &[u8]) -> String {
    let id = digest::of(bytes);
    let hex = id.strip_prefix(digest::PREFIX).unwrap();
    let folder = layout.join("blobs/sha256");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(hex), bytes).unwrap();
    id
}

/// What an image in a layout is for and made of.
pub(super) struct Image<'a> {
    pub tag: Option<&'a str>,
    pub architecture: &'a str,
    pub docker: bool,
    pub layers: &'a [Packed],
}

/// The paths a built layout leaves for the tests to damage.
pub(super) struct Built {
    pub layer_blobs: Vec<PathBuf>,
    pub diff_ids: Vec<String>,
}

/// Writes a layout in `layout` with `images`, each a manifest in the
/// index, and gives what the first one left.
pub(super) fn layout(layout: &Path, images: &[Image<'_>]) -> Built {
    fs::write(layout.join("oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#).unwrap();
    let mut descriptors = Vec::new();
    let mut built = None;
    for image in images {
        let mut layer_json = Vec::new();
        let mut diff_ids = Vec::new();
        let mut blobs = Vec::new();
        for layer in image.layers {
            let packed = compressed(&layer.tar, layer.how);
            let id = blob(layout, &packed);
            blobs.push(layout.join("blobs/sha256").join(id.strip_prefix(digest::PREFIX).unwrap()));
            diff_ids.push(layer.claimed_diff_id.clone().unwrap_or_else(|| digest::of(&layer.tar)));
            let media_type = if image.docker && layer.how == Compression::Gzip {
                "application/vnd.docker.image.rootfs.diff.tar.gzip"
            } else {
                layer.media_type
            };
            layer_json.push(format!(
                r#"{{"mediaType":"{media_type}","digest":"{id}","size":{}}}"#,
                packed.len()
            ));
        }
        let ids: Vec<String> = diff_ids.iter().map(|id| format!("\"{id}\"")).collect();
        let config = format!(
            r#"{{"architecture":"{}","os":"linux","rootfs":{{"type":"layers","diff_ids":[{}]}}}}"#,
            image.architecture,
            ids.join(",")
        );
        let config_id = blob(layout, config.as_bytes());
        let (config_type, manifest_type) = if image.docker {
            (
                "application/vnd.docker.container.image.v1+json",
                "application/vnd.docker.distribution.manifest.v2+json",
            )
        } else {
            (
                "application/vnd.oci.image.config.v1+json",
                "application/vnd.oci.image.manifest.v1+json",
            )
        };
        let manifest = format!(
            r#"{{"schemaVersion":2,"mediaType":"{manifest_type}","config":{{"mediaType":"{config_type}","digest":"{config_id}","size":{}}},"layers":[{}]}}"#,
            config.len(),
            layer_json.join(",")
        );
        let manifest_id = blob(layout, manifest.as_bytes());
        let annotations = image.tag.map_or_default(|tag| {
            format!(r#","annotations":{{"org.opencontainers.image.ref.name":"{tag}"}}"#)
        });
        descriptors.push(format!(
            r#"{{"mediaType":"{manifest_type}","digest":"{manifest_id}","size":{}{annotations}}}"#,
            manifest.len()
        ));
        built.get_or_insert(Built { layer_blobs: blobs, diff_ids });
    }
    let index = format!(r#"{{"schemaVersion":2,"manifests":[{}]}}"#, descriptors.join(","));
    fs::write(layout.join("index.json"), index).unwrap();
    built.unwrap()
}
