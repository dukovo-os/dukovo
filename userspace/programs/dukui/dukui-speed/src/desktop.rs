// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop the rows run in: this program's folder holds a window server
//! with test input, and the apps. They come on a disk whose files anyone
//! may write, and the kernel shares a program's pages between the processes
//! that run it only where its file has no write bits (radix-files(7)), as
//! the system's own programs have none. So everything is copied to memory
//! first, which also leaves no row waiting for a disk.

use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

/// The window server's file beside this program.
const WINDOW_SERVER: &str = "windowd";

/// How long the console may take to come up, on a machine that has just
/// started.
const LENDER_PATIENCE: Duration = Duration::from_mins(2);

/// What a program's file may be used for: read and run, by anyone.
const PROGRAM_MODE: u32 = 0o555;

/// Runs this program again with `args` inside a desktop of its own, and
/// waits until both have ended.
///
/// # Errors
///
/// When the files cannot be copied, or the desktop does not start.
pub fn run(args: &[&str]) -> Result<ExitStatus, String> {
    let itself = std::env::current_exe().map_err(|why| format!("this program's path: {why}"))?;
    let (from, file) =
        itself.parent().zip(itself.file_name()).ok_or("this program is in no folder")?;
    let to = std::env::temp_dir().join(format!("dukui-speed-{}", std::process::id()));
    let ran = copy(from, &to).and_then(|()| {
        wait_for(Path::new(display::loan::SOCKET))?;
        let home = to.join("home");
        fs::create_dir(&home).map_err(|why| at(&home, &why))?;
        let server = to.join(WINDOW_SERVER);
        let status = Command::new(&server)
            .arg(to.join(file))
            .args(args)
            // Settings of a person's own would make the numbers theirs.
            .env("HOME", &home)
            .env_remove("XDG_CONFIG_HOME")
            .status();
        status.map_err(|why| at(&server, &why))
    });
    // The copies are in memory, and go when the machine restarts too.
    let _ = fs::remove_dir_all(&to);
    ran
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
