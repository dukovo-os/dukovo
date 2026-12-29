// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Crate identities that depend neither on where a build is nor on the
//! machine it runs on (ADRs 0535 and 1241).
//!
//! Cargo names each crate it builds to rustc with `-C metadata`, a hash
//! of the crate's package, features, profile and dependencies. rustc mixes
//! it into the crate's own hash and into every symbol of the crate. For a
//! path dependency outside the workspace that uses it, such as kernel/abi
//! in the user programs' workspace, tools/ridlc in the kernel's or the
//! SDK's DukUI in an app's, Cargo hashes the dependency's absolute path,
//! and for every crate the name of the machine's own target. Two folders,
//! or two operating systems, then name the same crate differently, and
//! every crate that depends on it differs too, as its symbols name it.
//!
//! `ob` and `dukovo` have Cargo run rustc through themselves
//! (`RUSTC_WRAPPER`), and [`run`] gives rustc another `-C metadata`: a hash
//! of what the compilation is. That is:
//!
//! - rustc's arguments, with each directory of the build's [`Maps`]
//!   written as its name;
//! - the package's name, version and folder;
//! - for each crate given with `--extern`, that crate's own hash, which
//!   is kept beside the crate's output as `.repro<extra-filename>`. A
//!   macro's crate is a program of the machine that builds, made of what
//!   that machine needs, so the hash kept for it is of its name, version
//!   and features alone.
//!
//! What only says where things are is left out: where the outputs go,
//! where to look for libraries, and the maps of paths to names. Cargo
//! names those folders by its own hashes. The file names Cargo chose
//! (`-C extra-filename`) stay, so Cargo finds what it built where it
//! expects it.
//!
//! Cargo knows nothing of this identity, so it would keep the crates that
//! an earlier format of it named, and a build in a folder that was built in
//! before would differ from one in an empty folder. The format is therefore
//! part of what Cargo is told the compiler is ([`version`]), and Cargo
//! builds everything again when that changes.
//!
//! rustc is also told to write a build script's output folder, `OUT_DIR`,
//! under a name of its own. Code that includes what a build script
//! generated names that folder in its panics and debug information, and
//! Cargo's hash in the folder's path differs between checkouts as the
//! crate's did. On Windows it is told as well to write each source file
//! with `/` between its folders, as every other system does.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Output, Stdio};

use sha2::{Digest, Sha256};

/// What the identity's format is called. A change to what goes into an
/// identity changes this, and with it every hash.
pub const FORMAT: &str = "dukovo rustc identity 4";

/// The name a build script's output folder is written under, followed
/// by the package's name.
pub const OUT_DIR_NAME: &str = "/dukovo-out";

/// The directories a build reads that are not the same on another machine,
/// each with the name it is written down under, the longest path first, so
/// that a folder inside another is written as its own name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Maps(Vec<(String, String)>);

impl Maps {
    /// The maps `named` lists.
    pub fn new(named: impl IntoIterator<Item = (String, String)>) -> Maps {
        let mut maps: Vec<(String, String)> =
            named.into_iter().filter(|(from, _)| !from.is_empty()).collect();
        maps.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        Maps(maps)
    }

    /// These maps and those `named` lists.
    #[must_use]
    pub fn and(self, named: impl IntoIterator<Item = (String, String)>) -> Maps {
        Maps::new(self.0.into_iter().chain(named))
    }

    /// The maps as text for a variable of the environment, a
    /// `<path>\t<name>` line each.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut text = String::new();
        for (from, to) in &self.0 {
            let _ = writeln!(text, "{from}\t{to}");
        }
        text
    }

    /// The maps [`Maps::encode`] wrote.
    #[must_use]
    pub fn decode(text: &str) -> Maps {
        let lines = text.lines().filter_map(|line| line.split_once('\t'));
        Maps::new(lines.map(|(from, to)| (from.to_string(), to.to_string())))
    }

    /// The flags that have a compiler write the names, one for each
    /// directory, by its option `option`, such as rustc's
    /// `--remap-path-prefix`: the last that matches a path counts, so the
    /// longest comes last.
    #[must_use]
    pub fn flags(&self, option: &str) -> Vec<String> {
        let flag = |(from, to): &(String, String)| format!("{option}={from}={to}");
        self.0.iter().rev().map(flag).collect()
    }

    /// Whether `folder` is one of the directories, or in one.
    #[must_use]
    pub fn has(&self, folder: &str) -> bool {
        self.0.iter().any(|(from, _)| Path::new(folder).starts_with(from))
    }

    /// `text` with every directory written as its name, in one pass, so
    /// that a name is never read again as a path.
    pub(crate) fn normalize(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        'text: while let Some(c) = rest.chars().next() {
            for (from, to) in &self.0 {
                if let Some(after) = rest.strip_prefix(from.as_str()) {
                    out.push_str(to);
                    rest = after;
                    continue 'text;
                }
            }
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
        if cfg!(windows) { out.replace('\\', "/") } else { out }
    }
}

/// Runs `argv`, a compiler and its arguments as Cargo gives them to its
/// `RUSTC_WRAPPER`, with a `-C metadata` that `maps` keep free of paths:
/// through `next`, the wrapper Cargo would have run otherwise, if there is
/// one. What is compiled for the target `named` is given `maps` as flags
/// too, with which it writes the names; none when Cargo's flags hold them.
/// `me` begins its messages. None when `argv` runs no compiler.
#[must_use]
pub fn run(
    me: &str,
    argv: &[String],
    maps: &Maps,
    named: Option<&str>,
    next: Option<OsString>,
) -> Option<ExitCode> {
    let (compiler, args) = argv.split_first()?;
    if !is_compiler(compiler) {
        return None;
    }
    let mut args = args.to_vec();
    let asks_version = args.last().is_some_and(|last| last == "-vV");
    let sources = |args: &[String]| sources_of(compiler, args);
    if let Err(err) = rewrite(&mut args, maps, named, &|key| std::env::var(key).ok(), &sources) {
        eprintln!("{me}: rustc wrapper: {err}");
        return Some(ExitCode::FAILURE);
    }
    let mut cmd = match next {
        Some(next) => {
            let mut cmd = Command::new(next);
            cmd.arg(compiler);
            cmd
        }
        None => Command::new(compiler),
    };
    cmd.args(&args);
    let ended = if asks_version {
        version(&mut cmd).and_then(|(code, said)| {
            std::io::stdout().write_all(&said)?;
            Ok(code)
        })
    } else {
        become_command(&mut cmd)
    };
    match ended {
        Ok(code) => Some(code),
        Err(err) => {
            eprintln!("{me}: rustc wrapper: cannot run {compiler}: {err}");
            Some(ExitCode::from(127))
        }
    }
}

/// How `cmd` ends, a compiler that Cargo asks what it is (`-vV`), and what
/// it says, with [`FORMAT`] on a line of its own.
fn version(cmd: &mut Command) -> std::io::Result<(ExitCode, Vec<u8>)> {
    let Output { status, mut stdout, .. } = cmd.stderr(Stdio::inherit()).output()?;
    stdout.extend_from_slice(format!("identity: {FORMAT}\n").as_bytes());
    Ok((exit_code(status), stdout))
}

/// `status` as this program's own.
fn exit_code(status: ExitStatus) -> ExitCode {
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    code.map_or(ExitCode::FAILURE, ExitCode::from)
}

/// Runs `cmd` in this program's place, which gives back only why it could
/// not.
#[cfg(unix)]
fn become_command(cmd: &mut Command) -> std::io::Result<ExitCode> {
    use std::os::unix::process::CommandExt;
    Err(cmd.exec())
}

/// Runs `cmd` and gives how it ended, where no program can take another's
/// place.
#[cfg(not(unix))]
fn become_command(cmd: &mut Command) -> std::io::Result<ExitCode> {
    cmd.status().map(exit_code)
}

/// Whether `path` is what Cargo runs as rustc: rustc itself, or Clippy's
/// driver, which Cargo puts in front of it for a workspace's crates.
fn is_compiler(path: &str) -> bool {
    let name = Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or_default();
    name.starts_with("rustc") || name.starts_with("clippy-driver")
}

/// Gives `args`, rustc's arguments, the `-C metadata` of what they
/// compile, keeps it beside the crate's output for the crates that depend
/// on it, and names a build script's output folder and, for the target
/// `named`, the folders of `maps`. Arguments that do not compile a crate of
/// Cargo's, such as `-vV`, stay as they are. `sources` is [`sources_of`] for
/// the compiler.
fn rewrite(
    args: &mut Vec<String>,
    maps: &Maps,
    named: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
    sources: &dyn Fn(&[String]) -> Vec<PathBuf>,
) -> Result<(), String> {
    let given = args.clone();
    let file = expand_argument_files(args)?;
    let metadata = codegen_values(args, "metadata");
    if metadata.is_empty() {
        *args = given;
        return Ok(());
    }
    let given_hash = args[metadata[0].0][metadata[0].1..].to_string();
    let hash = hash(&identity(args, maps, env));
    for (at, start) in metadata {
        args[at].replace_range(start.., &hash);
    }
    let extra = codegen_values(args, "extra-filename")
        .first()
        .map(|&(at, start)| args[at][start..].to_string());
    if let Some(out_dir) = flag_value(args, "--out-dir") {
        // A library that is a static or C library too has no hash in its
        // file names: Cargo gives it no extra-filename.
        let kept = match (extra, flag_value(args, "--crate-name")) {
            (Some(extra), _) => Some(format!(".repro{extra}")),
            (None, Some(name)) => Some(format!(".repro.lib{name}")),
            (None, None) => None,
        };
        if let Some(kept) = kept {
            let hash = macro_identity(args, env).map_or(hash, |identity| self::hash(&identity));
            keep(Path::new(&out_dir), &kept, &hash)?;
        }
    }
    if named.is_some() && flag_value(args, "--target").as_deref() == named {
        args.extend(maps.flags("--remap-path-prefix"));
    }
    // It is in one of them, and the last map that matches counts.
    let out_dir = env("OUT_DIR").map(|folder| {
        let package = env("CARGO_PKG_NAME").unwrap_or_default();
        (folder, format!("{OUT_DIR_NAME}/{package}"))
    });
    if let Some((folder, name)) = &out_dir {
        args.push(format!("--remap-path-prefix={folder}={name}"));
    }
    if cfg!(windows) {
        args.extend(slashed_sources(args, &maps.clone().and(out_dir), sources));
    }
    match (file, flag_value(args, "--out-dir")) {
        (Some(file), _) => write_argument_file(args, &file),
        (None, Some(out_dir)) if cfg!(windows) && too_long(args) => {
            write_argument_file(args, &Path::new(&out_dir).join(format!(".arguments-{given_hash}")))
        }
        _ => Ok(()),
    }
}

/// What the crate `args` compile is to the crates that use it, if it is a
/// macro's: its name, version and features. The rest of its arguments and
/// what it depends on belong to the machine that builds, and the code its
/// macros write is in the crates that use them.
fn macro_identity(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if flag_value(args, "--crate-type").as_deref() != Some("proc-macro") {
        return None;
    }
    let mut parts = vec![format!("{FORMAT}: a macro's crate")];
    for key in ["CARGO_PKG_NAME", "CARGO_PKG_VERSION"] {
        parts.push(env(key).unwrap_or_default());
    }
    for pair in args.windows(2).filter(|pair| pair[0] == "--cfg") {
        parts.push(pair[1].clone());
    }
    Some(parts.join("\n"))
}

/// The most bytes of arguments a command is given on Windows, whose own
/// limit is 32,767 characters with the program's name and the quotes.
const ARGUMENTS_MAX: usize = 30_000;

/// Whether `args` are too long for a command on Windows.
fn too_long(args: &[String]) -> bool {
    args.iter().map(|arg| arg.len() + 3).sum::<usize>() > ARGUMENTS_MAX
}

/// The flags that have rustc write the source files of the crate `args`
/// compile with `/` between their folders and the directories of `maps` as
/// their names. A map of a folder leaves the rest of a path as Windows
/// writes it, and the path is in every panic's text, so each file has a
/// map of its own. The files are those in the folder of the crate's first,
/// and where one may lead to another by a path of its own, those that
/// `sources` gives, by such paths as `src\rs\..\api.rs`.
fn slashed_sources(
    args: &[String],
    maps: &Maps,
    sources: &dyn Fn(&[String]) -> Vec<PathBuf>,
) -> Vec<String> {
    let Some(first) = args.iter().find(|arg| {
        !arg.starts_with('-') && Path::new(arg).extension().is_some_and(|name| name == "rs")
    }) else {
        return Vec::new();
    };
    let Some(folder) = Path::new(first).parent() else { return Vec::new() };
    let mut files = vec![PathBuf::from(first)];
    source_files(folder, &mut files);
    files.sort();
    files.dedup();
    if files.iter().any(|file| std::fs::read_to_string(file).is_ok_and(|text| leads_on(&text))) {
        // After the others: rustc takes `src\.\x.rs` for `src\x.rs` too, and
        // the last map that matches counts.
        let known = |file: &PathBuf| files.iter().any(|one| one.as_os_str() == file.as_os_str());
        let more: Vec<_> = sources(args).into_iter().filter(|file| !known(file)).collect();
        files.extend(more);
    }
    let write = |file: &PathBuf| {
        let from = file.display().to_string();
        let to = maps.normalize(&from).replace('\\', "/");
        (from != to).then(|| format!("--remap-path-prefix={from}={to}"))
    };
    files.iter().filter_map(write).collect()
}

/// Whether `text`, a source file, may name another by a path: with
/// `include!`, which a build script's output is read by, or `#[path]`.
fn leads_on(text: &str) -> bool {
    text.contains("include!") || text.contains("path = \"")
}

/// The source files of the crate that `args` compile, each by the path that
/// `compiler` has for it. It is asked for their list alone, for which it
/// reads the crate and compiles nothing. None when it cannot: the
/// compilation then says why.
fn sources_of(compiler: &str, args: &[String]) -> Vec<PathBuf> {
    let Some(folder) = flag_value(args, "--out-dir") else { return Vec::new() };
    let list = Path::new(&folder).join(format!(".sources-{}", std::process::id()));
    let mut asked = vec![format!("--emit=dep-info={}", list.display())];
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let value = match arg.as_str() {
            "-C" | "--codegen" | "--emit" | "--remap-path-prefix" => rest.next(),
            _ => None,
        };
        let option = value.unwrap_or(arg);
        let left_out = option.contains("incremental=")
            || ["--emit", "--remap-path-prefix"].iter().any(|flag| arg.starts_with(flag));
        if !left_out {
            asked.push(arg.clone());
            asked.extend(value.cloned());
        }
    }
    let read = write_argument_file(&mut asked, &list).is_ok()
        && Command::new(compiler)
            .args(&asked)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
    let text = std::fs::read_to_string(&list).ok().filter(|_| read).unwrap_or_default();
    for file in asked.iter().filter_map(|arg| arg.strip_prefix('@')).map(Path::new).chain([&*list])
    {
        let _ = std::fs::remove_file(file);
    }
    // Each file has a rule of its own too, with nothing it is made of.
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.strip_suffix(':'))
        .map(|file| file.replace("\\ ", " ").into())
        .collect()
}

/// Adds the Rust files in `folder` and the folders in it to `files`. One
/// that cannot be read adds nothing: rustc says so, if it needs it.
fn source_files(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            source_files(&path, files);
        } else if path.extension().is_some_and(|name| name == "rs") {
            files.push(path);
        }
    }
}

/// Puts the arguments of each `@file` among `args` in its place, one a
/// line as rustc reads them: the first such file, if there was one.
/// Cargo writes one when a command line is too long to run.
fn expand_argument_files(args: &mut Vec<String>) -> Result<Option<PathBuf>, String> {
    let mut first = None;
    let mut expanded = Vec::with_capacity(args.len());
    for arg in args.drain(..) {
        match arg.strip_prefix('@').filter(|path| !path.starts_with("shell:")) {
            Some(path) => {
                let text = std::fs::read_to_string(path)
                    .map_err(|err| format!("reading the argument file {path}: {err}"))?;
                expanded.extend(text.lines().map(String::from));
                first.get_or_insert_with(|| PathBuf::from(path));
            }
            None => expanded.push(arg),
        }
    }
    *args = expanded;
    Ok(first)
}

/// Writes `args` to a new argument file beside `file`, and leaves it
/// alone in `args`, as Cargo gave its file.
fn write_argument_file(args: &mut Vec<String>, file: &Path) -> Result<(), String> {
    let mut name = file.as_os_str().to_owned();
    name.push(".ob");
    let ours = PathBuf::from(name);
    let mut text = String::new();
    for arg in args.iter() {
        let _ = writeln!(text, "{arg}");
    }
    std::fs::write(&ours, text)
        .map_err(|err| format!("writing the argument file {}: {err}", ours.display()))?;
    *args = vec![format!("@{}", ours.display())];
    Ok(())
}

/// Where each `-C <name>=` is among `args`: the argument that holds
/// `<name>=` and where its value starts in it, whether rustc was given
/// `-C <name>=value`, `-C<name>=value` or `--codegen=<name>=value`.
fn codegen_values(args: &[String], name: &str) -> Vec<(usize, usize)> {
    let key = format!("{name}=");
    let mut found = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-C" || arg == "--codegen" {
            if args.get(i + 1).is_some_and(|next| next.starts_with(&key)) {
                found.push((i + 1, key.len()));
            }
            i += 2;
            continue;
        }
        let option = arg.strip_prefix("--codegen=").or_else(|| arg.strip_prefix("-C"));
        if let Some(option) = option.filter(|option| option.starts_with(&key)) {
            found.push((i, arg.len() - option.len() + key.len()));
        }
        i += 1;
    }
    found
}

/// The value of `flag` among `args`, given as `flag value` or
/// `flag=value`.
fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let joined = format!("{flag}=");
    args.iter().enumerate().find_map(|(i, arg)| {
        if arg == flag {
            args.get(i + 1).cloned()
        } else {
            arg.strip_prefix(&joined).map(String::from)
        }
    })
}

/// What a compilation is, as text: the format, the package, and rustc's
/// arguments with paths written as names, each crate it is given by its
/// identity, and what only says where things are left out.
fn identity(args: &[String], maps: &Maps, env: &dyn Fn(&str) -> Option<String>) -> String {
    let mut parts = vec![FORMAT.to_string()];
    for key in ["CARGO_PKG_NAME", "CARGO_PKG_VERSION", "CARGO_MANIFEST_DIR"] {
        parts.push(format!("{key}={}", maps.normalize(&env(key).unwrap_or_default())));
    }
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let next = args.get(i + 1).map(String::as_str);
        // Flags whose value is the next argument.
        let (flag, value, taken) = match arg {
            "-C"
            | "--codegen"
            | "--extern"
            | "-L"
            | "--out-dir"
            | "-o"
            | "--remap-path-prefix"
            | "--color"
            | "--error-format"
            | "--json"
            | "--diagnostic-width" => (arg, next.unwrap_or_default(), 2),
            _ => match arg.split_once('=') {
                Some((
                    flag @ ("--codegen"
                    | "--extern"
                    | "--out-dir"
                    | "--remap-path-prefix"
                    | "--color"
                    | "--error-format"
                    | "--json"
                    | "--diagnostic-width"),
                    value,
                )) => (flag, value, 1),
                _ if arg.starts_with("-C") && arg.len() > 2 => ("-C", &arg[2..], 1),
                _ if arg.starts_with("-L") && arg.len() > 2 => ("-L", &arg[2..], 1),
                _ => ("", arg, 1),
            },
        };
        i += taken;
        match flag {
            // Where the outputs go and where libraries are looked for:
            // folders Cargo names by its own hashes.
            "-L" | "--out-dir" | "-o" | "--remap-path-prefix" => {}
            // How messages are shown, which Cargo chooses by whether its
            // output is a terminal and how wide it is: they change no
            // output file, and a build in a terminal is CI's build.
            "--color" | "--error-format" | "--json" | "--diagnostic-width" => {}
            "-C" | "--codegen" => {
                let skipped = ["metadata=", "extra-filename=", "incremental="];
                if !skipped.iter().any(|option| value.starts_with(option)) {
                    parts.push(format!("-C {}", maps.normalize(value)));
                }
            }
            "--extern" => parts.push(match value.split_once('=') {
                Some((name, path)) => format!("--extern {name}={}", dependency(path, maps)),
                None => format!("--extern {value}"),
            }),
            _ => parts.push(maps.normalize(value)),
        }
    }
    parts.join("\n")
}

/// The identity of the crate at `path`, an `--extern`'s file: the hash
/// the wrapper kept beside it when it compiled it, or else its path with
/// the directories written as names.
fn dependency(path: &str, maps: &Maps) -> String {
    kept_beside(Path::new(path))
        .and_then(|kept| std::fs::read_to_string(kept).ok())
        .map(|hash| hash.trim().to_string())
        .filter(|hash| !hash.is_empty())
        .unwrap_or_else(|| maps.normalize(path))
}

/// Where the hash of the crate in `file` is kept: `.repro-<hash>` beside
/// it, `<hash>` being what Cargo put at the end of its name
/// (`libname-<hash>.rlib`), or `.repro.libname` for a name with no hash
/// (`libname.rlib`).
fn kept_beside(file: &Path) -> Option<PathBuf> {
    let stem = file.file_stem()?.to_str()?;
    let hash = stem.rsplit_once('-').map(|(_, hash)| hash);
    match hash.filter(|hash| !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit())) {
        Some(hash) => Some(file.with_file_name(format!(".repro-{hash}"))),
        None if stem.starts_with("lib") && !stem.contains('-') => {
            Some(file.with_file_name(format!(".repro.{stem}")))
        }
        None => None,
    }
}

/// Keeps `hash` in `out_dir` as `kept`, the name [`kept_beside`] gives
/// for the crate's files, for the crates that depend on it, whole or not
/// at all.
fn keep(out_dir: &Path, kept: &str, hash: &str) -> Result<(), String> {
    let path = out_dir.join(kept);
    let partial = out_dir.join(format!("{kept}.{}", std::process::id()));
    std::fs::create_dir_all(out_dir)
        .and_then(|()| std::fs::write(&partial, hash))
        .and_then(|()| std::fs::rename(&partial, &path))
        .map_err(|err| format!("keeping the crate's hash in {}: {err}", path.display()))
}

/// The first 16 hexadecimal digits of the SHA-256 of `text`, as long as
/// Cargo's own.
fn hash(text: &str) -> String {
    let mut hex = String::with_capacity(16);
    for byte in &Sha256::digest(text.as_bytes())[..8] {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// A checkout at `root` with Cargo's home at `home`, as the wrapper's
    /// maps have them.
    fn maps(root: &str, home: &str) -> Maps {
        Maps::decode(&format!("{root}\t/dukovo\n{root}/target\t/dukovo-target\n{home}\t/cargo\n"))
    }

    #[test]
    fn what_the_compiler_says_it_is_names_the_format() {
        let compiler = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        let mut asked = Command::new(compiler);
        asked.arg("-vV");
        let plain = String::from_utf8(asked.output().unwrap().stdout).unwrap();
        assert!(plain.contains("\nhost: "), "{plain}");
        let (_, said) = version(&mut asked).unwrap();
        assert_eq!(String::from_utf8(said).unwrap(), format!("{plain}identity: {FORMAT}\n"));
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    /// rustc's arguments for crate `name` of the checkout at `root`, as
    /// Cargo gives them, Cargo's hash being `cargo_hash` and the
    /// dependency `dep` at `dep_file`.
    fn compile(root: &str, cargo_hash: &str, dep_file: &str, feature: &str) -> Vec<String> {
        let out = format!("{root}/target/release/build/app/{cargo_hash}/out");
        vec![
            "--crate-name".into(),
            "app".into(),
            "--edition=2024".into(),
            format!("{root}/kernel/abi/src/lib.rs"),
            "--crate-type".into(),
            "lib".into(),
            "--cfg".into(),
            format!("feature=\"{feature}\""),
            "-C".into(),
            format!("metadata={cargo_hash}"),
            "-C".into(),
            format!("extra-filename=-{cargo_hash}"),
            "--out-dir".into(),
            out.clone(),
            "-L".into(),
            format!("dependency={out}"),
            "--extern".into(),
            format!("dep={dep_file}"),
            format!("--remap-path-prefix={root}=/dukovo"),
            "-Copt-level=3".into(),
        ]
    }

    fn env(root: &str) -> impl Fn(&str) -> Option<String> {
        let vars: HashMap<&str, String> = HashMap::from([
            ("CARGO_PKG_NAME", "radix-abi".to_string()),
            ("CARGO_PKG_VERSION", "0.15.0".to_string()),
            ("CARGO_MANIFEST_DIR", format!("{root}/kernel/abi")),
        ]);
        move |key| vars.get(key).cloned()
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ob-rustc-wrapper-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn metadata(args: &[String]) -> String {
        let (at, start) = codegen_values(args, "metadata")[0];
        args[at][start..].to_string()
    }

    #[test]
    fn a_crate_has_one_identity_wherever_the_checkout_is() {
        let base = temp("wherever");
        let (a, b) = (base.join("a/dukovo"), base.join("second-place"));
        let (a, b) = (a.to_str().unwrap(), b.to_str().unwrap());
        let mut first = compile(a, "1111222233334444", "/nowhere/libdep-aaaa.rlib", "std");
        let mut second = compile(b, "5555666677778888", "/nowhere/libdep-bbbb.rlib", "std");
        // The dependency was built by the wrapper in each, and kept the
        // same identity.
        for (root, args) in [(a, &mut first), (b, &mut second)] {
            let deps = PathBuf::from(root).join("deps");
            std::fs::create_dir_all(&deps).unwrap();
            let hash = if root == a { "aaaa" } else { "bbbb" };
            std::fs::write(deps.join(format!(".repro-{hash}")), "0123456789abcdef").unwrap();
            let file = deps.join(format!("libdep-{hash}.rlib"));
            let at = args.iter().position(|arg| arg.starts_with("dep=")).unwrap();
            args[at] = format!("dep={}", file.display());
        }
        rewrite(&mut first, &maps(a, "/home/runner/.cargo"), None, &env(a), &|_| Vec::new())
            .unwrap();
        rewrite(&mut second, &maps(b, "/home/builder/.cargo"), None, &env(b), &|_| Vec::new())
            .unwrap();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(metadata(&first), metadata(&second));
        assert_ne!(metadata(&first), "1111222233334444");
        // Cargo still finds what it built under the names it chose.
        assert!(first.contains(&"extra-filename=-1111222233334444".to_string()));
        assert!(second.contains(&"extra-filename=-5555666677778888".to_string()));
    }

    #[test]
    fn what_a_crate_is_built_with_changes_its_identity() {
        let base = temp("identity");
        let root = base.join("dukovo").display().to_string();
        let maps = maps(&root, "/home/x/.cargo");
        let identity_of = |feature: &str, dep: &str| {
            let mut args = compile(&root, "1111222233334444", dep, feature);
            rewrite(&mut args, &maps, None, &env(&root), &|_| Vec::new()).unwrap();
            metadata(&args)
        };
        let plain = identity_of("std", "/nowhere/libdep-aaaa.rlib");
        let other_feature = identity_of("alloc", "/nowhere/libdep-aaaa.rlib");
        let other_dep = identity_of("std", "/nowhere/libother-aaaa.rlib");
        let again = identity_of("std", "/nowhere/libdep-aaaa.rlib");
        let _ = std::fs::remove_dir_all(&base);
        assert_ne!(plain, other_feature);
        assert_ne!(plain, other_dep);
        assert_eq!(plain, again);
    }

    /// Cargo adds these when its output is a terminal, with the
    /// terminal's width, and leaves them out in CI.
    #[test]
    fn a_crate_built_in_a_terminal_has_the_identity_it_has_in_ci() {
        let base = temp("terminal");
        let root = base.join("dukovo").display().to_string();
        let maps = maps(&root, "/home/x/.cargo");
        let identity_with = |extra: &[&str]| {
            let mut args = compile(&root, "1111222233334444", "/nowhere/libdep-aaaa.rlib", "std");
            args.extend(strings(extra));
            rewrite(&mut args, &maps, None, &env(&root), &|_| Vec::new()).unwrap();
            metadata(&args)
        };
        let ci = identity_with(&["--error-format=json", "--json=artifacts,future-incompat"]);
        let terminals = [
            identity_with(&[
                "--error-format=json",
                "--json=diagnostic-rendered-ansi,artifacts,future-incompat",
                "--diagnostic-width=200",
            ]),
            identity_with(&["--diagnostic-width=137", "--color=always"]),
            identity_with(&[
                "--diagnostic-width",
                "80",
                "--color",
                "always",
                "--json",
                "artifacts",
            ]),
            identity_with(&["--error-format", "human"]),
        ];
        let other = identity_with(&["--cfg", "feature=\"alloc\""]);
        let _ = std::fs::remove_dir_all(&base);
        for terminal in terminals {
            assert_eq!(terminal, ci);
        }
        assert_ne!(other, ci);
    }

    #[test]
    fn the_hash_is_kept_beside_the_output_for_the_crates_that_depend_on_it() {
        let dir = temp("kept");
        let out = dir.join("out");
        let mut args = strings(&["--crate-name", "dep", "src/lib.rs", "-C", "metadata=ffff"]);
        args.extend(strings(&["-C", "extra-filename=-0a0b0c0d0e0f1011", "--out-dir"]));
        args.push(out.display().to_string());
        rewrite(&mut args, &Maps::default(), None, &|_| None, &|_| Vec::new()).unwrap();
        let rlib = out.join("libdep-0a0b0c0d0e0f1011.rlib");
        let kept = std::fs::read_to_string(kept_beside(&rlib).unwrap()).unwrap();
        let read = dependency(rlib.to_str().unwrap(), &Maps::default());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(kept, metadata(&args));
        assert_eq!(read, metadata(&args));
    }

    #[test]
    fn the_hash_of_a_library_whose_files_have_no_hash_is_kept_by_its_name() {
        // A library that is a static library too: `libdep.rlib`,
        // `libdep.a`, with no extra-filename from Cargo.
        let dir = temp("kept-unhashed");
        let out = dir.join("out");
        let mut args = strings(&["--crate-name", "dep", "src/lib.rs", "-C", "metadata=ffff"]);
        args.extend(strings(&["--crate-type", "staticlib", "--crate-type", "rlib", "--out-dir"]));
        args.push(out.display().to_string());
        rewrite(&mut args, &Maps::default(), None, &|_| None, &|_| Vec::new()).unwrap();
        let rlib = out.join("libdep.rlib");
        let read = dependency(rlib.to_str().unwrap(), &Maps::default());
        let elsewhere = dependency("/elsewhere/libdep.rlib", &Maps::default());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(kept_beside(&rlib), Some(out.join(".repro.libdep")));
        assert_eq!(read, metadata(&args));
        assert_eq!(elsewhere, "/elsewhere/libdep.rlib");
    }

    #[test]
    fn a_command_that_builds_no_crate_of_cargos_is_left_alone() {
        for list in [&["-vV"][..], &["-", "--crate-name", "___", "--print=file-names"]] {
            let mut args = strings(list);
            rewrite(&mut args, &Maps::default(), None, &|_| Some("/somewhere".into()), &|_| {
                Vec::new()
            })
            .unwrap();
            assert_eq!(args, strings(list));
        }
    }

    #[test]
    fn each_way_of_giving_a_codegen_option_is_found() {
        let args = strings(&[
            "-C",
            "metadata=aa",
            "-Cmetadata=bb",
            "--codegen=metadata=cc",
            "-Copt-level=3",
        ]);
        let found: Vec<&str> = codegen_values(&args, "metadata")
            .iter()
            .map(|&(at, start)| &args[at][start..])
            .collect();
        assert_eq!(found, ["aa", "bb", "cc"]);
    }

    #[test]
    fn a_build_scripts_output_folder_is_written_under_a_name() {
        let mut args = strings(&["--crate-name", "abi", "-C", "metadata=aa"]);
        let env = |key: &str| match key {
            "OUT_DIR" => Some("/w/target/build/radix-abi/0123/out".to_string()),
            "CARGO_PKG_NAME" => Some("radix-abi".to_string()),
            _ => None,
        };
        rewrite(&mut args, &Maps::default(), None, &env, &|_| Vec::new()).unwrap();
        assert_eq!(
            args.last().unwrap(),
            "--remap-path-prefix=/w/target/build/radix-abi/0123/out=/dukovo-out/radix-abi"
        );
    }

    #[test]
    fn the_folders_are_named_for_the_target_alone_and_before_the_one_inside_them() {
        let maps = Maps::decode("/w\t/app\n/w/target\t/app-target\n");
        let env = |key: &str| (key == "OUT_DIR").then(|| "/w/target/build/x/out".to_string());
        let compile = |more: &[&str]| {
            let mut args = strings(&["--crate-name", "x", "-C", "metadata=aa"]);
            args.extend(strings(more));
            let before = args.len();
            rewrite(&mut args, &maps, Some("the-target"), &env, &|_| Vec::new()).unwrap();
            args.split_off(before)
        };
        let out_dir = "--remap-path-prefix=/w/target/build/x/out=/dukovo-out/";
        let folders = ["--remap-path-prefix=/w=/app", "--remap-path-prefix=/w/target=/app-target"];
        let all = [folders[0], folders[1], out_dir];
        assert_eq!(compile(&["--target", "the-target"]), all);
        // A build script or a macro, which this computer runs.
        assert_eq!(compile(&[]), [out_dir]);
        assert_eq!(compile(&["--target", "another"]), [out_dir]);
    }

    #[test]
    fn a_folder_inside_another_is_written_as_its_own_name_and_names_are_not_read_again() {
        let maps = Maps::decode("/d\t/dukovo\n/d/target\t/dukovo-target\n");
        assert_eq!(maps.normalize("/d/target/x /d/src"), "/dukovo-target/x /dukovo/src");
        // "/dukovo" holds "/d", which must not be read as the checkout.
        assert_eq!(maps.normalize("/d/a"), "/dukovo/a");
        assert_eq!(Maps::decode(&maps.encode()), maps);
    }

    #[test]
    fn an_argument_file_is_read_and_written_anew() {
        let dir = temp("argfile");
        let file = dir.join("args");
        std::fs::write(&file, "--crate-name\nx\n-C\nmetadata=aa\n").unwrap();
        let mut args = vec![format!("@{}", file.display())];
        rewrite(&mut args, &Maps::default(), None, &|_| None, &|_| Vec::new()).unwrap();
        let ours = args[0].strip_prefix('@').unwrap().to_string();
        let text = std::fs::read_to_string(&ours).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ours.ends_with("args.ob"));
        assert!(text.starts_with("--crate-name\nx\n-C\nmetadata="));
        assert!(!text.contains("metadata=aa\n"));
    }

    #[test]
    fn only_a_compiler_is_run() {
        assert!(is_compiler("rustc.exe"));
        assert!(is_compiler("/root/.rustup/toolchains/nightly/bin/rustc"));
        assert!(is_compiler("/root/.rustup/toolchains/nightly/bin/clippy-driver"));
        assert!(!is_compiler("build"));
        assert!(!is_compiler("corpus-run"));
    }

    /// A macro's crate is built for the machine that builds, so what it is
    /// to an app's crates must not say which that is.
    #[test]
    fn a_macros_crate_is_the_same_to_its_users_on_every_machine() {
        let dir = temp("macro");
        let kept = |machine: &[&str], feature: &str| {
            let mut args = strings(&["--crate-name", "macros", "--crate-type", "proc-macro"]);
            args.extend(strings(&["--cfg", feature, "-Cmetadata=aa", "-Cextra-filename=-bb"]));
            args.push(format!("--out-dir={}", dir.display()));
            args.extend(strings(machine));
            let env = |key: &str| (key != "OUT_DIR").then(|| "1".to_string());
            rewrite(&mut args, &Maps::default(), None, &env, &|_| Vec::new()).unwrap();
            let own = codegen_values(&args, "metadata")[0];
            let own = args[own.0][own.1..].to_string();
            (own, std::fs::read_to_string(dir.join(".repro-bb")).unwrap())
        };
        let linux = kept(&[], "feature=\"a\"");
        let mac = kept(&["-C", "split-debuginfo=unpacked"], "feature=\"a\"");
        let more = kept(&[], "feature=\"b\"");
        let _ = std::fs::remove_dir_all(&dir);
        assert_ne!(linux.0, mac.0);
        assert_eq!(linux.1, mac.1);
        assert_ne!(linux.1, more.1);
    }

    /// The paths are Windows', which are text like any other here.
    #[test]
    fn a_source_file_is_written_with_slashes_and_the_names_of_its_folders() {
        let dir = temp("slashed");
        std::fs::create_dir_all(dir.join("src\\deep")).unwrap();
        std::fs::write(dir.join("src\\deep/page.rs"), "").unwrap();
        std::fs::write(dir.join("src\\deep/words.txt"), "").unwrap();
        let first = dir.join("src\\deep/lib.rs").display().to_string();
        let maps = Maps::new([(dir.display().to_string(), "/app".to_string())]);
        let args = [strings(&["--crate-name", "x"]), vec![first.clone()]].concat();
        let flags = slashed_sources(&args, &maps, &|_| panic!("no file leads on"));
        let _ = std::fs::remove_dir_all(&dir);
        let page = first.replace("lib.rs", "page.rs");
        assert_eq!(
            flags,
            [
                format!("--remap-path-prefix={first}=/app/src/deep/lib.rs"),
                format!("--remap-path-prefix={page}=/app/src/deep/page.rs"),
            ]
        );
    }

    #[test]
    fn a_source_file_that_another_names_by_a_path_is_written_by_that_path() {
        let dir = temp("led-on");
        let root = dir.display();
        // As with `concat!(env!("OUT_DIR"), "/made.rs")`.
        let made = format!("include!(\"{root}/out put/made.rs\");");
        for (file, text) in [
            ("src/lib.rs", "pub mod rs;"),
            ("src/rs/mod.rs", "#[path = \"../api.rs\"]\npub mod api;"),
            ("src/api.rs", &made),
            ("out put/made.rs", "pub const X: u8 = 1;"),
            ("out/.keep", ""),
        ] {
            let file = dir.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let args: Vec<String> = [
            "--crate-name=x".to_string(),
            "--edition=2024".into(),
            format!("{root}/src/lib.rs"),
            "--crate-type=lib".into(),
            "--emit=dep-info,metadata,link".into(),
            "-C".into(),
            format!("incremental={root}/out/incremental"),
            "--out-dir".into(),
            format!("{root}/out"),
        ]
        .into();
        let maps = Maps::new([
            (root.to_string(), "/app".to_string()),
            (format!("{root}/out put"), format!("{OUT_DIR_NAME}/x")),
        ]);
        let flags = slashed_sources(&args, &maps, &|args| sources_of("rustc", args));
        let left: Vec<_> = std::fs::read_dir(dir.join("out")).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "it compiles nothing and leaves nothing: {left:?}");
        // One that does not read, of which the compilation speaks.
        std::fs::write(dir.join("src/lib.rs"), "mod gone;").unwrap();
        assert!(sources_of("rustc", &args).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
        let flag = |from: &str, to: &str| format!("--remap-path-prefix={root}/{from}={to}");
        assert_eq!(
            flags,
            [
                flag("src/api.rs", "/app/src/api.rs"),
                flag("src/lib.rs", "/app/src/lib.rs"),
                flag("src/rs/mod.rs", "/app/src/rs/mod.rs"),
                flag("src/rs/../api.rs", "/app/src/rs/../api.rs"),
                flag("out put/made.rs", "/dukovo-out/x/made.rs"),
            ]
        );
    }
}
