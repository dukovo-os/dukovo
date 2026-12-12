//! Moving a frame's pixels into the buffer windowd reads (section 35.3),
//! and what the memory under it costs (fact 48 of section 49).
//!
//! DukUI's plan draws into the buffer through a mapped view; its fallback
//! draws into a picture of its own and copies the changed rows with
//! `write_at`. A pass that writes the buffer uses a row write with
//! non-temporal stores, which sysapi would give with the mapped view so
//! that DukUI holds no `unsafe` (section 35.3). These rows measure each.

use std::fs::File;
use std::os::unix::fs::FileExt;
use std::time::Instant;

use sysapi::memory::MemoryFile;

/// Copies `src` into `dst` with ordinary stores, which read each cache
/// line of `dst` before writing it.
pub fn write_rows_ordinary(dst: &mut [u8], src: &[u8]) {
    dst.copy_from_slice(src);
}

/// Copies `src` into `dst` with non-temporal stores, which write each
/// cache line without reading it first, then fences them, since such
/// stores are not ordered with the stores after them (section 35.3).
///
/// This is the row write sysapi would give with the mapped view: the one
/// `unsafe` the spike holds, kept to the loop that stores.
pub fn write_rows_non_temporal(dst: &mut [u8], src: &[u8]) {
    assert_eq!(dst.len(), src.len(), "the rows are the same length");
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{__m128i, _mm_loadu_si128, _mm_sfence, _mm_stream_si128};
        let head = dst.as_ptr().align_offset(16).min(dst.len());
        dst[..head].copy_from_slice(&src[..head]);
        let body = (dst.len() - head) / 16 * 16;
        let (out, input) = (&mut dst[head..head + body], &src[head..head + body]);
        #[allow(unsafe_code)]
        // SAFETY: SSE2 is in x86-64's baseline, so the intrinsics exist on
        // every machine the program runs on. `out` starts on a 16-byte
        // boundary and both slices are `body` bytes, a multiple of 16, so
        // each load reads 16 bytes inside `input` (unaligned loads are
        // allowed) and each store writes 16 aligned bytes inside `out`.
        unsafe {
            for at in (0..body).step_by(16) {
                let value = _mm_loadu_si128(input.as_ptr().add(at).cast::<__m128i>());
                _mm_stream_si128(out.as_mut_ptr().add(at).cast::<__m128i>(), value);
            }
            _mm_sfence();
        }
        let tail = head + body;
        dst[tail..].copy_from_slice(&src[tail..]);
    }
    #[cfg(not(target_arch = "x86_64"))]
    dst.copy_from_slice(src);
}

/// Minor page faults the process has taken, where the system counts
/// them for a program: Linux's tenth field of its stat file, after the
/// name in parentheses.
pub fn faults() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let after_name = &stat[stat.rfind(')')? + 1..];
    after_name.split_whitespace().nth(7)?.parse().ok()
}

/// A memory file of `len` bytes, as a window's buffer is made.
pub fn memory_file(len: usize) -> std::io::Result<MemoryFile> {
    let mut file = MemoryFile::new()?;
    file.set_len(len as u64)?;
    Ok(file)
}

/// Seconds that `work` takes, the median of `runs`.
pub fn median_seconds(runs: usize, mut work: impl FnMut()) -> f64 {
    let mut times: Vec<f64> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed().as_secs_f64()
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

/// The copy bandwidth of section 44.1's machine class: bytes read and
/// written each second by a copy of `total` bytes cut among `threads`,
/// each with `write` (GB/s).
pub fn copy_bandwidth(total: usize, threads: usize, write: fn(&mut [u8], &[u8])) -> f64 {
    let source = vec![7u8; total];
    let mut destination = vec![0u8; total];
    // The first pass faults the pages in; the copy, not the faults, is
    // what is measured.
    write(&mut destination, &source);
    let piece = total.div_ceil(threads).next_multiple_of(4096);
    let seconds = median_seconds(5, || {
        std::thread::scope(|scope| {
            for (out, input) in destination.chunks_mut(piece).zip(source.chunks(piece)) {
                scope.spawn(move || write(out, input));
            }
        });
    });
    (2 * total) as f64 / seconds / 1e9
}

/// What releasing a range of a memory file gives: the system's answer
/// to a hole punch (fact 48), in words.
pub fn punch_hole() -> String {
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{FallocateFlags, fallocate};
        /// Fills `file`, punches its first 2 MiB and reads a page back.
        fn punch(file: File, len: usize) -> std::io::Result<bool> {
            file.write_all_at(&vec![1u8; len], 0)?;
            fallocate(&file, FallocateFlags::PUNCH_HOLE | FallocateFlags::KEEP_SIZE, 0, 2 << 20)?;
            let mut back = vec![9u8; 4096];
            file.read_exact_at(&mut back, 4096)?;
            Ok(back.iter().all(|byte| *byte == 0))
        }
        let len = 8 << 20;
        let result = memory_file(len).and_then(|file| punch(File::from(file.into_fd()?), len));
        let memfd = rustix::fs::memfd_create("spike", rustix::fs::MemfdFlags::CLOEXEC)
            .map_err(std::io::Error::from)
            .and_then(|fd| {
                let file = File::from(fd);
                file.set_len(len as u64)?;
                punch(file, len)
            });
        let say = |result: std::io::Result<bool>| match result {
            Ok(true) => "punched: the range reads back as zeros".to_string(),
            Ok(false) => "punched, but the range did not read back as zeros".to_string(),
            Err(error) => format!("refused: {error}"),
        };
        // On the build machine sysapi's memory file is an unlinked file
        // in the temporary folder, so the memfd a Linux compositor's
        // clients use is tried beside it.
        format!("sysapi memory file (a temporary file here): {}; Linux memfd: {}", say(result), say(memfd))

    }
    #[cfg(not(target_os = "linux"))]
    {
        // Radix's C library has posix_fallocate alone, and the kernel's
        // table of Linux calls refuses FALLOC_FL_PUNCH_HOLE with
        // EOPNOTSUPP (kernel/radix/src/user/linux/files.rs, fallocate).
        "no call: a native program has no way to release a range of a memory file".to_string()
    }
}

/// Writes `picture` into `file` at its start, as the fallback writes the
/// rows that changed (ADR 0851).
pub fn write_at(file: &File, picture: &[u8]) {
    // A write to a memory file fails only when the system has no room,
    // which would end the measurement anyway.
    file.write_all_at(picture, 0).expect("the memory file takes the picture");
}
