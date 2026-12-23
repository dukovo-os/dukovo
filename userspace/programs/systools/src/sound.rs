// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! audio(1) and audiod(8): the sound outputs (ADR 0320).
//!
//! Each output the kernel drives is a file of `/devices/audio`, which
//! takes OSS's requests (radix-audio(2)); `default` leads to the one in
//! use. audio(1) lists them, sets the volume, mutes, picks the output,
//! plays a test tone (440 Hz on the left, then 660 Hz on the right) and
//! plays WAV files, converted to what the output takes. audiod(8) keeps
//! the outputs as audio.toml(5) says: it gives each the volume (none
//! while muted), points `default` at the output named, or else at the
//! one plugged in last, or the first, does so again when an output comes
//! or goes, which the kernel tells it (`/kernel/device_changes`, ADR
//! 0821), and turns the keyboard's volume keys into changes of the
//! settings. It reads the file before each use, as audio(1) changes it
//! too; SIGHUP (`service audiod reload`) has it give the outputs a file
//! changed by hand.
//!
//! For the desktop (ADR 1209) audiod writes what the sound is now to
//! [`state::PATH`] at each change, audio(1)'s among them, which it sees
//! as the file's folder changes. It listens at [`SOCKET`] for root and
//! sessiond(8)'s account: a line in, `volume N%|up|down`, `mute`,
//! `unmute`, `mute toggle`, `output NAME` or `keys mine`, and a line out.
//! While a connection that said `keys mine` lives, the volume keys are
//! sessiond's, and audiod leaves them alone, so that one press is one
//! step.

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use accounts::request::Answer;
use audio::settings::{self, Settings};
use audio::state::{self, State};
use audio::{convert, resample, tone, wav};
use radix_abi::audio::{self as abi, OutputInfo};
use radix_abi::{Status, file, input};
use sysapi::poll::{self, PollFd};
use sysapi::signal::{self, Caught};
use sysapi::watch::Watch;

use crate::args::Args;
use crate::device_changes::DeviceChanges;
use crate::sys::{self, SYS};
use crate::util::{self, Fail, fail, usage};
use crate::wake::Wake;

/// Where the outputs are.
const DIR: &str = "/devices/audio";
/// The link to the output in use.
const DEFAULT: &str = "/devices/audio/default";

/// How much a volume key changes the volume.
const VOLUME_STEP: u8 = 5;
/// How loud the test tone is, of full scale.
const TEST_AMPLITUDE: f64 = 0.5;
/// How long each side of the test tone plays, in milliseconds.
const TEST_MS: u32 = 600;

const USAGE: &str = "usage: audio [list]
       audio info [OUTPUT]
       audio volume [PERCENT | +N | -N]
       audio mute [on | off | toggle]
       audio output [NAME]
       audio test [OUTPUT]
       audio play [--output NAME] FILE...";

/// Set by SIGHUP: audiod reads audio.toml again and gives the outputs
/// what it says, for a file changed by hand.
static RELOAD: Caught = Caught::new();

/// Set by SIGTERM: audiod takes its state file away and ends.
static END: Caught = Caught::new();

/// audiod's socket.
const SOCKET: &str = "/system/live/audio/socket";

/// The most connections at once: sessiond holds one for the keys and
/// makes one for each request.
const CLIENTS_MOST: usize = 8;

/// How long a connection has to say its line.
const LINE_TIME: Duration = Duration::from_secs(2);

/// The longest line, with its newline.
const LINE_MOST: usize = 128;

/// A change of the sound, as audio(1), the keys and the socket ask it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// To this percent; unmutes.
    To(u8),
    /// A key's step louder; unmutes.
    Up,
    /// A key's step quieter; unmutes.
    Down,
    /// Muted or not.
    Muted(bool),
    /// Muted if it is not, and the reverse.
    Toggle,
}

impl Change {
    fn apply(self, settings: &mut Settings) {
        let volume = settings.volume;
        match self {
            Change::To(percent) => settings.volume = percent.min(100),
            Change::Up => settings.volume = volume.saturating_add(VOLUME_STEP).min(100),
            Change::Down => settings.volume = volume.saturating_sub(VOLUME_STEP),
            Change::Muted(muted) => settings.muted = muted,
            Change::Toggle => settings.muted = !settings.muted,
        }
        if matches!(self, Change::To(_) | Change::Up | Change::Down) {
            settings.muted = false;
        }
    }
}

/// What a line on the socket asks.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Change(Change),
    Output(String),
    KeysMine,
}

/// The request in `line`.
fn asked(line: &str) -> Result<Asked, String> {
    let change = match line.split_once(' ').unwrap_or((line, "")) {
        ("volume", "up") => Change::Up,
        ("volume", "down") => Change::Down,
        ("volume", percent) => percent
            .strip_suffix('%')
            .filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|digits| digits.parse().ok())
            .filter(|&percent: &u8| percent <= 100)
            .map(Change::To)
            .ok_or("volume takes 0% to 100%, up or down")?,
        ("mute", "") => Change::Muted(true),
        ("unmute", "") => Change::Muted(false),
        ("mute", "toggle") => Change::Toggle,
        ("output", name) if !name.is_empty() => return Ok(Asked::Output(name.to_string())),
        ("keys", "mine") => return Ok(Asked::KeysMine),
        _ => return Err("not a request of audiod's".to_string()),
    };
    Ok(Asked::Change(change))
}

/// What a person calls an output of `model`, the kernel's word for it:
/// for HD Audio the codec's maker, which tells a person nothing, and for
/// USB the kind of device it is.
fn label(name: &str, model: &str) -> String {
    let model: String = model.chars().filter(|c| !c.is_control()).collect();
    if !name.starts_with("usb") || model.is_empty() { "Speakers".to_string() } else { model }
}

/// The state of `settings` and the outputs, each its name and model, of
/// which `current` plays. Outputs of one label are numbered.
fn state_of(settings: &Settings, outputs: &[(String, String)], current: Option<&str>) -> State {
    let mut listed: Vec<state::Output> = Vec::new();
    for (name, model) in outputs.iter().take(state::OUTPUTS_MOST) {
        let base = label(name, model);
        let mut label = base.clone();
        let mut number = 1;
        while listed.iter().any(|output| output.label == label) {
            number += 1;
            label = format!("{base} {number}");
        }
        let plays = current == Some(name.as_str());
        listed.push(state::Output { name: name.clone(), label, plays });
    }
    State { percent: settings.volume.min(100), muted: settings.muted, outputs: listed }
}

/// Writes `state` to [`state::PATH`], a new file renamed into place.
fn write_state(state: &State) -> io::Result<()> {
    let new = format!("{}.new", state::PATH);
    std::fs::write(&new, state.write())?;
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o644))?;
    std::fs::rename(&new, state::PATH)
}

/// A request with `value` as its buffer, which the kernel reads and
/// writes.
pub(crate) fn control(output: &File, request: u32, value: &mut [u8]) -> io::Result<()> {
    let address = value.as_mut_ptr() as u64;
    let slot = sys::slot_of(output.as_raw_fd());
    file::control(&SYS, slot, request, address, address, value.len() as u64)
        .map(drop)
        .map_err(|status: Status| sys::io_error(status))
}

/// A request whose buffer is an int: returns the int the kernel wrote
/// back.
pub(crate) fn int_request(output: &File, request: u32, value: u32) -> io::Result<u32> {
    let mut bytes = value.to_le_bytes();
    control(output, request, &mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

/// What GET_INFO says of an output.
pub struct Info {
    pub rates: u32,
    pub left: u8,
    pub right: u8,
    pub played: u64,
    pub underruns: u32,
    pub channels: (u8, u8),
    pub flags: u8,
    pub name: String,
    pub model: String,
}

/// A NUL-padded field as text.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// What GET_INFO says of `output`, an output's file or the speech file,
/// which answers for the output it plays on.
pub fn info(output: &File) -> io::Result<Info> {
    let mut b = [0u8; OutputInfo::SIZE];
    control(output, abi::GET_INFO, &mut b)?;
    let u32_at = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let volume = u32_at(OutputInfo::OFFSET_VOLUME);
    Ok(Info {
        rates: u32_at(OutputInfo::OFFSET_RATES),
        left: (volume & 0xff) as u8,
        right: ((volume >> 8) & 0xff) as u8,
        played: u64::from_le_bytes(
            b[OutputInfo::OFFSET_PLAYED..][..8].try_into().unwrap_or([0; 8]),
        ),
        underruns: u32_at(OutputInfo::OFFSET_UNDERRUNS),
        channels: (b[OutputInfo::OFFSET_CHANNELS_MIN], b[OutputInfo::OFFSET_CHANNELS_MAX]),
        flags: b[OutputInfo::OFFSET_FLAGS],
        name: text(&b[OutputInfo::OFFSET_NAME..][..16]),
        model: text(&b[OutputInfo::OFFSET_MODEL..][..32]),
    })
}

/// Opens output `name` (a name in `/devices/audio`, or a path).
fn open(name: &str) -> Result<File, Fail> {
    let path = if name.contains('/') { name.to_string() } else { format!("{DIR}/{name}") };
    OpenOptions::new().read(true).write(true).open(&path).map_err(|e| util::failed(&path, e))
}

/// The outputs' names, in order: the files of `/devices/audio` but
/// `default` and `speech`.
pub fn outputs() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(DIR).map_or_else(
        |_| Vec::new(),
        |dir| {
            dir.filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name != "default" && name != "speech")
                .collect()
        },
    );
    names.sort();
    names
}

/// The output `default` leads to.
fn default_output() -> Option<String> {
    let target = std::fs::read_link(DEFAULT).ok()?;
    Some(target.file_name()?.to_string_lossy().into_owned())
}

/// The output named, or the default one.
pub(crate) fn chosen(name: Option<&str>) -> Result<String, Fail> {
    match name {
        Some(name) => Ok(name.to_string()),
        None => default_output().ok_or_else(|| fail("no sound output".to_string())),
    }
}

/// Reads the settings: the defaults if the file is missing.
fn load() -> Settings {
    std::fs::read_to_string(settings::PATH)
        .map_or_else(|_| Settings::default(), |text| Settings::parse(&text))
}

/// Writes `settings` over the file, keeping its notes: a new file put in
/// the old one's place, so that audiod never reads half of one.
fn save(settings: &Settings) -> io::Result<()> {
    let old =
        std::fs::read_to_string(settings::PATH).unwrap_or_else(|_| settings::HEADER.to_string());
    if let Some(parent) = Path::new(settings::PATH).parent() {
        std::fs::create_dir_all(parent)?;
    }
    let new = format!("{}.new", settings::PATH);
    std::fs::write(&new, settings.update(&old))?;
    std::fs::rename(&new, settings::PATH)
}

/// Gives every output the settings' volume; returns the outputs it could
/// not set.
fn apply_volume(settings: &Settings) -> Vec<String> {
    let volume = u32::from(settings.effective_volume());
    outputs()
        .into_iter()
        .filter(|name| {
            let set = open(name).ok().map(|output| {
                int_request(&output, abi::SET_PLAY_VOLUME, volume | volume << 8).is_ok()
            });
            set != Some(true)
        })
        .collect()
}

/// Makes `name` the default output.
fn make_default(name: &str) -> Result<(), Fail> {
    let output = open(name)?;
    control(&output, abi::MAKE_DEFAULT, &mut []).map_err(|e| util::failed(&name, e))
}

/// The rates of the RATE_* bits, in their order.
const RATES: [u32; 14] = [
    5512, 8000, 11025, 16000, 22050, 32000, 44100, 48000, 64000, 88200, 96000, 176400, 192000,
    384000,
];

/// The rates of a mask, for people: "44.1, 48 kHz".
fn rates_text(rates: u32) -> String {
    let list: Vec<String> = RATES
        .iter()
        .enumerate()
        .filter(|&(bit, _)| rates & (1 << bit) != 0)
        .map(|(_, &rate)| {
            if rate.is_multiple_of(1000) {
                format!("{}", rate / 1000)
            } else {
                format!("{:.1}", f64::from(rate) / 1000.0)
            }
        })
        .collect();
    format!("{} kHz", list.join(", "))
}

/// `audio list`.
fn list() -> Result<i32, Fail> {
    let names = outputs();
    if names.is_empty() {
        println!("no sound output");
        return Ok(0);
    }
    let mut out = io::stdout().lock();
    for name in names {
        let output = open(&name)?;
        let info = info(&output).map_err(|e| util::failed(&name, e))?;
        let mark = if info.flags & abi::FLAG_DEFAULT != 0 { '*' } else { ' ' };
        let playing = if info.flags & abi::FLAG_SPEECH != 0 {
            "  speaking"
        } else if info.flags & abi::FLAG_PLAYING != 0 {
            "  playing"
        } else {
            ""
        };
        writeln!(
            out,
            "{mark} {:<10} {:<20} {:>3}%{playing}",
            info.name,
            info.model,
            info.left.max(info.right)
        )?;
    }
    Ok(0)
}

/// `audio info [OUTPUT]`.
fn show_info(name: Option<&str>) -> Result<i32, Fail> {
    let name = chosen(name)?;
    let output = open(&name)?;
    let info = info(&output).map_err(|e| util::failed(&name, e))?;
    let yes = |flag: u8| if info.flags & flag != 0 { "yes" } else { "no" };
    let player = if info.flags & abi::FLAG_SPEECH != 0 {
        "the screen reader"
    } else if info.flags & abi::FLAG_PLAYING != 0 {
        "a program"
    } else {
        "none"
    };
    let mut out = io::stdout().lock();
    writeln!(out, "Output:     {}", info.name)?;
    writeln!(out, "Model:      {}", info.model)?;
    writeln!(out, "Default:    {}", yes(abi::FLAG_DEFAULT))?;
    writeln!(
        out,
        "Volume:     {}% left, {}% right{}",
        info.left,
        info.right,
        if info.flags & abi::FLAG_HARDWARE_VOLUME != 0 { "" } else { " (scaled by the kernel)" }
    )?;
    writeln!(out, "Channels:   {} to {}", info.channels.0, info.channels.1)?;
    writeln!(out, "Rates:      {}", rates_text(info.rates))?;
    writeln!(out, "Player:     {player}")?;
    writeln!(out, "Played:     {}", util::human(info.played, false))?;
    writeln!(out, "Underruns:  {}", info.underruns)?;
    Ok(0)
}

/// `audio volume [PERCENT | +N | -N]`: the volume of every output, kept
/// in the settings.
fn volume(value: Option<&str>) -> Result<i32, Fail> {
    let mut settings = load();
    let Some(value) = value else {
        let muted = if settings.muted { " (muted)" } else { "" };
        println!("{}%{muted}", settings.volume);
        return Ok(0);
    };
    let bad = || usage(format!("not a volume: {value}"));
    let number = |text: &str| text.trim_end_matches('%').parse::<i32>().map_err(|_| bad());
    let new = if let Some(up) = value.strip_prefix('+') {
        i32::from(settings.volume) + number(up)?
    } else if let Some(down) = value.strip_prefix('-') {
        i32::from(settings.volume) - number(down)?
    } else {
        number(value)?
    };
    Change::To(new.clamp(0, 100) as u8).apply(&mut settings);
    change(&settings)?;
    println!("{}%", settings.volume);
    Ok(0)
}

/// Saves `settings` and gives the outputs their volume at once, without
/// waiting for audiod to see the file.
fn change(settings: &Settings) -> Result<(), Fail> {
    save(settings).map_err(|e| util::failed(&settings::PATH, e))?;
    for name in apply_volume(settings) {
        eprintln!("audio: could not set the volume of {name}");
    }
    Ok(())
}

/// `audio mute [on | off | toggle]`.
fn mute(how: Option<&str>) -> Result<i32, Fail> {
    let mut settings = load();
    let how = match how.unwrap_or("toggle") {
        "on" => Change::Muted(true),
        "off" => Change::Muted(false),
        "toggle" => Change::Toggle,
        other => return Err(usage(format!("mute takes on, off or toggle, not {other}"))),
    };
    how.apply(&mut settings);
    change(&settings)?;
    println!("{}", if settings.muted { "muted" } else { "unmuted" });
    Ok(0)
}

/// `audio output [NAME]`.
fn output(name: Option<&str>) -> Result<i32, Fail> {
    let Some(name) = name else {
        println!("{}", default_output().unwrap_or_else(|| "none".to_string()));
        return Ok(0);
    };
    pick(name)?;
    println!("{name}");
    Ok(0)
}

/// Has output `name` play, and keeps it in the settings.
fn pick(name: &str) -> Result<(), Fail> {
    if !outputs().iter().any(|known| known == name) {
        return Err(fail(format!("no output {name}; `audio list` lists them")));
    }
    make_default(name)?;
    let mut settings = load();
    settings.output = Some(name.to_string());
    save(&settings).map_err(|e| util::failed(&settings::PATH, e))
}

/// A player on an output: its format as the kernel took it. audiocd(1)
/// plays music CDs with it too.
pub(crate) struct Player {
    file: File,
    pub(crate) rate: u32,
    pub(crate) channels: usize,
}

impl Player {
    /// Opens `name` and asks for `rate` and `channels`, taking what the
    /// output gives nearest.
    pub(crate) fn open(name: &str, rate: u32, channels: usize) -> Result<Player, Fail> {
        let file = open(name)?;
        let failed = |e| util::failed(&name, e);
        int_request(&file, abi::SET_FORMAT, abi::FORMAT_S16_LE).map_err(failed)?;
        let channels = int_request(&file, abi::CHANNELS, channels as u32).map_err(failed)? as usize;
        let rate = int_request(&file, abi::SPEED, rate).map_err(failed)?;
        Ok(Player { file, rate, channels })
    }

    /// Plays `samples`, at the player's rate and channels.
    pub(crate) fn play(&mut self, samples: &[i16]) -> Result<(), Fail> {
        self.file.write_all(&convert::to_bytes(samples)).map_err(|e| util::failed(&"write", e))
    }

    /// Waits until everything written has been played.
    pub(crate) fn finish(&self) -> Result<(), Fail> {
        control(&self.file, abi::SYNC, &mut []).map_err(|e| util::failed(&"sync", e))
    }
}

/// `audio test [OUTPUT]`: 440 Hz on the left, then 660 Hz on the right.
fn test(name: Option<&str>) -> Result<i32, Fail> {
    let name = chosen(name)?;
    let mut player = Player::open(&name, 48000, 2)?;
    let frames = (player.rate * TEST_MS / 1000) as usize;
    let channels = player.channels;
    let sides: [(&str, f64, usize); 2] =
        [("left", tone::LEFT_FREQUENCY, 0), ("right", tone::RIGHT_FREQUENCY, 1)];
    for (side, frequency, channel) in sides {
        println!("{side}: {frequency} Hz on {name}");
        // Mono plays both on its one channel.
        let on = move |c: usize| c == channel || channels == 1;
        let samples = tone::sine(frequency, player.rate, channels, frames, TEST_AMPLITUDE, &on);
        player.play(&samples)?;
        // A tenth of a second of silence between the two.
        player.play(&vec![0; (player.rate as usize / 10) * channels])?;
    }
    player.finish()?;
    Ok(0)
}

/// `audio play [--output NAME] FILE...`.
fn play(operands: &[String]) -> Result<i32, Fail> {
    let mut name = None;
    let mut files = Vec::new();
    let mut items = operands.iter();
    while let Some(item) = items.next() {
        if item == "--output" || item == "-o" {
            name = Some(
                items.next().ok_or_else(|| usage("--output needs a name".to_string()))?.clone(),
            );
        } else if let Some(value) = item.strip_prefix("--output=") {
            name = Some(value.to_string());
        } else {
            files.push(item.clone());
        }
    }
    if files.is_empty() {
        return Err(usage("play needs a WAV file".to_string()));
    }
    let name = chosen(name.as_deref())?;
    for path in files {
        // `-` is standard input, as a synthesizer's --stdout writes it.
        let mut bytes = Vec::new();
        let read = if path == "-" {
            std::io::stdin().lock().read_to_end(&mut bytes)
        } else {
            File::open(&path).and_then(|mut f| f.read_to_end(&mut bytes))
        };
        read.map_err(|e| util::failed(&path, e))?;
        let wav = wav::parse(&bytes).map_err(|e| fail(format!("{path}: {e}")))?;
        let from = usize::from(wav.channels);
        let mut player = Player::open(&name, wav.rate, from)?;
        let mut resampler = resample::Resampler::new(wav.rate, player.rate, player.channels);
        // A second at a time.
        let frame = from * wav.encoding.bytes();
        for chunk in wav.data.chunks(frame * wav.rate as usize) {
            let mut samples = Vec::new();
            convert::to_s16(chunk, wav.encoding, &mut samples);
            let mapped = convert::channels(&samples, from, player.channels);
            let mut out = Vec::new();
            resampler.process(&mapped, &mut out);
            player.play(&out)?;
        }
        player.finish()?;
    }
    Ok(0)
}

/// audio(1).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let command = args.subcommand().map(|c| c.to_string_lossy().into_owned());
    let rest: Vec<String> = args.rest().iter().map(|a| a.to_string_lossy().into_owned()).collect();
    if rest.iter().any(|a| a == "--help" || a == "-h") || command.as_deref() == Some("help") {
        println!("{USAGE}");
        return Ok(0);
    }
    let first = rest.first().map(String::as_str);
    let at_most_one = || {
        if rest.len() > 1 {
            return Err(usage(format!("unexpected argument '{}'", rest[1])));
        }
        Ok(())
    };
    match command.as_deref() {
        None | Some("list") => {
            at_most_one()?;
            list()
        }
        Some("info") => {
            at_most_one()?;
            show_info(first)
        }
        Some("volume") => {
            at_most_one()?;
            volume(first)
        }
        Some("mute") => {
            at_most_one()?;
            mute(first)
        }
        Some("output") => {
            at_most_one()?;
            output(first)
        }
        Some("test") => {
            at_most_one()?;
            test(first)
        }
        Some("play") => play(&rest),
        Some(other) => Err(usage(format!("unknown command '{other}'\n{USAGE}"))),
    }
}

/// What audiod keeps between looks.
struct Daemon {
    /// The settings as audiod last read them. audio(1) changes the file
    /// too, so they are read again before each use.
    settings: Settings,
    /// The outputs at the last look, and the order they came in.
    known: BTreeSet<String>,
    arrived: Vec<String>,
    /// The output `default` was last pointed at.
    current: Option<String>,
    /// How many connections said that the volume keys are theirs.
    keys_held: usize,
    /// The state as it was last written.
    written: Option<State>,
}

impl Daemon {
    /// The output to play through: the one the settings name if it is
    /// there, else the one that came last (a headset plugged in), else
    /// the first.
    fn choose(&self) -> Option<String> {
        if let Some(name) = &self.settings.output
            && self.known.contains(name)
        {
            return Some(name.clone());
        }
        self.arrived.last().cloned().or_else(|| self.known.iter().next().cloned())
    }

    /// Writes the state if it is not what was written last.
    fn publish(&mut self) {
        let outputs: Vec<(String, String)> = outputs()
            .into_iter()
            .filter_map(|name| {
                let info = info(&open(&name).ok()?).ok()?;
                Some((name, info.model))
            })
            .collect();
        let state = state_of(&load(), &outputs, default_output().as_deref());
        if self.written.as_ref() == Some(&state) {
            return;
        }
        match write_state(&state) {
            Ok(()) => self.written = Some(state),
            Err(err) => println!("cannot write {}: {}", state::PATH, util::strip_os_error(&err)),
        }
    }

    /// Does `asked`, a change or an output: the answer to the socket.
    fn answer(&mut self, asked: &Asked) -> Answer {
        let done = match asked {
            Asked::Change(how) => {
                let mut settings = load();
                how.apply(&mut settings);
                change(&settings)
            }
            Asked::Output(name) => pick(name),
            Asked::KeysMine => return Answer::Done(String::new()),
        };
        if let Err(err) = done {
            return Answer::Refused(err.message);
        }
        self.settings = load();
        if let Asked::Output(name) = asked {
            self.current = Some(name.clone());
        }
        self.publish();
        let muted = if self.settings.muted { " muted" } else { "" };
        println!("volume {}%{}", self.settings.volume, muted);
        Answer::Done(format!("{}{muted}", self.settings.volume))
    }

    /// One look, after the kernel said its devices changed: new or gone
    /// outputs. With `told`, at audiod's start and when it was told to
    /// read its settings again (SIGHUP), it gives the outputs the
    /// settings though none came or went.
    fn look(&mut self, told: bool) {
        let now: BTreeSet<String> = outputs().into_iter().collect();
        let came: Vec<String> = now.difference(&self.known).cloned().collect();
        let went = self.known.difference(&now).count();
        let first = self.known.is_empty() && self.current.is_none();
        self.arrived.retain(|name| now.contains(name));
        if !first {
            // Outputs there at the start are no newer than each other.
            self.arrived.extend(came.iter().cloned());
        }
        self.known = now;
        if came.is_empty() && went == 0 && !told {
            return;
        }
        self.settings = load();
        for name in apply_volume(&self.settings) {
            println!("could not set the volume of {name}");
        }
        let chosen = self.choose();
        if chosen != self.current {
            if let Some(name) = &chosen {
                match make_default(name) {
                    Ok(()) => println!(
                        "playing through {name} at {}%{}",
                        self.settings.volume,
                        if self.settings.muted { ", muted" } else { "" }
                    ),
                    Err(err) => {
                        println!("could not make {name} the default output: {}", err.message);
                    }
                }
            }
            self.current = chosen;
        } else if told {
            println!(
                "volume {}%{}",
                self.settings.volume,
                if self.settings.muted { ", muted" } else { "" }
            );
        }
    }
}

/// The volume keys: each changes the settings, which are saved and given
/// to the outputs at once.
fn keys(daemon: &Mutex<Daemon>) {
    let Ok(mut keyboard) = File::open("/devices/kbd") else {
        println!("cannot read /devices/kbd: the volume keys do nothing");
        return;
    };
    let mut events = [0u8; input::Event::SIZE * 16];
    loop {
        let Ok(read) = keyboard.read(&mut events) else {
            // Events lost to a reader too slow: read on from the oldest.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        for event in events[..read].as_chunks::<{ input::Event::SIZE }>().0 {
            let code = u16::from_le_bytes([
                event[input::Event::OFFSET_CODE],
                event[input::Event::OFFSET_CODE + 1],
            ]);
            let value = u16::from_le_bytes([
                event[input::Event::OFFSET_VALUE],
                event[input::Event::OFFSET_VALUE + 1],
            ]);
            if value == input::RELEASED {
                continue;
            }
            let change = match code {
                input::KEY_VOLUMEUP => Change::Up,
                input::KEY_VOLUMEDOWN => Change::Down,
                input::KEY_MUTE if value == input::PRESSED => Change::Toggle,
                _ => continue,
            };
            let Ok(mut daemon) = daemon.lock() else { return };
            if daemon.keys_held > 0 {
                continue;
            }
            // audio(1) may have changed the file since audiod read it.
            daemon.settings = load();
            change.apply(&mut daemon.settings);
            let settings = daemon.settings.clone();
            if let Err(err) = save(&settings) {
                println!("cannot save {}: {}", settings::PATH, util::strip_os_error(&err));
            }
            for name in apply_volume(&settings) {
                println!("could not set the volume of {name}");
            }
            println!("volume {}%{}", settings.volume, if settings.muted { ", muted" } else { "" });
            daemon.publish();
        }
    }
}

/// A connection to the socket.
struct Client {
    stream: UnixStream,
    line: Vec<u8>,
    /// When its line is due; none once it holds the keys.
    until: Option<Instant>,
}

/// Whether the user `user` may ask of the socket: root and sessiond's
/// account.
fn may_ask(user: u32, passwd: &str) -> bool {
    user == 0
        || accounts::users(passwd)
            .entries()
            .any(|known| known.name == accounts::SESSION && known.uid == user)
}

/// Listens at [`SOCKET`], for anyone to connect: who may ask is checked
/// by the kernel's word.
fn listen() -> io::Result<UnixListener> {
    let _ = std::fs::remove_file(SOCKET);
    let listener = UnixListener::bind(SOCKET)?;
    std::fs::set_permissions(SOCKET, std::fs::Permissions::from_mode(0o666))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// What a client wrote: whether it is still there.
fn hear(daemon: &Mutex<Daemon>, client: &mut Client) -> bool {
    let mut bytes = [0u8; LINE_MOST];
    let read = match (&client.stream).read(&mut bytes) {
        Ok(0) => return false,
        Ok(read) => read,
        Err(err) => return err.kind() == io::ErrorKind::WouldBlock,
    };
    // Nothing more is asked of one that holds the keys.
    if client.until.is_none() {
        return true;
    }
    client.line.extend_from_slice(&bytes[..read]);
    let Some(end) = client.line.iter().position(|&b| b == b'\n') else {
        return client.line.len() < LINE_MOST;
    };
    let line = String::from_utf8_lossy(&client.line[..end]).into_owned();
    let Ok(mut daemon) = daemon.lock() else { return false };
    let (answer, stays) = match asked(&line) {
        Ok(Asked::KeysMine) => {
            daemon.keys_held += 1;
            client.until = None;
            (Answer::Done(String::new()), true)
        }
        Ok(asked) => (daemon.answer(&asked), false),
        Err(why) => (Answer::Refused(why), false),
    };
    // One that does not take a line at once has gone.
    let _ = (&client.stream).write_all(answer.encode().as_bytes());
    stays
}

/// The socket's clients, and audio.toml's folder, which audio(1) changes.
fn serve(daemon: &Mutex<Daemon>, listener: &UnixListener) {
    let watch = Watch::new().and_then(|watch| {
        let folder = Path::new(settings::PATH).parent().unwrap_or(Path::new("/"));
        watch.folder(folder)?;
        Ok(watch)
    });
    let watch = watch
        .map_err(|err| println!("cannot watch {}: {}", settings::PATH, util::strip_os_error(&err)))
        .ok();
    let mut clients: Vec<Client> = Vec::new();
    loop {
        let now = Instant::now();
        let time = clients
            .iter()
            .filter_map(|client| client.until)
            .min()
            .map(|until| until.saturating_duration_since(now));
        let mut fds = vec![PollFd::new(listener.as_fd(), libc::POLLIN)];
        fds.extend(watch.iter().map(|watch| PollFd::new(watch.as_fd(), libc::POLLIN)));
        fds.extend(clients.iter().map(|client| PollFd::new(client.stream.as_fd(), libc::POLLIN)));
        if poll::poll(&mut fds, time).is_err() {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let ready: Vec<bool> = fds.iter().map(|fd| fd.revents() != 0).collect();
        drop(fds);
        let first = 1 + usize::from(watch.is_some());
        if let Some(watch) = &watch
            && ready[1]
        {
            let _ = watch.changes();
            let Ok(mut daemon) = daemon.lock() else { return };
            daemon.publish();
        }
        let now = Instant::now();
        let mut at = first;
        clients.retain_mut(|client| {
            let heard = ready[at];
            at += 1;
            let holds = client.until.is_none();
            let stays = if heard { hear(daemon, client) } else { true }
                && client.until.is_none_or(|until| until > now);
            // Its hold on the keys ends with its connection.
            if !stays
                && holds
                && let Ok(mut daemon) = daemon.lock()
            {
                daemon.keys_held = daemon.keys_held.saturating_sub(1);
            }
            stays
        });
        if ready[0]
            && let Ok((stream, _)) = listener.accept()
        {
            let passwd = std::fs::read_to_string(accounts::PASSWD).unwrap_or_default();
            let may = sysapi::net::peer_user(&stream).is_ok_and(|user| may_ask(user, &passwd));
            if !may {
                let answer = Answer::Refused("only root and sessiond may ask".to_string());
                let _ = (&stream).write_all(answer.encode().as_bytes());
            } else if clients.len() < CLIENTS_MOST && stream.set_nonblocking(true).is_ok() {
                let until = Some(Instant::now() + LINE_TIME);
                clients.push(Client { stream, line: Vec::new(), until });
            }
        }
    }
}

/// audiod(8).
pub fn daemon(args: &mut Args) -> Result<i32, Fail> {
    if let Some(arg) = args.next()? {
        return Err(args.unknown(&arg));
    }
    let wake = Wake::on_each(&[&RELOAD, &END]).map_err(|e| util::failed(&"a pipe", e))?;
    let _ = signal::catch(libc::SIGHUP, &RELOAD, 0);
    let _ = signal::catch(libc::SIGTERM, &END, 0);
    let mut changes = DeviceChanges::open(|line| println!("{line}"));
    let daemon = Daemon {
        settings: load(),
        known: BTreeSet::new(),
        arrived: Vec::new(),
        current: None,
        keys_held: 0,
        written: None,
    };
    let daemon = Arc::new(Mutex::new(daemon));
    {
        // Before the look, so that an output that comes during it ends
        // the first wait.
        changes.note();
        let mut d = daemon.lock().map_err(|_| fail("poisoned".to_string()))?;
        // The first look applies everything.
        d.look(true);
        d.publish();
        if d.known.is_empty() {
            println!("no sound output yet; waiting for one");
        }
    }
    let for_keys = daemon.clone();
    std::thread::Builder::new()
        .name("keys".to_string())
        .spawn(move || keys(&for_keys))
        .map_err(|e| util::failed(&"thread", e))?;
    match listen() {
        Ok(listener) => {
            let for_socket = daemon.clone();
            std::thread::Builder::new()
                .name("socket".to_string())
                .spawn(move || serve(&for_socket, &listener))
                .map_err(|e| util::failed(&"thread", e))?;
        }
        Err(err) => println!("cannot listen at {SOCKET}: {}", util::strip_os_error(&err)),
    }
    loop {
        // For an output to come or go, or for SIGHUP: nothing else is
        // audiod's to do.
        changes.wait(Some(&wake), None);
        changes.note();
        let Ok(mut d) = daemon.lock() else { return Err(fail("poisoned".to_string())) };
        if END.take() {
            let _ = std::fs::remove_file(state::PATH);
            let _ = std::fs::remove_file(SOCKET);
            return Ok(0);
        }
        d.look(RELOAD.take());
        d.publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_the_socket_asks_one_thing() {
        for (line, what) in [
            ("volume 40%", Asked::Change(Change::To(40))),
            ("volume up", Asked::Change(Change::Up)),
            ("volume down", Asked::Change(Change::Down)),
            ("mute", Asked::Change(Change::Muted(true))),
            ("unmute", Asked::Change(Change::Muted(false))),
            ("mute toggle", Asked::Change(Change::Toggle)),
            ("output usb0", Asked::Output("usb0".into())),
            ("keys mine", Asked::KeysMine),
        ] {
            assert_eq!(asked(line), Ok(what), "{line}");
        }
        for line in
            ["volume", "volume 40", "volume 101%", "volume +5%", "output", "keys", "mute on"]
        {
            assert!(asked(line).is_err(), "{line}");
        }
    }

    #[test]
    fn a_change_of_the_volume_unmutes_and_stays_within_bounds() {
        let mut settings = Settings { volume: 98, muted: true, ..Settings::default() };
        Change::Up.apply(&mut settings);
        assert_eq!((settings.volume, settings.muted), (100, false));
        Change::Toggle.apply(&mut settings);
        assert_eq!((settings.volume, settings.muted), (100, true));
        Change::To(3).apply(&mut settings);
        Change::Down.apply(&mut settings);
        assert_eq!((settings.volume, settings.muted), (0, false));
    }

    #[test]
    fn the_state_names_each_output_for_a_person_and_marks_the_one_that_plays() {
        let outputs = [
            ("hda0".to_string(), "Realtek".to_string()),
            ("usb0".to_string(), "USB headset".to_string()),
            ("usb1".to_string(), "USB headset".to_string()),
        ];
        let settings = Settings { volume: 60, ..Settings::default() };
        let state = state_of(&settings, &outputs, Some("usb0"));
        let labels: Vec<&str> = state.outputs.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["Speakers", "USB headset", "USB headset 2"]);
        assert_eq!(state.plays().map(|o| o.name.as_str()), Some("usb0"));
        assert_eq!((state.percent, state.muted), (60, false));
    }

    #[test]
    fn only_root_and_sessiond_may_ask() {
        let passwd =
            "ana:x:1000:1000::/home/ana:/bin/sh\nsession:x:990:990::/nonexistent:/bin/false\n";
        assert!(may_ask(0, passwd) && may_ask(990, passwd));
        assert!(!may_ask(1000, passwd));
    }
}
