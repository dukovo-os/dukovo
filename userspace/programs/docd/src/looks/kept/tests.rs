// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use file_inside::Pixels;
use file_work::inside::Picture;

use super::{Kept, Key, SIDES, alpha, put_alpha};

/// A folder of its own, which goes with this.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!("docd-kept-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Scratch(path)
    }

    fn kept(&self) -> Kept {
        Kept::new(self.0.join("kept"))
    }

    /// The file `name`, and what it is known by.
    fn file(&self, name: &str, text: &str) -> (String, Key) {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        let key = Key::of(&fs::metadata(&path).unwrap());
        (path.to_str().unwrap().to_owned(), key)
    }

    fn count(&self) -> usize {
        fs::read_dir(self.0.join("kept")).unwrap().count()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn pixels(width: u32, height: u32, of: impl Fn(u32, u32) -> [u8; 4]) -> Pixels {
    let all = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let bytes = all.flat_map(|(x, y)| of(x, y)).collect();
    Pixels { picture: Picture { width, height, frames: vec![] }, bytes }
}

/// How far two pictures are apart: the mean of the squares.
fn apart(one: &Pixels, other: &Pixels) -> f64 {
    assert_eq!(one.picture, other.picture);
    let square = |(a, b): (&u8, &u8)| f64::from(a.abs_diff(*b)).powi(2);
    one.bytes.iter().zip(&other.bytes).map(square).sum::<f64>() / one.bytes.len() as f64
}

/// A picture with soft and hard edges, and noise.
fn photo(width: u32, height: u32) -> Pixels {
    pixels(width, height, |x, y| {
        let noise = (x * 7919 + y * 104_729) % 13;
        let square = if (x / 20 + y / 20) % 2 == 0 { 90 } else { 0 };
        [(x + noise) as u8, (y / 2 + square) as u8, (255 - x.min(255)) as u8, 255]
    })
}

#[test]
fn the_first_picture_makes_the_folder_which_nobody_else_looks_into() {
    let scratch = Scratch::new("first");
    let (path, key) = scratch.file("a", "a");
    let folder = scratch.0.join("kept");
    assert!(!folder.exists());
    scratch.kept().put(&key, 256, &path, &photo(256, 192)).unwrap();
    assert_eq!(fs::metadata(&folder).unwrap().permissions().mode() & 0o7777, 0o700);
    assert_eq!(scratch.count(), 1);
}

#[test]
fn a_picture_comes_back_almost_as_it_was() {
    let scratch = Scratch::new("back");
    let kept = scratch.kept();
    let (path, key) = scratch.file("a", "a");
    // Sizes with whole blocks and without.
    for (width, height) in [(256, 192), (255, 1), (1, 1), (9, 17)] {
        let photo = photo(width, height);
        kept.put(&key, 256, &path, &photo).unwrap();
        let back = kept.get(&key, 256).unwrap();
        // Over 37 dB, where the eye sees no difference.
        assert!(apart(&photo, &back) < 13.0, "{width} by {height}: {}", apart(&photo, &back));
    }
    let bytes = kept.folder().join(key.name(256)).metadata().unwrap().len();
    assert!(bytes < 1000, "{bytes}");
    assert_eq!(kept.get(&key, 512), None);
    // The alpha is exact, and no color is over it.
    let round = pixels(100, 100, |x, y| {
        let alpha = 255 - (x.abs_diff(50) + y.abs_diff(50)).min(51) as u8 * 5;
        [alpha, alpha / 2, 0, alpha]
    });
    kept.put(&key, 512, &path, &round).unwrap();
    let back = kept.get(&key, 512).unwrap();
    assert!(apart(&round, &back) < 13.0, "{}", apart(&round, &back));
    for (one, other) in round.bytes.chunks(4).zip(back.bytes.chunks(4)) {
        assert_eq!(one[3], other[3]);
        assert!(other[..3].iter().all(|color| *color <= other[3]));
    }
}

#[test]
fn what_is_broken_is_no_picture_and_goes() {
    let scratch = Scratch::new("broken");
    let kept = scratch.kept();
    let (path, key) = scratch.file("a", "a");
    let half = pixels(64, 64, |x, y| [(x * y) as u8 / 2, 0, 0, 128 + (x * 2) as u8]);
    kept.put(&key, 256, &path, &half).unwrap();
    let file = kept.folder().join(key.name(256));
    let whole = fs::read(&file).unwrap();
    let mut odd = vec![Vec::new(), b"{}\n".to_vec(), [&whole[..], b"x"].concat()];
    odd.extend((1..whole.len()).step_by(97).map(|cut| whole[..cut].to_vec()));
    // Larger than it was asked for.
    odd.push(String::from_utf8_lossy(&whole).replace("\"width\":64", "\"width\":640").into());
    for bytes in odd {
        fs::write(&file, &bytes).unwrap();
        assert_eq!(kept.get(&key, 256), None, "{} bytes", bytes.len());
        assert!(!file.exists());
    }
    // A bit that turned makes another picture or none, and no more.
    for at in (0..whole.len()).step_by(3) {
        let mut bytes = whole.clone();
        bytes[at] ^= 0x10;
        fs::write(&file, &bytes).unwrap();
        if let Some(pixels) = kept.get(&key, 256) {
            assert_eq!(Some(pixels.bytes.len()), pixels.picture.bytes());
        }
    }
    assert_eq!(put_alpha(&[3, 0], &mut [0; 16]), None);
    assert_eq!(put_alpha(&[5, 0], &mut [0; 16]), None);
    let long = [0, 0, 0, 9].repeat(600);
    assert_eq!(alpha(&long), [255, 9, 255, 9, 90, 9]);
}

#[test]
fn a_file_with_other_contents_of_the_same_size_and_time_is_another() {
    let scratch = Scratch::new("same-time");
    let (path, key) = scratch.file("picture", "one");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    // The kernel gives the time of a change by the tick.
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&path, "two").unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(modified).unwrap();
    assert_ne!(Key::of(&fs::metadata(&path).unwrap()), key);
}

#[test]
fn pictures_of_what_is_gone_or_other_go() {
    let scratch = Scratch::new("sweep");
    let kept = scratch.kept();
    let small = pixels(1, 1, |_, _| [255; 4]);
    let files = ["stays", "gone", "changes"].map(|name| scratch.file(name, name));
    for (path, key) in &files {
        kept.put(key, SIDES[0], path, &small).unwrap();
        kept.put(key, SIDES[1], path, &small).unwrap();
    }
    fs::write(kept.folder().join("new-1-1"), "half").unwrap();
    fs::remove_file(&files[1].0).unwrap();
    fs::write(&files[2].0, "other words").unwrap();
    kept.sweep().unwrap();
    assert_eq!(scratch.count(), 2);
    assert!(kept.get(&files[0].1, 256).is_some() && kept.get(&files[0].1, 512).is_some());
}

#[test]
fn the_ones_that_were_not_used_go_first() {
    let scratch = Scratch::new("room");
    let kept = scratch.kept();
    let small = pixels(1, 1, |_, _| [255; 4]);
    let now = SystemTime::now();
    let mut keys = Vec::new();
    for days in 0..6 {
        let (path, key) = scratch.file(&format!("{days}"), "x");
        kept.put(&key, 256, &path, &small).unwrap();
        let file = File::options().append(true).open(kept.folder().join(key.name(256))).unwrap();
        file.set_modified(now - Duration::from_hours(24 * (10 - days))).unwrap();
        keys.push(key);
    }
    let each = kept.folder().join(keys[0].name(256)).metadata().unwrap().len();
    // The oldest is used again.
    assert!(kept.get(&keys[0], 256).is_some());
    kept.make_room(0, each * 6, each * 3).unwrap();
    assert_eq!(scratch.count(), 6, "they fit");
    kept.make_room(each, each * 6, each * 3).unwrap();
    assert_eq!(scratch.count(), 6, "counted anew, they still fit");
    kept.make_room(0, each * 6 - 1, each * 3).unwrap();
    let left = keys.iter().map(|key| kept.get(key, 256).is_some());
    assert_eq!(left.collect::<Vec<_>>(), [true, false, false, false, true, true]);
    // An account without a folder of its own keeps nothing.
    let (path, key) = scratch.file("a", "a");
    let nowhere = scratch.0.join("nobody/kept");
    assert!(Kept::new(nowhere.clone()).put(&key, 256, &path, &small).is_err());
    assert!(!nowhere.exists());
}
