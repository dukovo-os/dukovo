#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Publishes what a deploy copied into the incoming folder (ADR 0382), as
# the user dukovo-catalog, when dukovo-catalog-publish.path sees `ready`
# (on a Dukovo server, dukovo/dukovo-catalog-publish.toml starts it each
# minute, as the service dukovo-catalog-publish): the catalog's public
# keys and metadata, from the source tree, and the bundles and Python
# packages they sign (ADR 0916), which are added to the store and never
# replaced. A publish that fails takes back the files it added, which
# nothing served lists, so that a later deploy may bring other bytes
# under their names (ADR 0937). catalog-repo then
# signs a snapshot and timestamp with the online key, lays out the
# catalog and reads it back with the client before it is served
# (site.sh). A new version of a bundle starts its waves with the
# rollouts signed here (ADR 0544); the plan of each, kept in rollout.json
# beside the online key, is never served. What happened is written to
# `result`, for the deploy to show.
set -eu

incoming=${DUKOVO_CATALOG_INCOMING:-/var/lib/dukovo-catalog-incoming}

# A Dukovo server's timer starts this each minute, and there is nothing
# to do until a deploy says `ready`.
if [ ! -e "$incoming/ready" ]; then
	exit 0
fi

# shellcheck source=tools/update-server/site.sh
. "$(dirname "$0")/site.sh"

rm -f "$incoming/ready" "$incoming/result"

# The files this run adds to the store, one a line, for a failed run to
# take back.
added=$home/store.added
: >"$added"

# Each step's failure is checked here: `set -e` does not hold in a
# function whose status is tested.
publish() {
	new=$home/repo.new
	rm -rf "$new"
	mkdir -p "$new/keys" "$new/metadata" "$home/store/bundles" \
		"$home/store/python/sources" || return 1
	# Only the files the repository holds, by name.
	for file in "$incoming"/catalog/keys/*.json; do
		if [ -f "$file" ]; then cp "$file" "$new/keys/" || return 1; fi
	done
	for file in "$incoming"/catalog/metadata/*.json; do
		if [ -f "$file" ]; then cp "$file" "$new/metadata/" || return 1; fi
	done
	# The online key's public half is the server's own, made here.
	cp "$home/online.json" "$new/keys/online.json" || return 1
	# The first root never changes once deployed: every later root, and
	# so every targets, must follow from it, as on a client, so that
	# nothing else is published even by a login that may deploy.
	if [ -e "$home/repo/metadata/1.root.json" ] &&
		! cmp -s "$new/metadata/1.root.json" "$home/repo/metadata/1.root.json"; then
		echo "1.root.json is not the first root this server published; nothing was published."
		return 1
	fi
	for file in "$incoming"/store/bundles/*.dkv "$incoming"/store/python/*.whl \
		"$incoming"/store/python/sources/*; do
		[ -f "$file" ] || continue
		folder=${file%/*}
		folder=$home/store/${folder#"$incoming"/store/}
		name=${file##*/}
		case $name in .* | *.partial) continue ;; esac
		if [ ! -e "$folder/$name" ]; then
			printf '%s\n' "$folder/$name" >>"$added" &&
				cp "$file" "$folder/$name.partial" &&
				mv "$folder/$name.partial" "$folder/$name" || return 1
		fi
	done
	rm -rf "$home/repo.old"
	if [ -e "$home/repo" ]; then mv "$home/repo" "$home/repo.old" || return 1; fi
	mv "$new" "$home/repo" || return 1
	if ! sign_site publish --store "$home/store" --plan "$home/rollout.json"; then
		# Keep the repository that what is served came from.
		rm -rf "$home/repo"
		if [ -e "$home/repo.old" ]; then mv "$home/repo.old" "$home/repo"; fi
		return 1
	fi
	rm -rf "$home/repo.old"
}

# Takes the files this run added out of the store again, and the deploy's
# copies of them out of the incoming folder, which a deploy counts as the
# server's and would not send again. Only while what is served is what
# was served before the run: no catalog served lists them then.
take_back() {
	if [ "$(readlink "$site/catalog" 2>/dev/null || true)" != "$served" ]; then
		echo "What is served changed, so the files this deploy added stay in the store."
		return
	fi
	count=0
	while IFS= read -r file; do
		rm -f "$file" "$file.partial" "$incoming/store/${file#"$home"/store/}"
		count=$((count + 1))
	done <"$added"
	if [ "$count" -gt 0 ]; then
		echo "Took the files this deploy added out of the store again ($count): nothing lists them."
	fi
}

served=$(readlink "$site/catalog" 2>/dev/null || true)
if output=$(publish 2>&1); then
	status=published
else
	status=failed
	output=$(printf '%s\n%s' "$output" "$(take_back 2>&1)")
fi
rm -f "$added"
printf '%s\n%s\n' "$status" "$output" >"$incoming/result.partial"
# The deploy that waits for it is another account.
chmod 0664 "$incoming/result.partial"
mv "$incoming/result.partial" "$incoming/result"
echo "$output"
[ "$status" = published ]
