#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Stands in for GitHub's command `gh` in the tests of `dukovo publish`. What
# GitHub would know is in the folder $GITHUB_HERE, and the repository in
# $REPOSITORY_HERE. Every call is a line of the file `calls` there. A call
# that the tests do not know ends in an error.
set -eu

printf '%s\n' "$*" >>"$GITHUB_HERE/calls"
releases=$GITHUB_HERE/releases
last=
for argument; do last=$argument; done

not_there() {
    echo "gh: Not Found (HTTP 404)" >&2
    exit 1
}

case "$*" in
"api --silent repos/alex/dunes/commits/"*)
    git --git-dir "$REPOSITORY_HERE" cat-file -e "${last##*/}^{commit}" 2>/dev/null || not_there
    ;;
"api --silent repos/alex/dunes/pages")
    test -e "$GITHUB_HERE/pages" || not_there
    ;;
"api --silent --method POST repos/alex/dunes/pages --field source[branch]=gh-pages --field source[path]=/")
    touch "$GITHUB_HERE/pages"
    ;;
"api --silent --method POST repos/alex/dunes/pages/builds")
    test -e "$GITHUB_HERE/pages" || not_there
    ;;
"api repos/alex/dunes --jq .default_branch")
    echo main
    ;;
"api --silent --method PUT repos/alex/dunes/environments/release --input -")
    cat >"$GITHUB_HERE/environment"
    ;;
"api repos/alex/dunes/environments/release/deployment-branch-policies --jq "*)
    test ! -e "$GITHUB_HERE/policies" || cat "$GITHUB_HERE/policies"
    ;;
"api --silent --method POST repos/alex/dunes/environments/release/deployment-branch-policies --raw-field name="*)
    echo "${9#type=} ${7#name=}" >>"$GITHUB_HERE/policies"
    ;;
"secret set DUKOVO_KEY --repo alex/dunes --env release")
    cat >"$GITHUB_HERE/secret"
    ;;
"release view "*" --repo alex/dunes --json assets --jq .assets[].name")
    if ! test -d "$releases/$3"; then
        echo "release not found" >&2
        exit 1
    fi
    ls "$releases/$3/files"
    ;;
"release create "*" --repo alex/dunes --target "*" --title "*" --notes-file - "*)
    mkdir -p "$releases/$3/files"
    printf '%s\n%s\n' "$7" "$9" >"$releases/$3/about"
    cat >"$releases/$3/notes"
    cp "$last" "$releases/$3/files/"
    ;;
"release upload "*" --repo alex/dunes "*)
    cp "$last" "$releases/$3/files/"
    ;;
"release download "*" --repo alex/dunes --pattern "*" --clobber --dir "*)
    cp "$releases/$3/files/$7" "$last/"
    ;;
*)
    echo "gh: the tests do not know: $*" >&2
    exit 1
    ;;
esac
