# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""open-webui-server: Open WebUI as the service of its bundle, and the
command that makes its administrator.

"open-webui-server serve" is the service open-webui, which Spark runs as
the account open-webui in its data folder ($HOME). It sets the environment
Open WebUI reads (its data folder, its secret key, Ollama on this machine,
nothing fetched from the network), then runs Open WebUI's ASGI app with
uvicorn on the socket Spark holds for port 8080 (ADR 0477), over HTTPS when
the service is given a certificate (ADR 0512), which SIGHUP reads again.
Until Open WebUI has an administrator, every request is answered with a
503 page that says to run "elevate open-webui-server admin": Open WebUI
makes whoever signs up first its administrator, and nobody on the network
should get there before the machine's administrator.

"open-webui-server admin" makes that administrator, or with --reset sets a
new password for it. It runs as root, through elevate, and never runs Open
WebUI's code: it asks its questions and leaves a request in the data
folder, which the service, as its account, takes within a second and
carries out through Open WebUI's own models, so that the hash of the
password and the rows are upstream's, and answers in a file the command
reads.

When it misbehaves: this program's log lines start with
"open-webui-server:" and the rest of the service's log is Open WebUI's,
all on standard error. The boot test open-webui runs both commands;
test_open_webui_server.py tests what runs without Open WebUI, at each
build of the bundle.
"""

import argparse
import asyncio
import base64
import contextlib
import getpass
import json
import logging
import os
import pwd
import re
import secrets
import signal
import socket
import ssl
import stat
import subprocess
import sys
import time
from pathlib import Path

# The service's data folder, /shared/services/ID/ACCOUNT (ADR 0385), where
# the admin command leaves its request unless told another.
DATA_FOLDER = "/shared/services/com.openwebui.open-webui/open-webui"
# The service, which carries the admin command's requests out.
SERVICE = "open-webui"
# The descriptor of the socket Spark holds for the service, the first after
# standard error, as sd_listen_fds(3) passes it.
SOCKET_DESCRIPTOR = 3
# The port the service listens on when Spark passes no socket, as when it
# is run by hand: Open WebUI's own.
PORT = 8080
# The file of the data folder that keeps the secret key, by the name
# upstream's "open-webui serve" gives it.
SECRET_KEY_FILE = ".webui_secret_key"
SECRET_KEY_BYTES = 32
# The seconds a stop gives the requests in flight to finish, an answer
# Ollama is streaming among them; the service's stop timeout is longer.
STOP_WAIT = 10
# How often the service looks for a request of the admin command, and
# asks the database whether there is an administrator yet.
LOOK_INTERVAL = 1.0
# The admin command's request, in the data folder, and the start of the
# name of the service's answer, which ends with the request's id, 32 hex
# digits.
REQUEST_FILE = ".admin-request"
ANSWER_PREFIX = ".admin-answer-"
REQUEST_ID = re.compile("[0-9a-f]{32}")
# The most bytes a request or an answer holds.
MESSAGE_LIMIT = 64 * 1024
# How long the service leaves a request that does not read, which its
# command may still be writing, from its last change.
UNREAD_WAIT = 10
# How long the admin command waits for the service to take its request,
# and then for its answer, in seconds; the service drops a request found
# after both. It says that it waits after WAIT_TELL, and looks for the
# answer every POLL_INTERVAL.
REQUEST_WAIT = 120
ANSWER_WAIT = 60
WAIT_TELL = 2
POLL_INTERVAL = 0.2
# The command that makes the administrator, which the 503 page names.
ADMIN_COMMAND = "elevate open-webui-server admin"
# The name of an administrator made without --name, as Open WebUI's own
# WEBUI_ADMIN_NAME has it.
DEFAULT_NAME = "Admin"

log = logging.getLogger("open-webui-server")


class Refusal(Exception):
    """What stops a command, in words for the administrator."""


# The environment


def service_environment(data, secret_key, https):
    """The environment Open WebUI runs with, as two dicts: the service's
    own settings, and defaults that give way to the same variables in the
    service's environment, where an administrator may set Open WebUI's
    settings (service.toml(5), environment). Most of Open WebUI's settings
    only seed its database at the first start; after that, its admin pages
    change them."""
    own = {
        # Upstream keeps both in its package by default, which is the
        # bundle's and read-only. Open WebUI copies its static files into
        # STATIC_DIR at each start.
        "DATA_DIR": str(data),
        "STATIC_DIR": str(data / "static"),
        # Open WebUI refuses to start without it.
        "WEBUI_SECRET_KEY": secret_key,
        # As upstream's "open-webui serve" sets it: Open WebUI then finds
        # its page in its package and its version in its metadata.
        "FROM_INIT_PY": "true",
        # The rollback journal, not WAL: SQLite keeps a WAL database's index
        # in a shared writable mapping of its -shm file, which Radix gives
        # only under /dev/shm, so Open WebUI's first query would fail with
        # a disk I/O error (ports/sqlite/build.sh, ADR 0511).
        "DATABASE_ENABLE_SQLITE_WAL": "false",
    }
    defaults = {
        # As upstream's image: no pages of API documentation.
        "ENV": "prod",
        # SQLite's own default for the rollback journal. Open WebUI's,
        # NORMAL, suits WAL; with the rollback journal, a power failure at
        # the wrong moment could corrupt the database.
        "DATABASE_SQLITE_PRAGMA_SYNCHRONOUS": "FULL",
        # Set, Open WebUI does not probe ports 11434 and 12434 at start.
        "OLLAMA_BASE_URL": "http://127.0.0.1:11434",
        # Nothing fetched from Hugging Face, and no version check. Updates
        # come with the bundle, so the version check stays off even when
        # an administrator turns offline mode off.
        "OFFLINE_MODE": "true",
        "ENABLE_VERSION_UPDATE_CHECK": "false",
        # Otherwise Open WebUI lists the models of api.openai.com.
        "ENABLE_OPENAI_API": "false",
        # No links to openwebui.com, and no pip at start: the machine has
        # no compiler for what a tool's requirements would build.
        "ENABLE_COMMUNITY_SHARING": "false",
        "ENABLE_PIP_INSTALL_FRONTMATTER_REQUIREMENTS": "false",
        # The slim set of packages the bundle carries: no chromadb, torch
        # or pydub is imported, and embeddings are Ollama's.
        "USE_SLIM_DOCKER": "true",
        "RAG_EMBEDDING_ENGINE": "ollama",
        # The administrator opens sign-ups in Open WebUI's admin pages.
        "ENABLE_SIGNUP": "false",
        # As upstream's image sets them, for the libraries that read them.
        "SCARF_NO_ANALYTICS": "true",
        "DO_NOT_TRACK": "true",
        "ANONYMIZED_TELEMETRY": "false",
    }
    if https:
        # A browser then sends the sign-in's cookies over HTTPS alone.
        defaults["WEBUI_SESSION_COOKIE_SECURE"] = "true"
        defaults["WEBUI_AUTH_COOKIE_SECURE"] = "true"
    return own, defaults


def apply_environment(environ, own, defaults):
    environ.update(own)
    for name, value in defaults.items():
        environ.setdefault(name, value)


def secret_key(path):
    """The key Open WebUI signs its sessions and encrypts its secrets with,
    read from path, or made there first: 32 random bytes, in base64, in a
    file of mode 0600. A new key signs everyone out, so it is made once:
    the file is made only where there is none, and a start that finds one
    made a moment before by another reads that one."""
    try:
        key = read_secret_key(path)
        if key is None:
            key = new_secret_key()
            if not create_private_file(path, key + "\n"):
                key = read_secret_key_again(path)
        if not key:
            # A start that stopped before the key was in the file left it
            # empty.
            key = new_secret_key()
            replace_private_file(path, key + "\n")
    except OSError as error:
        raise Refusal(f"the secret key, {path}: {error.strerror}") from error
    return key


def new_secret_key():
    return base64.b64encode(secrets.token_bytes(SECRET_KEY_BYTES)).decode("ascii")


def read_secret_key(path):
    """The key in path, "" when the file is empty, or None when there is
    none. A key of another length is taken, so that an earlier
    installation's key can be moved here. The file is opened without
    following a link and without waiting on a pipe, and must be a file."""
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC)
    except FileNotFoundError:
        return None
    try:
        mode = os.fstat(descriptor).st_mode
        if not stat.S_ISREG(mode):
            raise Refusal(f"{path} is not a file: move it away, and a new key is made")
        if mode & 0o077:
            raise Refusal(
                f"{path} may be read by others than the service's account "
                f"(mode {stat.S_IMODE(mode):04o}): elevate chmod 600 {path}"
            )
        text = read_at_most(descriptor, 4096)
    finally:
        os.close(descriptor)
    key = text.strip()
    if len(text) > 4096 or not all(0x21 <= byte < 0x7F for byte in key):
        raise Refusal(
            f"{path} is not a key, a line of letters, digits and punctuation: move it away, and a new key is made"
        )
    return key.decode("ascii")


def read_secret_key_again(path, tries=20, pause=0.05):
    """The key another start made in path as this one tried to: read once
    it is written, which follows the file's making at once."""
    for _ in range(tries):
        key = read_secret_key(path)
        if key:
            return key
        time.sleep(pause)
    return read_secret_key(path) or ""


def create_private_file(path, text):
    """Makes path, mode 0600, with text in it and on the disk, unless there
    is a file or a link by that name already: False then."""
    try:
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
    except FileExistsError:
        return False
    try:
        write_private(descriptor, text)
    except BaseException:
        os.close(descriptor)
        with contextlib.suppress(OSError):
            os.unlink(path)
        raise
    os.close(descriptor)
    sync_folder(path.parent)
    return True


def replace_private_file(path, text):
    """Writes text to path, mode 0600, through a new file of a name of its
    own renamed over it, so that a reader sees the old file or the whole
    new one."""
    partial = path.with_name(f"{path.name}.{secrets.token_hex(8)}")
    descriptor = os.open(partial, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
    try:
        try:
            write_private(descriptor, text)
        finally:
            os.close(descriptor)
        os.replace(partial, path)
    except BaseException:
        with contextlib.suppress(OSError):
            os.unlink(partial)
        raise
    sync_folder(path.parent)


def write_private(descriptor, text):
    # Mode 0600 whatever the umask, and on the disk before its name is.
    os.fchmod(descriptor, 0o600)
    write_all(descriptor, text.encode("ascii"))
    os.fsync(descriptor)


def write_all(descriptor, data):
    view = memoryview(data)
    while view:
        view = view[os.write(descriptor, view) :]


def read_at_most(descriptor, limit):
    """What the file in descriptor holds, to limit bytes and one more, so
    that the caller sees that there is more."""
    chunks = []
    size = 0
    while size <= limit:
        chunk = os.read(descriptor, limit + 1 - size)
        if not chunk:
            break
        chunks.append(chunk)
        size += len(chunk)
    return b"".join(chunks)


def sync_folder(folder):
    """Puts a folder's new or renamed name on the disk. A filesystem that
    cannot sync a folder leaves it to its own time."""
    with contextlib.suppress(OSError):
        descriptor = os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC)
        try:
            os.fsync(descriptor)
        finally:
            os.close(descriptor)


# The socket and the certificate


def take_socket(environ, pid, port=PORT, descriptor=SOCKET_DESCRIPTOR):
    """The socket Spark holds for the service (ADR 0477), passed as
    sd_listen_fds(3) passes it: descriptor 3, with LISTEN_FDS and
    LISTEN_PID. Run by hand, the service listens on port itself, for IPv6
    and IPv4 together as Spark's socket does. The variables are taken out
    of the environment, which Open WebUI's own programs inherit."""
    count = environ.pop("LISTEN_FDS", None)
    owner = environ.pop("LISTEN_PID", None)
    environ.pop("LISTEN_FDNAMES", None)
    if count is not None and owner == str(pid):
        if count != "1":
            raise Refusal(f"Spark passed {count} sockets, and the service has one")
        # A TCP socket, of the family its address has. uvicorn's fd= takes
        # every socket for a Unix one, and asyncio leaves Nagle's algorithm
        # on for any socket not known as TCP, which holds back the small
        # writes of a streamed answer. Given the type and protocol, Python
        # asks the socket for its address alone.
        try:
            sock = socket.socket(type=socket.SOCK_STREAM, proto=socket.IPPROTO_TCP, fileno=descriptor)
        except OSError as error:
            raise Refusal(
                f"descriptor {descriptor}, which Spark passes, is not a socket: {error.strerror}"
            ) from error
        sock.set_inheritable(False)
        return sock
    if socket.has_dualstack_ipv6():
        return socket.create_server(("", port), family=socket.AF_INET6, dualstack_ipv6=True)
    return socket.create_server(("", port))


def choose_certificate(directory, name):
    """The name of the certificate the service serves HTTPS with: name, or
    when it is None, the one certificate Spark gave the service, in
    directory (CERTIFICATES_DIRECTORY); None, for HTTP, when it was given
    none. Spark lays the folder out as certd does: a link NAME for each
    certificate, to the folder .NAME.G of its current generation."""
    given = []
    if directory:
        try:
            given = sorted(entry for entry in os.listdir(directory) if not entry.startswith("."))
        except FileNotFoundError:
            pass
    if name is not None:
        if name not in given:
            raise Refusal(
                f"the service is not given the certificate {name}: add it to its certificates "
                "(elevate service edit open-webui) and restart it"
            )
        return name
    if len(given) > 1:
        raise Refusal(
            f"the service is given the certificates {', '.join(given)}: name the one to serve "
            "with serve --certificate NAME in its arguments, or give it one"
        )
    return given[0] if given else None


class Certificate:
    """The certificate Spark gave the service, which each TLS handshake
    takes as last read. Spark sends SIGHUP when it changes (ADR 0512),
    which reads it again; a pair that does not read leaves the one before
    in place. uvicorn reads certificates only at its start, so the context
    it is given hands each handshake the current one, in its SNI callback,
    which runs for a handshake with a server's name or without."""

    def __init__(self, name, folder):
        self.name = name
        self.folder = folder
        self.current = self.read()
        self.context = self.read()
        self.context.sni_callback = self.choose

    def read(self):
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_2
        context.load_cert_chain(self.folder / "fullchain.pem", self.folder / "key.pem")
        return context

    def choose(self, connection, server_name, context):
        connection.context = self.current

    def read_again(self):
        try:
            self.current = self.read()
        except OSError as error:
            log.warning(
                "SIGHUP: the certificate %s does not read: %s; the one before is kept", self.name, error
            )
            return
        log.info("SIGHUP: the certificate %s was read again", self.name)


def load_certificate(directory, name):
    name = choose_certificate(directory, name)
    if name is None:
        return None
    try:
        return Certificate(name, Path(directory) / name)
    except OSError as error:
        raise Refusal(f"the certificate {name}: {error}") from error


def read_certificate_again(certificate):
    if certificate is None:
        log.info(
            "SIGHUP: the service has no certificate to read again; one given to it is taken at a restart"
        )
    else:
        certificate.read_again()


# The gate


class AdministratorGate:
    """Open WebUI's app behind a gate that answers every request with a
    503 until Open WebUI has an administrator, which the admin command
    has the service make. While Open WebUI runs, from the start of its
    lifespan, the gate looks once a second for a request of the admin
    command, which answer_requests takes and answers, and, until it opens,
    asks has_administrator, a coroutine function that asks the database.
    Open WebUI's lifespan passes through, so that it starts."""

    def __init__(self, app, has_administrator, answer_requests):
        self.app = app
        self.has_administrator = has_administrator
        self.answer_requests = answer_requests
        self.open = False
        self.told = False
        # The last warning of each part of the look, which is not said again
        # each second while it holds.
        self.warned = {}

    async def __call__(self, scope, receive, send):
        if scope["type"] == "lifespan":
            await self.run_watching(scope, receive, send)
        elif self.open or scope["type"] not in ("http", "websocket"):
            await self.app(scope, receive, send)
        elif scope["type"] == "http":
            await answer_unavailable(scope, send)
        else:
            await refuse_websocket(receive, send)

    async def run_watching(self, scope, receive, send):
        watching = asyncio.create_task(self.watch())
        try:
            await self.app(scope, receive, send)
        finally:
            watching.cancel()
            await asyncio.gather(watching, return_exceptions=True)

    async def watch(self):
        while True:
            await self.look()
            await asyncio.sleep(LOOK_INTERVAL)

    async def look(self):
        try:
            await self.answer_requests()
            self.warned.pop("requests", None)
        except Exception as error:
            self.warn("requests", f"the admin command's request was not answered: {error}")
        if not self.open:
            await self.administrator_exists()

    def warn(self, part, text):
        if self.warned.get(part) != text:
            self.warned[part] = text
            log.warning("%s", text)

    async def administrator_exists(self):
        try:
            exists = await self.has_administrator()
            self.warned.pop("database", None)
        except Exception as error:
            self.warn(
                "database", f"the database does not say whether Open WebUI has an administrator: {error}"
            )
            return False
        if exists:
            self.open = True
            log.info("Open WebUI has an administrator: its page is open")
        elif not self.told:
            self.told = True
            log.info(
                "Open WebUI has no administrator: every request is answered with a 503 until %s makes one",
                ADMIN_COMMAND,
            )
        return exists


UNAVAILABLE_PAGE = f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>Open WebUI</title>
</head>
<body style="font-family: sans-serif; max-width: 40em; margin: 4em auto; padding: 0 1em; line-height: 1.5">
<h1>Open WebUI has no administrator yet</h1>
<p>Its page opens once its administrator is made. On the server, run:</p>
<pre>{ADMIN_COMMAND}</pre>
<p>It asks for the administrator's name, email and password. Then reload
this page and sign in with them.</p>
</body>
</html>
"""

UNAVAILABLE_TEXT = f"Open WebUI has no administrator yet. On the server, run: {ADMIN_COMMAND}\n"


async def answer_unavailable(scope, send):
    accept = dict(scope.get("headers", [])).get(b"accept", b"")
    if b"text/html" in accept:
        body, kind = UNAVAILABLE_PAGE.encode(), b"text/html; charset=utf-8"
    else:
        body, kind = UNAVAILABLE_TEXT.encode(), b"text/plain; charset=utf-8"
    headers = [
        (b"content-type", kind),
        (b"content-length", str(len(body)).encode()),
        (b"cache-control", b"no-store"),
    ]
    await send({"type": "http.response.start", "status": 503, "headers": headers})
    await send({"type": "http.response.body", "body": b"" if scope.get("method") == "HEAD" else body})


async def refuse_websocket(receive, send):
    # Closing before the handshake is accepted answers it with a 403.
    await receive()
    await send({"type": "websocket.close", "code": 1013})


# serve


def serve(args):
    configure_logging()
    data = Path(os.environ.get("HOME", ""))
    if not data.is_absolute() or not data.is_dir():
        raise Refusal("HOME, the service's data folder, is not a folder")
    folder = os.open(data, os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC)
    listener = take_socket(os.environ, os.getpid())
    certificate = load_certificate(os.environ.get("CERTIFICATES_DIRECTORY"), args.certificate)
    key = secret_key(data / SECRET_KEY_FILE)
    apply_environment(os.environ, *service_environment(data, key, https=certificate is not None))
    signal.signal(signal.SIGHUP, lambda number, frame: read_certificate_again(certificate))
    if certificate is not None:
        log.info("serving HTTPS with the certificate %s", certificate.name)
    else:
        log.info(
            "serving HTTP: passwords cross the network unencrypted; give the service a certificate for HTTPS"
        )
    send_output_to_log()
    run_open_webui(listener, certificate, folder)


def configure_logging():
    handler = logging.StreamHandler(sys.stderr)
    handler.setFormatter(logging.Formatter("open-webui-server: %(message)s"))
    log.addHandler(handler)
    log.setLevel(logging.INFO)
    # Open WebUI takes over the root logger at its start.
    log.propagate = False


def send_output_to_log():
    """Open WebUI logs on standard output, which a pipe would hold back
    in blocks: it goes to standard error, the service's log, line by line,
    in order with the rest."""
    sys.stdout.flush()
    os.dup2(2, 1)
    sys.stdout.reconfigure(line_buffering=True)


def run_open_webui(listener, certificate, folder):
    import uvicorn
    from open_webui.main import app

    webui = OpenWebUI()
    requests = AdminRequests(folder, lambda request: carry_out(request, webui))
    config = uvicorn.Config(
        AdministratorGate(app, webui.has_administrator, requests.answer),
        interface="asgi3",
        # asyncio's own loop: uvloop needs libuv, which Radix lacks.
        loop="asyncio",
        # A failed start of Open WebUI stops the service, not only its
        # lifespan, which also runs the gate's look for requests.
        lifespan="on",
        # Open WebUI sends the logs through its own at its start, and its
        # access log through a handler of that log's own. uvicorn's own
        # settings would keep the rest of uvicorn's lines from there, those
        # of a stop among them.
        log_config={
            "version": 1,
            "disable_existing_loggers": False,
            "loggers": {"uvicorn.access": {"propagate": False}},
        },
        timeout_graceful_shutdown=STOP_WAIT,
        ssl_context_factory=None if certificate is None else lambda *_: certificate.context,
    )
    # One process, which serves until SIGTERM, and then ends with it.
    uvicorn.Server(config).run(sockets=[listener])


# The admin command's requests, which the service carries out
#
# Root never runs Open WebUI's code, which works in a folder the service's
# account controls: at its import Open WebUI empties and fills the static
# files' folder and migrates the database, through whatever links the
# account left there. The admin command, as root, asks its questions and
# leaves one file in the data folder, REQUEST_FILE, which the service,
# as its account and with its own environment (its database, its hash of
# passwords), takes within a second, removes, and carries out through
# Open WebUI's own models. Its answer is a file of the request's own name,
# which the admin command reads and removes. Each of them opens these
# files alone, through the folder's descriptor, without following links.


class OpenWebUI:
    """The parts of Open WebUI the admin command's requests use: its models
    of users and of their passwords, so that the hash and the rows are
    upstream's."""

    def __init__(self):
        from open_webui.models.auths import Auths
        from open_webui.models.config import Config
        from open_webui.models.users import Users
        from open_webui.utils.auth import get_password_hash, validate_password
        from open_webui.utils.misc import validate_email_format

        self.auths = Auths
        self.config = Config
        self.users = Users
        self.hash_password = get_password_hash
        self.validate_password = validate_password
        self.email_is_valid = validate_email_format

    async def administrator(self):
        return await self.users.get_super_admin_user()

    async def has_administrator(self):
        return await self.administrator() is not None

    async def first_administrator(self):
        """The first account, which the admin command made, when it is an
        administrator; else any administrator."""
        first = await self.users.get_first_user()
        if first is not None and first.role == "admin":
            return first
        return await self.administrator()

    async def user_by_email(self, email):
        return await self.users.get_user_by_email(email)

    def check_password(self, password):
        # Open WebUI's own rules: 72 bytes at most for bcrypt, its default
        # hash, and the pattern ENABLE_PASSWORD_VALIDATION turns on.
        try:
            self.validate_password(password)
        except Exception as error:
            raise Refusal(str(error)) from error

    async def create_administrator(self, name, email, password):
        # As Open WebUI's own start makes an administrator from
        # WEBUI_ADMIN_EMAIL, with sign-ups turned off after it.
        hashed = await self.hash_password(password)
        user = await self.auths.insert_new_auth(email=email, password=hashed, name=name, role="admin")
        if user is None:
            raise Refusal("Open WebUI did not make the account; the service's log says why")
        await self.config.upsert({"ui.enable_signup": False})

    async def set_password(self, user, password):
        # Open WebUI signs the account's sessions out with it.
        hashed = await self.hash_password(password)
        if not await self.auths.update_user_password_by_id(user.id, hashed):
            raise Refusal(f"{user.email} has no password to change: it signs in another way")


async def carry_out(request, webui):
    """Carries out a request of the admin command through Open WebUI, and
    says what came of it, or refuses."""
    if request["action"] == "reset":
        return await reset_password(webui, request["email"], request["password"])
    return await make_administrator(webui, request["name"], request["email"], request["password"])


async def make_administrator(webui, name, email, password):
    existing = await webui.administrator()
    if existing is not None:
        raise Refusal(
            f"Open WebUI has an administrator, {existing.email}; {ADMIN_COMMAND} --reset sets a new password for it"
        )
    if not webui.email_is_valid(email):
        raise Refusal(f"{email!r} is not an email address, which Open WebUI's sign-in asks for")
    if await webui.user_by_email(email) is not None:
        raise Refusal(f"{email} is already an account's email: give another")
    webui.check_password(password)
    await webui.create_administrator(name, email, password)
    return (
        f"{name} ({email}) is Open WebUI's administrator: sign in to its page with that email and password."
    )


async def reset_password(webui, email, password):
    if email is not None:
        user = await webui.user_by_email(email)
        if user is None or user.role != "admin":
            raise Refusal(f"{email} is not the email of an administrator of Open WebUI")
    else:
        user = await webui.first_administrator()
        if user is None:
            raise Refusal(f"Open WebUI has no administrator yet: {ADMIN_COMMAND} makes one")
    webui.check_password(password)
    await webui.set_password(user, password)
    return f"The password of {user.email} is set, and its sessions are signed out."


class AdminRequests:
    """The admin command's requests, as the service takes them from its data
    folder, open in the descriptor folder, and answers them. carry_out is
    a coroutine function that carries one out and says what came of it,
    or raises a Refusal. The password is in the request alone, never in a
    log line or an answer."""

    def __init__(self, folder, carry_out, clock=time.time):
        self.folder = folder
        self.carry_out = carry_out
        self.clock = clock

    async def answer(self):
        """Takes the request when there is one, carries it out and answers
        it."""
        request = self.take()
        if request is None:
            return
        try:
            said, done = await self.carry_out(request), True
            log.info("the admin command: %s", said)
        except Refusal as refusal:
            said, done = str(refusal), False
            log.warning("the admin command's request is refused: %s", said)
        except Exception as error:
            # The first line alone: a database's error goes on with the
            # values it was given, a hash among them.
            first = (str(error).splitlines() or [type(error).__name__])[0]
            said, done = f"Open WebUI failed to carry the request out: {first}", False
            log.warning("the admin command's request: %s", said)
        self.reply(request["id"], done, said)

    def take(self):
        """The request, read and removed at once; None when there is none,
        when the admin command has not finished it, or when it is not one
        to carry out. The admin command writes it as root, and gives it to
        the service's account once written, so that the service cannot
        open it before; a request that does not read yet, as when the two
        are of one account, is left for UNREAD_WAIT seconds."""
        try:
            descriptor = os.open(
                REQUEST_FILE, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC, dir_fd=self.folder
            )
        except (FileNotFoundError, PermissionError):
            return None
        except OSError as error:
            self.drop(f"it does not open: {error.strerror}")
            return None
        try:
            status = os.fstat(descriptor)
            regular = stat.S_ISREG(status.st_mode)
            text = read_at_most(descriptor, MESSAGE_LIMIT) if regular else b""
        finally:
            os.close(descriptor)
        request = parse_request(text) if regular else None
        if request is None and regular and self.clock() - status.st_mtime < UNREAD_WAIT:
            return None
        try:
            os.unlink(REQUEST_FILE, dir_fd=self.folder)
        except FileNotFoundError:
            # The admin command gave up on it as it was read.
            return None
        if request is None:
            log.warning("a request of the admin command does not read: it is removed")
            return None
        if request["until"] < self.clock():
            log.warning("a request the admin command no longer waits for is removed")
            return None
        return request

    def drop(self, why):
        log.warning("the admin command's request %s: %s; it is removed", REQUEST_FILE, why)
        with contextlib.suppress(OSError):
            os.unlink(REQUEST_FILE, dir_fd=self.folder)

    def reply(self, request_id, done, said):
        """Leaves the answer for the admin command, in a file of the
        request's own name, renamed into place once written."""
        name = ANSWER_PREFIX + request_id
        partial = name + ".partial"
        text = json.dumps({"id": request_id, "done": done, "said": said}).encode()
        try:
            with contextlib.suppress(FileNotFoundError):
                os.unlink(partial, dir_fd=self.folder)
            descriptor = os.open(
                partial,
                os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC,
                0o600,
                dir_fd=self.folder,
            )
            try:
                write_all(descriptor, text)
            finally:
                os.close(descriptor)
            os.rename(partial, name, src_dir_fd=self.folder, dst_dir_fd=self.folder)
        except OSError as error:
            log.warning("the answer to the admin command does not write: %s", error)


def parse_request(text):
    """The request in text, a JSON object, when it is a whole one: None
    otherwise."""
    if len(text) > MESSAGE_LIMIT:
        return None
    try:
        request = json.loads(text)
    except ValueError:
        return None
    if not isinstance(request, dict):
        return None
    optional = (str, type(None))
    shapes = {
        "id": str,
        "until": (int, float),
        "action": str,
        "name": optional,
        "email": optional,
        "password": str,
    }
    if set(request) != set(shapes) or not all(
        isinstance(request[key], shape) for key, shape in shapes.items()
    ):
        return None
    if not REQUEST_ID.fullmatch(request["id"]) or request["action"] not in ("create", "reset"):
        return None
    if request["action"] == "create" and (request["name"] is None or request["email"] is None):
        return None
    return request


# admin


class Questions:
    """Asks the administrator for what the admin command needs: at a
    terminal, the password twice without showing it; from other input,
    the password alone, as its first line."""

    def __init__(self, stdin, out, ask_hidden=getpass.getpass):
        self.stdin = stdin
        self.out = out
        self.ask_hidden = ask_hidden
        self.terminal = stdin.isatty()

    def say(self, text):
        print(text, file=self.out, flush=True)

    def line(self, prompt):
        print(prompt, end="", file=self.out, flush=True)
        answer = self.stdin.readline()
        if not answer:
            raise Refusal("no answer was given")
        return answer.strip()

    def password(self):
        if self.terminal:
            password = self.ask_hidden("Password: ")
            if self.ask_hidden("The same again: ") != password:
                raise Refusal("the two passwords differ; nothing was changed")
        else:
            line = self.stdin.readline()
            if not line:
                raise Refusal(
                    "no password was given: standard input is not a terminal, and its first line is the password"
                )
            password = line.rstrip("\r\n")
        if not password:
            self.say(
                "open-webui-server: warning: the password is empty; whoever knows the email signs in with it"
            )
        return password


def check_arguments(args, terminal):
    """Refuses what the arguments cannot do, before anything is asked."""
    if args.reset and args.name is not None:
        raise Refusal("--reset sets a password alone, and takes no --name")
    if not args.reset and not terminal and args.email is None:
        raise Refusal("standard input is not a terminal: give the administrator's --email")


def ask_identity(args, questions):
    """The new administrator's name and email: as the arguments give them,
    or as the administrator answers at the terminal."""
    name, email = args.name, args.email
    if questions.terminal:
        if name is None:
            name = questions.line(f"Name ({DEFAULT_NAME}): ")
        if email is None:
            email = questions.line("Email, to sign in with: ")
    return name or DEFAULT_NAME, email.strip().lower()


def ask_request(args, questions, clock=time.time):
    """The request for the service, from the arguments and the answers:
    the new administrator, or with --reset a new password for one."""
    if args.reset:
        name = None
        email = None if args.email is None else args.email.strip().lower()
        if questions.terminal:
            questions.say(f"A new password for {email or 'the administrator of Open WebUI'}.")
    else:
        name, email = ask_identity(args, questions)
    password = questions.password()
    return {
        "id": secrets.token_hex(16),
        # The service drops a request found later, which a command that
        # was killed left.
        "until": clock() + REQUEST_WAIT + ANSWER_WAIT,
        "action": "reset" if args.reset else "create",
        "name": name,
        "email": email,
        "password": password,
    }


def account_of(folder):
    """The number of the service's account, whose data folder has its name
    (ADR 0385)."""
    try:
        return pwd.getpwnam(folder.name).pw_uid
    except KeyError:
        raise Refusal(
            f"there is no account {folder.name}, whose data folder {folder} would be: "
            "is Open WebUI's bundle installed?"
        ) from None


class DataFolder:
    """The service's data folder, as the admin command, root, opens it: the
    folder itself, never a link, owned by the service's account. Root
    touches the request and its answer alone in it, through the folder's
    descriptor, and follows no link there."""

    def __init__(self, path, account):
        self.path = path
        try:
            self.descriptor = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
        except FileNotFoundError as error:
            raise Refusal(f"{path}: {error.strerror}: is Open WebUI's bundle installed?") from error
        except PermissionError as error:
            raise Refusal(f"{path}: {error.strerror}: run the command through elevate") from error
        except OSError as error:
            raise Refusal(f"{path} is not a folder, but a link or a file: {error.strerror}") from error
        status = os.fstat(self.descriptor)
        if status.st_uid != account:
            os.close(self.descriptor)
            raise Refusal(
                f"{path} is not the service's: its owner is the account numbered {status.st_uid}, not {account}"
            )
        self.owner, self.group = status.st_uid, status.st_gid
        self.request = None
        self.answer_name = None

    def ask(self, request):
        """Leaves request for the service: the one file REQUEST_FILE, which
        is made only where there is none, and which the service may read
        once it is written, when it is given to the service's account."""
        try:
            descriptor = os.open(
                REQUEST_FILE,
                os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC,
                0o600,
                dir_fd=self.descriptor,
            )
        except FileExistsError:
            raise Refusal(
                f"{self.path / REQUEST_FILE} is there: another admin command waits for the service, "
                "or one that was killed left it, which the service removes when it runs"
            ) from None
        try:
            # Never synced: a request taken at once need never reach the disk.
            os.fchmod(descriptor, 0o600)
            write_all(descriptor, json.dumps(request).encode())
            os.fchown(descriptor, self.owner, self.group)
            status = os.fstat(descriptor)
        except BaseException:
            with contextlib.suppress(OSError):
                os.unlink(REQUEST_FILE, dir_fd=self.descriptor)
            raise
        finally:
            os.close(descriptor)
        # The file as it is now, which tells it from another command's
        # request by the same name after the service took this one.
        self.request = (status.st_dev, status.st_ino, status.st_ctime_ns)
        self.answer_name = ANSWER_PREFIX + request["id"]

    def wait_for_answer(self, say, clock=time.monotonic, sleep=time.sleep):
        """The service's answer to the request: waits REQUEST_WAIT seconds
        for the service to take it, and ANSWER_WAIT more for the answer
        when it took it as the first ran out."""
        start = clock()
        deadline = start + REQUEST_WAIT
        told = taken = False
        while True:
            answer = self.read_answer()
            if answer is not None:
                return answer
            now = clock()
            if not told and now - start >= WAIT_TELL:
                say(
                    f"Waiting for the service {SERVICE}, which takes the request within a second "
                    f"while it runs (up to {REQUEST_WAIT} seconds)..."
                )
                told = True
            if now >= deadline:
                if taken:
                    raise Refusal(
                        f"the service {SERVICE} took the request but did not answer; its log says what "
                        f"came of it: elevate service {SERVICE} status"
                    )
                if self.withdraw():
                    raise Refusal(
                        f"the service {SERVICE} did not take the request in {REQUEST_WAIT} seconds, and "
                        f"nothing was changed: is it running? elevate service {SERVICE} status says"
                    )
                taken, deadline = True, now + ANSWER_WAIT
            sleep(POLL_INTERVAL)

    def read_answer(self):
        """The service's answer, read and removed, or None while there is
        none."""
        try:
            descriptor = os.open(
                self.answer_name,
                os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC,
                dir_fd=self.descriptor,
            )
        except FileNotFoundError:
            return None
        try:
            regular = stat.S_ISREG(os.fstat(descriptor).st_mode)
            text = read_at_most(descriptor, MESSAGE_LIMIT) if regular else b""
        finally:
            os.close(descriptor)
        self.forget_answer()
        try:
            answer = json.loads(text)
            if answer["id"] == self.answer_name.removeprefix(ANSWER_PREFIX):
                return bool(answer["done"]), str(answer["said"])
        except (ValueError, TypeError, KeyError):
            pass
        raise Refusal("the service's answer does not read; its log says what came of the request")

    def withdraw(self):
        """Removes the request when it is still there as this command left
        it: True when it was, and the service never saw it."""
        if self.request is None:
            return False
        made, self.request = self.request, None
        try:
            status = os.stat(REQUEST_FILE, dir_fd=self.descriptor, follow_symlinks=False)
            if (status.st_dev, status.st_ino, status.st_ctime_ns) != made:
                return False
            os.unlink(REQUEST_FILE, dir_fd=self.descriptor)
        except FileNotFoundError:
            return False
        return True

    def forget_answer(self):
        if self.answer_name is not None:
            with contextlib.suppress(FileNotFoundError):
                os.unlink(self.answer_name, dir_fd=self.descriptor)

    def close(self):
        """Leaves nothing of the command's behind: the request, should it be
        stopped while it waits, and the answer, should it come as it
        stops."""
        if self.descriptor is None:
            return
        try:
            self.withdraw()
            self.forget_answer()
        finally:
            os.close(self.descriptor)
            self.descriptor = None


def service_runs(run=subprocess.run):
    """Whether Spark says the service runs: True or False, or None when it
    does not say. service(8) exits 3 for a service that does not run."""
    try:
        done = run(
            ["service", SERVICE, "status", "-n", "0"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=30,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    return {0: True, 3: False}.get(done.returncode)


def admin(args):
    data = Path(args.data)
    questions = Questions(sys.stdin, sys.stderr)
    check_arguments(args, questions.terminal)
    folder = DataFolder(data, account_of(data))
    try:
        if data == Path(DATA_FOLDER) and service_runs() is False:
            raise Refusal(
                f"the service {SERVICE}, which makes the administrator, is not running: turn it on with "
                f"elevate service {SERVICE} enable, or start it, and run this again"
            )
        request = ask_request(args, questions)
        # A stop by a signal, as Ctrl-C's, removes the request.
        for number in (signal.SIGTERM, signal.SIGHUP):
            signal.signal(number, stop_waiting)
        folder.ask(request)
        done, said = folder.wait_for_answer(questions.say)
    finally:
        folder.close()
    if not done:
        raise Refusal(said)
    questions.say(said)


def stop_waiting(number, frame):
    raise KeyboardInterrupt


# The command line


def parse_arguments(argv):
    parser = argparse.ArgumentParser(
        prog="open-webui-server",
        description="Open WebUI as the service of its bundle, and its administrator.",
    )
    commands = parser.add_subparsers(metavar="COMMAND", required=True)
    serve_command = commands.add_parser("serve", help="serve Open WebUI, as the service of its bundle")
    serve_command.add_argument(
        "--certificate",
        metavar="NAME",
        help="the certificate to serve HTTPS with, of those the service is given; the one it is given unless set",
    )
    serve_command.set_defaults(run=serve)
    admin_command = commands.add_parser("admin", help="make Open WebUI's administrator, or set its password")
    admin_command.add_argument(
        "--reset", action="store_true", help="set a new password for the administrator"
    )
    admin_command.add_argument("--name", help="the administrator's name, asked at a terminal unless given")
    admin_command.add_argument("--email", help="the administrator's email, which they sign in with")
    admin_command.add_argument(
        "--data",
        metavar="FOLDER",
        default=DATA_FOLDER,
        help=f"the service's data folder, which has its account's name ({DATA_FOLDER})",
    )
    admin_command.set_defaults(run=admin)
    return parser.parse_args(argv)


def main(argv):
    args = parse_arguments(argv)
    try:
        args.run(args)
    except Refusal as refusal:
        print(f"open-webui-server: {refusal}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print(file=sys.stderr)
        return 130
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
