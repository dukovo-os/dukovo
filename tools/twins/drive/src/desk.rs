// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop the rows are played on: the input devices, labwc, and the
//! relay between the twins and it.
//!
//! libinput takes a device only if udev's database says what it is, and no
//! udev runs, so the database's files of the two devices are written here,
//! before labwc starts and looks for them. The graphics card's is
//! linux-bench's (`tools/linux-bench/src/desktop.rs`).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use wire_times::{Relay, Watch};

use crate::hand::Hand;

/// Where the programs of the desktop meet.
pub const RUNTIME: &str = "/run/user";

/// The socket labwc listens at, the first it takes.
const SERVER: &str = "wayland-0";

const LABWC: &str = "/usr/bin/labwc";
const CONFIG: &str = "/run/twins/labwc";
const LABWC_LOG: &str = "/tmp/labwc.log";

/// udev's database, a file for each device by its number.
const UDEV_DATA: &str = "/run/udev/data";

/// How long a device or labwc's socket may take to show up.
const PATIENCE: Duration = Duration::from_secs(60);

/// Windows open in the middle of the screen, over the pointer's first place,
/// and Super with the left button drags the nearest corner of the window
/// under it.
const RC: &str = r#"<?xml version="1.0"?>
<labwc_config>
  <placement><policy>center</policy></placement>
  <mouse>
    <default/>
    <context name="Frame">
      <mousebind button="W-Left" action="Drag"><action name="Resize"/></mousebind>
    </context>
  </mouse>
</labwc_config>
"#;

/// udev's properties of the keyboard and of the pointer.
const KEYBOARD: &str = "E:ID_INPUT=1\nE:ID_INPUT_KEY=1\nE:ID_INPUT_KEYBOARD=1\n";
const POINTER: &str = "E:ID_INPUT=1\nE:ID_INPUT_MOUSE=1\n";

/// The desktop, which ends with this.
#[derive(Debug)]
pub struct Desk {
    pub hand: Hand,
    /// The relay between the twins and labwc.
    pub watch: Watch,
    /// The socket the twins connect to.
    pub socket: PathBuf,
    /// The screen's size in pixels.
    pub screen: (i32, i32),
    labwc: Child,
}

impl Desk {
    /// Makes the input devices, starts labwc and puts the relay before it.
    pub fn open() -> Result<Desk, String> {
        let (screen, card) = screen()?;
        println!("twin-drive: screen {}x{}, of the driver {card}", screen.0, screen.1);
        let hand = Hand::new(screen.0, screen.1)?;
        describe(&hand.keyboard.sysfs_name().map_err(|why| why.to_string())?, KEYBOARD)?;
        describe(&hand.pointer.sysfs_name().map_err(|why| why.to_string())?, POINTER)?;
        let labwc = start_labwc()?;
        let server = Path::new(RUNTIME).join(SERVER);
        let socket = Path::new(RUNTIME).join("twins");
        wait_for(&server)?;
        let relay = Relay::start(&socket, &server)
            .map_err(|why| format!("cannot listen at {}: {why}", socket.display()))?;
        Ok(Desk { hand, watch: Watch::new(relay), socket, screen, labwc })
    }

    /// labwc's process.
    pub fn labwc(&self) -> u32 {
        self.labwc.id()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // It has ended already when killing it fails.
        let _ = self.labwc.kill();
        let _ = self.labwc.wait();
    }
}

fn start_labwc() -> Result<Child, String> {
    let failed = |what: &str, why: std::io::Error| format!("{what}: {why}");
    std::fs::create_dir_all(CONFIG).map_err(|why| failed(CONFIG, why))?;
    std::fs::write(Path::new(CONFIG).join("rc.xml"), RC).map_err(|why| failed(CONFIG, why))?;
    let log = std::fs::File::create(LABWC_LOG).map_err(|why| failed(LABWC_LOG, why))?;
    let errors = log.try_clone().map_err(|why| failed(LABWC_LOG, why))?;
    Command::new(LABWC)
        .args(["-C", CONFIG])
        .env_clear()
        .env("XDG_RUNTIME_DIR", RUNTIME)
        .env("HOME", "/root")
        .env("LANG", "C.UTF-8")
        .env("WLR_RENDERER", "pixman")
        .env("WLR_BACKENDS", "drm,libinput")
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(errors)
        .spawn()
        .map_err(|why| failed(LABWC, why))
}

fn wait_for(path: &Path) -> Result<(), String> {
    let until = Instant::now() + PATIENCE;
    while !path.exists() {
        if Instant::now() > until {
            let log = std::fs::read_to_string(LABWC_LOG).unwrap_or_default();
            let last: Vec<&str> = log.lines().rev().take(5).collect();
            return Err(format!(
                "{} did not show up in {PATIENCE:?}: {}",
                path.display(),
                last.into_iter().rev().collect::<Vec<_>>().join("; ")
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Writes udev's database for the event device of the input device at
/// `/sys/class/input/input`.
fn describe(input: &str, properties: &str) -> Result<(), String> {
    let folder = Path::new("/sys/class/input").join(input);
    let until = Instant::now() + PATIENCE;
    let number = loop {
        let event = std::fs::read_dir(&folder)
            .map_err(|why| format!("{}: {why}", folder.display()))?
            .filter_map(Result::ok)
            .find(|entry| entry.file_name().to_string_lossy().starts_with("event"));
        if let Some(number) =
            event.and_then(|event| std::fs::read_to_string(event.path().join("dev")).ok())
        {
            break number;
        }
        if Instant::now() > until {
            return Err(format!("{} has no event device", folder.display()));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let file = Path::new(UDEV_DATA).join(format!("c{}", number.trim()));
    std::fs::create_dir_all(UDEV_DATA)
        .and_then(|()| std::fs::write(&file, properties))
        .map_err(|why| format!("{}: {why}", file.display()))
}

/// The size a mode's line says, such as `1920x1080`.
fn mode(line: &str) -> Option<(i32, i32)> {
    let (width, height) = line.trim().split_once('x')?;
    // An interlaced mode's height ends with `i`.
    let size = (width.parse().ok()?, height.trim_end_matches('i').parse().ok()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// The size of the first connected screen's preferred mode, which labwc
/// takes, and the name of its card's driver.
fn screen() -> Result<((i32, i32), String), String> {
    let class = "/sys/class/drm";
    let mut folders: Vec<PathBuf> = std::fs::read_dir(class)
        .map_err(|why| format!("{class}: {why}"))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    folders.sort();
    let of = |folder: &PathBuf| {
        let status = std::fs::read_to_string(folder.join("status")).ok()?;
        (status.trim() == "connected").then_some(())?;
        let size = mode(std::fs::read_to_string(folder.join("modes")).ok()?.lines().next()?)?;
        // The connector's folder leads to its card, and that to the device.
        let driver = std::fs::read_link(folder.join("device/device/driver")).ok();
        let driver = driver.as_deref().and_then(Path::file_name);
        Some((size, driver.map_or_else(String::new, |name| name.to_string_lossy().into_owned())))
    };
    folders.iter().find_map(of).ok_or_else(|| "no screen is connected".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_modes_line_gives_the_screens_size() {
        assert_eq!(mode("1920x1080\n"), Some((1920, 1080)));
        assert_eq!(mode("1920x1080i"), Some((1920, 1080)));
        for line in ["", "1920", "x1080", "0x0"] {
            assert_eq!(mode(line), None, "{line}");
        }
    }

    #[test]
    fn the_configuration_centers_windows_and_drags_their_corner_with_super() {
        assert!(RC.contains("<policy>center</policy>"));
        assert!(RC.contains("button=\"W-Left\" action=\"Drag\"><action name=\"Resize\"/>"));
    }
}
