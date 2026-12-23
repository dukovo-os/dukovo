# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds twin-qt into OUT. CXX, CFLAGS, LDFLAGS and PKG_CONFIG are the
# caller's, so that it can be built against another tree. No class here
# declares signals or slots, so Qt's moc is not needed.

OUT ?= build
CXX ?= c++
CFLAGS ?=
PKG_CONFIG ?= pkg-config

SOURCES := main.cpp counter.cpp notes.cpp library.cpp editor.cpp busy.cpp
FLAGS := -std=c++17 -fPIC -O2 -Wall -Wextra -Werror -DQT_NO_DEBUG \
	$(shell $(PKG_CONFIG) --cflags Qt6Widgets)
LIBS := $(shell $(PKG_CONFIG) --libs Qt6Widgets)

$(OUT)/twin-qt: $(SOURCES) twin.h library.h Makefile
	mkdir -p $(OUT)
	$(CXX) $(FLAGS) $(CFLAGS) $(SOURCES) $(LDFLAGS) $(LIBS) -o $@
