<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1480. Git that the system runs by itself starts no program a repository names

- Status: Accepted
- Date: 2027-01-01

## Context

Nukesh asks `git` for what it shows of a repository: the counts in the
prompt, Tab's words, the commit sheet and Alt+E's account (ADR 0288).
`ls --git` asks it for each file's letters (ADR 0441). The person has
given no git command for any of these.

A repository's settings can name programs for git to start: a file
watcher, filters, diff programs, the program that checks signatures, and
those that reach another computer. They are there for the person's work
with the repository, and a count in a prompt is no such work. ADR 0441
turned the watcher off for `ls --git` and left git's other settings as
they are.

## Decision

**A git that Nukesh or `ls` runs by itself starts no program that a
repository's settings name.** Git commands that the person runs are as
they were.

- The watcher is off (`core.fsmonitor=false`), and so are the check of
  signatures in lists of commits (`log.showSignature=false`) and the
  fetch of objects that a partial clone left out (`GIT_NO_LAZY_FETCH`).
  Such a clone's renames show as a file gone and one new, since git
  compares their contents.
- The index is never written (`--no-optional-locks`), so no hook runs.
- **Every filter is off.** They have names of the repository's choosing,
  and git has no option for all of them. Before `git status` or `git
  diff`, `git config --list` names the settings in force, and each filter
  there is given empty programs for the run. The person's own go too: Git
  LFS's takes names of programs (`lfs.extension`) from the repository.
- Both runs are in the same folder with the same work tree, so that they
  read the same settings, and the first is right before the second each
  time. The prompt waits for it `[git] status-wait` at most, or a tenth of
  a second if that is longer, and shows no counts where it takes more.
- A repository with more than 100 filters has no counts and no letters.
  The prompt has none either beside a `.git` whose repository has no
  files (`core.bare`) or has them in another folder (`core.worktree`).
- The staged changes that Nebix drafts a commit's subject from are git's
  own diff (`--no-ext-diff`, `--no-textconv`).
- A submodule has settings of its own, so `ls --git`, as the prompt does,
  counts one as changed only when it is at another commit.
- **No run of Nukesh's goes on for ever.** A setting can also name a pipe
  or a device (`core.excludesFile`, `core.attributesFile`, `include.path`),
  and git waits there for what never comes. A question that Tab or Alt+E
  asks has two seconds, and a `git status` that went on behind the prompts
  a minute. Then git and all that it started are ended, as they are when
  the shell ends, and the shell goes on without the hint. Nukesh itself
  reads only regular files of a repository.

Names that a repository holds are words for git and never options
(`--end-of-options`), are quoted in a command that Nukesh suggests or
that Tab completes, and are shown as `$'...'` if they hold control
characters.

## Consequences

- A prompt in a repository starts git twice. The first run reads only the
  settings and takes about a millisecond.
- A file that only a filter would find unchanged counts as changed until
  a `git status` of the person's has looked at it: one that `touch` gave a
  new time, or a large file under Git LFS right after a clone. Giving Git
  LFS's files back their place is deferred (`docs/deferred.md`).
- `ls --git` no longer marks a submodule for changes inside it.
- A new version of git may bring settings that name programs. The tests
  in `nukesh/src/git.rs` and the `ls-views` boot test hold one of each
  kind known now; an update of the port looks at git's release notes for
  others.

## Alternatives considered

- **Only what can be read without git.** The prompt would show the branch
  and no counts, and ADR 0288 says why Nukesh doesn't count by itself.
- **Leaving the person's own filters on.** Git LFS's counts would be right
  at once, but it starts the programs that a repository's `lfs.extension`
  names, and other filters may do the like.
- **Running git where it can start no program at all.** Each run would
  need a limit of its own, which would stand beside these rules and not
  replace them: git fails where it can't start a filter it was told to
  use.
- **Reading the repository's settings in Nukesh** to save the first run of
  git. It would have to find the same repository and read the same files
  by the same rules as git, included ones too, and a difference would
  leave a filter on.
- **Asking once for each repository whether its programs may run.** A
  question on entering a folder is much for a count, and the counts are
  right without the programs in nearly every repository.
