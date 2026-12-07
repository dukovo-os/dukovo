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
new password for it, through Open WebUI's own models, so that the hash of
the password and the rows are upstream's. It runs as root, through
elevate, and gives what it makes in the data folder to the folder's owner,
the service's account.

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
import io
import logging
import os
import secrets
import signal
import socket
import ssl
import stat
import sys
import time
from pathlib import Path

# The service's data folder, /shared/services/ID/ACCOUNT (ADR 0385), which
# the admin command works in unless told another.
DATA_FOLDER = "/shared/services/com.openwebui.open-webui/open-webui"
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
# How often, at most, the gate asks the database whether there is an
# administrator yet: a page's first load is many requests.
ADMIN_LOOK_INTERVAL = 1.0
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
    }
    defaults = {
        # As upstream's image: no pages of API documentation.
        "ENV": "prod",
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
    file of mode 0600. A new key signs everyone out, so it is made once."""
    try:
        key = read_secret_key(path)
    except FileNotFoundError:
        key = ""
    except OSError as error:
        raise Refusal(f"the secret key, {path}: {error.strerror}") from error
    if key:
        return key
    key = base64.b64encode(secrets.token_bytes(SECRET_KEY_BYTES)).decode("ascii")
    write_private_file(path, key + "\n")
    return key


def read_secret_key(path):
    """The key in path, or "" when the file is empty, as a start that
    stopped while it wrote the key leaves it. A key of another length is
    taken, so that an earlier installation's key can be moved here."""
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(descriptor, "rb") as file:
        mode = os.fstat(file.fileno()).st_mode
        text = file.read(4097)
    if not stat.S_ISREG(mode):
        raise Refusal(f"{path} is not a file: move it away, and a new key is made")
    if mode & 0o077:
        raise Refusal(
            f"{path} may be read by others than the service's account "
            f"(mode {stat.S_IMODE(mode):04o}): elevate chmod 600 {path}"
        )
    key = text.strip()
    if len(text) > 4096 or not all(0x21 <= byte < 0x7F for byte in key):
        raise Refusal(
            f"{path} is not a key, a line of letters, digits and punctuation: move it away, and a new key is made"
        )
    return key.decode("ascii")


def write_private_file(path, text):
    """Writes text to path, mode 0600, through a new file renamed over it,
    so that a reader sees the old file or the whole new one."""
    partial = path.with_name(path.name + ".partial")
    descriptor = os.open(partial, os.O_WRONLY | os.O_CREAT | os.O_TRUNC | os.O_NOFOLLOW, 0o600)
    with os.fdopen(descriptor, "w", encoding="ascii") as file:
        os.fchmod(file.fileno(), 0o600)
        file.write(text)
        file.flush()
        os.fsync(file.fileno())
    os.replace(partial, path)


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
    makes. has_administrator is a coroutine function that asks the
    database; it is asked once a second at most, and not again once it
    says yes. Open WebUI's lifespan passes through, so that it starts."""

    def __init__(self, app, has_administrator, clock=time.monotonic):
        self.app = app
        self.has_administrator = has_administrator
        self.clock = clock
        self.open = False
        self.looked = None
        self.told = False

    async def __call__(self, scope, receive, send):
        if self.open or scope["type"] not in ("http", "websocket") or await self.administrator_exists():
            await self.app(scope, receive, send)
        elif scope["type"] == "http":
            await answer_unavailable(scope, send)
        else:
            await refuse_websocket(receive, send)

    async def administrator_exists(self):
        now = self.clock()
        if self.looked is not None and 0 <= now - self.looked < ADMIN_LOOK_INTERVAL:
            return False
        self.looked = now
        try:
            exists = await self.has_administrator()
        except Exception as error:
            log.warning("the database does not say whether Open WebUI has an administrator: %s", error)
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


async def open_webui_has_administrator():
    from open_webui.models.users import Users

    return await Users.get_super_admin_user() is not None


# serve


def serve(args):
    configure_logging()
    data = Path(os.environ.get("HOME", ""))
    if not data.is_absolute() or not data.is_dir():
        raise Refusal("HOME, the service's data folder, is not a folder")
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
    run_open_webui(listener, certificate)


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


def run_open_webui(listener, certificate):
    import uvicorn
    from open_webui.main import app

    config = uvicorn.Config(
        AdministratorGate(app, open_webui_has_administrator),
        interface="asgi3",
        # asyncio's own loop: uvloop needs libuv, which Radix lacks.
        loop="asyncio",
        # A failed start of Open WebUI stops the service, not only its
        # lifespan.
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
    """Refuses what the arguments cannot do, before Open WebUI is opened."""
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


class OpenWebUI:
    """The parts of Open WebUI the admin command uses: its models of users
    and of their passwords, so that the hash and the rows are upstream's.
    Opening it runs Open WebUI's migrations as its start does, which also
    makes the database when there is none."""

    def __init__(self):
        import open_webui.config  # noqa: F401  The migrations run as it is imported.
        from open_webui.internal.db import async_engine
        from open_webui.models.auths import Auths
        from open_webui.models.config import Config
        from open_webui.models.users import Users
        from open_webui.utils.auth import get_password_hash, validate_password
        from open_webui.utils.misc import validate_email_format

        self.engine = async_engine
        self.auths = Auths
        self.config = Config
        self.users = Users
        self.hash_password = get_password_hash
        self.validate_password = validate_password
        self.email_is_valid = validate_email_format

    async def administrator(self):
        return await self.users.get_super_admin_user()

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
        # The one limit is the hash's: bcrypt takes 72 bytes at most.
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
            raise Refusal("Open WebUI did not make the account; its log says why")
        await self.config.upsert({"ui.enable_signup": False})

    async def set_password(self, user, password):
        # Open WebUI signs the account's sessions out with it.
        hashed = await self.hash_password(password)
        if not await self.auths.update_user_password_by_id(user.id, hashed):
            raise Refusal(f"{user.email} has no password to change: it signs in another way")

    async def close(self):
        await self.engine.dispose()


async def make_administrator(args, questions, webui):
    existing = await webui.administrator()
    if existing is not None:
        raise Refusal(
            f"Open WebUI has an administrator, {existing.email}; {ADMIN_COMMAND} --reset sets a new password for it"
        )
    name, email = ask_identity(args, questions)
    if not webui.email_is_valid(email):
        raise Refusal(f"{email!r} is not an email address, which Open WebUI's sign-in asks for")
    if await webui.user_by_email(email) is not None:
        raise Refusal(f"{email} is already an account's email: give another")
    password = questions.password()
    webui.check_password(password)
    await webui.create_administrator(name, email, password)
    questions.say(
        f"{name} ({email}) is Open WebUI's administrator: sign in to its page with that email and password."
    )


async def reset_password(args, questions, webui):
    if args.email is not None:
        email = args.email.strip().lower()
        user = await webui.user_by_email(email)
        if user is None or user.role != "admin":
            raise Refusal(f"{email} is not the email of an administrator of Open WebUI")
    else:
        user = await webui.first_administrator()
        if user is None:
            raise Refusal(f"Open WebUI has no administrator yet: {ADMIN_COMMAND} makes one")
    if questions.terminal:
        questions.say(f"A new password for {user.name} ({user.email}).")
    password = questions.password()
    webui.check_password(password)
    await webui.set_password(user, password)
    questions.say(f"The password of {user.email} is set, and its sessions are signed out.")


async def administer(args, questions, webui):
    try:
        if args.reset:
            await reset_password(args, questions, webui)
        else:
            await make_administrator(args, questions, webui)
    finally:
        await webui.close()


def admin(args):
    data = Path(args.data)
    try:
        folder = os.stat(data)
    except OSError as error:
        raise Refusal(f"{data}: {error.strerror}: is Open WebUI's bundle installed?") from error
    questions = Questions(sys.stdin, sys.stderr)
    check_arguments(args, questions.terminal)
    try:
        key = secret_key(data / SECRET_KEY_FILE)
        apply_environment(os.environ, *service_environment(data, key, https=False))
        # Open WebUI's log of its start is the service's business, not the
        # terminal's.
        os.environ.setdefault("GLOBAL_LOG_LEVEL", "WARNING")
        questions.say(f"Opening Open WebUI's database in {data}...")
        webui = open_quietly()
        asyncio.run(administer(args, questions, webui))
    finally:
        give_back(data, folder.st_uid, folder.st_gid, os.geteuid())


def open_quietly():
    """Opens Open WebUI with what it writes held back: the log of its
    migrations and its warnings for the service are not the
    administrator's business, unless the opening fails. The log handlers
    made meanwhile write to standard error after it."""
    held = io.StringIO()
    try:
        with contextlib.redirect_stdout(held), contextlib.redirect_stderr(held):
            webui = OpenWebUI()
    except BaseException:
        sys.stderr.write(held.getvalue())
        raise
    loggers = [logging.getLogger(), *logging.Logger.manager.loggerDict.values()]
    for logger in loggers:
        for handler in getattr(logger, "handlers", []):
            if isinstance(handler, logging.StreamHandler) and handler.stream is held:
                handler.setStream(sys.stderr)
    return webui


def give_back(folder, owner, group, uid, chown=os.lchown):
    """Gives what this process made in folder, as root through elevate,
    to the folder's owner and group, the service's account, so that the
    service may change it, as it may the rest of its data. Radix has no
    call that lowers a process's name to the account's to begin with."""
    if uid == owner:
        return
    for root, folders, files in os.walk(folder):
        for name in folders + files:
            path = os.path.join(root, name)
            if os.lstat(path).st_uid == uid:
                chown(path, owner, group)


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
        "--data", metavar="FOLDER", default=DATA_FOLDER, help=f"the data folder ({DATA_FOLDER})"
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
