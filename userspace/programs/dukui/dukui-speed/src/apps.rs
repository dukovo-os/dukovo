// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A person with [`APPS`] apps installed, which the desktop's rows need and
//! a test machine has not: this answers the desktop in bundled(8)'s place,
//! with the list and with each app's icon, as `launchers` writes them.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use launchers::Launcher;
use sysapi::deadline::Deadline;

/// How many apps there are: as many as the design holds the Super menu to.
pub const APPS: usize = FIRST.len() * SECOND.len();

/// An app is called by one word of each.
const FIRST: [&str; 25] = [
    "Amber", "Birch", "Copper", "Dawn", "Echo", "Fern", "Granite", "Harbor", "Indigo", "Juniper",
    "Kite", "Lantern", "Maple", "North", "Opal", "Pine", "Quartz", "River", "Sable", "Timber",
    "Umber", "Violet", "Willow", "Yarrow", "Zephyr",
];
const SECOND: [&str; 20] = [
    "Atlas", "Board", "Calendar", "Draw", "Editor", "Files", "Garden", "Hub", "Ledger", "Mail",
    "Music", "Notes", "Paint", "Reader", "Studio", "Tasks", "Viewer", "Weather", "Workshop",
    "Zone",
];

/// How long a request may take to come and its answer to go.
const WAIT: Duration = Duration::from_secs(5);

/// The longest request: an app's ID and its icon's path.
const REQUEST_MOST: u64 = 1024;

/// Answers at `socket` from here on, until this program ends. An icon's
/// file is made in the folder `icons` as it is asked for.
///
/// # Errors
///
/// When there can be no such socket or folder.
pub fn serve(socket: &Path, icons: PathBuf) -> Result<(), String> {
    let failed = |why: io::Error| format!("{}: {why}", socket.display());
    fs::create_dir_all(&icons).map_err(|why| format!("{}: {why}", icons.display()))?;
    let listener = UnixListener::bind(socket).map_err(failed)?;
    let serving = move || {
        // The desktop that has the list reads on for the next one, which
        // never comes. One desktop runs at a time.
        let mut follows = None;
        for asked in listener.incoming() {
            // A desktop that ended while it asked says nothing about the
            // next one, and an icon it did not get it says in the log.
            if let Ok(stream) = asked
                && answer(&stream, &icons).unwrap_or(false)
            {
                follows = Some(stream);
            }
        }
        drop(follows);
    };
    std::thread::Builder::new().name("apps".into()).spawn(serving).map(drop).map_err(failed)
}

/// Answers the one request of `stream`. Returns whether the asker follows
/// the list.
fn answer(stream: &UnixStream, icons: &Path) -> io::Result<bool> {
    let mut request = String::new();
    BufReader::new(Deadline::new(stream, WAIT)?.take(REQUEST_MOST)).read_line(&mut request)?;
    let mut answer = Deadline::new(stream, WAIT)?;
    let words: Vec<&str> = request.trim_end().split('\t').collect();
    match words[..] {
        ["launchers", _, "follow"] => {
            let apps: Vec<Launcher> = (0..APPS).map(app).collect();
            answer.write_all(&launchers::write(&apps)).map(|()| true)
        }
        ["launcher-icon", id, _] => {
            let number = (0..APPS).find(|&number| app(number).id == id);
            let number = number.ok_or(io::ErrorKind::NotFound)?;
            let path = icons.join(format!("{number}.svg"));
            fs::write(&path, icon(number))?;
            let icon = File::open(path)?;
            answer.send_with_fds(b"ok icon\n", &[icon.as_fd()]).map(|()| false)
        }
        _ => Err(io::ErrorKind::InvalidInput.into()),
    }
}

/// The bundle that the app `number` is of.
pub fn bundle(number: usize) -> String {
    let (first, second) = (FIRST[number / SECOND.len()], SECOND[number % SECOND.len()]);
    format!("org.example.{}.{}", first.to_lowercase(), second.to_lowercase())
}

/// The app `number` of the person's.
fn app(number: usize) -> Launcher {
    let (first, second) = (FIRST[number / SECOND.len()], SECOND[number % SECOND.len()]);
    Launcher {
        id: format!("{}/main", bundle(number)),
        name: format!("{first} {second}"),
        summary: format!("{second} for everything {first} people do"),
        keywords: vec![second.to_lowercase(), format!("{}-app", first.to_lowercase())],
        icon: "resources/icon.svg".into(),
        listed: true,
        publisher: format!("{first} Works"),
        version: "1.0.0".into(),
        ..Launcher::default()
    }
}

/// The icon of the app `number`: a plate in the color of its first word and
/// a mark in the shape of its second, of about as many paths as an app's.
fn icon(number: usize) -> String {
    let (hue, shape) = (number / SECOND.len(), number % SECOND.len());
    let channel = |by: usize| 40 + (hue * by + 60) % 180;
    let plate = format!("#{:02x}{:02x}{:02x}", channel(37), channel(71), channel(113));
    let mut marks = String::new();
    for mark in 0..=shape % 5 {
        let (x, y, r) = (12 + 7 * mark, 20 + 3 * mark, 5 + shape / 2);
        marks += &format!("<circle cx='{x}' cy='{y}' r='{r}' fill='#fff' fill-opacity='0.6'/>");
    }
    let (up, down) = (18 + shape, 44 - shape);
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 48 48' width='48' height='48'>\
         <rect x='2' y='2' width='44' height='44' rx='10' fill='{plate}'/>{marks}\
         <path d='M10 38 C 18 {up} 30 {down} 38 38 Z' fill='#fff'/></svg>\n"
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use desktopd::apps::fetch_icon;

    use super::*;

    /// An empty folder of the test `name`'s own.
    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("dukui-speed-apps-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_desktop_reads_five_hundred_apps_each_with_an_id_of_its_own() {
        let folder = folder("list");
        let socket = folder.join("socket");
        serve(&socket, folder.join("icons")).unwrap();
        let mut asked = UnixStream::connect(&socket).unwrap();
        asked.write_all(launchers::request(0, true).as_bytes()).unwrap();
        let list = launchers::read(&mut BufReader::new(asked)).unwrap().unwrap();
        assert_eq!((list.len(), APPS), (500, 500));
        assert_eq!(list.iter().map(|app| &app.id).collect::<BTreeSet<_>>().len(), APPS);
        assert!(list.iter().all(|app| launchers::check_id(&app.id).is_ok() && app.listed));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn each_app_has_an_icon_that_the_desktop_can_draw() {
        let folder = folder("icon");
        let socket = folder.join("socket");
        serve(&socket, folder.join("icons")).unwrap();
        let mut icons = BTreeSet::new();
        for number in [0, 7, APPS - 1] {
            let app = app(number);
            let bytes = fetch_icon(&socket, &app.id, &app.icon).unwrap();
            dukui::image::Image::decode_within(&bytes, 48, 48).unwrap();
            icons.insert(bytes);
        }
        assert_eq!(icons.len(), 3);
        assert!(fetch_icon(&socket, "org.example.none/main", "icon.svg").is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
