#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""Tests of emoji.py's reading of Unicode's files, on small stand-ins.

Run them with `python3 -I tools/dukui/emoji_test.py`.
"""

import importlib.util
import tempfile
import unittest
from pathlib import Path

# -I leaves this directory off the module path, so the generator is loaded
# by its file.
SPEC = importlib.util.spec_from_file_location("emoji", Path(__file__).with_name("emoji.py"))
emoji = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(emoji)

EMOJI_TEST = """\
# group: Smileys & Emotion
1F600                                       ; fully-qualified     # 😀 E1.0 grinning face
263A FE0F                                   ; fully-qualified     # ☺️ E0.6 smiling face
263A                                        ; unqualified         # ☺ E0.6 smiling face
# group: Component
1F3FB                                       ; component           # 🏻 E1.0 light skin tone
# group: People & Body
1F44B                                       ; fully-qualified     # 👋 E0.6 waving hand
1F44B 1F3FB                                 ; fully-qualified     # 👋🏻 E1.0 waving hand: light skin tone
1F44B 1F3FC                                 ; fully-qualified     # 👋🏼 E1.0 waving hand: medium-light skin tone
1F44B 1F3FD                                 ; fully-qualified     # 👋🏽 E1.0 waving hand: medium skin tone
1F44B 1F3FE                                 ; fully-qualified     # 👋🏾 E1.0 waving hand: medium-dark skin tone
1F44B 1F3FF                                 ; fully-qualified     # 👋🏿 E1.0 waving hand: dark skin tone
1F91D                                       ; fully-qualified     # 🤝 E3.0 handshake
1FAF1 1F3FB 200D 1FAF2 1F3FC                ; fully-qualified     # 🫱🏻‍🫲🏼 E14.0 handshake: light skin tone, medium-light skin tone
"""

ANNOTATIONS = {
    "😀": {"default": ["face", "grin"], "tts": ["grinning face"]},
    "☺": {"default": ["smile"], "tts": ["smiling face"]},
}


class Reading(unittest.TestCase):
    def read(self, text):
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "emoji-test.txt"
            path.write_text(text, encoding="utf-8")
            return emoji.read_emoji(path, ANNOTATIONS)

    def test_only_fully_qualified_emoji_of_a_known_group_are_read(self):
        entries = self.read(EMOJI_TEST)
        self.assertEqual([entry[1] for entry in entries][:2], ["😀", "☺\ufe0f"])
        self.assertNotIn("\U0001F3FB", [entry[1] for entry in entries])

    def test_names_and_keywords_come_from_cldr_with_emoji_tests_name_as_the_fallback(self):
        entries = {entry[1]: entry for entry in self.read(EMOJI_TEST)}
        self.assertEqual(entries["😀"][2:4], ("grinning face", ["face", "grin"]))
        self.assertEqual(entries["☺\ufe0f"][2:4], ("smiling face", ["smile"]))
        self.assertEqual(entries["👋"][2:4], ("waving hand", []))

    def test_same_tone_variants_follow_their_base_in_light_to_dark_order(self):
        entries = {entry[1]: entry for entry in self.read(EMOJI_TEST)}
        self.assertEqual(
            entries["👋"][4],
            ["👋\U0001F3FB", "👋\U0001F3FC", "👋\U0001F3FD", "👋\U0001F3FE", "👋\U0001F3FF"],
        )

    def test_mixed_tone_variants_and_variants_are_not_entries_of_their_own(self):
        entries = self.read(EMOJI_TEST)
        self.assertEqual([entry[1] for entry in entries if "\U0001F3FB" in entry[1]], [])
        self.assertEqual(len(entries), 4)

    def test_a_base_with_only_some_of_its_tones_stops_the_run(self):
        with self.assertRaises(SystemExit):
            self.read(EMOJI_TEST.replace("1F44B 1F3FF", "1F44B 1F3FC"))

    def test_a_keyword_with_a_separator_in_it_stops_the_run(self):
        with self.assertRaises(SystemExit):
            emoji.checked("a;b", "x")


class Symbols(unittest.TestCase):
    def test_a_character_belongs_to_the_group_its_category_and_name_say(self):
        group = emoji.symbol_group
        self.assertEqual(group("RIGHTWARDS ARROW", "Sm", ""), "arrows")
        self.assertEqual(group("PLUS SIGN", "Sm", ""), "math")
        self.assertEqual(group("EURO SIGN", "Sc", ""), "currency")
        self.assertEqual(group("INTERROBANG", "Po", ""), "punctuation")
        self.assertEqual(group("LATIN SMALL LETTER E WITH ACUTE", "Ll", "0065 0301"), "letters")
        self.assertEqual(group("LATIN SMALL LETTER A", "Ll", ""), None)
        self.assertEqual(group("LATIN CAPITAL LIGATURE OE", "Lu", "<compat> 004F 0045"), None)
        self.assertEqual(group("CJK UNIFIED IDEOGRAPH-4E00", "Lo", ""), None)

    def test_symbols_that_are_emoji_are_left_out_and_names_are_lowercase(self):
        data = (
            "00A9;COPYRIGHT SIGN;So;0;ON;;;;;N;;;;;\n"
            "2192;RIGHTWARDS ARROW;Sm;0;ON;;;;;N;;;;;\n"
            "4E00;<CJK Ideograph, First>;Lo;0;L;;;;;N;;;;;\n"
        )
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "UnicodeData.txt"
            path.write_text(data, encoding="utf-8")
            found = emoji.read_symbols(path, {"→": {"default": ["right"]}}, [])
        self.assertEqual(found, [("arrows", "→", "rightwards arrow", ["right"])])


class Rendering(unittest.TestCase):
    def test_a_group_header_comes_once_and_an_entry_is_its_fields_between_tabs(self):
        text = emoji.render(
            [("smileys", "😀", "grinning face", ["face", "grin"], [])],
            [("arrows", "→", "rightwards arrow", [])],
        )
        lines = text.splitlines()
        self.assertEqual(lines[5:], ["@smileys", "😀\tgrinning face\tface;grin", "@arrows", "→\trightwards arrow\t"])


if __name__ == "__main__":
    unittest.main()
