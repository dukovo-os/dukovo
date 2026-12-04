// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The player: what the boot manager says, as periods of 48 kHz 16-bit
//! samples handed to a sound output (design 1.2 step 1c, 5).
//!
//! What to say is a queue of [`Piece`]s, each a clip's samples or a gap of
//! silence, at the recordings' rate. [`Player::pump`], which the menu's
//! 10 ms tick calls, hands the output as many 20 ms periods as it takes
//! and starts it; once the queue has played to its end the output is
//! stopped, so that a menu with nothing to say keeps no stream running.
//! [`Player::say`] cuts off what is being said: the output drops the
//! periods it holds and the queue starts again from the new words.
//!
//! The output is a trait so that the player is tested on the host; the
//! program's output is the machine's HD Audio controller through the
//! kernel's driver (`src/sound.rs`).

use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;

use super::resample::{self, Resampler};
use super::transcribe::Said;
use super::vocabulary::Clip;

/// The frames of one period: 20 ms at the output's rate.
pub const PERIOD_FRAMES: usize = (resample::TO / 50) as usize;

/// How many periods the output holds at most: 160 ms of sound ahead.
pub const PERIODS: u32 = 8;

/// The silence between two words: 60 ms, in the recordings' samples.
pub const WORD_GAP: u32 = resample::FROM * 60 / 1000;

/// The silence between two sentences: 250 ms.
pub const SENTENCE_GAP: u32 = resample::FROM / 4;

/// Input samples of silence after the last piece, so that the resampler's
/// window has moved past the last sample of sound.
const TAIL: u32 = 4;

/// One piece of what is said, at the recordings' rate.
#[derive(Clone, Debug)]
pub enum Piece<S> {
    /// A clip's samples.
    Sound(S),
    /// This many samples of silence.
    Silence(u32),
}

/// The pieces that say `said`: each word's recording, with [`WORD_GAP`]
/// between two words and [`SENTENCE_GAP`] where a sentence ends. `samples`
/// gives a recording's samples.
pub fn pieces<S>(said: &[Said], mut samples: impl FnMut(Clip) -> S) -> Vec<Piece<S>> {
    let mut pieces = Vec::new();
    let mut gap = 0;
    for item in said {
        match *item {
            Said::Stop => gap = SENTENCE_GAP,
            Said::Word(clip) => {
                if !pieces.is_empty() {
                    pieces.push(Piece::Silence(gap.max(WORD_GAP)));
                }
                pieces.push(Piece::Sound(samples(clip)));
                gap = 0;
            }
        }
    }
    pieces
}

/// A sound output the player hands periods to.
pub trait Output {
    /// Whether a period can be handed over now.
    fn ready(&self) -> bool;
    /// Hands over one period; false if it was not taken.
    fn submit(&mut self, period: &[u8]) -> bool;
    /// Notes the periods that have played since the last call.
    fn collect(&mut self);
    /// Periods handed over that have not played yet.
    fn in_flight(&self) -> u32;
    /// Starts playing the periods handed over; false if it did not start.
    fn start(&mut self) -> bool;
    /// Stops playing and drops the periods not yet played; false if it
    /// did not stop.
    fn stop(&mut self) -> bool;
    /// Whether the output has failed and plays nothing more.
    fn failed(&self) -> bool;
}

/// What a [`Player::pump`] left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pumped {
    /// Words are still being said, or are still in the output.
    Speaking,
    /// Everything said has played; the output is stopped.
    Quiet,
    /// The output failed: the queue is dropped, and nothing more plays.
    Failed,
}

/// The player.
#[derive(Debug)]
pub struct Player<S> {
    queue: VecDeque<Piece<S>>,
    resampler: Resampler,
    channels: u8,
    /// Input samples of silence left after the queue ends.
    tail: u32,
    /// Whether the output was started and not stopped since.
    playing: bool,
    /// A period's samples, reused.
    samples: Vec<i16>,
}

impl<S: Iterator<Item = i16>> Player<S> {
    /// A player for an output of `channels` (1 or 2), with nothing to say.
    #[must_use]
    pub fn new(channels: u8) -> Player<S> {
        Player {
            queue: VecDeque::new(),
            resampler: Resampler::new(),
            channels: channels.clamp(1, 2),
            tail: 0,
            playing: false,
            samples: vec![0; PERIOD_FRAMES],
        }
    }

    /// Says `pieces` in place of whatever is being said.
    pub fn say(&mut self, output: &mut dyn Output, pieces: impl IntoIterator<Item = Piece<S>>) {
        if self.playing {
            // An output that does not stop fails its next pump instead.
            let _ = output.stop();
            self.playing = false;
        }
        self.queue.clear();
        self.queue.extend(pieces);
        self.resampler = Resampler::new();
        self.tail = if self.queue.is_empty() { 0 } else { TAIL };
    }

    /// Whether anything is left to say or to play.
    #[must_use]
    pub fn speaking(&self) -> bool {
        self.has_more() || self.playing
    }

    /// Hands the output what it takes, starts it, and stops it once all
    /// has played.
    pub fn pump(&mut self, output: &mut dyn Output) -> Pumped {
        if output.failed() {
            return self.fail();
        }
        output.collect();
        let mut submitted = false;
        while self.has_more() && output.ready() {
            let period = self.period();
            if !output.submit(&period) {
                break;
            }
            submitted = true;
        }
        if submitted && !self.playing {
            if !output.start() {
                return self.fail();
            }
            self.playing = true;
        }
        if self.playing && !self.has_more() && output.in_flight() == 0 {
            self.playing = false;
            if !output.stop() {
                return self.fail();
            }
        }
        if output.failed() {
            return self.fail();
        }
        if self.speaking() { Pumped::Speaking } else { Pumped::Quiet }
    }

    fn fail(&mut self) -> Pumped {
        self.queue.clear();
        self.tail = 0;
        self.playing = false;
        Pumped::Failed
    }

    fn has_more(&self) -> bool {
        !self.queue.is_empty() || self.tail > 0
    }

    /// The next period's bytes: little-endian samples, the same in each
    /// channel.
    fn period(&mut self) -> Vec<u8> {
        let mut samples = core::mem::take(&mut self.samples);
        let (queue, tail) = (&mut self.queue, &mut self.tail);
        self.resampler.fill(&mut samples, &mut || next_input(queue, tail));
        let channels = usize::from(self.channels);
        let mut bytes = Vec::with_capacity(samples.len() * channels * 2);
        for sample in &samples {
            for _ in 0..channels {
                bytes.extend_from_slice(&sample.to_le_bytes());
            }
        }
        self.samples = samples;
        bytes
    }
}

/// The queue's next input sample, or silence once it has ended.
fn next_input<S: Iterator<Item = i16>>(queue: &mut VecDeque<Piece<S>>, tail: &mut u32) -> i16 {
    loop {
        match queue.front_mut() {
            None => {
                *tail = tail.saturating_sub(1);
                return 0;
            }
            Some(Piece::Sound(samples)) => match samples.next() {
                Some(sample) => return sample,
                None => {
                    queue.pop_front();
                }
            },
            Some(Piece::Silence(left)) => {
                if *left > 0 {
                    *left -= 1;
                    return 0;
                }
                queue.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An output that plays one period at each `collect`.
    #[derive(Default)]
    struct Fake {
        held: VecDeque<Vec<u8>>,
        played: Vec<Vec<u8>>,
        running: bool,
        starts: u32,
        stops: u32,
        dropped: usize,
        failed: bool,
    }

    impl Output for Fake {
        fn ready(&self) -> bool {
            !self.failed && (self.held.len() as u32) < PERIODS
        }
        fn submit(&mut self, period: &[u8]) -> bool {
            if !self.ready() {
                return false;
            }
            self.held.push_back(period.to_vec());
            true
        }
        fn collect(&mut self) {
            if self.running
                && let Some(period) = self.held.pop_front()
            {
                self.played.push(period);
            }
        }
        fn in_flight(&self) -> u32 {
            self.held.len() as u32
        }
        fn start(&mut self) -> bool {
            self.running = true;
            self.starts += 1;
            true
        }
        fn stop(&mut self) -> bool {
            self.running = false;
            self.stops += 1;
            self.dropped += self.held.len();
            self.held.clear();
            true
        }
        fn failed(&self) -> bool {
            self.failed
        }
    }

    type Clip = alloc::vec::IntoIter<i16>;

    fn clip(level: i16, samples: usize) -> Piece<Clip> {
        Piece::Sound(vec![level; samples].into_iter())
    }

    /// Pumps until quiet, at most `limit` times.
    fn run(player: &mut Player<Clip>, output: &mut Fake, limit: usize) -> usize {
        for pumps in 1..=limit {
            if player.pump(output) == Pumped::Quiet {
                return pumps;
            }
        }
        panic!("still speaking after {limit} pumps");
    }

    /// The left channel of what played.
    fn left(output: &Fake, channels: usize) -> Vec<i16> {
        output
            .played
            .iter()
            .flat_map(|period| {
                period
                    .chunks(2 * channels)
                    .map(|frame| i16::from_le_bytes([frame[0], frame[1]]))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    #[test]
    fn a_clip_plays_whole_at_the_outputs_rate_and_the_output_stops_after() {
        let mut output = Fake::default();
        let mut player = Player::new(2);
        player.say(&mut output, [clip(1000, 2205)]);
        assert!(player.speaking());
        run(&mut player, &mut output, 100);
        assert_eq!((output.starts, output.stops), (1, 1));
        assert_eq!(output.dropped, 0);
        let played = left(&output, 2);
        let loud = played.iter().filter(|&&sample| sample == 1000).count();
        // A tenth of a second is 4,800 frames at 48 kHz; the cubic's edges
        // take a few.
        assert!((4790..=4800).contains(&loud), "{loud}");
        assert_eq!(played.len() % PERIOD_FRAMES, 0);
        assert!(!player.speaking());
    }

    #[test]
    fn both_channels_carry_the_sample_and_a_mono_output_gets_one() {
        let mut stereo = Fake::default();
        let mut player = Player::new(2);
        player.say(&mut stereo, [clip(-7, 500)]);
        run(&mut player, &mut stereo, 100);
        assert_eq!(stereo.played[0].len(), PERIOD_FRAMES * 4);
        assert!(stereo.played[0].chunks(4).all(|frame| frame[..2] == frame[2..]));
        let mut mono = Fake::default();
        let mut player = Player::new(1);
        player.say(&mut mono, [clip(-7, 500)]);
        run(&mut player, &mut mono, 100);
        assert_eq!(mono.played[0].len(), PERIOD_FRAMES * 2);
    }

    #[test]
    fn a_gap_is_silence_between_the_clips() {
        let mut output = Fake::default();
        let mut player = Player::new(2);
        player.say(&mut output, [clip(2000, 2205), Piece::Silence(SENTENCE_GAP), clip(2000, 2205)]);
        run(&mut player, &mut output, 200);
        let played = left(&output, 2);
        let first = played.iter().position(|&sample| sample == 2000).unwrap();
        let end = first + played[first..].iter().position(|&sample| sample == 0).unwrap();
        let next = end + played[end..].iter().position(|&sample| sample == 2000).unwrap();
        // 250 ms is 12,000 frames; the cubic's edges take a few.
        assert!((11_990..=12_010).contains(&(next - end)), "{}", next - end);
    }

    #[test]
    fn saying_more_cuts_off_what_is_being_said() {
        let mut output = Fake::default();
        let mut player = Player::new(2);
        player.say(&mut output, [clip(1111, 22_050)]);
        player.pump(&mut output);
        player.pump(&mut output);
        assert!(output.running);
        player.say(&mut output, [clip(2222, 2205)]);
        assert_eq!(output.stops, 1);
        assert!(output.dropped > 0);
        run(&mut player, &mut output, 100);
        assert_eq!(output.starts, 2);
        let played = left(&output, 2);
        let cut = played.iter().rposition(|&sample| sample == 1111).unwrap();
        assert!(played[cut + 1..].iter().all(|&sample| sample != 1111));
        assert!(played[cut + 1..].contains(&2222));
    }

    #[test]
    fn a_failed_output_drops_the_queue_and_plays_nothing_more() {
        let mut output = Fake::default();
        let mut player = Player::new(2);
        player.say(&mut output, [clip(1000, 22_050)]);
        player.pump(&mut output);
        output.failed = true;
        assert_eq!(player.pump(&mut output), Pumped::Failed);
        assert!(!player.speaking());
        assert_eq!(player.pump(&mut output), Pumped::Failed);
    }

    #[test]
    fn words_have_a_short_gap_between_them_and_sentences_a_long_one() {
        use crate::speech::transcribe::Said;
        use crate::speech::vocabulary::{Clip, clip_of};

        let (one, two) = (clip_of("one"), clip_of("two"));
        let said = [
            Said::Stop,
            Said::Word(one),
            Said::Word(two),
            Said::Stop,
            Said::Stop,
            Said::Word(one),
            Said::Stop,
        ];
        let shape: Vec<(usize, u32)> = pieces(&said, Clip::index)
            .into_iter()
            .map(|piece| match piece {
                Piece::Sound(index) => (index, 0),
                Piece::Silence(samples) => (usize::MAX, samples),
            })
            .collect();
        let gap = |samples| (usize::MAX, samples);
        assert_eq!(
            shape,
            [
                (one.index(), 0),
                gap(WORD_GAP),
                (two.index(), 0),
                gap(SENTENCE_GAP),
                (one.index(), 0)
            ]
        );
    }

    #[test]
    fn nothing_to_say_starts_nothing() {
        let mut output = Fake::default();
        let mut player: Player<Clip> = Player::new(2);
        player.say(&mut output, []);
        assert_eq!(player.pump(&mut output), Pumped::Quiet);
        assert_eq!(output.starts, 0);
    }
}
