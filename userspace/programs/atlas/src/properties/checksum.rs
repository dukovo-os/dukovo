// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The SHA-256 of a file, counted in pieces on a thread of its own, which
//! says how far it is and ends when nobody wants it any more.

use std::fmt::Write;
use std::fs::File;
use std::io::{self, Read};

use sha2::{Digest, Sha256};

/// How much is read at a time.
const PIECE: usize = 1 << 20;

/// The SHA-256 of the file at `path`, in hexadecimal. After each piece
/// `go_on` is told the share that was counted, from 0 to 1, and the count
/// ends with none when it says no.
///
/// # Errors
///
/// Why the file could not be read.
pub fn sum(path: &str, mut go_on: impl FnMut(f64) -> bool) -> io::Result<Option<String>> {
    let mut file = File::open(path)?;
    // For the share alone: a file that grows meanwhile is read to its end.
    let size = file.metadata()?.len().max(1);
    let mut piece = vec![0; PIECE];
    let mut digest = Sha256::new();
    let mut read: u64 = 0;
    loop {
        let got = match file.read(&mut piece) {
            Ok(0) => break,
            Ok(got) => got,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        digest.update(piece.get(..got).unwrap_or_default());
        read += got as u64;
        if !go_on((read as f64 / size as f64).min(1.0)) {
            return Ok(None);
        }
    }
    let mut sum = String::new();
    for byte in digest.finalize() {
        write!(sum, "{byte:02x}").map_err(io::Error::other)?;
    }
    Ok(Some(sum))
}

/// The sum in `text`, as somebody copied it, written as [`sum`] writes one:
/// alone or with the name of the file behind it, as sha256sum(1) writes it.
/// None in any other text.
#[must_use]
pub fn copied(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?;
    let is_sum = word.len() == 64 && word.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_sum.then(|| word.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::{PIECE, copied, sum};
    use crate::scratch::Scratch;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn a_file_has_the_sum_that_sha256sum_says() {
        let scratch = Scratch::new();
        scratch.write("abc", "abc");
        let mut shares = Vec::new();
        let counted = sum(&scratch.path("abc"), |share| {
            shares.push(share);
            true
        });
        assert_eq!(counted.unwrap().as_deref(), Some(ABC));
        assert_eq!(shares, [1.0]);
        assert!(sum(&scratch.path("gone"), |_| true).is_err());
    }

    #[test]
    fn a_count_that_nobody_wants_ends() {
        let scratch = Scratch::new();
        scratch.write("long", &"a".repeat(2 * PIECE));
        let mut asked = 0;
        let counted = sum(&scratch.path("long"), |_| {
            asked += 1;
            false
        });
        assert_eq!((counted.unwrap(), asked), (None, 1));
    }

    #[test]
    fn a_sum_that_was_copied_is_read_in_either_case_and_with_a_name() {
        assert_eq!(copied(ABC).as_deref(), Some(ABC));
        assert_eq!(copied(&format!("  {}  abc\n", ABC.to_uppercase())).as_deref(), Some(ABC));
        for other in ["ba78", "", &"g".repeat(64), &"a".repeat(65)] {
            assert_eq!(copied(other), None, "{other}");
        }
    }
}
