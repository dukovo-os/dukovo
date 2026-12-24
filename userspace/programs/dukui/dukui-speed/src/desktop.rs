// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop the rows run in: this program's folder holds a window server
//! with test input, and the apps. They come on a disk whose files anyone
//! may write, and the kernel shares a program's pages between the processes
//! that run it only where its file has no write bits (radix-files(7)), as
//! the system's own programs have none. So everything is copied to memory
//! first, which also leaves no row waiting for a disk.
//!
//! The desktop has a home folder of its own, so that nobody's settings make
//! the numbers theirs. What is set there is the screens' scale, when it is
//! asked for, and that no desktopd runs: a row that has one says so
//! ([`crate::shell`]).

use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

use dukui_speed::places;
use serde_json::{Map, Value, json};

use crate::shell;

/// The window server's file beside this program.
const WINDOW_SERVER: &str = "windowd";

/// How long the console may take to come up, on a machine that has just
/// started.
const LENDER_PATIENCE: Duration = Duration::from_mins(2);

/// Where the kernel says what cards and screens there are (radix-sysfs(5)).
const SCREENS: &str = "/kernel/class/display/state";

/// What a program's file may be used for: read and run, by anyone.
const PROGRAM_MODE: u32 = 0o555;

/// The scale that `words` begin with, as `scale=N`, and the words after it.
///
/// # Errors
///
/// When N is not a scale of windowd.json(5) that is a whole number.
pub fn scale<'a, 'w>(words: &'a [&'w str]) -> Result<(Option<u8>, &'a [&'w str]), String> {
    let Some((value, rest)) =
        words.split_first().and_then(|(word, rest)| Some((word.strip_prefix("scale=")?, rest)))
    else {
        return Ok((None, words));
    };
    match value.parse() {
        Ok(scale @ 1..=4) => Ok((Some(scale), rest)),
        _ => Err(format!("`scale={value}` is not a scale from 1 to 4")),
    }
}

/// Runs this program again with `args` inside a desktop of its own, whose
/// screens draw at `scale` if one is given, and waits until both have ended.
/// A row's desktopd is the one of the folder `apps`.
///
/// # Errors
///
/// When the files cannot be copied, or the desktop does not start.
pub fn run(args: &[&str], scale: Option<u8>, apps: &str) -> Result<ExitStatus, String> {
    let itself = std::env::current_exe().map_err(|why| format!("this program's path: {why}"))?;
    let (from, file) =
        itself.parent().zip(itself.file_name()).ok_or("this program is in no folder")?;
    let to = std::env::temp_dir().join(format!("dukui-speed-{}", std::process::id()));
    let ran = copy(from, &to).and_then(|()| {
        wait_for(Path::new(display::loan::SOCKET))?;
        let home = to.join("home");
        fs::create_dir(&home).map_err(|why| at(&home, &why))?;
        write_settings(&home, scale)?;
        let server = to.join(WINDOW_SERVER);
        let status = Command::new(&server)
            .arg(to.join(file))
            .args(args)
            // Settings of a person's own would make the numbers theirs.
            .env("HOME", &home)
            .env_remove("XDG_CONFIG_HOME")
            .env(shell::PROGRAM_IS, shell::program(&to.join(apps)))
            // For the desktop, which the window server starts; the apps
            // are each told their own.
            .env("DUKUI_MEASURE", places::frames(&home))
            .status();
        status.map_err(|why| at(&server, &why))
    });
    // The copies are in memory, and go when the machine restarts too.
    let _ = fs::remove_dir_all(&to);
    ran
}

/// Writes the windowd.json(5) of the home folder `home`: no desktopd, and
/// for every screen with a monitor the scale `scale`, if one is given.
fn write_settings(home: &Path, scale: Option<u8>) -> Result<(), String> {
    let (part, hidden) = shell::part(false);
    let mut settings = Map::from_iter([(part.to_owned(), hidden)]);
    if let Some(scale) = scale {
        let state = fs::read_to_string(SCREENS).map_err(|why| format!("{SCREENS}: {why}"))?;
        let screens = scaled(&state, scale).ok_or_else(|| format!("{SCREENS} names no screen"))?;
        settings.insert("screens".to_owned(), screens);
    }
    let folder = home.join(".config");
    fs::create_dir(&folder).map_err(|why| at(&folder, &why))?;
    let file = folder.join("windowd.json");
    fs::write(&file, Value::Object(settings).to_string()).map_err(|why| at(&file, &why))
}

/// The settings' `screens` that give each plugged screen of `state` the
/// scale `scale`. A screen is called by its card's name and its place on the
/// card, as `virtio0/0`. None without a screen.
fn scaled(state: &str, scale: u8) -> Option<Value> {
    let word = |line: &'_ str, key: &str| -> Option<String> {
        line.split(' ')
            .find_map(|word| word.strip_prefix(key)?.strip_prefix('='))
            .map(str::to_owned)
    };
    let card_name = |number: &str| {
        let of_card = |line: &&str| line.starts_with(&format!("card {number} "));
        word(state.lines().find(of_card)?, "name")
    };
    let screens: Map<String, Value> = state
        .lines()
        .filter(|line| line.starts_with("screen ") && word(line, "plugged").as_deref() == Some("1"))
        .filter_map(|line| {
            let (card, index) = (word(line, "card")?, word(line, "index")?);
            Some((format!("{}/{index}", card_name(&card)?), json!({ "scale": scale })))
        })
        .collect();
    (!screens.is_empty()).then_some(Value::Object(screens))
}

/// Copies every file of the folder `from` and of the folders in it to the
/// new folder `to`, as programs that nobody may write.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir(to).map_err(|why| at(to, &why))?;
    let entries = fs::read_dir(from).map_err(|why| at(from, &why))?;
    let mut paths: Vec<(PathBuf, OsString)> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|why| at(from, &why))?;
        paths.push((entry.path(), entry.file_name()));
    }
    for (path, name) in paths {
        let copied = to.join(name);
        if path.is_dir() {
            copy(&path, &copied)?;
        } else {
            fs::copy(&path, &copied).map_err(|why| at(&path, &why))?;
            fs::set_permissions(&copied, Permissions::from_mode(PROGRAM_MODE))
                .map_err(|why| at(&copied, &why))?;
        }
    }
    Ok(())
}

fn wait_for(socket: &Path) -> Result<(), String> {
    let until = Instant::now() + LENDER_PATIENCE;
    while !socket.exists() {
        if Instant::now() >= until {
            return Err(format!("the console lends no screen at {}", socket.display()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn at(path: &Path, why: &std::io::Error) -> String {
    format!("{}: {why}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_is_taken_from_the_head_of_the_words() {
        assert_eq!(scale(&["scale=2", "timed"]), Ok((Some(2), &["timed"][..])));
        assert_eq!(scale(&["timed"]), Ok((None, &["timed"][..])));
        assert!(scale(&["scale=0"]).is_err() && scale(&["scale=big"]).is_err());
    }

    #[test]
    fn each_screen_with_a_monitor_is_given_the_scale() {
        let state = "front log\n\
            card 5 name=virtio0 kind=virtio model=Virtio graphics card\n\
            screen 8 card=5 index=0 plugged=1 pipe=6 maker=RHT name=QEMU Monitor\n\
            screen 9 card=5 index=1 plugged=0 pipe=0 maker= name=\n";
        assert_eq!(scaled(state, 2), Some(json!({ "virtio0/0": { "scale": 2 } })));
        assert_eq!(scaled("front log\n", 2), None);
    }

    #[test]
    fn the_copies_are_whole_and_nobody_may_write_them() {
        let folder = std::env::temp_dir().join(format!("speed-copy-{}", std::process::id()));
        let (from, to) = (folder.join("from"), folder.join("to"));
        fs::create_dir_all(from.join("measured")).unwrap();
        fs::write(from.join("windowd"), "server").unwrap();
        fs::write(from.join("measured/speed-notes"), "notes").unwrap();
        copy(&from, &to).unwrap();
        for (file, holds) in [("windowd", "server"), ("measured/speed-notes", "notes")] {
            assert_eq!(fs::read_to_string(to.join(file)).unwrap(), holds);
            let mode = fs::metadata(to.join(file)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, PROGRAM_MODE, "{file}");
        }
        assert!(
            copy(&from, &to).unwrap_err().contains("to: "),
            "a copy is never made over another"
        );
        fs::remove_dir_all(&folder).unwrap();
    }
}
