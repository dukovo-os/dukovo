// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The saver with a stand-in for notifyd, and what it writes.

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use settings_file::windows::PICTURE_FOLDER;

use super::*;

/// How long a test waits for the saver before it fails.
const PATIENCE: Duration = Duration::from_secs(20);

/// A picture of `size` whose pixels are red, green and blue of `color`, and
/// cover all.
fn pixels(size: (u32, u32), [red, green, blue]: [u8; 3]) -> Pixels {
    Pixels { size, bytes: [blue, green, red, 255].repeat((size.0 * size.1) as usize) }
}

/// The width, the height, the kind of pixels and the bytes of the PNG
/// `bytes`.
fn decoded(bytes: &[u8]) -> ((u32, u32), png::ColorType, Vec<u8>) {
    let mut reader = png::Decoder::new(io::Cursor::new(bytes)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    ((info.width, info.height), info.color_type, pixels)
}

#[test]
fn a_png_has_the_pixels_whole_and_transparency_only_where_there_is_some() {
    let opaque = encoded(&pixels((3, 2), [10, 20, 30])).unwrap();
    assert_eq!(decoded(&opaque), ((3, 2), png::ColorType::Rgb, [10, 20, 30].repeat(6)));
    // Half of a red that covers half, and nothing at all.
    let clear = Pixels { size: (2, 1), bytes: vec![0, 0, 128, 128, 0, 0, 0, 0] };
    let clear = encoded(&clear).unwrap();
    let expected = vec![255, 0, 0, 128, 0, 0, 0, 0];
    assert_eq!(decoded(&clear), ((2, 1), png::ColorType::Rgba, expected));
    assert!(encoded(&Pixels { size: (0, 0), bytes: Vec::new() }).is_err());
}

#[test]
fn the_small_picture_is_no_wider_than_480_and_no_more_bytes_than_notifyd_takes() {
    let of = |size: (u32, u32)| decoded(&small(pixels(size, [1, 2, 3])).unwrap()).0;
    assert_eq!(of((1920, 1080)), (480, 270));
    assert_eq!(of((200, 90)), (200, 90));
    assert_eq!(of((3000, 1)), (480, 1));
    // Noise does not get smaller, so a high picture of it does.
    let mut state = 1u32;
    let mut noise = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    let bytes = (0..480 * 1200).flat_map(|_| [noise(), noise(), noise(), 255]).collect();
    let noisy = small(Pixels { size: (480, 1200), bytes }).unwrap();
    assert!(noisy.len() <= PICTURE_MAX as usize);
    assert_eq!(decoded(&noisy).0, (240, 600));
}

#[test]
fn the_notification_says_what_was_saved_what_was_left_out_and_why_nothing_was() {
    let folder = std::env::temp_dir();
    let written = file::write(&folder, 0, b"picture", false).unwrap();
    written.delete().unwrap();
    let said = |left_out| notification(Ok(&written), left_out);
    let saved = said(0);
    assert_eq!((saved.title.as_str(), &saved.body), ("Picture saved", &written.name()));
    let actions: Vec<_> = saved.actions.iter().map(|action| action.label.as_str()).collect();
    assert_eq!(actions, ["Copy", "Delete"]);
    assert_eq!((saved.open.as_ref(), saved.check()), (None, Ok(())));
    assert!(said(1).body.ends_with("\n1 window was left out."));
    assert!(said(2).body.ends_with("\n2 windows were left out."));
    let full = notification(Err(&io::ErrorKind::StorageFull.into()), 0);
    assert_eq!(full.title, "Picture not saved");
    assert_eq!(full.body, "The disk is full. Copy it to paste it elsewhere.");
    let actions: Vec<_> = full.actions.iter().map(|action| action.label.as_str()).collect();
    assert_eq!(actions, ["Copy"]);
}

/// A stand-in for notifyd with one connection.
struct Notifyd {
    lines: BufReader<UnixStream>,
}

impl Notifyd {
    fn takes(listener: &UnixListener) -> Notifyd {
        let (stream, _) = listener.accept().unwrap();
        Notifyd { lines: BufReader::new(stream) }
    }

    fn request(&mut self) -> Request {
        let mut line = String::new();
        self.lines.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// The next notification and its picture, which is given `id`.
    fn sent(&mut self, id: u64) -> (Send, Vec<u8>) {
        let Request::Send(send) = self.request() else { panic!("no notification was sent") };
        let bytes = send.picture.map_or(0, |picture| picture.bytes);
        let mut picture = vec![0; bytes as usize];
        self.lines.read_exact(&mut picture).unwrap();
        self.tells(&Told::Id(id));
        (*send, picture)
    }

    fn tells(&mut self, told: &Told) {
        let mut line = serde_json::to_vec(told).unwrap();
        line.push(b'\n');
        self.lines.get_mut().write_all(&line).unwrap();
    }

    fn presses(&mut self, id: u64, action: &str) {
        let action = Some(action.to_owned());
        self.tells(&Told::Answer(Answer { id, action, ..Answer::default() }));
    }
}

/// A home folder for the test `name`, with notifyd's socket in it.
fn home(name: &str) -> (PathBuf, UnixListener) {
    let home = std::env::temp_dir().join(format!("windowd-{name}-{}", std::process::id()));
    // A run before may have left one of the same number.
    let _ = fs::remove_dir_all(&home);
    fs::create_dir(&home).unwrap();
    let listener = UnixListener::bind(home.join("socket")).unwrap();
    (home, listener)
}

/// What the thread says until `wanted` finds what it looks for.
fn hears<T>(saver: &mut Saver, wanted: impl Fn(Heard) -> Option<T>) -> T {
    loop {
        let mut fds = [PollFd::new(saver.waited_on(), libc::POLLIN)];
        assert_eq!(poll(&mut fds, Some(PATIENCE)).unwrap(), 1, "nothing was said");
        if let Some(found) = saver.heard().into_iter().find_map(&wanted) {
            return found;
        }
    }
}

fn copied(saver: &mut Saver) -> Png {
    hears(saver, |heard| match heard {
        Heard::Copied(png) => Some(png),
        _ => None,
    })
}

/// Has `taken` made and its file written, as once it stands small no more:
/// how it was made, and where the file is.
fn saves(saver: &mut Saver, taken: Taken) -> (Made, Option<PathBuf>) {
    assert!(saver.save(taken));
    let made = hears(saver, |heard| match heard {
        Heard::Made(made) => Some(made),
        _ => None,
    });
    saver.write(made.number);
    let path = hears(saver, |heard| match heard {
        Heard::Written(number, path) if number == made.number => Some(path),
        _ => None,
    });
    (made, path)
}

fn files(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect()
}

#[test]
fn a_picture_is_on_no_disk_before_that_is_asked_for_or_the_next_comes() {
    // Nobody hears the notifications: the socket is gone.
    let (home, listener) = home("holds");
    drop(listener);
    fs::remove_file(home.join("socket")).unwrap();
    let mut saver = Saver::start(home.clone(), home.join("socket"), false).unwrap();
    let taken = || Taken { pixels: pixels((4, 4), [1; 3]), left_out: 0, folder: "~/shots".into() };
    assert!(saver.save(taken()));
    let is_made = |heard| matches!(heard, Heard::Made(_)).then_some(());
    hears(&mut saver, is_made);
    // The number of another has nothing written.
    saver.write(7);
    assert!(!home.join("shots").exists());
    assert!(saver.save(taken()));
    hears(&mut saver, is_made);
    assert_eq!(files(&home.join("shots")).len(), 1);
    assert!(saver.finish());
    assert_eq!(files(&home.join("shots")).len(), 2);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn the_end_of_the_desktop_waits_for_the_pictures_that_are_not_saved_yet() {
    // Nobody hears the notifications: the socket is gone.
    let (home, listener) = home("finish");
    drop(listener);
    fs::remove_file(home.join("socket")).unwrap();
    let mut saver = Saver::start(home.clone(), home.join("socket"), false).unwrap();
    for shade in [1, 2] {
        let pixels = pixels((640, 480), [shade; 3]);
        assert!(saver.save(Taken { pixels, left_out: 0, folder: "~/shots".into() }));
    }
    assert!(saver.finish());
    assert_eq!(files(&home.join("shots")).len(), 2);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_picture_is_copied_and_saved_and_its_buttons_copy_it_again_and_delete_it() {
    let (home, listener) = home("buttons");
    let mut saver = Saver::start(home.clone(), home.join("socket"), false).unwrap();
    let taken = Taken {
        pixels: pixels((600, 10), [9, 8, 7]),
        left_out: 2,
        folder: PICTURE_FOLDER.to_owned(),
    };
    let (made, path) = saves(&mut saver, taken.clone());
    let png = made.png;
    assert_eq!((decoded(&png).0, made.size), ((600, 10), (600, 10)));
    assert_eq!(path.as_ref(), Some(&made.path), "where it was said to be");
    let mut notifyd = Notifyd::takes(&listener);
    assert_eq!(notifyd.request(), Request::Answers);
    let (sent, small) = notifyd.sent(7);
    assert_eq!(decoded(&small).0, (480, 8));
    assert!(sent.body.ends_with("2 windows were left out."), "{}", sent.body);
    let folder = home.join("pictures/screenshots");
    let [file] = &files(&folder)[..] else { panic!("not one file") };
    assert_eq!(fs::read(file).unwrap(), **png);
    notifyd.presses(7, "copy");
    assert_eq!(copied(&mut saver), png);
    // Another notification's buttons are not this one's.
    notifyd.presses(8, "delete");
    notifyd.presses(7, "copy");
    copied(&mut saver);
    assert!(file.exists());
    notifyd.presses(7, "delete");
    // The file is gone by the time the next press is answered.
    notifyd.presses(7, "copy");
    let (told, _) = notifyd.sent(9);
    assert_eq!(told.title, "Picture not copied");
    assert!(files(&folder).is_empty());
    // One that was closed has no buttons any more.
    saves(&mut saver, taken);
    notifyd.sent(10);
    notifyd.tells(&Told::Closed { id: 10, key: None });
    notifyd.presses(10, "delete");
    let next =
        Taken { pixels: pixels((1, 1), [0; 3]), left_out: 0, folder: PICTURE_FOLDER.to_owned() };
    saves(&mut saver, next);
    notifyd.sent(11);
    assert_eq!(files(&folder).len(), 2);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_picture_that_cannot_be_saved_is_copied_and_the_notification_says_why() {
    let (home, listener) = home("refused");
    fs::write(home.join("file"), "").unwrap();
    // Root saves nowhere below a folder that others may write in.
    for (as_root, folder, why) in [
        (false, "~/file", "The file could not be written"),
        (true, "~/pictures", "The folder is not yours to write in."),
    ] {
        let mut saver = Saver::start(home.clone(), home.join("socket"), as_root).unwrap();
        let taken =
            Taken { pixels: pixels((4, 4), [1; 3]), left_out: 0, folder: folder.to_owned() };
        let (made, path) = saves(&mut saver, taken);
        assert_eq!((decoded(&made.png).0, path), ((4, 4), None));
        let mut notifyd = Notifyd::takes(&listener);
        notifyd.request();
        let (sent, _) = notifyd.sent(1);
        assert_eq!(sent.title, "Picture not saved");
        assert!(sent.body.starts_with(why), "{}", sent.body);
        // Something else may be on the clipboard by then.
        notifyd.presses(1, "copy");
        assert_eq!(copied(&mut saver), made.png);
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn of_the_pictures_that_cannot_be_saved_the_last_few_are_kept_to_be_copied() {
    let (home, listener) = home("unsaved");
    fs::write(home.join("file"), "").unwrap();
    let mut saver = Saver::start(home.clone(), home.join("socket"), false).unwrap();
    let mut notifyd = None;
    let pngs: Vec<Png> = (0..=UNSAVED_MOST as u8)
        .map(|at| {
            let pixels = pixels((4, 4), [at; 3]);
            let (made, _) =
                saves(&mut saver, Taken { pixels, left_out: 0, folder: "~/file".into() });
            let notifyd = notifyd.get_or_insert_with(|| {
                let mut notifyd = Notifyd::takes(&listener);
                notifyd.request();
                notifyd
            });
            notifyd.sent(u64::from(at));
            made.png
        })
        .collect();
    let mut notifyd = notifyd.unwrap();
    notifyd.presses(1, "copy");
    assert_eq!(copied(&mut saver), pngs[1]);
    notifyd.presses(0, "copy");
    let (told, _) = notifyd.sent(99);
    assert_eq!(told.title, "Picture not copied");
    fs::remove_dir_all(home).unwrap();
}
