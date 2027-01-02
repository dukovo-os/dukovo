# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# What ../../ob does before it builds ob on Dukovo itself (ADR 1445). Some
# of the crates ob is made of ask for each system by name and do not know
# Dukovo's: these are fetched from crates.io, checked against Cargo.lock,
# and changed as those of the image's programs are (ports/rust-crates,
# ports/rust-std). Cargo is told of them, and writes the lock that names
# them beside them, not in the tree.
#
# It is read by ob with $root and $target_dir set, and sets $cargo_config,
# the file with what Cargo is told, and $CARGO_BUILD_JOBS.

changed=$target_dir/on-dukovo
cargo_config=$changed/cargo.toml
mkdir -p "$changed"
cat >"$cargo_config.new" <<END
[resolver]
lockfile-path = "$changed/Cargo.lock"
END
for patch in "$root"/ports/rust-crates/patches/*.patch \
    "$root"/ports/rust-std/patches/*-libc-radix.patch; do
    # Each has the name of its crate and its version, but the one of libc,
    # which is made for Rust's own copy of it.
    case $patch in
    */rust-std/*)
        crate=$(sed -n 's,^+++ b/vendor/\([^/]*\)/.*,\1,p' "$patch" | head -n 1)
        depth=2
        ;;
    *)
        crate=$(basename "$patch" .patch)
        depth=1
        ;;
    esac
    name=${crate%-*} version=${crate##*-}
    sum=$(awk -v name="name = \"$name\"" -v version="version = \"$version\"" '
        /^name = / { ours = $0 == name }
        /^version = / { ours = ours && $0 == version }
        ours && /^checksum = / { gsub(/"/, "", $3); print $3 }' "$root/Cargo.lock")
    # ob has nothing of most of them.
    [ -n "$sum" ] || continue
    stamp="$sum $(sha256sum <"$patch")"
    if [ "$(cat "$changed/$crate.stamp" 2>/dev/null)" != "$stamp" ]; then
        echo "==> Fetching $name $version, which ob needs changed for Dukovo" >&2
        rm -rf "${changed:?}/$crate"
        curl --fail --silent --show-error --location -o "$changed/$crate.crate" \
            "https://static.crates.io/crates/$name/$crate.crate"
        echo "$sum  $changed/$crate.crate" | sha256sum --check --quiet
        tar -xzf "$changed/$crate.crate" -C "$changed"
        rm "$changed/$crate.crate"
        patch --silent --strip="$depth" --directory="$changed" <"$patch"
        echo "$stamp" >"$changed/$crate.stamp"
    fi
    printf '\n[patch.crates-io.%s]\npackage = "%s"\npath = "%s"\n' \
        "$name-$(echo "$version" | tr . _)" "$name" "$changed/$crate" >>"$cargo_config.new"
done
mv "$cargo_config.new" "$cargo_config"
if [ ! "$changed/Cargo.lock" -nt "$root/Cargo.lock" ]; then
    cp "$root/Cargo.lock" "$changed/Cargo.lock"
fi

# Cargo runs a compiler on each processor, and for a large program of the
# image each takes gigabytes. When the memory is full Dukovo ends all that the
# person runs (ADR 0029), their sign-in too, so no more run at once than there
# is memory for.
if [ -z "${CARGO_BUILD_JOBS-}" ]; then
    CARGO_BUILD_JOBS=$(awk -v jobs="$(nproc)" '$1 == "total:" {
        most = int($2 / (4 * 1024 * 1024))
        if (most < jobs) jobs = most
        print (jobs < 1) ? 1 : jobs
    }' /processes/meminfo)
    export CARGO_BUILD_JOBS
fi
