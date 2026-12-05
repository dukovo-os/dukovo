// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot manager's menu speaks, under UEFI (design 1.2 step 1c, 7.2).
//! An installed system, started and cut short as in *start-menu*, shows
//! the start-trouble screen, and QEMU's Intel HD Audio controller with an
//! output codec is its only sound card. The monitor's wavcapture records
//! what the codec is given, one file for each stretch below, and the host
//! counts the 10 ms blocks of each that are louder than half a percent of
//! full scale, the floor *audio-hda* finds its tones with. A stretch holds
//! sound when 200 ms of its blocks are over the floor: the quietest of
//! the boot manager's recordings has a 10 ms block at about 8 percent of
//! full scale, 16 times the floor, and the shortest thing the case
//! listens for takes about two seconds.
//!
//! The test image's timeout is 0, so the screen counts down from 1 second
//! (ADR 0501): Down and Up stop the countdown first, as in
//! *boot-manager-menu*, and leave the first choice chosen. With speech
//! off nothing is played: the boot manager has not opened the sound card,
//! and the recording of two seconds of the screen is silent. Ctrl+Alt+S
//! turns speech on, and the serial port says speech: playing through the
//! codec's vendor and device. The next three seconds hold sound. Down, Up
//! and Enter each have a stretch of their own that holds sound too, after
//! the case has waited for 700 ms of silence, which is the end of what the
//! boot manager was saying: with the countdown stopped, nothing more is
//! said until a key. Enter's stretch runs to the start of slot A.
//! The system starts, and the kernel's own HD Audio driver finds the
//! controller as the firmware left it: its log lines of this start name
//! the codec, and *audio test* plays its tones on the right channels, as
//! *audio-hda* checks them.
//!
//! What the case cannot tell is which words were said. A recording holds
//! sound, not text, so the host tests of the boot manager's speech check
//! the words, and this case checks that the sound card plays them. It
//! cannot tell that a new sentence cut off the one before, because the
//! stretch after a key is told from the one before only by a silence in
//! between, and under emulation a gap inside a sentence can be longer
//! than the 700 ms it waits for. It does not hear a countdown's "5
//! seconds" either: the countdown is stopped before speech is on, and
//! *boot-manager-speech-kept* lets a countdown run, but a recording tells
//! that word from the others no better.

use super::super::*;
use super::start_menu::cut_short;
use super::update_stage::{power_off, started};

/// QEMU's HD Audio controller with an output codec, played to nothing:
/// wavcapture records what the codec is given. *audio-hda* has the same.
pub(super) const HD_AUDIO: &[&str] = &[
    "-audiodev",
    "none,id=snd0",
    "-device",
    "intel-hda",
    "-device",
    "hda-output,audiodev=snd0",
];

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-speech",
    about: "Ctrl+Alt+S in the boot manager's start-trouble screen turns its speech on: the serial port names the codec it plays through, the recording of QEMU's HD Audio codec is silent before the key and holds sound after it and after Down, Up and Enter, and the kernel's own HD Audio driver then plays audio test's tones (design 1.2 step 1c)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: HD_AUDIO,
    script: boot_manager_speech,
    disks: &[],
    second: None,
};

/// The floor of a 10 ms block's loudness, as a fraction of full scale:
/// *audio-hda* finds its tones with it, and it is far below speech and
/// far above the noise of a codec that plays nothing, which is exact zeros.
const FLOOR: f64 = 0.005;

/// The sound a stretch must hold, in milliseconds of blocks over the floor.
const SOUND_MS: usize = 200;

/// How long the case listens after a key, in seconds: more than the first
/// words of what the key makes the boot manager say.
const LISTEN_S: u64 = 3;

/// How long a stretch of silence must last before the next key, in
/// milliseconds, and how long the case waits for one, in seconds. The
/// waiting is for the boot manager to say a whole screen: about eight
/// seconds, slower under emulation.
const QUIET_MS: u64 = 700;
const QUIET_WAIT_S: u64 = 60;

/// What a recording holds, in 10 ms blocks of both channels together.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Heard {
    /// Milliseconds of blocks louder than [`FLOOR`].
    pub sound_ms: usize,
    /// Milliseconds recorded.
    pub recorded_ms: usize,
}

/// Reads the WAV file `bytes` as QEMU's wavcapture writes it, 48000 Hz
/// 16 bits in two channels, and says how much of it is sound.
pub(super) fn heard(bytes: &[u8]) -> Result<Heard, String> {
    let wav = audio::wav::parse(bytes).map_err(|why| format!("not a WAV file: {why}"))?;
    if (wav.rate, wav.channels) != (48000, 2) {
        return Err(format!("{} Hz in {} channels, not 48000 Hz in 2", wav.rate, wav.channels));
    }
    let mut samples = Vec::new();
    audio::convert::to_s16(wav.data, wav.encoding, &mut samples);
    // Both channels of a block together: speech is played on both.
    let all = audio::detect::channel(&samples, 1, 0);
    let block = 2 * (wav.rate as usize / 100);
    let blocks = all.chunks_exact(block);
    let recorded_ms = blocks.len() * 10;
    let loud = blocks.filter(|chunk| audio::detect::rms(chunk) > FLOOR * 32768.0).count();
    Ok(Heard { sound_ms: loud * 10, recorded_ms })
}

/// Records what the sound card is given while `during` runs, in the file
/// `name`.wav of the case's folder, and says what it holds. The capture
/// ends when `during` fails too.
pub(super) fn listening(
    vm: &mut Vm,
    name: &str,
    during: impl FnOnce(&mut Vm) -> Result<(), String>,
) -> Result<Heard, String> {
    let recording = vm.dir().join(format!("{name}.wav"));
    let _ = std::fs::remove_file(&recording);
    vm.monitor(&format!("wavcapture {} snd0 48000 16 2", recording.display()))?;
    let done = during(vm);
    let stopped = vm.monitor("stopcapture 0");
    done?;
    stopped?;
    let bytes =
        std::fs::read(&recording).map_err(|why| format!("{}: {why}", recording.display()))?;
    heard(&bytes).map_err(|why| format!("{}: {why}", recording.display()))
}

/// Fails unless `heard` holds sound; `when` says which stretch it is.
pub(super) fn holds_sound(heard: &Heard, when: &str) -> Result<(), String> {
    if heard.sound_ms < SOUND_MS {
        return Err(format!(
            "{when}: {} ms of sound in {} ms recorded, not the {SOUND_MS} ms of speech",
            heard.sound_ms, heard.recorded_ms
        ));
    }
    Ok(())
}

/// Waits until the codec is given nothing for [`QUIET_MS`].
fn wait_for_silence(vm: &mut Vm) -> Result<(), String> {
    let until = std::time::Instant::now() + Duration::from_secs(QUIET_WAIT_S);
    loop {
        let heard = listening(vm, "quiet", |_| {
            std::thread::sleep(Duration::from_millis(QUIET_MS));
            Ok(())
        })?;
        if heard.sound_ms == 0 {
            return Ok(());
        }
        if std::time::Instant::now() >= until {
            return Err(format!(
                "the boot manager was still speaking {QUIET_WAIT_S} s after it began: the last \
                 {QUIET_MS} ms held {} ms of sound",
                heard.sound_ms
            ));
        }
    }
}

/// Presses `key`, and listens for [`LISTEN_S`] seconds.
fn after_key(vm: &mut Vm, name: &str, key: &str) -> Result<Heard, String> {
    listening(vm, name, |vm| {
        vm.press(&[key])?;
        std::thread::sleep(Duration::from_secs(LISTEN_S));
        Ok(())
    })
}

/// Turns speech on, moves the choice down and up, starts Dukovo, and
/// listens throughout.
fn boot_manager_speech(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    cut_short(vm)?;
    // Within the screen's second, before the listening below: the
    // countdown would start Dukovo while the case listened.
    vm.press(&["down"])?;
    vm.press(&["up"])?;

    // The screen is up and speech is off: the sound card is not opened.
    let quiet = listening(vm, "speech-before", |_| {
        std::thread::sleep(Duration::from_secs(2));
        Ok(())
    })?;
    if quiet.sound_ms != 0 {
        return Err(format!(
            "the menu played {} ms of sound with speech off, before Ctrl+Alt+S",
            quiet.sound_ms
        ));
    }

    let on = listening(vm, "speech-on", |vm| {
        vm.press(&["ctrl-alt-s"])?;
        vm.expect("speech: playing through")?;
        std::thread::sleep(Duration::from_secs(LISTEN_S));
        Ok(())
    })?;
    holds_sound(&on, "after Ctrl+Alt+S")?;

    wait_for_silence(vm)?;
    holds_sound(&after_key(vm, "speech-down", "down")?, "after Down")?;
    wait_for_silence(vm)?;
    holds_sound(&after_key(vm, "speech-up", "up")?, "after Up")?;
    wait_for_silence(vm)?;

    // Enter says what starts, to its end, and the boot manager gives the
    // sound card back before the kernel starts. The log has the first
    // start's lines of the kernel's driver too, so the case looks for
    // these from here on.
    let starting = listening(vm, "speech-enter", |vm| {
        vm.skip_output();
        vm.press(&["ret"])?;
        vm.expect_ahead("Audio: hda0 is an HD Audio codec at ")?;
        vm.expect_ahead("Audio: hda0 plays through the line out")?;
        vm.expect_ahead("audiod: playing through hda0 at 70%")?;
        started(vm, 'a')
    })?;
    holds_sound(&starting, "from Enter to the start of slot A")?;

    // The kernel's driver plays through the controller it was given back.
    vm.expect_screen(&["# "])?;
    super::audio_hda::play_tones(vm, "boot-manager-speech-kernel.wav")?;
    power_off(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAV file of `seconds` of 48000 Hz stereo whose samples `sample`
    /// gives, by the frame.
    fn wav(seconds: usize, sample: impl Fn(usize) -> i16) -> Vec<u8> {
        let frames = 48000 * seconds;
        let mut bytes = audio::wav::header(48000, 2, frames as u32).to_vec();
        for frame in 0..frames {
            let value = sample(frame).to_le_bytes();
            bytes.extend_from_slice(&value);
            bytes.extend_from_slice(&value);
        }
        bytes
    }

    /// A tone of 440 Hz at `amplitude`, in the frames from `from` to `to`.
    fn tone(from: usize, to: usize, amplitude: f64) -> impl Fn(usize) -> i16 {
        move |frame| {
            if !(from..to).contains(&frame) {
                return 0;
            }
            let phase = 2.0 * std::f64::consts::PI * 440.0 * frame as f64 / 48000.0;
            (amplitude * phase.sin()) as i16
        }
    }

    #[test]
    fn silence_holds_no_sound() {
        let found = heard(&wav(2, |_| 0)).unwrap();
        assert_eq!(found, Heard { sound_ms: 0, recorded_ms: 2000 });
    }

    #[test]
    fn a_recording_with_nothing_in_it_holds_no_sound() {
        let found = heard(&audio::wav::header(48000, 2, 0)).unwrap();
        assert_eq!(found, Heard { sound_ms: 0, recorded_ms: 0 });
    }

    #[test]
    fn a_burst_of_speech_loud_is_counted_in_blocks() {
        // 300 ms at 8 percent of full scale, in the middle of two seconds.
        let found = heard(&wav(2, tone(24000, 24000 + 14400, 0.08 * 32768.0 * std::f64::consts::SQRT_2))).unwrap();
        assert_eq!(found.recorded_ms, 2000);
        assert!((290..=310).contains(&found.sound_ms), "{found:?}");
    }

    #[test]
    fn a_hiss_under_the_floor_is_not_sound() {
        // A sine of RMS a third of the floor.
        let found = heard(&wav(1, tone(0, 48000, FLOOR / 3.0 * 32768.0 * std::f64::consts::SQRT_2))).unwrap();
        assert_eq!(found.sound_ms, 0);
    }

    #[test]
    fn a_recording_in_another_format_is_refused() {
        let mut slow = audio::wav::header(44100, 2, 100).to_vec();
        slow.extend_from_slice(&[0; 400]);
        assert!(heard(&slow).unwrap_err().contains("44100 Hz"));
        assert!(heard(b"RIFF").unwrap_err().contains("not a WAV file"));
    }

    #[test]
    fn sound_must_reach_the_least_a_sentence_takes() {
        let few = Heard { sound_ms: SOUND_MS - 10, recorded_ms: 3000 };
        let enough = Heard { sound_ms: SOUND_MS, recorded_ms: 3000 };
        assert!(holds_sound(&few, "after Down").unwrap_err().starts_with("after Down: 190 ms"));
        assert!(holds_sound(&enough, "after Down").is_ok());
    }
}
