// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the encrypted-writers boot test runs: threads that write a disk raw
// at once, 1 MiB at a time, each to MiBs of its own among the disk's first
// SPAN_MIB, and read each back (ADR 0976). A write's words tell its place
// and its round, so that one that lands elsewhere, or is sent from memory
// that something else took meanwhile, is seen. Every second round writes
// from the middle of a page, so that the first and the last page go out in
// part. A write that fails is counted and not read back.
//
//   diskwrite DEVICE THREADS SPAN_MIB ROUNDS

#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define CHUNK ((size_t)1 << 20)
#define WORDS (CHUNK / sizeof(uint64_t))
// From one word to the next: the test looks for it on the disk, where
// nothing plain may be.
#define STEP UINT64_C(0x9e3779b97f4a7c15)

static int disk;
static unsigned threads, span, rounds;
static atomic_uint failed;

static void stop(const char *what, unsigned at, unsigned round) {
	printf("diskwrite: %s at %u MiB in round %u: %s\n", what, at, round, strerror(errno));
	fflush(stdout);
	exit(1);
}

static uint64_t first_word(unsigned at, unsigned round) {
	return ((uint64_t)at << 32 | (round + 1)) * UINT64_C(0xff51afd7ed558ccd);
}

static int is_filled(const uint64_t *words, uint64_t first) {
	for(size_t n = 0; n < WORDS; n++)
		if(words[n] != first + n * STEP)
			return 0;
	return 1;
}

// Writes MiB `at`, which must leave the memory as it is, and reads it back.
static void write_mib(uint64_t *words, unsigned at, unsigned round) {
	off_t place = (off_t)at * (off_t)CHUNK;
	uint64_t first = first_word(at, round);
	for(size_t n = 0; n < WORDS; n++)
		words[n] = first + n * STEP;
	errno = 0;
	int whole = pwrite(disk, words, CHUNK, place) == (ssize_t)CHUNK;
	if(!is_filled(words, first))
		stop("a write changed the memory it came from", at, round);
	if(!whole) {
		atomic_fetch_add(&failed, 1);
		return;
	}
	memset(words, 0, CHUNK);
	if(pread(disk, words, CHUNK, place) != (ssize_t)CHUNK)
		stop("a read failed", at, round);
	if(!is_filled(words, first))
		stop("something else was read back", at, round);
}

static void *writer(void *arg) {
	void *memory;
	if(posix_memalign(&memory, 4096, CHUNK + 4096))
		stop("no memory", 0, 0);
	for(unsigned round = 0; round < rounds; round++) {
		uint64_t *words = (uint64_t *)((char *)memory + (round % 2 ? 2048 : 0));
		for(unsigned at = (unsigned)(uintptr_t)arg; at < span; at += threads)
			write_mib(words, at, round);
	}
	free(memory);
	return NULL;
}

int main(int argc, char **argv) {
	pthread_t running[64];
	if(argc == 5) {
		threads = (unsigned)atoi(argv[2]);
		span = (unsigned)atoi(argv[3]);
		rounds = (unsigned)atoi(argv[4]);
	}
	if(!threads || threads > sizeof running / sizeof *running || !span || !rounds) {
		printf("usage: diskwrite DEVICE THREADS SPAN_MIB ROUNDS, with up to 64 threads\n");
		return 2;
	}
	disk = open(argv[1], O_RDWR | O_CLOEXEC);
	if(disk < 0) {
		printf("diskwrite: %s: %s\n", argv[1], strerror(errno));
		return 1;
	}
	for(unsigned n = 0; n < threads; n++) {
		errno = pthread_create(&running[n], NULL, writer, (void *)(uintptr_t)n);
		if(errno)
			stop("no thread", n, 0);
	}
	for(unsigned n = 0; n < threads; n++)
		pthread_join(running[n], NULL);
	printf("diskwrite: %s read back as written, %u writes failed\n", argv[1], atomic_load(&failed));
	return 0;
}
