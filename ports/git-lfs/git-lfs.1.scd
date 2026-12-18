git-lfs(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

git-lfs - large files in a git repository, kept on a server of their own

# SYNOPSIS

*git lfs* _command_ [_arguments_]

# DESCRIPTION

Git LFS keeps large files out of a repository's history. A file whose
path a pattern tracks is committed as a small pointer, which names its
content by its SHA-256; the content goes to the Git LFS server of the
remote on *git push*, and comes back on *git checkout* and *git pull*.
*git*(1) runs *git-lfs* as the filter of the tracked paths, and as the
hooks that push their content.

*git lfs install* sets the filter up once in *~/.gitconfig*; *git lfs
track* _pattern_ tracks the paths a pattern matches, in the repository's
*.gitattributes*, which is committed with them. *git lfs ls-files* lists
the tracked files of the current commit.

Every command has its own manual, which *git lfs help* _command_ prints:
*git lfs help* lists them. It comes in the bundle *com.git-lfs.git-lfs*
of the Dukovo catalog, and runs with the access of whoever runs it.

# COMMANDS

*install*, *uninstall*
	Set Git LFS up in *~/.gitconfig*, or in the repository with
	*--local*, and take it away again.

*track* [_pattern_ ...], *untrack* _pattern_ ...
	List the tracked patterns, track the paths a pattern matches, or
	stop.

*ls-files*, *status*
	The tracked files of a commit; what is staged and changed.

*fetch*, *pull*, *push*, *checkout*
	Fetch the content of tracked files from the server, and write it
	into the working tree; send it to the server.

*migrate*
	Rewrite history, so that the files a pattern matches become tracked
	files, or tracked files plain ones again.

*lock*, *unlock*, *locks*
	Lock files on a server that keeps locks, so that only one person
	changes them.

*prune*, *fsck*, *dedup*
	Remove local content that is no longer needed; check it; share it
	with the working tree where the filesystem can.

*env*, *logs*, *version*
	The settings Git LFS uses; the logs of its crashes; its version.

*pointer*, *clean*, *smudge*, *filter-process*, *post-checkout*,
*post-commit*, *post-merge*, *pre-push*, *merge-driver*, *standalone-file*
	The plumbing git runs: filters, hooks and transfer agents.

# EXAMPLES

Track the disk images of a repository, and commit one:

```
git lfs install
git lfs track "*.iso"
git add .gitattributes disk.iso
git commit -m "The installer's image"
```

# ON DUKOVO

Its messages are in English: the translations are not built in.

# SEE ALSO

*git*(1), *gitattributes*(5), https://git-lfs.com
