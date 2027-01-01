// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen's question aloud, for a person who set the computer to speak
//! (`speech` in the disk's header). No synthesizer is there yet, so it is
//! said with the boot menu's recordings (`boot/speech`), which are built
//! into the program, on _/devices/audio/speech_ as readerd(8) uses it.
//!
//! The recordings have no word for a passphrase, a recovery key, a security
//! key or unlocking, so the nearest say it, and a PIN and a key are spelled.
//! How much is typed is never said.
//!
//! When nothing is heard, the log says in a line that begins with
//! `unlock-root:` why the speech file was not opened.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use adpcm::Decoder;
use audio::convert;
use audio::resample::Resampler;
use radix_abi::audio as abi;
use sysapi::kernel;

use crate::people::What;

const SPEECH: &str = "/devices/audio/speech";

/// The samples a second of the recordings.
const RATE: u32 = 22_050;

/// A recording, as `boot/speech/clips.toml` describes it.
struct Clip {
    predictor: i16,
    step: u8,
    samples: usize,
    bytes: &'static [u8],
}

macro_rules! clip {
    ($file:literal, $predictor:expr, $step:expr, $samples:expr) => {
        Clip {
            predictor: $predictor,
            step: $step,
            samples: $samples,
            bytes: include_bytes!(concat!("../../../../boot/speech/clips/", $file)),
        }
    };
}

static DUKOVO: Clip = clip!("0076.ima", 47, 43, 13466);
static ENTER: Clip = clip!("0087.ima", -41, 15, 7481);
static P: Clip = clip!("0222.ima", 149, 27, 5191);
static I: Clip = clip!("0215.ima", -289, 32, 5686);
static N: Clip = clip!("0220.ima", -41, 16, 5725);
static K: Clip = clip!("0217.ima", 91, 50, 5959);
static E: Clip = clip!("0211.ima", 35, 14, 4442);
static Y: Clip = clip!("0231.ima", 26, 8, 7385);
static ACCESS_DENIED: Clip = clip!("0256.ima", 267, 37, 18939);
static STARTING: Clip = clip!("0040.ima", 45, 37, 11801);

/// Something to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saying {
    /// The heading and what is asked.
    Asked(What),
    /// The answer was wrong, and what is asked again.
    Wrong(What),
    /// The disk is open.
    Open,
}

impl Saying {
    fn clips(self) -> Vec<&'static Clip> {
        let asked = |what| match what {
            What::Passphrase => vec![&ENTER],
            What::Pin => vec![&ENTER, &P, &I, &N],
            What::KeyPin => vec![&ENTER, &K, &E, &Y, &P, &I, &N],
            // Nothing is typed: the key alone is wanted.
            What::Touch => vec![&K, &E, &Y],
        };
        match self {
            Saying::Asked(what) => [vec![&DUKOVO], asked(what)].concat(),
            Saying::Wrong(what) => [vec![&ACCESS_DENIED], asked(what)].concat(),
            Saying::Open => vec![&STARTING, &DUKOVO],
        }
    }
}

/// The speaking thread. Dropping it waits for what is being said.
pub struct Voice {
    say: Option<Sender<Saying>>,
    speaking: Option<JoinHandle<()>>,
}

impl Voice {
    /// A voice, if the computer has somewhere to speak.
    pub fn new() -> Option<Voice> {
        let output = match Output::open() {
            Ok(output) => output,
            Err(err) => {
                println!("unlock-root: nothing is spoken: {SPEECH}: {err}");
                return None;
            }
        };
        let (say, said) = mpsc::channel();
        let speaking = thread::Builder::new()
            .name("voice".to_owned())
            .spawn(move || speak(output, &said))
            .ok()?;
        Some(Voice { say: Some(say), speaking: Some(speaking) })
    }

    /// Says `saying` at once, in place of what is being said.
    pub fn say(&self, saying: Saying) {
        if let Some(say) = &self.say {
            // A voice that stopped says nothing more.
            let _ = say.send(saying);
        }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.say = None;
        if let Some(speaking) = self.speaking.take() {
            // It panicked, and there is nothing to wait for.
            let _ = speaking.join();
        }
    }
}

/// The speech file, set up for 16-bit samples.
struct Output {
    file: File,
    rate: u32,
    channels: usize,
}

impl Output {
    fn open() -> io::Result<Output> {
        let file = OpenOptions::new().read(true).write(true).open(SPEECH)?;
        let set = |request, value: u32| -> io::Result<u32> {
            let mut bytes = value.to_le_bytes();
            kernel::control(&file, request, 0, &mut bytes).map_err(kernel::io_error)?;
            Ok(u32::from_le_bytes(bytes))
        };
        set(abi::SET_FORMAT, abi::FORMAT_S16_LE)?;
        let channels = set(abi::CHANNELS, 2)? as usize;
        let rate = set(abi::SPEED, 48_000)?;
        Ok(Output { file, rate, channels: channels.max(1) })
    }

    /// What is heard of `clips`, as the output takes it.
    fn samples(&self, clips: &[&Clip]) -> Vec<i16> {
        let mono: Vec<i16> = clips
            .iter()
            .flat_map(|clip| Decoder::new(clip.predictor, clip.step, clip.bytes, clip.samples))
            .collect();
        let wide = convert::channels(&mono, 1, self.channels);
        let mut heard = Vec::new();
        Resampler::new(RATE, self.rate, self.channels).process(&wide, &mut heard);
        heard
    }

    /// Drops what is queued and not yet played.
    fn halt(&self) {
        // One that cannot be halted plays to its end.
        let _ = kernel::control(&self.file, abi::HALT, 0, &mut []);
    }
}

/// Says what comes on `said` until nothing more will.
fn speak(mut output: Output, said: &Receiver<Saying>) {
    let mut next = said.recv().ok();
    while let Some(saying) = next.take() {
        let samples = output.samples(&saying.clips());
        // A twentieth of a second at a time, so that what is newer is soon
        // heard.
        let chunk = output.rate as usize / 20 * output.channels;
        for part in samples.chunks(chunk.max(1)) {
            if let Err(err) = output.file.write_all(&convert::to_bytes(part)) {
                println!("unlock-root: the voice stops: {SPEECH}: {err}");
                return;
            }
            match said.try_recv() {
                Ok(newer) => {
                    output.halt();
                    next = Some(newer);
                    break;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => {}
            }
        }
        next = next.or_else(|| said.recv().ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recordings are made again by hand, and the numbers of one are
    /// part of it.
    #[test]
    fn each_clip_is_the_manifests() {
        let manifest = include_str!("../../../../boot/speech/clips.toml");
        let clips = [
            ("Dukovo", "0076", &DUKOVO),
            ("Enter", "0087", &ENTER),
            ("P", "0222", &P),
            ("I", "0215", &I),
            ("N", "0220", &N),
            ("K", "0217", &K),
            ("E", "0211", &E),
            ("Y", "0231", &Y),
            ("Access Denied", "0256", &ACCESS_DENIED),
            ("Starting", "0040", &STARTING),
        ];
        assert!(manifest.contains(&format!("\nsample_rate = {RATE}\n")));
        for (text, file, clip) in clips {
            let entry = manifest
                .split("[[clip]]")
                .find(|entry| entry.contains(&format!("\ntext = \"{text}\"\n")))
                .expect(text);
            let lines = [
                format!("file = \"{file}.ima\""),
                format!("samples = {}", clip.samples),
                format!("predictor = {}", clip.predictor),
                format!("step = {}", clip.step),
            ];
            for line in lines {
                assert!(entry.contains(&format!("\n{line}\n")), "{text}: {line}");
            }
        }
    }
}
