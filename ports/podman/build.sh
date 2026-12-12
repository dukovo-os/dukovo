#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Podman for Radix with Go for Radix ($GO_RADIX, ob(1), PORTS) into
# the bundle's folder ($PORT_BUNDLE, ADRs 0370 and 0641):
# - bin/podman, with cgo for SQLite alone (mattn/go-sqlite3 compiles
#   SQLite's amalgamation into it, as Ollama's does, ADR 0901). The
#   recipe's alias docker runs it by that name: Podman behaves as itself
#   whatever its name.
# - share/containers/: the settings of 4.4, which the program reads from
#   the share/containers folder beside the bin folder it runs from, in
#   place of /usr/share/containers (go.podman.io/storage's configfile).
# - man/: Podman's pages, which its Makefile makes from Markdown with
#   go-md2man after hack/markdown-preprocess, and the pages of the
#   libraries it reads files by (containers.conf, registries.conf,
#   policy.json, storage.conf).
# Lists the modules it links for the bundle's SBOM and licenses (ADR 0600).
# Runs the tests of the parsers of the runtime's statistics and process
# figures (libpod/runtimestats, libpod/runtimetop), and the test that
# go-criu reads the statistics Hull writes for a checkpoint
# (pkg/criu/hullstats): the code of the patches a host can run.
set -eu

cd "$PORT_SRC"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
commit=$(sed -n 's/^commit = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
tags="exclude_graphdriver_devicemapper exclude_graphdriver_overlay containers_image_openpgp"

# Podman's source carries its modules in vendor/. The wrapper's
# -mod=readonly makes Go read the module cache instead, where the patched
# modules are (ADR 0600) and go.sum names the same versions; the folder is
# removed so that nothing here reads the unpatched copies.
rm -rf vendor

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/share/containers/registries.conf.d"

# Podman's seccomp profile is converted to the specification's, and Hull
# compiles it (ADR 0637). Where the conversion is not built, every
# container fails to start with "seccomp not enabled in this build".
seccomp_files=$("$GO_RADIX" --cgo list -tags "$tags" -f '{{.GoFiles}}' go.podman.io/common/pkg/seccomp)
case $seccomp_files in
*seccomp_unsupported.go*)
	echo "podman: go.podman.io/common/pkg/seccomp builds seccomp_unsupported.go: $seccomp_files" >&2
	exit 1
	;;
esac

"$GO_RADIX" --host test -count=1 ./libpod/runtimestats/ ./libpod/runtimetop/ ./pkg/criu/hullstats/

# The program. The wrapper sets -trimpath. The build's time is the port's
# (SOURCE_DATE_EPOCH), in the seconds that Podman's Makefile gives it.
libpod=go.podman.io/podman/v6/libpod
"$GO_RADIX" --cgo build -p "$JOBS" -tags "$tags" \
	-ldflags "-s -w -X=$libpod/define.gitCommit=$commit \
		-X=$libpod/define.buildInfo=$SOURCE_DATE_EPOCH \
		-X=$libpod/define.buildOrigin=Dukovo" \
	-o "$PORT_BUNDLE/bin/podman" ./cmd/podman
"$GO_RADIX" version -m "$PORT_BUNDLE/bin/podman" >"$PORT_INFO/modules.txt"

for file in containers.conf storage.conf registries.conf policy.json; do
	install -m 0644 "$PORT_DIR/files/$file" "$PORT_BUNDLE/share/containers/$file"
done
install -m 0644 "$PORT_DIR/files/registries.conf.d/00-shortnames.conf" \
	"$PORT_BUNDLE/share/containers/registries.conf.d/00-shortnames.conf"

# The manual pages, but those of podman machine and podman farm, which Radix
# leaves out. go-md2man is built for the machine that builds, at the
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
	case ${md##*/} in
	podman-machine*|podman-farm*) ;;
	*) page "$md" ;;
	esac
done
# A page that is a link (.so) to another, as Podman's docs/source/markdown/links.
for link in "$src"/links/*; do
	name=${link##*/}
	case $name in
	podman-machine*|podman-farm*) continue ;;
	esac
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
