// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why the computer is slow, hot or loud: the one sentence of the window,
//! from the seconds that were measured. It is pure, and never names a cause
//! that was not measured.
//!
//! Each part has a strain for each second: 1 is where it holds other work up.
//! That is where work waited for it for a fifth of the time, once the kernel
//! counts that, and until then where the part was busy for nine tenths of it.
//! A part is the cause when its strain over the last half minute is 1 or more.
//! One that is the cause already stays it a little longer, so that the
//! sentence does not come and go with each second.
//!
//! The program named is the one that used most of the part, if it used over a
//! third. If none did, the sentence names the part alone. One that is named
//! stays so until another uses a quarter more, and a number is told anew only
//! once it is another one ([`calm`]): of two programs that use as much, or of
//! digits that change each second, nobody reads a sentence.
//!
//! When the sentence is wrong, write the seconds down as a test here and look
//! at `strain`.

use std::time::Duration;

use crate::programs::ProgramId;
use crate::read::Volume;
use crate::second::{Second, Used, mean, middle};

/// How long a part holds work up before it is a cause, and how many seconds
/// are measured before anything is said.
pub const OVER: Duration = Duration::from_secs(30);
const FEWEST: usize = 3;

/// The share of the time that work waits for a part that holds it up, and the
/// share that a part is busy where the waiting is not known.
const WAITED: f64 = 0.2;
const BUSY: f64 = 0.9;

/// The share of the memory that programs can still have, below which it is
/// short, and the bytes a second to swap and back that show it.
const LEFT: f64 = 0.05;
const SWAPPING: f64 = 8e6;

/// The share of a drive that is in use when it is full, as metricsd(8) warns
/// of it, and the degrees below a sensor's limit where it is hot.
const FULL: f64 = 0.97;
const NEAR: f64 = 5.0;

/// The share in use at which a drive that was full is it no more.
const FULL_NO_MORE: f64 = 0.96;

/// The share of a part that a program used over which it is named.
const MOST: f64 = 1.0 / 3.0;

/// How many times as much as the program that is named another one uses, to be
/// named in its place.
const AHEAD: f64 = 1.25;

/// The share by which a number is another one than the one that was told.
const ANOTHER: f64 = 0.05;

/// How far one second counts, so that a single wild one is no cause.
const STRAIN_MOST: f64 = 1.25;

/// The strain at which what is the cause already is it no more, and the
/// seconds without it that do not end it.
const STAYS: f64 = 0.85;
const PAUSE: Duration = Duration::from_secs(5);

/// A part of the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Processor,
    Memory,
    Disk,
    Network,
    Heat,
}

/// What a sentence says besides the part and the program.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// The bytes a second to and from the disk, and whether work was measured
    /// to wait.
    Disk {
        rate: f64,
        waits: bool,
    },
    /// The share of all processors in use.
    Processor {
        share: f64,
    },
    /// A program that has this many processors' whole time, while others are
    /// free.
    Core {
        cores: f64,
    },
    /// The bytes that programs can still have.
    Memory {
        left: u64,
    },
    /// Bytes a second, both ways.
    Network {
        rate: f64,
    },
    Heat {
        celsius: f64,
        limit: f64,
    },
    /// The bytes that are left on the drive at this place.
    Full {
        place: String,
        left: u64,
    },
}

/// Why the computer is slow.
#[derive(Clone, Debug, PartialEq)]
pub struct Cause {
    pub what: What,
    /// The program that used most of it.
    pub by: Option<ProgramId>,
    /// How long it has been so, as far as it was measured.
    pub lasts: Duration,
}

impl Cause {
    /// The part whose tile shows it.
    pub fn part(&self) -> Part {
        match self.what {
            What::Disk { .. } | What::Full { .. } => Part::Disk,
            What::Processor { .. } | What::Core { .. } => Part::Processor,
            What::Memory { .. } => Part::Memory,
            What::Network { .. } => Part::Network,
            What::Heat { .. } => Part::Heat,
        }
    }
}

/// What the window says.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Why {
    /// Too little was measured.
    #[default]
    Looking,
    /// Nothing slows the computer, as far as was measured.
    Fine,
    Because(Cause),
    /// No part gives a number.
    Unknown,
}

/// The strain of `part` in `second`; none when it was not measured.
fn strain(second: &Second, part: Part) -> Option<f64> {
    let waited = |waited: Option<f64>| waited.map(|share| share / WAITED);
    let strain = match part {
        Part::Processor => {
            waited(second.waited.processor).or_else(|| second.processor.map(|busy| busy / BUSY))?
        }
        Part::Disk => waited(second.waited.disk)
            .or_else(|| second.disk.as_ref().map(|disk| disk.busy / BUSY))?,
        Part::Memory => waited(second.waited.memory).or_else(|| {
            let memory = second.memory?;
            let left = memory.available as f64 / memory.total as f64;
            let swapping = second.swapping.unwrap_or(0.0) / SWAPPING;
            Some(swapping.max(LEFT / left.max(LEFT / STRAIN_MOST)))
        })?,
        Part::Network => {
            let network = second.network?;
            network.down.max(network.up) / network.speed.filter(|&speed| speed > 0.0)? / BUSY
        }
        Part::Heat => {
            let (celsius, limit) = second.heat?.nearest?;
            celsius / (limit - NEAR)
        }
    };
    Some(strain.min(STRAIN_MOST))
}

/// The program that used most of what `share` tells, if that is over a third;
/// `named` was it until now.
fn who(used: &[Used], named: Option<ProgramId>, share: impl Fn(&Used) -> f64) -> Option<ProgramId> {
    let share = |used: &Used| share(used) * ahead(used, named);
    let most = used.iter().max_by(|a, b| share(a).total_cmp(&share(b)))?;
    (share(most) > MOST).then_some(most.program)
}

/// By how much the program that is `named` counts more than another.
fn ahead(used: &Used, named: Option<ProgramId>) -> f64 {
    if named == Some(used.program) { AHEAD } else { 1.0 }
}

/// The number that is told in the place of `now` where `told` was: the same,
/// while the two are near.
fn calm(now: f64, told: f64) -> f64 {
    if (now - told).abs() <= told.abs() * ANOTHER { told } else { now }
}

/// As [`calm`], for bytes.
fn calm_bytes(now: u64, told: u64) -> u64 {
    if now.abs_diff(told) <= told / 20 { told } else { now }
}

/// `now` with the numbers that `told` had, where it is of the same and they
/// are near.
fn calmed(now: What, told: Option<&What>) -> What {
    match (now, told) {
        (What::Disk { rate, waits }, Some(What::Disk { rate: told, .. })) => {
            What::Disk { rate: calm(rate, *told), waits }
        }
        (What::Processor { share }, Some(What::Processor { share: told })) => {
            What::Processor { share: calm(share, *told) }
        }
        (What::Core { cores }, Some(What::Core { cores: told })) => {
            What::Core { cores: calm(cores, *told) }
        }
        (What::Memory { left }, Some(What::Memory { left: told })) => {
            What::Memory { left: calm_bytes(left, *told) }
        }
        (What::Network { rate }, Some(What::Network { rate: told })) => {
            What::Network { rate: calm(rate, *told) }
        }
        (What::Full { place, left }, Some(What::Full { place: before, left: told }))
            if place == *before =>
        {
            What::Full { place, left: calm_bytes(left, *told) }
        }
        (now, _) => now,
    }
}

/// How long it has held up to the last of `seconds`, for which `holds` says
/// whether it did: a pause of some seconds does not end it.
fn lasts(seconds: &[Second], holds: impl Fn(&Second) -> bool) -> Duration {
    let Some(last) = seconds.last() else { return Duration::ZERO };
    let mut from = last.at;
    for second in seconds.iter().rev() {
        if from.saturating_sub(second.at) > PAUSE {
            break;
        }
        if holds(second) {
            from = second.at;
        }
    }
    last.at.saturating_sub(from)
}

/// Why the computer is slow, from `seconds`, the oldest first, for a window
/// that said `before`.
pub fn why(seconds: &[Second], before: &Why) -> Why {
    if seconds.len() < FEWEST {
        return Why::Looking;
    }
    let ends = seconds.last().map_or(Duration::ZERO, |last| last.at);
    // What was measured before the window was hidden says nothing of now.
    let lately = &seconds[seconds.partition_point(|second| second.at + OVER <= ends)..];
    let Some(last) = lately.last().filter(|_| lately.len() >= FEWEST) else {
        return Why::Looking;
    };
    let was = match before {
        Why::Because(cause) => Some(cause),
        _ => None,
    };
    let used = middle(lately);

    let mut measured = false;
    // What holds up the most else comes first: memory that runs short has
    // the disk busy too, and what waits for a disk leaves the processor free.
    for part in [Part::Memory, Part::Disk, Part::Processor, Part::Heat, Part::Network] {
        let Some(mean) = mean(lately.iter().filter_map(|second| strain(second, part))) else {
            continue;
        };
        measured = true;
        let stays = was.is_some_and(|cause| {
            cause.part() == part && !matches!(cause.what, What::Core { .. } | What::Full { .. })
        });
        if mean < if stays { STAYS } else { 1.0 } {
            continue;
        }
        let named = was.filter(|cause| cause.part() == part).and_then(|cause| cause.by);
        let Some((what, by)) = told(lately, part, &used, named) else { continue };
        let what = calmed(what, was.map(|cause| &cause.what));
        let holds = |second: &Second| strain(second, part).is_some_and(|strain| strain >= STAYS);
        return Why::Because(Cause { what, by, lasts: lasts(seconds, holds) });
    }
    if let Some(what) = full(&last.volumes, was) {
        let what = calmed(what, was.map(|cause| &cause.what));
        return Why::Because(Cause { what, by: None, lasts: Duration::ZERO });
    }
    if let Some(cause) = core(seconds, last.cores, &used, was) {
        return Why::Because(cause);
    }
    if measured { Why::Fine } else { Why::Unknown }
}

/// The drive that is full: the one that was it already, if it still is.
fn full(volumes: &[Volume], was: Option<&Cause>) -> Option<What> {
    let before = was.and_then(|cause| match &cause.what {
        What::Full { place, .. } => Some(place),
        _ => None,
    });
    let used = |volume: &Volume| 1.0 - volume.free as f64 / volume.size as f64;
    let still =
        volumes.iter().find(|volume| Some(&volume.place) == before && used(volume) >= FULL_NO_MORE);
    let full = still.or_else(|| volumes.iter().find(|volume| used(volume) >= FULL))?;
    Some(What::Full { place: full.place.clone(), left: full.free })
}

/// What the sentence about `part` says of `lately`, and who used most of it,
/// where it `named` a program already.
fn told(
    lately: &[Second],
    part: Part,
    used: &[Used],
    named: Option<ProgramId>,
) -> Option<(What, Option<ProgramId>)> {
    let last = lately.last()?;
    Some(match part {
        Part::Disk => {
            let rate = |second: &Second| second.disk.as_ref().map(|disk| disk.rate);
            let rate = mean(lately.iter().filter_map(rate)).unwrap_or(0.0);
            // What the kernel writes back later is no program's.
            let by = used.iter().map(|used| used.disk).sum::<f64>().max(rate).max(1.0);
            let waits = last.waited.disk.is_some();
            (What::Disk { rate, waits }, who(used, named, |used| used.disk / by))
        }
        Part::Processor => {
            let share = mean(lately.iter().filter_map(|second| second.processor))?;
            (What::Processor { share }, who(used, named, |used| used.processor / share.max(0.01)))
        }
        Part::Memory => {
            let memory = last.memory?;
            let taken = memory.total.saturating_sub(memory.available).max(1) as f64;
            let by = who(used, named, |used| used.memory as f64 / taken);
            (What::Memory { left: memory.available }, by)
        }
        Part::Network => {
            let rate = |second: &Second| second.network.map(|network| network.down + network.up);
            (What::Network { rate: mean(lately.iter().filter_map(rate))? }, None)
        }
        Part::Heat => {
            let (celsius, limit) = last.heat?.nearest?;
            let share = mean(lately.iter().filter_map(|second| second.processor)).unwrap_or(1.0);
            let what = What::Heat { celsius, limit };
            (what, who(used, named, |used| used.processor / share.max(0.01)))
        }
    })
}

/// A program that has the whole time of a processor or more: it can go no
/// faster though the computer has room, and it makes it warm.
fn core(seconds: &[Second], cores: u32, used: &[Used], was: Option<&Cause>) -> Option<Cause> {
    let all = f64::from(cores.max(1));
    let was = was.filter(|cause| matches!(cause.what, What::Core { .. }));
    let named = was.and_then(|cause| cause.by);
    let share = |used: &Used| used.processor * ahead(used, named);
    let most = used.iter().max_by(|a, b| share(a).total_cmp(&share(b)))?;
    let needs = if named == Some(most.program) { BUSY * STAYS } else { BUSY };
    if most.processor * all < needs {
        return None;
    }
    let holds = |second: &Second| {
        let of = second.used.iter().find(|used| used.program == most.program);
        of.is_some_and(|used| used.processor * all >= BUSY * STAYS)
    };
    let what = What::Core { cores: most.processor * all };
    let what = calmed(what, was.map(|cause| &cause.what));
    Some(Cause { what, by: Some(most.program), lasts: lasts(seconds, holds) })
}

#[cfg(test)]
mod tests;
