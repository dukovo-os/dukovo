#!/usr/bin/python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""Signs TUF metadata with a YubiKey's PIV key (ADRs 0381 and 0538).

    yubikey-piv.py list
    yubikey-piv.py public SERIAL [SLOT]
    yubikey-piv.py sign SERIAL [SLOT] < MESSAGE
    yubikey-piv.py sign SERIAL [SLOT] --messages N < MESSAGES
    yubikey-piv.py sign-each SERIAL SLOT < HEX_LINES
    yubikey-piv.py secure-boot-ca [--replace] SERIAL_A SERIAL_B
    yubikey-piv.py secure-boot-key [--replace] SERIAL
    yubikey-piv.py certify CA_SERIAL --subject TEXT < PUBLIC_PEM

catalog-repo(1) and system-release(8) run this, through `ob catalog` and
`ob release`, on the computer the YubiKeys are plugged into. `list`
prints the serial number of each YubiKey plugged in, one a line.
`public` prints, in PEM, the public half of the ECDSA P-256 key in SLOT
of the YubiKey with that serial number: 9c, the Digital Signature slot,
which holds the catalog's key and is the default, or 95, which holds the
system releases' key. `sign` asks for its PIN, asks for a touch, and
prints in hex the DER signature, ECDSA with SHA-256, of what it reads;
the secret half never leaves the YubiKey.

`sign --messages N` signs N messages with one PIN (ADR 0916): it reads
each as its length in bytes, in decimal, on a line of its own, then its
bytes, asks for the PIN once, and prints the signature of each, in hex,
one a line, in order. The keys are made with the PIN policy ONCE, so the
PIN unlocks the key for the whole session, and with the touch policy
ALWAYS, so the key asks for a touch for each signature: before each,
`sign` says "Touch YubiKey SERIAL now (K of N)." `ob catalog sign` signs
the catalog's targets and its Python packages' list so, with one PIN and
two touches. `sign-each` also signs several messages with one PIN, but
one at a time as they come: it reads a message in hex a line and prints
each signature, in hex on a line of its own, as soon as it is made, for
`secure-boot sign`, whose last message is made from the signatures
before it.

Slots 93 and 94 hold Dukovo's Secure Boot keys (ADR 0965), RSA-2048
because firmware checks no other kind everywhere. Slot 93 holds the
Secure Boot CA, the same key on both YubiKeys, and slot 94 the YubiKey's
own signing key, which the CA certified. `sign` with either prints in hex
the 256-byte RSA PKCS #1 v1.5 signature with SHA-256. The key ceremony
(`ob release key secure-boot`) runs the last three commands:
`secure-boot-ca` makes the CA's key in this program's memory, imports it
into slot 93 of both YubiKeys, and prints its certificate in PEM;
`secure-boot-key` makes slot 94's key on the YubiKey and prints its public
half; `certify` has slot 93 of CA_SERIAL sign a certificate for a public
key in PEM on its standard input, named TEXT, and prints it. A command
that changes a YubiKey asks for its PIN, and uses the management key the
YubiKey keeps behind it (catalog/README.md, step 4).

`sign` asks for the PIN on the terminal, or through pinentry, the
desktop's own PIN window, when DUKOVO_PINENTRY is set or no terminal is
attached: Dukovo Ops sets it, so that a PIN never passes through the app.
DUKOVO_PINENTRY names the pinentry program; empty or `1` means
`pinentry`, which Linux Mint links to its desktop's (pinentry-gnome3 or
pinentry-gtk2).

It uses Yubico's yubikit, from yubikey-manager (`sudo apt install
yubikey-manager` on Debian, Ubuntu and Linux Mint), with the system's
Python, which is why it names /usr/bin/python3. The key itself is made
with `ykman piv keys generate`, as catalog/README.md says.
"""

import contextlib
import datetime
import getpass
import os
import re
import subprocess
import sys
from types import SimpleNamespace

# A YubiKey's PIV PIN is 6 to 8 characters; one of another length is
# refused here, before it costs one of the key's tries.
PIN_LENGTHS = range(6, 9)

# How long pinentry waits for the PIN before it gives up, in seconds.
PINENTRY_TIMEOUT = 300

# Assuan, pinentry's protocol, takes lines of at most 1000 bytes.
ASSUAN_LINE_MAX = 1000

# How many times the PIN window asks before signing gives up.
PIN_ASKS = 5

# The slots a key may be in: the catalog's and the system releases', and
# Secure Boot's CA and signing key. A signature from one slot is never
# taken for another's.
SLOTS = {"9c": 0x9C, "95": 0x95, "93": 0x93, "94": 0x94}

# The kind of key each slot holds: the repositories' are ECDSA P-256, and
# Secure Boot's RSA-2048, the one kind every firmware checks.
KEY_TYPES = {"9c": "ECCP256", "95": "ECCP256", "93": "RSA2048", "94": "RSA2048"}

# What a YubiKey answers when asked about a slot that holds no key
# ("referenced data not found", ISO 7816-4).
SW_NOT_FOUND = 0x6A88

# The most messages `sign --messages` signs with one PIN.
MESSAGES_MAX = 16

# The most digits of a message's length: messages of up to 1 GB.
LENGTH_DIGITS_MAX = 9

# What the Secure Boot CA and the certificates it signs are valid for:
# the CA's twenty years (ADR 0965).
CA_COMMON_NAME = "Dukovo Secure Boot CA 2026"
ORGANIZATION = "Dukovo"
VALID_FROM = datetime.datetime(2026, 12, 1, tzinfo=datetime.timezone.utc)
VALID_UNTIL = datetime.datetime(2046, 11, 30, 23, 59, 59, tzinfo=datetime.timezone.utc)

# The message each YubiKey signs with the CA's key to prove that the
# import worked.
CA_PROOF_MESSAGE = b"Dukovo Secure Boot CA: the import into this YubiKey works"


def yubikit():
    """Yubico's modules, imported only when a YubiKey is used."""
    try:
        from cryptography import x509
        from cryptography.hazmat.primitives import hashes, serialization
        from cryptography.hazmat.primitives.asymmetric import padding, rsa
        from cryptography.x509.oid import ExtendedKeyUsageOID, NameOID
        from ykman.device import list_all_devices
        from ykman.piv import (
            get_pivman_data, get_pivman_protected_data, sign_certificate_builder,
        )
        from yubikit.core import NotSupportedError
        from yubikit.core.smartcard import SmartCardConnection
        from yubikit.piv import (
            KEY_TYPE, MANAGEMENT_KEY_TYPE, PIN_POLICY, SLOT, TOUCH_POLICY, InvalidPinError,
            PivSession,
        )
    except ImportError as err:
        sys.exit(
            f"yubikey-piv: {err}: install yubikey-manager "
            "(sudo apt install yubikey-manager) for /usr/bin/python3"
        )
    return SimpleNamespace(
        x509=x509, hashes=hashes, serialization=serialization, padding=padding, rsa=rsa,
        ExtendedKeyUsageOID=ExtendedKeyUsageOID, NameOID=NameOID,
        list_all_devices=list_all_devices, get_pivman_data=get_pivman_data,
        get_pivman_protected_data=get_pivman_protected_data,
        sign_certificate_builder=sign_certificate_builder, NotSupportedError=NotSupportedError,
        SmartCardConnection=SmartCardConnection, KEY_TYPE=KEY_TYPE,
        MANAGEMENT_KEY_TYPE=MANAGEMENT_KEY_TYPE, PIN_POLICY=PIN_POLICY, SLOT=SLOT,
        TOUCH_POLICY=TOUCH_POLICY, InvalidPinError=InvalidPinError, PivSession=PivSession,
    )


def device(yk, serial):
    """The YubiKey with that serial number. Looking for it connects to
    every YubiKey plugged in and powers its card down after, which resets a
    connection that is open: find all that a command uses before opening
    one."""
    for dev, info in yk.list_all_devices():
        if info.serial == serial:
            return dev
    sys.exit(f"yubikey-piv: no YubiKey with serial number {serial} is plugged in")


def slot_metadata(yk, piv, slot):
    """The metadata of the key in `slot`, or None when the slot holds no
    key."""
    try:
        return piv.get_slot_metadata(yk.SLOT(SLOTS[slot]))
    except yk.NotSupportedError:
        sys.exit("yubikey-piv: this YubiKey's firmware cannot say what a slot holds: "
                 "Secure Boot's keys need firmware 5.3 or later")
    except Exception as err:
        # yubikit raises ApduError, whose module differs between its
        # versions, with the answer of the YubiKey. Every other fault, such
        # as a connection that broke, says nothing of the slot.
        if getattr(err, "sw", None) == SW_NOT_FOUND:
            return None
        raise


def public(serial, slot):
    yk = yubikit()
    with device(yk, serial).open_connection(yk.SmartCardConnection) as conn:
        piv = yk.PivSession(conn)
        metadata = slot_metadata(yk, piv, slot)
        if metadata is None:
            sys.exit(f"yubikey-piv: slot {slot} of YubiKey {serial} holds no key; "
                     "make one with ykman")
        kind = KEY_TYPES[slot]
        if metadata.key_type != getattr(yk.KEY_TYPE, kind):
            what = "ECDSA P-256" if kind == "ECCP256" else "RSA-2048"
            sys.exit(f"yubikey-piv: slot {slot} of YubiKey {serial} holds no {what} key")
        check_origin(yk, serial, slot, metadata)
        pem = metadata.public_key.public_bytes(
            yk.serialization.Encoding.PEM, yk.serialization.PublicFormat.SubjectPublicKeyInfo
        )
        sys.stdout.write(pem.decode())


def check_origin(yk, serial, slot, metadata):
    """Refuses a key that did not come to its slot as the slot's keys do,
    and warns of one whose touch policy is weaker than the slot's."""
    if slot == "93":
        # The CA is made in the ceremony and imported into both YubiKeys,
        # so that either can certify a new signing key (ADR 0965).
        if metadata.generated:
            sys.exit(f"yubikey-piv: the key in slot 93 of YubiKey {serial} was made on it: "
                     "the Secure Boot CA is imported in the ceremony")
        print(f"yubikey-piv: note: the key in slot 93 of YubiKey {serial} was imported in the "
              "ceremony, as the Secure Boot CA's is", file=sys.stderr)
    elif not metadata.generated:
        sys.exit(f"yubikey-piv: the key in slot {slot} of YubiKey {serial} was imported, "
                 "not made on it, so a copy may exist; make one with ykman")
    policies = (yk.TOUCH_POLICY.CACHED, yk.TOUCH_POLICY.ALWAYS) if slot == "94" else (
        yk.TOUCH_POLICY.ALWAYS,)
    if metadata.touch_policy not in policies:
        print(f"yubikey-piv: warning: the key in slot {slot} of YubiKey {serial} signs "
              "without a touch", file=sys.stderr)


def assuan_escape(text):
    """`text` as an Assuan command's parameter: %, CR, LF and every other
    control character percent-escaped."""
    return "".join(f"%{ord(c):02X}" if c == "%" or ord(c) < 0x20 else c for c in text)


def assuan_unescape(data):
    """An Assuan data line's bytes, its %XX escapes undone."""
    return re.sub(rb"%([0-9A-Fa-f]{2})", lambda m: bytes([int(m.group(1), 16)]), data)


class Cancelled(Exception):
    """The person closed the PIN window, or it timed out."""


class Pinentry:
    """One pinentry program, spoken to in Assuan over its pipes."""

    def __init__(self, program):
        try:
            self.process = subprocess.Popen(
                [program], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
            )
        except OSError as err:
            sys.exit(f"yubikey-piv: cannot start {program} to ask for the PIN: {err}; "
                     "install pinentry-gnome3 (sudo apt install pinentry-gnome3)")
        self.answer()

    def answer(self):
        """The data lines up to pinentry's OK, joined; raises Cancelled on
        its ERR."""
        data = b""
        while True:
            line = self.process.stdout.readline()
            if not line:
                sys.exit("yubikey-piv: pinentry ended without answering")
            line = line.rstrip(b"\r\n")
            if line == b"OK" or line.startswith(b"OK "):
                return data
            if line.startswith(b"D "):
                data += assuan_unescape(line[2:])
            elif line.startswith(b"ERR "):
                raise Cancelled(line[4:].decode(errors="replace"))
            # Comments (#) and status lines (S) say nothing needed here.

    def command(self, *words):
        line = " ".join(words).encode() + b"\n"
        if len(line) > ASSUAN_LINE_MAX:
            sys.exit("yubikey-piv: a line for pinentry is too long")
        self.process.stdin.write(line)
        self.process.stdin.flush()
        return self.answer()

    def close(self):
        try:
            self.process.stdin.write(b"BYE\n")
            self.process.stdin.close()
        except OSError:
            pass
        try:
            self.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        self.process.stdout.close()


def pinentry_program():
    """The pinentry program to ask with, or None to ask on the terminal."""
    named = os.environ.get("DUKOVO_PINENTRY")
    if named is None:
        try:
            with open("/dev/tty"):
                return None
        except OSError:
            named = ""
    return "pinentry" if named in ("", "1") else named


def pin_by_pinentry(program, serial, error=None, touches=1):
    """Asks for the PIN of YubiKey `serial` in the PIN window, with
    `error` above it when the last answer was wrong, for `touches`
    signatures."""
    next_step = ("The key asks for a touch next." if touches == 1 else
                 f"The key asks for a touch for each of its {touches} signatures next.")
    entry = Pinentry(program)
    try:
        entry.command("SETTITLE", assuan_escape("Dukovo: sign with a YubiKey"))
        entry.command("SETDESC", assuan_escape(
            f"Type the PIN of YubiKey {serial} to sign with it.\n{next_step}"))
        entry.command("SETPROMPT", "PIN:")
        entry.command("SETTIMEOUT", str(PINENTRY_TIMEOUT))
        if error:
            entry.command("SETERROR", assuan_escape(error))
        pin = entry.command("GETPIN")
    except Cancelled:
        sys.exit("yubikey-piv: no PIN was given: the PIN window was closed or timed out")
    finally:
        entry.close()
    try:
        return pin.decode()
    except UnicodeDecodeError:
        return ""


def ask_pin(yk, piv, serial, program, touches=1):
    """Asks for the PIN of YubiKey `serial` until it verifies, on the
    terminal or in the PIN window of `program`, which says the key asks
    for `touches` touches next, and returns it."""
    error = None
    for _ in range(PIN_ASKS):
        if program is None:
            pin = getpass.getpass(f"PIN of YubiKey {serial}: ")
        else:
            pin = pin_by_pinentry(program, serial, error, touches)
        if len(pin) not in PIN_LENGTHS or not pin.isascii():
            if program is None:
                sys.exit("yubikey-piv: a YubiKey's PIN has 6 to 8 characters")
            error = "A YubiKey's PIN has 6 to 8 characters."
            continue
        try:
            piv.verify_pin(pin)
            return pin
        except yk.InvalidPinError as err:
            left = err.attempts_remaining
            if program is None or left == 0:
                sys.exit(f"yubikey-piv: wrong PIN; {left} tries left")
            error = f"Wrong PIN: {left} {'try' if left == 1 else 'tries'} left."
    sys.exit(f"yubikey-piv: no PIN was accepted after {PIN_ASKS} asks")


def authenticate(yk, piv, serial, pin):
    """Authenticates with the YubiKey's management key, which its PIN
    unlocks, then verifies the PIN again, since the command that follows
    needs it as the last thing done. Making or importing a key and storing
    a certificate need the management key."""
    if not yk.get_pivman_data(piv).has_stored_key:
        sys.exit(f"yubikey-piv: YubiKey {serial}'s management key is not kept behind its PIN: "
                 "make it so with `ykman piv access change-management-key --generate --protect`")
    key = yk.get_pivman_protected_data(piv).key
    try:
        key_type = piv.get_management_key_metadata().key_type
    except yk.NotSupportedError:
        key_type = yk.MANAGEMENT_KEY_TYPE.TDES
    piv.authenticate(key_type, key)
    piv.verify_pin(pin)


def touch_prompt(serial, which=""):
    """Asks for a touch of YubiKey `serial`; `which` says which of several
    signatures it is for, as " (1 of 2)"."""
    print(f"Touch YubiKey {serial} now{which}.", file=sys.stderr, flush=True)


def sign_with(yk, piv, serial, slot, message, which=""):
    """The signature of `message` by the key in `slot`: ECDSA with SHA-256
    for the repositories' keys, RSA PKCS #1 v1.5 with SHA-256 for Secure
    Boot's."""
    touch_prompt(serial, which)
    key_type = getattr(yk.KEY_TYPE, KEY_TYPES[slot])
    rsa_padding = (yk.padding.PKCS1v15(),) if KEY_TYPES[slot] == "RSA2048" else ()
    return piv.sign(yk.SLOT(SLOTS[slot]), key_type, message, yk.hashes.SHA256(), *rsa_padding)


def read_messages(count):
    """`count` messages from standard input, each its length in bytes, in
    decimal, on a line of its own, then its bytes, and nothing after
    them. They are read whole before the PIN is asked for, so that input
    that is not as it should be costs no try."""
    stream = sys.stdin.buffer
    messages = []
    for k in range(1, count + 1):
        line = stream.readline(LENGTH_DIGITS_MAX + 1)
        digits = line[:-1]
        if not line.endswith(b"\n") or not digits.isdigit():
            sys.exit(f"yubikey-piv: message {k} of {count} does not start with its length "
                     "on a line of its own")
        message = stream.read(int(digits))
        if len(message) != int(digits):
            sys.exit(f"yubikey-piv: message {k} of {count} is shorter than its length")
        messages.append(message)
    if stream.read(1):
        sys.exit(f"yubikey-piv: more than {count} messages were given")
    return messages


def sign(serial, slot, count=None):
    """Signs what standard input holds or, with `count`, that many messages
    as `read_messages` reads them, with one PIN."""
    messages = [sys.stdin.buffer.read()] if count is None else read_messages(count)
    yk = yubikit()
    program = pinentry_program()
    with device(yk, serial).open_connection(yk.SmartCardConnection) as conn:
        piv = yk.PivSession(conn)
        pin = ask_pin(yk, piv, serial, program, len(messages))
        del pin
        for k, message in enumerate(messages, 1):
            which = "" if count is None else f" ({k} of {count})"
            print(sign_with(yk, piv, serial, slot, message, which).hex(), flush=True)


def sign_each(serial, slot):
    """Signs each line of hex on the standard input as `sign` signs its
    input, printing each signature in hex on a line of its own as soon as
    it is made, with one PIN for them all: `secure-boot sign` signs a
    release's four boot programs so, with one PIN and a touch or two."""
    yk = yubikit()
    program = pinentry_program()
    with device(yk, serial).open_connection(yk.SmartCardConnection) as conn:
        piv = yk.PivSession(conn)
        metadata = slot_metadata(yk, piv, slot)
        if metadata is None:
            sys.exit(f"yubikey-piv: slot {slot} of YubiKey {serial} holds no key")
        pin = ask_pin(yk, piv, serial, program)
        # A key whose PIN counts for one signature needs it again for each.
        again = metadata.pin_policy == yk.PIN_POLICY.ALWAYS
        first = True
        for line in sys.stdin.buffer:
            try:
                message = bytes.fromhex(line.decode("ascii").strip())
            except (UnicodeDecodeError, ValueError):
                sys.exit("yubikey-piv: sign-each reads one message in hex a line")
            if again and not first:
                piv.verify_pin(pin)
            first = False
            print(sign_with(yk, piv, serial, slot, message).hex(), flush=True)
        del pin


def serial_number():
    """A certificate's serial number: 16 random bytes, positive, and
    exactly 16 in DER."""
    return int.from_bytes(os.urandom(16), "big") & (2**127 - 1) | 2**126


def certificate_builder(yk, subject, issuer, public_key):
    """The certificate of `public_key` for `subject`, from `issuer`, valid
    as the CA is."""
    return (
        yk.x509.CertificateBuilder()
        .subject_name(subject)
        .issuer_name(issuer)
        .public_key(public_key)
        .serial_number(serial_number())
        .not_valid_before(VALID_FROM)
        .not_valid_after(VALID_UNTIL)
        .add_extension(yk.x509.SubjectKeyIdentifier.from_public_key(public_key), critical=False)
    )


def name(yk, common_name):
    return yk.x509.Name([
        yk.x509.NameAttribute(yk.NameOID.COMMON_NAME, common_name),
        yk.x509.NameAttribute(yk.NameOID.ORGANIZATION_NAME, ORGANIZATION),
    ])


def ca_certificate(yk, key):
    """The Secure Boot CA's self-signed certificate (ADR 0965)."""
    subject = name(yk, CA_COMMON_NAME)
    return (
        certificate_builder(yk, subject, subject, key.public_key())
        .add_extension(yk.x509.BasicConstraints(ca=True, path_length=0), critical=True)
        .add_extension(yk.x509.KeyUsage(
            digital_signature=False, content_commitment=False, key_encipherment=False,
            data_encipherment=False, key_agreement=False, key_cert_sign=True, crl_sign=True,
            encipher_only=False, decipher_only=False), critical=True)
        .sign(key, yk.hashes.SHA256())
    )


def secure_boot_ca(serials, replace):
    """Makes the Secure Boot CA's key and imports it into slot 93 of both
    YubiKeys, which prove the import by signing, and prints the CA's
    certificate."""
    first, second = serials
    if first == second:
        sys.exit("yubikey-piv: the Secure Boot CA goes into two different YubiKeys")
    yk = yubikit()
    program = pinentry_program()
    with contextlib.ExitStack() as stack:
        found = [device(yk, serial) for serial in serials]
        sessions = [
            yk.PivSession(stack.enter_context(dev.open_connection(yk.SmartCardConnection)))
            for dev in found
        ]
        if not replace:
            for serial, piv in zip(serials, sessions):
                if slot_metadata(yk, piv, "93") is not None:
                    sys.exit(f"yubikey-piv: slot 93 of YubiKey {serial} holds a key already; "
                             "--replace makes a new CA over it")
        pins = [ask_pin(yk, piv, serial, program) for serial, piv in zip(serials, sessions)]
        # Both YubiKeys let the key in before it is made, so that a fault in
        # the second leaves nothing in the first.
        for serial, piv, pin in zip(serials, sessions, pins):
            authenticate(yk, piv, serial, pin)
        key = yk.rsa.generate_private_key(public_exponent=65537, key_size=2048)
        certificate = ca_certificate(yk, key)
        slot = yk.SLOT(SLOTS["93"])
        for piv in sessions:
            piv.put_key(slot, key, yk.PIN_POLICY.ALWAYS, yk.TOUCH_POLICY.ALWAYS)
            piv.put_certificate(slot, certificate)
        # From here the key exists only in the two YubiKeys; each proves the
        # import against the certificate.
        del key
        public_key = certificate.public_key()
        for serial, piv, pin in zip(serials, sessions, pins):
            # The key's PIN policy is ALWAYS: the PIN counts for one signature.
            piv.verify_pin(pin)
            signature = sign_with(yk, piv, serial, "93", CA_PROOF_MESSAGE)
            try:
                public_key.verify(
                    signature, CA_PROOF_MESSAGE, yk.padding.PKCS1v15(), yk.hashes.SHA256())
            except Exception:
                sys.exit(f"yubikey-piv: slot 93 of YubiKey {serial} does not sign as the CA's "
                         "certificate says: run again with --replace")
        del pins
    sys.stdout.write(certificate.public_bytes(yk.serialization.Encoding.PEM).decode())


def secure_boot_key(serial, replace):
    """Makes the key of slot 94 on the YubiKey and prints its public
    half."""
    yk = yubikit()
    program = pinentry_program()
    with device(yk, serial).open_connection(yk.SmartCardConnection) as conn:
        piv = yk.PivSession(conn)
        if not replace and slot_metadata(yk, piv, "94") is not None:
            sys.exit(f"yubikey-piv: slot 94 of YubiKey {serial} holds a key already; "
                     "--replace makes a new one over it")
        pin = ask_pin(yk, piv, serial, program)
        authenticate(yk, piv, serial, pin)
        key = piv.generate_key(
            yk.SLOT(SLOTS["94"]), yk.KEY_TYPE.RSA2048, yk.PIN_POLICY.ONCE, yk.TOUCH_POLICY.CACHED)
    sys.stdout.write(key.public_bytes(
        yk.serialization.Encoding.PEM, yk.serialization.PublicFormat.SubjectPublicKeyInfo
    ).decode())


def certify(ca_serial, subject_text):
    """The certificate for the public key in PEM on the standard input,
    signed by the CA in slot 93 of YubiKey `ca_serial`."""
    yk = yubikit()
    try:
        key = yk.serialization.load_pem_public_key(sys.stdin.buffer.read())
    except ValueError:
        sys.exit("yubikey-piv: the standard input holds no public key in PEM")
    if not isinstance(key, yk.rsa.RSAPublicKey) or key.key_size != 2048:
        sys.exit("yubikey-piv: a Secure Boot signing key is RSA-2048")
    if not 0 < len(subject_text) <= 64:
        sys.exit("yubikey-piv: the subject is 1 to 64 characters")
    program = pinentry_program()
    with device(yk, ca_serial).open_connection(yk.SmartCardConnection) as conn:
        piv = yk.PivSession(conn)
        ca = piv.get_certificate(yk.SLOT(SLOTS["93"]))
        builder = (
            certificate_builder(yk, name(yk, subject_text), ca.subject, key)
            .add_extension(yk.x509.BasicConstraints(ca=False, path_length=None), critical=True)
            .add_extension(yk.x509.KeyUsage(
                digital_signature=True, content_commitment=False, key_encipherment=False,
                data_encipherment=False, key_agreement=False, key_cert_sign=False,
                crl_sign=False, encipher_only=False, decipher_only=False), critical=True)
            .add_extension(
                yk.x509.ExtendedKeyUsage([yk.ExtendedKeyUsageOID.CODE_SIGNING]), critical=False)
            .add_extension(
                yk.x509.AuthorityKeyIdentifier.from_issuer_public_key(ca.public_key()),
                critical=False)
        )
        ask_pin(yk, piv, ca_serial, program)
        touch_prompt(ca_serial)
        certificate = yk.sign_certificate_builder(
            piv, yk.SLOT(SLOTS["93"]), yk.KEY_TYPE.RSA2048, builder)
    try:
        certificate.verify_directly_issued_by(ca)
    except Exception:
        sys.exit(f"yubikey-piv: the certificate that YubiKey {ca_serial} signed does not verify "
                 "against the CA it holds")
    sys.stdout.write(certificate.public_bytes(yk.serialization.Encoding.PEM).decode())


USAGE = (
    "usage: yubikey-piv.py list | public SERIAL [SLOT]\n"
    "       | sign SERIAL [SLOT] [--messages N] < MESSAGE\n"
    "       | sign-each SERIAL SLOT < HEX_LINES\n"
    "       | secure-boot-ca [--replace] SERIAL_A SERIAL_B | secure-boot-key [--replace] SERIAL\n"
    "       | certify CA_SERIAL --subject TEXT < PUBLIC_PEM"
)


def serial_numbers(words):
    """`words` as YubiKey serial numbers, or None when one is not."""
    return [int(word) for word in words] if all(word.isdigit() for word in words) else None


def main(args):
    command, words = (args[0], args[1:]) if args else ("", [])
    replace = command in ("secure-boot-ca", "secure-boot-key") and "--replace" in words
    if replace:
        words = [word for word in words if word != "--replace"]
    count = None
    if command == "sign" and len(words) > 2 and words[-2] == "--messages":
        if not words[-1].isdigit() or not 1 <= int(words[-1]) <= MESSAGES_MAX:
            sys.exit(f"yubikey-piv: --messages takes a number from 1 to {MESSAGES_MAX}")
        count = int(words[-1])
        words = words[:-2]
    numbers = serial_numbers(words)
    if command == "list" and not words:
        for _, info in yubikit().list_all_devices():
            if info.serial is not None:
                print(info.serial)
    elif command in ("public", "sign") and numbers and len(words) == 1:
        public_or_sign(command, numbers[0], "9c", count)
    elif command in ("public", "sign") and len(words) == 2 and words[0].isdigit():
        public_or_sign(command, int(words[0]), words[1], count)
    elif command == "sign-each" and len(words) == 2 and words[0].isdigit():
        if words[1] not in SLOTS:
            sys.exit(f"yubikey-piv: no slot {words[1]}: the slots are {', '.join(SLOTS)}")
        sign_each(int(words[0]), words[1])
    elif command == "secure-boot-ca" and numbers and len(numbers) == 2:
        secure_boot_ca(numbers, replace)
    elif command == "secure-boot-key" and numbers and len(numbers) == 1:
        secure_boot_key(numbers[0], replace)
    elif command == "certify" and len(words) == 3 and words[0].isdigit() \
            and words[1] == "--subject":
        certify(int(words[0]), words[2])
    else:
        sys.exit(USAGE)


def public_or_sign(command, serial, slot, count=None):
    if slot not in SLOTS:
        sys.exit(f"yubikey-piv: no slot {slot}: the slots are {', '.join(SLOTS)}")
    if command == "public":
        public(serial, slot)
    else:
        sign(serial, slot, count)


if __name__ == "__main__":
    main(sys.argv[1:])
