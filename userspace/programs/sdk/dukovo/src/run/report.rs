// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reports of apps that ended badly, `target/dukovo/report-*.txt`.

use std::path::{Path, PathBuf};

use app_build::{Context, Result};

/// The reports kept of one app: enough to compare a bad end with the ones
/// before it.
const REPORTS_KEPT: usize = 5;

/// Writes `text` as the report of `stamp` in the folder `keep`, removes all
/// but the newest [`REPORTS_KEPT`] and gives its file.
///
/// # Errors
///
/// If it cannot be written.
pub fn write(keep: &Path, stamp: &str, text: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(keep).context(|| format!("making {}", keep.display()))?;
    let path = keep.join(format!("report-{stamp}.txt"));
    std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
    let entries = std::fs::read_dir(keep).context(|| format!("reading {}", keep.display()))?;
    let mut reports: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            name.starts_with("report-")
                && path.extension().is_some_and(|extension| extension == "txt")
        })
        .collect();
    // A stamp begins with the year, so the names sort by age.
    reports.sort();
    for old in reports.iter().rev().skip(REPORTS_KEPT) {
        // A report that cannot be removed does no harm.
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Scratch;

    #[test]
    fn only_the_last_five_reports_are_kept() {
        let folder = Scratch::new("reports");
        folder.write("advice.json", "{}");
        for day in 1..=7 {
            write(&folder.0, &format!("2026120{day}-000000"), "text").unwrap();
        }
        let mut names: Vec<String> = std::fs::read_dir(&folder.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names.len(), 6, "{names:?}");
        assert_eq!(names[1], "report-20261203-000000.txt");
        assert_eq!(names[0], "advice.json");
    }
}
