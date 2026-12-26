<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# setup-dukovo

Tests, checks, packs and publishes an app for [Dukovo](https://dukovo.org) on GitHub Actions, with the SDK's one command, `dukovo`.

```yaml
steps:
  - uses: actions/checkout@v7
  - uses: dukovo-os/setup-dukovo@v{release}
  - run: dukovo check && dukovo test && dukovo pack
  - uses: dukovo-os/setup-dukovo/report@v{release}
    if: ${{ !cancelled() }}
```

`dukovo new --github` writes this for a new app, with the job that publishes a version when you push its tag and the one that renews the update feed each week. For an app you have already, `dukovo init --github` adds it.

Name a whole release, as above. The tag of one never moves, so your jobs run what they were tested with, and Dependabot offers the next one as a pull request.

## What it does

- It brings `dukovo` to a Linux, macOS or Windows runner and checks it against the SHA-256 this release of the Action holds. `dukovo` then fetches the SDK that `bundle.toml` names, from a signed index.
- It keeps the SDK and the crates you do not change for the next run.
- On Linux it starts a Dukovo for the tests marked `#[dukui::test(machine)]`, if there are any, with the processor's virtualization.
- `setup-dukovo/report` puts a summary on the page of the run: the tests, what the check found, the pictures that differ, what the app asks people for and how its size changed. The package is there to download, so that you can try a pull request: `dukovo run notes-1.3.0-pr12.dkv`.

## Inputs

| Input | What it says | Without it |
| --- | --- | --- |
| `folder` | The app's folder, with its `bundle.toml`. Give the report the same one | The repository's |
| `machine` | `true` or `false`: whether a Dukovo is started for the tests | Looks whether a test wants one |
| `cache` | `false` keeps nothing for the next run and takes nothing of the last. Say it in a job that has your key | `true` |
| `dukovo` | A `dukovo` that is on the runner already | The released one |

## The key you publish with

`dukovo key github` puts your key into the environment `release` of your repository, which only the jobs of tags such as `v1.3.0` and of the main branch reach. The job that has it runs none of your app's code: it signs the package that the job before it made.

The Action is made in the [source tree of Dukovo](https://github.com/dukovo-os/dukovo/tree/main/userspace/programs/sdk/setup-dukovo). Send changes and questions there.
