#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""Writes the data file of DukUI's emoji and symbols picker.

Run it with `python3 -I tools/dukui/emoji.py [OUTPUT]`. It downloads, at
pinned commits and with each file's SHA-256 checked, Unicode's
`emoji-test.txt` and `UnicodeData.txt` (Unicode 16.0, from
unicode-org/unicodetools) and CLDR 47's `annotations` and
`annotationsDerived` in English and in each other language of the system
(from unicode-org/cldr-json), and writes
`userspace/programs/dukui/dukui/data/emoji/en.txt` unless OUTPUT names
another file, and beside it `LANGUAGE.txt` with the names and keywords of
the entries in that language. The files are compiled into DukUI (`dukui/src/emoji/data.rs`
reads it and documents its format).

The downloads go into a new directory under the system's temporary
directory, which is removed at the end. A file whose hash differs from
the pinned one is never read: raising a pin is a change to this file.
"""

import hashlib
import json
import re
import sys
import tempfile
import urllib.request
from pathlib import Path

TOOLS = "https://raw.githubusercontent.com/unicode-org/unicodetools"
TOOLS_COMMIT = "addf0c992050b10a0bfe8647f90fcc8fdbfe71fc"  # tag final-16.0-20240912
CLDR = "https://raw.githubusercontent.com/unicode-org/cldr-json"
CLDR_COMMIT = "16f6b8578ba5fe98959034706f337674f816fc3f"  # tag 47.0.0

SOURCES = {
    "emoji-test.txt": (
        f"{TOOLS}/{TOOLS_COMMIT}/unicodetools/data/emoji/dev/emoji-test.txt",
        "24f0c534e86cf142e2496953e8f0e46a3e702392911eddcd29c6cced85139697",
    ),
    "UnicodeData.txt": (
        f"{TOOLS}/{TOOLS_COMMIT}/unicodetools/data/ucd/dev/UnicodeData.txt",
        "ff58e5823bd095166564a006e47d111130813dcf8bf234ef79fa51a870edb48f",
    ),
    "annotations.json": (
        f"{CLDR}/{CLDR_COMMIT}/cldr-json/cldr-annotations-full/annotations/en/annotations.json",
        "2405d3f2e4c5812a4faf93d965630246269e0177ce907d863c7d6bb197e957c1",
    ),
    "annotationsDerived.json": (
        f"{CLDR}/{CLDR_COMMIT}/cldr-json/cldr-annotations-derived-full/"
        "annotationsDerived/en/annotations.json",
        "8ebc16e27adf6c555c9ce467335cee8fc9416e5d8646a91bd4eacbb450ebee22",
    ),
    "de.json": (
        f"{CLDR}/{CLDR_COMMIT}/cldr-json/cldr-annotations-full/annotations/de/annotations.json",
        "1071d9ccbcad11b9c02f05fa5a2d5f42feddb0cb177d20132e40ac988d14c3af",
    ),
    "deDerived.json": (
        f"{CLDR}/{CLDR_COMMIT}/cldr-json/cldr-annotations-derived-full/"
        "annotationsDerived/de/annotations.json",
        "5ee716dda7bba385b709752c4ab33cc72da2654a17aa2b809a3941ca3875121f",
    ),
}

# The languages of the system besides English, whose names DukUI's picker
# carries too: those DukUI has words in (dukui/i18n).
LANGUAGES = ["de"]

DEFAULT_OUTPUT = (
    Path(__file__).resolve().parents[2]
    / "userspace/programs/dukui/dukui/data/emoji/en.txt"
)

# emoji-test.txt's groups, by the key the data file and the picker's
# messages (`dukui-emoji-group-KEY`) name them with. The "Component" group
# holds the skin tones and hair, which the picker offers no other way.
GROUPS = {
    "Smileys & Emotion": "smileys",
    "People & Body": "people",
    "Animals & Nature": "animals",
    "Food & Drink": "food",
    "Travel & Places": "travel",
    "Activities": "activities",
    "Objects": "objects",
    "Symbols": "symbols",
    "Flags": "flags",
}

TONES = "\U0001F3FB\U0001F3FC\U0001F3FD\U0001F3FE\U0001F3FF"
VARIATION = "\ufe0f"

# The groups of symbols the picker holds besides emoji, in its order.
SYMBOL_GROUPS = ["arrows", "math", "currency", "punctuation", "letters"]

# The scripts whose letters with marks the picker offers.
MARKED_SCRIPTS = ("LATIN ", "GREEK ", "CYRILLIC ")


def fetch(directory):
    """Downloads every source into `directory` and checks its hash."""
    for name, (url, expected) in SOURCES.items():
        target = directory / name
        try:
            with urllib.request.urlopen(url, timeout=60) as reply:
                target.write_bytes(reply.read())
        except OSError as error:
            sys.exit(f"{name} could not be downloaded from {url}: {error}")
        found = hashlib.sha256(target.read_bytes()).hexdigest()
        if found != expected:
            sys.exit(f"{name} from {url} has SHA-256 {found}, not the pinned {expected}")


def plain(text):
    """`text` without variation selectors, which annotations leave out."""
    return text.replace(VARIATION, "")


def read_annotations(*paths):
    """Each annotated sequence's name and keywords, by its plain sequence."""
    found = {}
    for path in paths:
        table = json.loads(path.read_text(encoding="utf-8"))
        for outer in table.values():
            for sequence, words in outer["annotations"].items():
                found.setdefault(plain(sequence), words)
    return found


def checked(text, what):
    """`text`, which must not hold what the file's separators are."""
    if any(mark in text for mark in "\t\n;"):
        sys.exit(f"{what} holds a tab, a newline or a semicolon: {text!r}")
    return text


def describe(sequence, spoken, annotations):
    """The name and keywords of `sequence`: CLDR's, else emoji-test's."""
    words = annotations.get(plain(sequence))
    if words is None:
        return checked(spoken, sequence), []
    name = checked(words["tts"][0], sequence)
    keywords = [checked(word, sequence) for word in words.get("default", [])]
    return name, keywords


def tone_of(sequence):
    """The tone, 0 to 4, that every modifier of `sequence` has, or None when
    it has none or they differ."""
    marks = {TONES.index(letter) for letter in sequence if letter in TONES}
    return marks.pop() if len(marks) == 1 else None


def read_emoji(path, annotations):
    """The emoji of emoji-test.txt as (group, sequence, name, keywords,
    tones) in the file's order, a base emoji with its five same-tone
    variants and no entry of its own for them."""
    entries = []
    by_base = {}
    group = None
    line_form = re.compile(r"^([0-9A-F ]+?)\s*;\s*fully-qualified\s*#\s*\S+\s+E\S+\s+(.*)$")
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("# group: "):
            group = GROUPS.get(line[len("# group: "):])
            continue
        found = line_form.match(line)
        if not found or group is None:
            continue
        sequence = "".join(chr(int(code, 16)) for code in found.group(1).split())
        if any(letter in TONES for letter in sequence):
            base = plain("".join(letter for letter in sequence if letter not in TONES))
            tone = tone_of(sequence)
            if tone is not None:
                by_base[base][tone] = sequence
            continue
        name, keywords = describe(sequence, found.group(2), annotations)
        tones = [None] * 5
        by_base[plain(sequence)] = tones
        entries.append((group, sequence, name, keywords, tones))
    for entry in entries:
        tones = entry[4]
        if any(tone is not None for tone in tones) and None in tones:
            sys.exit(f"{entry[1]} has some of its same-tone variants but not all")
    return [(g, s, n, k, t if t[0] else []) for (g, s, n, k, t) in entries]


def read_symbols(path, annotations, emoji):
    """The symbols of UnicodeData.txt the picker holds, as (group,
    character, name, keywords), each group in code point order."""
    taken = {plain(sequence) for _, sequence, *_ in emoji}
    found = {group: [] for group in SYMBOL_GROUPS}
    for line in path.read_text(encoding="utf-8").splitlines():
        fields = line.split(";")
        code, name, category, decomposition = fields[0], fields[1], fields[2], fields[5]
        if name.startswith("<"):
            continue
        character = chr(int(code, 16))
        if character in taken:
            continue
        group = symbol_group(name, category, decomposition)
        if group is None:
            continue
        words = annotations.get(character, {})
        keywords = [checked(word, name) for word in words.get("default", [])]
        found[group].append((group, character, checked(name.lower(), name), keywords))
    return [symbol for group in SYMBOL_GROUPS for symbol in found[group]]


def symbol_group(name, category, decomposition):
    """Which group of symbols a character belongs to, if any."""
    if category[0] == "S" and "ARROW" in name:
        return "arrows"
    if category == "Sm":
        return "math"
    if category == "Sc":
        return "currency"
    if category[0] == "P":
        return "punctuation"
    marked = decomposition and not decomposition.startswith("<")
    if category in ("Lu", "Ll", "Lt") and marked and name.startswith(MARKED_SCRIPTS):
        return "letters"
    return None


def render(emoji, symbols):
    """The data file's text."""
    lines = [
        "# Emoji and symbols of DukUI's picker (tools/dukui/emoji.py writes this file).",
        "# Emoji: emoji-test.txt, Unicode 16.0, with the names and keywords of CLDR 47's",
        "# English annotations. Symbols: UnicodeData.txt, Unicode 16.0.",
        "# Copyright © 1991-2024 Unicode, Inc. Distributed under the Unicode License v3.",
        "# Format: dukui/src/emoji/data.rs.",
    ]
    group = None
    for entry_group, sequence, name, keywords, *tones in emoji + symbols:
        if entry_group != group:
            group = entry_group
            lines.append(f"@{group}")
        fields = [sequence, name, ";".join(keywords)]
        if tones and tones[0]:
            fields.append(" ".join(tones[0]))
        lines.append("\t".join(fields))
    return "\n".join(lines) + "\n"


def render_names(language, entries, annotations):
    """The text of `LANGUAGE.txt`: the name and keywords of every entry that
    CLDR names in the language, by the entry's plain form."""
    lines = [
        f"# The names and keywords of en.txt's entries in '{language}', from CLDR 47's",
        "# annotations (tools/dukui/emoji.py writes this file).",
        "# Copyright © 1991-2024 Unicode, Inc. Distributed under the Unicode License v3.",
        "# Format: dukui/src/emoji/data.rs.",
    ]
    for _, sequence, *_ in entries:
        words = annotations.get(plain(sequence))
        if words is None or "tts" not in words:
            continue
        name = checked(words["tts"][0], sequence)
        keywords = [checked(word, sequence) for word in words.get("default", [])]
        lines.append("\t".join([sequence, name, ";".join(keywords)]))
    return "\n".join(lines) + "\n"


def main():
    output = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_OUTPUT
    with tempfile.TemporaryDirectory(prefix="dukui-emoji-") as scratch:
        directory = Path(scratch)
        fetch(directory)
        annotations = read_annotations(
            directory / "annotations.json", directory / "annotationsDerived.json"
        )
        emoji = read_emoji(directory / "emoji-test.txt", annotations)
        symbols = read_symbols(directory / "UnicodeData.txt", annotations, emoji)
        names = {
            language: render_names(
                language,
                emoji + symbols,
                read_annotations(
                    directory / f"{language}.json", directory / f"{language}Derived.json"
                ),
            )
            for language in LANGUAGES
        }
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(render(emoji, symbols), encoding="utf-8")
    for language, text in names.items():
        output.with_name(f"{language}.txt").write_text(text, encoding="utf-8")
    print(f"{output}: {len(emoji)} emoji, {len(symbols)} symbols")


if __name__ == "__main__":
    main()
