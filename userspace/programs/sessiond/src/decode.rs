// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The decoding child, `sessiond --decode SIDE` (ADR 1127).
//!
//! An account's picture comes from a person's file, and a decoder given
//! hostile bytes may crash, loop or want all the memory there is. sessiond
//! never decodes one itself: [`decoded`] starts itself again with the file
//! as standard input and a pipe for standard output, as the account
//! `session`, and waits for at most [`WAIT`]. The child ([`child`])
//! limits its own address space, lets go of the root of its view, so that
//! it can open no file and reach no socket, reads the file, decodes it
//! with `session_screens::picture`, and writes SIDE by SIDE pixels of four
//! bytes to the pipe. A child that fails says one line on standard error,
//! which is sessiond's own, and exits 1; the screens then draw the default
//! picture.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use accounts::picture::MAX_BYTES;
use radix_abi::{capability, startup};
use session_screens::picture;
use sysapi::kernel;

/// How long the child has in all to decode and answer.
const WAIT: Duration = Duration::from_secs(2);

/// The child's address space, in bytes. A picture of 4096 by 4096 pixels
/// is 64 MiB decoded, and the decoder holds the picture's rows and the
/// four-byte pixels made of them at once, so a limit near the picture's
/// size would end the child on a picture the rules allow.
const MEMORY_LIMIT: u64 = 192 * 1024 * 1024;

/// The command that starts the child.
const PROGRAM: &str = "/system/commands/sessiond";

/// Runs the child as `sessiond --decode SIDE`: the picture on standard
/// input, the pixels on standard output. The exit status.
pub fn child() -> ExitCode {
    let side = std::env::args().nth(2).and_then(|side| side.parse::<u32>().ok());
    let Some(side) = side else {
        eprintln!("sessiond: --decode takes the side of the picture, in pixels");
        return ExitCode::FAILURE;
    };
    // The limit is for the decoders: the child reads little before it.
    if let Err(err) = sysapi::process::set_limit(libc::RLIMIT_AS as _, MEMORY_LIMIT, MEMORY_LIMIT) {
        eprintln!("sessiond: cannot limit the memory of the decoder: {err}");
        return ExitCode::FAILURE;
    }
    // The decoders read only what comes on standard input. The root of
    // sessiond's view goes before they run, and with it every path: what
    // a picture made them do could open no file and reach no socket, as
    // authd's, where the account `session` is trusted (ADR 1127). Off
    // Radix, for the host's tests, there is no capability to let go of.
    if let Err(status) = capability::delete(&kernel::SYS, startup::SLOT_ROOT)
        && cfg!(target_os = "radix")
    {
        eprintln!("sessiond: the decoder cannot let go of its root: status {}", status.0);
        return ExitCode::FAILURE;
    }
    match answer(io::stdin().lock(), io::stdout().lock(), side) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("sessiond: the picture does not decode: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Reads a picture from `input`, and writes it decoded to `side` by `side`
/// pixels to `output`.
fn answer(input: impl Read, mut output: impl Write, side: u32) -> Result<(), String> {
    let mut bytes = Vec::new();
    input
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("cannot read it: {err}"))?;
    let pixels = picture::decode(&bytes, side)?;
    output.write_all(&pixels).and_then(|()| output.flush()).map_err(|err| format!("{err}"))
}

/// The picture in the file `path`, decoded by a child to `side` by `side`
/// pixels of B, G, R and A bytes; `None` when the file is no picture of
/// the right kind, the child fails or takes more than [`WAIT`], and the
/// default picture is drawn.
pub fn decoded(path: &Path, side: u32) -> Option<Vec<u8>> {
    decoded_by(Command::new(PROGRAM).arg("--decode").arg(side.to_string()), path, side)
}

/// [`decoded`], with `command` as the child.
fn decoded_by(command: &mut Command, path: &Path, side: u32) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES as u64 {
        return None;
    }
    let wanted = usize::try_from(side).ok()?.checked_mul(side as usize)?.checked_mul(4)?;
    let started = Instant::now();
    let mut child =
        command.stdin(file).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().ok()?;
    let pixels = collect(&mut child, wanted, started);
    let succeeded = pixels.is_some() && finished(&mut child, started);
    if !succeeded {
        // A child past its time, or one that answered wrongly, is ended.
        let _ = child.kill();
        let _ = child.wait();
    }
    pixels.filter(|_| succeeded)
}

/// Exactly `wanted` bytes of the child's standard output, read before
/// [`WAIT`] after `started` is over; none when it ends or says more.
fn collect(child: &mut Child, wanted: usize, started: Instant) -> Option<Vec<u8>> {
    let mut out = child.stdout.take()?;
    let mut pixels = vec![0; wanted];
    let mut have = 0;
    while have < wanted {
        let left = WAIT.checked_sub(started.elapsed())?;
        if !sysapi::poll::wait_readable(&out, left).ok()? {
            return None;
        }
        // The pipe has something to read, so this does not wait.
        match out.read(&mut pixels[have..]).ok()? {
            0 => return None,
            read => have += read,
        }
    }
    // Anything more is wrong, and a closed pipe is the child's end.
    let left = WAIT.checked_sub(started.elapsed())?;
    if sysapi::poll::wait_readable(&out, left).ok()? && out.read(&mut [0]).ok()? != 0 {
        return None;
    }
    Some(pixels)
}

/// Whether the child ended with success before [`WAIT`] after `started`
/// is over.
fn finished(child: &mut Child, started: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if started.elapsed() < WAIT => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(side: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, side, side);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let data = vec![9; (side * side * 3) as usize];
        encoder.write_header().unwrap().write_image_data(&data).unwrap();
        bytes
    }

    #[test]
    fn the_child_writes_side_by_side_pixels() {
        let mut out = Vec::new();
        answer(png(5).as_slice(), &mut out, 3).unwrap();
        assert_eq!(out.len(), 3 * 3 * 4);
        assert!(out.as_chunks::<4>().0.iter().all(|p| *p == [9, 9, 9, 255]));
    }

    #[test]
    fn the_child_refuses_what_is_not_a_picture_and_writes_nothing() {
        let mut out = Vec::new();
        assert!(answer(&b"not a picture"[..], &mut out, 3).is_err());
        assert!(out.is_empty());
    }

    #[test]
    fn the_child_reads_no_more_than_the_most() {
        let mut bytes = png(2);
        bytes.resize(MAX_BYTES + 100, 0);
        let mut out = Vec::new();
        assert!(answer(bytes.as_slice(), &mut out, 3).is_err());
    }

    fn file_of(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("sessiond-decode-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.arg("-c").arg(script);
        command
    }

    #[test]
    fn the_pixels_the_child_wrote_come_back() {
        let path = file_of("whole", &png(2));
        let got = decoded_by(&mut shell("head -c 16 /dev/zero"), &path, 2);
        assert_eq!(got, Some(vec![0; 16]));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn too_few_or_too_many_pixels_or_a_failure_give_none() {
        let path = file_of("wrong", &png(2));
        assert_eq!(decoded_by(&mut shell("head -c 15 /dev/zero"), &path, 2), None);
        assert_eq!(decoded_by(&mut shell("head -c 17 /dev/zero"), &path, 2), None);
        assert_eq!(decoded_by(&mut shell("head -c 16 /dev/zero; exit 1"), &path, 2), None);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_child_that_takes_too_long_is_killed() {
        let path = file_of("slow", &png(2));
        let started = Instant::now();
        assert_eq!(decoded_by(&mut shell("sleep 30"), &path, 2), None);
        assert!(started.elapsed() < Duration::from_secs(5));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_file_too_long_or_missing_is_not_given_to_a_child() {
        let path = file_of("long", &vec![0; MAX_BYTES + 1]);
        assert_eq!(decoded_by(&mut shell("head -c 16 /dev/zero"), &path, 2), None);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(decoded_by(&mut shell("head -c 16 /dev/zero"), &path, 2), None);
    }
}
