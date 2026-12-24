// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull image flaws IMAGE|FOLDER [--json] [--refresh|--kept] [--osv FILE]
//! [--service NAME]`: which known flaws the packages inside an image have
//! (ADR 0647).
//!
//! The image's root folder is read for its release (`etc/os-release`) and
//! its package database: Alpine's `lib/apk/db/installed`, or Debian's and
//! Ubuntu's `var/lib/dpkg/status` and `status.d/` ([`read_image`]). Each
//! file is opened beneath the folder one part at a time and never through
//! a link, because the folder is an image's, and a link in it may point
//! anywhere on this machine. rpm's database is not read.
//!
//! The advisories are OSV's whole export for the distribution
//! (`Alpine/all.zip`), kept in the person's cache ([`cache_dir`]) so that
//! no list of packages ever leaves the machine; [`obtain`] fetches a new
//! copy when the one kept is a day old, and falls back to the old one
//! when the network fails. With `--kept` it never fetches, for a caller
//! that has to answer at once. The match itself is `dkv::flaws`'s
//! ([`check`]).
//!
//! Exit status 0 means no known flaws, 3 means some, 1 a failure. A zip
//! that will not read, or a package database that is not where it should
//! be, says which in the failure; a file inside the zip that is no
//! advisory is counted on the standard error and the rest are used.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dkv::flaws::{self, Component, Finding, Severity};
use dkv::packages::{self, Family, Package, Release};
use dkv::zip::{Archive, Source};
use manifest::service::state_folder;
use serde::Serialize;
use sysapi::dir::Dir;

use super::cli::{Fetch, ImageFlaws};
use crate::containers::podman::Store;
use crate::json;
use crate::reach::printable;
use crate::util::{self, Fail, fail, usage};

/// Where OSV keeps its exports, a folder for each ecosystem.
const OSV: &str = "https://osv-vulnerabilities.storage.googleapis.com";
/// How long a copy of an export is used as it is.
const FRESH: Duration = Duration::from_hours(24);
/// The most an export may take: Ubuntu's is about 1 GB.
const EXPORT_MAX: u64 = 3 << 30;
/// The most a package database or `os-release` may take.
const FILE_MAX: u64 = 64 << 20;
/// The most names `var/lib/dpkg/status.d` may hold. A distroless image has
/// two files for each package, so this allows about 50,000 packages, more
/// than any image has; a folder of more is refused before it is all listed.
const STATUS_NAMES_MAX: usize = 100_000;
/// The most bytes all the files of `var/lib/dpkg/status.d` may take together.
/// `var/lib/dpkg/status` is held to FILE_MAX, and status.d is the same
/// database in a file for each package, so the files together get the same
/// bound.
const STATUS_BYTES_MAX: u64 = FILE_MAX;
/// Where root keeps what it fetched; a person's is in `~/.cache/hull/osv`.
const SYSTEM_CACHE: &str = "/system/state/hull/osv";
/// The exit status for an image that has known flaws, as `bundle list`'s.
const FLAWED: i32 = 3;

/// `hull image flaws`.
pub(super) fn run(options: &ImageFlaws) -> Result<i32, Fail> {
    let mut store = Store::Own;
    let folder = if is_folder(&options.target) {
        if options.service.is_some() {
            return Err(usage("--service goes with an image's name, not a folder".into()));
        }
        PathBuf::from(&options.target)
    } else {
        if let Some(name) = &options.service {
            store = Store::service(name)?;
        }
        image_folder(&store, &options.target).map_err(fail)?
    };
    // The refusal may quote the image's own files.
    let image = open_root(&store, &folder)
        .and_then(|root| read_image(&root))
        .map_err(|why| fail(printable(&format!("{}: {why}", folder.display()))))?;
    let copy = match &options.osv {
        Some(file) => given(Path::new(file))?,
        None => {
            let file = cache_dir(sysapi::process::uid(), std::env::var("HOME").ok().as_deref())
                .map_err(fail)?
                .join(format!("{}.zip", bucket(&image.release)));
            let url = format!("{OSV}/{}/all.zip", bucket(&image.release));
            obtain(&file, SystemTime::now(), options.fetch, &mut |to| download(&url, to))
                .map_err(fail)?
        }
    };
    let zip = File::open(&copy.path)
        .map_err(|why| fail(format!("{}: {}", copy.path.display(), util::strip_os_error(&why))))?;
    let report =
        check(&image, &zip).map_err(|why| fail(format!("{}: {why}", copy.path.display())))?;
    if let Some(why) = &copy.not_fetched {
        eprintln!("hull: cannot fetch OSV's list, so the copy of {} is used: {why}", date(&copy));
    }
    if let Some(first) = report.unreadable.first() {
        let count = report.unreadable.len();
        eprintln!("hull: {count} files in OSV's list could not be read; the first: {first}");
    }
    if options.json {
        json::print(&document(&options.target, &copy, &report))?;
    } else {
        print!("{}", text(&copy, &report));
    }
    Ok(if report.rows.is_empty() { 0 } else { FLAWED })
}

/// Whether `target` names a folder, as an image's name never does: an
/// absolute path, or one that starts at `.` or `..`.
fn is_folder(target: &str) -> bool {
    target.starts_with('/')
        || target.starts_with("./")
        || target.starts_with("../")
        || target == "."
        || target == ".."
}

/// Podman's arguments that describe `image`, after its store's.
fn inspect_words(image: &str) -> [&str; 6] {
    ["image", "inspect", "--format", "json", "--", image]
}

/// The top layer's folder of `image` in `store`, as Podman gives it: the
/// one place Hull runs Podman. The store of a service with an account is
/// asked by that account ([`Store::elsewhere`]).
fn image_folder(store: &Store, image: &str) -> Result<PathBuf, String> {
    if let Some((service, _)) = store.elsewhere() {
        let answer = store.read_through_spark(service, &inspect_words(image));
        return layer_folder(&answer.map_err(|failed| failed.message)?, image);
    }
    let output = Command::new("podman")
        .args(store.words())
        .args(inspect_words(image))
        .stdin(Stdio::null())
        .output()
        .map_err(|why| match why.kind() {
            io::ErrorKind::NotFound => format!("{image}: give a folder, or install Podman"),
            _ => format!("cannot run podman: {}", util::strip_os_error(&why)),
        })?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let line = said.lines().find(|l| !l.trim().is_empty()).unwrap_or("it failed");
        return Err(format!("{image}: podman says: {}", line.trim()));
    }
    layer_folder(&output.stdout, image)
}

/// `GraphDriver.Data.Dir` of the JSON `podman image inspect` writes.
fn layer_folder(inspect: &[u8], image: &str) -> Result<PathBuf, String> {
    let value: serde_json::Value = serde_json::from_slice(inspect)
        .map_err(|why| format!("{image}: podman's answer is not JSON: {why}"))?;
    let entry = value.as_array().and_then(|images| images.first()).unwrap_or(&value);
    match entry["GraphDriver"]["Data"]["Dir"].as_str() {
        Some(dir) if dir.starts_with('/') => Ok(PathBuf::from(dir)),
        _ => Err(format!(
            "{image}: podman names no layer folder for it; only an image on Podman's btrfs \
             storage has one, so give its folder"
        )),
    }
}

/// An image's release and the packages it has installed.
struct Image {
    release: Release,
    packages: Vec<Package>,
}

/// Whether `why` is a link's refusal: ELOOP for a file, and ENOTDIR for a
/// folder, which is what `O_NOFOLLOW` with `O_DIRECTORY` gives.
fn is_link(why: &io::Error) -> bool {
    matches!(why.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR))
}

/// Why a file of an image could not be read.
fn why_not(path: &str, why: &io::Error) -> String {
    if is_link(why) {
        format!(
            "{path}: a link (or no folder), and a link is not followed out of the image's folder"
        )
    } else {
        format!("{path}: {}", util::strip_os_error(why))
    }
}

/// Runs `then` in the folder `folders` name beneath `root`, one part at a
/// time and never through a link.
fn in_folder<T>(
    root: &Dir,
    folders: &[&str],
    then: &mut dyn FnMut(&Dir) -> io::Result<T>,
) -> io::Result<T> {
    match folders {
        [] => then(root),
        [first, rest @ ..] => in_folder(&root.dir_at(first)?, rest, then),
    }
}

/// The file at `path` beneath `root`, or none if it is not there.
fn read_at(root: &Dir, path: &str) -> Result<Option<Vec<u8>>, String> {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    let folders: Vec<&str> = folders.split('/').filter(|part| !part.is_empty()).collect();
    match in_folder(root, &folders, &mut |dir| dir.read(name, FILE_MAX).map(|(bytes, _)| bytes)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why_not(path, &why)),
    }
}

/// The packages of the files of `var/lib/dpkg/status.d`, in the order of
/// their names, or none if the image has no such folder or it holds no
/// file. A distroless image keeps its packages there, each with a file of
/// its checksums (`NAME.md5sums`), which hold no package.
fn status_packages(root: &Dir) -> Result<Option<Vec<Package>>, String> {
    const FOLDER: &str = "var/lib/dpkg/status.d";
    let folders: Vec<&str> = FOLDER.split('/').collect();
    let listing = match in_folder(root, &folders, &mut |dir| dir.names_iter()) {
        Ok(listing) => listing,
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(why_not(FOLDER, &why)),
    };
    packages_of_files(FOLDER, listing, |name| {
        read_at(root, &format!("{FOLDER}/{name}"))?
            .ok_or_else(|| format!("{FOLDER}/{name}: gone while it was read"))
    })
}

/// The packages of the files `listing` names in `folder`, each read through
/// `read` and parsed before the next is read, so that only the packages are
/// kept. The listing is read to `STATUS_NAMES_MAX` names and no further; the
/// files may take `STATUS_BYTES_MAX` bytes together.
fn packages_of_files(
    folder: &str,
    listing: impl Iterator<Item = String>,
    mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Option<Vec<Package>>, String> {
    let mut names: Vec<String> = listing.take(STATUS_NAMES_MAX + 1).collect();
    if names.len() > STATUS_NAMES_MAX {
        return Err(format!("{folder}: holds more than {STATUS_NAMES_MAX} names"));
    }
    names.retain(|name| !name.ends_with(".md5sums"));
    names.sort();
    let mut bytes_read = 0u64;
    let mut packages = Vec::new();
    for name in &names {
        let bytes = read(name)?;
        bytes_read = bytes_read.saturating_add(bytes.len() as u64);
        if bytes_read > STATUS_BYTES_MAX {
            return Err(format!("{folder}: its files take more than {STATUS_BYTES_MAX} bytes"));
        }
        packages.extend(packages::dpkg_status(&String::from_utf8_lossy(&bytes)));
    }
    Ok((!names.is_empty()).then_some(packages))
}

/// Opens `folder`, an image's root folder. One in the `store` of a service
/// with an account is where that account's Podman says, among folders the
/// account may change: it has to be in the service's state folder, and is
/// reached from `/` with no link at any part.
fn open_root(store: &Store, folder: &Path) -> Result<Dir, String> {
    let path = folder.to_str().ok_or("the folder's name is not UTF-8")?;
    match store.elsewhere() {
        Some((service, _)) => open_beneath(&state_folder(service), path),
        None => Dir::open(path).map_err(|why| not_opened(&why)),
    }
}

/// Why an image's root folder could not be opened.
fn not_opened(why: &io::Error) -> String {
    if is_link(why) {
        "a link (or no folder): give the folder itself".to_string()
    } else {
        util::strip_os_error(why)
    }
}

/// The folder `path`, which has to be beneath the folder `top`, reached
/// from `/` with no link at any part.
fn open_beneath(top: &str, path: &str) -> Result<Dir, String> {
    if !path.strip_prefix(top).is_some_and(|rest| rest.starts_with('/')) {
        return Err(format!("it is not in {top}"));
    }
    let mut at = Dir::open("/").map_err(|why| not_opened(&why))?;
    for part in path.split('/').filter(|part| !part.is_empty()) {
        at = at.dir_at(part).map_err(|why| not_opened(&why))?;
    }
    Ok(at)
}

/// Reads the release and the packages from the image whose root folder is
/// `root`.
fn read_image(root: &Dir) -> Result<Image, String> {
    // os-release(5): `/etc/os-release`, else `/usr/lib/os-release`, which
    // Debian and Ubuntu's `/etc` one is a link to, and a link is not
    // followed here.
    let mut os_release = None;
    for place in ["etc/os-release", "usr/lib/os-release"] {
        match read_at(root, place) {
            Ok(Some(bytes)) => {
                os_release = Some(bytes);
                break;
            }
            Ok(None) => {}
            Err(_) if place == "etc/os-release" => {}
            Err(why) => return Err(why),
        }
    }
    let os_release = os_release.ok_or("no etc/os-release: it is not an image's root folder")?;
    let release = packages::release(&String::from_utf8_lossy(&os_release))?;
    let packages = match release.family {
        Family::Apk => {
            const DATABASE: &str = "lib/apk/db/installed";
            let bytes = read_at(root, DATABASE)?
                .ok_or_else(|| format!("no {DATABASE}: it holds no apk database"))?;
            packages::apk_installed(&String::from_utf8_lossy(&bytes))
        }
        Family::Dpkg => {
            let status = read_at(root, "var/lib/dpkg/status")?;
            let files = status_packages(root)?;
            if status.is_none() && files.is_none() {
                return Err("no var/lib/dpkg/status or status.d: it holds no dpkg database".into());
            }
            let mut packages = status
                .iter()
                .flat_map(|bytes| packages::dpkg_status(&String::from_utf8_lossy(bytes)))
                .collect::<Vec<_>>();
            packages.extend(files.unwrap_or_default());
            packages
        }
    };
    Ok(Image { release, packages })
}

/// OSV's name for the folder of the export that holds `release`: its
/// ecosystem without the release.
fn bucket(release: &Release) -> &str {
    release.ecosystem.split(':').next().unwrap_or_default()
}

/// The folder the person's copies of OSV's exports are kept in: root's is
/// in the system's state, anyone's own in `~/.cache/hull/osv`.
fn cache_dir(uid: u32, home: Option<&str>) -> Result<PathBuf, String> {
    if uid == 0 {
        return Ok(PathBuf::from(SYSTEM_CACHE));
    }
    let home = match home.filter(|h| h.starts_with('/')) {
        Some(home) => home.to_string(),
        None => util::user_home(uid).ok_or("no home folder to keep OSV's list in")?,
    };
    Ok(Path::new(&home).join(".cache/hull/osv"))
}

/// The copy of OSV's export that is read.
struct Copy {
    path: PathBuf,
    /// When it was fetched: the file's time.
    made: SystemTime,
    /// Why a newer one was not fetched, when one was tried and the old
    /// copy is read instead.
    not_fetched: Option<String>,
}

/// The export `--osv` names, which is read as it is.
fn given(file: &Path) -> Result<Copy, Fail> {
    let made = fs::metadata(file)
        .and_then(|status| status.modified())
        .map_err(|why| fail(format!("{}: {}", file.display(), util::strip_os_error(&why))))?;
    Ok(Copy { path: file.to_path_buf(), made, not_fetched: None })
}

/// The copy of the export kept at `file`: itself when it is less than a
/// day old at `now` or `asked` is to fetch none, else a new one that
/// `fetch` writes there, and the old one if the fetch fails.
///
/// # Errors
///
/// When there is no copy to read: why the fetch failed, or that none was
/// to be made.
fn obtain(
    file: &Path,
    now: SystemTime,
    asked: Fetch,
    fetch: &mut dyn FnMut(&Path) -> Result<(), String>,
) -> Result<Copy, String> {
    let kept =
        fs::metadata(file).ok().filter(fs::Metadata::is_file).and_then(|s| s.modified().ok());
    if let Some(made) = kept {
        let fresh = now.duration_since(made).unwrap_or_default() < FRESH;
        if asked == Fetch::Never || (asked == Fetch::WhenOld && fresh) {
            return Ok(Copy { path: file.to_path_buf(), made, not_fetched: None });
        }
    } else if asked == Fetch::Never {
        return Err("no list of known flaws is kept: check the image first".into());
    }
    match (fetch(file), kept) {
        (Ok(()), _) => {
            let made = fs::metadata(file)
                .and_then(|status| status.modified())
                .map_err(|why| format!("{}: {}", file.display(), util::strip_os_error(&why)))?;
            Ok(Copy { path: file.to_path_buf(), made, not_fetched: None })
        }
        (Err(why), Some(made)) => {
            Ok(Copy { path: file.to_path_buf(), made, not_fetched: Some(why) })
        }
        (Err(why), None) => Err(format!("cannot fetch OSV's list and there is no copy: {why}")),
    }
}

/// Fetches the export at `url` into `file`, through the HTTPS client the
/// system's tools share, over a file that is renamed over `file` only
/// when it reads as a zip.
fn download(url: &str, file: &Path) -> Result<(), String> {
    let folder = file.parent().ok_or("no folder to keep OSV's list in")?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .map_err(|why| format!("{}: {}", folder.display(), util::strip_os_error(&why)))?;
    remove_abandoned(folder);
    let partial = file.with_extension(format!("zip.part{}", std::process::id()));
    let result = fetch_into(url, &partial).and_then(|()| {
        fs::rename(&partial, file)
            .map_err(|why| format!("{}: {}", file.display(), util::strip_os_error(&why)))
    });
    if result.is_err() {
        // The partial file is of no use, and the failure to report is the
        // one that made it so.
        let _ = fs::remove_file(&partial);
    }
    result
}

/// Removes from `folder` the partial files of fetches that were ended
/// before they were done, as with the machine or by the time limit of
/// whatever ran them: each may hold up to the whole export. One whose
/// process still runs is left to it.
fn remove_abandoned(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let maker = name.to_str().and_then(|name| name.rsplit_once(".zip.part"));
        let Some(maker) = maker.and_then(|(_, number)| number.parse().ok()) else { continue };
        let gone = sysapi::process::kill(maker, 0)
            .is_err_and(|why| why.raw_os_error() == Some(libc::ESRCH));
        if gone {
            // One that stays only takes room, and the next fetch tries again.
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn fetch_into(url: &str, partial: &Path) -> Result<(), String> {
    let url = tuf::url::Url::parse(url).map_err(|why| format!("{url}: {why}"))?;
    let mut body = tuf::http::get_https(&url).map_err(|why| format!("{url}: {why}"))?;
    let mut out = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(partial)
        .map_err(|why| format!("{}: {}", partial.display(), util::strip_os_error(&why)))?;
    let copied = io::copy(&mut (&mut body).take(EXPORT_MAX + 1), &mut out)
        .map_err(|why| format!("{url}: {}", util::strip_os_error(&why)))?;
    if copied > EXPORT_MAX {
        return Err(format!("{url}: more than {EXPORT_MAX} bytes"));
    }
    drop(out);
    let written = File::open(partial)
        .map_err(|why| format!("{}: {}", partial.display(), util::strip_os_error(&why)))?;
    Archive::read(&written).map(drop).map_err(|why| format!("{url}: not a good zip: {why}"))
}

/// A package of the image that has known flaws, with its advisories.
struct Row {
    /// The package OSV names, and its version.
    source: String,
    version: String,
    /// The image's packages built from it, by their own names.
    installed: Vec<String>,
    /// What the advisories say, the worst first.
    findings: Vec<Finding>,
}

impl Row {
    fn severity(&self) -> Severity {
        self.findings.first().map_or(Severity::Unknown, |f| f.severity)
    }
}

/// What the check found.
struct Report {
    ecosystem: String,
    packages: usize,
    /// How many source packages the image's packages are built from: the
    /// rows are by source package, so this is what they are counted against.
    sources: usize,
    /// How many advisories the export holds, and the files in it that
    /// could not be read.
    advisories: usize,
    unreadable: Vec<String>,
    rows: Vec<Row>,
}

/// Matches the packages of `image` with the advisories in the OSV export
/// `zip`: the worst package first.
fn check<S: Source + ?Sized>(image: &Image, zip: &S) -> Result<Report, String> {
    let mut sources: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    for package in &image.packages {
        sources
            .entry((&package.source, &package.source_version))
            .or_default()
            .insert(&package.name);
    }
    let source_count = sources.len();
    let names: BTreeSet<String> = sources.keys().map(|(source, _)| (*source).to_string()).collect();
    let ecosystem = &image.release.ecosystem;
    let osv = flaws::read_osv_for(zip, ecosystem, &names)?;
    let mut rows = Vec::new();
    for ((source, version), installed) in sources {
        let component = Component {
            ecosystem: ecosystem.clone(),
            name: source.into(),
            version: version.into(),
        };
        let findings = flaws::findings(&component, &osv.advisories);
        if !findings.is_empty() {
            rows.push(Row {
                source: source.into(),
                version: version.into(),
                installed: installed.into_iter().map(String::from).collect(),
                findings,
            });
        }
    }
    rows.sort_by(|a, b| b.severity().cmp(&a.severity()).then_with(|| a.source.cmp(&b.source)));
    Ok(Report {
        ecosystem: ecosystem.clone(),
        packages: image.packages.len(),
        sources: source_count,
        advisories: osv.read,
        unreadable: osv.unreadable,
        rows,
    })
}

fn seconds(copy: &Copy) -> i64 {
    copy.made.duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// The day the copy was made, in UTC.
fn date(copy: &Copy) -> String {
    util::time_text(seconds(copy), "%Y-%m-%d", true)
}

/// A row's package column: the package OSV names, then the image's own
/// names for what is built from it.
fn package_column(row: &Row) -> String {
    let others: Vec<&str> =
        row.installed.iter().map(String::as_str).filter(|name| *name != row.source).collect();
    if others.is_empty() {
        row.source.clone()
    } else {
        format!("{} ({})", row.source, others.join(", "))
    }
}

/// The advisories' IDs for a table: the first three, and how many more.
fn ids_column(row: &Row) -> String {
    const SHOWN: usize = 3;
    let ids: Vec<&str> = row.findings.iter().map(|f| f.id.as_str()).collect();
    match ids.split_at_checked(SHOWN) {
        Some((shown, rest)) if !rest.is_empty() => {
            format!("{} and {} more", shown.join(", "), rest.len())
        }
        _ => ids.join(", "),
    }
}

/// What the command prints without `--json`, in the style of bundle(1)'s
/// FLAWS: a table, the worst first. The names, versions and release come
/// from the image's own files, so none of them may move the cursor.
fn text(copy: &Copy, report: &Report) -> String {
    let (count, made) = (report.sources, date(copy));
    let ecosystem = printable(&report.ecosystem);
    if report.rows.is_empty() {
        return format!(
            "No known flaws in {count} {} of {}, by OSV's list of {made}.\n",
            if count == 1 { "source package" } else { "source packages" },
            ecosystem,
        );
    }
    let table: Vec<[String; 5]> = report
        .rows
        .iter()
        .map(|row| {
            [
                package_column(row),
                row.version.clone(),
                flaws::fixed_in(&report.ecosystem, &row.findings).unwrap_or_else(|| "-".into()),
                row.severity().word().into(),
                ids_column(row),
            ]
            .map(|cell| printable(&cell))
        })
        .collect();
    let heads = ["PACKAGE", "VERSION", "FIXED", "SEVERITY", "ADVISORIES"];
    let width = |column: usize| {
        table.iter().map(|row| row[column].len()).chain([heads[column].len()]).max().unwrap_or(0)
    };
    let widths = [width(0), width(1), width(2), width(3)];
    let mut out = format!(
        "{ecosystem}: {} of {count} source packages have known flaws, by OSV's list of {made}.\n",
        report.rows.len()
    );
    for row in std::iter::once(heads.map(String::from)).chain(table) {
        out.push_str(&format!(
            "{:w0$}  {:w1$}  {:w2$}  {:w3$}  {}\n",
            row[0],
            row[1],
            row[2],
            row[3],
            row[4],
            w0 = widths[0],
            w1 = widths[1],
            w2 = widths[2],
            w3 = widths[3],
        ));
    }
    out
}

/// The document `--json` prints (ADR 0541).
#[derive(Serialize)]
struct Document {
    image: String,
    release: String,
    packages: usize,
    osv: OsvDocument,
    flaws: Vec<RowDocument>,
}

#[derive(Serialize)]
struct OsvDocument {
    /// When the copy of OSV's list that was read was fetched.
    made: String,
    /// How many advisories it holds.
    advisories: usize,
    /// How many files in it could not be read.
    unreadable: usize,
    /// Why a newer copy was not fetched, when one was tried.
    not_fetched: Option<String>,
}

#[derive(Serialize)]
struct RowDocument {
    package: String,
    version: String,
    installed: Vec<String>,
    fixed: Option<String>,
    severity: &'static str,
    advisories: Vec<FindingDocument>,
}

#[derive(Serialize)]
struct FindingDocument {
    id: String,
    aliases: Vec<String>,
    severity: &'static str,
    summary: String,
    fixed: Option<String>,
}

fn document(target: &str, copy: &Copy, report: &Report) -> Document {
    Document {
        image: target.into(),
        release: report.ecosystem.clone(),
        packages: report.packages,
        osv: OsvDocument {
            made: json::time(seconds(copy)),
            advisories: report.advisories,
            unreadable: report.unreadable.len(),
            not_fetched: copy.not_fetched.clone(),
        },
        flaws: report
            .rows
            .iter()
            .map(|row| RowDocument {
                package: row.source.clone(),
                version: row.version.clone(),
                installed: row.installed.clone(),
                fixed: flaws::fixed_in(&report.ecosystem, &row.findings),
                severity: row.severity().word(),
                advisories: row
                    .findings
                    .iter()
                    .map(|f| FindingDocument {
                        id: f.id.clone(),
                        aliases: f.aliases.clone(),
                        severity: f.severity.word(),
                        summary: f.summary.clone(),
                        fixed: f.fixed.clone(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests;
