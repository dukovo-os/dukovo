#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Podman for Radix with Go for Radix ($GO_RADIX, ob(1), PORTS) into
# the bundle's folder ($PORT_BUNDLE, ADRs 0370 and 0641):
# - bin/podman, with cgo for SQLite alone (mattn/go-sqlite3 compiles
#   SQLite's amalgamation into it, as Ollama's does, ADR 0901), and
#   bin/docker, a link to it: Podman behaves as itself whatever its name.
# - libexec/podman/netavark and aardvark-dns, links to Hull's network
#   helpers, which Podman runs by those names (ADR 0643).
# - share/containers/: the settings of 4.4, which the program reads
#   from the folder -ldflags name in place of /usr/share/containers.
# - man/: Podman's pages, which its Makefile makes from Markdown with
#   go-md2man after hack/markdown-preprocess, and the pages of the
#   libraries it reads files by (containers.conf, registries.conf,
#   policy.json, storage.conf).
# Lists the modules it links for the bundle's SBOM and licenses (ADR 0600).
# The tests of the patches' own code (libpod/stats_radix_test.go) run on
# Radix, where its tag is true, and are compiled here.
set -eu

cd "$PORT_SRC"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
commit=$(sed -n 's/^commit = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
bundle=/applications/io.podman.podman
tags="exclude_graphdriver_devicemapper exclude_graphdriver_overlay containers_image_openpgp seccomp_nolibseccomp"

# Podman's source carries the modules it was built with in vendor/, which
# Go reads in place of the module cache and so in place of the patched
# modules (ADR 0600): the go.sum files name the same versions.
rm -rf vendor

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/libexec/podman" \
	"$PORT_BUNDLE/share/containers/registries.conf.d"

# The program. The settings' folder and the helpers' are the bundle's, the
# one constant of 4.4: containers/storage's configfile reads containers.conf,
# storage.conf and the rest from it.
libpod=go.podman.io/podman/v6/libpod
"$GO_RADIX" --cgo test -c -tags "$tags" -o "$PORT_BUILD/libpod.test" ./libpod
"$GO_RADIX" --cgo build -p "$JOBS" -trimpath -tags "$tags" \
	-ldflags "-s -w -X=$libpod/define.gitCommit=$commit \
		-X=$libpod/define.buildOrigin=Dukovo \
		-X=go.podman.io/storage/pkg/configfile.systemConfigPath=$bundle/share/containers" \
	-o "$PORT_BUNDLE/bin/podman" ./cmd/podman
ln -s podman "$PORT_BUNDLE/bin/docker"
"$GO_RADIX" version -m "$PORT_BUNDLE/bin/podman" >"$PORT_INFO/modules.txt"

ln -s /system/commands/hull-network "$PORT_BUNDLE/libexec/podman/netavark"
ln -s /system/commands/hull-dns "$PORT_BUNDLE/libexec/podman/aardvark-dns"

for file in containers.conf storage.conf registries.conf policy.json seccomp.json; do
	install -m 0644 "$PORT_DIR/files/$file" "$PORT_BUNDLE/share/containers/$file"
done
install -m 0644 "$PORT_DIR/files/registries.conf.d/00-shortnames.conf" \
	"$PORT_BUNDLE/share/containers/registries.conf.d/00-shortnames.conf"

# The manual pages. go-md2man is built for the machine that builds, at the
# version test/tools names; hack/markdown-preprocess (Python) expands the
# pages' @@option lines into the .md files; each page goes through the
# filter of Podman's Makefile that makes the Markdown links plain text.
md2man="$PORT_BUILD/go-md2man"
(cd test/tools && "$GO_RADIX" --host build -o "$md2man" github.com/cpuguy83/go-md2man/v2)
python3 hack/markdown-preprocess
src=docs/source/markdown
for page in troubleshooting rootless; do
	( echo "% podman-$page 7"; echo; sed -e '/logo.*\.png/d' "$page.md" ) >"$src/podman-$page.7.md"
done

page() { # page NAME.SECTION.md: its page into man/manSECTION
	name=$(basename "$1" .md)
	section=${name##*.}
	mkdir -p "$PORT_BUNDLE/man/man$section"
	sed -E \
		-e 's/\[([^]]*)\]\(http[^)]+\)/\1/g' \
		-e 's/\((podman[^)]*\.md(#.*)?)\)//g' \
		-e 's/\[(podman[^]]*)\]/\1/g' \
		-e 's;<(/)?(a|a[[:space:]]+[^>]*|sup)>;;g' \
		-e 's/\\$/  /g' "$1" |
		"$md2man" -out "$PORT_BUNDLE/man/man$section/$name"
	if grep 'included file options/' "$PORT_BUNDLE/man/man$section/$name" >&2; then
		echo "podman: $name has an include that the preprocessor did not expand" >&2
		exit 1
	fi
}
for md in "$src"/*.[0-9].md; do
	page "$md"
done
# A page that is a link (.so) to another, as Podman's docs/source/markdown/links.
for link in "$src"/links/*; do
	name=${link##*/}
	section=${name##*.}
	mkdir -p "$PORT_BUNDLE/man/man$section"
	install -m 0644 "$link" "$PORT_BUNDLE/man/man$section/$name"
done
# The pages of the libraries whose files Podman reads.
for module in go.podman.io/common go.podman.io/image/v5 go.podman.io/storage; do
	dir=$("$GO_RADIX" list -m -f '{{.Dir}}' "$module")
	for md in "$dir"/docs/containers*.[0-9].md "$dir"/docs/Containerfile.5.md \
		"$dir"/docs/containerignore.5.md; do
		if [ -f "$md" ]; then
			page "$md"
		fi
	done
done
