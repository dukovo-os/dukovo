// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull image unpack LAYOUT[:TAG] DIR`: reads an OCI image layout and
//! unpacks its layers into Btrfs snapshots (ADR 0637), and the container
//! folders made from them.
//!
//! `DIR/layers/<chain id>` holds one read-only snapshot for each layer,
//! made from the one below it, where the chain id is the hex of
//! `sha256("<parent chain id> <diff id>")` (the diff id itself for the
//! first layer), so that images that share their first layers share
//! their folders. A layer is built in `DIR/layers/<chain id>.partial`
//! and snapshotted read-only to its name when done; one found half built
//! is removed and built again. `DIR/containers/<id>` is a writable
//! snapshot of an image's top layer, which `hull create --bundle` uses as
//! `root.path`.
//!
//! The files keep no owner, group or special mode on disk: the owner,
//! group, mode and type go in `user.containers.override_stat`, as
//! containers/storage writes them, which its patch for Hull (PR 6)
//! reads back. See [`unpack`] for how each rule is met.
//!
//! The parts of [`layout`], [`tar`] and [`unpack`] that read files run on
//! the build machine too; the unit tests unpack small layers into a
//! temporary folder there, with a [`store::Store`] that keeps the
//! attributes in a map. On Dukovo, [`store::Radix`] makes the subvolumes.
//!
//! `hull layer` (the [`layer`] module) makes, fills and removes a single
//! layer at a path of the caller's choosing, with the same unpacking.

pub(crate) mod compress;
mod digest;
pub(crate) mod layer;
mod layout;
mod record;
pub(crate) mod store;
pub(crate) mod tar;
#[cfg(test)]
mod tests;
mod unpack;

use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

use crate::util;
use digest::Hashing;
use layout::Layer;
use store::Store;
use tar::Archive;

/// Why hull stopped.
#[derive(Debug)]
pub(crate) enum Error {
    /// The folder is not on Btrfs.
    NotBtrfs(PathBuf),
    /// A container's folder is open in a running program.
    InUse(PathBuf),
    /// The image, its layout or a layer is wrong.
    Bad(String),
    /// A file or call failed.
    Io { what: String, source: io::Error },
}

impl Error {
    fn io(what: impl fmt::Display, source: io::Error) -> Error {
        Error::Io { what: what.to_string(), source }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotBtrfs(path) => write!(
                out,
                "{}: Hull's layers need a Btrfs folder; your home is on Btrfs by default",
                path.display()
            ),
            Error::InUse(path) => write!(
                out,
                "{}: in use; stop the container that runs from it, then remove it again",
                path.display()
            ),
            Error::Bad(message) => out.write_str(message),
            Error::Io { what, source } => write!(out, "{what}: {}", util::strip_os_error(source)),
        }
    }
}

impl std::error::Error for Error {}

/// What [`unpack`] made.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unpacked {
    /// The chain id of each layer, bottom first, as the folders in
    /// `DIR/layers` are named.
    pub chain: Vec<String>,
}

impl Unpacked {
    /// The top layer's chain id, which [`create_container`] takes.
    pub(crate) fn top(&self) -> &str {
        self.chain.last().map_or("", String::as_str)
    }
}

/// The layout folder and the tag of `LAYOUT[:TAG]`. A colon only starts a
/// tag when no slash follows it, so `./dir:with:colons/x` is a folder.
pub(crate) fn split_spec(spec: &str) -> (&Path, Option<&str>) {
    match spec.rsplit_once(':') {
        Some((layout, tag)) if !tag.contains('/') && !layout.is_empty() && !tag.is_empty() => {
            (Path::new(layout), Some(tag))
        }
        _ => (Path::new(spec), None),
    }
}

/// `hull image unpack`: unpacks the image `spec` names, `LAYOUT[:TAG]`,
/// into the layers of `dir`, which is made if it is not there. Layers
/// already in `dir` are used as they are; a blob is read only for a layer
/// that is made.
///
/// # Errors
///
/// Fails when `dir` is not on Btrfs, the layout or the image is wrong (a
/// digest or size that does not match, a media type hull does not read,
/// another system or processor), or a layer's archive is damaged or holds
/// a path that would leave its folder. A layer being made when that
/// happens is removed. Runs into one folder take their turns.
pub(crate) fn unpack(store: &dyn Store, spec: &str, dir: &Path) -> Result<Unpacked, Error> {
    let (layout, tag) = split_spec(spec);
    let image = layout::read(layout, tag)?;
    if image.layers.is_empty() {
        return Err(Error::Bad(format!("{spec}: the image has no layers")));
    }
    for folder in [dir.join("layers"), dir.join("containers")] {
        fs::create_dir_all(&folder).map_err(|why| Error::io(folder.display(), why))?;
    }
    if !store.is_btrfs(dir).map_err(|why| Error::io(dir.display(), why))? {
        return Err(Error::NotBtrfs(dir.to_path_buf()));
    }
    let _lock = lock_layers(dir)?;
    let mut chain: Vec<String> = Vec::new();
    for layer in &image.layers {
        let id = chain_id(chain.last().map(String::as_str), &layer.diff_id);
        let parent = chain.last().map(|parent| layer_path(dir, parent));
        make_layer(store, dir, &id, parent.as_deref(), layer)?;
        chain.push(id);
    }
    Ok(Unpacked { chain })
}

/// Takes the flock on `DIR/layers` that one run holds for the whole of its
/// unpack, until the file is dropped: a second run would take the layer the
/// first is filling for one an interrupted run left, and remove it.
fn lock_layers(dir: &Path) -> Result<File, Error> {
    let layers = dir.join("layers");
    let failed = |why| Error::io(layers.display(), why);
    let folder = File::open(&layers).map_err(failed)?;
    loop {
        match sysapi::fs::lock(&folder, sysapi::fs::Lock::Exclusive, true) {
            Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
            other => {
                other.map_err(failed)?;
                return Ok(folder);
            }
        }
    }
}

/// The chain id of a layer, without `sha256:`: the diff id's own for the
/// first layer, else the digest of the parent's chain id, a space, and the
/// layer's diff id (image-spec's layer.md, "ChainID").
fn chain_id(parent: Option<&str>, diff_id: &str) -> String {
    let Some(parent) = parent else {
        return diff_id.strip_prefix(digest::PREFIX).unwrap_or(diff_id).to_string();
    };
    let text = format!("{}{parent} {diff_id}", digest::PREFIX);
    digest::of(text.as_bytes()).strip_prefix(digest::PREFIX).unwrap_or_default().to_string()
}

fn layer_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("layers").join(id)
}

/// Makes the read-only snapshot `DIR/layers/<id>` unless it is there.
fn make_layer(
    store: &dyn Store,
    dir: &Path,
    id: &str,
    parent: Option<&Path>,
    layer: &Layer,
) -> Result<(), Error> {
    let done = layer_path(dir, id);
    let partial = dir.join("layers").join(format!("{id}.partial"));
    if partial.symlink_metadata().is_ok() {
        store.remove_subvolume(&partial).map_err(|why| Error::io(partial.display(), why))?;
    }
    if done.symlink_metadata().is_ok() {
        return Ok(());
    }
    layout::verify(layer)?;
    let started = match parent {
        None => store.make_subvolume(&partial),
        Some(parent) => store.snapshot(parent, &partial, false),
    };
    started.map_err(|why| Error::io(partial.display(), why))?;
    let result = fill_layer(store, &partial, layer, parent.is_none()).and_then(|()| {
        store.snapshot(&partial, &done, true).map_err(|why| Error::io(done.display(), why))
    });
    // A partial layer that stays is removed by the next run, so a failure
    // to remove it here adds nothing to the one being reported.
    let removed = store.remove_subvolume(&partial);
    result?;
    removed.map_err(|why| Error::io(partial.display(), why))
}

/// Unpacks the layer's tar into `folder`, and checks its diff id.
fn fill_layer(store: &dyn Store, folder: &Path, layer: &Layer, first: bool) -> Result<(), Error> {
    let blob = File::open(&layer.blob).map_err(|why| Error::io(layer.blob.display(), why))?;
    let plain = compress::reader(BufReader::new(blob), layer.compression)
        .map_err(|why| Error::io(layer.blob.display(), why))?;
    let mut archive = Archive::new(Hashing::new(plain));
    // The size matters to `hull layer apply` only.
    unpack::apply(store, folder, &mut archive, first)?;
    let (found, _) =
        archive.into_inner().finish().map_err(|why| Error::io(layer.blob.display(), why))?;
    if found != layer.diff_id {
        return Err(Error::Bad(format!(
            "{}: its tar's digest is {found}, not the diff id {} the image gives",
            layer.blob.display(),
            layer.diff_id
        )));
    }
    Ok(())
}

fn container_path(dir: &Path, id: &str) -> Result<PathBuf, Error> {
    let plain = !id.is_empty()
        && !id.starts_with('.')
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if !plain {
        return Err(Error::Bad(format!("{id}: not a name for a container")));
    }
    Ok(dir.join("containers").join(id))
}

/// Makes `DIR/containers/ID`, a writable snapshot of the layer `top`
/// (an [`Unpacked::top`]), and gives its path.
///
/// # Errors
///
/// Fails when the layer is not in `dir` or `id` is in use.
pub(crate) fn create_container(
    store: &dyn Store,
    dir: &Path,
    top: &str,
    id: &str,
) -> Result<PathBuf, Error> {
    let path = container_path(dir, id)?;
    let layer = layer_path(dir, top);
    store.snapshot(&layer, &path, false).map_err(|why| Error::io(path.display(), why))?;
    Ok(path)
}

/// `hull image remove`: removes `DIR/containers/ID`.
///
/// # Errors
///
/// Fails with [`Error::InUse`] while a program has the folder open.
pub(crate) fn remove_container(store: &dyn Store, dir: &Path, id: &str) -> Result<(), Error> {
    remove_folder(store, &container_path(dir, id)?)
}

/// Removes the subvolume at `path`, which is [`Error::InUse`] while a
/// program has it open.
pub(crate) fn remove_folder(store: &dyn Store, path: &Path) -> Result<(), Error> {
    store.remove_subvolume(path).map_err(|why| match why.raw_os_error() {
        Some(libc::EBUSY) => Error::InUse(path.to_path_buf()),
        _ => Error::io(path.display(), why),
    })
}
