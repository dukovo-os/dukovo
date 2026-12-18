// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `hardware inputs` says: every keyboard, mouse, tablet, touch
//! device, touchpad and switch the kernel reads, with what each is, how
//! it is connected, what it has and how often it is read.
//!
//! All of it is the kernel's own account of its input hub,
//! _/kernel/class/input/state_ (radix-sysfs(5)): a line for the hub,
//! then a line for each device, of `key=value` words after the device's
//! number. What a device is, a keyboard or a pointer, is worked out from
//! the keys and axes it has, by the rules of the `input` library, which
//! inputd(8) and every program that reads a device use too, so that all
//! of them call it the same. Nothing here opens a device or asks a
//! driver or a service anything, so the command works with no console
//! and no desktop running, reads no key, and changes nothing.
//!
//! No serial number of a device is read, and the kernel's account has
//! none, so that the answer can be shown and put in a report as it is.
//!
//! `--hid NAME` prints one HID device's report descriptor, the bytes the
//! device gave to say what its reports hold, which is what a report of a
//! touchpad or a keyboard the system reads wrongly needs. The kernel keeps
//! them in _/kernel/bus/hid/devices_ (radix-sysfs(5)), a directory for
//! each device named by its ID (`0018:04F3:30C4.0001`); NAME is that ID,
//! or an input device as the list names it, by number or by name, whose
//! HID device is the one that has its number in `input`.
//!
//! A touchpad is told apart by its properties, its slots and its size,
//! which the kernel's line has as `prop=` (the INPUT_PROPS bitmap, a
//! byte as two hexadecimal digits, the trailing zero bytes left out),
//! `slots=N` and `size=WxH` in whole millimeters, empty if unknown; they
//! come before ` name=`, and a line of a kernel without them still reads.
//! A touchpad follows as many fingers as it has slots or as many as the
//! highest BTN_TOOL_* key it has counts, whichever is more: a PS/2 pad
//! that reports the extent of a hand has two slots and counts three or
//! more fingers. A device with INPUT_PROP_POINTING_STICK is a pointing
//! stick, the TrackPoint of a laptop, not a mouse.
//!
//! `--record NAME SECONDS` (root's) writes the events of one input device
//! for that many seconds to a file of _/system/state/hardware_, a line
//! for each, as `time_ns kind code value`, after lines that start with
//! `#` and say what the device is and each axis's range, so that a
//! touchpad's stream can be read back in a test. Root's description of a
//! device's file is tied to no holder of the screens, so it hears the
//! device whoever is in front, and takes nothing from the holder who is
//! (`kernel/lib/input/src/hub.rs`, `Hub::open` and `hears`); only the
//! secure key's hold silences it.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Write as _};
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use input::abi::{
    BTN_TOOL_DOUBLETAP, BTN_TOOL_QUADTAP, BTN_TOOL_QUINTTAP, BTN_TOOL_TRIPLETAP, EV_ABS,
    INPUT_PROP_BUTTONPAD, INPUT_PROP_POINTING_STICK, InputAxis, LED_CAPSL, LED_NUML, LED_SCROLLL,
    REL_HWHEEL_HI_RES, REL_WHEEL_HI_RES,
};
use input::kind::{self, Has};
use input::{Control, wire};
use serde::Serialize;
use sysapi::kernel;
use sysapi::poll::{PollFd, poll};

use super::saved;
use super::words::{Words, line_of};
use crate::args::{Arg, Args};
use crate::util::{self, Fail, fail, usage};

/// Where the kernel says what its input hub has.
pub(crate) const STATE: &str = "/kernel/class/input/state";

/// Where the kernel shows the HID devices it keeps a report descriptor of.
const HID: &str = "/kernel/bus/hid/devices";

/// The folder of an input device's files.
const DEVICES: &str = "/devices/input";

/// The longest `--record` records for: an hour, which is more than a
/// touchpad's recording needs and keeps a mistyped number from leaving a
/// device's file open for days.
const RECORD_MAX_SECONDS: u32 = 3600;

/// A keyboard's lights and their names, in the order they are named in.
const LIGHTS: [(u16, &str); 3] =
    [(LED_NUML, "num-lock"), (LED_CAPSL, "caps-lock"), (LED_SCROLLL, "scroll-lock")];

/// What `hardware inputs --json` says.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Inputs {
    /// The version of this document: 1.
    format: u32,
    /// Whether Ctrl+Alt+Delete has the consoles in front, so that no
    /// program but them reads a key (ADR 0708).
    held: bool,
    /// How many descriptions of input files are open, those of
    /// _/devices/kbd_ and _/devices/mouse_ among them.
    readers: u32,
    devices: Vec<Device>,
    /// Whether the kernel has an input hub at all.
    #[serde(skip)]
    hub: bool,
}

/// An input device.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct Device {
    /// The N of its file, _/devices/input/N_.
    number: u32,
    /// What it calls itself; null if it says nothing.
    name: Option<String>,
    /// What it is: any of `keyboard`, `keys`, `pointer`, `tablet`,
    /// `touch`, `touchpad` and `switch`, or `other` alone.
    kinds: Vec<&'static str>,
    /// How it is connected: `usb`, `ps2`, `i2c`, `virtual`, or the
    /// number of a bus that has no name here.
    bus: String,
    /// Its maker's number and its own, `046d:c077`; null where it has
    /// none, as a PS/2 keyboard. Never a serial.
    ids: Option<String>,
    /// Where it is plugged in: `usb-1-2/0`.
    #[serde(rename = "where")]
    place: String,
    /// The reports a second it asks to be read for; null where it sends
    /// when it likes.
    rate_hz: Option<u32>,
    /// How many descriptions of its own file are open.
    readers: u32,
    /// How many keys it has, and how many buttons.
    keys: u32,
    buttons: u32,
    /// Whether it has a wheel, and one that turns sideways.
    wheel: bool,
    sideways_wheel: bool,
    /// Its lights: any of `num-lock`, `caps-lock` and `scroll-lock`.
    lights: Vec<&'static str>,
    /// How many fingers it follows at once: its slots, 0 for a device that
    /// has none.
    fingers: u32,
    /// Whether its buttons are under its surface.
    clickpad: bool,
    /// Whether it is a pointing stick, the TrackPoint between a laptop's
    /// keys.
    pointing_stick: bool,
    /// The width and height of its surface in whole millimeters; null
    /// where the device does not say.
    size_mm: Option<[u32; 2]>,
}

/// The bytes of `hex`, two digits each, as the kernel writes the codes a
/// device has; none of them if any is not two digits.
fn bytes(hex: &str) -> Vec<u8> {
    let byte = |pair: &[u8]| match pair {
        [high, low] if high.is_ascii_hexdigit() && low.is_ascii_hexdigit() => {
            u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()
        }
        _ => None,
    };
    let bytes: Option<Vec<u8>> = hex.as_bytes().chunks(2).map(byte).collect();
    bytes.unwrap_or_default()
}

/// How many of something, as a number of 32 bits.
fn count(many: usize) -> u32 {
    u32::try_from(many).unwrap_or(u32::MAX)
}

fn device_of(number: u32, words: &Words<'_>) -> Device {
    let bits = |key| bytes(words.text(key).unwrap_or_default());
    let has = Has {
        keys: bits("key"),
        moves: bits("rel"),
        places: bits("abs"),
        switches: bits("sw"),
        props: bits("prop"),
    };
    let lights = bits("led");
    let hex =
        |key| words.text(key).and_then(|digits| u16::from_str_radix(digits, 16).ok()).unwrap_or(0);
    let (vendor, product) = (hex("vendor"), hex("product"));
    Device {
        number,
        name: words.named("name"),
        kinds: has.kinds().names().collect(),
        bus: words.named("bus").unwrap_or_default(),
        ids: (vendor != 0 || product != 0).then(|| format!("{vendor:04x}:{product:04x}")),
        place: words.named("place").unwrap_or_default(),
        rate_hz: words.said("rate"),
        readers: words.number("readers"),
        keys: count(has.key_count()),
        buttons: count(has.button_count()),
        wheel: kind::has(&has.moves, REL_WHEEL_HI_RES),
        sideways_wheel: kind::has(&has.moves, REL_HWHEEL_HI_RES),
        lights: LIGHTS
            .iter()
            .filter(|(code, _)| kind::has(&lights, *code))
            .map(|light| light.1)
            .collect(),
        fingers: words.number("slots").max(counted_fingers(&has.keys)),
        clickpad: kind::has(&has.props, INPUT_PROP_BUTTONPAD),
        pointing_stick: kind::has(&has.props, INPUT_PROP_POINTING_STICK),
        size_mm: words.text("size").and_then(size_of),
    }
}

/// How many fingers the highest of the BTN_TOOL_* keys in `keys` counts:
/// 0 for a device with none of them.
fn counted_fingers(keys: &[u8]) -> u32 {
    [
        (BTN_TOOL_QUINTTAP, 5),
        (BTN_TOOL_QUADTAP, 4),
        (BTN_TOOL_TRIPLETAP, 3),
        (BTN_TOOL_DOUBLETAP, 2),
    ]
    .into_iter()
    .find(|&(code, _)| kind::has(keys, code))
    .map_or(0, |(_, fingers)| fingers)
}

/// The width and height of a surface from the kernel's `WxH`, in whole
/// millimeters; none for an empty one, a size that has a side of 0 or
/// text that is no size.
fn size_of(text: &str) -> Option<[u32; 2]> {
    let (width, height) = text.split_once('x')?;
    let size = [width.parse().ok()?, height.parse().ok()?];
    size.iter().all(|&side| side > 0).then_some(size)
}

/// Reads what the kernel says of its input hub from `state`. A machine
/// with no such file has no devices here.
pub(crate) fn gather(state: &Path) -> Inputs {
    parse(&fs::read_to_string(state).unwrap_or_default())
}

fn parse(text: &str) -> Inputs {
    let mut inputs = Inputs { format: 1, held: false, readers: 0, devices: Vec::new(), hub: false };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("hub ") {
            let words = Words::of(rest, "");
            inputs.hub = true;
            inputs.held = words.flag("hold");
            inputs.readers = words.number("readers");
        } else if let Some((number, words)) = line_of(line, "device", "name") {
            inputs.devices.push(device_of(number, &words));
        }
    }
    inputs
}

/// How many input devices the kernel's account `state` has, or `None`
/// if it is not an input hub's: for `hardware show`.
pub(crate) fn devices_in(state: &str) -> Option<u32> {
    let found = parse(state);
    found.hub.then(|| count(found.devices.len()))
}

/// `hardware inputs`: the keyboards, mice and other input devices the
/// kernel reads, as its input hub has them; for `--hid NAME`, one HID
/// device's report descriptor; or, for `--record NAME SECONDS`, a
/// recording of one device's events.
pub(crate) fn command(args: &mut Args) -> Result<i32, Fail> {
    let (mut json, mut hid, mut record) = (false, None, None);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "json" => json = true,
            Arg::Long(name) if name == "hid" => hid = Some(args.text()?),
            Arg::Long(name) if name == "record" => record = Some((args.text()?, args.number()?)),
            other => return Err(args.unknown(&other)),
        }
    }
    if json && hid.is_some() {
        return Err(usage("--hid prints text, not JSON".into()));
    }
    if record.is_some() && (json || hid.is_some()) {
        return Err(usage("--record writes a file, not JSON or a report descriptor".into()));
    }
    let found = gather(Path::new(STATE));
    if let Some((name, seconds)) = record {
        return record_command(&found, &name, seconds);
    }
    let mut out = io::stdout().lock();
    if let Some(name) = hid {
        write!(out, "{}", hid_text(&found, &name, Path::new(HID))?)?;
    } else if json {
        let text = found.json().map_err(|error| fail(format!("cannot write JSON: {error}")))?;
        writeln!(out, "{text}")?;
    } else {
        write!(out, "{}", found.text())?;
    }
    Ok(0)
}

/// Whether `text` is a HID device's ID as the kernel names its directory:
/// bus, maker, model and the device's number, in hexadecimal.
fn is_hid_id(text: &str) -> bool {
    let digits = |part: &str, most: usize| {
        (4..=most).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    let mut parts = text.split(':');
    let (Some(bus), Some(maker), Some(rest), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    rest.split_once('.').is_some_and(|(model, number)| {
        digits(bus, 4) && digits(maker, 4) && digits(model, 4) && digits(number, 8)
    })
}

/// What `--hid name` prints: the ID and place of the HID device `name`
/// stands for, and its report descriptor, 16 bytes a line, each line's
/// offset first. `dir` holds the kernel's directories of HID devices.
fn hid_text(found: &Inputs, name: &str, dir: &Path) -> Result<String, Fail> {
    let id = if is_hid_id(name) {
        // The kernel writes its digits in upper case.
        name.to_ascii_uppercase()
    } else {
        hid_of_input(found, name, dir)?
    };
    let device = dir.join(&id);
    let descriptor = fs::read(device.join("report_descriptor")).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            fail(format!("no HID device {id}; {HID} lists them"))
        } else {
            fail(format!("cannot read the report descriptor of {id}: {error}"))
        }
    })?;
    let place = fs::read_to_string(device.join("place")).unwrap_or_default();
    let mut text = format!("ID:     {id}\nPlace:  {}\n", place.trim_end());
    let _ = writeln!(text, "Report descriptor, {}:", of(count(descriptor.len()), "byte"));
    for (line, bytes) in descriptor.chunks(16).enumerate() {
        let _ = write!(text, "{:04x} ", line * 16);
        for byte in bytes {
            let _ = write!(text, " {byte:02x}");
        }
        text.push('\n');
    }
    Ok(text)
}

/// The input device `name` stands for: a number or a name as `hardware
/// inputs` lists it.
fn input_device<'a>(found: &'a Inputs, name: &str) -> Result<&'a Device, Fail> {
    let by_number = |device: &&Device| name.parse::<u32>() == Ok(device.number);
    let mut named: Vec<&Device> = found.devices.iter().filter(by_number).collect();
    if named.is_empty() {
        named = found.devices.iter().filter(|d| d.name.as_deref() == Some(name)).collect();
    }
    match named[..] {
        [] => Err(fail(format!("no input device numbered or named {name}"))),
        [device] => Ok(device),
        _ => {
            let numbers: Vec<String> = named.iter().map(|d| d.number.to_string()).collect();
            Err(fail(format!(
                "{name} names more than one input device; give the number of one: {}",
                numbers.join(", ")
            )))
        }
    }
}

/// The ID of the HID device of the input device `name`, a number or a
/// name as `hardware inputs` lists it: the one whose `input` holds that
/// device's number.
fn hid_of_input(found: &Inputs, name: &str, dir: &Path) -> Result<String, Fail> {
    let device = input_device(found, name)?;
    let entries = fs::read_dir(dir)
        .map_err(|error| fail(format!("cannot read {HID}: {error}")))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    let mut ids: Vec<String> = entries.collect();
    ids.sort();
    ids.into_iter()
        .find(|id| {
            fs::read_to_string(dir.join(id).join("input"))
                .is_ok_and(|text| text.trim().parse() == Ok(device.number))
        })
        .ok_or_else(|| {
            let what = device.name.as_deref().unwrap_or("a device that does not say what it is");
            fail(format!(
                "input device {} ({what}) is not a HID device, so it has no report descriptor",
                device.number
            ))
        })
}

/// How a request reaches an input device's file.
struct Raw<'a>(&'a File);

impl Control for Raw<'_> {
    fn control(&self, request: u32, argument: u64, buffer: &mut [u8]) -> io::Result<u64> {
        kernel::control(self.0, request, argument, buffer).map_err(kernel::io_error)
    }
}

/// How a recording ended.
#[derive(Debug, PartialEq, Eq)]
struct Recorded {
    /// How many events it holds.
    events: usize,
    /// Whether it ended before its time because the device went away.
    gone: bool,
}

/// `--record NAME SECONDS`: writes the events of the input device `name`
/// for `seconds` to a file of the hardware state folder, and says where.
fn record_command(found: &Inputs, name: &str, seconds: u32) -> Result<i32, Fail> {
    if !(1..=RECORD_MAX_SECONDS).contains(&seconds) {
        return Err(usage(format!("--record records for 1 to {RECORD_MAX_SECONDS} seconds")));
    }
    if util::own_user() != 0 {
        return Err(fail(
            "hardware inputs --record needs an administrator: run elevate hardware inputs \
             --record NAME SECONDS"
                .into(),
        ));
    }
    let device = input_device(found, name)?;
    let path = format!("{DEVICES}/{}", device.number);
    let source =
        File::options().read(true).custom_flags(libc::O_NONBLOCK).open(&path).map_err(|error| {
            fail(format!("cannot open {path}: {}", util::strip_os_error(&error)))
        })?;
    let (axes, slots) = axes_of(&source)
        .map_err(|error| fail(format!("cannot ask {path} for its axes: {error}")))?;
    let started = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let file_name = record_file_name(device.number, i64::try_from(started).unwrap_or(i64::MAX));
    let target = Path::new(saved::DIR).join(&file_name);
    fs::create_dir_all(saved::DIR).map_err(|error| {
        fail(format!("cannot make {}: {}", saved::DIR, util::strip_os_error(&error)))
    })?;
    let written = |error: io::Error| {
        fail(format!("cannot write {}: {}", target.display(), util::strip_os_error(&error)))
    };
    // What a keyboard says is what was typed, so the file is root's alone.
    let created = File::options().write(true).create_new(true).mode(0o600).open(&target);
    let mut out = io::BufWriter::new(created.map_err(written)?);
    out.write_all(record_header(device, &axes, &slots).as_bytes()).map_err(written)?;
    let recorded = record_events(&source, Duration::from_secs(u64::from(seconds)), &mut out)?;
    out.flush().map_err(written)?;
    let what = device.name.as_deref().unwrap_or("a device that does not say what it is");
    println!(
        "Recorded {} of input device {} ({what}) in {}: {}",
        of(count(recorded.events), "event"),
        device.number,
        of(seconds, "second"),
        target.display()
    );
    if recorded.gone {
        eprintln!("hardware: input device {} went away before the time was up", device.number);
    }
    Ok(0)
}

/// The name of a recording of input device `number` that began at
/// `started`, in seconds since 1970: `input-3-20261212-083900.events`,
/// with the time in UTC.
fn record_file_name(number: u32, started: i64) -> String {
    format!("input-{number}-{}.events", util::time_text(started, "%Y%m%d-%H%M%S", true))
}

/// The values a touchpad keeps for each of its slots: ABS_MT_TOUCH_MAJOR
/// to ABS_MT_TOOL_Y (radix-input(2)).
const PER_SLOT: std::ops::RangeInclusive<u16> = 0x30..=0x3d;

/// A device's axes, and its touchpad's slots: what [`axes_of`] gives.
type Axes = (Vec<(u16, InputAxis)>, Vec<(u16, Vec<i32>)>);

/// Each axis the device open as `file` says its place along, with its
/// range and where it is now, as INPUT_AXIS answers; and for a touchpad,
/// each per-slot axis's value in every slot, as INPUT_SLOTS answers.
fn axes_of(file: &File) -> io::Result<Axes> {
    let device = input::Device::new(Raw(file));
    let (mut axes, mut slots) = (Vec::new(), Vec::new());
    for code in kind::codes(&device.bits(EV_ABS)?) {
        axes.push((code, device.axis(code)?));
        if PER_SLOT.contains(&code) {
            slots.push((code, device.slots(code)?));
        }
    }
    Ok((axes, slots))
}

/// The lines a recording starts with, which say what the device is, each
/// axis's range, resolution and value, as `# axis 53 min 0 max 3000 fuzz
/// 0 flat 0 resolution 29 value 1500`, and a touchpad's slots, as `#
/// slots 57 12 -1`, so that a recording that starts with a finger down
/// still says where it is; and what the lines after them hold.
fn record_header(device: &Device, axes: &[(u16, InputAxis)], slots: &[(u16, Vec<i32>)]) -> String {
    let name = device.name.as_deref().unwrap_or("a device that does not say what it is");
    let mut text = format!("# input device {}: {name}\n# is: {}\n", device.number, device.is());
    let _ = writeln!(text, "# connected: {}", device.connected());
    for (code, axis) in axes {
        let InputAxis { value, min, max, fuzz, flat, resolution } = axis;
        let _ = writeln!(
            text,
            "# axis {code} min {min} max {max} fuzz {fuzz} flat {flat} resolution {resolution} \
             value {value}"
        );
    }
    for (code, values) in slots {
        let values: Vec<String> = values.iter().map(i32::to_string).collect();
        let _ = writeln!(text, "# slots {code} {}", values.join(" "));
    }
    text.push_str("# events: time in nanoseconds since boot, kind, code, value\n");
    text
}

/// Writes the events that come from `source` within `window` to `out`,
/// a line each: `time_ns kind code value`, in decimal. `source` is a
/// device's file, whose reads never wait; the recording ends early if the
/// device goes away.
fn record_events<S>(
    source: &S,
    window: Duration,
    out: &mut impl io::Write,
) -> Result<Recorded, Fail>
where
    S: AsFd,
    for<'a> &'a S: Read,
{
    let end = Instant::now() + window;
    let mut recorded = Recorded { events: 0, gone: false };
    let mut bytes = [0u8; 4096];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(recorded);
        }
        match poll(&mut [PollFd::new(source.as_fd(), libc::POLLIN)], Some(left)) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(fail(format!("cannot wait for the device: {error}"))),
        }
        loop {
            match (&*source).read(&mut bytes) {
                // A device that went away, or records a merged file lost
                // (radix-input(2)).
                Ok(0) => {
                    recorded.gone = true;
                    return Ok(recorded);
                }
                Err(error) if error.raw_os_error() == Some(libc::EPIPE) => {
                    recorded.gone = true;
                    return Ok(recorded);
                }
                Ok(read) => {
                    for event in wire::events(&bytes[..read]) {
                        writeln!(
                            out,
                            "{} {} {} {}",
                            event.time_ns, event.kind, event.code, event.value
                        )
                        .map_err(|error| fail(format!("cannot write the recording: {error}")))?;
                        recorded.events += 1;
                    }
                    out.flush()
                        .map_err(|error| fail(format!("cannot write the recording: {error}")))?;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(fail(format!("cannot read the device: {error}"))),
            }
        }
    }
}

/// `many` of `thing`, in words: `1 key`, `3 buttons`.
fn of(many: u32, thing: &str) -> String {
    format!("{many} {thing}{}", if many == 1 { "" } else { "s" })
}

impl Inputs {
    /// One line of JSON.
    pub(crate) fn json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// The text a terminal shows: each device, and under it what it is,
    /// how it is connected, what it has and its file.
    pub(crate) fn text(&self) -> String {
        if self.devices.is_empty() {
            return "No input device: the system reads no keyboard and no mouse.\n".into();
        }
        let mut text = String::new();
        if self.held {
            text.push_str("Ctrl+Alt+Delete has the consoles in front: only they read a key.\n\n");
        }
        for (at, device) in self.devices.iter().enumerate() {
            if at > 0 {
                text.push('\n');
            }
            device.write(&mut text);
        }
        text
    }
}

impl Device {
    fn write(&self, text: &mut String) {
        let name = self.name.as_deref().unwrap_or("A device that does not say what it is");
        let _ = writeln!(text, "{name}");
        let _ = writeln!(text, "  Is:        {}", self.is());
        let _ = writeln!(text, "  Connected: {}", self.connected());
        let has = self.has();
        if !has.is_empty() {
            let _ = writeln!(text, "  Has:       {has}");
        }
        let open = match self.readers {
            0 => "which no program has open".into(),
            1 => "open once".into(),
            times => format!("open {times} times"),
        };
        let _ = writeln!(text, "  File:      /devices/input/{}, {open}", self.number);
    }

    /// What it is, with a pointing stick named so rather than as a pointer,
    /// and for a touchpad how many fingers it follows, whether
    /// its buttons are under its surface and how large the surface is:
    /// `touchpad, 5 fingers, clickpad, 102 x 68 mm`.
    fn is(&self) -> String {
        let mut parts: Vec<String> = self
            .kinds
            .iter()
            .map(|&kind| {
                let stick = self.pointing_stick && kind == "pointer";
                if stick { "pointing stick" } else { kind }.to_string()
            })
            .collect();
        if self.kinds.contains(&"touchpad") {
            if self.fingers > 0 {
                parts.push(of(self.fingers, "finger"));
            }
            if self.clickpad {
                parts.push("clickpad".into());
            }
            if let Some([width, height]) = self.size_mm {
                parts.push(format!("{width} x {height} mm"));
            }
        }
        parts.join(", ")
    }

    /// How and where it is connected, and how often it is read.
    fn connected(&self) -> String {
        let mut parts = vec![match self.bus.as_str() {
            "usb" => "USB".to_string(),
            "ps2" => "PS/2".into(),
            "i2c" => "I2C".into(),
            "virtual" => "virtual".into(),
            // The machine's own: the lid, or the keys ACPI says.
            "host" => "built in".into(),
            other => format!("bus {other}"),
        }];
        parts.extend(self.ids.clone());
        // A PS/2 keyboard's place says no more than its bus.
        if !self.place.is_empty() && self.place != self.bus {
            parts.push(format!("at {}", self.place));
        }
        parts.extend(self.rate_hz.map(|rate| format!("read {} a second", of(rate, "time"))));
        parts.join(", ")
    }

    /// Its keys, buttons, wheels and lights, in words.
    fn has(&self) -> String {
        let mut parts = Vec::new();
        if self.keys > 0 {
            parts.push(of(self.keys, "key"));
        }
        if self.buttons > 0 {
            parts.push(of(self.buttons, "button"));
        }
        match (self.wheel, self.sideways_wheel) {
            (true, true) => parts.push("a wheel that also turns sideways".into()),
            (true, false) => parts.push("a wheel".into()),
            (false, true) => parts.push("a sideways wheel".into()),
            (false, false) => {}
        }
        if !self.lights.is_empty() {
            let lights: Vec<String> =
                self.lights.iter().map(|light| light.replace('-', " ")).collect();
            parts.push(format!("lights for {}", lights.join(", ")));
        }
        parts.join("; ")
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use input::abi::{
        ABS_MT_POSITION_X, ABS_X, ABS_Y, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, BTN_TOOL_DOUBLETAP,
        BTN_TOOL_FINGER, BTN_TOOL_PEN, BTN_TOOL_TRIPLETAP, BTN_TOUCH, REL_X, REL_Y,
    };
    use serde_json::{Value, json};

    use super::*;

    /// `codes` as the kernel writes the codes a device has: a bit for
    /// each, and each byte as two digits.
    fn hex(codes: impl IntoIterator<Item = u16>) -> String {
        let mut bytes = Vec::new();
        for code in codes {
            let at = usize::from(code / 8);
            bytes.resize(bytes.len().max(at + 1), 0u8);
            bytes[at] |= 1 << (code % 8);
        }
        bytes.iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
    }

    /// The kernel's account of a machine with a PS/2 keyboard whose file
    /// two descriptions have open, a USB mouse and a pen tablet in a
    /// virtual machine, as `kernel/lib/input/src/report.rs` writes it.
    fn state() -> String {
        // Esc and the three rows of letters.
        let keyboard = hex((1..=1).chain(16..=25).chain(30..=38).chain(44..=50));
        let mouse = hex([BTN_LEFT, BTN_LEFT + 1, BTN_LEFT + 2]);
        let moves = hex([REL_X, REL_Y, REL_WHEEL_HI_RES, REL_HWHEEL_HI_RES]);
        let tablet = hex([BTN_LEFT, BTN_TOOL_PEN]);
        let places = hex([ABS_X, ABS_Y]);
        format!(
            "hub readers=4 hold=0\n\
             device 0 bus=ps2 vendor=0000 product=0000 version=0000 rate=0 readers=2 place=ps2 key={keyboard} rel= abs= sw= led=07 name=PS/2 keyboard\n\
             device 2 bus=usb vendor=046d product=c077 version=0111 rate=125 readers=0 place=usb-1-2/0 key={mouse} rel={moves} abs= sw= led= name=USB Optical Mouse\n\
             device 5 bus=virtual vendor=0627 product=0003 version=0002 rate=0 readers=1 place=pci-0000:00:05.0 key={tablet} rel= abs={places} sw= led= name=\n"
        )
    }

    #[test]
    fn each_device_is_read_from_the_kernels_account() {
        let found = parse(&state());
        assert_eq!((found.hub, found.held, found.readers), (true, false, 4));
        let [keyboard, mouse, tablet] = &found.devices[..] else {
            panic!("{:?}", found.devices);
        };
        assert_eq!(keyboard.kinds, ["keyboard"]);
        assert_eq!((keyboard.number, keyboard.bus.as_str(), keyboard.readers), (0, "ps2", 2));
        assert_eq!((&keyboard.ids, keyboard.rate_hz, keyboard.buttons), (&None, None, 0));
        assert_eq!(keyboard.keys, 27);
        assert_eq!(keyboard.lights, ["num-lock", "caps-lock", "scroll-lock"]);

        assert_eq!(mouse.kinds, ["pointer"]);
        assert_eq!(mouse.name.as_deref(), Some("USB Optical Mouse"));
        assert_eq!((mouse.ids.as_deref(), mouse.rate_hz), (Some("046d:c077"), Some(125)));
        assert_eq!((mouse.place.as_str(), mouse.keys, mouse.buttons), ("usb-1-2/0", 0, 3));
        assert!(mouse.wheel && mouse.sideways_wheel && mouse.lights.is_empty());

        assert_eq!((tablet.number, &tablet.name, &tablet.kinds[..]), (5, &None, &["tablet"][..]));
        assert!(!tablet.wheel && !tablet.sideways_wheel);
    }

    #[test]
    fn the_text_says_what_each_device_is_and_has() {
        let text = parse(&state()).text();
        let wanted = "\
PS/2 keyboard
  Is:        keyboard
  Connected: PS/2
  Has:       27 keys; lights for num lock, caps lock, scroll lock
  File:      /devices/input/0, open 2 times

USB Optical Mouse
  Is:        pointer
  Connected: USB, 046d:c077, at usb-1-2/0, read 125 times a second
  Has:       3 buttons; a wheel that also turns sideways
  File:      /devices/input/2, which no program has open

A device that does not say what it is
  Is:        tablet
  Connected: virtual, 0627:0003, at pci-0000:00:05.0
  Has:       2 buttons
  File:      /devices/input/5, open once
";
        assert_eq!(text, wanted);
    }

    #[test]
    fn the_json_is_one_document_with_what_the_text_says() {
        let json = parse(&state()).json().unwrap();
        assert!(!json.contains('\n') && json.starts_with("{\"format\":1,"), "{json}");
        let read: Value = serde_json::from_str(&json).unwrap();
        assert_eq!((&read["held"], &read["readers"]), (&json!(false), &json!(4)));
        assert_eq!(
            read["devices"][1],
            json!({
                "number": 2, "name": "USB Optical Mouse", "kinds": ["pointer"], "bus": "usb",
                "ids": "046d:c077", "where": "usb-1-2/0", "rate_hz": 125, "readers": 0,
                "keys": 0, "buttons": 3, "wheel": true, "sideways_wheel": true, "lights": [],
                "fingers": 0, "clickpad": false, "pointing_stick": false, "size_mm": null,
            })
        );
        assert_eq!(read["devices"][2]["name"], Value::Null);
        // Neither a member nor a word of the hub's own is in it.
        assert!(read.get("hub").is_none());
    }

    #[test]
    fn a_machine_with_no_device_and_the_secure_keys_hold_are_said() {
        let none = parse("hub readers=0 hold=0\n");
        assert_eq!(none.text(), "No input device: the system reads no keyboard and no mouse.\n");
        assert_eq!(devices_in("hub readers=0 hold=0\n"), Some(0));
        // No account at all is not a hub with no device.
        assert_eq!(devices_in(""), None);
        assert_eq!(parse("").text(), none.text());
        assert_eq!(devices_in(&state()), Some(3));

        let held = parse(&state().replace("hold=0", "hold=1"));
        assert!(held.held);
        assert!(held.text().starts_with(
            "Ctrl+Alt+Delete has the consoles in front: only they read a key.\n\nPS/2 keyboard\n"
        ));
    }

    /// Directories of HID devices as the kernel shows them, in a new
    /// temporary directory: the ID, its `report_descriptor` bytes, and
    /// its `place` and `input` files if it has them.
    fn hid_dir(name: &str, devices: &[(&str, &[u8], &str, Option<u32>)]) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("hardware-hid-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for &(id, descriptor, place, input) in devices {
            fs::create_dir_all(root.join(id)).unwrap();
            fs::write(root.join(id).join("report_descriptor"), descriptor).unwrap();
            fs::write(root.join(id).join("place"), format!("{place}\n")).unwrap();
            if let Some(input) = input {
                fs::write(root.join(id).join("input"), format!("{input}\n")).unwrap();
            }
        }
        root
    }

    #[test]
    fn a_hid_device_is_named_by_its_id_or_by_its_input_device() {
        // The mouse is input device 2 and a pad that is no input device
        // of the hub's is HID device 2, which a program reads the
        // descriptor of by its ID.
        let pad: Vec<u8> = (0..20).collect();
        let dir = hid_dir(
            "named",
            &[
                ("0003:046D:C077.0001", &[0x05, 0x01], "usb-1-2/0", Some(2)),
                ("0018:04F3:30C4.0002", &pad, "i2c-1-002c", None),
            ],
        );
        let found = parse(&state());
        let mouse = "\
ID:     0003:046D:C077.0001
Place:  usb-1-2/0
Report descriptor, 2 bytes:
0000  05 01
";
        for name in ["2", "USB Optical Mouse", "0003:046D:C077.0001", "0003:046d:c077.0001"] {
            assert_eq!(hid_text(&found, name, &dir).unwrap(), mouse, "{name}");
        }
        let long = hid_text(&found, "0018:04F3:30C4.0002", &dir).unwrap();
        assert_eq!(
            long,
            "ID:     0018:04F3:30C4.0002\nPlace:  i2c-1-002c\nReport descriptor, 20 bytes:\n\
             0000  00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f\n\
             0010  10 11 12 13\n"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_is_no_hid_device_is_an_error_that_says_why() {
        let dir = hid_dir("errors", &[("0003:046D:C077.0001", &[], "usb-1-2/0", Some(2))]);
        let found = parse(&state());
        let message = |name: &str| hid_text(&found, name, &dir).unwrap_err().message;
        assert_eq!(
            message("0"),
            "input device 0 (PS/2 keyboard) is not a HID device, so it has no report descriptor"
        );
        assert_eq!(message("7"), "no input device numbered or named 7");
        assert_eq!(message("pad"), "no input device numbered or named pad");
        assert_eq!(
            message("0003:046D:C077.0002"),
            "no HID device 0003:046D:C077.0002; /kernel/bus/hid/devices lists them"
        );
        let twice = parse(
            &state()
                .replace("device 5 bus=virtual", "device 6 bus=usb")
                .replace("name=\n", "name=USB Optical Mouse\n"),
        );
        assert_eq!(
            hid_text(&twice, "USB Optical Mouse", &dir).unwrap_err().message,
            "USB Optical Mouse names more than one input device; give the number of one: 2, 6"
        );
        // Nothing to read: a kernel with no HID devices.
        let none = std::env::temp_dir().join(format!("hardware-hid-{}-none", std::process::id()));
        assert!(
            hid_text(&found, "2", &none).unwrap_err().message.starts_with("cannot read /kernel")
        );
        assert!(is_hid_id("0018:04F3:30C4.0001") && is_hid_id("0003:046d:c077.00010001"));
        assert!(!is_hid_id("0018:04F3:30C4") && !is_hid_id("../..:04F3:30C4.0001"));
        assert!(!is_hid_id("0018:04F3:30C4.0001:00") && !is_hid_id("2"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// The kernel's line for a clickpad of five fingers, 102 by 68
    /// millimeters, on an I2C bus: INPUT_PROPS says pointer and buttonpad.
    fn touchpad_line() -> String {
        let keys = hex([BTN_LEFT, BTN_TOUCH, BTN_TOOL_FINGER]);
        let places = hex([ABS_X, ABS_Y, ABS_MT_POSITION_X]);
        format!(
            "device 7 bus=i2c vendor=04f3 product=30c4 version=0100 rate=0 readers=1 place=i2c-1-002c key={keys} rel= abs={places} sw= led= prop=05 slots=5 size=102x68 name=DELL0A3F:00 04F3:30C4 Touchpad\n"
        )
    }

    #[test]
    fn a_touchpad_is_shown_with_its_fingers_its_buttons_and_its_size() {
        let found = parse(&format!("hub readers=1 hold=0\n{}", touchpad_line()));
        let [pad] = &found.devices[..] else { panic!("{:?}", found.devices) };
        assert_eq!(pad.kinds, ["touchpad"]);
        assert_eq!((pad.fingers, pad.clickpad, pad.size_mm), (5, true, Some([102, 68])));
        assert_eq!(pad.name.as_deref(), Some("DELL0A3F:00 04F3:30C4 Touchpad"));
        assert_eq!(pad.is(), "touchpad, 5 fingers, clickpad, 102 x 68 mm");
        assert!(found.text().contains("  Is:        touchpad, 5 fingers, clickpad, 102 x 68 mm\n"));
        let read: Value = serde_json::from_str(&found.json().unwrap()).unwrap();
        assert_eq!(
            (&read["devices"][0]["fingers"], &read["devices"][0]["clickpad"]),
            (&json!(5), &json!(true))
        );
        assert_eq!(read["devices"][0]["size_mm"], json!([102, 68]));
    }

    #[test]
    fn a_touchpad_that_is_no_clickpad_or_has_no_size_says_less() {
        let line = touchpad_line().replace("prop=05 slots=5 size=102x68", "prop=01 slots=1 size=");
        let found = parse(&format!("hub readers=1 hold=0\n{line}"));
        let [pad] = &found.devices[..] else { panic!("{:?}", found.devices) };
        assert_eq!((pad.fingers, pad.clickpad, pad.size_mm), (1, false, None));
        assert_eq!(pad.is(), "touchpad, 1 finger");
        let read: Value = serde_json::from_str(&found.json().unwrap()).unwrap();
        assert_eq!(read["devices"][0]["size_mm"], Value::Null);
        // Sizes that are none: a side of nothing, a missing side, a word.
        for text in ["", "0x68", "102x0", "102", "x68", "wide", "102x68x1", "-1x5"] {
            assert_eq!(size_of(text), None, "{text:?}");
        }
        assert_eq!(size_of("102x68"), Some([102, 68]));
    }

    #[test]
    fn a_touchpad_counts_as_many_fingers_as_its_slots_or_its_highest_tool_key() {
        // A profile sensor: two slots, and a key that counts three.
        let keys =
            hex([BTN_LEFT, BTN_TOUCH, BTN_TOOL_FINGER, BTN_TOOL_DOUBLETAP, BTN_TOOL_TRIPLETAP]);
        let line = touchpad_line().replace(&hex([BTN_LEFT, BTN_TOUCH, BTN_TOOL_FINGER]), &keys);
        let line = line.replace("slots=5", "slots=2");
        let found = parse(&format!("hub readers=1 hold=0\n{line}"));
        assert_eq!(found.devices[0].fingers, 3);
        assert_eq!(found.devices[0].is(), "touchpad, 3 fingers, clickpad, 102 x 68 mm");
        // More slots than the keys count: the slots.
        let line = line.replace("slots=2", "slots=5");
        assert_eq!(parse(&format!("hub readers=1 hold=0\n{line}")).devices[0].fingers, 5);
        // A key that counts two and no slot.
        let two = hex([BTN_TOOL_FINGER, BTN_TOOL_DOUBLETAP]);
        let line = touchpad_line().replace(&hex([BTN_LEFT, BTN_TOUCH, BTN_TOOL_FINGER]), &two);
        let line = line.replace("slots=5", "slots=0");
        assert_eq!(parse(&format!("hub readers=1 hold=0\n{line}")).devices[0].fingers, 2);
    }

    #[test]
    fn a_pointing_stick_is_named_so_and_a_mouse_is_not() {
        let keys = hex([BTN_LEFT, BTN_RIGHT, BTN_MIDDLE]);
        let moves = hex([REL_X, REL_Y]);
        let line = format!(
            "device 3 bus=i8042 vendor=0002 product=000a version=0000 rate=0 readers=0 place=ps2-aux/trackpoint key={keys} rel={moves} abs= sw= led= prop=21 name=TrackPoint\n"
        );
        let found = parse(&format!("hub readers=0 hold=0\n{line}"));
        let [stick] = &found.devices[..] else { panic!("{:?}", found.devices) };
        assert!(stick.pointing_stick);
        assert_eq!(stick.kinds, ["pointer"]);
        assert_eq!(stick.is(), "pointing stick");
        assert!(found.text().contains("  Is:        pointing stick\n"));
        assert!(found.text().contains("  Has:       3 buttons\n"));
        let mouse = parse(&format!("hub readers=0 hold=0\n{}", line.replace("prop=21", "prop=01")));
        assert_eq!(mouse.devices[0].is(), "pointer");
    }

    #[test]
    fn a_line_of_an_older_kernel_has_no_properties_slots_or_size() {
        // Without INPUT_PROPS the device's fingers are no touchpad's.
        let line = touchpad_line().replace(" prop=05 slots=5 size=102x68", "");
        let found = parse(&format!("hub readers=1 hold=0\n{line}"));
        let [pad] = &found.devices[..] else { panic!("{:?}", found.devices) };
        assert_eq!((pad.kinds.as_slice(), pad.fingers, pad.clickpad), (&["other"][..], 0, false));
        assert_eq!(pad.size_mm, None);
        assert_eq!(pad.name.as_deref(), Some("DELL0A3F:00 04F3:30C4 Touchpad"));
        let mouse = &parse(&state()).devices[1];
        assert_eq!((mouse.fingers, mouse.clickpad, mouse.size_mm), (0, false, None));
    }

    /// `events` as the kernel writes them to a device's file.
    fn event_bytes(events: &[(u64, u16, u16, i32)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for &(time_ns, kind, code, value) in events {
            bytes.extend_from_slice(&time_ns.to_ne_bytes());
            bytes.extend_from_slice(&kind.to_ne_bytes());
            bytes.extend_from_slice(&code.to_ne_bytes());
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
        bytes
    }

    #[test]
    fn a_recording_has_a_line_for_each_event_until_the_device_goes() {
        let (mut device, reader) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        // Two fingers in slot 0 and 1, and the end of the report.
        let events =
            [(1_000, 3, 0x2f, 1), (1_000, 3, 0x35, 1500), (1_000, 3, 0x39, -1), (1_000, 0, 0, 0)];
        device.write_all(&event_bytes(&events)).unwrap();
        drop(device);
        let mut out = Vec::new();
        let recorded = record_events(&reader, Duration::from_secs(30), &mut out).unwrap();
        assert_eq!(recorded, Recorded { events: 4, gone: true });
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "1000 3 47 1\n1000 3 53 1500\n1000 3 57 -1\n1000 0 0 0\n"
        );
    }

    #[test]
    fn a_recording_of_a_quiet_device_ends_with_its_time() {
        let (_device, reader) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        let mut out = Vec::new();
        let began = Instant::now();
        let recorded = record_events(&reader, Duration::from_millis(40), &mut out).unwrap();
        assert_eq!(recorded, Recorded { events: 0, gone: false });
        assert!(out.is_empty() && began.elapsed() >= Duration::from_millis(40));
    }

    #[test]
    fn a_recording_says_what_the_device_is_and_how_far_each_axis_goes() {
        let found = parse(&format!("hub readers=1 hold=0\n{}", touchpad_line()));
        let axes = [(
            ABS_MT_POSITION_X,
            InputAxis { value: 1500, min: 0, max: 3000, fuzz: 0, flat: 0, resolution: 29 },
        )];
        let slots = [(ABS_MT_POSITION_X, vec![1500, 0])];
        assert_eq!(
            record_header(&found.devices[0], &axes, &slots),
            "# input device 7: DELL0A3F:00 04F3:30C4 Touchpad\n\
             # is: touchpad, 5 fingers, clickpad, 102 x 68 mm\n\
             # connected: I2C, 04f3:30c4, at i2c-1-002c\n\
             # axis 53 min 0 max 3000 fuzz 0 flat 0 resolution 29 value 1500\n\
             # slots 53 1500 0\n\
             # events: time in nanoseconds since boot, kind, code, value\n"
        );
        assert_eq!(record_file_name(7, 1_800_000_000), "input-7-20270115-080000.events");
    }

    #[test]
    fn a_line_cut_short_or_with_codes_that_are_no_digits_names_no_code() {
        assert_eq!(bytes("0318"), [0x03, 0x18]);
        assert!(bytes("031").is_empty() && bytes("zz18").is_empty() && bytes("").is_empty());
        assert!(bytes("+f").is_empty());
        let found = parse("hub readers=1 hold=0\ndevice 3 bus=24 key=zz name=Odd  one\n");
        let [odd] = &found.devices[..] else { panic!("{:?}", found.devices) };
        assert_eq!((odd.kinds.as_slice(), odd.name.as_deref()), (&["other"][..], Some("Odd  one")));
        assert_eq!(odd.connected(), "bus 24");
        assert_eq!(odd.has(), "");
    }
}
