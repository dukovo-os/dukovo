// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Building the Radix kernel.

use std::path::{Path, PathBuf};

use crate::config::Profile;
use crate::process::{self, step};
use crate::{Context, Ctx, Result, bail, doctor, frames, krelocs, ksyms, kthunks, patched, ports};

/// The kernel's target specification, relative to the repository root.
/// docs/adr/0011-kernel-target-and-build-std.md explains why the kernel has
/// its own target instead of `x86_64-unknown-none`.
pub const TARGET_SPEC: &str = "kernel/targets/x86_64-radix-kernel.json";

/// Name Cargo gives the target's output directory.
pub const TARGET_NAME: &str = "x86_64-radix-kernel";

/// The built-in target the AArch64 HAL stubs are checked against.
pub const AARCH64_TARGET: &str = "aarch64-unknown-none";

/// Cargo arguments that build `core` for the kernel's own target. The
/// precompiled `core` of the built-in targets omits frame pointers, which
/// the kernel's backtraces follow.
pub fn target_args(ctx: &Ctx) -> Vec<String> {
    vec![
        "--target".into(),
        ctx.root.join(TARGET_SPEC).display().to_string(),
        "-Zjson-target-spec".into(),
        "-Zbuild-std=core,compiler_builtins,alloc".into(),
        "-Zbuild-std-features=compiler-builtins-mem".into(),
        // `alloc` without its infallible APIs (`Box::new`, `Vec::push`):
        // every kernel allocation states its context and handles failure
        // (ADR 0017),
        "--config".into(),
        // LLVM records each function's stack frame in `.stack_sizes`,
        // which `ob` holds to the kernel's frame budget after linking
        // (ADR 0058), and AES is done in software, as the kernel uses no
        // SSE (ADR 0240). Every function starts a 64-byte cache line, so
        // that code added anywhere else in the kernel cannot move a hot
        // path within its lines and change its speed (ADR 0411). The
        // paths of the checkout, Cargo's crates and Rust's sources are
        // written down under names that are the same on every machine,
        // so that the kernel does not depend on where it was built
        // (ADR 0535).
        format!("target.{TARGET_NAME}.rustflags={}", crate::repro::toml_array(&rustflags(ctx))),
    ]
}

/// The kernel's `rustc` flags, which Cargo takes from the configuration
/// of its target.
fn rustflags(ctx: &Ctx) -> Vec<String> {
    let mut flags: Vec<String> = [
        "--cfg",
        "no_global_oom_handling",
        "-Zemit-stack-sizes",
        "--cfg",
        "aes_force_soft",
        "-Zmin-function-alignment=64",
        // Every indirect branch through the retpoline and every return
        // through the return thunk, each six bytes, which the boot CPU
        // rewrites for the processor (ADR 0793).
        "-Zretpoline-external-thunk",
        "-Zfunction-return=thunk-extern",
        "-Zindirect-branch-cs-prefix",
    ]
    .map(String::from)
    .into();
    flags.extend(crate::repro::rustc_flags(ctx));
    flags
}

/// A Cargo command for the kernel workspace, writing to `target/kernel`,
/// once the crates the kernel patches are in place (ADR 0182).
pub fn cargo(ctx: &Ctx, subcommand: &str) -> Result<std::process::Command> {
    patched::ensure(ctx, &patched::KERNEL)?;
    let mut cmd = process::cargo(ctx);
    cmd.args([subcommand, "--manifest-path", "kernel/Cargo.toml"])
        .arg("--target-dir")
        .arg(target_dir(ctx))
        // Building `core` for a soft-float target makes Cargo print a
        // future-incompatibility notice about `core` itself on every build.
        .env("CARGO_FUTURE_INCOMPAT_REPORT_FREQUENCY", "never");
    name_clang(&mut cmd);
    Ok(cmd)
}

/// Tells `cmd`, a Cargo command for the kernel workspace, which Clang the
/// ports are built with: radix-uacpi compiles uACPI's C with it (ADR 0200).
pub fn name_clang(cmd: &mut std::process::Command) {
    if let Some((clang, _)) = ports::find_clang() {
        cmd.env("RADIX_CLANG", clang);
    }
    if let Some(ar) = ports::find_clangs_tool("llvm-ar") {
        cmd.env("RADIX_AR", ar);
    }
}

/// Cargo output directory of the kernel workspace.
pub fn target_dir(ctx: &Ctx) -> PathBuf {
    ctx.target.join("kernel")
}

/// Where the kernel is installed; `ob run --gdb` loads its symbols from here.
pub fn installed(ctx: &Ctx) -> PathBuf {
    ctx.out.join("sysroot/boot/radix")
}

/// The Cargo profile the kernel is built with, whose name its output
/// directory has too. A debug kernel is optimized as the release one is, and
/// has its assertions and overflow checks on (ADR 1345).
fn cargo_profile(profile: Profile) -> &'static str {
    match profile {
        Profile::Debug => "checked",
        Profile::Release => "release",
    }
}

/// Builds the kernel, writes its symbol and relocation tables into it, and
/// installs it as `out/sysroot/boot/radix`.
pub fn build(ctx: &Ctx, profile: Profile) -> Result<PathBuf> {
    step(&format!("Building the Radix kernel ({profile})"));
    let mut cmd = cargo(ctx, "build")?;
    let cargo_profile = cargo_profile(profile);
    cmd.args(["-p", "radix", "--profile", cargo_profile]).args(target_args(ctx));
    process::run(ctx, &mut cmd)?;

    let built = target_dir(ctx).join(TARGET_NAME).join(cargo_profile).join("radix");
    let installed = installed(ctx);
    install(ctx, &built, &installed, profile)?;
    Ok(installed)
}

fn install(ctx: &Ctx, built: &Path, installed: &Path, profile: Profile) -> Result<()> {
    let mut bytes = std::fs::read(built).context(|| format!("reading {}", built.display()))?;
    let budget = match profile {
        Profile::Debug => frames::CHECKED_BUDGET,
        Profile::Release => frames::BUDGET,
    };
    let frames = frames::check(&bytes, budget)?;
    let functions = ksyms::embed(&mut bytes)?;
    let relocations = krelocs::embed(&mut bytes)?;
    let thunk_sites = kthunks::embed(&mut bytes)?;
    if let Some(parent) = installed.parent() {
        process::create_dir(parent)?;
    }
    std::fs::write(installed, &bytes).context(|| format!("writing {}", installed.display()))?;
    // GRUB refuses to load an ELF file with relocation sections, and the
    // kernel needs only the table in .krelocs, so they go, with the frame
    // sizes, which only the check above reads.
    process::run(
        ctx,
        std::process::Command::new(objcopy(ctx)?)
            .args(["--wildcard", "--remove-section=.rela*", "--remove-section=.stack_sizes"])
            .arg(installed),
    )?;
    step(&format!(
        "Kernel installed at {} (symbol table of {functions} functions, {relocations} \
         relocations, {thunk_sites} thunk sites; {frames} stack frames held to {budget} bytes)",
        ctx.display(installed)
    ));
    Ok(())
}

/// Copies the installed kernel `from` to `to` in an image, without its
/// debug information. GRUB loads every section of the file into memory,
/// and the DWARF is most of it: some 40 MiB that left a 256 MiB machine
/// too little for the boot archive. Backtraces need only .ksyms, and
/// `ob run --gdb` reads the installed kernel, which keeps it.
pub fn copy_for_image(ctx: &Ctx, from: &Path, to: &Path) -> Result<()> {
    process::copy(from, to)?;
    process::run(ctx, std::process::Command::new(objcopy(ctx)?).arg("--strip-debug").arg(to))
}

/// The pinned toolchain's `llvm-objcopy`, from its `llvm-tools` component;
/// on Dukovo, whose Rust has none, that of Clang's LLVM, which is the LLVM
/// that Rust is built on (ADR 1442).
pub(crate) fn objcopy(ctx: &Ctx) -> Result<PathBuf> {
    if doctor::on_dukovo() {
        let Some(path) = ports::find_clangs_tool("llvm-objcopy") else {
            bail!("there is no llvm-objcopy; run `./ob doctor`");
        };
        return Ok(path);
    }
    let Some(sysroot) = doctor::sysroot(ctx) else {
        bail!("cannot find the pinned toolchain; run `./ob setup`");
    };
    let rustlib = sysroot.join("lib/rustlib");
    let found = std::fs::read_dir(&rustlib)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("bin/llvm-objcopy"))
        .find(|path| path.is_file());
    match found {
        Some(path) => Ok(path),
        None => bail!("the toolchain has no llvm-objcopy; run `./ob setup` to add llvm-tools"),
    }
}
