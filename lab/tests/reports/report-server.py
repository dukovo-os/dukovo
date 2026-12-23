# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""The staging reports server: what reportd(8) sends problem reports and
hardware profiles to in the boot tests and the lab tests, in place of
reports.dukovo.org (ADRs 0531 and 0750).

    report-server.py serve --port PORT --cert CERT --key KEY --dir DIR [--bind ADDRESS]
                     [--profiles on|off]
    report-server.py set-status DIR NUMBER STATUS [--fixed-in VERSION]
                     [--duplicate-of NUMBER] [--reason TEXT]
    report-server.py show DIR NUMBER
    report-server.py list DIR
    report-server.py profiles DIR
    report-server.py show-profile DIR [ID]
    report-server.py selftest

serve takes HTTPS on PORT (on every address unless --bind names one),
with the certificate and key in the PEM files CERT and KEY, and says
"report server ready" once it listens. It keeps each report as files in
DIR: NUMBER.txt, or NUMBER.age for a report in the security box, and
NUMBER.json with the hash of the report's key, its status, its box, the
time it came and its content type. The protocol is the one reportd(8)
speaks:

    POST   /v1/reports         the report's exact bytes, as text/plain, or
                               as application/age-encryption with
                               Report-Box: security; Report-Key-Hash is
                               the SHA-256 of the 32-byte key made for
                               this report, in 64 lowercase hex digits. 201 with
                               {"number": N, "status": "received"}.
    GET    /v1/reports/N       with Report-Key, the key in hex, whose
                               SHA-256 is the stored hash: {"number",
                               "status", "duplicate_of", "fixed_in",
                               "reason"}.
    DELETE /v1/reports/N       with Report-Key: 204.

A key that does not match is answered 403 and an unknown number 404. A
body over 256 KiB is answered 413. Numbers start at 1 and are not used
again. No address of a client is stored, printed or logged.

Hardware profiles are kept in DIR/profiles, ID.json the exact bytes and
ID.record the hash of the profile's key and the day it came:

    POST   /v1/profiles        the profile's exact bytes, as
                               application/json, at most 64 KiB, with
                               Profile-Key-Hash. 201 with {"id": 32 hex
                               digits, "counted_from": the day after,
                               UTC}. A body that is not exactly the
                               format dukovo-hardware-profile 1 is 422,
                               naming the field. A key that has a
                               profile gets that one's answer, whatever
                               the body.
    DELETE /v1/profiles/<id>   with Profile-Key: 204; 403 for another
                               key, 404 for no such profile.
    GET    /v1/profiles/totals.json
                               DIR/totals.json if it is there, else 404.

The server takes what reports.dukovo.org takes and refuses what it
refuses; it has no limit on how often one asks. With --profiles off it
is a server that knows nothing of profiles, and answers 404.

set-status is what the people who handle reports do: the status is one of
received, confirmed, duplicate, fixed and wont-fix, and what GET answers
changes with it. show prints the stored report exactly as it came, and
list one line for each. profiles lists the profiles' IDs, and
show-profile prints one exactly as it came, the only one when no ID is
given.

selftest starts a server on a free port with a certificate of its own,
made with openssl in a folder that goes with it, and asks it for each
case above; it exits 0 when all pass. Only the standard library is used,
so any lab PC with Python 3 runs it.
"""

import datetime
import hashlib
import hmac
import http.client
import http.server
import json
import os
import re
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import unicodedata

# The most a report's body may be, in bytes.
BODY_MAX = 256 * 1024

# How much of a refused body is read and thrown away, so that the client,
# which sends all of it before it reads the answer, gets the answer and
# not a reset connection.
DRAIN_MAX = 16 * 1024 * 1024

# How long a connection may be silent, in seconds.
IDLE_SECONDS = 30

STATUSES = ("received", "confirmed", "duplicate", "fixed", "wont-fix")

TEXT = "text/plain"
AGE = "application/age-encryption"

HASH = re.compile(r"[0-9a-f]{64}")
PROFILE_ID = re.compile(r"[0-9a-f]{32}")
NUMBER = re.compile(r"[1-9][0-9]{0,17}")

LOCK = threading.Lock()


class Store:
    """The reports in a folder: the body, and the record beside it."""

    def __init__(self, folder):
        self.folder = folder
        os.makedirs(folder, exist_ok=True)

    def path(self, name):
        return os.path.join(self.folder, name)

    def write(self, name, data):
        """Writes a file whole or not at all, so that a reader never sees
        half of it."""
        temporary = self.path("." + name + ".new")
        with open(temporary, "wb") as out:
            out.write(data)
        os.replace(temporary, self.path(name))

    def next_number(self):
        """The number of the next report, one past the last given out
        even when that report has been deleted."""
        counter = self.path("last-number")
        try:
            with open(counter, encoding="ascii") as saved:
                last = int(saved.read())
        except (OSError, ValueError):
            last = 0
        for name in os.listdir(self.folder):
            found = re.fullmatch(r"([0-9]+)\.json", name)
            if found:
                last = max(last, int(found.group(1)))
        number = last + 1
        self.write("last-number", str(number).encode("ascii"))
        return number

    def record(self, number):
        """The record of report `number`, or None when there is none."""
        try:
            with open(self.path(f"{number}.json"), encoding="utf-8") as saved:
                return json.load(saved)
        except (OSError, ValueError):
            return None

    def save_record(self, number, record):
        self.write(f"{number}.json", (json.dumps(record, indent=2) + "\n").encode("utf-8"))

    def body_name(self, number):
        record = self.record(number)
        if record is None:
            return None
        return f"{number}.age" if record["box"] == "security" else f"{number}.txt"

    def add(self, body, content_type, box, key_hash):
        with LOCK:
            number = self.next_number()
            extension = "age" if box == "security" else "txt"
            self.write(f"{number}.{extension}", body)
            self.save_record(
                number,
                {
                    "number": number,
                    "key_hash": key_hash.lower(),
                    "status": "received",
                    "duplicate_of": None,
                    "fixed_in": None,
                    "reason": None,
                    "box": box,
                    "time": int(time.time()),
                    "content_type": content_type,
                    "bytes": len(body),
                },
            )
        return number

    def remove(self, number):
        with LOCK:
            name = self.body_name(number)
            for gone in (name, f"{number}.json"):
                if gone:
                    try:
                        os.remove(self.path(gone))
                    except FileNotFoundError:
                        pass

    def numbers(self):
        found = []
        for name in os.listdir(self.folder):
            match = re.fullmatch(r"([0-9]+)\.json", name)
            if match:
                found.append(int(match.group(1)))
        return sorted(found)


# The most a profile may be, in bytes.
PROFILE_MAX = 64 * 1024


class Refused(Exception):
    """Why a body is no profile: the field, and what is wrong with it."""

    def __init__(self, at, why):
        super().__init__(f"{at}: {why}" if at else why)


def words(*allowed):
    def check(value, at):
        if value not in allowed or not isinstance(value, str):
            raise Refused(at, "not one of " + " ".join(allowed))

    return check


def shows(character):
    """Whether a character shows, or is a plain space."""
    code = ord(character)
    if character != " " and (character.isspace() or unicodedata.category(character) == "Cc"):
        return False
    return not any(
        low <= code <= high
        for low, high in [
            (0xAD, 0xAD), (0x34F, 0x34F), (0x61C, 0x61C), (0x115F, 0x1160),
            (0x17B4, 0x17B5), (0x180B, 0x180F), (0x200B, 0x200F), (0x202A, 0x202E),
            (0x2060, 0x206F), (0x2800, 0x2800), (0x3164, 0x3164), (0xFFA0, 0xFFA0),
            (0xD800, 0xDFFF), (0xE000, 0xF8FF), (0xFE00, 0xFE0F), (0xFEFF, 0xFEFF),
            (0xFFF0, 0xFFFF), (0x1BCA0, 0x1BCA3), (0x1D173, 0x1D17A), (0xE0000, 0x10FFFF),
        ]
    )  # fmt: skip


def string(ok, why):
    def check(value, at):
        if not isinstance(value, str) or not ok(value):
            raise Refused(at, why)

    return check


def pattern(expression, why):
    return string(re.compile(expression).fullmatch, why)


def number(low, high):
    def check(value, at):
        if type(value) is not int or not low <= value <= high:
            raise Refused(at, f"not a number from {low} to {high}")

    return check


def boolean(value, at):
    if type(value) is not bool:
        raise Refused(at, "not true or false")


def or_null(check):
    def checked(value, at):
        if value is not None:
            check(value, at)

    return checked


def object_of(fields, optional=None):
    """An object with every key of `fields`, those of `optional` if it
    likes, and no other."""
    optional = optional or {}

    def check(value, at):
        if not isinstance(value, dict):
            raise Refused(at, "not an object")
        for key in value:
            if key not in fields and key not in optional:
                raise Refused(at, f"unknown field `{key}`")
        for key, field in [*fields.items(), *optional.items()]:
            path = f"{at}.{key}" if at else key
            if key in value:
                field(value[key], path)
            elif key in fields:
                raise Refused(at, f"missing field `{key}`")

    return check


def list_of(item, most):
    def check(value, at):
        if not isinstance(value, list):
            raise Refused(at, "not a list")
        if len(value) > most:
            raise Refused(at, f"more than {most}")
        for index, one in enumerate(value):
            item(one, f"{at}[{index}]")

    return check


TEXT_FIELD = or_null(
    string(
        lambda text: 1 <= len(text) <= 64
        and all(map(shows, text))
        and text == text.strip(" ")
        and "  " not in text,
        "a text is 1 to 64 characters that show, with single spaces between them",
    )
)
DEVICE_ID = pattern(
    r"[0-9a-f]{4}:[0-9a-f]{4}", "an ID is four lowercase hex digits, a colon and four more"
)
DRIVER = or_null(pattern(r"[a-z0-9_-]{1,32}", "a driver is 1 to 32 lowercase letters, digits, - and _"))
STATE = words("working", "not-told", "basic", "no-driver", "failed")
MARKED = {"marked": words("problems")}
PCI_DEVICE = object_of(
    {
        "bus": words("pci"),
        "id": DEVICE_ID,
        "subsystem": or_null(DEVICE_ID),
        "class": pattern(r"[0-9a-f]{4}", "a PCI class is four lowercase hex digits"),
        "driver": DRIVER,
        "state": STATE,
    },
    MARKED,
)
USB_DEVICE = object_of(
    {
        "bus": words("usb"),
        "id": DEVICE_ID,
        "class": pattern(
            r"(?!0f)[0-9a-f]{2}", "a USB class is two lowercase hex digits, and never 0f"
        ),
        "place": or_null(words("built-in", "plugged-in")),
        "driver": DRIVER,
        "state": STATE,
    },
    MARKED,
)


def device(value, at):
    bus = value.get("bus") if isinstance(value, dict) else None
    if bus not in ("pci", "usb"):
        raise Refused(at, "a device is on pci or usb")
    (PCI_DEVICE if bus == "pci" else USB_DEVICE)(value, at)


COUNT = number(1, 65535)
PROFILE = object_of(
    {
        "format": words("dukovo-hardware-profile 1"),
        "system": object_of(
            {
                "version": pattern(r"(?=.{1,64}$)[0-9][0-9A-Za-z.+-]*", "not a version"),
                "channel": or_null(words("stable", "beta", "nightly")),
                "edition": or_null(words("server", "desktop")),
            }
        ),
        "first_share": boolean,
        "machine": object_of(
            {
                "maker": TEXT_FIELD,
                "model": TEXT_FIELD,
                "family": TEXT_FIELD,
                "kind": or_null(words("desktop", "laptop", "mini", "server", "tablet", "other")),
                "virtual": or_null(words("kvm", "vmware", "hyper-v", "xen", "virtualbox", "other")),
            }
        ),
        "board": object_of({"maker": TEXT_FIELD, "name": TEXT_FIELD}),
        "firmware": object_of(
            {
                "maker": TEXT_FIELD,
                "version": TEXT_FIELD,
                "year": or_null(number(1980, 2100)),
                "boot": or_null(words("uefi", "bios")),
                "secure_boot": or_null(boolean),
                "tpm": or_null(words("1.2", "2.0")),
            }
        ),
        "processor": object_of(
            {
                "vendor": TEXT_FIELD,
                "family": or_null(number(0, 65535)),
                "model": or_null(number(0, 65535)),
                "stepping": or_null(number(0, 65535)),
                "microcode": or_null(
                    pattern(
                        r"0x[0-9a-f]{1,8}",
                        "a microcode revision is 0x and 1 to 8 lowercase hex digits",
                    )
                ),
                "name": TEXT_FIELD,
                "sockets": COUNT,
                "cores": COUNT,
                "threads": COUNT,
                "hybrid": boolean,
            }
        ),
        "memory": object_of(
            {
                "gib": number(0, 1048576),
                "kind": or_null(
                    words("DDR", "DDR2", "DDR3", "DDR4", "DDR5", "LPDDR3", "LPDDR4", "LPDDR5", "other")
                ),
                "speed": or_null(COUNT),
                "modules": or_null(number(1, 1024)),
                "ecc": or_null(boolean),
            }
        ),
        "devices": list_of(device, 256),
        "disks": list_of(
            object_of(
                {
                    "bus": words("nvme", "sata", "sas", "usb", "virtio", "mmc", "raid", "other"),
                    "model": TEXT_FIELD,
                    "firmware": TEXT_FIELD,
                    "gb": number(0, 1048576),
                    "solid_state": or_null(boolean),
                }
            ),
            32,
        ),
        "monitors": list_of(
            object_of(
                {
                    "maker": or_null(pattern(r"[A-Z]{3}", "a monitor's maker is three capital letters")),
                    "product": or_null(
                        pattern(r"[0-9a-f]{4}", "a monitor's product is four lowercase hex digits")
                    ),
                    "name": TEXT_FIELD,
                    "width": COUNT,
                    "height": COUNT,
                    "hz": or_null(number(1, 1000)),
                }
            ),
            8,
        ),
    }
)


def once_each(pairs):
    value = {}
    for key, item in pairs:
        if key in value:
            raise Refused("", f"duplicate field `{key}`")
        value[key] = item
    return value


def not_a_number(word):
    raise Refused("", f"{word} is not JSON")


def check_profile(body):
    """Raises Refused unless `body` is a profile and nothing more."""
    try:
        value = json.loads(
            body.decode("utf-8"), object_pairs_hook=once_each, parse_constant=not_a_number
        )
    except (UnicodeDecodeError, json.JSONDecodeError, RecursionError) as error:
        raise Refused("", f"not JSON: {error}") from None
    PROFILE(value, "")


class Profiles:
    """The hardware profiles in a folder: the body, and the record beside
    it."""

    def __init__(self, store):
        self.store = store
        os.makedirs(store.path("profiles"), exist_ok=True)

    def ids(self):
        names = os.listdir(self.store.path("profiles"))
        return sorted(name[:-7] for name in names if name.endswith(".record"))

    def record(self, profile_id):
        try:
            with open(self.store.path(f"profiles/{profile_id}.record"), encoding="utf-8") as saved:
                return json.load(saved)
        except (OSError, ValueError):
            return None

    def body(self, profile_id):
        with open(self.store.path(f"profiles/{profile_id}.json"), "rb") as saved:
            return saved.read()

    def of_key(self, key_hash):
        """The ID and record of the profile this key has, or None."""
        for profile_id in self.ids():
            record = self.record(profile_id)
            if record["key_hash"] == key_hash:
                return profile_id, record
        return None

    def add(self, body, key_hash):
        """The ID and record of the profile this key has, which is `body`
        unless it had one."""
        with LOCK:
            found = self.of_key(key_hash)
            if found:
                return found
            profile_id = os.urandom(16).hex()
            record = {"key_hash": key_hash, "day": today().isoformat()}
            os.makedirs(self.store.path("profiles"), exist_ok=True)
            with open(self.store.path(f"profiles/{profile_id}.json"), "wb") as out:
                out.write(body)
            with open(self.store.path(f"profiles/{profile_id}.record"), "w", encoding="utf-8") as out:
                json.dump(record, out)
        return profile_id, record

    def remove(self, profile_id):
        with LOCK:
            for name in (f"{profile_id}.record", f"{profile_id}.json"):
                try:
                    os.remove(self.store.path(f"profiles/{name}"))
                except FileNotFoundError:
                    pass


def today():
    return datetime.datetime.now(datetime.timezone.utc).date()


def counted_from(record):
    """The first day whose totals can count a profile: the day after it
    came."""
    return (datetime.date.fromisoformat(record["day"]) + datetime.timedelta(days=1)).isoformat()


class Server(http.server.ThreadingHTTPServer):
    """HTTPS: each connection's handshake runs in the thread that serves
    it, so that a client that stalls in it holds up no one else."""

    allow_reuse_address = True

    def __init__(self, address, store, context, profiles=True):
        super().__init__(address, Handler)
        self.store = store
        self.context = context
        self.profiles = Profiles(store) if profiles else None

    def handle_error(self, request, client_address):
        """Says what went wrong without the client's address, which the
        base class would print."""
        say(f"a connection failed: {sys.exc_info()[0].__name__}", stream=sys.stderr)


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = IDLE_SECONDS
    body_taken = 0

    def setup(self):
        # The handshake is bound by the same limit as the rest of the
        # connection: the socket's own timeout is the one it runs under.
        self.request.settimeout(IDLE_SECONDS)
        self.request = self.server.context.wrap_socket(self.request, server_side=True)
        super().setup()

    def version_string(self):
        return "report-server"

    def finish(self):
        super().finish()
        self.request.close()

    def log_message(self, *_):
        """Logs nothing: a request's line would carry the client's address."""

    def reply(self, status, answer=None):
        data = b"" if answer is None else (json.dumps(answer) + "\n").encode("utf-8")
        self.send_response(status)
        if answer is not None:
            self.send_header("Content-Type", "application/json")
        if status != 204:
            self.send_header("Content-Length", str(len(data)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(data)
        self.close_connection = True

    def refuse(self, status, why):
        self.drain_body()
        self.reply(status, {"error": why})

    def drain_body(self):
        """Reads and drops what the client still sends of the body. A
        client sends all of it before it reads the answer, and a server
        that closes the connection with some unread makes it reset, so
        the client never sees why it was refused."""
        raw = self.headers.get("Content-Length", "")
        left = min(int(raw), DRAIN_MAX) if raw.isascii() and raw.isdigit() else 0
        left -= self.body_taken
        while left > 0:
            chunk = self.rfile.read(min(left, 65536))
            if not chunk:
                break
            left -= len(chunk)

    def number_in_path(self, prefix):
        """The number a path `prefix/N` names, or None."""
        if not self.path.startswith(prefix):
            return None
        rest = self.path[len(prefix) :]
        return int(rest) if NUMBER.fullmatch(rest) else None

    def profile_path(self):
        """Whether the path is one of the profiles', on a server that
        takes them."""
        return self.server.profiles is not None and (
            self.path == "/v1/profiles" or self.path.startswith("/v1/profiles/")
        )

    def post_profile(self):
        raw = self.headers.get("Content-Type")
        if raw is None:
            return self.refuse(415, "Content-Type is missing")
        media, *parameters = [part.strip().lower() for part in raw.split(";")]
        for parameter in parameters:
            charset = parameter.partition("charset=")[2].strip('"')
            if parameter.startswith("charset=") and charset != "utf-8":
                return self.refuse(415, "the text is UTF-8")
        if media != "application/json":
            return self.refuse(415, "a profile is application/json")
        length = self.body_length("profile", PROFILE_MAX)
        if length is None:
            return
        key_hash = self.headers.get("Profile-Key-Hash", "")
        if not HASH.fullmatch(key_hash):
            return self.refuse(
                400, "Profile-Key-Hash is the SHA-256 of the key, in 64 lowercase hex digits"
            )
        body = self.rfile.read(length)
        self.body_taken = len(body)
        if len(body) != length:
            return self.refuse(400, "the body is not as long as its Content-Length")
        # The key comes before the body, as at reports.dukovo.org.
        found = self.server.profiles.of_key(key_hash)
        if not found:
            try:
                check_profile(body)
            except Refused as why:
                return self.refuse(422, str(why)[:200])
        profile_id, record = found or self.server.profiles.add(body, key_hash)
        say(f"profile received: {length} bytes")
        self.reply(201, {"id": profile_id, "counted_from": counted_from(record)})

    def delete_profile(self):
        profile_id = self.path.removeprefix("/v1/profiles/")
        record = None
        if PROFILE_ID.fullmatch(profile_id):
            record = self.server.profiles.record(profile_id)
        if record is None:
            return self.refuse(404, "no such profile")
        given = self.headers.get("Profile-Key", "")
        held = HASH.fullmatch(given) and hmac.compare_digest(
            hashlib.sha256(bytes.fromhex(given)).hexdigest(), record["key_hash"]
        )
        if not held:
            return self.refuse(403, "Profile-Key is the profile's key, in 64 lowercase hex digits")
        self.server.profiles.remove(profile_id)
        say("profile deleted")
        self.reply(204)

    def totals(self):
        try:
            with open(self.server.store.path("totals.json"), "rb") as saved:
                data = saved.read()
        except FileNotFoundError:
            return self.refuse(404, "no profiles have been counted yet")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "public, max-age=3600")
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(data)
        self.close_connection = True

    def do_POST(self):
        if self.profile_path():
            if self.path == "/v1/profiles":
                return self.post_profile()
            return self.not_allowed()
        if self.path != "/v1/reports":
            return self.refuse(404, "no such page")
        fields = self.fields()
        if fields is None:
            return
        content_type, box, key_hash = fields
        length = self.body_length("report", BODY_MAX)
        if length is None:
            return
        body = self.rfile.read(length)
        self.body_taken = len(body)
        if len(body) != length:
            return self.refuse(400, "the body is shorter than its Content-Length")
        number = self.server.store.add(body, content_type, box, key_hash)
        say(f"report {number} received: {length} bytes, box {box}")
        self.reply(201, {"number": number, "status": "received"})

    def fields(self):
        """The content type, box and key hash of a report being sent, or
        None once the request is refused."""
        raw = self.headers.get("Content-Type")
        if raw is None:
            return self.refuse(415, "Content-Type is missing")
        media, *parameters = [part.strip().lower() for part in raw.split(";")]
        for parameter in parameters:
            charset = parameter.partition("charset=")[2].strip('"')
            if parameter.startswith("charset=") and charset != "utf-8":
                return self.refuse(415, "a report is UTF-8 text")
        box = self.headers.get("Report-Box")
        if media == TEXT and box is None:
            box = "none"
        elif media == AGE and box == "security":
            pass
        elif media in (TEXT, AGE):
            return self.refuse(
                400, "Report-Box: security goes with application/age-encryption, and only with it"
            )
        else:
            return self.refuse(415, "a report is text/plain or application/age-encryption")
        key_hash = self.headers.get("Report-Key-Hash", "")
        if not HASH.fullmatch(key_hash):
            return self.refuse(
                400, "Report-Key-Hash is the SHA-256 of the key, in 64 lowercase hex digits"
            )
        return raw, box, key_hash

    def body_length(self, what, most):
        """How long the body is, or None once the request is refused."""
        if "chunked" in self.headers.get("Transfer-Encoding", "").lower():
            return self.refuse(411, "Content-Length is needed")
        raw = self.headers.get("Content-Length")
        if raw is None:
            return self.refuse(411, "Content-Length is needed")
        if not raw.isascii() or not raw.isdigit():
            return self.refuse(400, "Content-Length is a number of bytes")
        length = int(raw)
        if length == 0:
            return self.refuse(400, f"the {what} is empty")
        if length > most:
            return self.refuse(413, f"a {what} is at most {most // 1024} KiB")
        return length

    def keyed(self):
        """The report the path names, once the request shows its key:
        (store, number, record). None once the request is refused."""
        number = self.number_in_path("/v1/reports/")
        record = self.server.store.record(number) if number else None
        if record is None:
            return self.refuse(404, "no such report")
        given = self.headers.get("Report-Key", "")
        if not HASH.fullmatch(given):
            return self.refuse(403, "Report-Key is the report's key, in 64 lowercase hex digits")
        hashed = hashlib.sha256(bytes.fromhex(given)).hexdigest()
        if not hmac.compare_digest(hashed, record["key_hash"]):
            return self.refuse(403, "that is not the report's key")
        return self.server.store, number, record

    def do_GET(self):
        if self.profile_path():
            if self.path == "/v1/profiles/totals.json":
                return self.totals()
            return self.not_allowed()
        found = self.keyed()
        if found is None:
            return
        _, number, record = found
        self.reply(
            200,
            {
                "number": number,
                "status": record["status"],
                "duplicate_of": record["duplicate_of"],
                "fixed_in": record["fixed_in"],
                "reason": record["reason"],
            },
        )

    def do_DELETE(self):
        if self.profile_path():
            if self.path == "/v1/profiles":
                return self.not_allowed()
            return self.delete_profile()
        found = self.keyed()
        if found is None:
            return
        store, number, _ = found
        store.remove(number)
        say(f"report {number} deleted")
        self.reply(204)

    def not_allowed(self):
        self.refuse(405, "only POST, GET and DELETE")

    do_PUT = do_PATCH = do_HEAD = not_allowed


def say(line, stream=None):
    print(line, file=stream or sys.stdout, flush=True)


def serve(arguments):
    options = flags(arguments, {"--port", "--cert", "--key", "--dir", "--bind", "--profiles"})
    profiles = options.get("--profiles", "on")
    if profiles not in ("on", "off"):
        sys.exit("--profiles is on or off")
    missing = [name for name in ("--port", "--cert", "--key", "--dir") if name not in options]
    if missing:
        sys.exit(f"serve needs {', '.join(missing)}")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    context.load_cert_chain(options["--cert"], options["--key"])
    store = Store(options["--dir"])
    address = (options.get("--bind", ""), int(options["--port"]))
    server = Server(address, store, context, profiles == "on")
    say("report server ready")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


def flags(arguments, names):
    """The `--name value` pairs of `arguments`, which hold nothing else."""
    found = {}
    rest = iter(arguments)
    for name in rest:
        if name not in names:
            sys.exit(f"unknown option {name}")
        try:
            found[name] = next(rest)
        except StopIteration:
            sys.exit(f"{name} needs a value")
    return found


def report_number(text):
    if not NUMBER.fullmatch(text):
        sys.exit(f"{text} is not a report number")
    return int(text)


def set_status(arguments):
    if len(arguments) < 3:
        sys.exit(
            "usage: set-status DIR NUMBER STATUS [--fixed-in VERSION] [--duplicate-of NUMBER] [--reason TEXT]"
        )
    folder, number, status = arguments[0], report_number(arguments[1]), arguments[2]
    if status not in STATUSES:
        sys.exit(f"the status is one of {', '.join(STATUSES)}, not {status}")
    options = flags(arguments[3:], {"--fixed-in", "--duplicate-of", "--reason"})
    duplicate_of = options.get("--duplicate-of")
    store = Store(folder)
    with LOCK:
        record = store.record(number)
        if record is None:
            sys.exit(f"there is no report {number} in {folder}")
        record["status"] = status
        record["fixed_in"] = options.get("--fixed-in")
        record["duplicate_of"] = report_number(duplicate_of) if duplicate_of else None
        record["reason"] = options.get("--reason")
        store.save_record(number, record)
    say(f"report {number}: {status}")


def show(arguments):
    if len(arguments) != 2:
        sys.exit("usage: show DIR NUMBER")
    store, number = Store(arguments[0]), report_number(arguments[1])
    name = store.body_name(number)
    if name is None:
        sys.exit(f"there is no report {number} in {arguments[0]}")
    with open(store.path(name), "rb") as body:
        sys.stdout.buffer.write(body.read())
        sys.stdout.buffer.flush()


def list_reports(arguments):
    if len(arguments) != 1:
        sys.exit("usage: list DIR")
    store = Store(arguments[0])
    for number in store.numbers():
        record = store.record(number)
        came = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(record["time"]))
        say(f"{number} {record['status']} {record['box']} {record['bytes']} bytes {came}")


def list_profiles(arguments):
    if len(arguments) != 1:
        sys.exit("usage: profiles DIR")
    profiles = Profiles(Store(arguments[0]))
    for profile_id in profiles.ids():
        day = profiles.record(profile_id)["day"]
        say(f"{profile_id} {len(profiles.body(profile_id))} bytes {day}")


def show_profile(arguments):
    if len(arguments) not in (1, 2):
        sys.exit("usage: show-profile DIR [ID]")
    profiles = Profiles(Store(arguments[0]))
    start = arguments[1] if len(arguments) == 2 else ""
    found = [profile_id for profile_id in profiles.ids() if profile_id.startswith(start)]
    if len(found) != 1:
        which = f"profile {start}" if start else "one profile"
        sys.exit(f"there is not {which} in {arguments[0]}: {len(found)} are")
    sys.stdout.buffer.write(profiles.body(found[0]))
    sys.stdout.buffer.flush()


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def read(folder, name):
    with open(os.path.join(folder, name), "rb") as saved:
        return saved.read()


# A profile with something in every field, in the form reportd(8) writes.
SAMPLE = """{
  "format": "dukovo-hardware-profile 1",
  "system": {"version": "1.0.0-alpha.2", "channel": "beta", "edition": "server"},
  "first_share": true,
  "machine": {"maker": "Dell Inc.", "model": "OptiPlex 7040", "family": "OptiPlex", "kind": "desktop", "virtual": null},
  "board": {"maker": "Dell Inc.", "name": "0Y7WYT"},
  "firmware": {"maker": "Dell Inc.", "version": "1.23.0", "year": 2023, "boot": "uefi", "secure_boot": false, "tpm": "2.0"},
  "processor": {"vendor": "GenuineIntel", "family": 6, "model": 94, "stepping": 3, "microcode": "0xf0", "name": "Intel(R) Core(TM) i7-6700 CPU @ 3.40GHz", "sockets": 1, "cores": 4, "threads": 8, "hybrid": false},
  "memory": {"gib": 32, "kind": "DDR4", "speed": 2133, "modules": 4, "ecc": false},
  "devices": [
    {"bus": "pci", "id": "8086:15b7", "subsystem": "1028:06b9", "class": "0200", "driver": "radix-e1000", "state": "working", "marked": "problems"},
    {"bus": "usb", "id": "046d:c52b", "class": "03", "place": "plugged-in", "driver": null, "state": "no-driver"}
  ],
  "disks": [
    {"bus": "nvme", "model": "Samsung SSD 970 EVO Plus 1TB", "firmware": "2B2QEXM7", "gb": 1000, "solid_state": true}
  ],
  "monitors": [
    {"maker": "DEL", "product": "a0c4", "name": "DELL U2415", "width": 1920, "height": 1200, "hz": 60}
  ]
}
""".encode()


class Selftest:
    """A server on a free port, and the cases of the protocol put to it."""

    def __init__(self, folder, profiles="on"):
        self.folder = folder
        self.profiles = profiles
        self.reports = os.path.join(folder, "reports")
        self.port = free_port()
        self.failed = 0
        self.keys = {}

    def check(self, passed, what):
        if not passed:
            self.failed += 1
            print(f"selftest: FAILED: {what}", flush=True)

    def start(self):
        cert = os.path.join(self.folder, "cert.pem")
        key = os.path.join(self.folder, "key.pem")
        made = subprocess.run(
            ["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1"]
            + ["-nodes", "-keyout", key, "-out", cert, "-days", "2", "-subj", "/CN=selftest"]
            + ["-addext", "subjectAltName=IP:127.0.0.1"],
            capture_output=True,
            check=False,
        )
        if made.returncode != 0:
            sys.exit(
                "selftest: openssl made no certificate: " + made.stderr.decode("utf-8", "replace")
            )
        # The client trusts the certificate as its own authority, which
        # the strict checks of a newer Python refuse for a want of key
        # identifiers some openssl configurations leave out.
        self.context = ssl.create_default_context(cafile=cert)
        self.context.verify_flags &= ~ssl.VERIFY_X509_STRICT
        self.server = subprocess.Popen(
            [sys.executable, "-I", os.path.abspath(__file__), "serve", "--port", str(self.port)]
            + ["--cert", cert, "--key", key, "--dir", self.reports, "--bind", "127.0.0.1"]
            + ["--profiles", self.profiles],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
        ready = self.server.stdout.readline().decode("utf-8", "replace").strip()
        self.check(ready == "report server ready", f'the server says "{ready}" when it listens')

    def tool(self, *arguments):
        """Runs this file's command line, as a person at the lab PC does."""
        command = [sys.executable, "-I", os.path.abspath(__file__)] + list(arguments)
        return subprocess.run(command, capture_output=True, check=False)

    def ask(self, method, path, body=None, headers=None):
        """One request over TLS: the status, and the answer's JSON or None."""
        connection = http.client.HTTPSConnection(
            "127.0.0.1", self.port, context=self.context, timeout=20
        )
        try:
            connection.request(method, path, body=body, headers=headers or {})
            response = connection.getresponse()
            data = response.read()
        finally:
            connection.close()
        return response.status, (json.loads(data) if data else None)

    def post(self, body, kind=TEXT + "; charset=utf-8", box=None):
        """Sends a report with a key of its own, which is kept to ask for it."""
        key = os.urandom(32)
        headers = {"Content-Type": kind, "Report-Key-Hash": hashlib.sha256(key).hexdigest()}
        if box:
            headers["Report-Box"] = box
        status, answer = self.ask("POST", "/v1/reports", body, headers)
        if status == 201:
            self.keys[answer["number"]] = key
        return status, answer

    def key_of(self, number):
        return {"Report-Key": self.keys[number].hex()}

    def status_of(self, number):
        return self.ask("GET", f"/v1/reports/{number}", headers=self.key_of(number))

    def count(self):
        return len(Store(self.reports).numbers())

    def run(self):
        text = "Dukovo problem report\n\n== What happened\nIt stopped, éè.\n".encode()
        self.receives(text)
        self.refuses_what_is_wrong()
        self.keeps_to_its_limit()
        self.answers_to_the_key(text)
        self.changes_status_and_shows()
        self.deletes(text)
        self.takes_profiles()
        self.refuses_what_is_no_profile()

    def post_profile(self, body, key, kind="application/json"):
        headers = {"Content-Type": kind, "Profile-Key-Hash": hashlib.sha256(key).hexdigest()}
        return self.ask("POST", "/v1/profiles", body, headers)

    def takes_profiles(self):
        key = os.urandom(32)
        status, answer = self.post_profile(SAMPLE, key)
        tomorrow = (today() + datetime.timedelta(days=1)).isoformat()
        self.check(status == 201 and answer["counted_from"] == tomorrow, f"a profile: {answer}")
        profile_id = answer["id"]
        self.check(PROFILE_ID.fullmatch(profile_id), f"the ID: {profile_id}")
        again = self.post_profile(SAMPLE.replace(b"32", b"16"), key)
        self.check(again == (status, answer), f"the same key again: {again}")
        shown = self.tool("show-profile", self.reports)
        self.check(shown.stdout == SAMPLE, "show-profile prints the exact bytes")
        listed = self.tool("profiles", self.reports).stdout.decode().splitlines()
        self.check(len(listed) == 1 and listed[0].startswith(profile_id), f"profiles: {listed}")
        status, _ = self.ask("GET", "/v1/profiles/totals.json")
        self.check(status == 404, f"totals before any count: 404, not {status}")
        with open(os.path.join(self.reports, "totals.json"), "wb") as out:
            out.write(b'{"format": "dukovo-hardware-totals 1"}')
        status, answer = self.ask("GET", "/v1/profiles/totals.json")
        self.check(status == 200 and answer["format"], f"totals: {status} {answer}")
        os.remove(os.path.join(self.reports, "totals.json"))
        path = f"/v1/profiles/{profile_id}"
        for what, where, given, wanted in [
            ("a wrong key", path, "0" * 64, 403),
            ("no key", path, "", 403),
            ("an unknown profile", "/v1/profiles/" + "0" * 32, key.hex(), 404),
            ("an ID that is not one", "/v1/profiles/x", key.hex(), 404),
        ]:
            status, _ = self.ask("DELETE", where, headers={"Profile-Key": given})
            self.check(status == wanted, f"deleting with {what}: {wanted}, not {status}")
        status, _ = self.ask("DELETE", path, headers={"Profile-Key": key.hex()})
        self.check(status == 204, f"deleting the profile: 204, not {status}")
        self.check(self.tool("show-profile", self.reports).returncode != 0, "the profile is left")

    def refuses_what_is_no_profile(self):
        changes = [
            ("another format", b"profile 1", b"profile 2", "format"),
            ("an unknown key", b'"ecc": false', b'"ecc": false, "serial": "A"', "memory"),
            ("a missing key", b', "ecc": false', b"", "memory"),
            ("a key twice", b'"ecc": false', b'"ecc": false, "ecc": false', "duplicate field"),
            ("a number as a text", b'"gib": 32', b'"gib": "32"', "memory.gib"),
            ("a number out of range", b'"gb": 1000', b'"gb": -1', "disks[0].gb"),
            ("a fraction", b'"cores": 4', b'"cores": 4.0', "processor.cores"),
            ("two spaces", b"OptiPlex 7040", b"OptiPlex  7040", "machine.model"),
            ("a hidden character", b"0Y7WYT", b"0Y7\\u200bWYT", "board.name"),
            ("a capital ID", b"8086:15b7", b"8086:15B7", "devices[0].id"),
            ("a health device", b'"class": "03"', b'"class": "0f"', "devices[1].class"),
            ("a null mark", b'"marked": "problems"', b'"marked": null', "devices[0].marked"),
            ("another bus", b'"bus": "usb"', b'"bus": "isa"', "devices[1]"),
            ("a second document", b"}\n  ]\n}\n", b"}\n  ]\n}\n{}", "not JSON"),
        ]
        for what, old, new, named in changes:
            body = SAMPLE.replace(old, new, 1)
            status, answer = self.post_profile(body, os.urandom(32))
            refused = status == 422 and named in answer["error"]
            self.check(body != SAMPLE and refused, f"{what}: 422 naming {named}: {status} {answer}")
        key = os.urandom(32)
        for what, body, kind, wanted in [
            ("text/plain", SAMPLE, TEXT, 415),
            ("an empty body", b"", "application/json", 400),
            ("over 64 KiB", b" " * (PROFILE_MAX + 1), "application/json", 413),
        ]:
            status, _ = self.post_profile(body, key, kind)
            self.check(status == wanted, f"a profile of {what}: {wanted}, not {status}")
        headers = {"Content-Type": "application/json"}
        status, _ = self.ask("POST", "/v1/profiles", SAMPLE, headers)
        self.check(status == 400, f"a profile with no key hash: 400, not {status}")
        self.check(not Profiles(Store(self.reports)).ids(), "a refused profile was kept")

    def knows_no_profiles(self):
        status, _ = self.post_profile(SAMPLE, os.urandom(32))
        self.check(status == 404, f"with --profiles off, a profile: 404, not {status}")
        status, _ = self.ask("GET", "/v1/profiles/totals.json")
        self.check(status == 404, f"with --profiles off, the totals: 404, not {status}")

    def receives(self, text):
        age = b"age-encryption.org/v1\n-> X25519 abc\n\nsecret bytes \x00\xff\n"
        first = self.post(text)
        self.check(first == (201, {"number": 1, "status": "received"}), f"number 1: {first}")
        second = self.post(text + b" again")
        self.check(second == (201, {"number": 2, "status": "received"}), f"number 2: {second}")
        boxed = self.post(age, kind=AGE, box="security")
        self.check(boxed == (201, {"number": 3, "status": "received"}), f"number 3: {boxed}")
        self.check(read(self.reports, "1.txt") == text, "1.txt holds the exact bytes")
        self.check(read(self.reports, "3.age") == age, "3.age holds the exact bytes")
        self.check(
            not os.path.exists(os.path.join(self.reports, "3.txt")), "a box report has no .txt"
        )
        record = json.loads(read(self.reports, "1.json"))
        self.check(record["key_hash"] == hashlib.sha256(self.keys[1]).hexdigest(), "the key's hash")
        self.check(record["box"] == "none" and record["status"] == "received", "box and status")
        self.check(record["content_type"] == "text/plain; charset=utf-8", "the content type")
        self.check(json.loads(read(self.reports, "3.json"))["box"] == "security", "the box")

    def refuses_what_is_wrong(self):
        hashed = hashlib.sha256(b"k" * 32).hexdigest()
        cases = [
            ("no key hash", TEXT, {}, 400),
            ("a short key hash", TEXT, {"Report-Key-Hash": hashed[:60]}, 400),
            ("a key hash that is not hex", TEXT, {"Report-Key-Hash": "z" * 64}, 400),
            ("no content type", None, {"Report-Key-Hash": hashed}, 415),
            ("JSON", "application/json", {"Report-Key-Hash": hashed}, 415),
            ("another charset", TEXT + "; charset=latin-1", {"Report-Key-Hash": hashed}, 415),
            ("age without the box", AGE, {"Report-Key-Hash": hashed}, 400),
            ("text in the box", TEXT, {"Report-Key-Hash": hashed, "Report-Box": "security"}, 400),
            ("another box", AGE, {"Report-Key-Hash": hashed, "Report-Box": "other"}, 400),
            ("no length", TEXT, {"Report-Key-Hash": hashed, "Transfer-Encoding": "chunked"}, 411),
        ]
        for what, kind, headers, wanted in cases:
            if kind:
                headers = dict(headers, **{"Content-Type": kind})
            # A body with no length cannot be read past, so none is sent.
            body = None if "Transfer-Encoding" in headers else b"x"
            status, answer = self.ask("POST", "/v1/reports", body, headers)
            self.check(status == wanted and answer["error"], f"{what}: {wanted}, not {status}")
        headers = {"Content-Type": TEXT, "Report-Key-Hash": hashed}
        status, _ = self.ask("POST", "/v1/reports", b"", headers)
        self.check(status == 400, f"an empty report: 400, not {status}")
        status, _ = self.ask("POST", "/v1/other", b"x", headers)
        self.check(status == 404, f"another path: 404, not {status}")
        status, _ = self.ask("PUT", "/v1/reports", b"x", headers)
        self.check(status == 405, f"PUT: 405, not {status}")
        self.check(self.count() == 3, "a refused request left a report")

    def keeps_to_its_limit(self):
        status, answer = self.post(b"x" * BODY_MAX)
        self.check(status == 201, f"256 KiB: 201, not {status} {answer}")
        number = answer["number"]
        self.check(len(read(self.reports, f"{number}.txt")) == BODY_MAX, "all 256 KiB are kept")
        status, answer = self.post(b"x" * (BODY_MAX + 1))
        self.check(status == 413, f"256 KiB and a byte: 413, not {status} {answer}")
        self.check(self.count() == 4, "the refused report was kept")
        self.deleted(number)

    def deleted(self, number):
        status, _ = self.ask("DELETE", f"/v1/reports/{number}", headers=self.key_of(number))
        self.check(status == 204, f"deleting {number}: 204, not {status}")

    def answers_to_the_key(self, text):
        wanted = {"number": 1, "status": "received"}
        wanted.update({"duplicate_of": None, "fixed_in": None, "reason": None})
        self.check(self.status_of(1) == (200, wanted), f"report 1: {self.status_of(1)}")
        wrong = [
            ("another key", {"Report-Key": os.urandom(32).hex()}),
            ("report 2's key", self.key_of(2)),
            ("no key", {}),
            ("a key that is not hex", {"Report-Key": "nonsense"}),
        ]
        for what, headers in wrong:
            status, answer = self.ask("GET", "/v1/reports/1", headers=headers)
            self.check(status == 403 and answer["error"], f"{what}: 403, not {status}")
        for path in ["/v1/reports/99", "/v1/reports/0", "/v1/reports/x", "/v1/reports/1/2"]:
            status, _ = self.ask("GET", path, headers=self.key_of(1))
            self.check(status == 404, f"{path}: 404, not {status}")
        status, _ = self.ask("GET", "/v1/other/1", headers=self.key_of(1))
        self.check(status == 404, f"another path: 404, not {status}")

    def changes_status_and_shows(self):
        text = read(self.reports, "1.txt")
        done = self.tool("set-status", self.reports, "1", "fixed", "--fixed-in", "0.16.1")
        self.check(done.returncode == 0 and b"report 1: fixed" in done.stdout, f"{done.stderr}")
        _, answer = self.status_of(1)
        self.check(answer["status"] == "fixed" and answer["fixed_in"] == "0.16.1", f"{answer}")
        self.tool("set-status", self.reports, "2", "duplicate", "--duplicate-of", "1")
        _, answer = self.status_of(2)
        self.check(answer["status"] == "duplicate" and answer["duplicate_of"] == 1, f"{answer}")
        self.tool("set-status", self.reports, "3", "wont-fix", "--reason", "works as designed")
        _, answer = self.status_of(3)
        self.check(answer["status"] == "wont-fix", f"{answer}")
        self.check(answer["reason"] == "works as designed", f"{answer}")
        self.tool("set-status", self.reports, "1", "confirmed")
        _, answer = self.status_of(1)
        self.check(answer["status"] == "confirmed" and answer["fixed_in"] is None, f"{answer}")
        self.check(self.tool("set-status", self.reports, "1", "solved").returncode != 0, "status")
        self.check(self.tool("set-status", self.reports, "99", "fixed").returncode != 0, "number")
        shown = self.tool("show", self.reports, "1")
        self.check(shown.returncode == 0 and shown.stdout == text, "show prints the exact bytes")
        self.check(self.tool("show", self.reports, "99").returncode != 0, "show of no report")
        listed = self.tool("list", self.reports).stdout.decode().splitlines()
        self.check(len(listed) == 3, f"list has a line for each report: {listed}")
        self.check(listed[0].startswith("1 confirmed none "), f"list: {listed[0]}")
        self.check(listed[2].startswith("3 wont-fix security "), f"list: {listed[2]}")

    def deletes(self, text):
        status, _ = self.ask("DELETE", "/v1/reports/1", headers={"Report-Key": "0" * 64})
        self.check(status == 403, f"deleting with a wrong key: 403, not {status}")
        self.check(os.path.exists(os.path.join(self.reports, "1.txt")), "a wrong key deleted it")
        status, _ = self.ask("DELETE", "/v1/reports/99", headers=self.key_of(1))
        self.check(status == 404, f"deleting an unknown report: 404, not {status}")
        self.deleted(1)
        self.deleted(3)
        for name in ["1.txt", "1.json", "3.age", "3.json"]:
            self.check(not os.path.exists(os.path.join(self.reports, name)), f"{name} is left")
        status, _ = self.status_of(1)
        self.check(status == 404, f"a deleted report: 404, not {status}")
        status, answer = self.post(text)
        self.check(status == 201 and answer["number"] == 5, f"numbers are not reused: {answer}")

    def finish(self):
        self.server.terminate()
        output = self.server.stdout.read().decode("utf-8", "replace")
        self.server.wait()
        self.check("127.0.0.1" not in output, f"the server printed an address: {output!r}")
        for folder, _, names in os.walk(self.reports):
            for name in names:
                self.check(b"127.0.0.1" not in read(folder, name), f"{name} holds an address")


def selftest():
    with tempfile.TemporaryDirectory(prefix="report-server-") as folder:
        test = Selftest(folder)
        test.start()
        try:
            test.run()
        finally:
            test.finish()
        failed = test.failed
        test = Selftest(folder, profiles="off")
        test.start()
        try:
            test.knows_no_profiles()
        finally:
            test.finish()
    if failed + test.failed:
        sys.exit(f"selftest: {failed + test.failed} checks failed")
    print("selftest passed")


COMMANDS = {
    "serve": serve,
    "set-status": set_status,
    "show": show,
    "list": list_reports,
    "profiles": list_profiles,
    "show-profile": show_profile,
}


def main(arguments):
    if arguments == ["selftest"]:
        return selftest()
    if arguments and arguments[0] in COMMANDS:
        return COMMANDS[arguments[0]](arguments[1:])
    sys.exit(__doc__.split("\n\n")[1])


if __name__ == "__main__":
    main(sys.argv[1:])
