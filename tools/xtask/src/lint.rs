// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob lint` and `ob fmt`.

use std::collections::BTreeSet;

use crate::process::{self, step};
use crate::{Ctx, Error, Result, boot, kernel, look, patched, ports, test, unsafe_code, userspace};

/// The crates of dukui-render's renderer that must build without `std`,
/// so that no `std` float method stands in for `libm`'s (ADR 1029).
const NO_STD: &[&str] = &["kurbo", "peniko", "color", "vello_common", "vello_cpu"];

/// The crates among [`NO_STD`] that take their math from `libm`, which
/// vello_cpu reaches through them.
const NEEDS_LIBM: &[&str] = &["kurbo", "peniko", "color", "vello_common"];

/// The Cargo workspaces in the repository.
pub(crate) const MANIFESTS: &[&str] = &[
    "Cargo.toml",
    "kernel/Cargo.toml",
    "userspace/Cargo.toml",
    "userspace/programs/Cargo.toml",
    "boot/Cargo.toml",
];

/// The fuzz targets' workspace (ADR 0536), formatted as the rest. It has
/// no lints of its own, so it is not one of [`MANIFESTS`].
pub(crate) const FUZZ_MANIFEST: &str = "userspace/programs/fuzz/Cargo.toml";

/// `ob fmt`.
pub fn fmt(ctx: &Ctx) -> Result<()> {
    step("Formatting Rust code");
    for manifest in MANIFESTS.iter().chain(&[FUZZ_MANIFEST]) {
        let mut cmd = process::cargo(ctx);
        cmd.args(["fmt", "--all", "--manifest-path", manifest]);
        process::run(ctx, &mut cmd)?;
    }
    Ok(())
}

/// `ob lint`.
pub fn lint(ctx: &Ctx) -> Result<()> {
    step("Checking formatting");
    for manifest in MANIFESTS.iter().chain(&[FUZZ_MANIFEST]) {
        let mut cmd = process::cargo(ctx);
        cmd.args(["fmt", "--all", "--check", "--manifest-path", manifest]);
        process::run(ctx, &mut cmd).map_err(|err| err.hint("run `./ob fmt` to fix formatting"))?;
    }

    unsafe_code::check(ctx)?;
    look::check(ctx)?;

    step("Running Clippy on the build tool");
    let mut cmd = process::cargo(ctx);
    cmd.args(["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]);
    process::run(ctx, &mut cmd)?;

    step("Running Clippy on the kernel (x86-64)");
    let mut cmd = kernel::cargo(ctx, "clippy")?;
    cmd.args(["-p", "radix", "-p", "radix-arch-x86_64"])
        .args(kernel::target_args(ctx))
        .args(["--", "-D", "warnings"]);
    process::run(ctx, &mut cmd)?;

    // The common kernel must build against the HAL alone; the AArch64 stubs
    // implement every trait, so x86-64 assumptions fail here.
    step("Running Clippy on the kernel (AArch64, against the HAL stubs)");
    let mut cmd = kernel::cargo(ctx, "clippy")?;
    cmd.args(["-p", "radix", "-p", "radix-arch-aarch64", "--target", kernel::AARCH64_TARGET])
        .args(["--", "-D", "warnings"]);
    process::run(ctx, &mut cmd)?;

    // And for RISC-V, whose stubs sit beside the smoke boot (ADR 0270),
    // with the smoke boot's program.
    step("Running Clippy on the kernel (RISC-V, against the HAL stubs) and the smoke boot");
    let mut cmd = kernel::cargo(ctx, "clippy")?;
    cmd.args(["-p", "radix", "-p", "radix-arch-riscv64", "--bins", "--lib"])
        .args(crate::riscv::target_args())
        .args(["--", "-D", "warnings"]);
    process::run(ctx, &mut cmd)?;

    step("Running Clippy on the kernel libraries and their host tests");
    let mut cmd = kernel::cargo(ctx, "clippy")?;
    for library in test::KERNEL_LIBRARIES {
        cmd.args(["-p", library]);
    }
    cmd.args(["--all-targets", "--", "-D", "warnings"]);
    process::run(ctx, &mut cmd)?;

    step("Running Clippy on the boot programs");
    let mut cmd = boot::cargo(ctx, "clippy");
    cmd.args(["--workspace", "--target", boot::TARGET, "--", "-D", "warnings"]);
    process::run(ctx, &mut cmd)?;

    step("Running Clippy on the boot libraries' host tests");
    for mut cmd in boot::host_lints(ctx) {
        process::run(ctx, &mut cmd)?;
    }

    step("Running Clippy on the host tests of the programs on Rust's standard library");
    let mut cmd = userspace::host_cargo(ctx, "clippy")?;
    cmd.args(["--all-targets", "--", "-D", "warnings"]);
    process::run(ctx, &mut cmd)?;
    for (package, feature) in userspace::TEST_FEATURES {
        step(&format!("Running Clippy on {package} with the feature {feature}"));
        let mut cmd = userspace::host_cargo_of(ctx, "clippy", &[package])?;
        cmd.args(["--all-targets", "--features", feature, "--", "-D", "warnings"]);
        process::run(ctx, &mut cmd)?;
    }

    renderer_features(ctx)?;

    step("Running Clippy on the user programs");
    let mut cmd = userspace::cargo(ctx, "clippy");
    cmd.arg("--workspace").args(userspace::target_args(ctx)).args(["--", "-D", "warnings"]);
    process::run(ctx, &mut cmd)?;

    // These need Rust's standard library for Radix, which the rust-std
    // port builds.
    userspace::install_headers(ctx)?;
    let ports = ports::build_all(ctx, &[])?;
    userspace::forget_stale_std(ctx, &ports.toolchain)?;
    step("Running Clippy on the programs on Rust's standard library");
    let mut cmd = userspace::std_cargo(ctx, "clippy", &ports.toolchain)?;
    cmd.arg("--workspace").args(["--", "-D", "warnings"]);
    process::run(ctx, &mut cmd)
}

/// Checks the features that the host lock gives the renderer's crates.
fn renderer_features(ctx: &Ctx) -> Result<()> {
    step("Checking that the renderer's crates build without std and with libm");
    patched::ensure(ctx, &patched::PROGRAMS)?;
    for krate in NO_STD {
        let mut cmd = process::cargo(ctx);
        cmd.args(["tree", "--manifest-path", userspace::STD_MANIFEST])
            .arg("--config")
            .arg(format!(
                r#"resolver.lockfile-path="{}""#,
                ctx.root.join(userspace::HOST_LOCK).display()
            ))
            .args(["-p", "dukui-render", "-e", "features", "-i", krate]);
        let output = process::output(ctx, &mut cmd)?;
        check_renderer_features(krate, &String::from_utf8_lossy(&output.stdout))
            .map_err(Error::new)?;
    }
    Ok(())
}

/// The features of `krate` that `cargo tree -e features -i <krate>` prints:
/// each node of the form `<krate> feature "<name>"`.
fn features_in(tree: &str, krate: &str) -> BTreeSet<String> {
    let prefix = format!("{krate} feature \"");
    tree.lines()
        .filter_map(|line| {
            let node = line.trim_start_matches(|c: char| !c.is_alphanumeric());
            node.strip_prefix(&prefix)?.split('"').next().map(str::to_owned)
        })
        .collect()
}

/// Whether the features of `krate` in `tree` suit a renderer crate: `std`
/// off, and `libm` on where [`NEEDS_LIBM`] says. The message names the
/// crate and what to change.
fn check_renderer_features(krate: &str, tree: &str) -> std::result::Result<(), String> {
    let features = features_in(tree, krate);
    if features.contains("std") {
        return Err(format!(
            "{krate} has its `std` feature on in the programs' host lock, and the renderer's \
             float math must come from libm alone (ADR 1029); give {krate} \
             `default-features = false` in the crate that turns it on, and drop `std` from \
             its features"
        ));
    }
    if NEEDS_LIBM.contains(&krate) && !features.contains("libm") {
        return Err(format!(
            "{krate} lacks its `libm` feature in the programs' host lock, so it would take \
             float math from std (ADR 1029); add `features = [\"libm\"]` to {krate} in \
             userspace/programs/dukui/dukui-render/Cargo.toml"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{MANIFESTS, check_renderer_features, features_in};

    const KURBO: &str = "kurbo v0.13.1\n\
        └── peniko v0.6.1\n\
        └── kurbo feature \"libm\"\n    \
            └── dukui-render v1.0.0 (/x) (*)\n";

    #[test]
    fn the_features_of_a_tree_are_read() {
        let features = features_in(KURBO, "kurbo");
        assert_eq!(features.into_iter().collect::<Vec<_>>(), ["libm"]);
        assert!(features_in(KURBO, "peniko").is_empty());
    }

    #[test]
    fn libm_without_std_passes() {
        assert!(check_renderer_features("kurbo", KURBO).is_ok());
        // vello_cpu takes its math from libm through its dependencies.
        assert!(check_renderer_features("vello_cpu", "vello_cpu v0.5.0 (*)\n").is_ok());
    }

    #[test]
    fn std_is_refused_by_name() {
        let tree = format!("{KURBO}├── kurbo feature \"std\"\n");
        let err = check_renderer_features("kurbo", &tree).unwrap_err();
        assert!(err.starts_with("kurbo has its `std` feature on"), "{err}");
        let err = check_renderer_features("vello_cpu", "├── vello_cpu feature \"std\"\n");
        assert!(err.unwrap_err().contains("vello_cpu"));
    }

    #[test]
    fn missing_libm_is_refused_by_name() {
        let err = check_renderer_features("peniko", "peniko v0.6.1\n").unwrap_err();
        assert!(err.starts_with("peniko lacks its `libm` feature"), "{err}");
    }

    /// The comment that opens each manifest's set of Clippy's pedantic lints.
    const OPENS: &str = "# Clippy's pedantic lints that find bugs";

    /// The lines of the set in `manifest`, after its comment, up to a blank
    /// line or the next table.
    fn pedantic(manifest: &str) -> Vec<&str> {
        manifest
            .lines()
            .skip_while(|line| !line.starts_with(OPENS))
            .skip_while(|line| line.starts_with('#'))
            .take_while(|line| !line.is_empty() && !line.starts_with('['))
            .collect()
    }

    #[test]
    fn every_workspace_turns_on_the_same_pedantic_lints() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
        let first = read(MANIFESTS[0]);
        let set = pedantic(&first);
        assert!(set.len() > 30, "{} has no set of pedantic lints", MANIFESTS[0]);
        assert!(set.iter().all(|line| line.ends_with(" = \"warn\"")), "{set:?}");
        for manifest in &MANIFESTS[1..] {
            let text = read(manifest);
            assert_eq!(pedantic(&text), set, "{manifest}'s set differs from {}'s", MANIFESTS[0]);
        }
    }
}
