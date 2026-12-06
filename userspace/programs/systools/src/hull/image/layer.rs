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

use super::record::OVERRIDE_STAT;
use super::store::Store;
use super::tar::Archive;
use super::{Error, compress, unpack};

/// `hull layer create`: makes the subvolume `dir`, empty, or a writable
/// snapshot of the subvolume `parent`. An empty one, the first layer of
/// an image, gets the record of a root folder an archive gives none for
/// ([`unpack::ROOT_RECORD`]), which its diff's entry for the root
/// replaces; a snapshot keeps its parent's.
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
    let failed = |why| Error::io(dir.display(), why);
    match parent {
        None => {
            store.make_subvolume(dir).map_err(failed)?;
            let record = unpack::ROOT_RECORD.text();
            store
                .set_attribute(dir, OVERRIDE_STAT, record.as_bytes())
                .map_err(|why| Error::io(format!("{}, {OVERRIDE_STAT}", dir.display()), why))
        }
        Some(parent) => store.snapshot(parent, dir, false).map_err(failed),
    }
}

/// `hull layer apply`: unpacks the tar on `input`, plain or compressed,
/// into the layer `dir` and gives the sum of its entries' sizes. The
/// root folder's record is the one `create` gave or its parent had, until
/// the archive has an entry for the root. Whether a layer is the first of
/// its image is not read from what it holds: a snapshot of a layer whose
/// diff held only its root is empty too.
///
/// A failure leaves what was unpacked; storage removes a layer whose diff
/// failed.
///
/// # Errors
///
/// Fails on an archive that is damaged or holds a path that would leave
/// `dir`, and on any file operation that fails.
pub(crate) fn apply<R: Read>(store: &dyn Store, dir: &Path, input: R) -> Result<u64, Error> {
    let folder = fs::metadata(dir).map_err(|why| Error::io(dir.display(), why))?;
    if !folder.is_dir() {
        return Err(Error::io(dir.display(), io::Error::from(io::ErrorKind::NotADirectory)));
    }
    let mut input = BufReader::new(input);
    let diff = |why| Error::io("the layer's diff", why);
    let how = compress::sniff(&mut input).map_err(diff)?;
    let plain = compress::reader(input, how).map_err(diff)?;
    let mut archive = Archive::new(plain);
    let size = unpack::apply(store, dir, &mut archive, false)?;
    // A tar ends before the padding that fills its last record; reading
    // that too spares the writer of the diff a broken pipe.
    io::copy(&mut archive.into_inner(), &mut io::sink()).map_err(diff)?;
    Ok(size)
}
