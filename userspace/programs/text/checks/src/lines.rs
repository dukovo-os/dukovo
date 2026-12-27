// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which line a byte of a text is on, for the sentences that name a line.

/// The starts of a text's lines.
pub(crate) struct Lines {
    starts: Vec<usize>,
}

impl Lines {
    pub(crate) fn new(text: &str) -> Lines {
        let bytes = text.as_bytes();
        let ends = (0..bytes.len()).filter(|&at| {
            bytes[at] == b'\n' || (bytes[at] == b'\r' && bytes.get(at + 1) != Some(&b'\n'))
        });
        Lines { starts: std::iter::once(0).chain(ends.map(|at| at + 1)).collect() }
    }

    /// The line that byte `at` is on, counted from 1.
    pub(crate) fn of(&self, at: usize) -> usize {
        self.starts.partition_point(|&start| start <= at)
    }

    /// The byte where the line of byte `at` starts.
    pub(crate) fn start_of(&self, at: usize) -> usize {
        self.starts[self.of(at) - 1]
    }
}
