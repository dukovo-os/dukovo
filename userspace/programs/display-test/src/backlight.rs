// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `display-test backlight NAME LEVEL`: sets the backlight NAME
//! (_/kernel/class/backlight/NAME_) to LEVEL with BACKLIGHT_SET on its
//! device file, _/devices/backlight/NAME_, as sessiond does, for the
//! `acpi-power` boot test. The request returns at once; the level shows in
//! `actual_brightness` once the kernel's ACPI thread has written it.
//!
//! `display-test video-keys SECONDS` reads the input device `Video Bus`,
//! which has the firmware's brightness keys, for SECONDS, and says each
//! key it reads as `video-key: +CODE` or `video-key: -CODE`, after
//! `video-keys: listening`, so that the test knows when to press them.

use std::fs::OpenOptions;
use std::io::Read;
use std::time::{Duration, Instant};

use input::abi::EV_KEY;
use input::wire;
use radix_abi::backlight::BACKLIGHT_SET;
use sysapi::{kernel, poll};

use crate::input::open_named;
use crate::rig::Outcome;

/// The input device that has the brightness keys of the firmware's
/// video bus.
const VIDEO_BUS: &str = "Video Bus";

/// Sets the backlight `name` to `level`.
pub fn run(name: &str, level: &str) -> Outcome {
    let level: u64 = level.parse().map_err(|_| format!("{level} is not a brightness level"))?;
    let path = format!("/devices/backlight/{name}");
    let file = OpenOptions::new()
        .write(true)
        .open(&path)
        .map_err(|err| format!("could not open {path}: {err}"))?;
    kernel::control(&file, BACKLIGHT_SET, level, &mut []).map_err(|status| {
        format!("BACKLIGHT_SET {level} on {path} failed: {}", kernel::io_error(status))
    })?;
    println!("backlight: {name} asked for level {level}");
    Ok(())
}

/// Says the keys of `Video Bus` for `seconds`.
pub fn video_keys(seconds: &str) -> Outcome {
    let seconds: u64 =
        seconds.parse().map_err(|_| format!("{seconds} is not a number of seconds"))?;
    let mut file = open_named(VIDEO_BUS)?;
    println!("video-keys: listening");
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut bytes = [0u8; 480];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        if !poll::wait_readable(&file, left)
            .map_err(|err| format!("waiting for {VIDEO_BUS}: {err}"))?
        {
            continue;
        }
        let read = file.read(&mut bytes).map_err(|err| format!("reading {VIDEO_BUS}: {err}"))?;
        for event in wire::events(&bytes[..read]).filter(|event| event.kind == EV_KEY) {
            // 1 is a press and 0 a release; a repeat is no change.
            match event.value {
                1 => println!("video-key: +{}", event.code),
                0 => println!("video-key: -{}", event.code),
                _ => {}
            }
        }
    }
}
