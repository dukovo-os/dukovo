// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small pictures that are kept, so that a folder of photos shows at
//! once the next time.
//!
//! They are in a folder of the person's that no app's view has
//! ([`folder`]): an app can neither see there what others show nor put a
//! picture there. A file is one picture: a line that says whose and how
//! large it is ([`Head`]), its colors as JPEG and its alpha, if it has any.
//! docd writes both itself, from pixels that were counted, and reads
//! nothing there that it did not write; what cannot be read is made again.
//!
//! Nothing is lost with a file here, so none is written out before others
//! count on it.

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use file_inside::Pixels;
use file_inside::check::mend;
use file_work::inside::Picture;
use serde::{Deserialize, Serialize};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

mod jpeg;
#[cfg(test)]
mod tests;

/// The longest sides that pictures are kept with. One of another size is
/// made from the next larger.
pub const SIDES: [u32; 2] = [256, 512];

/// How many bytes are kept at the most.
const BYTES_MAX: u64 = 512 << 20;

/// The most of them that are left when they were too many, so that not
/// every new one takes an old one away.
const BYTES_LEFT: u64 = BYTES_MAX / 8 * 7;

/// The longest file: more than any picture of the longest side has.
const FILE_MAX: u64 = 4 << 20;

/// The longest line of a file.
const LINE_MAX: u64 = 32 << 10;

/// How long after its last use a picture counts as used again.
const DAY: Duration = Duration::from_hours(24);

/// What a file that is being written is called, before its number.
const NEW: &str = "new-";

/// Where the pictures of the account `uid` are kept.
#[must_use]
pub fn folder(uid: u32) -> PathBuf {
    PathBuf::from(file_work::allow::state(uid)).join("pictures")
}

/// What tells a file from others and from itself with other contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    drive: u64,
    number: u64,
    size: u64,
    changed: (i64, i64),
    /// The kernel's time of the last change, which no program can set.
    touched: (i64, i64),
}

impl Key {
    /// The key of the file that `about` is about.
    #[must_use]
    pub fn of(about: &Metadata) -> Key {
        let changed = (about.mtime(), about.mtime_nsec());
        let touched = (about.ctime(), about.ctime_nsec());
        Key { drive: about.dev(), number: about.ino(), size: about.size(), changed, touched }
    }

    /// What its picture of `side` is called. The number of the drive is
    /// another after each start of the computer, and all that is kept is
    /// of one drive ([`Kept`]); two files of it can have one number only as
    /// one is a snapshot of the other, and then they differ in the rest.
    fn name(&self, side: u32) -> String {
        let Key { number, size, changed: (seconds, nanoseconds), touched, .. } = self;
        let (at, part) = touched;
        format!("{number:x}-{size:x}-{seconds:x}.{nanoseconds:x}-{at:x}.{part:x}-{side}")
    }
}

/// The first line of a file.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Head {
    /// Whose picture it is.
    path: String,
    picture: Picture,
    /// How many bytes its colors have.
    colors: usize,
    /// How many its alpha has, which come after them. None where the whole
    /// picture is opaque.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alpha: Option<usize>,
}

/// The pictures that are kept.
#[derive(Debug)]
pub struct Kept {
    folder: PathBuf,
    /// How many bytes there are, once they were counted, and the number of
    /// the last file that was new.
    state: Mutex<(Option<u64>, u64)>,
}

impl Kept {
    /// Those in `folder`. Without one, none are.
    #[must_use]
    pub fn new(folder: PathBuf) -> Kept {
        Kept { folder, state: Mutex::default() }
    }

    /// The folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn state(&self) -> MutexGuard<'_, (Option<u64>, u64)> {
        // Nothing that holds the lock can fail half way.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The picture of `side` that is kept of the file `key`.
    #[must_use]
    pub fn get(&self, key: &Key, side: u32) -> Option<Pixels> {
        let path = self.folder.join(key.name(side));
        let file = File::open(&path).ok()?;
        let pixels = read(&file, side);
        match &pixels {
            None => {
                let _ = fs::remove_file(&path);
            }
            Some(_) => {
                let used = file.metadata().and_then(|about| about.modified()).ok();
                let now = SystemTime::now();
                if used.is_none_or(|used| now.duration_since(used).is_ok_and(|ago| ago > DAY)) {
                    // Only its turn to go is another without it.
                    let _ = OpenOptions::new()
                        .append(true)
                        .open(&path)
                        .and_then(|file| file.set_modified(now));
                }
            }
        }
        pixels
    }

    /// Keeps `pixels`, the picture of `side` of the file `key` at `path`.
    ///
    /// # Errors
    ///
    /// What writing it fails with. Then nothing of it is there.
    pub fn put(&self, key: &Key, side: u32, path: &str, pixels: &Pixels) -> io::Result<()> {
        let bytes = write(path, pixels)?;
        let new = {
            let mut state = self.state();
            state.1 += 1;
            // Another docd of the person's never runs beside this one.
            self.folder.join(format!("{NEW}{}-{}", std::process::id(), state.1))
        };
        let open = || OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new);
        let write = || {
            let mut file = match open() {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    self.make_folder()?;
                    open()?
                }
                opened => opened?,
            };
            file.write_all(&bytes)?;
            fs::rename(&new, self.folder.join(key.name(side)))
        };
        write().inspect_err(|_| {
            let _ = fs::remove_file(&new);
        })?;
        self.make_room(bytes.len() as u64, BYTES_MAX, BYTES_LEFT)
    }

    /// Makes the folder, for the first picture that is kept. The one it is in
    /// is authd's to make, so an account that has none keeps nothing.
    fn make_folder(&self) -> io::Result<()> {
        match DirBuilder::new().mode(0o700).create(&self.folder) {
            // Another picture was the first.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            made => made,
        }
    }

    /// Counts `more` bytes, and takes away the pictures that were not used
    /// for the longest time if there are over `most`, until only `left` are
    /// left.
    fn make_room(&self, more: u64, most: u64, left: u64) -> io::Result<()> {
        let mut state = self.state();
        if let Some(bytes) = &mut state.0 {
            *bytes += more;
            if *bytes <= most {
                return Ok(());
            }
        }
        let mut all = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            // One may be gone by now.
            if let Ok(about) = entry.metadata() {
                all.push((about.modified()?, about.len(), entry.path()));
            }
        }
        let mut bytes = all.iter().map(|(_, bytes, _)| bytes).sum::<u64>();
        if bytes > most {
            all.sort_unstable();
            for (_, its, path) in all {
                if bytes <= left {
                    break;
                }
                if fs::remove_file(path).is_ok() {
                    bytes -= its;
                }
            }
        }
        state.0 = Some(bytes);
        Ok(())
    }

    /// How many bytes there are.
    ///
    /// # Errors
    ///
    /// Why the folder cannot be read.
    pub fn bytes(&self) -> io::Result<u64> {
        // This counts them if nobody did yet.
        self.make_room(0, BYTES_MAX, BYTES_LEFT)?;
        Ok(self.state().0.unwrap_or_default())
    }

    /// Takes all of them away, but for one that is being written.
    ///
    /// # Errors
    ///
    /// Why the folder cannot be read, or one of them stays.
    pub fn clear(&self) -> io::Result<()> {
        let mut state = self.state();
        state.0 = None;
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            if !entry.file_name().to_string_lossy().starts_with(NEW) {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Takes away the pictures of files that are gone, or have other
    /// contents now, and what a docd that was cut off left half written.
    ///
    /// # Errors
    ///
    /// Why the folder cannot be read.
    pub fn sweep(&self) -> io::Result<()> {
        let own = format!("{NEW}{}-", std::process::id());
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_of_use = if name.starts_with(NEW) {
                name.starts_with(&own)
            } else {
                File::open(entry.path()).is_ok_and(|file| is_current(&file, &name))
            };
            if !is_of_use {
                let _ = fs::remove_file(entry.path());
            }
        }
        // They are counted anew when the next one comes.
        self.state().0 = None;
        Ok(())
    }
}

/// Whether the picture in `file`, which is called `name`, is of what is at
/// its path now.
fn is_current(file: &File, name: &str) -> bool {
    let Some(head) = head(&mut BufReader::new(file)) else { return false };
    let Ok(about) = fs::metadata(&head.path) else { return false };
    let key = Key::of(&about);
    SIDES.iter().any(|&side| key.name(side) == name)
}

fn head(from: &mut impl BufRead) -> Option<Head> {
    let mut line = Vec::new();
    Read::take(from, LINE_MAX).read_until(b'\n', &mut line).ok()?;
    serde_json::from_slice(&line).ok()
}

/// The picture in `file`, if it is one with no side longer than `side`.
fn read(file: &File, side: u32) -> Option<Pixels> {
    let mut from = BufReader::new(file.take(FILE_MAX));
    let Head { picture, colors, alpha, .. } = head(&mut from)?;
    let count = file_inside::check::picture(&picture, side)?;
    let mut bytes = Vec::new();
    from.read_to_end(&mut bytes).ok()?;
    let (colors, rest) = bytes.split_at_checked(colors)?;
    let mut pixels = Vec::new();
    // The decoder is written in safe Rust and gets what docd wrote. One bit
    // that turned on the disk is to cost a picture, not docd.
    panic::catch_unwind(AssertUnwindSafe(|| {
        let options = DecoderOptions::default()
            .set_max_width(picture.width as usize)
            .set_max_height(picture.height as usize)
            .jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(colors), options);
        pixels = decoder.decode().ok()?;
        (pixels.len() == count).then_some(())
    }))
    .ok()
    .flatten()?;
    if alpha.is_some_and(|length| length == rest.len()) {
        put_alpha(rest, &mut pixels)?;
        // The colors are not exactly those that were written.
        mend(&mut pixels);
    } else if alpha.is_some() || !rest.is_empty() {
        return None;
    }
    Some(Pixels { picture, bytes: pixels })
}

/// The file of a picture.
fn write(path: &str, pixels: &Pixels) -> io::Result<Vec<u8>> {
    let Pixels { picture, bytes } = pixels;
    let side = |length: u32| u16::try_from(length).map_err(io::Error::other);
    let colors = jpeg::write(bytes, side(picture.width)?, side(picture.height)?);
    let is_opaque = bytes.iter().skip(3).step_by(4).all(|&alpha| alpha == u8::MAX);
    let alpha = if is_opaque { None } else { Some(alpha(bytes)) };
    let head = Head {
        path: path.to_owned(),
        picture: picture.clone(),
        colors: colors.len(),
        alpha: alpha.as_ref().map(Vec::len),
    };
    let mut file = serde_json::to_vec(&head)?;
    file.push(b'\n');
    file.extend(colors);
    file.extend(alpha.unwrap_or_default());
    Ok(file)
}

/// The alpha of `pixels`: how often each comes in a row, and what it is.
fn alpha(pixels: &[u8]) -> Vec<u8> {
    let mut runs: Vec<[u8; 2]> = Vec::new();
    for &[.., alpha] in pixels.as_chunks::<4>().0 {
        match runs.last_mut() {
            Some([count, its]) if *its == alpha && *count < u8::MAX => *count += 1,
            _ => runs.push([1, alpha]),
        }
    }
    runs.concat()
}

/// Gives `pixels` the alpha that `runs` has. None where it is not theirs.
fn put_alpha(runs: &[u8], pixels: &mut [u8]) -> Option<()> {
    let mut alphas = pixels.iter_mut().skip(3).step_by(4);
    for &[count, alpha] in runs.as_chunks::<2>().0 {
        for _ in 0..count {
            *alphas.next()? = alpha;
        }
    }
    alphas.next().is_none().then_some(())
}
