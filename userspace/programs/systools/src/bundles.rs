// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! bundle(1): making, checking, signing and packing bundles
//! (manifest.json(5), ADRs 0221 and 0222), with the reader the system
//! installs bundles with.
//!
//! - `bundle new ID [FOLDER]` writes the manifest of a new bundle, and
//!   makes the developer key that signs your own builds.
//! - `bundle check [FOLDER | FILE]` says what is wrong with one, by line,
//!   and that the programs it names are in the folder.
//! - `bundle schema` prints the JSON Schema of the manifest, for editors.
//! - `bundle upgrade-manifest [FOLDER | FILE]` brings a manifest up to the
//!   newest version this Dukovo reads.
//! - `bundle key` shows the developer key; `bundle key rollover` writes a
//!   link that moves an ID from a key to a new one (ADR 0592).
//! - `bundle sign [FOLDER]` lists and signs a bundle's files.
//! - `bundle pack [FOLDER]` makes the `.dkv` file of a signed bundle.
//! - `bundle verify [FOLDER | FILE.dkv]` checks one's signature and files.
//! - `bundle unpack FILE.dkv FOLDER` unpacks one, in a process that holds
//!   nothing but the archive and the new folder.
//! - `bundle install FILE.dkv`, `bundle list`, `bundle info ID` and
//!   `bundle remove ID` ask bundled(8), which installs, seals and removes
//!   bundles (ADR 0223); `bundle forget ID` has it forget the key a
//!   removed bundle's ID is bound to (ADR 0925).
//! - `bundle search WORD...`, `bundle install ID` and `bundle catalog`
//!   find, fetch and set the catalogs bundled installs from (ADR 0383);
//!   `bundle search --json` says what they list as one JSON document, and
//!   `bundle sheet ID` shows an app's sheet before it is installed.
//! - `bundle update`, `bundle rollback ID`, `bundle hold ID`, `bundle
//!   unhold ID` and `bundle history` update bundles from their catalogs,
//!   go back, hold one at its version and say what was done (ADR 0384).
//! - `bundle develop FOLDER` runs an app from the folder it was built in,
//!   without installing it (ADR 1244).
//! - `bundle grant ID PERMISSION [WORD...]` and `bundle revoke ID
//!   PERMISSION` change what an app may do (ADR 0224): bundled gives a
//!   permission only after the trusted prompt's yes.

// The signed list, minisign, the SBOM and the zip of a .dkv file are
// the dkv crate's, which ob packs the catalog's bundles with too.
#[allow(unused_imports)]
pub(crate) use dkv::{base64, minisign, rollover, sbom, signed, sums, zip};
mod address;
pub(crate) mod advice;
pub(crate) mod app_data;
pub(crate) mod as_service;
mod beside;
pub(crate) mod boxed;
pub(crate) mod catalogs;
pub(crate) mod confine;
mod data;
pub(crate) mod data_ask;
pub(crate) mod desktop;
pub(crate) mod develop;
pub(crate) mod developed;
pub(crate) mod documents;
pub(crate) mod feeds;
pub(crate) mod folder;
pub(crate) mod grants;
pub(crate) mod guarded;
pub(crate) mod handed;
pub(crate) mod health;
pub(crate) mod history;
pub(crate) mod in_place;
mod key;
pub(crate) mod keyring;
pub(crate) mod laying;
pub(crate) mod less;
pub(crate) mod names;
pub(crate) mod openers;
pub(crate) mod own_domain;
pub(crate) mod protocol;
pub(crate) mod python_index;
pub(crate) mod registry;
pub(crate) mod run;
pub(crate) mod services;
pub(crate) mod sheet;
pub(crate) mod sizes;
pub(crate) mod snapshots;
pub(crate) mod started;
pub(crate) mod stops;
pub(crate) mod tonight;
pub(crate) mod tracing;
pub(crate) mod uses;
pub(crate) mod web;

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, IsTerminal, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use manifest::bundle::{self, Manifest};
use sysapi::deadline::Deadline;

use self::history::{Event, What};
use self::minisign::{PublicKey, SecretKey};
use self::protocol::{Answer, Available, Request, Shown};
use self::registry::Place;
use crate::args::{Arg, Args};
use crate::authd::console::permission as from_console;
use crate::util::{self, Fail, fail, usage};

const USAGE: &str =
    "Usage: bundle new ID [FOLDER] [--name NAME] [--publisher NAME] [--license SPDX]
       bundle check [FOLDER | FILE]
       bundle schema
       bundle upgrade-manifest [FOLDER | FILE]
       bundle key [--json]
       bundle key copy FILE
       bundle key use FILE [--replace]
       bundle key password [--remove | --keyring]
       bundle key rollover --id ID --from OLD-SECRET-KEY-FILE --to NEW-PUBLIC-KEY
                           [--add-to FILE]
       bundle sign [FOLDER] [--key SECRET-KEY-FILE]
       bundle pack [FOLDER] [--key SECRET-KEY-FILE] [--output FILE] [--zstd]
       bundle verify [FOLDER | FILE.dkv] [--key PUBLIC-KEY]
       bundle feed FOLDER [FILE.dkv...] [--key SECRET-KEY-FILE] [--days N]
       bundle unpack FILE.dkv FOLDER
       bundle install FILE.dkv [--unsigned | --sha256 HEX] [--for-everyone] [--yes]
       bundle install https://ADDRESS/FILE.dkv [--sha256 HEX] [--for-everyone] [--yes]
       bundle install ID [--from CATALOG] [--sha256 HEX] [--for-everyone] [--yes]
       bundle search WORD...
       bundle search --json [WORD...]
       bundle sheet ID [--from CATALOG] [--json]
       bundle catalog
       bundle catalog add NAME URL ROOT-FILE
       bundle catalog remove NAME
       bundle update [ID...] [--check] [--for-everyone] [--yes]
       bundle update [ID...] --for-everyone --tonight [--yes]
       bundle update ID... --for-everyone --not-tonight
       bundle update --automatic on|off [--for-everyone]
       bundle rollback ID [--for-everyone]
       bundle hold ID [--for-everyone] [--why TEXT]
       bundle unhold ID [--for-everyone]
       bundle history [ID]
       bundle default NAME [LINE | --clear] [--for-everyone]
       bundle list [--json]
       bundle info ID [--json]
       bundle remove ID [--for-everyone] [--keep-data | --purge]
       bundle forget ID [--for-everyone]
       bundle run [--command NAME | --launcher ID [--task ID]] ID [ARGUMENT...]
       bundle develop FOLDER [--news] [--trace [--data]] [--fresh] [--open FILE]...
                      [--command NAME] [--package | --release-id] [-- ARGUMENT...]
       bundle develop --add-key [--from NAME]
       bundle develop --keys [--json]
       bundle develop --remove-key KEY
       bundle develop --allow on|off
       bundle data APP [--change | --snapshot NAME] -- COMMAND [ARGUMENT...]
       bundle grant ID PERMISSION [FOLDER=read|read-write | APP-ID]...
       bundle revoke ID PERMISSION";

/// The manifest's name in a bundle's folder.
pub(crate) use dkv::MANIFEST;

/// A packed bundle's extension.
use dkv::EXTENSION;
use dkv::develop::FromFolder;

/// How many days a feed `bundle feed` signs is good for, unless `--days`
/// says, and the most it may say; its root is good for a year.
const FEED_DAYS: u32 = 30;
const FEED_DAYS_MOST: u32 = 180;

/// Where random bytes come from.
#[cfg(target_os = "radix")]
pub(crate) const RANDOM: &str = "/devices/urandom";
#[cfg(not(target_os = "radix"))]
pub(crate) const RANDOM: &str = "/dev/urandom";

/// The license `bundle new` writes when none is given: the publisher's
/// own terms, until they choose a license.
const LICENSE: &str = "LicenseRef-Proprietary";

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let subcommand = args.subcommand().map(|s| s.to_string_lossy().into_owned());
    if subcommand.as_deref() == Some("run") {
        return run_main(args);
    }
    if subcommand.as_deref() == Some("develop") {
        return develop::main(args);
    }
    if subcommand.as_deref() == Some("data") {
        return data::main(args);
    }
    if subcommand.as_deref() == Some(crate::signin::RUNNER_WORD) {
        return started::main(args);
    }
    if subcommand.as_deref() == Some(web::WORD) {
        return web::main(args);
    }
    if subcommand.as_deref() == Some(less::WORD) {
        return less::main(args);
    }
    if subcommand.as_deref() == Some(boxed::WORD) {
        return boxed::main(args);
    }
    let mut operands = Vec::new();
    let mut name = None;
    let mut publisher = None;
    let mut license = None;
    let mut key = None;
    let mut output = None;
    let mut confined = false;
    let mut everyone = false;
    let mut yes = false;
    let mut data = None;
    let mut from = None;
    let mut id = None;
    let mut to = None;
    let mut add_to = None;
    let mut check_only = false;
    let mut automatic = None;
    let mut clear = false;
    let mut days = None;
    let mut unsigned = false;
    let mut zstd = false;
    let (mut without, mut keyring) = (false, false);
    let mut json = false;
    let mut replace = false;
    let mut sha256 = None;
    let mut why = None;
    let mut tonight = false;
    let mut not_tonight = false;
    let mut unasked = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "check" => check_only = true,
            Arg::Long(l) if l == "unasked" => unasked = true,
            Arg::Long(l) if l == "tonight" => tonight = true,
            Arg::Long(l) if l == "not-tonight" => not_tonight = true,
            Arg::Long(l) if l == "json" => json = true,
            Arg::Long(l) if l == "replace" => replace = true,
            Arg::Long(l) if l == "clear" => clear = true,
            Arg::Long(l) if l == "automatic" && automatic.is_none() => {
                automatic = Some(match args.text()?.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err(usage(USAGE.into())),
                });
            }
            Arg::Long(l) if l == "for-everyone" => everyone = true,
            Arg::Long(l) if l == "unsigned" => unsigned = true,
            Arg::Long(l) if l == "zstd" => zstd = true,
            Arg::Long(l) if l == "remove" => without = true,
            Arg::Long(l) if l == "keyring" => keyring = true,
            Arg::Long(l) if l == "yes" => yes = true,
            Arg::Short('y') => yes = true,
            Arg::Long(l) if l == "keep-data" && data.is_none() => data = Some(false),
            Arg::Long(l) if l == "purge" && data.is_none() => data = Some(true),
            Arg::Long(l) if l == "name" => name = Some(args.text()?),
            Arg::Long(l) if l == "publisher" => publisher = Some(args.text()?),
            Arg::Long(l) if l == "license" => license = Some(args.text()?),
            Arg::Long(l) if l == "key" => key = Some(args.text()?),
            Arg::Long(l) if l == "from" => from = Some(args.text()?),
            Arg::Long(l) if l == "id" => id = Some(args.text()?),
            Arg::Long(l) if l == "to" => to = Some(args.text()?),
            Arg::Long(l) if l == "add-to" => add_to = Some(args.text()?),
            Arg::Long(l) if l == "sha256" && sha256.is_none() => sha256 = Some(args.text()?),
            Arg::Long(l) if l == "why" && why.is_none() => why = Some(args.text()?),
            Arg::Long(l) if l == "output" => output = Some(args.text()?),
            Arg::Long(l) if l == "days" && days.is_none() => {
                days = Some(match args.text()?.parse::<u32>() {
                    Ok(n @ 1..=FEED_DAYS_MOST) => n,
                    _ => {
                        return Err(usage(format!(
                            "--days: a number of days from 1 to {FEED_DAYS_MOST}"
                        )));
                    }
                });
            }
            Arg::Short('o') => output = Some(args.text()?),
            Arg::Long(l) if l == "confined" => confined = true,
            Arg::Long(l) if l == "help" => {
                println!("{USAGE}");
                return Ok(0);
            }
            Arg::Operand(operand) => operands.push(operand.to_string_lossy().into_owned()),
            _ => return Err(usage(USAGE.into())),
        }
    }
    let sub = subcommand.as_deref();
    let new_only = name.is_some() || publisher.is_some() || license.is_some();
    let key_ok = matches!(sub, Some("sign" | "pack" | "verify" | "feed")) || key.is_none();
    let output_ok = sub == Some("pack") || output.is_none();
    let zstd_ok = sub == Some("pack") || !zstd;
    let days_ok = sub == Some("feed") || days.is_none();
    let unsigned_ok = sub == Some("install") || !unsigned;
    let json_ok = matches!(sub, Some("list" | "info" | "search" | "sheet"))
        || (sub == Some("key") && operands.is_empty())
        || !json;
    let replace_ok =
        (sub == Some("key") && operands.len() == 2 && operands[0] == "use") || !replace;
    let password_ok = match (without, keyring) {
        (false, false) => true,
        (one, other) => one != other && sub == Some("key") && operands == ["password"],
    };
    if sub != Some("hold") && why.is_some() {
        return Err(usage(USAGE.into()));
    }
    if why.as_deref().is_some_and(|why| !protocol::why_ok(why)) {
        return Err(usage("--why takes one line of at most 200 characters".into()));
    }
    if !key_ok
        || !output_ok
        || !zstd_ok
        || !days_ok
        || !unsigned_ok
        || !json_ok
        || !replace_ok
        || !password_ok
        || (confined && (sub != Some("unpack") || !operands.is_empty()))
    {
        return Err(usage(USAGE.into()));
    }
    let everyone_ok = matches!(
        sub,
        Some(
            "install" | "remove" | "forget" | "update" | "rollback" | "hold" | "unhold" | "default"
        )
    ) || !everyone;
    let yes_ok = matches!(sub, Some("install" | "update")) || !yes;
    let data_ok = sub == Some("remove") || data.is_none();
    let rolling = sub == Some("key") && operands == ["rollover"];
    let from_ok = matches!(sub, Some("install" | "sheet")) || rolling || from.is_none();
    let rollover_ok = rolling || (id.is_none() && to.is_none() && add_to.is_none());
    // What is signed here has another SHA-256 than the file.
    let sha256_ok = sha256.is_none() || (sub == Some("install") && !unsigned);
    let update_ok = sub == Some("update") || (!check_only && automatic.is_none());
    let automatic_ok = automatic.is_none() || (!check_only && !yes && operands.is_empty());
    let clear_ok = (sub == Some("default") && operands.len() == 1) || !clear;
    // Tonight is an update's, for everyone's apps, one way or the other;
    // taking an app off it names the apps and has no yes to give.
    let night_ok = !(tonight || not_tonight)
        || (sub == Some("update")
            && everyone
            && !check_only
            && automatic.is_none()
            && !(tonight && not_tonight)
            && (!not_tonight || (!operands.is_empty() && !yes)));
    if !everyone_ok
        || !yes_ok
        || !data_ok
        || !from_ok
        || !rollover_ok
        || !sha256_ok
        || !update_ok
        || !automatic_ok
        || !clear_ok
        || !night_ok
    {
        return Err(usage(USAGE.into()));
    }
    let folder = || operands.first().map_or(".", String::as_str);
    match (sub, operands.as_slice()) {
        (Some("new"), [id, rest @ ..]) if rest.len() <= 1 => {
            new(id, rest.first().map(String::as_str), name, publisher, license)
        }
        _ if new_only => Err(usage(USAGE.into())),
        (Some("check"), [] | [_]) => check(folder()),
        (Some("schema"), []) => {
            println!("{}", bundle::schema());
            Ok(0)
        }
        (Some("upgrade-manifest"), [] | [_]) => upgrade(folder()),
        (Some("key"), []) if json => key::show_json(),
        (Some("key"), []) => key::show(),
        (Some("key"), [word, file]) if word == "copy" => key::copy(file),
        (Some("key"), [word, file]) if word == "use" => key::take(file, replace),
        (Some("key"), [word]) if word == "password" => key::password(without, keyring),
        (Some("key"), [_]) if rolling => {
            let (Some(id), Some(from), Some(to)) = (&id, &from, &to) else {
                return Err(usage(USAGE.into()));
            };
            key_rollover(id, from, to, add_to.as_deref())
        }
        (Some("sign"), [] | [_]) => sign(Path::new(folder()), key.as_deref()).map(|_| 0),
        (Some("pack"), [] | [_]) => {
            let method = if zstd { dkv::zip::Method::Zstd } else { dkv::zip::Method::Deflate };
            pack(Path::new(folder()), key.as_deref(), output.as_deref(), method)
        }
        (Some("verify"), [] | [_]) => verify(folder(), key.as_deref()),
        (Some("feed"), [folder, files @ ..]) => {
            feed(folder, files, key.as_deref(), days.unwrap_or(FEED_DAYS))
        }
        (Some("unpack"), []) if confined => Ok(confine::confined()),
        (Some("unpack"), [archive, folder]) => unpack(archive, folder),
        (Some("install"), [what]) if from.is_none() && address::is_one(what) => {
            if unsigned {
                return Err(fail("--unsigned takes a file that is here, not an address".into()));
            }
            let sha256 = checked_sha256(sha256)?;
            let file = address::fetch(what)?;
            let request = Request::Install { everyone, yes, facts: false, sha256 };
            let (stream, input) = ask(&request, Some(&file)).map_err(fail)?;
            installing(what, &stream, input)
        }
        (Some("install"), [what]) if from.is_none() && is_file(what) => {
            install(what, everyone, yes, unsigned, sha256)
        }
        (Some("install"), [id]) if !unsigned => get(id, from, everyone, yes, sha256),
        (Some("sheet"), [id]) => sheet(id, from, json),
        (Some("search"), words) if json => search_json(words),
        (Some("search"), words) if !words.is_empty() => search(words),
        (Some("catalog"), []) => list_catalogs(),
        (Some("catalog"), [add, name, url, root]) if add == "add" => add_catalog(name, url, root),
        (Some("catalog"), [remove, name]) if remove == "remove" => remove_catalog(name),
        (Some("list"), []) => list(json),
        (Some("info"), [id]) => info(id, json),
        (Some("remove"), [id]) => remove(id, everyone, data),
        (Some("update"), ids) if tonight || not_tonight => night(ids, tonight, yes),
        (Some("update"), []) if let Some(on) = automatic => {
            simple(&Request::Automatic { everyone, on }, "bundle")
        }
        (Some("update"), ids) => update(ids, everyone, check_only, yes, unasked),
        (Some("rollback"), [id]) => simple(&Request::Rollback { id: checked(id)?, everyone }, id),
        (Some("forget"), [id]) => simple(&Request::Forget { id: checked(id)?, everyone }, id),
        (Some("hold"), [id]) => simple(
            &Request::Hold { id: checked(id)?, everyone, on: true, by: util::asker(), why },
            id,
        ),
        (Some("unhold"), [id]) => {
            let by = util::asker();
            simple(&Request::Hold { id: checked(id)?, everyone, on: false, by, why: None }, id)
        }
        (Some("default"), [name]) if !clear && !everyone => show_default(name),
        (Some("default"), [name]) if clear => {
            simple(&Request::Default { name: line_name(name)?, line: None, everyone }, name)
        }
        (Some("default"), [name, line]) => {
            bundle::check_version_line(line).map_err(|why| usage(format!("{line}: {why}")))?;
            let request =
                Request::Default { name: line_name(name)?, line: Some(line.clone()), everyone };
            simple(&request, name)
        }
        (Some("history"), []) => history(None),
        (Some("history"), [id]) => history(Some(checked(id)?)),
        (Some("grant"), [id, permission, words @ ..]) => grant(id, permission, words),
        (Some("revoke"), [id, permission]) => revoke(id, permission),
        (Some(from_console::WORDS), [uid, id, permission]) => permission_words(uid, id, permission),
        (Some(from_console::GIVE), [uid, id, permission, list]) => {
            permission_give(uid, id, permission, list)
        }
        _ => Err(usage(USAGE.into())),
    }
}

/// `bundle run [--command NAME | --launcher ID [--task ID]] ID
/// [ARGUMENT...]`: what follows the bundle's ID is the program's, options
/// included. `bundle develop` says by `--news-to` which descriptor it handed
/// down for the news of the app, and by `--trace` that its trace goes there
/// too, by `--data` with the data of its reads and writes.
fn run_main(args: &mut Args) -> Result<i32, Fail> {
    args.stop_at_operand();
    let mut chosen = run::ChoiceOptions::default();
    let mut news = None;
    let mut trace = None;
    let id = loop {
        match args.next()? {
            Some(Arg::Long(l)) if chosen.takes(&l, args)? => {}
            Some(Arg::Long(l)) if l == develop::NEWS_TO && news.is_none() => {
                let number = args.text()?.parse().map_err(|_| usage(USAGE.into()))?;
                let handed = sysapi::fd::handed_down(number);
                news = Some(File::from(handed.map_err(|e| util::failed(&"the news", e))?));
            }
            Some(Arg::Long(l)) if l == "trace" => {
                trace.get_or_insert(tracing::Wanted::default());
            }
            Some(Arg::Long(l)) if l == "data" => {
                trace.get_or_insert(tracing::Wanted::default()).data = true;
            }
            Some(Arg::Long(l)) if l == "help" => {
                println!("{USAGE}");
                return Ok(0);
            }
            Some(Arg::Operand(id)) => break id.to_string_lossy().into_owned(),
            _ => return Err(usage(USAGE.into())),
        }
    };
    let hearing = news.as_ref().map(|to| started::Hearing { to, trace });
    if hearing.is_none() && trace.is_some() {
        return Err(usage(USAGE.into()));
    }
    run::run(&id, chosen.choice()?, args.rest(), hearing)
}

/// The manifest `what` names: a folder's manifest.json, or a file.
fn manifest_path(what: &str) -> (PathBuf, Option<PathBuf>) {
    let path = Path::new(what);
    if path.is_dir() {
        (path.join(MANIFEST), Some(path.to_path_buf()))
    } else {
        (path.into(), None)
    }
}

/// Reads the manifest at `path`: its text, or why it cannot be read.
fn read(path: &Path) -> Result<String, Fail> {
    if path.extension().is_some_and(|e| e == "dkv") {
        return Err(fail(format!(
            "{}: a packed bundle; check the folder it was made from",
            path.display()
        )));
    }
    let bytes = fs::read(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => fail(format!(
            "{}: not there; `bundle new ID` writes a manifest to start from",
            path.display()
        )),
        _ => util::failed(&path.display(), e),
    })?;
    String::from_utf8(bytes).map_err(|_| fail(format!("{}: it is not UTF-8 text", path.display())))
}

/// `bundle new ID [FOLDER]`: a folder for a new bundle, FOLDER or the
/// last part of its ID, with its manifest and a folder for its programs.
fn new(
    id: &str,
    folder: Option<&str>,
    name: Option<String>,
    publisher: Option<String>,
    license: Option<String>,
) -> Result<i32, Fail> {
    bundle::check_id(id).map_err(usage)?;
    dkv::develop::check_id(id).map_err(usage)?;
    let short = id.rsplit('.').next().unwrap_or(id);
    let folder = PathBuf::from(folder.unwrap_or(short));
    let name = name.unwrap_or_else(|| short.to_string());
    let publisher = publisher.unwrap_or_else(|| util::user_name(util::own_user()));
    let license = license.unwrap_or_else(|| LICENSE.into());
    bundle::spdx::check(&license).map_err(|why| usage(format!("--license: {why}")))?;
    let text = bundle::template(id, &name, &publisher, &license);
    // What it writes must read: a name or publisher it cannot hold is the
    // command line's mistake.
    if let Err(errors) = bundle::from_json(&text) {
        let why: Vec<String> = errors.iter().map(|e| e.message.clone()).collect();
        return Err(usage(why.join("; ")));
    }
    fs::create_dir_all(folder.join("bin")).map_err(|e| util::failed(&folder.display(), e))?;
    let path = folder.join(MANIFEST);
    let mut file =
        OpenOptions::new().write(true).create_new(true).mode(0o644).open(&path).map_err(
            |e| match e.kind() {
                io::ErrorKind::AlreadyExists => fail(format!(
                    "{} is there already; check it with `bundle check`",
                    path.display()
                )),
                _ => util::failed(&path.display(), e),
            },
        )?;
    file.write_all(text.as_bytes()).map_err(|e| util::failed(&path.display(), e))?;
    println!("wrote {}", path.display());
    println!(
        "put the program in {}, then check the bundle with `bundle check {}`",
        folder.join("bin").join(short).display(),
        folder.display()
    );
    if license == LICENSE {
        println!(
            "its license is {LICENSE}, your own terms: write an SPDX expression such as MIT in \
             \"license\" to choose another"
        );
    }
    let (own, made) = key::own()?;
    if made {
        println!("made your developer key, which signs your own builds: {}", own.path.display());
    }
    let _ = tell_bundled(&own.public);
    Ok(0)
}

/// `bundle check [FOLDER | FILE]`: what is wrong with a manifest, each on
/// a line of its own as `FILE:LINE: why`, and an ID no bundle has; in a
/// folder, also each program or icon it names that the folder lacks, and
/// each program of a Linux bundle that is Dukovo's (ADR 0625). What its apps
/// open is compared with the system's list of types ([`openers::flaws`]).
fn check(what: &str) -> Result<i32, Fail> {
    let (path, folder) = manifest_path(what);
    let text = read(&path)?;
    let manifest = match bundle::from_json(&text) {
        Ok(manifest) => manifest,
        Err(errors) => {
            for error in &errors {
                match error.line {
                    Some(line) => eprintln!("{}:{line}: {}", path.display(), error.message),
                    None => eprintln!("{}: {}", path.display(), error.message),
                }
            }
            return Ok(1);
        }
    };
    let mut missing = folder.as_deref().map_or_default(|folder| missing_files(&manifest, folder));
    missing.extend(dkv::develop::check_id(&manifest.id.0).err());
    let (wrong, odd) = openers::flaws(&manifest, file_types::system());
    for why in missing.iter().chain(&wrong) {
        eprintln!("{}: {why}", path.display());
    }
    for note in manifest.notes().into_iter().chain(odd) {
        println!("{}: note: {note}", path.display());
    }
    if !missing.is_empty() || !wrong.is_empty() {
        return Ok(1);
    }
    println!(
        "{}: ok: {} {}, manifest version {}",
        path.display(),
        manifest.id,
        manifest.version,
        manifest.manifest_version
    );
    Ok(0)
}

/// What of the files `manifest` names `folder` lacks: each program, as
/// an executable file, the icons, and each skill file as it is listed; and each program that would run as
/// another system's than the bundle's runtime ([`foreign_programs`]).
fn missing_files(manifest: &Manifest, folder: &Path) -> Vec<String> {
    let mut missing = Vec::new();
    for (name, program) in manifest.programs.iter() {
        for (arch, path) in program.path.iter() {
            match fs::metadata(folder.join(&path.0)) {
                Ok(meta) if meta.is_file() && meta.permissions().mode() & 0o111 != 0 => {}
                // A WebAssembly module is not run as a program is.
                Ok(meta) if meta.is_file() && *arch == bundle::Arch::Wasm => {}
                Ok(meta) if meta.is_file() => missing.push(format!(
                    "program {name} for {arch}, {}, may not be run: `chmod +x` it",
                    path.0
                )),
                _ => missing.push(format!("program {name} for {arch} is not at {}", path.0)),
            }
        }
    }
    if let Some(icon) = &manifest.icon
        && !folder.join(&icon.0).is_file()
    {
        missing.push(format!("the icon is not at {}", icon.0));
    }
    for launcher in manifest.entries.iter().flat_map(|entries| &entries.launchers) {
        if let Some(icon) = &launcher.icon
            && !folder.join(&icon.0).is_file()
        {
            missing.push(format!("the icon of launcher {} is not at {}", launcher.id, icon.0));
        }
    }
    let skills = manifest.actions.iter().flat_map(|actions| &actions.skills);
    for skill in skills {
        for file in &skill.files {
            let path = skill.path_of(file);
            let whole = folder.join(&path);
            match fs::symlink_metadata(&whole) {
                Ok(meta) if meta.is_file() => {
                    let same = meta.len() == file.size
                        && fs::read(&whole)
                            .is_ok_and(|bytes| sums::hex(&sums::sha256(&bytes)) == file.sha256.0);
                    if !same {
                        missing.push(format!(
                            "the skill file {path} is not the one the manifest lists, by its \
                             size and SHA-256"
                        ));
                    }
                }
                _ => missing.push(format!("the skill file {path} is not there")),
            }
        }
    }
    missing.extend(foreign_programs(manifest, |path| File::open(folder.join(path))));
    missing
}

/// Each program of `manifest`'s that `exec` would run as
/// another system's than the bundle's runtime says, which fails at its
/// first call (ADR 0610), as a line saying why. A Linux bundle's programs
/// must be Linux programs, or scripts: a Dukovo program in one would run
/// in a Linux view that has none of what it needs. A native bundle's must
/// carry Dukovo's note or name its dynamic linker: one without, as every
/// program built before the note was, runs as a Linux program, and
/// Dukovo's C library stops it at its first call with SIGILL. A script,
/// a WebAssembly module or a file that is not there is not looked at. `open`
/// opens a file of the folder by its path in it.
pub(crate) fn foreign_programs(
    manifest: &Manifest,
    open: impl Fn(&str) -> io::Result<File>,
) -> Vec<String> {
    let linux = manifest.runtime == bundle::Runtime::Linux;
    let mut foreign = Vec::new();
    for (name, program) in manifest.programs.iter() {
        for (_, path) in program.path.iter() {
            let abi = open(&path.0).and_then(|file| crate::linux::elf::abi_of(&file));
            match abi {
                Ok(Some(radix_elf::Abi::Dukovo)) if linux => foreign.push(format!(
                    "a Linux bundle holds Linux programs: {}, program {name}, is a Dukovo program",
                    path.0
                )),
                Ok(Some(radix_elf::Abi::Linux)) if !linux => foreign.push(format!(
                    "{}, program {name}, would run as a Linux program: it was built for an \
                     earlier Dukovo, without the note that marks Dukovo's programs; install a \
                     newer build of it",
                    path.0
                )),
                _ => {}
            }
        }
    }
    foreign
}

/// `bundle upgrade-manifest [FOLDER | FILE]`: brings a manifest of an
/// earlier version to this one. A version 1 manifest is a version 2
/// manifest without the fields version 2 adds (ADR 0625), so its
/// `manifest_version` is all that changes, in place, the rest of the file
/// as it was.
fn upgrade(what: &str) -> Result<i32, Fail> {
    let (path, _) = manifest_path(what);
    let text = read(&path)?;
    match bundle::from_json(&text) {
        Ok(manifest) if manifest.manifest_version < bundle::VERSION => {
            let upgraded = upgraded_text(&text).ok_or_else(|| {
                fail(format!("{}: its manifest_version is not a lone 1", path.display()))
            })?;
            bundle::from_json(&upgraded).map_err(|errors| {
                let why = errors.first().map_or_default(|error| error.message.clone());
                fail(format!("{}: as version {}, {why}", path.display(), bundle::VERSION))
            })?;
            let mode = fs::metadata(&path).map_or(0o644, |meta| meta.permissions().mode() & 0o7777);
            util::replace_whole(&path, &upgraded, mode)
                .map_err(|e| fail(format!("{}: {}", path.display(), util::strip_os_error(&e))))?;
            println!(
                "{}: manifest version {} is now {}; nothing else changes",
                path.display(),
                manifest.manifest_version,
                bundle::VERSION
            );
            Ok(0)
        }
        Ok(_) => {
            println!(
                "{}: manifest version {}, the newest this Dukovo reads: nothing to upgrade",
                path.display(),
                bundle::VERSION
            );
            Ok(0)
        }
        Err(errors) => {
            for error in &errors {
                eprintln!("{}: {error}", path.display());
            }
            Ok(1)
        }
    }
}

/// `text`, a version 1 manifest, with its `manifest_version` made the
/// newest: the one place where the key is followed by the number 1.
fn upgraded_text(text: &str) -> Option<String> {
    let key = "\"manifest_version\"";
    let at = text.find(key)?;
    if text[at + key.len()..].contains(key) {
        return None;
    }
    let rest = &text[at + key.len()..];
    let colon = rest.find(':')?;
    if !rest[..colon].trim().is_empty() {
        return None;
    }
    let after = &rest[colon + 1..];
    let number = after.len() - after.trim_start().len();
    let value = &after[number..];
    let one = value.strip_prefix('1')?;
    if one.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let start = at + key.len() + colon + 1 + number;
    Some(format!("{}{}{}", &text[..start], bundle::VERSION, &text[start + 1..]))
}

/// The key to sign with: the file `--key` names, or the developer key.
fn signing_key(file: Option<&str>) -> Result<SecretKey, Fail> {
    match file {
        Some(path) => key::of_file(path),
        None => {
            let (own, made) = key::own()?;
            if made {
                println!(
                    "made your developer key, which signs your own builds: {}",
                    own.path.display()
                );
            }
            key::secret_of(&own)
        }
    }
}

/// `bundle key rollover`: a link that moves `id` from the key in the
/// secret key file `from` to the public key `to`, as of now, printed or,
/// with `add_to`, added to that file of links.
fn key_rollover(id: &str, from: &str, to: &str, add_to: Option<&str>) -> Result<i32, Fail> {
    bundle::check_id(id).map_err(|why| usage(format!("--id: {why}")))?;
    let secret = key::of_file(from)?;
    let to =
        public_key(to).map_err(|_| usage("--to: the new key, RW..., or a file with it".into()))?;
    let Some(file) = add_to else {
        print!("{}", rollover::link(&secret, id, &to, tuf::time::now()));
        return Ok(0);
    };
    let existing = match fs::read_to_string(file) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(util::failed(&file, e)),
    };
    let whole = rollover_file(existing.as_deref(), &secret, id, &to, tuf::time::now())
        .map_err(|why| fail(format!("{file}: {why}")))?;
    fs::write(file, whole).map_err(|e| util::failed(&file, e))?;
    println!(
        "{file}: {id} moves from key {} to key {}; put the file at the top of the bundle's \
         folder and run bundle sign",
        secret.public().encoded(),
        to.encoded()
    );
    Ok(0)
}

/// The rollover file that holds `existing`, if there is one, and a link
/// of `secret`'s key to `to` at `since` after it. The file `existing` must
/// read as one, and its last link must end at `secret`'s key, for the same
/// ID and at an earlier time: links make one chain, and a key the chain
/// has been at is never moved back to.
fn rollover_file(
    existing: Option<&str>,
    secret: &SecretKey,
    id: &str,
    to: &PublicKey,
    since: i64,
) -> Result<String, String> {
    let from = secret.public();
    if *to == from {
        return Err("the new key is the old one".into());
    }
    let link = rollover::link(secret, id, to, since);
    let Some(existing) = existing else { return Ok(link) };
    let links = rollover::read(existing)?;
    if let Some(last) = links.last() {
        if last.to != from {
            return Err(format!(
                "its last link moves to key {}, not to the key you move from, {}",
                last.to.encoded(),
                from.encoded()
            ));
        }
        if last.id != id {
            return Err(format!("it moves {}, not {id}", last.id));
        }
        if last.since >= since {
            return Err("its last link is not earlier than now".into());
        }
    }
    if links.iter().any(|l| l.from == *to || l.to == *to) {
        return Err("its links have been at that key already; a rollover never moves back".into());
    }
    let whole = format!("{existing}\n{link}");
    rollover::read(&whole)?;
    Ok(whole)
}

/// Tells bundled(8) the developer key, which it trusts for this person's
/// own installs (ADR 0223).
fn tell_bundled(key: &PublicKey) -> Result<(), String> {
    let (_, mut input) = ask(&Request::DeveloperKey { key: *key }, None)?;
    match Answer::read(&mut input) {
        Ok(Some(Answer::Ok(_))) => Ok(()),
        Ok(Some(Answer::Error(why))) => Err(why),
        _ => Err("bundled gave no answer".into()),
    }
}

/// Sends `request` to bundled(8), with `archive` for an install; the
/// connection, and a reader of its answers.
pub(crate) fn ask(
    request: &Request,
    archive: Option<&File>,
) -> Result<(UnixStream, BufReader<UnixStream>), String> {
    let stream = UnixStream::connect(protocol::SOCKET).map_err(|e| {
        format!("cannot reach bundled at {}: {}", protocol::SOCKET, util::strip_os_error(&e))
    })?;
    let line = request.line();
    let sent = match archive {
        Some(file) => sysapi::net::send_with_fds(&stream, line.as_bytes(), &[file.as_fd()]),
        None => (&stream).write_all(line.as_bytes()),
    };
    sent.map_err(|e| format!("bundled: {e}"))?;
    let input = stream.try_clone().map_err(|e| format!("bundled: {e}"))?;
    Ok((stream, BufReader::new(input)))
}

/// The next answer, or why there is none.
pub(crate) fn answer(input: &mut BufReader<UnixStream>) -> Result<Answer, Fail> {
    match Answer::read(input) {
        Ok(Some(answer)) => Ok(answer),
        Ok(None) => Err(fail("bundled gave no answer".into())),
        Err(e) => Err(fail(format!("bundled: {e}"))),
    }
}

/// Whether everyone's bundles update by themselves, as bundled says. Its
/// state is root's to read, and this is how anyone else learns it.
///
/// # Errors
///
/// When bundled cannot be reached or gives no answer within 5 seconds.
pub(crate) fn automatic_for_everyone() -> Result<bool, String> {
    let (stream, _) = ask(&Request::AutomaticForEveryone, None)?;
    let within = Deadline::new(&stream, Duration::from_secs(5));
    let mut input = BufReader::new(within.map_err(|e| format!("bundled: {e}"))?);
    match Answer::read(&mut input) {
        Ok(Some(Answer::Ok(word))) if word == "on" || word == "off" => Ok(word == "on"),
        Ok(Some(Answer::Error(why))) => Err(why),
        Ok(_) => Err("bundled answered out of turn".into()),
        Err(e) => Err(format!("bundled: {e}")),
    }
}

/// Asks `question` on the terminal: whether the line typed starts with
/// one of `yes`'s letters.
fn agree(question: &str, yes: &[char]) -> Result<bool, Fail> {
    print!("{question}");
    io::stdout().flush().map_err(|e| util::failed(&"the output", e))?;
    let mut line = String::new();
    io::stdin().read_line(&mut line).map_err(|e| util::failed(&"the input", e))?;
    Ok(line.trim_start().chars().next().is_some_and(|c| yes.contains(&c.to_ascii_lowercase())))
}

/// Whether `install`'s operand names a file, rather than a bundle of a
/// catalog: a path, or a name with the packed extension. A word is never
/// taken for a file of its name in the working folder (ADR 0931).
fn is_file(what: &str) -> bool {
    what.contains('/') || what.ends_with(&format!(".{EXTENSION}"))
}

/// `bundle install FILE.dkv`: bundled shows the install sheet, asks, and
/// installs it sealed, for this person or for everyone. With `--unsigned`,
/// a file with no signature at all is signed with the developer key first,
/// after a warning (ADR 0391). With `sha256` only the file that has it is
/// installed, whatever is at `archive` by then.
fn install(
    archive: &str,
    everyone: bool,
    yes: bool,
    unsigned: bool,
    sha256: Option<String>,
) -> Result<i32, Fail> {
    let path = Path::new(archive);
    if path.is_dir() {
        return Err(fail(format!(
            "{archive} is a folder: make its .{EXTENSION} file with `bundle pack {archive}`, \
             then install that"
        )));
    }
    let file = File::open(path).map_err(|e| util::failed(&archive, e))?;
    let signed_here = if unsigned { sign_unsigned(archive, &file)? } else { None };
    let sent = signed_here.as_ref().map_or(&file, |(file, _)| file);
    let request = Request::Install { everyone, yes, facts: false, sha256: checked_sha256(sha256)? };
    let asked = ask(&request, Some(sent)).map_err(fail);
    let done = asked.and_then(|(stream, input)| installing(archive, &stream, input));
    if let Some((_, path)) = &signed_here {
        let _ = fs::remove_file(path);
    }
    done
}

/// For `bundle install --unsigned`: `file`, which has no signature, signed
/// with the developer key in a file of its own in the temporary folder,
/// which only this person sees, and that file's path; or nothing, if it is
/// signed already. One whose signature fails is refused: someone changed it
/// after it was signed.
fn sign_unsigned(archive: &str, file: &File) -> Result<Option<(File, PathBuf)>, Fail> {
    match signed::check_archive(file) {
        Ok(_) => return Ok(None),
        Err(why) if why == signed::NO_SIGNATURE => {}
        Err(why) => {
            return Err(fail(format!(
                "{archive}: {why}; --unsigned installs only a bundle with no signature at all"
            )));
        }
    }
    let key = signing_key(None)?;
    // As bundle new does: so that bundled knows the key, made now or not.
    let _ = tell_bundled(&key.public());
    let path = std::env::temp_dir().join(format!(
        "bundle-unsigned-{}-{}.{EXTENSION}",
        std::process::id(),
        util::now_ns()
    ));
    let time = build_time();
    let created = util::time_text(time, "%Y-%m-%dT%H:%M:%SZ", true);
    let made = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| util::failed(&path.display(), e))
        .and_then(|out| {
            let mut out = io::BufWriter::new(out);
            signed::sign_archive(file, &key, time, &created, &mut out)
                .map_err(|why| fail(format!("{archive}: {why}")))?;
            out.flush().map_err(|e| util::failed(&path.display(), e))?;
            File::open(&path).map_err(|e| util::failed(&path.display(), e))
        });
    let signed = match made {
        Ok(signed) => signed,
        Err(why) => {
            let _ = fs::remove_file(&path);
            return Err(why);
        }
    };
    println!(
        "{archive} is not signed: no publisher vouches for it, so nothing says who made it, or \
         that it is as they made it."
    );
    println!(
        "signed here by {}, which only this computer trusts, to install it; a later version of \
         it needs --unsigned too",
        key::words(&key.public())
    );
    Ok(Some((signed, path)))
}

/// `bundle install WORD`: bundled fetches the newest version a catalog
/// lists of the bundle WORD names, by its ID, its short name or a command
/// (ADR 0931), then shows its sheet and asks, as for a file; with
/// `sha256`, it fetches only a file that has it, and says APP-102 when
/// the catalog lists another.
pub(crate) fn get(
    id: &str,
    from: Option<String>,
    everyone: bool,
    yes: bool,
    sha256: Option<String>,
) -> Result<i32, Fail> {
    protocol::check_bundle_word(id).map_err(|why| {
        usage(format!(
            "{id}: neither a file nor a bundle's ID, name or command ({why}); `bundle search` \
             finds a bundle"
        ))
    })?;
    if let Some(name) = &from {
        catalogs::check_name(name).map_err(usage)?;
    }
    let request = Request::Get {
        id: id.into(),
        catalog: from,
        everyone,
        yes,
        sha256: checked_sha256(sha256)?,
    };
    let (stream, input) = ask(&request, None).map_err(fail)?;
    installing(id, &stream, input)
}

/// What `--sha256` names: a file's SHA-256 as `bundle sheet --json` says it,
/// in either case.
fn checked_sha256(sha256: Option<String>) -> Result<Option<String>, Fail> {
    let check = |hex: String| {
        let ok = hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        ok.then(|| hex.to_ascii_lowercase())
            .ok_or_else(|| usage("--sha256 takes the 64 hex digits of a SHA-256".into()))
    };
    sha256.map(check).transpose()
}

/// Shows an install's sheet, asks, and says what bundled did.
fn installing(
    what: &str,
    stream: &UnixStream,
    mut input: BufReader<UnixStream>,
) -> Result<i32, Fail> {
    loop {
        match answer(&mut input)? {
            Answer::Sheet(text) => print!("{text}"),
            Answer::Question => {
                let agreed = agree("Install it? [y/N] ", &['y'])?;
                let reply: &[u8] = if agreed { b"yes\n" } else { b"no\n" };
                let mut stream = stream;
                stream.write_all(reply).map_err(|e| fail(format!("bundled: {e}")))?;
            }
            Answer::Ok(done) => {
                println!("{done}");
                return Ok(0);
            }
            Answer::Error(why) => {
                eprintln!("bundle: {what}: {why}");
                if why.ends_with(signed::NO_SIGNATURE) && is_file(what) && !address::is_one(what) {
                    eprintln!(
                        "bundle: if you trust where it came from, `bundle install --unsigned \
                         {what}` signs it with your developer key and installs it"
                    );
                }
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// `word`, checked as a word that names a bundle: its ID, its folder's
/// name or a command (ADR 0931).
fn checked(word: &str) -> Result<String, Fail> {
    protocol::check_bundle_word(word).map_err(usage)?;
    Ok(word.into())
}

/// An ID, or one of the commands of its lines, as `bundle default` takes
/// them.
fn line_name(name: &str) -> Result<String, Fail> {
    if bundle::check_id(name).is_ok() {
        return Ok(name.into());
    }
    bundle::check_command_name(name).map_err(|why| usage(format!("{name}: {why}")))?;
    Ok(name.into())
}

/// `bundle default NAME`: which line of the ID NAME names runs in the
/// working folder, and why; the lines installed, and the defaults (ADR
/// 0387).
fn show_default(name: &str) -> Result<i32, Fail> {
    let request = Request::Lines { name: line_name(name)? };
    let (_stream, mut input) = ask(&request, None).map_err(fail)?;
    let mut lines = None;
    loop {
        match answer(&mut input)? {
            Answer::Lines(l) if lines.is_none() => lines = Some(l),
            Answer::Ok(_) => break,
            Answer::Error(why) => {
                eprintln!("bundle: {name}: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
    let lines = lines.ok_or_else(|| fail("bundled found no lines".into()))?;
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let none = || "none".to_string();
    match run::pick(&lines, &here, &run::pins()) {
        Ok((line, why)) => {
            let why = match why {
                run::Why::Project(path) => format!("as {} asks", path.display()),
                run::Why::Mine => "your default".into(),
                run::Why::Everyone => "everyone's default".into(),
                run::Why::Newest => "the newest installed".into(),
                run::Why::AddOn => "for the add-on that runs it".into(),
            };
            println!("{}: {line} runs here, {why}", lines.id);
        }
        Err(why) => println!("{}: none runs here: {why}", lines.id),
    }
    println!("lines installed: {}", lines.lines.join(", "));
    println!("your default: {}", lines.mine.clone().unwrap_or_else(none));
    println!("everyone's default: {}", lines.everyone.clone().unwrap_or_else(none));
    if !lines.files.is_empty() {
        println!("a project chooses with: {}", lines.files.join(", "));
    }
    Ok(0)
}

/// Asks bundled `request`, and says what it did, or why not.
fn simple(request: &Request, what: &str) -> Result<i32, Fail> {
    let (_stream, mut input) = ask(request, None).map_err(fail)?;
    match answer(&mut input)? {
        Answer::Ok(done) => {
            // A hold that keeps a reason says it on a line of its own.
            match done.split_once(protocol::REASON_KEPT) {
                Some((said, why)) => {
                    println!("{said}");
                    println!("bundle: the reason kept with it: {why}");
                }
                None => println!("{done}"),
            }
            Ok(0)
        }
        Answer::Error(why) => {
            eprintln!("bundle: {what}: {why}");
            Ok(1)
        }
        _ => Err(fail("bundled answered out of turn".into())),
    }
}

/// `bundle update`: with `--check`, the bundles whose catalogs list a
/// newer version; otherwise each updated, shown and asked about only
/// when it asks for more than the version it replaces. With `unasked`, it is
/// updated(8) that does it, and no person.
fn update(
    ids: &[String],
    everyone: bool,
    check: bool,
    yes: bool,
    unasked: bool,
) -> Result<i32, Fail> {
    let ids = ids.iter().map(|id| checked(id)).collect::<Result<Vec<_>, _>>()?;
    let request = Request::Update { ids, everyone, check, yes, unasked };
    let (stream, mut input) = ask(&request, None).map_err(fail)?;
    let mut rows: Vec<Available> = Vec::new();
    let mut notes = Vec::new();
    let said = loop {
        match answer(&mut input)? {
            Answer::Available(row) => rows.push(row),
            Answer::Note(note) if check => notes.push(note),
            Answer::Note(note) => println!("{note}"),
            Answer::Sheet(text) => print!("{text}"),
            Answer::Question => {
                let agreed = agree("Install it? [y/N] ", &['y'])?;
                let reply: &[u8] = if agreed { b"yes\n" } else { b"no\n" };
                let mut stream = &stream;
                stream.write_all(reply).map_err(|e| fail(format!("bundled: {e}")))?;
            }
            Answer::Ok(said) => break said,
            Answer::Error(why) => {
                eprintln!("bundle: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    };
    let mut parts = said.split("; ");
    let summary = parts.next().unwrap_or_default();
    for note in parts {
        eprintln!("bundle: {note}");
    }
    if check && !rows.is_empty() {
        let width = rows.iter().map(|r| r.id.len()).max().unwrap_or(2).max(2);
        let from_width = rows.iter().map(|r| r.from.len()).max().unwrap_or(9).max(9);
        let to_width = rows.iter().map(|r| r.to.len()).max().unwrap_or(6).max(6);
        println!("{:width$}  {:from_width$}  {:to_width$}  CATALOG", "ID", "INSTALLED", "NEWEST");
        for row in &rows {
            let rebuilt = bundle::split_build(&row.from).0 == bundle::split_build(&row.to).0;
            let rebuild = if rebuilt { "  (rebuild)" } else { "" };
            let held = if row.held { "  (held)" } else { "" };
            println!(
                "{:width$}  {:from_width$}  {:to_width$}  {}{rebuild}{held}",
                row.id,
                row.from,
                row.to,
                row.catalog.as_deref().unwrap_or("its own feed")
            );
            if let Some(why) = row.rebuild_reason.as_ref().filter(|_| rebuilt) {
                println!("  rebuilt: {why}");
            }
            if let Some(news) = &row.news {
                println!("  new: {news}");
            }
            // Why, only where the hold keeps a reason.
            if let Some(why) = row.held_reason.as_ref().filter(|_| row.held) {
                println!("  held: {why}");
            }
        }
    }
    for note in notes {
        println!("{note}");
    }
    println!("{summary}");
    Ok(0)
}

/// `bundle update --for-everyone --tonight` (`on`) or `--not-tonight`: has
/// the updates of `ids`, or of every app that has one, installed in
/// tonight's window, or takes the apps off it.
fn night(ids: &[String], on: bool, yes: bool) -> Result<i32, Fail> {
    let ids = ids.iter().map(|id| checked(id)).collect::<Result<Vec<_>, _>>()?;
    let request = Request::Tonight { ids, on, yes, by: util::asker() };
    let (_stream, mut input) = ask(&request, None).map_err(fail)?;
    loop {
        match answer(&mut input)? {
            Answer::Note(note) => println!("bundle: {note}"),
            // An update that asks for more than the version it replaces:
            // what it asks for, and then why it is not queued.
            Answer::Sheet(text) => print!("{text}"),
            Answer::Ok(said) => {
                println!("bundle: {said}");
                return Ok(0);
            }
            Answer::Error(why) => {
                eprintln!("bundle: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// What `bundle update --check` finds for this person's bundles.
pub(crate) struct Pending {
    /// Each bundle whose catalog, or feed, lists a newer version.
    pub(crate) rows: Vec<Available>,
    /// What bundled says besides, for a person.
    pub(crate) notes: Vec<String>,
}

/// The updates waiting for this person's bundles, as `bundle update
/// --check` finds them, for `update --json`.
pub(crate) fn pending_updates() -> Result<Pending, Fail> {
    let request = Request::Update {
        ids: Vec::new(),
        everyone: false,
        check: true,
        yes: false,
        unasked: false,
    };
    let (_stream, mut input) = ask(&request, None).map_err(fail)?;
    let mut found = Pending { rows: Vec::new(), notes: Vec::new() };
    loop {
        match answer(&mut input)? {
            Answer::Available(row) => found.rows.push(row),
            Answer::Note(note) => found.notes.push(note),
            Answer::Ok(said) => {
                // The summary, then what came with it.
                found.notes.extend(said.split("; ").skip(1).map(str::to_string));
                return Ok(found);
            }
            Answer::Error(why) => return Err(fail(why)),
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// What bundled did to this person's bundles and everyone's, or to one,
/// the newest last; or bundled's words when it refuses. `Err` when it
/// cannot be asked.
pub(crate) fn history_events(id: Option<String>) -> Result<Result<Vec<Event>, String>, Fail> {
    let (_stream, mut input) = ask(&Request::History { id }, None).map_err(fail)?;
    let mut events = Vec::new();
    loop {
        match answer(&mut input)? {
            Answer::Event(event) => events.push(event),
            Answer::Ok(_) => return Ok(Ok(events)),
            Answer::Error(why) => return Ok(Err(why)),
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// `bundle history`: what bundled did to this person's bundles and
/// everyone's, or to one, the newest last.
fn history(id: Option<String>) -> Result<i32, Fail> {
    let events = match history_events(id)? {
        Ok(events) => events,
        Err(why) => {
            eprintln!("bundle: {why}");
            return Ok(1);
        }
    };
    let me = sysapi::process::uid();
    for event in &events {
        println!("{}", history_line(event, me));
    }
    if events.is_empty() {
        println!("bundled has done nothing to your bundles yet");
    }
    Ok(0)
}

/// An event of the history, as a line: when, the ID, and what was done.
fn history_line(e: &Event, me: u32) -> String {
    let when = util::time_text(i64::try_from(e.when).unwrap_or(0), "%Y-%m-%d %H:%M", true);
    let from = e.from.as_deref().unwrap_or("?");
    let to = e.to.as_deref().unwrap_or("?");
    let note = if e.note.is_empty() { String::new() } else { format!(", {}", e.note) };
    let what = match e.what {
        What::Installed => format!("installed {to}{note}"),
        What::Updated => format!("updated {from} to {to}{note}"),
        What::RolledBack => format!("went back to {to}, from {from}{note}"),
        What::Removed => format!("removed {from}{note}"),
        What::Held => format!("held at {from}"),
        What::Released => format!("let go at {from}, to update again"),
        What::Waiting => format!("{to} {}", e.note),
        What::Failed => format!("{to} did not update: {}", e.note),
        What::Flawed => format!("{from} has known flaws: {}", e.note),
        What::Withdrawn => format!("{from} was withdrawn: {}", e.note),
        What::Forgotten => format!("forgot its {}", e.note),
    };
    let whose = if e.place == Place::Everyone { ", for everyone" } else { "" };
    let by = match e.by {
        None => ", by itself".to_string(),
        Some(uid) if uid == me => String::new(),
        Some(uid) => {
            bundled_name(uid).map_or_else(|| format!(", by user {uid}"), |n| format!(", by {n}"))
        }
    };
    format!("{when}  {}  {what}{whose}{by}", e.id)
}

/// The name of user `uid`, if it has an account.
fn bundled_name(uid: u32) -> Option<String> {
    crate::bundled::account(uid).ok().map(|u| u.name)
}

/// How many bundles this person can run, theirs and everyone's, a
/// bundle installed for both counted once, as bundled(8) lists them for
/// dukofetch(1); `None` when bundled cannot be asked or does not answer
/// within two seconds.
pub fn count() -> Option<usize> {
    let (stream, _) = ask(&Request::List, None).ok()?;
    let mut input = BufReader::new(Deadline::new(&stream, Duration::from_secs(2)).ok()?);
    let mut ids = std::collections::HashSet::new();
    loop {
        match Answer::read(&mut input).ok()?? {
            Answer::Listed(listed) => ids.insert(listed.id),
            Answer::Ok(_) => return Some(ids.len()),
            _ => return None,
        };
    }
}

/// The bundles this person can run, theirs and everyone's, as `bundle
/// list` gives them.
pub(crate) fn installed() -> Result<Vec<protocol::Listed>, Fail> {
    let (_stream, mut input) = ask(&Request::List, None).map_err(fail)?;
    let mut rows = Vec::new();
    loop {
        match answer(&mut input)? {
            Answer::Listed(listed) => rows.push(listed),
            Answer::Ok(_) => return Ok(rows),
            Answer::Error(why) => return Err(fail(format!("bundled: {why}"))),
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// The IDs of the bundles installed for everyone, as feature(8) asks.
pub(crate) fn installed_for_everyone() -> Result<Vec<String>, Fail> {
    let (_stream, mut input) = ask(&Request::List, None).map_err(fail)?;
    let mut ids = Vec::new();
    loop {
        match answer(&mut input)? {
            Answer::Listed(listed) if listed.place == Place::Everyone => ids.push(listed.id),
            Answer::Listed(_) => {}
            Answer::Ok(_) => return Ok(ids),
            Answer::Error(why) => return Err(fail(format!("bundled: {why}"))),
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// `bundle list`: the bundles this person can run, theirs and everyone's;
/// with `json`, as the document bundle(1) describes.
fn list(json: bool) -> Result<i32, Fail> {
    let (_stream, mut input) = ask(&Request::List, None).map_err(fail)?;
    let mut rows = Vec::new();
    loop {
        match answer(&mut input)? {
            Answer::Listed(l) => rows.push(l),
            Answer::Ok(_) => break,
            Answer::Error(why) => {
                eprintln!("bundle: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
    if json {
        crate::json::print(&documents::List::of(rows))?;
        return Ok(0);
    }
    if rows.is_empty() {
        println!("no bundles are installed");
        return Ok(0);
    }
    rows.sort_by(|a, b| a.id.cmp(&b.id).then(a.place.cmp(&b.place)));
    let width = rows.iter().map(|r| r.id.len()).max().unwrap_or(2).max(2);
    let folder_width = rows.iter().map(|r| r.folder.len()).max().unwrap_or(6).max(6);
    let version_width = rows.iter().map(|r| r.version.len()).max().unwrap_or(7).max(7);
    let flaws_width = rows.iter().map(|r| r.flags.shown().len()).max().unwrap_or(5).max(5);
    println!(
        "{:width$}  {:folder_width$}  {:version_width$}  {:9}  {:flaws_width$}  NAME",
        "ID", "FOLDER", "VERSION", "FOR", "FLAWS"
    );
    for row in rows {
        let whose = match row.place {
            Place::Everyone => "everyone",
            Place::User(_) => "you",
        };
        // The reason of a hold, only where a hold has one.
        let held = row.held_reason.as_ref().filter(|_| row.held);
        // Only an app of everyone's is asked for tonight.
        let tonight = if row.tonight.is_some() { ", installs tonight" } else { "" };
        let withdrawn = row.withdrawn.as_ref().map_or_default(|w| format!(", {}", w.line(&row.id)));
        let from = row.developed.as_ref().map_or_default(|in_it| from_folder(&row.id, in_it));
        println!(
            "{:width$}  {:folder_width$}  {:version_width$}  {whose:9}  {:flaws_width$}  \
             {}{from}{}{tonight}{withdrawn}",
            row.id,
            row.folder,
            row.version,
            row.flags.shown(),
            row.name,
            held.map_or_default(|why| format!(", held: {why}"))
        );
    }
    Ok(0)
}

/// What `bundle list` says behind the name of the app `id`, which runs from a
/// folder.
fn from_folder(id: &str, developed: &protocol::DevelopedIn) -> String {
    let gone = if developed.there { "" } else { ", which is gone" };
    let mark = FromFolder::of(id).unwrap_or(FromFolder::Build).mark();
    format!("{mark}, from {}{gone}", developed.path)
}

/// `bundle search WORD...`: the newest version of each bundle the
/// catalogs list whose ID or name holds every word.
fn search(words: &[String]) -> Result<i32, Fail> {
    let (_stream, mut input) =
        ask(&Request::Search { words: words.to_vec(), json: false }, None).map_err(fail)?;
    let mut hits = Vec::new();
    let said = loop {
        match answer(&mut input)? {
            Answer::Hit(hit) => hits.push(hit),
            Answer::Ok(said) => break said,
            Answer::Error(why) => {
                eprintln!("bundle: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    };
    // What came after the count: catalogs that could not be read.
    for note in said.split("; ").skip(1) {
        eprintln!("bundle: {note}");
    }
    if hits.is_empty() {
        println!("no bundle found");
        return Ok(1);
    }
    let width = hits.iter().map(|h| h.id.len()).max().unwrap_or(2).max(2);
    let version_width = hits.iter().map(|h| h.version.len()).max().unwrap_or(7).max(7);
    let catalog_width = hits.iter().map(|h| h.catalog.len()).max().unwrap_or(7).max(7);
    let flaws_width = hits.iter().map(|h| h.flags.shown().len()).max().unwrap_or(5).max(5);
    println!(
        "{:width$}  {:version_width$}  {:catalog_width$}  {:flaws_width$}  NAME",
        "ID", "VERSION", "CATALOG", "FLAWS"
    );
    for hit in hits {
        println!(
            "{:width$}  {:version_width$}  {:catalog_width$}  {:flaws_width$}  {}",
            hit.id,
            hit.version,
            hit.catalog,
            hit.flags.shown(),
            hit.name
        );
    }
    Ok(0)
}

/// `bundle sheet ID [--from CATALOG]`: the sheet of the newest version of
/// `id` that `from`, or the first catalog that lists it, lists, as `bundle
/// install` shows it; with `json`, its facts as one document instead.
/// Nothing is installed. It is no failure that the sheet says the install
/// would be refused: it is one that no catalog lists the bundle or none
/// could be read, which bundled says, with its ID.
fn sheet(id: &str, from: Option<String>, json: bool) -> Result<i32, Fail> {
    let id = checked(id)?;
    if let Some(name) = &from {
        catalogs::check_name(name).map_err(usage)?;
    }
    let (_stream, mut input) = ask(&Request::Sheet { id: id.clone(), from }, None).map_err(fail)?;
    loop {
        match answer(&mut input)? {
            Answer::Sheet(text) if !json => print!("{text}"),
            Answer::Document(text) if json => println!("{text}"),
            // bundled says both, and each asker reads one.
            Answer::Sheet(_) | Answer::Document(_) => {}
            Answer::Ok(_) => return Ok(0),
            Answer::Error(why) => {
                eprintln!("bundle: {id}: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// `bundle search --json [WORD...]`: bundled's document of the bundles
/// of the catalogs it could read, which holds each other one and why. It
/// is no failure that nothing matches; it is one that no catalog could be
/// read, which bundled says after the document, with its ID.
fn search_json(words: &[String]) -> Result<i32, Fail> {
    let request = Request::Search { words: words.to_vec(), json: true };
    let (_stream, mut input) = ask(&request, None).map_err(fail)?;
    loop {
        match answer(&mut input)? {
            Answer::Document(text) => println!("{text}"),
            Answer::Ok(_) => return Ok(0),
            Answer::Error(why) => {
                eprintln!("bundle: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// `bundle catalog`: each catalog, whether it is on, how many bundles it
/// listed when bundled last read it, and until when that holds.
fn list_catalogs() -> Result<i32, Fail> {
    let (_stream, mut input) = ask(&Request::Catalogs, None).map_err(fail)?;
    let mut rows: Vec<Shown> = Vec::new();
    let said = loop {
        match answer(&mut input)? {
            Answer::Catalog(shown) => rows.push(shown),
            Answer::Ok(said) => break said,
            Answer::Error(why) => {
                eprintln!("bundle: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    };
    for note in said.split("; ").skip(1) {
        eprintln!("bundle: {note}");
    }
    if rows.is_empty() {
        println!("no catalog is set: `elevate bundle catalog add NAME URL ROOT-FILE` adds one");
        return Ok(0);
    }
    let width = rows.iter().map(|r| r.name.len()).max().unwrap_or(4).max(4);
    println!("{:width$}  {:3}  {:7}  {:13}  URL", "NAME", "", "BUNDLES", "READ");
    for row in rows {
        let state = if row.off { "off" } else { "on" };
        let read = row
            .read
            .map_or_else(|| "never".to_string(), |t| util::time_text(t, "%Y-%m-%d %H:%M", true));
        let stale = row.expires.is_some_and(|e| e <= util::now_ns() as i64 / 1_000_000_000);
        let read = if stale { format!("{read}!") } else { read };
        println!("{:width$}  {state:3}  {:<7}  {read:13}  {}", row.name, row.bundles, row.url);
    }
    Ok(0)
}

/// `bundle catalog add NAME URL ROOT-FILE`: bundled reads the catalog
/// with that root before it keeps it.
fn add_catalog(name: &str, url: &str, root: &str) -> Result<i32, Fail> {
    catalogs::check_name(name).map_err(usage)?;
    let url = catalogs::check_url(url).map_err(usage)?;
    let file = File::open(root).map_err(|e| util::failed(&root, e))?;
    let request = Request::CatalogAdd { name: name.into(), url };
    let (_stream, mut input) = ask(&request, Some(&file)).map_err(fail)?;
    done(&mut input, name)
}

/// `bundle catalog remove NAME`.
fn remove_catalog(name: &str) -> Result<i32, Fail> {
    catalogs::check_name(name).map_err(usage)?;
    let (_stream, mut input) =
        ask(&Request::CatalogRemove { name: name.into() }, None).map_err(fail)?;
    done(&mut input, name)
}

/// Says bundled's last answer: what it did, or why not.
fn done(input: &mut BufReader<UnixStream>, what: &str) -> Result<i32, Fail> {
    match answer(input)? {
        Answer::Ok(said) => {
            println!("{said}");
            Ok(0)
        }
        Answer::Error(why) => {
            eprintln!("bundle: {what}: {why}");
            Ok(1)
        }
        _ => Err(fail("bundled answered out of turn".into())),
    }
}

/// A line of `bundle info` for a permission that is settled, by the person or
/// by the list of what comes with the system.
fn said_line(grant: &grants::Grant) -> String {
    let when = util::time_text(i64::try_from(grant.since).unwrap_or(0), "%Y-%m-%d", true);
    let what = match grant.said {
        grants::Said::Allow if grant.given.is_empty() => "allowed".to_string(),
        grants::Said::Allow => format!("allowed: {}", grant.given.join(", ")),
        grants::Said::Never => "not allowed".to_string(),
    };
    format!("    {}: {what}, since {when}", grant.permission)
}

/// `text` with its first letter in capitals, to stand as a line of its own.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}", first.unwrap_or_default(), chars.as_str())
}

/// `bundle info ID`: an installed bundle's sheet, what is settled of its
/// permissions, where it is and when it was installed; with `json`, those
/// facts as bundled's document.
fn info(id: &str, json: bool) -> Result<i32, Fail> {
    protocol::check_bundle_word(id).map_err(usage)?;
    let (_stream, mut input) = ask(&Request::Info { id: id.into(), json }, None).map_err(fail)?;
    let mut said = Vec::new();
    loop {
        match answer(&mut input)? {
            Answer::Document(text) => println!("{text}"),
            Answer::Ok(_) if json => return Ok(0),
            Answer::Sheet(text) => print!("{text}"),
            Answer::Granted(grant) => said.push(grant),
            // A withdrawal of its version comes before what the person said.
            Answer::Note(note) => println!("  {}", sentence(&note)),
            Answer::Ok(what) => {
                if !said.is_empty() {
                    println!("  Settled permissions:");
                    said.sort_by(|a, b| a.permission.cmp(&b.permission));
                    for grant in &said {
                        println!("{}", said_line(grant));
                    }
                }
                for part in what.split("; ") {
                    println!("  {}", sentence(part));
                }
                return Ok(0);
            }
            Answer::Error(why) => {
                eprintln!("bundle: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// Whether the bundle `id` is installed for everyone and not for the person
/// who asks.
fn is_everyones_alone(id: &str) -> bool {
    let Ok((_stream, mut input)) = ask(&Request::Info { id: id.into(), json: true }, None) else {
        return false;
    };
    let Ok(Answer::Document(facts)) = answer(&mut input) else { return false };
    serde_json::from_str(&facts).is_ok_and(|facts: serde_json::Value| facts["for_everyone"] == true)
}

/// `bundle remove ID`: removes it, after asking whether to delete its
/// settings and data unless `--keep-data` or `--purge` answers.
pub(crate) fn remove(id: &str, everyone: bool, data: Option<bool>) -> Result<i32, Fail> {
    protocol::check_bundle_word(id).map_err(usage)?;
    let purge = match data {
        Some(purge) => purge,
        // Removing for everyone leaves each person's data.
        None if everyone => false,
        // bundled refuses it, so there is nothing to ask.
        None if is_everyones_alone(id) => false,
        None if io::stdin().is_terminal() => {
            agree("Also delete its settings and data? [k]eep or [d]elete: ", &['d'])?
        }
        None => {
            return Err(usage(
                "say whether to delete its settings and data: --keep-data or --purge".into(),
            ));
        }
    };
    let (_stream, mut input) =
        ask(&Request::Remove { id: id.into(), everyone, purge }, None).map_err(fail)?;
    match answer(&mut input)? {
        Answer::Ok(what) => {
            println!("{what}");
            if !purge && !everyone {
                println!("its settings and data stay; a later version of it picks them up");
            }
            Ok(0)
        }
        Answer::Error(why) => {
            eprintln!("bundle: {why}");
            Ok(1)
        }
        _ => Err(fail("bundled answered out of turn".into())),
    }
}

/// `bundle grant ID PERMISSION [WORD...]`: gives an app a permission it
/// asks for, as it asks for it, or with less (`documents=read` for its
/// `documents=read-write`), after the trusted prompt's yes on this
/// console (ADR 0224).
fn grant(id: &str, permission: &str, words: &[String]) -> Result<i32, Fail> {
    protocol::check_bundle_word(id).map_err(usage)?;
    let found = bundle::permissions::find(permission).ok_or_else(|| {
        usage(format!("{permission} is no permission of manifest.json(5)'s list"))
    })?;
    for word in words {
        grants::check_word(found, word).map_err(usage)?;
    }
    let request =
        Request::Grant { id: id.into(), permission: permission.into(), words: words.to_vec() };
    said(&request)
}

/// `bundle revoke ID PERMISSION`: takes a permission away from an app,
/// now and from now on; a run of it that holds it stops.
fn revoke(id: &str, permission: &str) -> Result<i32, Fail> {
    protocol::check_bundle_word(id).map_err(usage)?;
    if bundle::permissions::find(permission).is_none() {
        return Err(usage(format!("{permission} is no permission of manifest.json(5)'s list")));
    }
    said(&Request::Revoke { id: id.into(), permission: permission.into() })
}

/// `bundle permission-words UID ID PERMISSION`, which authd(8) runs for the
/// web console: prints what the question whether an app may have a
/// permission says to an account, as one JSON document (ADR 1430).
fn permission_words(uid: &str, id: &str, permission: &str) -> Result<i32, Fail> {
    let uid = account_number(uid)?;
    let request = Request::PermissionWords { uid, id: id.into(), permission: permission.into() };
    let (_stream, mut input) = ask(&request, None).map_err(fail)?;
    loop {
        match answer(&mut input)? {
            Answer::Document(text) => println!("{text}"),
            Answer::Ok(_) => return Ok(0),
            Answer::Error(why) => {
                eprintln!("bundle: {why}");
                return Ok(1);
            }
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
}

/// `bundle permission-give UID ID PERMISSION LIST`, which authd(8) runs once
/// a person proved in the web console that they allow this: has bundled
/// keep it. Run by anybody else it gives nothing, as bundled asks authd
/// whether it started this very process for it.
fn permission_give(uid: &str, id: &str, permission: &str, list: &str) -> Result<i32, Fail> {
    said(&Request::PermissionGive {
        uid: account_number(uid)?,
        id: id.into(),
        permission: permission.into(),
        list: list.into(),
    })
}

/// The account's number that `text` is.
fn account_number(text: &str) -> Result<u32, Fail> {
    text.parse().map_err(|_| usage(format!("{text} is no account's number")))
}

/// Sends a grant, a yes or a revoke, and says what came of it.
fn said(request: &Request) -> Result<i32, Fail> {
    let (_stream, mut input) = ask(request, None).map_err(fail)?;
    match answer(&mut input)? {
        Answer::Ok(what) => {
            println!("{what}");
            Ok(0)
        }
        Answer::Error(why) => {
            eprintln!("bundle: {why}");
            Ok(1)
        }
        _ => Err(fail("bundled answered out of turn".into())),
    }
}

/// The time a signature and an SBOM say they were made: now, or
/// `SOURCE_DATE_EPOCH`, for builds that come out the same each time.
fn build_time() -> i64 {
    std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|t| t.parse::<i64>().ok())
        .unwrap_or_else(|| (util::now_ns() / 1_000_000_000) as i64)
}

/// `bundle sign [FOLDER]`: checks the bundle, then writes its SBOM if it has
/// none, the list of its files and the signature of the list.
fn sign(folder: &Path, key: Option<&str>) -> Result<Manifest, Fail> {
    let text = read(&folder.join(MANIFEST))?;
    let manifest = signed::parse_manifest(text.as_bytes()).map_err(fail)?;
    let missing = missing_files(&manifest, folder);
    if let Some(why) = missing.first() {
        return Err(fail(format!("{}: {why}", folder.display())));
    }
    let key = signing_key(key)?;
    let time = build_time();
    let created = util::time_text(time, "%Y-%m-%dT%H:%M:%SZ", true);
    let (manifest, files) = signed::sign_folder(folder, &key, time, &created)
        .map_err(|why| fail(format!("{}: {why}", folder.display())))?;
    println!(
        "{}: signed {} {}, {files} files, with {}",
        folder.display(),
        manifest.id,
        manifest.version,
        key::words(&key.public())
    );
    Ok(manifest)
}

/// `bundle pack [FOLDER]`: the folder's `.dkv` file, ID-VERSION.dkv unless
/// `--output` names another. A folder whose signature checks is packed as
/// it is; one that is not signed, or has changed, is signed first, and
/// `--key` signs it again with that key. Its files are packed with
/// `method`.
fn pack(
    folder: &Path,
    key: Option<&str>,
    output: Option<&str>,
    method: dkv::zip::Method,
) -> Result<i32, Fail> {
    if key.is_some() || signed::check_folder(folder).is_err() {
        sign(folder, key)?;
    }
    let checked =
        signed::check_folder(folder).map_err(|why| fail(format!("{}: {why}", folder.display())))?;
    let name = format!("{}-{}.{EXTENSION}", checked.manifest.id, checked.manifest.version);
    let output = PathBuf::from(output.unwrap_or(&name));
    // Written beside, and renamed into place once whole.
    let partial = output.with_extension(format!("{EXTENSION}.partial"));
    let file = File::create(&partial).map_err(|e| util::failed(&partial.display(), e))?;
    let mut out = io::BufWriter::new(file);
    let packed = signed::pack_with(folder, &mut out, method).and_then(|checked| {
        out.flush().map_err(|e| e.to_string())?;
        Ok(checked)
    });
    let checked = match packed {
        Ok(checked) => checked,
        Err(why) => {
            let _ = fs::remove_file(&partial);
            return Err(fail(format!("{}: {why}", folder.display())));
        }
    };
    fs::rename(&partial, &output).map_err(|e| util::failed(&output.display(), e))?;
    let size = fs::metadata(&output).map_or(0, |m| m.len());
    println!(
        "wrote {}: {} {}, {} files, {}, signed by {}",
        output.display(),
        checked.manifest.id,
        checked.manifest.version,
        checked.files,
        util::human(size, false),
        key::words(&checked.key)
    );
    Ok(0)
}

/// The public key `--key` gives: the key itself, or a file holding it.
fn public_key(given: &str) -> Result<PublicKey, Fail> {
    if given.starts_with("RW") && !Path::new(given).exists() {
        return PublicKey::decode(given).map_err(|why| usage(format!("--key: {why}")));
    }
    let text = fs::read_to_string(given).map_err(|e| util::failed(&given, e))?;
    PublicKey::read(&text).map_err(|why| fail(format!("{given}: {why}")))
}

/// `bundle verify [FOLDER | FILE.dkv]`: checks a bundle's signature and
/// every file against it, and says whose key signed it; with `--key`,
/// fails unless that key did.
fn verify(what: &str, key: Option<&str>) -> Result<i32, Fail> {
    let wanted = key.map(public_key).transpose()?;
    let path = Path::new(what);
    let checked = if path.is_dir() {
        signed::check_folder(path)
    } else {
        let file = File::open(path).map_err(|e| util::failed(&path.display(), e))?;
        signed::check_archive(&file)
    };
    let checked = match checked {
        Ok(checked) => checked,
        Err(why) => {
            eprintln!("{what}: {why}");
            return Ok(1);
        }
    };
    if let Some(wanted) = wanted
        && wanted != checked.key
    {
        eprintln!("{what}: signed by key {}, not by {}", checked.key.encoded(), wanted.encoded());
        return Ok(1);
    }
    let when = checked
        .signed_at()
        .map_or_default(|t| format!(" on {}", util::time_text(t, "%Y-%m-%d %H:%M UTC", true)));
    println!(
        "{what}: ok: {} {}, {} files, signed by {}{when}",
        checked.manifest.id,
        checked.manifest.version,
        checked.files,
        key::words(&checked.key)
    );
    Ok(0)
}

/// `bundle feed FOLDER [FILE.dkv...]`: the update feed of bundles from no
/// catalog (ADR 0390), a small TUF repository in `FOLDER/site`, which is
/// served at the address the bundles' manifests name. Each run adds the
/// files given and signs the feed anew with `--key`'s key or the developer
/// key, which must be the key the files' manifests name, good for `days`
/// days.
fn feed(folder: &str, files: &[String], key: Option<&str>, days: u32) -> Result<i32, Fail> {
    use bundle_feed::{Changes, Feed, Folder, Keys, Term};
    let secret = signing_key(key)?;
    let public = secret.public();
    let folder = Path::new(folder);
    let site = folder.join("site");
    let at_site = |why: String| fail(format!("{}: {why}", site.display()));
    let old = Feed::read(&Folder(&site)).map_err(at_site)?;
    if old.as_ref().is_some_and(|old| !old.is_signed_by(&public)) {
        return Err(fail(format!(
            "{}: this feed is signed by another key: sign with that one, with --key",
            folder.display()
        )));
    }
    let mut named = false;
    let mut changes = Changes::default();
    for path in files {
        let bytes = fs::read(path).map_err(|e| util::failed(path, e))?;
        let at_file = |why: String| fail(format!("{path}: {why}"));
        let checked = signed::check_archive(bytes.as_slice()).map_err(at_file)?;
        if let Some(update) = &checked.manifest.update {
            if update.key.0 != public.encoded() {
                return Err(fail(format!(
                    "{path}: its manifest names another key for its feed, {}, not {}: \
                     sign with that one, with --key",
                    update.key,
                    public.encoded()
                )));
            }
            named = true;
        }
        changes.add.extend(new_in(old.as_ref(), &site, path, bytes).map_err(at_file)?);
    }
    let (now, days, added) = (tuf::time::now(), i64::from(days), changes.add.len());
    let keys = Keys::new(&secret, None).map_err(fail)?;
    // A folder on the publisher's own computer keeps every file it signed.
    let term = Term { now, days, kept: usize::MAX };
    let made = bundle_feed::make(old.as_ref(), changes, &keys, term).map_err(fail)?;
    Folder(&site).take(&made).map_err(fail)?;
    let listed = made.feed.listed().len();
    println!(
        "signed the feed in {}: {listed} file{}, {added} new, good until {}; serve that folder at \
         the address update.feed names, and run bundle feed {} again before then",
        site.display(),
        if listed == 1 { "" } else { "s" },
        tuf::time::format(now + days * 86_400),
        folder.display()
    );
    if !named && !files.is_empty() {
        println!(
            "note: no file's manifest names this feed, in update.feed and update.key: bundled \
             reads a feed only for a version installed that does"
        );
    }
    Ok(0)
}

/// What the feed `old`, whose files are in `site`, is to list for `bytes`,
/// the bundle in the file `path`: nothing for a version it lists already,
/// which stays as it was signed. A version's later build must have other
/// files than the build it follows, whose bytes are in `site` (ADR 0595).
fn new_in(
    old: Option<&bundle_feed::Feed>,
    site: &Path,
    path: &str,
    bytes: Vec<u8>,
) -> Result<Option<bundle_feed::Parcel>, String> {
    use bundle_feed::{Folder, Parcel, Served as _, listing};
    let (target, described) = listing::bundle_target(&bytes, false)?;
    let mut rebuild = None;
    if let Some(old) = old {
        if old.listed().contains_key(&target) {
            return Ok(None);
        }
        let text = |field: &str| described["custom"][field].as_str().unwrap_or_default();
        let (release, _) = manifest::bundle::split_build(text("version"));
        if let Some(before) = listing::newest_build(old.listed(), text("id"), release) {
            let sha256 = listing::sha256_of(&before.target.hashes);
            let file = format!("targets/{}", listing::served_path(before.path, &sha256));
            let signed = Folder(site).read(&file, before.target.length)?;
            if signed.is_some_and(|signed| listing::changed_files(&bytes, &signed) == Ok(vec![])) {
                return Err(format!(
                    "it has the same files as {}, which is signed: nothing to rebuild",
                    before.version
                ));
            }
            rebuild = listing::rebuild_reason(Path::new(path))?;
        }
    }
    Ok(Some(Parcel { bytes, notes: None, rebuild }))
}

/// `bundle unpack FILE.dkv FOLDER`: checks the archive and unpacks it into
/// FOLDER, which it makes, in a process that holds nothing else.
fn unpack(archive: &str, folder: &str) -> Result<i32, Fail> {
    let file = File::open(archive).map_err(|e| util::failed(&archive, e))?;
    if Path::new(folder).exists() {
        return Err(fail(format!("{folder} is there already: unpack into a new folder")));
    }
    let report = confine::unpack(&file, Path::new(folder))
        .map_err(|why| fail(format!("{archive}: {why}")))?;
    println!(
        "{folder}: unpacked {} {}, {} files, signed by {}",
        report.id,
        report.version,
        report.files,
        key::words(&report.key)
    );
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "org.example.app";

    #[test]
    fn a_version_1_manifest_is_upgraded_by_its_number_alone() {
        let text = "{\n  \"manifest_version\": 1,\n  \"id\": \"org.example.app\"\n}\n";
        assert_eq!(
            upgraded_text(text).unwrap(),
            "{\n  \"manifest_version\": 2,\n  \"id\": \"org.example.app\"\n}\n"
        );
        assert_eq!(
            upgraded_text("{\"manifest_version\" :1}").unwrap(),
            "{\"manifest_version\" :2}"
        );
        // Not a lone 1, or the key twice: left to the person.
        for text in [
            "{\"manifest_version\": 10}",
            "{\"manifest_version\": 1.0}",
            "{\"manifest_version\": \"1\"}",
            "{\"manifest_version\": 1, \"manifest_version\": 1}",
        ] {
            assert_eq!(upgraded_text(text), None, "{text}");
        }
        // A vendor's field of a like name is not the version.
        assert_eq!(
            upgraded_text("{\"x-manifest_version\": 1, \"manifest_version\": 1}").unwrap(),
            "{\"x-manifest_version\": 1, \"manifest_version\": 2}"
        );
    }

    #[test]
    fn a_bundle_holding_another_systems_program_is_refused() {
        let folder =
            std::env::temp_dir().join(format!("bundle-linux-check-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("bin")).unwrap();
        let program = folder.join("bin/tool");
        // A script: exec runs its interpreter, so it is no one's program.
        fs::write(&program, "#!/usr/bin/env node\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let text = |runtime: &str| {
            format!(
                "{{\"manifest_version\": 2, \"id\": \"org.example.tool\", \"version\": \"1.0\",
                \"name\": \"Tool\", \"summary\": \"A tool\", \"license\": \"MIT\",
                \"publisher\": {{ \"name\": \"Example\" }},
                \"requires_os\": \"1.0\", \"architectures\": [\"x86_64\"], \"runtime\": \"{runtime}\",
                \"programs\": {{ \"tool\": {{ \"path\": {{ \"x86_64\": \"bin/tool\" }} }} }}}}"
            )
        };
        let linux = bundle::from_json(&text("linux")).unwrap();
        assert_eq!(missing_files(&linux, &folder), Vec::<String>::new());
        fs::write(&program, crate::linux::elf::executable(None)).unwrap();
        assert_eq!(missing_files(&linux, &folder), Vec::<String>::new());
        let dukovo = crate::linux::elf::executable(Some(radix_elf::DUKOVO_LOADER));
        fs::write(&program, dukovo).unwrap();
        assert_eq!(
            missing_files(&linux, &folder),
            ["a Linux bundle holds Linux programs: bin/tool, program tool, is a Dukovo program"]
        );
        let native = bundle::from_json(&text("native")).unwrap();
        assert_eq!(missing_files(&native, &folder), Vec::<String>::new());
        // A native program without Dukovo's note, as one built before it.
        fs::write(&program, crate::linux::elf::executable(None)).unwrap();
        let in_folder = |path: &str| File::open(folder.join(path));
        assert_eq!(
            foreign_programs(&native, in_folder),
            ["bin/tool, program tool, would run as a Linux program: it was built for an \
                 earlier Dukovo, without the note that marks Dukovo's programs; install a newer \
                 build of it"]
        );
        assert_eq!(missing_files(&native, &folder), foreign_programs(&native, in_folder));
        fs::write(&program, "#!/bin/sh\n").unwrap();
        assert_eq!(missing_files(&native, &folder), Vec::<String>::new());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn an_id_that_ends_in_dev_is_made_and_checked_as_none() {
        let made = new("org.example.notes.dev", Some("/none/notes"), None, None, None);
        assert!(made.unwrap_err().message.contains(".dev"));
        let whole = developed::testing::manifest("");
        let ends_in_dev = whole.replace("example.notes", "example.dev");
        for (manifest, status) in [(whole, 0), (ends_in_dev, 1)] {
            let app = developed::testing::App::with("check", &key(1), &manifest);
            assert_eq!(check(app.path()).map_err(|why| why.message), Ok(status), "{manifest}");
        }
    }

    #[test]
    fn an_app_that_runs_from_a_folder_is_listed_with_it() {
        let developed = |there| protocol::DevelopedIn { path: "/users/alex/notes".into(), there };
        let said = |id: &str, there| from_folder(id, &developed(there));
        // On a test machine it may have the ID of its release.
        for id in ["org.example.notes.dev", "org.example.notes"] {
            assert_eq!(said(id, true), " (developing), from /users/alex/notes");
        }
        let gone = said("org.example.notes.dev-package@2", false);
        assert_eq!(gone, " (package), from /users/alex/notes, which is gone");
    }

    #[test]
    fn a_skill_file_that_is_not_the_one_listed_is_missed() {
        let folder =
            std::env::temp_dir().join(format!("bundle-skill-check-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("skills/tool-help")).unwrap();
        fs::create_dir_all(folder.join("bin")).unwrap();
        fs::write(folder.join("bin/tool"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(folder.join("bin/tool"), fs::Permissions::from_mode(0o755)).unwrap();
        let text = "Helps.\n";
        let listed = sums::hex(&sums::sha256(text.as_bytes()));
        let manifest = format!(
            "{{\"manifest_version\": 2, \"id\": \"org.example.tool\", \"version\": \"1.0\",
            \"name\": \"Tool\", \"summary\": \"A tool\", \"license\": \"MIT\",
            \"publisher\": {{ \"name\": \"Example\" }},
            \"requires_os\": \"1.0\", \"architectures\": [\"x86_64\"],
            \"programs\": {{ \"tool\": {{ \"path\": {{ \"x86_64\": \"bin/tool\" }} }} }},
            \"actions\": {{ \"skills\": [ {{ \"name\": \"tool-help\", \"description\": \"Helps.\",
            \"files\": [ {{ \"path\": \"SKILL.md\", \"sha256\": \"{listed}\", \"size\": 7 }} ] }} ] }} }}"
        );
        let manifest = bundle::from_json(&manifest).unwrap();
        let file = folder.join("skills/tool-help/SKILL.md");
        let path = "skills/tool-help/SKILL.md";
        assert_eq!(
            missing_files(&manifest, &folder),
            [format!("the skill file {path} is not there")]
        );
        let other = [format!(
            "the skill file {path} is not the one the manifest lists, by its size and SHA-256"
        )];
        for wrong in ["Helps!\n", "Helps more.\n"] {
            fs::write(&file, wrong).unwrap();
            assert_eq!(missing_files(&manifest, &folder), other, "{wrong}");
        }
        fs::write(&file, text).unwrap();
        assert_eq!(missing_files(&manifest, &folder), Vec::<String>::new());
        let _ = fs::remove_dir_all(&folder);
    }

    fn key(seed: u8) -> SecretKey {
        SecretKey::generate(&[seed; 40]).unwrap()
    }

    #[test]
    fn a_first_link_is_the_whole_file() {
        let (old, new) = (key(1), key(2));
        let text = rollover_file(None, &old, ID, &new.public(), 100).unwrap();
        let links = rollover::read(&text).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!((links[0].from, links[0].to), (old.public(), new.public()));
        assert_eq!(links[0].since, 100);
    }

    #[test]
    fn a_link_that_follows_the_last_is_added_after_one_empty_line() {
        let (a, b, c) = (key(1), key(2), key(3));
        let first = rollover_file(None, &a, ID, &b.public(), 100).unwrap();
        let both = rollover_file(Some(&first), &b, ID, &c.public(), 200).unwrap();
        assert!(both.starts_with(&first));
        assert_eq!(both, format!("{first}\n{}", rollover::link(&b, ID, &c.public(), 200)));
        let links = rollover::read(&both).unwrap();
        assert_eq!(links.iter().map(|l| l.since).collect::<Vec<_>>(), [100, 200]);
    }

    #[test]
    fn a_link_that_does_not_follow_the_last_is_refused() {
        let (a, b, c, d) = (key(1), key(2), key(3), key(4));
        let first = rollover_file(None, &a, ID, &b.public(), 100).unwrap();
        let from_other = rollover_file(Some(&first), &c, ID, &d.public(), 200).unwrap_err();
        assert!(from_other.contains("not to the key you move from"), "{from_other}");
        let other_id = rollover_file(Some(&first), &b, "org.example.other", &c.public(), 200);
        assert!(other_id.unwrap_err().contains("not org.example.other"));
        let early = rollover_file(Some(&first), &b, ID, &c.public(), 100).unwrap_err();
        assert!(early.contains("not earlier"), "{early}");
    }

    #[test]
    fn a_rollover_never_moves_an_id_back() {
        let (a, b) = (key(1), key(2));
        let first = rollover_file(None, &a, ID, &b.public(), 100).unwrap();
        let back = rollover_file(Some(&first), &b, ID, &a.public(), 200).unwrap_err();
        assert!(back.contains("never moves back"), "{back}");
        assert!(rollover_file(None, &a, ID, &a.public(), 100).is_err());
    }

    #[test]
    fn a_file_that_is_no_rollover_is_refused() {
        let (a, b) = (key(1), key(2));
        for text in ["", "\n", "not a link\n"] {
            assert!(rollover_file(Some(text), &a, ID, &b.public(), 100).is_err(), "{text:?}");
        }
        let first = rollover_file(None, &a, ID, &b.public(), 100).unwrap();
        let cut = first.trim_end_matches('\n');
        assert!(rollover_file(Some(cut), &b, ID, &key(3).public(), 200).is_err());
    }

    #[test]
    fn a_chain_holds_at_most_the_links_a_bundle_may_carry() {
        let keys: Vec<SecretKey> = (1..=10).map(key).collect();
        let mut text = None;
        for (at, pair) in keys.windows(2).take(rollover::LINKS_MAX).enumerate() {
            let since = i64::try_from(at).unwrap() + 100;
            text = Some(
                rollover_file(text.as_deref(), &pair[0], ID, &pair[1].public(), since).unwrap(),
            );
        }
        let last = &keys[rollover::LINKS_MAX];
        let more = rollover_file(text.as_deref(), last, ID, &keys[9].public(), 500).unwrap_err();
        assert!(more.contains("more than"), "{more}");
    }
}
