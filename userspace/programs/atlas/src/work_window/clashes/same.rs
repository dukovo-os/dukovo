// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which of the files with a taken name hold the same as the one that is
//! there, so that their rows can say so. The job compares them once more
//! before it leaves one out, also those that are too large to be read here.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};

use file_work::said::{Clash, Side};

/// How much is read of the files that come, in bytes. The disks have work to
/// do, so the smallest are compared and the rest is left to the job.
const MOST: u64 = 128 << 20;
/// How much is read at once.
const PIECE: usize = 1 << 18;

/// Two files of one size.
pub(super) struct Pair {
    id: u32,
    size: u64,
    paths: [String; 2],
}

/// The pairs in `clashes` that can hold the same, the smallest first, and no
/// more of them than are read here.
pub(super) fn pairs(clashes: &[Clash]) -> Vec<Pair> {
    let is_file = |side: &Side| !side.folder;
    let of_one_size = clashes.iter().filter(|clash| {
        is_file(&clash.from) && is_file(&clash.to) && clash.from.size == clash.to.size
    });
    let mut pairs: Vec<Pair> = of_one_size
        .map(|clash| Pair {
            id: clash.id,
            size: clash.from.size,
            paths: [clash.from.path.clone(), clash.to.path.clone()],
        })
        .collect();
    pairs.sort_by_key(|pair| pair.size);
    let mut read = 0;
    let fits = |pair: &Pair| {
        read += pair.size;
        read <= MOST
    };
    let count = pairs.iter().map(fits).take_while(|fits| *fits).count();
    pairs.truncate(count);
    pairs
}

/// The numbers of those in `pairs` that hold the same. One that cannot be
/// read is not among them.
pub(super) fn among(pairs: &[Pair]) -> HashSet<u32> {
    let same = pairs.iter().filter(|pair| hold_the_same(&pair.paths).unwrap_or(false));
    same.map(|pair| pair.id).collect()
}

fn hold_the_same(paths: &[String; 2]) -> io::Result<bool> {
    let mut files = Vec::with_capacity(2);
    for path in paths {
        // Something else took its place since: to open it could wait forever.
        if !fs::symlink_metadata(path)?.is_file() {
            return Ok(false);
        }
        files.push(File::open(path)?);
    }
    let [one, other] = &mut files[..] else { return Ok(false) };
    let (mut first, mut second) = (Vec::with_capacity(PIECE), Vec::with_capacity(PIECE));
    loop {
        for (file, piece) in [(&mut *one, &mut first), (&mut *other, &mut second)] {
            piece.clear();
            file.take(PIECE as u64).read_to_end(piece)?;
        }
        if first != second {
            return Ok(false);
        }
        if first.is_empty() {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use file_work::plan::Moment;
    use file_work::said::{Clash, Side};

    use super::{MOST, PIECE, among, pairs};
    use crate::scratch::Scratch;

    fn clash(id: u32, paths: [String; 2], sizes: [u64; 2]) -> Clash {
        let [from, to] = paths;
        let side = |path, size| Side { path, folder: false, size, modified: Moment(0, 0) };
        Clash { id, from: side(from, sizes[0]), to: side(to, sizes[1]), trash: true }
    }

    #[test]
    fn files_with_the_same_bytes_are_found() {
        let scratch = Scratch::new();
        let long = "x".repeat(PIECE);
        for (name, one, other) in [
            ("same", format!("{long}yz"), format!("{long}yz")),
            ("end", format!("{long}yz"), format!("{long}yy")),
            ("empty", String::new(), String::new()),
        ] {
            scratch.write(&format!("from/{name}"), &one);
            scratch.write(&format!("to/{name}"), &other);
        }
        scratch.write("from/gone", "1");
        let of = |id, name: &str, size| {
            let paths = ["from", "to"].map(|folder| scratch.path(&format!("{folder}/{name}")));
            clash(id, paths, [size, size])
        };
        let all = [of(1, "same", 9), of(2, "end", 9), of(3, "empty", 0), of(4, "gone", 1)];
        let mut same: Vec<u32> = among(&pairs(&all)).into_iter().collect();
        same.sort_unstable();
        assert_eq!(same, [1, 3]);
    }

    #[test]
    fn only_files_of_one_size_are_read_and_the_smallest_first() {
        let of = |id, sizes| clash(id, ["/a".into(), "/b".into()], sizes);
        let mut folder = of(5, [1, 1]);
        folder.to.folder = true;
        let all = [of(1, [MOST, MOST]), of(2, [7, 7]), of(3, [7, 8]), of(4, [3, 3]), folder];
        let ids: Vec<u32> = pairs(&all).iter().map(|pair| pair.id).collect();
        assert_eq!(ids, [4, 2], "the largest would be more than is read");
    }
}
