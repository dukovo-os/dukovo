// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What volumes a controller can make of a set of disks: the levels, their
//! spans, how much they hold and how many disks each can lose. `storage
//! raid create`, admind and the web console ask here, so that none of them
//! works out a size itself.
//!
//! The rules and the sizes are the driver's (`layout` and `make` of its
//! `change.rs`), which refuses whatever does not fit them: a span takes the
//! same number of disks as the others, and a volume takes whole stripes of
//! each disk, up to what the smallest one holds.

use serde::Serialize;

use super::{Disk, Info};

/// The stripe the driver takes where none is asked for, in bytes.
pub(crate) const STRIPE_DEFAULT: u64 = 256 << 10;
/// The most disks in one array that a controller's layout holds.
const ARRAY_DISKS_MAX: usize = 32;
/// The most spans the driver's request takes.
const SPANS_MAX: usize = 8;
/// The most disks one change names.
const DISKS_MAX: usize = 64;
/// The size of a block the controller counts in.
const BLOCK: u64 = 512;

/// A RAID level a volume is made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Level {
    Raid0,
    Raid1,
    Raid5,
    Raid6,
    Raid10,
    Raid50,
    Raid60,
}

/// Every level, in the order they are offered.
pub(crate) const LEVELS: [Level; 7] = [
    Level::Raid0,
    Level::Raid1,
    Level::Raid5,
    Level::Raid6,
    Level::Raid10,
    Level::Raid50,
    Level::Raid60,
];

impl Level {
    /// The word the driver and the kernel's files use.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Level::Raid0 => "raid0",
            Level::Raid1 => "raid1",
            Level::Raid5 => "raid5",
            Level::Raid6 => "raid6",
            Level::Raid10 => "raid10",
            Level::Raid50 => "raid50",
            Level::Raid60 => "raid60",
        }
    }

    /// The level `text` names, `raid5` or `5`.
    pub(crate) fn parse(text: &str) -> Option<Level> {
        let text = text.to_lowercase();
        let number = text.strip_prefix("raid").unwrap_or(&text);
        LEVELS.into_iter().find(|level| level.word().strip_prefix("raid") == Some(number))
    }

    /// The level `text` names.
    ///
    /// # Errors
    ///
    /// It names none.
    pub(crate) fn named(text: &str) -> Result<Level, String> {
        Level::parse(text)
            .ok_or_else(|| format!("{text} is not a level: raid0, 1, 5, 6, 10, 50 or 60"))
    }

    /// `RAID 5`.
    pub(crate) fn name(self) -> String {
        self.word().replace("raid", "RAID ")
    }

    fn spanned(self) -> bool {
        matches!(self, Level::Raid10 | Level::Raid50 | Level::Raid60)
    }

    /// The fewest disks in a span, and the most.
    fn span_disks(self) -> (usize, usize) {
        match self {
            Level::Raid0 => (1, usize::MAX),
            Level::Raid1 | Level::Raid10 => (2, 2),
            Level::Raid5 | Level::Raid50 => (3, usize::MAX),
            Level::Raid6 | Level::Raid60 => (4, usize::MAX),
        }
    }

    /// How many disks' worth of data a span of `disks` disks holds.
    fn data_disks(self, disks: usize) -> usize {
        match self {
            Level::Raid0 => disks,
            Level::Raid1 | Level::Raid10 => 1,
            Level::Raid5 | Level::Raid50 => disks - 1,
            Level::Raid6 | Level::Raid60 => disks - 2,
        }
    }

    /// How many disks may fail, whichever they are, and no data is lost.
    fn survives(self) -> u32 {
        match self {
            Level::Raid0 => 0,
            Level::Raid1 | Level::Raid5 | Level::Raid10 | Level::Raid50 => 1,
            Level::Raid6 | Level::Raid60 => 2,
        }
    }
}

/// One way to lay a level out over the disks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Shape {
    pub(crate) spans: usize,
    /// Bytes the volume holds at its largest.
    pub(crate) usable: u64,
    /// How many disks may fail, whichever they are.
    pub(crate) survives: u32,
}

/// Whether a level can be made of the disks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Offer {
    pub(crate) level: Level,
    /// The shapes it can have, the fewest spans first, which is the one
    /// taken unless another is asked for; none if it is not offered.
    pub(crate) shapes: Vec<Shape>,
    /// Why it is not offered.
    pub(crate) why_not: Option<String>,
}

/// The shapes of `level` over disks of `sizes` bytes, or why it has none.
fn shapes(info: &Info, level: Level, sizes: &[u64], stripe: u64) -> Result<Vec<Shape>, String> {
    let count = sizes.len();
    let made =
        info.levels.as_ref().ok_or("the kernel does not say which levels this controller makes")?;
    if !made.iter().any(|word| word == level.word()) {
        return Err(format!("the controller does not make {}", level.name()));
    }
    if info.max_volumes.is_some_and(|most| info.volumes.is_some_and(|there| there >= most)) {
        return Err("the controller has as many volumes as it keeps".into());
    }
    if count > DISKS_MAX {
        return Err(format!("one change names at most {DISKS_MAX} disks"));
    }
    let too_small = info.stripe_min.is_some_and(|least| stripe < least);
    let too_large = info.stripe_max.is_some_and(|most| stripe > most);
    if too_small || too_large || !stripe.is_power_of_two() || stripe < BLOCK {
        return Err("the controller does not make stripes of that size".into());
    }
    let (least, most) = level.span_disks();
    let limit = |said: Option<u64>, hard: usize| {
        said.and_then(|n| usize::try_from(n).ok()).filter(|&n| n > 0).map_or(hard, |n| n.min(hard))
    };
    let array_most = limit(info.max_disks, ARRAY_DISKS_MAX).min(most);
    let spans_most = if level.spanned() { limit(info.max_spans, SPANS_MAX) } else { 1 };
    let spans_least = if level.spanned() { 2 } else { 1 };
    if spans_most < spans_least {
        return Err("the controller does not make volumes of several spans".into());
    }
    if count < least * spans_least {
        return Err(format!("{} takes {} disks or more", level.name(), least * spans_least));
    }
    if level == Level::Raid1 && count > 2 {
        return Err("RAID 1 is two disks; more make RAID 10".into());
    }
    // The blocks of each disk that a volume takes: whole stripes.
    let smallest = sizes.iter().copied().min().unwrap_or(0) / BLOCK;
    let per_disk = smallest - smallest % (stripe / BLOCK);
    if per_disk == 0 {
        return Err("a disk is smaller than one stripe".into());
    }
    let found: Vec<Shape> = (spans_least..=spans_most)
        .filter(|spans| count.is_multiple_of(*spans))
        .filter(|spans| (least..=array_most).contains(&(count / spans)))
        .map(|spans| Shape {
            spans,
            usable: per_disk
                .saturating_mul((level.data_disks(count / spans) * spans) as u64)
                .saturating_mul(BLOCK),
            survives: level.survives(),
        })
        .collect();
    if found.is_empty() {
        return Err(if level.spanned() {
            format!("{count} disks do not split into equal spans that {} takes", level.name())
        } else {
            format!("one array takes at most {array_most} disks")
        });
    }
    Ok(found)
}

fn offer(level: Level, shapes: Result<Vec<Shape>, String>) -> Offer {
    match shapes {
        Ok(shapes) => Offer { level, shapes, why_not: None },
        Err(why) => Offer { level, shapes: Vec::new(), why_not: Some(why) },
    }
}

/// Every level for disks of `sizes` bytes on the controller `info`
/// describes, with stripes of `stripe` bytes.
pub(crate) fn offers(info: &Info, sizes: &[u64], stripe: u64) -> Vec<Offer> {
    LEVELS.into_iter().map(|level| offer(level, shapes(info, level, sizes, stripe))).collect()
}

/// Why these disks cannot make a volume of any level: one is not ready,
/// holds another controller's setup, or is not of the others' kind.
pub(crate) fn unfit(disks: &[&Disk]) -> Option<String> {
    let place = |disk: &Disk| disk.bay.clone().unwrap_or_else(|| format!("Disk {}", disk.id));
    for disk in disks {
        if disk.foreign == Some(true) {
            return Some(format!("{} holds another controller's setup", place(disk)));
        }
        if disk.state.as_deref() != Some("unconfigured-good") {
            return Some(format!("{} is not ready for a volume", place(disk)));
        }
        if disk.size.is_none() {
            return Some(format!("the size of {} is not known", place(disk)));
        }
    }
    let kind = |disk: &&Disk| (disk.interface.clone(), disk.media.clone());
    let mixed = disks.windows(2).any(|pair| kind(&pair[0]) != kind(&pair[1]));
    mixed.then(|| {
        "a volume's disks are of one kind: all SAS or all SATA, and all hard disks or all solid \
         state"
            .to_string()
    })
}

/// Every level for `disks` of the controller `info` describes.
pub(crate) fn offers_for(info: &Info, disks: &[&Disk], stripe: u64) -> Vec<Offer> {
    if let Some(why) = unfit(disks) {
        return LEVELS.into_iter().map(|level| offer(level, Err(why.clone()))).collect();
    }
    let sizes: Vec<u64> = disks.iter().filter_map(|disk| disk.size).collect();
    offers(info, &sizes, stripe)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12 TB in blocks, as the driver's tests have their disks.
    const TB12: u64 = 0x5_75AA_0000;

    fn info() -> Info {
        Info {
            levels: Some(LEVELS.iter().map(|level| level.word().to_string()).collect()),
            max_disks: Some(32),
            max_spans: Some(8),
            stripe_min: Some(64 << 10),
            stripe_max: Some(1 << 20),
            ..Info::default()
        }
    }

    fn of(info: &Info, sizes: &[u64], level: Level) -> Offer {
        offers(info, sizes, STRIPE_DEFAULT).into_iter().find(|o| o.level == level).unwrap()
    }

    fn usable(sizes: &[u64], level: Level) -> Vec<(usize, u64)> {
        of(&info(), sizes, level).shapes.iter().map(|s| (s.spans, s.usable)).collect()
    }

    #[test]
    fn sizes_are_whole_stripes_of_the_smallest_disk_as_the_driver_computes_them() {
        // The driver's `a_volume_is_made_of_the_disks_named`: one disk is
        // 1000 blocks short, and 512 blocks make a stripe of 256 KiB.
        let whole = TB12 * 512;
        let short = (TB12 - 1000) * 512;
        let blocks = (TB12 - 1000) / 512 * 512;
        assert_eq!(usable(&[whole, short, whole, whole], Level::Raid5), [(1, blocks * 3 * 512)]);
        // Its `a_size_is_a_share_of_each_disk`: the largest RAID 1.
        let largest = TB12 / 512 * 512 * 512;
        assert_eq!(usable(&[whole, whole], Level::Raid1), [(1, largest)]);
        assert_eq!(usable(&[whole; 4], Level::Raid6), [(1, largest * 2)]);
        assert_eq!(usable(&[whole; 3], Level::Raid0), [(1, largest * 3)]);
        assert_eq!(usable(&[whole], Level::Raid0), [(1, largest)]);
    }

    #[test]
    fn spanned_levels_offer_every_even_split_fewest_spans_first() {
        let disks = [TB12 * 512; 12];
        let per = TB12 / 512 * 512 * 512;
        assert_eq!(usable(&disks, Level::Raid50), [(2, per * 10), (3, per * 9), (4, per * 8)]);
        assert_eq!(usable(&disks, Level::Raid60), [(2, per * 8), (3, per * 6)]);
        assert_eq!(usable(&disks, Level::Raid10), [(6, per * 6)]);
        // max-disks leaves out the splits whose arrays would be too long.
        let narrow = Info { max_disks: Some(4), ..info() };
        let spans: Vec<usize> =
            of(&narrow, &disks, Level::Raid50).shapes.iter().map(|s| s.spans).collect();
        assert_eq!(spans, [3, 4]);
        let survives: Vec<u32> = [Level::Raid10, Level::Raid60]
            .map(|level| of(&info(), &disks, level).shapes[0].survives)
            .to_vec();
        assert_eq!(survives, [1, 2]);
    }

    #[test]
    fn a_level_not_offered_says_why() {
        let why = |info: &Info, count: usize, level: Level| {
            of(info, &vec![TB12 * 512; count], level).why_not.unwrap_or_default()
        };
        let all = info();
        assert_eq!(why(&all, 2, Level::Raid5), "RAID 5 takes 3 disks or more");
        assert_eq!(why(&all, 4, Level::Raid1), "RAID 1 is two disks; more make RAID 10");
        assert_eq!(
            why(&all, 5, Level::Raid10),
            "5 disks do not split into equal spans that RAID 10 takes"
        );
        assert_eq!(
            why(&all, 7, Level::Raid50),
            "7 disks do not split into equal spans that RAID 50 takes"
        );
        assert_eq!(
            why(&all, 18, Level::Raid10),
            "18 disks do not split into equal spans that RAID 10 takes"
        );
        let flat = Info { levels: Some(vec!["raid0".into()]), ..info() };
        assert_eq!(why(&flat, 3, Level::Raid5), "the controller does not make RAID 5");
        let one = Info { max_spans: Some(1), ..info() };
        assert_eq!(
            why(&one, 4, Level::Raid10),
            "the controller does not make volumes of several spans"
        );
        let older = Info::default();
        assert!(why(&older, 3, Level::Raid5).starts_with("the kernel does not say"));
        let full = Info { volumes: Some(4), max_volumes: Some(4), ..info() };
        assert!(why(&full, 2, Level::Raid1).contains("as many volumes"));
        assert!(
            offers(&all, &[1 << 30; 2], 4096).iter().all(|o| o.shapes.is_empty()),
            "a stripe under the controller's smallest"
        );
        assert!(of(&all, &[4096, 4096], Level::Raid1).why_not.unwrap().contains("smaller"));
    }

    #[test]
    fn disks_that_are_not_ready_or_not_of_one_kind_make_nothing() {
        let disk = |state: &str, media: &str| Disk {
            state: Some(state.into()),
            bay: Some("Bay 1".into()),
            media: Some(media.into()),
            size: Some(1 << 30),
            ..Disk::default()
        };
        let ready = disk("unconfigured-good", "hdd");
        assert_eq!(unfit(&[&ready, &ready]), None);
        assert_eq!(
            unfit(&[&ready, &disk("online", "hdd")]).unwrap(),
            "Bay 1 is not ready for a volume"
        );
        assert!(unfit(&[&ready, &disk("unconfigured-good", "ssd")]).unwrap().contains("one kind"));
        let foreign = Disk { foreign: Some(true), ..ready.clone() };
        assert!(unfit(&[&foreign]).unwrap().contains("another controller's setup"));
        let offered = offers_for(&info(), &[&ready, &foreign], STRIPE_DEFAULT);
        assert!(offered.iter().all(|o| o.shapes.is_empty() && o.why_not.is_some()));
    }

    #[test]
    fn a_level_is_named_with_or_without_raid() {
        assert_eq!(Level::parse("RAID10"), Some(Level::Raid10));
        assert_eq!(Level::parse("5"), Some(Level::Raid5));
        assert_eq!(Level::parse("raid2"), None);
        assert_eq!(Level::Raid60.name(), "RAID 60");
    }
}
