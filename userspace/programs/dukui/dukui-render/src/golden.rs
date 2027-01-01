// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The golden-image harness (section 40.2 of the DukUI design): a scene
//! drawn on the scalar path by one thread and by several, compared byte
//! for byte with the PNG file kept beside a test.
//!
//! `DUKUI_BLESS=1` in the environment writes the files again whose pixels
//! are others; a changed image is reviewed as any other change is. A scene
//! that does not match is kept in a folder the test names, with a copy that
//! has a frame around each place that differs, and the failure names the
//! files. [`Golden::finish`] reports every failure of a test at once.
//!
//! A picture that says nothing new to a person, such as one that is there
//! at another scale, is kept as the checksum of its pixels alone
//! ([`Golden::check_sum_with`]): it catches as much, and the repository
//! keeps a line in place of a file at each change ([`crate::sums`]).
//!
//! The harness is for DukUI's tests and for apps' own: it needs the
//! `testing` feature, which draws at the scalar SIMD level.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use vello_common::fearless_simd::Level;

use crate::kept::{ALL, KEEP, Kept, PICTURES, shown};
use crate::picture::Differs;
pub use crate::picture::{Picture, save};
use crate::scene::Scene;
use crate::sums::{self, Wrong};
use crate::tiles::{CallingThread, Pixels, Renderer, TileWorkers};

/// `count` threads taking tiles in turn.
#[derive(Clone, Copy, Debug)]
pub struct Threads(pub usize);

impl TileWorkers for Threads {
    fn run(&self, pieces: usize, piece: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        let work = || {
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                if at >= pieces {
                    break;
                }
                piece(at);
            }
        };
        std::thread::scope(|scope| {
            for _ in 1..self.0 {
                scope.spawn(work);
            }
            work();
        });
    }
}

impl Picture {
    /// The pictures `panels` in rows of `columns`, with a gray line around
    /// each. A column is as wide as its widest panel and a row as tall as
    /// its tallest; a smaller panel sits at the top left of its cell.
    ///
    /// # Panics
    ///
    /// If `panels` is empty or the sheet is larger than a picture can be.
    #[must_use]
    pub fn sheet(panels: &[Picture], columns: usize) -> Picture {
        const GAP: usize = 4;
        assert!(!panels.is_empty(), "a sheet has panels");
        let rows = panels.len().div_ceil(columns);
        let widest = |column: usize| {
            panels.iter().skip(column).step_by(columns).map(|p| usize::from(p.width)).max()
        };
        let tallest = |row: usize| {
            panels.iter().skip(row * columns).take(columns).map(|p| usize::from(p.height)).max()
        };
        let lefts: Vec<usize> = (0..columns)
            .scan(GAP, |at, column| {
                let left = *at;
                *at += widest(column).unwrap_or(0) + GAP;
                Some(left)
            })
            .collect();
        let tops: Vec<usize> = (0..rows)
            .scan(GAP, |at, row| {
                let top = *at;
                *at += tallest(row).unwrap_or(0) + GAP;
                Some(top)
            })
            .collect();
        let across = lefts[columns - 1] + widest(columns - 1).unwrap_or(0) + GAP;
        let down = tops[rows - 1] + tallest(rows - 1).unwrap_or(0) + GAP;
        let mut data = [0x80, 0x80, 0x80, 0xFF].repeat(across * down);
        for (number, panel) in panels.iter().enumerate() {
            let (left, top) = (lefts[number % columns], tops[number / columns]);
            let width = usize::from(panel.width);
            for row in 0..usize::from(panel.height) {
                let to = ((top + row) * across + left) * 4;
                data[to..to + width * 4]
                    .copy_from_slice(&panel.data[row * width * 4..][..width * 4]);
            }
        }
        Picture {
            width: u16::try_from(across).expect("a sheet no wider than a picture can be"),
            height: u16::try_from(down).expect("a sheet no taller than a picture can be"),
            data,
        }
    }
}

/// The pixels of `scene` for a window of `width` by `height` logical
/// pixels, drawn by `renderer` on `workers`.
///
/// # Panics
///
/// If the window is larger than a picture can be, 65535 pixels a side.
#[must_use]
pub fn draw(
    scene: &Scene,
    width: f64,
    height: f64,
    renderer: &Renderer,
    workers: &dyn TileWorkers,
) -> Picture {
    let scale = scene.scale();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a window's size in pixels, which `Pixels` checks to fit"
    )]
    let (width, height) = ((width * scale).ceil() as u16, (height * scale).ceil() as u16);
    let mut data = vec![0; usize::from(width) * usize::from(height) * 4];
    let mut pixels =
        Pixels::new(&mut data, width, height, usize::from(width) * 4).expect("room for the pixels");
    renderer.draw(scene, &mut pixels, None, workers);
    Picture { width, height, data }
}

/// A renderer on the scalar path, whose pixels are the same on every
/// processor and every host.
#[must_use]
pub fn scalar_renderer() -> Renderer {
    Renderer::with_level(Level::fallback())
}

/// A test's golden images: a folder of PNG files, and what has failed to
/// match so far.
#[derive(Debug)]
pub struct Golden {
    folder: PathBuf,
    kept: PathBuf,
    bless: bool,
    /// Whether a picture that matches is left in `kept` too.
    keeps_all: bool,
    /// They are of an app's own test, whose developer has `dukovo`.
    of_app: bool,
    renderer: Renderer,
    /// Those that were drawn in two ways.
    unsteady: Vec<String>,
    /// Those that are not as they were: the name and what is said of it.
    differing: Vec<(String, String)>,
}

impl Golden {
    /// The images in `folder`; a picture that fails to match is kept in
    /// `kept`, which is made when it is needed. An integration test's
    /// place for it is Cargo's `CARGO_TARGET_TMPDIR`.
    #[must_use]
    pub fn new(folder: impl Into<PathBuf>, kept: impl Into<PathBuf>) -> Golden {
        Golden {
            folder: folder.into(),
            kept: kept.into(),
            bless: std::env::var_os("DUKUI_BLESS").is_some_and(|value| value == "1"),
            keeps_all: std::env::var_os(PICTURES).is_some_and(|value| value == ALL),
            of_app: false,
            renderer: scalar_renderer(),
            unsteady: Vec::new(),
            differing: Vec::new(),
        }
    }

    /// As [`Golden::new`], for a test of an app's own: a failure says what
    /// its developer types to take the picture as it is drawn, and none
    /// fails for a picture when [`PICTURES`] says so.
    #[must_use]
    pub fn of_app(folder: impl Into<PathBuf>, kept: impl Into<PathBuf>) -> Golden {
        Golden { of_app: true, ..Golden::new(folder, kept) }
    }

    /// Draws `scene` for a window of `width` by `height` logical pixels on
    /// the calling thread and on each of `thread_counts` threads, and
    /// compares the pixels with the image named `name`. Every count must
    /// draw the same bytes as the first.
    pub fn check(
        &mut self,
        name: &str,
        scene: &Scene,
        (width, height): (f64, f64),
        thread_counts: &[usize],
    ) {
        self.check_with(name, thread_counts, |renderer, workers| {
            draw(scene, width, height, renderer, workers)
        });
    }

    /// As [`Golden::check`] for an image that `render` makes with the
    /// renderer and the workers it is given: several scenes drawn into
    /// one sheet, say.
    ///
    /// # Panics
    ///
    /// When a picture cannot be written.
    pub fn check_with(
        &mut self,
        name: &str,
        thread_counts: &[usize],
        render: impl Fn(&Renderer, &dyn TileWorkers) -> Picture,
    ) {
        let one = self.drawn(name, thread_counts, render);
        let path = self.folder.join(format!("{name}.png"));
        let kept = Kept::of(&self.kept, name);
        let said = if self.bless {
            // The same pixels in other bytes would be a change to review.
            if Picture::read(&path).ok().as_ref() != Some(&one) {
                write(&one, &path);
            }
            None
        } else {
            compared(&path, &one, &kept)
        };
        self.say(name, said, &one, &kept);
    }

    /// As [`Golden::check_with`] for an image of which only the checksum of
    /// its pixels is kept, in the line `name` of the file `file` (without
    /// its ending) in the folder.
    ///
    /// # Panics
    ///
    /// When the file or a picture cannot be written.
    pub fn check_sum_with(
        &mut self,
        file: &str,
        name: &str,
        thread_counts: &[usize],
        render: impl Fn(&Renderer, &dyn TileWorkers) -> Picture,
    ) {
        let one = self.drawn(name, thread_counts, render);
        let path = sums::at(&self.folder, file);
        let kept = Kept::of(&self.kept, name);
        let said = if self.bless {
            sums::write(&path, name, &one)
                .unwrap_or_else(|why| panic!("{}: {why}", path.display()));
            None
        } else {
            sums::compared(&path, name, &one).map(|wrong| {
                forget(&kept);
                write(&one, &kept.now);
                in_words(&wrong, &path, &kept)
            })
        };
        self.say(name, said, &one, &kept);
        if kept.now.is_file() {
            kept.keep_checksum_in(file)
                .unwrap_or_else(|why| panic!("{}: {why}", kept.sums.display()));
        }
    }

    /// The image `name` as one thread draws it, which each of
    /// `thread_counts` threads must too.
    fn drawn(
        &mut self,
        name: &str,
        thread_counts: &[usize],
        render: impl Fn(&Renderer, &dyn TileWorkers) -> Picture,
    ) -> Picture {
        let one = render(&self.renderer, &CallingThread);
        for &count in thread_counts {
            if render(&self.renderer, &Threads(count)) != one {
                self.unsteady.push(format!("{name}: {count} threads drew other bytes than one"));
            }
        }
        one
    }

    /// Notes what is `said` of the image `name` that differs, and leaves
    /// nothing in `kept` of one that does not, unless all are asked for.
    fn say(&mut self, name: &str, said: Option<String>, drawn: &Picture, kept: &Kept) {
        match said {
            Some(said) => self.differing.push((name.to_owned(), format!("{name}: {said}"))),
            None => {
                forget(kept);
                if self.keeps_all {
                    write(drawn, &kept.now);
                }
            }
        }
    }

    /// Ends the test.
    ///
    /// # Panics
    ///
    /// If any image failed to match, naming each.
    pub fn finish(self) {
        let kept = std::env::var_os(PICTURES).is_some_and(|value| value == KEEP);
        if let Some(failure) = self.failure(kept) {
            panic!("{failure}");
        }
    }

    /// Why the test fails, if it does. Where `kept`, somebody else looks at
    /// the pictures of an app that differ.
    fn failure(self, kept: bool) -> Option<String> {
        let mut failures = self.unsteady;
        if !(self.of_app && kept)
            && let Some((first, _)) = self.differing.first()
        {
            let how = match (self.of_app, self.differing.len()) {
                (false, _) => "DUKUI_BLESS=1 writes the images again".to_owned(),
                (true, 1) => format!("If that is right, `dukovo test --accept {first}` takes it."),
                (true, _) => "If that is right, `dukovo test --accept NAME` takes those whose \
                              names begin so, and `dukovo test --accept` all of them."
                    .to_owned(),
            };
            failures.extend(self.differing.into_iter().map(|(_, said)| said));
            failures.push(how);
        }
        (!failures.is_empty()).then(|| failures.join("\n"))
    }
}

/// Compares `drawn` with the picture in the file `path`, and if it is not
/// that one leaves it in `kept` and says so.
fn compared(path: &Path, drawn: &Picture, kept: &Kept) -> Option<String> {
    let before = Picture::read(path);
    let differs = match &before {
        Ok(before) => Some(Differs::between(before, drawn)?),
        Err(_) => None,
    };
    forget(kept);
    write(drawn, &kept.now);
    let line = |what: &str, path: &Path| format!("\n  {what:<8} {}", shown(path).display());
    let (was, now) = (line("before", path), line("now", &kept.now));
    Some(match (before, differs) {
        (Ok(_), Some(differs)) => {
            write(&differs.shown_on(drawn), &kept.differs);
            format!("{differs}{was}{now}{}", line("differs", &kept.differs))
        }
        (Err(why), _) if why.kind() != io::ErrorKind::NotFound => {
            format!("its picture does not read: {why}{was}{now}")
        }
        _ => format!("there is no picture of it yet{now}"),
    })
}

/// What is `wrong` with an image that `kept` has as it is drawn now, and whose
/// checksum is in the file `path`.
fn in_words(wrong: &Wrong, path: &Path, kept: &Kept) -> String {
    let path = shown(path).display();
    let said = match wrong {
        Wrong::New => "there is no checksum of it yet".to_owned(),
        Wrong::Unread(why) => format!("{path} does not read: {why}"),
        Wrong::Other(what) => format!(
            "{what}\n  before   only its checksum is kept, in {path}. For the picture, run this \
             test with {PICTURES}={ALL} on the commit before the change: it is left where this \
             one is."
        ),
    };
    format!("{said}\n  now      {}", shown(&kept.now).display())
}

/// Removes what an earlier run left in `kept`.
fn forget(kept: &Kept) {
    // A picture that stays is compared once more by whoever looks at it.
    let _ = kept.remove();
}

fn write(picture: &Picture, path: &Path) {
    picture.write(path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn panel(shade: u8) -> Picture {
        Picture { width: 2, height: 1, data: [shade, shade, shade, 255].repeat(2) }
    }

    #[test]
    fn a_sheet_sets_its_panels_in_rows_with_a_line_between() {
        let sheet = Picture::sheet(&[panel(1), panel(2), panel(3)], 2);
        assert_eq!((sheet.width, sheet.height), (2 * 2 + 3 * 4, 2 + 3 * 4));
        let at = |x: usize, y: usize| sheet.data[(y * usize::from(sheet.width) + x) * 4];
        assert_eq!((at(4, 4), at(10, 4), at(4, 9)), (1, 2, 3));
        assert_eq!(at(0, 0), 0x80);
        assert_eq!(at(6, 4), 0x80, "the line between two panels");
    }

    #[test]
    fn a_smaller_panel_sits_at_the_top_left_of_its_cell() {
        let big = Picture { width: 4, height: 2, data: [9, 9, 9, 255].repeat(8) };
        let sheet = Picture::sheet(&[big, panel(1)], 2);
        assert_eq!((sheet.width, sheet.height), (4 + 2 + 3 * 4, 2 + 2 * 4));
        let at = |x: usize, y: usize| sheet.data[(y * usize::from(sheet.width) + x) * 4];
        assert_eq!((at(4, 4), at(12, 4)), (9, 1));
        assert_eq!(at(12, 5), 0x80, "under the smaller panel");
    }

    /// Folders of a test's own: of its images, and of what it leaves.
    fn folders(name: &str) -> (PathBuf, PathBuf) {
        let all = std::env::temp_dir().join(format!("dukui-golden-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&all);
        (all.join("tests"), all.join("kept"))
    }

    /// Why a test of an app's that draws `pictures` fails.
    fn failure(folders: &(PathBuf, PathBuf), pictures: &[(&str, u8)], kept: bool) -> String {
        let mut golden = Golden::of_app(&folders.0, &folders.1);
        for (name, shade) in pictures {
            golden.check_with(name, &[], |_, _| panel(*shade));
        }
        golden.failure(kept).unwrap_or_default()
    }

    #[test]
    fn a_picture_that_differs_is_left_beside_what_differs_until_it_matches() {
        let folders = folders("differs");
        let (before, now) = (folders.0.join("row.png"), folders.1.join("row.png"));
        let differs = folders.1.join("row.differs.png");
        panel(1).write(&before).unwrap();
        assert_eq!(failure(&folders, &[("row", 1)], false), "");
        assert_eq!(
            failure(&folders, &[("row", 200)], false),
            format!(
                "row: 1 place, 100 percent\n  before   {}\n  now      {}\n  differs  {}\nIf that \
                 is right, `dukovo test --accept row` takes it.",
                before.display(),
                now.display(),
                differs.display()
            )
        );
        assert_eq!(Picture::read(&now).unwrap(), panel(200));
        assert!(differs.is_file());
        assert_eq!(failure(&folders, &[("row", 1)], false), "");
        assert!(!now.exists() && !differs.exists(), "it is as it was again");
        fs::remove_dir_all(folders.0.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_picture_there_is_none_of_fails_and_is_not_written_beside_the_test() {
        let folders = folders("missing");
        let said = failure(&folders, &[("row", 1), ("row-light", 2)], false);
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines[0], "row: there is no picture of it yet");
        assert_eq!(lines[1], format!("  now      {}", folders.1.join("row.png").display()));
        assert_eq!(lines[2], "row-light: there is no picture of it yet");
        assert!(lines[4].ends_with("`dukovo test --accept` all of them."), "{said}");
        assert!(!folders.0.exists());
        fs::create_dir_all(&folders.0).unwrap();
        fs::write(folders.0.join("row.png"), "version https://git-lfs.github.com").unwrap();
        let said = failure(&folders, &[("row", 1)], false);
        assert!(said.starts_with("row: its picture does not read: "), "{said}");
        fs::remove_dir_all(folders.0.parent().unwrap()).unwrap();
    }

    #[test]
    fn pictures_somebody_else_looks_at_are_left_and_fail_no_test() {
        let folders = folders("kept");
        assert_eq!(failure(&folders, &[("row", 1)], true), "");
        assert!(folders.1.join("row.png").is_file());
        // A picture that is drawn in two ways is wrong whoever looks.
        let mut golden = Golden::of_app(&folders.0, &folders.1);
        let shades = std::cell::Cell::new(0);
        golden.check_with("row", &[2], |_, _| {
            shades.set(shades.get() + 1);
            panel(shades.get())
        });
        assert_eq!(golden.failure(true).unwrap(), "row: 2 threads drew other bytes than one");
        fs::remove_dir_all(folders.0.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_blessing_leaves_a_file_with_the_same_pixels_as_it_is() {
        let folders = folders("blessed");
        let path = folders.0.join("row.png");
        let same = Picture { width: 2, height: 1, data: panel(1).data };
        fs::create_dir_all(&folders.0).unwrap();
        save(&path, (2, 1), &same.data).unwrap();
        let before = fs::read(&path).unwrap();
        let bless = |shade| {
            let mut golden = Golden::new(&folders.0, &folders.1);
            golden.bless = true;
            golden.check_with("row", &[], |_, _| panel(shade));
            golden.finish();
        };
        bless(1);
        assert_eq!(fs::read(&path).unwrap(), before);
        bless(2);
        assert_eq!(Picture::read(&path).unwrap(), panel(2));
        fs::remove_dir_all(folders.0.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_picture_kept_as_a_checksum_fails_by_one_pixel_and_says_how_to_see_it() {
        let folders = folders("sums");
        let run = |bless, shade, keeps_all| {
            let mut golden = Golden::new(&folders.0, &folders.1);
            (golden.bless, golden.keeps_all) = (bless, keeps_all);
            golden.check_sum_with("row", "row@2x", &[], |_, _| panel(shade));
            golden.failure(false).unwrap_or_default()
        };
        let now = folders.1.join("row@2x.png");
        assert!(run(false, 1, false).starts_with("row@2x: there is no checksum of it yet\n"));
        assert_eq!(Picture::read(&now).unwrap(), panel(1));

        assert_eq!(run(true, 1, false), "");
        assert_eq!(run(false, 1, false), "");
        assert!(!now.exists(), "it is as it was");
        assert_eq!(Kept::of(&folders.1, "row@2x").checksum_in().unwrap(), None);
        let said = run(false, 2, false);
        assert!(said.starts_with("row@2x: some of its 2 by 1 pixels are others\n"), "{said}");
        assert!(said.contains("DUKUI_PICTURES=all"), "{said}");
        assert!(said.contains(&format!("  now      {}", now.display())), "{said}");
        assert_eq!(Picture::read(&now).unwrap(), panel(2));
        let kept = Kept::of(&folders.1, "row@2x");
        assert_eq!(kept.checksum_in().unwrap().as_deref(), Some("row"), "for who takes it");

        assert_eq!(run(false, 1, true), "");
        assert_eq!(Picture::read(&now).unwrap(), panel(1), "it matches and was asked for");
        fs::remove_dir_all(folders.0.parent().unwrap()).unwrap();
    }
}
