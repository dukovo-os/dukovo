// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The icon of an app, for whatever shows apps on the desktop: desktopd and
//! Settings.
//!
//! [`fetch`] asks bundled(8) for a bundle's picture, which comes as a file
//! that is open, and [`read`] reads one of the system's. [`developed`] puts
//! the wrench on the icon of an app that runs from its developer's folder
//! (ADR 1244). Whether an app is one is [`launchers::is_developed`]'s to
//! say, by its ID, and never the app's.
#![forbid(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use dukui::layout::layout;
use dukui::prelude::*;
use settings_file::bytes_within;
use sysapi::deadline::Deadline;

/// The wrench of an app that runs from its developer's folder, in the
/// system's set.
pub const WRENCH: &str = "developing";

/// The most bytes of an icon: an SVG of a few hundred shapes has a tenth.
const MOST: u64 = 1024 * 1024;

/// The most characters shown of why bundled gave none.
const SAID_MOST: usize = 200;

/// How long bundled has to answer.
const WAIT: Duration = Duration::from_secs(5);

/// How much of the icon's side the wrench has.
const SHARE: f64 = 0.52;

/// How far the wrench stands out of the icon's corner, so that it is seen
/// as on the icon and not as a part of it.
const OUT: f64 = 3.0;

/// The bytes of the icon `file` of the bundle's launcher `id`, both as the
/// list has them, asked of bundled at `socket`.
///
/// # Errors
///
/// When bundled cannot be reached or refuses, and when what it gives is no
/// file of at most a megabyte.
pub fn fetch(socket: &Path, id: &str, file: &str) -> io::Result<Vec<u8>> {
    let stream = UnixStream::connect(socket)?;
    let mut asked = Deadline::new(&stream, WAIT)?;
    asked.write_all(launchers::icon_request(id, file).as_bytes())?;
    let mut answer = Vec::new();
    let mut descriptors: Vec<OwnedFd> = Vec::new();
    while !answer.ends_with(b"\n") && answer.len() < launchers::LINE_MAX {
        let mut buffer = [0; 512];
        let read = asked.receive_with_fds(&mut buffer, &mut descriptors, 1)?;
        if read == 0 {
            break;
        }
        answer.extend_from_slice(&buffer[..read]);
    }
    match descriptors.pop() {
        Some(icon) if answer.starts_with(b"ok ") => bytes_within(File::from(icon), MOST),
        _ => {
            let said = String::from_utf8_lossy(&answer);
            let said: String = said.chars().filter(|c| !c.is_control()).take(SAID_MOST).collect();
            Err(io::Error::other(format!("bundled gave no icon: {said}")))
        }
    }
}

/// The bytes of the icon at `path`, of a launcher of the system's.
///
/// # Errors
///
/// When it is no file of at most a megabyte.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    // A named pipe there is not waited for.
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    bytes_within(file, MOST)
}

/// `icon`, which is `size` across, with the wrench at its bottom corner,
/// where the text ends. It takes the room that `icon` alone does.
#[must_use]
pub fn developed<C: Commands>(icon: Element<C>, size: f64) -> Element<C> {
    let side = Length::Fixed((size * SHARE).round());
    let wrench = dukui::icon::decorative(WRENCH).width(side).height(side);
    layout(Corner, [icon.key("icon"), wrench.key("wrench")])
}

/// The first of two children, with the second over its corner.
struct Corner;

impl Layout for Corner {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        children.measure(0, room)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let icon = bounds.size;
        children.place(0, Point::new(0.0, 0.0), icon);
        let wrench = children.measure(1, Constraints::loose(icon));
        let at = Point::new(icon.width - wrench.width + OUT, icon.height - wrench.height + OUT);
        children.place(1, at, wrench);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{BufRead, BufReader};
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::thread;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("app-icon-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Answers one request with `answer` and the descriptor of `file`.
    fn serve(socket: &Path, answer: &'static [u8], file: Option<PathBuf>) -> Vec<u8> {
        let listener = UnixListener::bind(socket).unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            assert_eq!(request, "launcher-icon\ta/x\ticon.svg\n");
            let file = file.map(|path| File::open(path).unwrap());
            let descriptors: Vec<_> = file.iter().map(File::as_fd).collect();
            sysapi::net::send_with_fds(&stream, answer, &descriptors).unwrap();
        });
        let got = fetch(socket, "a/x", "icon.svg");
        server.join().unwrap();
        fs::remove_file(socket).unwrap();
        got.unwrap_or_else(|why| why.to_string().into_bytes())
    }

    #[test]
    fn an_icon_comes_by_its_descriptor_and_only_as_a_file_within_the_bound() {
        let folder = folder("icon");
        let socket = folder.join("socket");
        let icon = folder.join("icon.svg");
        fs::write(&icon, "<svg/>").unwrap();
        let ok = b"ok the icon of a/x\n";
        assert_eq!(serve(&socket, ok, Some(icon.clone())), b"<svg/>");
        assert_eq!(read(&icon).unwrap(), b"<svg/>");
        let refused = serve(&socket, b"error no such launcher\n", None);
        assert!(String::from_utf8_lossy(&refused).contains("no such launcher"));
        let not_a_file = serve(&socket, ok, Some(folder.clone()));
        assert!(String::from_utf8_lossy(&not_a_file).contains("not a file"));
        fs::write(&icon, vec![b' '; usize::try_from(MOST).unwrap() + 1]).unwrap();
        let long = serve(&socket, ok, Some(icon.clone()));
        assert!(String::from_utf8_lossy(&long).contains("more than"));
        assert!(read(&icon).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
