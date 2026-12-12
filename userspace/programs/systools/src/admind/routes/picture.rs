// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An account's picture (ADR 1127) for the Accounts page's avatars:
//! `GET /api/1/accounts/{name}/picture` answers the PNG or JPEG file that
//! authd keeps as `/system/state/pictures/UID`, or 404 when the
//! account has none.
//!
//! It is a route and not an action: it answers a file's bytes, which no
//! command prints as JSON. A person sees their own, and an administrator
//! sees any; another person's is ADM-122.
//!
//! Setting and removing one are routes too, `POST /api/1/accounts/{name}/picture`
//! and `.../picture/remove`: a picture of up to 512 KiB is more than any
//! action's input (`secret::INPUT_LIMIT`), so the body carries it in
//! base64, admind checks its size and type, writes it to a file that is
//! read by its name alone, runs `user picture NAME FILE` (or `--remove`)
//! on it, and deletes the file whatever the command did. The person's own
//! runs in their worker as them; another account's runs as an administrator
//! through authd, which refuses a locked session. Neither sees admind's
//! own `/tmp`, so the file is in [`HELD_IN`], a folder of admind's that
//! anyone may pass through and only root lists, under a random name. It
//! is root's and anyone's to read, as the picture is once set (the
//! sign-in screen shows it to all): admind holds no right to give a file
//! to the person (service.toml(5), `account`). The command checks the
//! file again, and its refusal is the answer.

use std::fs::{DirBuilder, OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use accounts::console::Elevator;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Context, Live, Outcome, Reply, shown};
use crate::admind::audit;
use crate::admind::errors::{Failure, Kind};
use crate::admind::run::{self, Ran};
use crate::admind::sessions::random;
use crate::admind::who::{self, Account};

/// Where a picture waits for the command that reads it.
const HELD_IN: &str = "/system/live/admind/pictures";

/// The most bytes a picture has, as `user picture` takes it.
const BYTES_MAX: u64 = accounts::picture::MAX_BYTES as u64;

/// The type of a PNG file.
const PNG: &str = "image/png";

/// The type of a JPEG file.
const JPEG: &str = "image/jpeg";

/// The content type of `bytes`, by the first bytes of a PNG or a JPEG
/// file; None for anything else, which authd never keeps.
fn kind_of(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some(PNG)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(JPEG)
    } else {
        None
    }
}

/// The picture of user number `uid` in `folder`, with its content type;
/// None when there is none, or it is no PNG or JPEG file of a size authd
/// takes.
fn picture_in(folder: &Path, uid: u32) -> Option<(&'static str, Vec<u8>)> {
    let path = folder.join(uid.to_string());
    let found = std::fs::symlink_metadata(&path).ok()?;
    if !found.is_file() || found.len() > BYTES_MAX {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    Some((kind_of(&bytes)?, bytes))
}

/// The account `{name}` of the address.
fn named<'a>(cx: &'a Context<'_>) -> Result<&'a str, Failure> {
    cx.params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| Failure::new(Kind::BadRequest, "give the name"))
}

/// Whether `live` may see and change the picture of account `name`: its
/// own always, another's when `live` is an administrator. True for
/// another's.
///
/// # Errors
///
/// ADM-122 for another account's, asked by one who is not an
/// administrator.
fn may(cx: &Context<'_>, live: &Live, name: &str, verb: &str) -> Result<bool, Failure> {
    if name == live.name {
        return Ok(false);
    }
    let asker = who::read(&cx.shared.accounts, Account::Name(&live.name))
        .map_err(|why| Failure::new(Kind::Internal, why))?;
    if !asker.admin {
        let why =
            format!("{} is not an administrator, and {verb} only their own picture", live.name);
        return Err(Failure::new(Kind::NotAdmin, why));
    }
    Ok(true)
}

/// The user number of account `name`, if it is there.
fn uid_of(cx: &Context<'_>, name: &str) -> Result<Option<u32>, Failure> {
    let passwd = std::fs::read_to_string(&cx.shared.accounts.passwd)
        .map_err(|_| Failure::new(Kind::Internal, "the account file cannot be read"))?;
    Ok(accounts::users(&passwd).entries().find(|user| user.name == name).map(|user| user.uid))
}

/// `GET /api/1/accounts/{name}/picture`: the account's picture.
///
/// # Errors
///
/// ADM-122 for another account's, asked by one who is not an
/// administrator; ADM-116 when the account has no picture or is not there.
pub fn show(cx: &Context<'_>, live: &Live) -> Outcome {
    let name = named(cx)?;
    may(cx, live, name, "sees")?;
    let none = || Failure::new(Kind::NoRoute, format!("{name} has no picture"));
    let uid = uid_of(cx, name)?.ok_or_else(none)?;
    let (kind, bytes) = picture_in(Path::new(accounts::PICTURES), uid).ok_or_else(none)?;
    Ok(Reply::picture(kind, Bytes::from(bytes)))
}

/// What the picture is checked against before any command runs, in words
/// the page shows under its field.
fn checked(base64: &str) -> Result<Vec<u8>, Failure> {
    let picture = |why: &str| Failure::bad_value("picture", format!("{why} Nothing was changed."));
    // Four characters of base64 are three bytes: a text longer than that
    // of the largest picture is refused before it is decoded.
    if base64.len() > usize::try_from(BYTES_MAX).unwrap_or(usize::MAX) / 3 * 4 + 4 {
        return Err(picture("A picture is at most 512 KiB."));
    }
    let bytes = STANDARD
        .decode(base64)
        .map_err(|_| picture("The picture did not arrive as a file. Choose it again."))?;
    if bytes.is_empty() || bytes.len() as u64 > BYTES_MAX {
        return Err(picture("A picture is at most 512 KiB."));
    }
    if kind_of(&bytes).is_none() {
        return Err(picture("A picture is a PNG or a JPEG file."));
    }
    Ok(bytes)
}

/// A file that holds a picture while a command reads it, root's, mode
/// 0644 once written, and is deleted when this goes, whatever the command
/// did.
struct Held(PathBuf);

impl Held {
    /// Writes `bytes` to a new file in `folder`, which the command reads
    /// whoever it runs as. The folder is made if it is not there, mode
    /// 0711: the file's name, which is random, is not listed to anyone
    /// but root, and the file opens to others only once it is whole.
    fn new(folder: &Path, bytes: &[u8]) -> Result<Held, Failure> {
        let internal = |why: String| {
            Failure::new(
                Kind::Internal,
                format!("the picture could not be kept for a moment: {why}"),
            )
        };
        DirBuilder::new()
            .recursive(true)
            .mode(0o711)
            .create(folder)
            .and_then(|()| std::fs::set_permissions(folder, Permissions::from_mode(0o711)))
            .map_err(|err| internal(err.to_string()))?;
        let name = format!("{:016x}", u64::from_be_bytes(random::<8>().map_err(internal)?));
        let path = folder.join(format!("picture-{name}"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|err| internal(err.to_string()))?;
        let held = Held(path);
        file.write_all(bytes)
            .and_then(|()| file.set_permissions(Permissions::from_mode(0o644)))
            .map_err(|err| internal(err.to_string()))?;
        Ok(held)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // What is left of a file that was never made is nothing to report.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Runs `argv` for `live` as the person when the picture is their own, and
/// as an administrator when it is another's, and gives why it failed.
async fn run_command(
    cx: &Context<'_>,
    live: &Live,
    another: bool,
    argv: &[String],
) -> Result<Ran, Failure> {
    let ran = if another {
        run::elevated(cx.shared, Elevator::Session(live.authd.clone()), argv, None, run::RUN_TIME)
            .await?
    } else {
        run::as_the_person(&live.link, argv, None).await?
    };
    if ran.status != 0 {
        return Err(run::command_failed(argv, &[], &ran));
    }
    Ok(ran)
}

/// `POST /api/1/accounts/{name}/picture`: sets the account's picture from
/// the body's `picture`, a PNG or JPEG file of at most 512 KiB in base64.
///
/// # Errors
///
/// ADM-122 for another account's, asked by one who is not an
/// administrator; ADM-108 for a picture that is none or too large; the
/// command's own refusal.
pub async fn set(cx: &Context<'_>, live: &Live) -> Outcome {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Body {
        picture: String,
    }
    let name = named(cx)?;
    let another = may(cx, live, name, "changes")?;
    let body: Body = cx.json()?;
    let bytes = checked(&body.picture)?;
    let held = Held::new(Path::new(HELD_IN), &bytes)?;
    let file = held.0.to_string_lossy().into_owned();
    let argv: Vec<String> = ["user", "picture", name, &file].map(String::from).to_vec();
    run_command(cx, live, another, &argv).await?;
    audit(&format!("{} set the picture of {}", live.name, shown(name)));
    Ok(Reply::json(json!({ "done": true })))
}

/// `POST /api/1/accounts/{name}/picture/remove`: takes the account's
/// picture away.
///
/// # Errors
///
/// ADM-122 for another account's, asked by one who is not an
/// administrator; the command's own refusal.
pub async fn remove(cx: &Context<'_>, live: &Live) -> Outcome {
    let name = named(cx)?;
    let another = may(cx, live, name, "changes")?;
    let argv: Vec<String> = ["user", "picture", name, "--remove"].map(String::from).to_vec();
    run_command(cx, live, another, &argv).await?;
    audit(&format!("{} removed the picture of {}", live.name, shown(name)));
    Ok(Reply::json(json!({ "done": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG_HEAD: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

    fn folder(files: &[(&str, &[u8])]) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pictures-{}-{}",
            std::process::id(),
            MADE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, bytes) in files {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        dir
    }

    #[test]
    fn a_png_and_a_jpeg_are_told_by_their_first_bytes() {
        assert_eq!(kind_of(&PNG_HEAD), Some(PNG));
        assert_eq!(kind_of(&[0xff, 0xd8, 0xff, 0xe0]), Some(JPEG));
        for other in [&b""[..], b"GIF89a", b"<svg", &[0xff, 0xd8], &PNG_HEAD[..7]] {
            assert_eq!(kind_of(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_picture_to_set_is_base64_of_a_png_or_a_jpeg_of_at_most_512_kib() {
        let png = STANDARD.encode(PNG_HEAD);
        assert_eq!(checked(&png).unwrap(), PNG_HEAD);
        let jpeg = STANDARD.encode([0xff, 0xd8, 0xff, 0xe0, 1]);
        assert!(checked(&jpeg).is_ok());
        for (bad, words) in [
            ("", "A picture is at most 512 KiB."),
            ("not base64!", "The picture did not arrive as a file. Choose it again."),
            (&STANDARD.encode(b"GIF89a"), "A picture is a PNG or a JPEG file."),
        ] {
            let failure = checked(bad).unwrap_err();
            assert_eq!((failure.kind, failure.field), (Kind::BadValue, Some("picture")));
            assert_eq!(failure.detail, format!("{words} Nothing was changed."), "{bad:?}");
        }
        let mut most = PNG_HEAD.to_vec();
        most.resize(usize::try_from(BYTES_MAX).unwrap(), 0);
        assert!(checked(&STANDARD.encode(&most)).is_ok());
        most.push(0);
        assert_eq!(checked(&STANDARD.encode(&most)).unwrap_err().kind, Kind::BadValue);
        let huge = "A".repeat(2 << 20);
        assert_eq!(checked(&huge).unwrap_err().kind, Kind::BadValue);
    }

    #[test]
    fn the_file_a_command_reads_is_unlisted_and_goes_when_it_is_dropped() {
        let dir = folder(&[]).join("held");
        let held = Held::new(&dir, &PNG_HEAD).unwrap();
        let path = held.0.clone();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(&dir), 0o711);
        assert_eq!(path.parent(), Some(&*dir));
        assert_eq!(mode(&path), 0o644);
        assert_eq!(std::fs::read(&path).unwrap(), PNG_HEAD);
        drop(held);
        assert!(!path.exists());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_picture_is_the_file_named_by_the_user_number() {
        let dir =
            folder(&[("1000", &PNG_HEAD), ("1001", &[0xff, 0xd8, 0xff, 0]), ("1002", b"text")]);
        assert_eq!(picture_in(&dir, 1000), Some((PNG, PNG_HEAD.to_vec())));
        assert_eq!(picture_in(&dir, 1001).map(|(kind, _)| kind), Some(JPEG));
        assert_eq!(picture_in(&dir, 1002), None, "a file that is no picture is none");
        assert_eq!(picture_in(&dir, 1003), None, "no file is none");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_over_512_kib_and_a_link_are_none() {
        let mut big = PNG_HEAD.to_vec();
        big.resize(usize::try_from(BYTES_MAX).unwrap() + 1, 0);
        let mut most = PNG_HEAD.to_vec();
        most.resize(usize::try_from(BYTES_MAX).unwrap(), 0);
        let dir = folder(&[("1", &big), ("2", &most)]);
        std::os::unix::fs::symlink(dir.join("2"), dir.join("3")).unwrap();
        assert_eq!(picture_in(&dir, 1), None);
        assert!(picture_in(&dir, 2).is_some());
        assert_eq!(picture_in(&dir, 3), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
