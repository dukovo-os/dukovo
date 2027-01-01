# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The words of the System monitor.

app-name = System monitor
monitor-pause = Pause it
    .card = Pause { $program }
monitor-go-on = Go on
    .card = Let { $program } go on
monitor-show = Show it
monitor-query-summary = Read what slows this computer
    .card = what slows this computer, and what its processor, memory, disk, network and heat do now
monitor-query-programs = Read which programs use most
    .card = the names of the ten programs that use most, and what each uses
monitor-looking = Looking at what this computer does
monitor-looking-short = Looking
monitor-fine = Nothing is slowing this computer
monitor-unknown = What this computer does cannot be read
monitor-unknown-more = The kernel gives no numbers. The page on hardware in Help says how to report it.
monitor-disk-by = <b>{ $name }</b> keeps the disk busy
monitor-disk-busy = The disk is busy
monitor-disk-now = { $rate } a second.
monitor-disk-for = { $rate } a second for the last { $time }.
monitor-disk-waits = { $rate } a second for the last { $time }. What else needs the disk is waiting for it.
monitor-processor-by = <b>{ $name }</b> keeps the processor busy
monitor-processor-busy = The processor is busy
monitor-processor-now = { $share } of it is in use.
monitor-processor-for = { $share } of it is in use, for the last { $time }.
monitor-core-by = <b>{ $name }</b> works without a pause
monitor-core-busy = A program works without a pause
monitor-core-more = { $count ->
    [one] It has one core to itself for the last { $time }, and holds up nothing else.
   *[other] It has { $count } cores to itself for the last { $time }, and holds up nothing else.
}
monitor-core-now = { $count ->
    [one] It has one core to itself, and holds up nothing else.
   *[other] It has { $count } cores to itself, and holds up nothing else.
}
monitor-memory-by = <b>{ $name }</b> uses most of the memory, which runs short
monitor-memory-short = The memory runs short
monitor-memory-more = { $left } are left. Close what you do not need.
monitor-network-busy = The network is busy
monitor-network-more = { $rate } a second, as much as the connection can do.
monitor-heat-by = <b>{ $name }</b> makes this computer hot
monitor-hot = This computer is hot
monitor-heat-more = { $now }. At { $limit } it slows down or turns off.
monitor-full = { $drive } is full
monitor-full-more = { $left } are left. Empty the Trash, or move something to another drive.
monitor-main-drive = The main drive
monitor-is-paused = <b>{ $name }</b> is paused
monitor-is-paused-more = It keeps all it has, and does nothing until it goes on.
monitor-processor = Processor
monitor-memory = Memory
monitor-disk = Disk
monitor-network = Network
monitor-heat = Heat
monitor-cores = { $count ->
    [one] 1 core
   *[other] { $count } cores
}
monitor-cores-at = { $count ->
    [one] 1 core, { $speed } GHz
   *[other] { $count } cores, { $speed } GHz
}
monitor-of = of { $total }
monitor-of-swapped = of { $total }, and { $swapped } in swap
monitor-rate = { $size }/s
monitor-up = down, { $size }/s up
monitor-fan = fan at { $turns }
monitor-fan-still = fan stands still
monitor-both = { $one }, { $two }
monitor-no-sensor = No sensor
monitor-no-disk = No disk
monitor-no-network = No network card
monitor-no-number = No number from the kernel
monitor-line = { $part }, the last minute
monitor-most = Who uses most
monitor-of-disk = of the disk
monitor-of-memory = of the memory
monitor-of-processor = of the processor
monitor-paused = Paused
monitor-row = { $name }: { $share } { $of }, { $processor } processor, { $memory } memory
monitor-row-paused = { $name }: paused, { $memory } memory
monitor-each-second = Each second
monitor-on = Since the start: { $time }
monitor-minutes = { $count ->
    [one] 1 minute
   *[other] { $count } minutes
}
monitor-hours = { $count ->
    [one] 1 hour
   *[other] { $count } hours
}
monitor-days = { $count ->
    [one] 1 day
   *[other] { $count } days
}
monitor-named-in = { $name } in { $folder }
monitor-named-service = { $name }, a service
monitor-named-unproven = { $name }, from an unknown place
monitor-named-desktop = The desktop
monitor-named-others = Programs of other people
monitor-named-rest = Other programs
monitor-gone = That program has ended.
monitor-not-own = Only a program of your own can be paused.
monitor-refused = The system did not let you pause that program.
