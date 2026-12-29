#!/usr/bin/python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""Tests of yubikey-piv.py's PIN window, its signing steps and the
commands of Secure Boot's keys, with a scripted pinentry and stand-ins
for the YubiKey: `ob test unit` runs them, and they need neither a
YubiKey nor yubikey-manager. The Secure Boot tests make and check real
keys and certificates, so they need Python's cryptography package; off
CI they are left out without it, and on CI (`GITHUB_ACTIONS`) they
fail."""

import importlib.util
import datetime
import io
import os
import pathlib
import sys
import tempfile
import types
import unittest
from contextlib import redirect_stderr, redirect_stdout
from unittest import mock

try:
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec, padding, rsa
    from cryptography.x509.oid import ExtendedKeyUsageOID, NameOID
except ImportError:
    x509 = None

HERE = pathlib.Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location("yubikey_piv", HERE / "yubikey-piv.py")
piv = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(piv)

# A pinentry that answers as pinentry-gnome3 does, keeps every command it
# was sent, and gives the PINs in its list one a run, or cancels.
FAKE_PINENTRY = """\
import os, sys
log = open(os.environ["FAKE_LOG"], "a")
answers = os.environ["FAKE_PINS"].split(",")
run = sum(1 for line in open(os.environ["FAKE_LOG"]) if line.startswith("GETPIN"))
print("OK Pleased to meet you", flush=True)
for line in sys.stdin:
    line = line.rstrip("\\n")
    log.write(line + "\\n")
    log.flush()
    if line == "GETPIN":
        answer = answers[min(run, len(answers) - 1)]
        if answer == "CANCEL":
            print("ERR 83886179 Operation cancelled <Pinentry>", flush=True)
            continue
        print("# a comment", flush=True)
        print("S PROGRESS 1", flush=True)
        print("D " + answer, flush=True)
    if line == "BYE":
        print("OK closing connection", flush=True)
        break
    print("OK", flush=True)
"""


class InvalidPinError(Exception):
    def __init__(self, attempts_remaining):
        super().__init__("wrong PIN")
        self.attempts_remaining = attempts_remaining


class NotSupportedError(Exception):
    pass


class ApduError(Exception):
    """An answer of the YubiKey other than success, as yubikit raises it."""

    def __init__(self, sw):
        super().__init__(f"APDU error: SW=0x{sw:04x}")
        self.sw = sw


class CardReset(Exception):
    """What pyscard raises for a connection whose card was reset."""


class FakeYubiKey:
    """A YubiKey whose PIN is 123456, with three tries, and keys in no
    slot: it signs with any, and keeps which."""

    def __init__(self):
        self.tries = 3
        self.pins = []
        self.slots = []

    def namespace(self):
        key = self

        class Session:
            def __init__(self, conn):
                pass

            def verify_pin(self, pin):
                key.pins.append(pin)
                if pin != "123456":
                    key.tries -= 1
                    raise InvalidPinError(key.tries)
                key.tries = 3

            def sign(self, slot, key_type, message, hash_):
                key.slots.append(slot)
                return b"\x30\x01" + message[:1]

            def get_slot_metadata(self, slot):
                raise ApduError(0x6A88)

        class Device:
            def open_connection(self, kind):
                return mock.MagicMock(__enter__=lambda s: s, __exit__=lambda s, *a: False)

        return types.SimpleNamespace(
            list_all_devices=lambda: [(Device(), types.SimpleNamespace(serial=7))],
            SmartCardConnection=object, PivSession=Session, InvalidPinError=InvalidPinError,
            SLOT=lambda number: number,
            KEY_TYPE=types.SimpleNamespace(ECCP256="p256"),
            hashes=types.SimpleNamespace(SHA256=lambda: None),
            NotSupportedError=NotSupportedError,
        )


class PinentryTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        folder = pathlib.Path(self.dir.name)
        self.program = folder / "pinentry"
        self.program.write_text(f"#!{sys.executable}\n" + FAKE_PINENTRY)
        self.program.chmod(0o755)
        self.log = folder / "log"
        self.log.write_text("")

    def environment(self, pins):
        return mock.patch.dict(os.environ, {
            "FAKE_LOG": str(self.log), "FAKE_PINS": ",".join(pins),
            "DUKOVO_PINENTRY": str(self.program),
        })

    def sent(self):
        return self.log.read_text().splitlines()

    def test_escaping_round_trips(self):
        text = "100% sure\nline two\r"
        escaped = piv.assuan_escape(text)
        self.assertEqual(escaped, "100%25 sure%0Aline two%0D")
        self.assertEqual(piv.assuan_unescape(escaped.encode()).decode(), text)

    def test_the_window_gives_the_pin_unescaped(self):
        with self.environment(["12%2534a6"]):
            pin = piv.pin_by_pinentry(piv.pinentry_program(), 7)
        self.assertEqual(pin, "12%34a6")
        sent = self.sent()
        self.assertIn("SETPROMPT PIN:", sent)
        self.assertTrue(any(line.startswith("SETDESC ") and "%0A" in line for line in sent))
        self.assertFalse(any(line.startswith("SETERROR") for line in sent))
        self.assertEqual(sent[-2:], ["GETPIN", "BYE"])

    def test_a_closed_window_stops_signing(self):
        with self.environment(["CANCEL"]), self.assertRaises(SystemExit) as stop:
            piv.pin_by_pinentry(piv.pinentry_program(), 7)
        self.assertIn("no PIN was given", str(stop.exception))

    def test_the_program_comes_from_the_environment(self):
        with mock.patch.dict(os.environ, {"DUKOVO_PINENTRY": "1"}):
            self.assertEqual(piv.pinentry_program(), "pinentry")
        with mock.patch.dict(os.environ, {"DUKOVO_PINENTRY": ""}):
            self.assertEqual(piv.pinentry_program(), "pinentry")
        with mock.patch.dict(os.environ, {"DUKOVO_PINENTRY": "/usr/bin/pinentry-gtk-2"}):
            self.assertEqual(piv.pinentry_program(), "/usr/bin/pinentry-gtk-2")

    def sign(self, pins, slot="9c", given=b"message", count=None, key=None):
        key = key or FakeYubiKey()
        out, err = io.StringIO(), io.StringIO()
        stdin = types.SimpleNamespace(buffer=io.BytesIO(given))
        with self.environment(pins), mock.patch.object(piv, "yubikit", key.namespace), \
                mock.patch.object(sys, "stdin", stdin), redirect_stdout(out), redirect_stderr(err):
            piv.sign(7, slot, count)
        return key, out.getvalue(), err.getvalue()

    def test_signing_asks_again_after_a_wrong_pin(self):
        key, out, err = self.sign(["654321", "123456"])
        self.assertEqual(key.pins, ["654321", "123456"])
        self.assertEqual(key.slots, [0x9C])
        self.assertEqual(out.strip(), "30016d")
        self.assertIn("Touch YubiKey 7 now.", err)
        self.assertIn("SETERROR Wrong PIN: 2 tries left.", self.sent())

    def test_a_pin_of_the_wrong_length_costs_no_try(self):
        key, out, _ = self.sign(["12345", "123456789", "123456"])
        self.assertEqual(key.pins, ["123456"])
        self.assertEqual(out.strip(), "30016d")
        self.assertEqual(self.sent().count("SETERROR A YubiKey's PIN has 6 to 8 characters."), 2)

    def test_signing_stops_when_the_key_has_no_tries_left(self):
        with self.assertRaises(SystemExit) as stop:
            self.sign(["000000"])
        self.assertIn("0 tries left", str(stop.exception))
        self.assertIn("SETERROR Wrong PIN: 1 try left.", self.sent())

    def test_the_system_releases_sign_with_slot_95(self):
        key, out, _ = self.sign(["123456"], slot="95")
        self.assertEqual(key.slots, [0x95])
        self.assertEqual(out.strip(), "30016d")

    def test_several_messages_are_signed_with_one_pin_and_a_touch_each(self):
        given = b"5\nalpha4\nbeta"
        key, out, err = self.sign(["654321", "123456"], given=given, count=2)
        # One PIN window, asked again after the wrong PIN, and one PIN that
        # unlocks the key for both signatures.
        self.assertEqual(key.pins, ["654321", "123456"])
        self.assertEqual(key.slots, [0x9C, 0x9C])
        self.assertEqual(out.splitlines(), ["300161", "300162"])
        self.assertEqual(err.splitlines(), ["Touch YubiKey 7 now (1 of 2).",
                                            "Touch YubiKey 7 now (2 of 2)."])
        self.assertTrue(any(line.startswith("SETDESC ") and "each of its 2 signatures" in line
                            for line in self.sent()))
        _, out, _ = self.sign(["123456"], given=b"0\n", count=1)
        self.assertEqual(out.splitlines(), ["3001"])

    def test_messages_that_are_not_framed_as_said_cost_no_pin(self):
        for given, problem in [
            (b"5alpha", "message 1 of 2 does not start with its length"),
            (b"5\nalpha", "message 2 of 2 does not start with its length"),
            (b"5\nalpha x\nbeta", "message 2 of 2 does not start with its length"),
            (b"5\nalpha9\nbeta", "message 2 of 2 is shorter than its length"),
            (b"5\nalpha4\nbeta!", "more than 2 messages were given"),
            (b"1234567890\n", "message 1 of 2 does not start with its length"),
        ]:
            key = FakeYubiKey()
            with self.assertRaises(SystemExit) as stop:
                self.sign(["123456"], given=given, count=2, key=key)
            self.assertIn(problem, str(stop.exception), given)
            self.assertEqual(key.pins, [], given)
        self.assertNotIn("GETPIN", self.sent())

    def test_the_number_of_messages_is_checked(self):
        for count in ["0", "17", "two", "-1"]:
            with self.assertRaises(SystemExit) as stop:
                piv.main(["sign", "7", "--messages", count])
            self.assertIn("--messages takes a number from 1 to 16", str(stop.exception))
        with self.assertRaises(SystemExit) as stop:
            piv.main(["public", "7", "--messages", "2"])
        self.assertIn("usage:", str(stop.exception))

    def test_an_empty_slot_has_no_public_key(self):
        key = FakeYubiKey()
        with mock.patch.object(piv, "yubikit", key.namespace), \
                self.assertRaises(SystemExit) as stop:
            piv.public(7, "95")
        self.assertIn("slot 95 of YubiKey 7 holds no key", str(stop.exception))

    def test_only_the_four_slots_are_taken(self):
        with self.assertRaises(SystemExit) as stop:
            piv.main(["sign", "7", "9a"])
        self.assertIn("no slot 9a: the slots are 9c, 95, 93, 94", str(stop.exception))


def valid_from_until(certificate):
    """The two ends of a certificate's validity, in UTC, as cryptography
    versions before 42 give them too."""
    if hasattr(certificate, "not_valid_before_utc"):
        return certificate.not_valid_before_utc, certificate.not_valid_after_utc
    utc = datetime.timezone.utc
    return (certificate.not_valid_before.replace(tzinfo=utc),
            certificate.not_valid_after.replace(tzinfo=utc))


class Slot:
    """What a stand-in YubiKey keeps in one PIV slot."""

    def __init__(self, private_key, generated, pin_policy, touch_policy):
        self.private_key = private_key
        self.generated = generated
        self.pin_policy = pin_policy
        self.touch_policy = touch_policy
        self.certificate = None


class Card:
    """A YubiKey that keeps its keys in memory, signs for real, and refuses
    what a YubiKey refuses: a change without the management key, a
    signature without the PIN, and a second signature on a PIN that counts
    once. Its management key is the one kept behind the PIN unless
    `protected` says otherwise."""

    PIN = "123456"

    def __init__(self, serial, protected=True):
        self.serial = serial
        self.protected = protected
        self.management_key = os.urandom(24)
        self.slots = {}
        self.pin_verified = False
        self.managed = False
        self.signed = []
        self.tries = 3
        self.resets = 0

    def reset(self):
        """Powers the card down and up, which ends every open session."""
        self.pin_verified = False
        self.managed = False
        self.resets += 1

    def put(self, slot, key, generated, pin_policy="ONCE", touch_policy="ALWAYS"):
        self.slots[slot] = Slot(key, generated, pin_policy, touch_policy)

    def require_management_key(self):
        if not self.managed:
            raise RuntimeError("SW=0x6982: the management key is not authenticated")


class Session:
    def __init__(self, card):
        self.opened = card
        self.resets = card.resets

    @property
    def card(self):
        """The card, while the connection to it holds."""
        if self.opened.resets != self.resets:
            raise CardReset("Failed to transmit with protocol T1. Card was reset.")
        return self.opened

    def verify_pin(self, pin):
        if pin != Card.PIN:
            self.card.tries -= 1
            raise InvalidPinError(self.card.tries)
        self.card.pin_verified = True

    def authenticate(self, key_type, key):
        assert key_type == "aes192"
        if key != self.card.management_key:
            raise RuntimeError("wrong management key")
        self.card.managed = True

    def get_management_key_metadata(self):
        return types.SimpleNamespace(key_type="aes192")

    def get_slot_metadata(self, slot):
        held = self.card.slots.get(slot)
        if held is None:
            raise ApduError(0x6A88)
        return types.SimpleNamespace(
            key_type="RSA2048" if isinstance(held.private_key, rsa.RSAPrivateKey) else "ECCP256",
            pin_policy=held.pin_policy, touch_policy=held.touch_policy,
            generated=held.generated, public_key=held.private_key.public_key())

    def put_key(self, slot, key, pin_policy, touch_policy):
        self.card.require_management_key()
        self.card.put(slot, key, False, pin_policy, touch_policy)

    def generate_key(self, slot, key_type, pin_policy, touch_policy):
        self.card.require_management_key()
        assert key_type == "RSA2048"
        key = rsa.generate_private_key(65537, 2048)
        self.card.put(slot, key, True, pin_policy, touch_policy)
        return key.public_key()

    def put_certificate(self, slot, certificate):
        self.card.require_management_key()
        self.card.slots[slot].certificate = certificate

    def get_certificate(self, slot):
        return self.card.slots[slot].certificate

    def use_key(self, slot):
        """The private key of `slot`, as the YubiKey lets it be used once."""
        held = self.card.slots[slot]
        if held.pin_policy == "ALWAYS" or held.touch_policy == "ALWAYS":
            if not self.card.pin_verified:
                raise RuntimeError("SW=0x6982: the PIN is not verified")
        self.card.pin_verified = held.pin_policy != "ALWAYS" and self.card.pin_verified
        return held.private_key

    def sign(self, slot, key_type, message, hash_, rsa_padding=None):
        key = self.use_key(slot)
        self.card.signed.append((slot, message))
        if rsa_padding is None:
            return key.sign(message, ec.ECDSA(hashes.SHA256()))
        return key.sign(message, rsa_padding, hashes.SHA256())


def sign_certificate_builder(session, slot, key_type, builder):
    key = session.use_key(slot)
    session.card.signed.append((slot, None))
    return builder.sign(key, hashes.SHA256())


class Cards:
    """The YubiKeys plugged in."""

    def __init__(self, *cards):
        self.cards = {card.serial: card for card in cards}

    def namespace(self):
        cards = self.cards

        class Device:
            def __init__(self, card):
                self.card = card

            def open_connection(self, kind):
                return mock.MagicMock(
                    __enter__=lambda s: self.card, __exit__=lambda s, *a: False)

        def pivman(session):
            return types.SimpleNamespace(has_stored_key=session.card.protected)

        def protected(session):
            return types.SimpleNamespace(key=session.card.management_key)

        def list_all_devices():
            # ykman connects to each YubiKey to read its serial number, and
            # pyscard powers the card down as it closes the connection.
            for card in cards.values():
                card.reset()
            return [(Device(card), types.SimpleNamespace(serial=number))
                    for number, card in cards.items()]

        return types.SimpleNamespace(
            x509=x509, hashes=hashes, serialization=serialization, padding=padding, rsa=rsa,
            ExtendedKeyUsageOID=ExtendedKeyUsageOID, NameOID=NameOID,
            list_all_devices=list_all_devices,
            get_pivman_data=pivman, get_pivman_protected_data=protected,
            sign_certificate_builder=sign_certificate_builder,
            NotSupportedError=NotSupportedError, SmartCardConnection=object,
            KEY_TYPE=types.SimpleNamespace(ECCP256="ECCP256", RSA2048="RSA2048"),
            MANAGEMENT_KEY_TYPE=types.SimpleNamespace(TDES="tdes"),
            PIN_POLICY=types.SimpleNamespace(ONCE="ONCE", ALWAYS="ALWAYS"),
            TOUCH_POLICY=types.SimpleNamespace(
                NEVER="NEVER", ALWAYS="ALWAYS", CACHED="CACHED"),
            SLOT=lambda number: format(number, "x"), InvalidPinError=InvalidPinError, PivSession=Session,
        )


class SecureBootTests(unittest.TestCase):
    """The helper's commands for Secure Boot's keys (ADR 0965), run against
    stand-in YubiKeys that make and check real RSA keys."""

    @classmethod
    def setUpClass(cls):
        if x509 is None:
            if os.environ.get("GITHUB_ACTIONS"):
                raise AssertionError("python3-cryptography is not installed")
            raise unittest.SkipTest(
                "python3-cryptography is not installed: the Secure Boot tests are left out")

    def run_helper(self, cards, *args, stdin=b"", pin=Card.PIN):
        """Runs the helper with `args` against `cards`; gives what it
        printed to the standard output and to the standard error, and
        raises SystemExit as the helper exits."""
        out, err = io.StringIO(), io.StringIO()
        standard_input = types.SimpleNamespace(buffer=io.BytesIO(stdin))
        with mock.patch.object(piv, "yubikit", cards.namespace), \
                mock.patch.object(piv, "pinentry_program", return_value=None), \
                mock.patch("getpass.getpass", return_value=pin), \
                mock.patch.object(sys, "stdin", standard_input), \
                redirect_stdout(out), redirect_stderr(err):
            piv.main(list(args))
        return out.getvalue(), err.getvalue()

    def refused(self, cards, *args, **options):
        with self.assertRaises(SystemExit) as stop:
            self.run_helper(cards, *args, **options)
        return str(stop.exception)

    def card_with_signing_key(self, serial, touch_policy="CACHED", generated=True):
        card = Card(serial)
        card.put("94", rsa.generate_private_key(65537, 2048), generated, "ONCE", touch_policy)
        return card

    def make_ca(self, *cards):
        out, _ = self.run_helper(
            Cards(*cards), "secure-boot-ca", *[str(card.serial) for card in cards])
        return x509.load_pem_x509_certificate(out.encode())

    def test_slot_94_gives_its_rsa_key_when_it_was_made_on_the_card(self):
        card = self.card_with_signing_key(7)
        out, err = self.run_helper(Cards(card), "public", "7", "94")
        key = serialization.load_pem_public_key(out.encode())
        self.assertEqual(key.public_numbers(), card.slots["94"].private_key.public_key().public_numbers())
        self.assertEqual(err, "")

    def test_slot_94_warns_when_a_signature_needs_no_touch(self):
        card = self.card_with_signing_key(7, touch_policy="NEVER")
        _, err = self.run_helper(Cards(card), "public", "7", "94")
        self.assertIn("slot 94 of YubiKey 7 signs without a touch", err)
        for policy in ("CACHED", "ALWAYS"):
            card = self.card_with_signing_key(7, touch_policy=policy)
            self.assertEqual(self.run_helper(Cards(card), "public", "7", "94")[1], "")

    def test_slot_94_refuses_a_key_that_was_imported(self):
        card = self.card_with_signing_key(7, generated=False)
        why = self.refused(Cards(card), "public", "7", "94")
        self.assertIn("slot 94 of YubiKey 7 was imported, not made on it", why)

    def test_the_slots_of_rsa_hold_no_other_key_and_those_of_p256_hold_no_rsa(self):
        card = Card(7)
        card.put("94", ec.generate_private_key(ec.SECP256R1()), True)
        self.assertIn("slot 94 of YubiKey 7 holds no RSA-2048 key",
                      self.refused(Cards(card), "public", "7", "94"))
        card.put("95", rsa.generate_private_key(65537, 2048), True)
        self.assertIn("slot 95 of YubiKey 7 holds no ECDSA P-256 key",
                      self.refused(Cards(card), "public", "7", "95"))
        self.assertIn("slot 93 of YubiKey 7 holds no key",
                      self.refused(Cards(card), "public", "7", "93"))

    def test_slot_93_reports_the_import_of_the_ceremony_and_refuses_a_made_key(self):
        card = Card(7)
        card.put("93", rsa.generate_private_key(65537, 2048), False, "ALWAYS", "ALWAYS")
        out, err = self.run_helper(Cards(card), "public", "7", "93")
        self.assertIn("BEGIN PUBLIC KEY", out)
        self.assertIn("slot 93 of YubiKey 7 was imported in the ceremony", err)
        self.assertNotIn("without a touch", err)
        card.put("93", rsa.generate_private_key(65537, 2048), True, "ALWAYS", "ALWAYS")
        self.assertIn("the Secure Boot CA is imported in the ceremony",
                      self.refused(Cards(card), "public", "7", "93"))

    def test_slot_93_warns_unless_every_signature_needs_a_touch(self):
        card = Card(7)
        card.put("93", rsa.generate_private_key(65537, 2048), False, "ALWAYS", "CACHED")
        _, err = self.run_helper(Cards(card), "public", "7", "93")
        self.assertIn("slot 93 of YubiKey 7 signs without a touch", err)

    def test_sign_with_slot_94_is_rsa_pkcs1_v15_over_sha256_in_hex(self):
        card = self.card_with_signing_key(7)
        out, err = self.run_helper(Cards(card), "sign", "7", "94", stdin=b"a boot program")
        signature = bytes.fromhex(out.strip())
        self.assertEqual(len(signature), 256)
        card.slots["94"].private_key.public_key().verify(
            signature, b"a boot program", padding.PKCS1v15(), hashes.SHA256())
        self.assertEqual(card.signed, [("94", b"a boot program")])
        self.assertIn("Touch YubiKey 7 now.", err)

    def test_sign_each_signs_every_line_after_one_pin(self):
        card = self.card_with_signing_key(7)
        asked = []
        real = piv.ask_pin

        def counted(*args):
            asked.append(args[2])
            return real(*args)

        with mock.patch.object(piv, "ask_pin", counted):
            out, err = self.run_helper(
                Cards(card), "sign-each", "7", "94", stdin=b"6f6e65\n74776f\n")
        lines = out.split()
        self.assertEqual(len(lines), 2)
        key = card.slots["94"].private_key.public_key()
        for line, message in zip(lines, (b"one", b"two")):
            key.verify(bytes.fromhex(line), message, padding.PKCS1v15(), hashes.SHA256())
        self.assertEqual(card.signed, [("94", b"one"), ("94", b"two")])
        self.assertEqual(asked, [7])
        self.assertEqual(err.count("Touch YubiKey 7 now."), 2)

    def test_sign_each_gives_slot_93_its_pin_before_each_signature(self):
        card = Card(7)
        key = rsa.generate_private_key(65537, 2048)
        card.put("93", key, False, "ALWAYS", "ALWAYS")
        out, _ = self.run_helper(Cards(card), "sign-each", "7", "93", stdin=b"6f6e65\n74776f\n")
        for line, message in zip(out.split(), (b"one", b"two")):
            key.public_key().verify(
                bytes.fromhex(line), message, padding.PKCS1v15(), hashes.SHA256())
        self.assertEqual(len(card.signed), 2)

    def test_sign_each_refuses_a_line_that_is_not_hex(self):
        card = self.card_with_signing_key(7)
        why = self.refused(Cards(card), "sign-each", "7", "94", stdin=b"not hex\n")
        self.assertIn("one message in hex a line", why)
        self.assertEqual(card.signed, [])
        self.assertIn("no slot 96", self.refused(Cards(card), "sign-each", "7", "96"))

    def test_sign_with_slot_93_needs_the_pin_each_time(self):
        card = Card(7)
        key = rsa.generate_private_key(65537, 2048)
        card.put("93", key, False, "ALWAYS", "ALWAYS")
        out, _ = self.run_helper(Cards(card), "sign", "7", "93", stdin=b"an update")
        key.public_key().verify(
            bytes.fromhex(out.strip()), b"an update", padding.PKCS1v15(), hashes.SHA256())
        self.assertFalse(card.pin_verified)

    def test_the_ca_is_made_in_the_helper_and_imported_into_both_yubikeys(self):
        a, b = Card(1001), Card(1002)
        ca = self.make_ca(a, b)
        name = {attr.oid: attr.value for attr in ca.subject}
        self.assertEqual(name, {NameOID.COMMON_NAME: "Dukovo Secure Boot CA 2026",
                                NameOID.ORGANIZATION_NAME: "Dukovo"})
        self.assertEqual(ca.issuer, ca.subject)
        self.assertEqual(ca.signature_hash_algorithm.name, "sha256")
        self.assertEqual((ca.public_key().key_size, ca.public_key().public_numbers().e),
                         (2048, 65537))
        self.assertEqual([when.isoformat() for when in valid_from_until(ca)],
                         ["2026-12-01T00:00:00+00:00", "2046-11-30T23:59:59+00:00"])
        constraints = ca.extensions.get_extension_for_class(x509.BasicConstraints)
        self.assertEqual((constraints.critical, constraints.value.ca, constraints.value.path_length),
                         (True, True, 0))
        usage = ca.extensions.get_extension_for_class(x509.KeyUsage)
        self.assertTrue(usage.critical and usage.value.key_cert_sign and usage.value.crl_sign)
        self.assertFalse(usage.value.digital_signature)
        self.assertEqual(
            ca.extensions.get_extension_for_class(x509.SubjectKeyIdentifier).value,
            x509.SubjectKeyIdentifier.from_public_key(ca.public_key()))
        ca.public_key().verify(ca.signature, ca.tbs_certificate_bytes,
                               padding.PKCS1v15(), hashes.SHA256())
        for card in (a, b):
            held = card.slots["93"]
            self.assertEqual((held.generated, held.pin_policy, held.touch_policy),
                             (False, "ALWAYS", "ALWAYS"))
            self.assertEqual(held.certificate, ca)
            self.assertEqual(held.private_key.public_key().public_numbers(),
                             ca.public_key().public_numbers())

    def test_each_yubikey_proves_the_import_by_signing_with_the_cas_key(self):
        a, b = Card(1001), Card(1002)
        self.make_ca(a, b)
        for card in (a, b):
            self.assertEqual([slot for slot, _ in card.signed], ["93"])

    def test_the_ca_is_not_made_when_a_slot_holds_a_key_unless_replacing(self):
        a, b = Card(1001), Card(1002)
        held = rsa.generate_private_key(65537, 2048)
        b.put("93", held, False, "ALWAYS", "ALWAYS")
        why = self.refused(Cards(a, b), "secure-boot-ca", "1001", "1002")
        self.assertIn("slot 93 of YubiKey 1002 holds a key already", why)
        self.assertEqual((a.slots, b.slots["93"].private_key), ({}, held))
        out, _ = self.run_helper(Cards(a, b), "secure-boot-ca", "--replace", "1001", "1002")
        ca = x509.load_pem_x509_certificate(out.encode())
        self.assertEqual(b.slots["93"].certificate, ca)

    def test_a_slot_that_cannot_be_read_does_not_count_as_free(self):
        a, b = Card(1001), Card(1002)
        held = rsa.generate_private_key(65537, 2048)
        a.put("93", held, False, "ALWAYS", "ALWAYS")
        with mock.patch.object(Session, "get_slot_metadata", side_effect=ApduError(0x6F00)), \
                self.assertRaises(ApduError):
            self.run_helper(Cards(a, b), "secure-boot-ca", "1001", "1002")
        self.assertEqual((a.slots["93"].private_key, b.slots), (held, {}))

    def test_the_ca_needs_two_different_yubikeys_both_plugged_in(self):
        a = Card(1001)
        self.assertIn("no YubiKey with serial number 1002 is plugged in",
                      self.refused(Cards(a), "secure-boot-ca", "1001", "1002"))
        self.assertIn("two different YubiKeys",
                      self.refused(Cards(a), "secure-boot-ca", "1001", "1001"))
        self.assertEqual(a.slots, {})

    def test_the_ca_is_not_made_when_a_pin_is_wrong(self):
        a, b = Card(1001), Card(1002)
        why = self.refused(Cards(a, b), "secure-boot-ca", "1001", "1002", pin="654321")
        self.assertIn("wrong PIN; 2 tries left", why)
        self.assertEqual((a.slots, b.slots), ({}, {}))

    def test_the_ca_is_not_made_when_the_management_key_is_not_behind_the_pin(self):
        a, b = Card(1001), Card(1002, protected=False)
        why = self.refused(Cards(a, b), "secure-boot-ca", "1001", "1002")
        self.assertIn("YubiKey 1002's management key is not kept behind its PIN", why)
        self.assertEqual((a.slots, b.slots), ({}, {}))

    def test_a_signing_key_is_made_in_slot_94_and_its_public_half_printed(self):
        card = Card(1001)
        out, _ = self.run_helper(Cards(card), "secure-boot-key", "1001")
        held = card.slots["94"]
        self.assertEqual((held.generated, held.pin_policy, held.touch_policy),
                         (True, "ONCE", "CACHED"))
        key = serialization.load_pem_public_key(out.encode())
        self.assertEqual(key.public_numbers(), held.private_key.public_key().public_numbers())
        self.assertEqual(key.key_size, 2048)

    def test_a_full_slot_94_is_kept_unless_replacing(self):
        card = self.card_with_signing_key(1001)
        before = card.slots["94"].private_key
        self.assertIn("slot 94 of YubiKey 1001 holds a key already",
                      self.refused(Cards(card), "secure-boot-key", "1001"))
        self.assertIs(card.slots["94"].private_key, before)
        self.run_helper(Cards(card), "secure-boot-key", "--replace", "1001")
        self.assertIsNot(card.slots["94"].private_key, before)

    def certify(self, cards, ca_serial, key, subject="Dukovo Secure Boot signing (YubiKey 1002)"):
        pem = key.public_bytes(
            serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo)
        out, err = self.run_helper(
            cards, "certify", str(ca_serial), "--subject", subject, stdin=pem)
        return x509.load_pem_x509_certificate(out.encode()), err

    def test_the_other_yubikeys_ca_certifies_a_signing_key(self):
        a, b = Card(1001), Card(1002)
        ca = self.make_ca(a, b)
        key = rsa.generate_private_key(65537, 2048).public_key()
        certificate, err = self.certify(Cards(a, b), 1001, key)
        self.assertEqual(
            {attr.oid: attr.value for attr in certificate.subject},
            {NameOID.COMMON_NAME: "Dukovo Secure Boot signing (YubiKey 1002)",
             NameOID.ORGANIZATION_NAME: "Dukovo"})
        self.assertEqual(certificate.issuer, ca.subject)
        self.assertEqual(certificate.public_key().public_numbers(), key.public_numbers())
        self.assertEqual(certificate.signature_hash_algorithm.name, "sha256")
        self.assertEqual(len(certificate.serial_number.to_bytes(17, "big").lstrip(b"\0")), 16)
        self.assertEqual(valid_from_until(certificate), valid_from_until(ca))
        certificate.verify_directly_issued_by(ca)
        extensions = certificate.extensions
        constraints = extensions.get_extension_for_class(x509.BasicConstraints)
        self.assertEqual((constraints.critical, constraints.value.ca), (True, False))
        usage = extensions.get_extension_for_class(x509.KeyUsage)
        self.assertTrue(usage.critical and usage.value.digital_signature)
        self.assertFalse(usage.value.key_cert_sign or usage.value.crl_sign)
        code_signing = extensions.get_extension_for_class(x509.ExtendedKeyUsage)
        self.assertEqual(list(code_signing.value), [ExtendedKeyUsageOID.CODE_SIGNING])
        self.assertEqual(
            extensions.get_extension_for_class(x509.AuthorityKeyIdentifier).value.key_identifier,
            ca.extensions.get_extension_for_class(x509.SubjectKeyIdentifier).value.digest)
        self.assertEqual(
            extensions.get_extension_for_class(x509.SubjectKeyIdentifier).value,
            x509.SubjectKeyIdentifier.from_public_key(key))
        self.assertIn("Touch YubiKey 1001 now.", err)
        self.assertEqual([slot for slot, _ in a.signed], ["93", "93"])

    def test_a_certificate_is_refused_for_what_is_no_rsa_2048_key(self):
        a, b = Card(1001), Card(1002)
        self.make_ca(a, b)
        cards = Cards(a, b)
        ec_pem = ec.generate_private_key(ec.SECP256R1()).public_key().public_bytes(
            serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo)
        small = rsa.generate_private_key(65537, 1024).public_key().public_bytes(
            serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo)
        for stdin in (ec_pem, small):
            why = self.refused(cards, "certify", "1001", "--subject", "x", stdin=stdin)
            self.assertIn("a Secure Boot signing key is RSA-2048", why)
        self.assertIn("the standard input holds no public key in PEM",
                      self.refused(cards, "certify", "1001", "--subject", "x", stdin=b"junk"))
        key = rsa.generate_private_key(65537, 2048).public_key().public_bytes(
            serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo)
        self.assertIn("the subject is 1 to 64 characters",
                      self.refused(cards, "certify", "1001", "--subject", "x" * 65, stdin=key))
        self.assertEqual([slot for slot, _ in a.signed], ["93"])

    def test_the_commands_take_the_words_they_are_given_and_no_others(self):
        cards = Cards(Card(7))
        for words in (["secure-boot-ca", "1"], ["secure-boot-ca", "1", "x"],
                      ["secure-boot-key"], ["secure-boot-key", "1", "2"],
                      ["certify", "1", "2"], ["certify", "1", "--subject"],
                      ["list", "--replace"], ["sign", "--replace", "7"]):
            self.assertIn("usage: yubikey-piv.py list", self.refused(cards, *words), words)


if __name__ == "__main__":
    unittest.main()
