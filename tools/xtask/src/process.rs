// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Running external programs and reporting progress.

use std::ffi::OsStr;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;

use crate::{Ctx, Error, Result};

/// Prints a progress line for a step the user is waiting on.
pub fn step(message: &str) {
    eprintln!("==> {message}");
}

/// Renders a command the way a user would type it.
pub fn render(cmd: &Command) -> String {
    let mut out = cmd.get_program().to_string_lossy().into_owned();
    for arg in cmd.get_args() {
        let arg = arg.to_string_lossy();
        out.push(' ');
        if arg.is_empty() || arg.contains(|c: char| c.is_whitespace() || "'\"$;&|".contains(c)) {
            out.push('\'');
            out.push_str(&arg.replace('\'', r"'\''"));
            out.push('\'');
        } else {
            out.push_str(&arg);
        }
    }
    out
}

/// Runs `cmd` with inherited standard streams and returns its exit status.
pub fn status(ctx: &Ctx, cmd: &mut Command) -> Result<ExitStatus> {
    if ctx.verbose {
        eprintln!("+ {}", render(cmd));
    }
    let program = cmd.get_program().to_string_lossy().into_owned();
    cmd.status().map_err(|err| spawn_error(&program, &err))
}

/// Runs `cmd` with inherited standard streams and fails on a non-zero exit.
pub fn run(ctx: &Ctx, cmd: &mut Command) -> Result<()> {
    let status = status(ctx, cmd)?;
    if !status.success() {
        let mut err = Error::new(format!("`{}` failed ({status})", render(cmd)));
        if !ctx.verbose {
            err = err.hint("the output above shows why; add --verbose to see every command");
        }
        return Err(err);
    }
    Ok(())
}

/// Runs `cmd`, which asks another machine for something, as [`run`] does,
/// and if it fails, again after each of `waits`: a host that refuses once
/// often answers a moment later.
pub fn run_patiently(ctx: &Ctx, cmd: &mut Command, waits: &[Duration]) -> Result<()> {
    for wait in waits {
        match run(ctx, cmd) {
            Ok(()) => return Ok(()),
            Err(err) => eprintln!("ob: {err}; trying again in {} s", wait.as_secs()),
        }
        std::thread::sleep(*wait);
    }
    run(ctx, cmd)
}

/// Runs `cmd`, captures its output and fails on a non-zero exit.
pub fn output(ctx: &Ctx, cmd: &mut Command) -> Result<Output> {
    if ctx.verbose {
        eprintln!("+ {}", render(cmd));
    }
    let program = cmd.get_program().to_string_lossy().into_owned();
    let output = cmd.output().map_err(|err| spawn_error(&program, &err))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(Error::new(format!(
            "`{}` failed ({}):\n{}",
            render(cmd),
            output.status,
            stderr.trim_end()
        )));
    }
    Ok(output)
}

pub(crate) fn spawn_error(program: &str, err: &std::io::Error) -> Error {
    if err.kind() == std::io::ErrorKind::NotFound {
        Error::new(format!("`{program}` is not installed"))
            .hint("run `./ob doctor` to see what is missing")
    } else {
        Error::new(format!("cannot run `{program}`: {err}"))
    }
}

/// Finds `name` on `PATH`, like `command -v`.
pub fn find_program(name: impl AsRef<OsStr>) -> Option<PathBuf> {
    let name = name.as_ref();
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// A `cargo` command that runs in the repository root and writes to
/// [`Ctx::target`].
pub fn cargo(ctx: &Ctx) -> Command {
    let mut cmd = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cmd.current_dir(&ctx.root).env("CARGO_TARGET_DIR", &ctx.target);
    // Flags meant for one build must not leak into builds for other targets.
    for var in ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_TARGET"] {
        cmd.env_remove(var);
    }
    // Each crate's identity is what it is, not where the checkout is
    // (ADR 0535).
    crate::rustc_wrapper::configure(ctx, &mut cmd);
    cmd
}

/// The SHA-256 of a file, in hexadecimal.
pub fn sha256(ctx: &Ctx, path: &Path) -> Result<String> {
    let out = output(ctx, Command::new("sha256sum").arg(path))?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.split_whitespace().next().unwrap_or_default().to_string())
}

/// `work` done on each of `items`, as many at once as there are CPUs, and
/// its results in the order of `items`. For work whose items share
/// nothing they write.
pub fn at_once<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<Option<R>>> = Mutex::new(items.iter().map(|_| None).collect());
    let workers = std::thread::available_parallelism().map_or(1, NonZero::get).min(items.len());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(at) else { break };
                    let result = work(item);
                    done.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[at] =
                        Some(result);
                }
            });
        }
    });
    done.into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .into_iter()
        .map(|result| result.expect("every item was worked on"))
        .collect()
}

/// The arguments every download with curl starts with: HTTPS alone, an
/// HTTP error taken as a failure, 20 seconds to connect (a host that does
/// not answer is otherwise waited for as long as the kernel tries, over
/// two minutes for each try), and five more tries, ten seconds apart,
/// after any failure. `--retry` alone tries again only after the few
/// answers curl takes for a passing fault (408, 429, 500, 502, 503 and
/// 504), not after others a host gives while it recovers, such as the 618
/// that GitHub's release downloads answered for hours.
pub const CURL_DOWNLOAD: [&str; 11] = [
    "--proto",
    "=https",
    "--tlsv1.2",
    "-fsSL",
    "--connect-timeout",
    "20",
    "--retry",
    "5",
    "--retry-all-errors",
    "--retry-delay",
    "10",
];

/// How long to wait before each new try of what curl does not fetch, such
/// as a git fetch: as [`CURL_DOWNLOAD`] waits.
pub const DOWNLOAD_WAITS: [Duration; 5] = [Duration::from_secs(10); 5];

/// Creates `path` and its parents.
pub fn create_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)
        .map_err(|err| Error::new(format!("creating {}: {err}", path.display())))
}

/// Copies `from` to `to`, creating the destination directory.
pub fn copy(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        create_dir(parent)?;
    }
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|err| Error::new(format!("copying {} to {}: {err}", from.display(), to.display())))
}

/// Copies `from` to `to` as a new file that may be written to. [`copy`] keeps
/// the mode of `from`, and a bundle's files on Dukovo are for reading alone.
pub fn copy_to_write(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        create_dir(parent)?;
    }
    std::fs::read(from)
        .and_then(|bytes| std::fs::write(to, bytes))
        .map_err(|err| Error::new(format!("copying {} to {}: {err}", from.display(), to.display())))
}

/// Writes `text` to `path` as an executable file for a test to run. A shell
/// writes it rather than this process: a file this process held open to
/// write is also open in any child another test forks meanwhile, until that
/// child runs its program, and running the file then fails with ETXTBSY.
#[cfg(test)]
pub(crate) fn write_test_program(path: &Path, text: &str) {
    let wrote = Command::new("sh")
        .args(["-c", "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", text])
        .arg(path)
        .status()
        .unwrap();
    assert!(wrote.success(), "writing {}", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_shell_quoting() {
        let mut cmd = Command::new("qemu-system-x86_64");
        cmd.args(["-m", "1G", "-name", "Dukovo test", "it's"]);
        assert_eq!(render(&cmd), r"qemu-system-x86_64 -m 1G -name 'Dukovo test' 'it'\''s'");
    }

    #[test]
    fn a_refused_command_is_tried_again_and_fails_only_when_the_tries_are_used_up() {
        let ctx = Ctx {
            root: "/".into(),
            out: "/out".into(),
            target: "/target".into(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let tries = std::env::temp_dir().join(format!("ob-tries-{}", std::process::id()));
        let _ = std::fs::remove_file(&tries);
        // Fails twice, then succeeds.
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo x >> \"$0\"; test $(wc -l < \"$0\") -ge 3"]).arg(&tries);
        let count = || std::fs::read_to_string(&tries).unwrap().lines().count();
        assert!(run_patiently(&ctx, &mut cmd, &[Duration::ZERO]).is_err());
        assert_eq!(count(), 2);
        assert!(run_patiently(&ctx, &mut cmd, &[Duration::ZERO; 5]).is_ok());
        assert_eq!(count(), 3, "it stops at the first success");
        std::fs::remove_file(&tries).unwrap();
    }

    #[test]
    fn a_copy_to_write_may_be_written_to_though_its_source_may_not() {
        let folder = std::env::temp_dir().join(format!("ob-copy-to-write-{}", std::process::id()));
        let (from, to) = (folder.join("from"), folder.join("made/to"));
        create_dir(&folder).unwrap();
        std::fs::write(&from, "empty").unwrap();
        let mut mode = from.metadata().unwrap().permissions();
        mode.set_readonly(true);
        std::fs::set_permissions(&from, mode).unwrap();
        copy_to_write(&from, &to).unwrap();
        assert!(!to.metadata().unwrap().permissions().readonly());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "empty");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn work_done_at_once_comes_back_in_order() {
        let items: Vec<u32> = (0..100).collect();
        let threads = std::sync::Mutex::new(std::collections::HashSet::new());
        let done = at_once(&items, |n| {
            threads.lock().unwrap().insert(std::thread::current().id());
            n * 2
        });
        assert_eq!(done, items.iter().map(|n| n * 2).collect::<Vec<_>>());
        let cpus = std::thread::available_parallelism().map_or(1, NonZero::get);
        assert!(threads.lock().unwrap().len() <= cpus);
        assert!(at_once(&[] as &[u32], |n| *n).is_empty());
    }
}
