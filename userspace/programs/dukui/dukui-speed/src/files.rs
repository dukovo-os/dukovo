// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders that Atlas's rows open: as many files as a row asks for, with
//! the names, the sizes and the dates that a person's have. They are the
//! same on every run, so that a count is too.

use std::fs::{self, File};
use std::io;
use std::ops::RangeInclusive;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// What the names end with, by turns: kinds of files that have an icon and
/// no picture of their own.
const ENDINGS: [&str; 6] = ["txt", "pdf", "odt", "csv", "zip", "mp3"];

/// What a home holds.
const HOME: [&str; 6] = ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"];

/// How many files lie in a home beside its folders: more than a window
/// shows.
const IN_HOME: u32 = 60;

/// The date of the oldest file: the start of 2016.
const OLDEST: Duration = Duration::from_hours(403_224);

/// The time from the oldest to the newest: ten years.
const YEARS: u64 = 10 * 365 * 24 * 60 * 60;

/// A step from file to file that leaves their dates in no order. It is a
/// prime, and not one of [`YEARS`]'s.
const STEP: u64 = 48_271_009;

/// The name of the file with the number `number`, from 1. The names are in
/// the order of the numbers.
#[must_use]
pub fn name(number: u32) -> String {
    format!("File {number:06}.{}", ENDINGS[number as usize % ENDINGS.len()])
}

/// Makes `folder` with `count` files in it.
///
/// # Errors
///
/// What making one of them fails with.
pub fn fill(folder: &Path, count: u32) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    (1..=count).try_for_each(|number| {
        let file = File::create_new(folder.join(name(number)))?;
        // Sizes are all it needs: nothing reads what is in it.
        file.set_len(u64::from(number) * 7_919 % 5_000_000)?;
        file.set_modified(SystemTime::UNIX_EPOCH + modified(number))
    })
}

/// When the file `number` was changed last, since 1970.
fn modified(number: u32) -> Duration {
    OLDEST + Duration::from_secs(u64::from(number) * STEP % YEARS)
}

/// The name of the file that was changed last, of `count`.
#[must_use]
pub fn newest(count: u32) -> String {
    newest_of(1..=count)
}

/// The name of the one with these `numbers` that was changed last.
#[must_use]
pub fn newest_of(numbers: RangeInclusive<u32>) -> String {
    let first = *numbers.start();
    name(numbers.max_by_key(|number| modified(*number)).unwrap_or(first))
}

/// Makes `home` one that a person has used, with more in it than a window
/// shows.
///
/// # Errors
///
/// What making something in it fails with.
pub fn furnish(home: &Path) -> io::Result<()> {
    HOME.iter().try_for_each(|name| fs::create_dir_all(home.join(name)))?;
    fill(home, IN_HOME)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn the_dates_are_all_other_ones_and_not_in_the_order_of_the_names() {
        let dates: Vec<Duration> = (1..=100_000).map(modified).collect();
        assert_eq!(dates.iter().collect::<BTreeSet<_>>().len(), dates.len());
        let later = dates.windows(2).filter(|two| two[0] < two[1]).count();
        assert!((30_000..90_000).contains(&later), "{later} are later than the one before");
        assert!(name(9) < name(10) && name(99_999) < name(100_000));
    }

    #[test]
    fn a_folder_has_the_files_with_their_sizes_and_dates() {
        let folder = std::env::temp_dir().join(format!("speed-files-{}", std::process::id()));
        furnish(&folder).unwrap();
        let made = fs::read_dir(&folder).unwrap().count();
        let file = fs::metadata(folder.join(name(3))).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(made, HOME.len() + IN_HOME as usize);
        assert_eq!(file.len(), 3 * 7_919);
        assert_eq!(file.modified().unwrap(), SystemTime::UNIX_EPOCH + modified(3));
    }
}
