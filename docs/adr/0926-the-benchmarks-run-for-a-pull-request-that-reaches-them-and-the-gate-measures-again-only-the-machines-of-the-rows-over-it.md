<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0926. The benchmarks run for a pull request that reaches them, and the gate measures again only the machines of the rows over it

- Status: Accepted; amends [0107](0107-the-gate-is-parity-and-measures-again.md)
- Date: 2026-12-06

## Context

CI's Linux parity job (ADR 0039) took 38 minutes at the median over the
193 runs from 2026-11-22 to 2026-12-06, more than 50 minutes in 58 of
them and up to 111. In 31 of them a second job ran the gate again on
another runner (ADR 0559), for 34 minutes at the median.

One run of `ob bench` boots three machines on Radix's side and then
Linux's virtual machine. In the job of dukovo#769 on 2026-12-06 they
took 23 seconds (`selftest=bench`), 2 minutes 18 seconds (the POSIX
benchmarks), 4 minutes 55 seconds (the Linux program's rows under
`linux run`) and 2 minutes 30 seconds (Linux): 10 minutes a run. Of the
Linux program's 4 minutes 55 seconds, 4 minutes went on building the
kernel and the programs again and packing the catalog's bundles before
the machine booted, in every run, though nothing had changed since
`ob bench` built them. The machine of the container rows that pull
request adds to the first run did the same.

While a row is over the gate after three runs, ADR 0107 boots every
machine again, up to six more times. The rows over were nearly always
the POSIX benchmarks' disk and Btrfs rows, and a few of `selftest=bench`'s;
the Linux program's rows are reported and not gated, so booting their
machine again never helps the gate. Of the jobs with a row over after
three runs, at least 4 came under in the next two runs, 8 in the two
after those and 1 in the ninth, while 30 stayed over in all nine and
went to the second runner, where 21 of the 31 second runs passed: a
host that slows one side of a row slows it in every run on that machine.

Every pull request that changes code ran the job and the instruction
budgets (ADR 0045), including one whose changes only the boot tests that
name them read, such as a desktop program or a lab test, which cannot
move a row.

## Decision

- **`ob bench` builds once.** A machine that boots as the boot tests
  do, such as the Linux program's, boots the kernel and programs
  `ob bench` built, and the bundles it installs are packed once, before
  the first run.
- **A run after the first three boots only the machines of the rows
  over the gate.** `ob bench` notes which machine measures each of
  Radix's rows. A further run boots the machines that measure a row over
  the gate, or every machine of a run when such a row has no number on
  Radix's side to say which, and then Linux's virtual machine. Linux's
  numbers from that run count only for the rows whose machine it booted
  on Radix's side, so both sides of every row have had the same runs.
- **`MORE_RUNS` is four.** A row still over after seven runs goes to the
  second runner when it is within `CLOSE_RATIO`, as after nine before,
  and fails otherwise. The scaling gate (ADR 0409) keeps six further
  runs of its own: it has no second runner, and a run of it takes half a
  minute.
- **A pull request runs the benchmarks when its changes reach them.**
  `ob bench --affected <commit>` says whether they do, and why for each
  file, with the rules of the boot tests' selection (ADR 0421): a file of
  the core every boot stands on, or one no boot test names, reaches
  them, and so does one of `BENCH` in `tools/xtask/src/test/affected.rs`,
  which lists the programs that print the rows, the ports and Linux
  layer of the rows reported, the parts of ob only the benchmark jobs
  run, and the lab's net boot that the parity job checks. Writing, the
  lab's tests, a boot test's own file and a file only the boot tests
  that name it read do not. CI's scope job asks on a pull request, and
  the parity and instruction jobs run when the answer is yes; main and
  every other event run them always.

## Consequences

- A run takes about 6 minutes, and a further run for a POSIX row about
  5 (its machine and Linux's). With the 16 minutes of setup and build
  before the first run and the 3 of the host's rows and the scaling
  gate after the last, a job with no row over takes about 40 minutes
  instead of 56, and one that runs to the last further run about 60
  instead of 116. The second runner's job shrinks the same way.
- A row is held exactly as before when no row is over. When one is, the
  rows of its machine get the further runs, and the other machines' rows
  keep the three runs they passed in, on both sides, as when no row is
  over. A further run no longer gives those rows a second chance to show
  a loss they hid in their first three; the next run of the gate, on
  another commit or runner, does, as for any row at parity.
- Fewer further runs never pass a row that more would have failed: a
  row that would have come under in the eighth or ninth run now goes to
  the second runner (1 in 43 did), and one further over than
  `CLOSE_RATIO` fails sooner.
- A pull request that reaches no row gets no numbers; the run of main
  after it merges measures it. Few pull requests are such today: 3 of
  the last 46 merges to main. A row that comes to depend on a program
  only boot tests name needs that program's path in `BENCH`, or a pull
  request changing the program will not run the row.
- The Linux virtual machine still measures every row in every run, two
  and a quarter minutes of each further run. Running only a machine's
  rows there would measure Linux in another state than its first three
  runs did.
