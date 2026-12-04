// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu's voice (design 1.2 step 1c, 3.3 and 5): the recordings, the
//! sound card and the player together.
//!
//! [`recordings`] reads `speech.dat` once, from the partition the boot
//! manager started from, and only the file this boot manager was built
//! with: its name and its whole SHA-256 are the ones `ob` wrote into the
//! program. [`Voice::open`] opens the sound card ([`Sound::open`]) for
//! them; the session opens a voice when speech is turned on and drops it
//! before anything starts, which gives the sound card back as the firmware
//! left it.
//!
//! If speech is silent, the line below the menu says why: the speech file
//! (`EFI/Dukovo/speech-<hash>.dat`) or the sound card. If it says the
//! file is not the one this boot manager was built with, whatever wrote
//! the boot manager did not write its speech file beside it.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;

use boot_manager::speech::adpcm::Decoder;
use boot_manager::speech::data::{self, Speech};
use boot_manager::speech::player::{self, Player, Pumped};
use boot_manager::speech::transcribe::Said;
use efiapi::{Firmware, event};

use crate::disk::Disk;
use crate::sound::Sound;

/// The folder of the speech file, on the partition the boot manager
/// started from, whichever path it was started as.
const FOLDER: &str = "EFI/Dukovo";

/// The time between two looks at the player while words are said to the
/// end.
const STEP_MS: u32 = 10;

/// The recordings, read once and kept until the program ends: the
/// player's clips are read from them while the session runs, and a start
/// that succeeds never returns to free them.
///
/// # Errors
///
/// Why there is no speech: a build without a speech file, a file that is
/// missing, cannot be read, or is not the one this boot manager was built
/// with.
pub fn recordings(disk: &Disk<'_>) -> Result<&'static Speech<'static>, String> {
    let (Some(name), Some(expected)) = (data::file_name(), data::EXPECTED) else {
        return Err(String::from("this boot manager was built without its recordings"));
    };
    let path = format!("{FOLDER}/{name}");
    let bytes = match disk.read_file(&path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Err(format!("{path} is not there")),
        Err(status) => return Err(format!("{path} cannot be read: {status}")),
    };
    if !data::check(&bytes, &expected) {
        return Err(format!("{path} is not the file this boot manager was built with"));
    }
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    let speech =
        data::parse(bytes).map_err(|damaged| format!("{path} cannot be read: {damaged:?}"))?;
    Ok(Box::leak(Box::new(speech)))
}

/// The sound card and the player, saying the recordings.
pub struct Voice<'fw> {
    sound: Sound<'fw>,
    player: Player<Decoder<'static>>,
    recordings: &'static Speech<'static>,
}

impl<'fw> Voice<'fw> {
    /// The voice of `recordings`, on the machine's sound card.
    ///
    /// # Errors
    ///
    /// Why the sound card does not play ([`Sound::open`]).
    pub fn open(
        firmware: &'fw Firmware,
        recordings: &'static Speech<'static>,
    ) -> Result<Voice<'fw>, String> {
        let sound = Sound::open(firmware)?;
        let player = Player::new(sound.channels());
        Ok(Voice { sound, player, recordings })
    }

    /// The codec that plays, as `vendor:device`.
    pub fn codec(&self) -> &str {
        self.sound.codec()
    }

    /// Says `said` in place of whatever is being said.
    pub fn say(&mut self, said: &[Said]) {
        let recordings = self.recordings;
        let pieces = player::pieces(said, |clip| recordings.clip(clip));
        self.player.say(&mut self.sound, pieces);
    }

    /// Plays on: the session calls it at each tick.
    pub fn pump(&mut self) -> Pumped {
        self.player.pump(&mut self.sound)
    }

    /// Says `said` and waits until it has played, or `limit_ms` passed.
    pub fn say_to_end(&mut self, firmware: &Firmware, said: &[Said], limit_ms: u32) -> Pumped {
        self.say(said);
        let mut waited = 0;
        loop {
            let pumped = self.pump();
            if pumped != Pumped::Speaking || waited >= limit_ms {
                return pumped;
            }
            // A stall the firmware refuses is a shorter wait.
            let _ = event::stall(firmware, usize::try_from(STEP_MS * 1000).unwrap_or(0));
            waited += STEP_MS;
        }
    }
}
