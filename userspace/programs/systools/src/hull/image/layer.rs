// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull layer`: the three calls containers/storage's driver for Dukovo
//! makes (ADR 0642). A layer there is a subvolume at a path the driver
//! chooses; `create` makes it empty or as a snapshot of its parent's,
//! `apply` unpacks a diff into it with the rules of an image's layers, and
//! `remove` takes it away. The layers stay writable: storage fills one
//! once and Hull's containers snapshot it.

use std::fs;
use std::io::{self, BufReader, Read};
use std::path::Path;

use super::store::Store;
use super::tar::Archive;
use super::{Error, compress, unpack};

/// `hull layer create`: makes the subvolume `dir`, empty, or a writable
/// snapshot of the subvolume `parent`.
///
/// # Errors
///
/// Fails when the folder that holds `dir` is not on Btrfs, `dir` is in
/// use as a name, or `parent` is not a subvolume.
pub(crate) fn create(store: &dyn Store, dir: &Path, parent: Option<&Path>) -> Result<(), Error> {
    let home = match dir.parent() {
        Some(home) if !home.as_os_str().is_empty() => home,
        _ => Path::new("."),
    };
    if !store.is_btrfs(home).map_err(|why| Error::io(home.display(), why))? {
        return Err(Error::NotBtrfs(home.to_path_buf()));
    }
    let made = match parent {
        None => store.make_subvolume(dir),
        Some(parent) => store.snapshot(parent, dir, false),
    };
    made.map_err(|why| Error::io(dir.display(), why))
}

/// `hull layer apply`: unpacks the tar on `input`, plain or compressed,
/// into the layer `dir` and gives the sum of its entries' sizes. A layer
/// with nothing in it is the first of its image: an archive that has no
/// entry for the root folder gives it a record of its own, as
/// [`unpack::apply`] does for the first layer of an image.
///
/// A failure leaves what was unpacked; storage removes a layer whose diff
/// failed.
///
/// # Errors
///
/// Fails on an archive that is damaged or holds a path that would leave
/// `dir`, and on any file operation that fails.
pub(crate) fn apply<R: Read>(store: &dyn Store, dir: &Path, input: R) -> Result<u64, Error> {
    let first = fs::read_dir(dir)
        .and_then(|mut entries| entries.next().transpose())
        .map_err(|why| Error::io(dir.display(), why))?
        .is_none();
    let mut input = BufReader::new(input);
    let diff = |why| Error::io("the layer's diff", why);
    let how = compress::sniff(&mut input).map_err(diff)?;
    let plain = compress::reader(input, how).map_err(diff)?;
    let mut archive = Archive::new(plain);
    let size = unpack::apply(store, dir, &mut archive, first)?;
    // A tar ends before the padding that fills its last record; reading
    // that too spares the writer of the diff a broken pipe.
    io::copy(&mut archive.into_inner(), &mut io::sink()).map_err(diff)?;
    Ok(size)
}
