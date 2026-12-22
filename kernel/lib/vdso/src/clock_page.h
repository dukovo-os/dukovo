/*
 * SPDX-FileCopyrightText: 2026 The Dukovo contributors
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 *
 * The clock page as the vDSO reads it (ADR 0616): the layout of
 * radix_hal::clock::ClockPage, which the kernel writes. Both sides check
 * the offsets: the Rust with const assertions, this file with the static
 * ones below.
 *
 * The clock offsets page below it (ADR 0956) is radix_vdso's
 * offsets_page: how far the clocks of the program's number space are from
 * the machine's, written before any program maps the page and never
 * changed after, so it is read without a sequence count.
 */

#ifndef DUKOVO_CLOCK_PAGE_H
#define DUKOVO_CLOCK_PAGE_H

#include <stddef.h>
#include <stdint.h>

/* Programs may read the counter the monotonic clock runs on. */
#define DUKOVO_CLOCK_COUNTER (UINT64_C(1) << 0)
/* A program reads its CPU's number with RDPID. */
#define DUKOVO_CLOCK_CPU_RDPID (UINT64_C(1) << 1)
/* A program reads its CPU's number with RDTSCP. */
#define DUKOVO_CLOCK_CPU_RDTSCP (UINT64_C(1) << 2)

/*
 * How far a slew moves the time of day each second, in nanoseconds
 * (radix_hal::clock::SLEW_RATE_NS): a slew has moved it by at most the
 * time since it started divided by this.
 */
#define DUKOVO_SLEW_DIVISOR (UINT64_C(1000000000) / UINT64_C(500000))

struct dukovo_clock_page {
	/* Odd while the kernel writes the page. */
	uint64_t sequence;
	/* The counter's value when the monotonic clock read 0. */
	uint64_t counter_start;
	/* Nanoseconds per tick of the counter, times 2^32. */
	uint64_t ns_per_tick;
	/* DUKOVO_CLOCK_* */
	uint64_t flags;
	/* Whether the time of day is known: 0 or 1. */
	uint64_t wall_known;
	/* Nanoseconds since 1970 when the monotonic clock read 0, before
	 * the slew. */
	int64_t wall_offset;
	/* When the slew started, on the monotonic clock. */
	uint64_t wall_slew_start;
	/* How far the slew moves the time of day in all. */
	int64_t wall_slew;
	/* For how long the monotonic clock has stood still, while the machine
	 * slept (ADR 1181): what the boot time clock is ahead of it. */
	uint64_t stood;
};

struct dukovo_clock_offsets {
	/* Added to CLOCK_MONOTONIC and its raw and coarse forms. */
	int64_t monotonic_ns;
	/* Added to CLOCK_BOOTTIME. */
	int64_t boottime_ns;
};

_Static_assert(offsetof(struct dukovo_clock_page, sequence) == 0, "layout");
_Static_assert(offsetof(struct dukovo_clock_page, counter_start) == 8, "layout");
_Static_assert(offsetof(struct dukovo_clock_page, ns_per_tick) == 16, "layout");
_Static_assert(offsetof(struct dukovo_clock_page, flags) == 24, "layout");
_Static_assert(offsetof(struct dukovo_clock_page, wall_known) == 32, "layout");
_Static_assert(offsetof(struct dukovo_clock_page, wall_offset) == 40, "layout");
_Static_assert(offsetof(struct dukovo_clock_page, wall_slew_start) == 48, "layout");
_Static_assert(offsetof(struct dukovo_clock_page, wall_slew) == 56, "layout");
_Static_assert(offsetof(struct dukovo_clock_page, stood) == 64, "layout");
_Static_assert(offsetof(struct dukovo_clock_offsets, monotonic_ns) == 0, "layout");
_Static_assert(offsetof(struct dukovo_clock_offsets, boottime_ns) == 8, "layout");

#endif
