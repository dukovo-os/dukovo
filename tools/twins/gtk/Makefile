# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds twin-gtk into OUT. CC, CFLAGS, LDFLAGS and PKG_CONFIG are the
# caller's, so that it can be built against another tree.

OUT ?= build
CC ?= cc
CFLAGS ?=
PKG_CONFIG ?= pkg-config

SOURCES := main.c counter.c notes.c library.c editor.c busy.c
FLAGS := -std=gnu17 -O2 -Wall -Wextra -Werror \
	-DGDK_VERSION_MIN_REQUIRED=GDK_VERSION_4_14 \
	$(shell $(PKG_CONFIG) --cflags gtk4)
LIBS := $(shell $(PKG_CONFIG) --libs gtk4)

$(OUT)/twin-gtk: $(SOURCES) twin.h library.h Makefile
	mkdir -p $(OUT)
	$(CC) $(FLAGS) $(CFLAGS) $(SOURCES) $(LDFLAGS) $(LIBS) -o $@
