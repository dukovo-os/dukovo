<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# DukUI's speed on real machines

What DukUI's three test apps took in the lab, beside the same apps written
with GTK 4, Qt 6 Widgets and Electron on the same machine
([handbook](../../handbook/src/dukui-speed.md), ADR 1050). There is one file
for each class of machine, and each release measures again and writes its
numbers over the last, so the numbers of a release are those its tag has.

```sh
./ob bench --dukui --keep office-desktop LOG...  # from the logs of the lab's runs
./ob bench --dukui --since v1.4.0                # how each number moved since
```

`LOG` is a log of the lab's test `dukui/speed`, or of the other toolkits' kit
(`./ob twins`) on that machine. Give every log that was made with the
release's build. A file is named by the machine's public label, as those of
`docs/performance/` are, and never names its maker, model or host name.
The numbers are kept under the version and the commit of the checkout, so
run `--keep` in a checkout of what the logs measured.

## The format

JSON, UTF-8.

| Field | What it holds |
| --- | --- |
| `format` | `"dukovo-dukui-speed/1"` |
| `measured` | The date the numbers were kept, `YYYY-MM-DD`, in UTC |
| `version`, `commit` | What was measured |
| `rows` | Each row's numbers by name. Another toolkit's row ends with its name: `typing.gtk`, `typing.qt`, `typing.electron` |
| `failed` | Each row that a run could not measure, with every reason. Left out when there is none |

A number is its `unit` (`ns`, `KiB`, `bytes` or `times`) and `runs`, what
each run said, in order. `--since` compares their medians.
