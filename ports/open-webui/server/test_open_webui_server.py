# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""Tests of open_webui_server.py that run without Open WebUI, with the
standard library alone, at each build of the bundle: the environment, the
secret key, the socket Spark passes, the certificate, the 503 gate, the
command line, the questions of the admin command and its steps, with a
stand-in for Open WebUI's models."""

import asyncio
import base64
import io
import os
import socket
import stat
import sys
import tempfile
import types
import unittest
import unittest.mock
from pathlib import Path

# Run as a file, with -I, the test's own folder is not on the path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import open_webui_server as server  # noqa: E402

# A self-signed P-256 certificate for localhost and its key, made for
# these tests with openssl req -x509 -newkey ec.
TEST_KEY = """-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgfUa+s+7zi46ig/kZ
+pvwjSPxYpJJ0KBUkG3bQ/fORdahRANCAAT2VESB+QYy8O9rf4V2vpSpedw/4N9l
awQLmk5Qrz83ofmMAbqXn6xQiMqA7gT/sGU6UZDHEgmnk3CW/h+A5Kp6
-----END PRIVATE KEY-----
"""
TEST_CERTIFICATE = """-----BEGIN CERTIFICATE-----
MIIBlTCCATugAwIBAgIUBrs5IYavRHmtPiNbuu7AIacB7iUwCgYIKoZIzj0EAwIw
FDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTIwNzAxMjgwMFoYDzIxMjYxMTEz
MDEyODAwWjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjO
PQMBBwNCAAT2VESB+QYy8O9rf4V2vpSpedw/4N9lawQLmk5Qrz83ofmMAbqXn6xQ
iMqA7gT/sGU6UZDHEgmnk3CW/h+A5Kp6o2kwZzAdBgNVHQ4EFgQU4EzJ1L8F4FRv
JjawSUjmLT3LPxswHwYDVR0jBBgwFoAU4EzJ1L8F4FRvJjawSUjmLT3LPxswDwYD
VR0TAQH/BAUwAwEB/zAUBgNVHREEDTALgglsb2NhbGhvc3QwCgYIKoZIzj0EAwID
SAAwRQIhAKIoQtTtYY+WDCQl30dUiqyWyZIamHzwAp5KxGjH3h51AiACKx3MLMKm
DLDtOmgjg2CQRfpS777bTth6ZJvUa8AWRQ==
-----END CERTIFICATE-----
"""


class TemporaryFolder(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)


class EnvironmentTest(unittest.TestCase):
    def environment(self, environ=None, https=False):
        environ = {} if environ is None else environ
        server.apply_environment(environ, *server.service_environment(Path("/data"), "KEY", https))
        return environ

    def test_the_data_folder_holds_the_data_and_the_static_files(self):
        environ = self.environment()
        self.assertEqual(environ["DATA_DIR"], "/data")
        self.assertEqual(environ["STATIC_DIR"], "/data/static")
        self.assertEqual(environ["WEBUI_SECRET_KEY"], "KEY")
        self.assertEqual(environ["FROM_INIT_PY"], "true")

    def test_nothing_is_reached_but_ollama_on_the_machine(self):
        environ = self.environment()
        expected = {
            "OLLAMA_BASE_URL": "http://127.0.0.1:11434",
            "OFFLINE_MODE": "true",
            "ENABLE_VERSION_UPDATE_CHECK": "false",
            "ENABLE_OPENAI_API": "false",
            "ENABLE_COMMUNITY_SHARING": "false",
            "ENABLE_PIP_INSTALL_FRONTMATTER_REQUIREMENTS": "false",
            "USE_SLIM_DOCKER": "true",
            "RAG_EMBEDDING_ENGINE": "ollama",
            "ENABLE_SIGNUP": "false",
            "SCARF_NO_ANALYTICS": "true",
            "DO_NOT_TRACK": "true",
            "ANONYMIZED_TELEMETRY": "false",
            "ENV": "prod",
        }
        self.assertEqual({name: environ[name] for name in expected}, expected)
        # The bundle carries no tiktoken encodings to point it at.
        self.assertNotIn("TIKTOKEN_CACHE_DIR", environ)

    def test_the_services_environment_overrides_the_defaults_alone(self):
        environ = self.environment({"OLLAMA_BASE_URL": "http://10.0.0.2:11434", "DATA_DIR": "/elsewhere"})
        self.assertEqual(environ["OLLAMA_BASE_URL"], "http://10.0.0.2:11434")
        self.assertEqual(environ["DATA_DIR"], "/data")

    def test_cookies_are_secure_over_https_alone(self):
        self.assertEqual(self.environment(https=True)["WEBUI_AUTH_COOKIE_SECURE"], "true")
        self.assertEqual(self.environment(https=True)["WEBUI_SESSION_COOKIE_SECURE"], "true")
        self.assertNotIn("WEBUI_AUTH_COOKIE_SECURE", self.environment(https=False))


class SecretKeyTest(TemporaryFolder):
    def setUp(self):
        super().setUp()
        self.path = self.folder / server.SECRET_KEY_FILE

    def test_a_key_is_made_once_and_kept_from_others(self):
        key = server.secret_key(self.path)
        self.assertEqual(len(base64.b64decode(key, validate=True)), 32)
        self.assertEqual(stat.S_IMODE(self.path.stat().st_mode), 0o600)
        self.assertEqual(self.path.read_text(), key + "\n")
        self.assertEqual(server.secret_key(self.path), key)
        self.assertEqual(sorted(os.listdir(self.folder)), [server.SECRET_KEY_FILE])

    def test_an_empty_file_is_replaced_by_a_key(self):
        self.path.touch(0o600)
        key = server.secret_key(self.path)
        self.assertTrue(key)
        self.assertEqual(self.path.read_text(), key + "\n")

    def test_an_earlier_installations_key_is_taken(self):
        self.write("cNlqRGu0yfjM/kJT8QZr5w7xFUhVqAOd\n")
        self.assertEqual(server.secret_key(self.path), "cNlqRGu0yfjM/kJT8QZr5w7xFUhVqAOd")

    def test_a_key_others_may_read_is_refused(self):
        self.write("key\n", mode=0o644)
        with self.assertRaisesRegex(server.Refusal, "mode 0644"):
            server.secret_key(self.path)

    def test_a_file_that_is_not_a_key_is_refused(self):
        for text in ["two\nlines\n", "a space\n", "\x00\x01\n"]:
            self.write(text)
            with self.assertRaisesRegex(server.Refusal, "is not a key"):
                server.secret_key(self.path)

    def test_a_link_is_refused(self):
        target = self.folder / "elsewhere"
        target.write_text("key\n")
        target.chmod(0o600)
        self.path.symlink_to(target)
        with self.assertRaises(server.Refusal):
            server.secret_key(self.path)

    def write(self, text, mode=0o600):
        self.path.write_text(text)
        self.path.chmod(mode)


class SocketTest(unittest.TestCase):
    def listener(self):
        sock = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(sock.close)
        return sock

    def test_the_socket_spark_passes_is_taken_with_its_own_family(self):
        given = self.listener()
        descriptor = os.dup(given.fileno())
        environ = {"LISTEN_FDS": "1", "LISTEN_PID": "42", "LISTEN_FDNAMES": "page", "HOME": "/data"}
        sock = server.take_socket(environ, 42, descriptor=descriptor)
        self.addCleanup(sock.close)
        self.assertEqual(sock.fileno(), descriptor)
        self.assertEqual(
            (sock.family, sock.type, sock.proto), (socket.AF_INET, socket.SOCK_STREAM, socket.IPPROTO_TCP)
        )
        self.assertEqual(sock.getsockname(), given.getsockname())
        self.assertFalse(sock.get_inheritable())
        self.assertEqual(environ, {"HOME": "/data"})

    def test_more_than_one_socket_is_refused(self):
        with self.assertRaisesRegex(server.Refusal, "passed 2 sockets"):
            server.take_socket({"LISTEN_FDS": "2", "LISTEN_PID": "42"}, 42)

    def test_a_descriptor_that_is_not_a_socket_is_refused(self):
        reading, writing = os.pipe()
        self.addCleanup(os.close, writing)
        self.addCleanup(os.close, reading)
        with self.assertRaisesRegex(server.Refusal, "not a socket"):
            server.take_socket({"LISTEN_FDS": "1", "LISTEN_PID": "42"}, 42, descriptor=reading)

    def test_another_process_s_sockets_are_not_taken(self):
        environ = {"LISTEN_FDS": "1", "LISTEN_PID": "41"}
        sock = server.take_socket(environ, 42, port=0)
        self.addCleanup(sock.close)
        self.assertNotEqual(sock.getsockname()[1], 0)
        self.assertEqual(environ, {})


class CertificateTest(TemporaryFolder):
    def given(self, *names):
        for name in names:
            (self.folder / f".{name}.1").mkdir()
            (self.folder / name).symlink_to(f".{name}.1")
        return str(self.folder)

    def test_no_certificate_is_http(self):
        self.assertIsNone(server.choose_certificate(None, None))
        self.assertIsNone(server.choose_certificate(self.given(), None))
        self.assertIsNone(server.choose_certificate(str(self.folder / "missing"), None))

    def test_the_one_certificate_given_is_served(self):
        self.assertEqual(server.choose_certificate(self.given("my-name"), None), "my-name")

    def test_of_several_one_is_named(self):
        directory = self.given("this-machine", "other")
        with self.assertRaisesRegex(server.Refusal, "other, this-machine"):
            server.choose_certificate(directory, None)
        self.assertEqual(server.choose_certificate(directory, "other"), "other")

    def test_a_named_certificate_not_given_is_refused(self):
        with self.assertRaisesRegex(server.Refusal, "not given the certificate other"):
            server.choose_certificate(self.given("this-machine"), "other")
        with self.assertRaises(server.Refusal):
            server.choose_certificate(None, "other")

    def test_sighup_reads_a_new_pair_and_keeps_the_last_one_that_read(self):
        (self.folder / "key.pem").write_text(TEST_KEY)
        (self.folder / "fullchain.pem").write_text(TEST_CERTIFICATE)
        certificate = server.Certificate("this-machine", self.folder)
        first = certificate.current
        connection = types.SimpleNamespace(context=certificate.context)
        certificate.choose(connection, None, certificate.context)
        self.assertIs(connection.context, first)

        (self.folder / "key.pem").write_text("not a key\n")
        with self.assertLogs(server.log, "WARNING"):
            certificate.read_again()
        self.assertIs(certificate.current, first)

        (self.folder / "key.pem").write_text(TEST_KEY)
        with self.assertLogs(server.log, "INFO"):
            certificate.read_again()
        self.assertIsNot(certificate.current, first)
        certificate.choose(connection, "localhost", certificate.context)
        self.assertIs(connection.context, certificate.current)

    def test_a_pair_that_does_not_read_stops_the_start(self):
        directory = self.given("this-machine")
        with self.assertRaisesRegex(server.Refusal, "the certificate this-machine"):
            server.load_certificate(directory, None)


class Clock:
    def __init__(self):
        self.now = 100.0

    def __call__(self):
        return self.now


class GateTest(unittest.TestCase):
    def setUp(self):
        self.administrator = False
        self.asked = 0
        self.served = []
        self.clock = Clock()
        self.gate = server.AdministratorGate(self.app, self.has_administrator, self.clock)

    async def app(self, scope, receive, send):
        self.served.append(scope["type"])

    async def has_administrator(self):
        self.asked += 1
        if self.administrator is None:
            raise RuntimeError("no such table: user")
        return self.administrator

    def request(self, kind="http", method="GET", accept=b"*/*"):
        sent = []
        scope = {"type": kind, "method": method, "headers": [(b"accept", accept)]}

        async def receive():
            return {"type": "websocket.connect"}

        async def send(message):
            sent.append(message)

        asyncio.run(self.gate(scope, receive, send))
        return sent

    def test_without_an_administrator_every_request_is_a_503(self):
        start, body = self.request()
        self.assertEqual(start["status"], 503)
        self.assertIn((b"content-type", b"text/plain; charset=utf-8"), start["headers"])
        self.assertIn((b"cache-control", b"no-store"), start["headers"])
        self.assertIn(server.ADMIN_COMMAND.encode(), body["body"])
        self.assertEqual(self.served, [])

    def test_a_browser_is_given_a_page(self):
        start, body = self.request(accept=b"text/html,application/xhtml+xml")
        self.assertIn((b"content-type", b"text/html; charset=utf-8"), start["headers"])
        self.assertIn(b"<pre>elevate open-webui-server admin</pre>", body["body"])

    def test_a_head_request_has_no_body(self):
        start, body = self.request(method="HEAD")
        self.assertEqual(start["status"], 503)
        self.assertEqual(body["body"], b"")

    def test_a_websocket_is_closed(self):
        self.assertEqual(self.request(kind="websocket"), [{"type": "websocket.close", "code": 1013}])
        self.assertEqual(self.served, [])

    def test_open_webui_starts_without_an_administrator(self):
        self.request(kind="lifespan")
        self.assertEqual(self.served, ["lifespan"])
        self.assertEqual(self.asked, 0)

    def test_the_database_is_asked_once_a_second_at_most(self):
        self.request()
        self.clock.now += 0.5
        self.request()
        self.assertEqual(self.asked, 1)
        self.clock.now += 0.6
        self.request()
        self.assertEqual(self.asked, 2)

    def test_once_there_is_an_administrator_it_stays_open(self):
        self.request()
        self.administrator = True
        self.clock.now += 1
        self.assertEqual(self.request(), [])
        self.request(kind="websocket")
        self.assertEqual(self.served, ["http", "websocket"])
        self.assertEqual(self.asked, 2)

    def test_the_log_says_once_that_there_is_no_administrator(self):
        with self.assertLogs(server.log, "INFO") as logged:
            self.request()
            self.clock.now += 1
            self.request()
            self.administrator = True
            self.clock.now += 1
            self.request()
        self.assertEqual(len(logged.output), 2)
        self.assertIn(server.ADMIN_COMMAND, logged.output[0])
        self.assertIn("its page is open", logged.output[1])

    def test_a_database_that_does_not_answer_keeps_it_closed(self):
        self.administrator = None
        with self.assertLogs(server.log, "WARNING"):
            start, _ = self.request()
        self.assertEqual(start["status"], 503)


class ArgumentsTest(unittest.TestCase):
    def test_serve(self):
        args = server.parse_arguments(["serve"])
        self.assertIs(args.run, server.serve)
        self.assertIsNone(args.certificate)
        self.assertEqual(server.parse_arguments(["serve", "--certificate", "web"]).certificate, "web")

    def test_admin(self):
        args = server.parse_arguments(["admin"])
        self.assertIs(args.run, server.admin)
        self.assertEqual(
            (args.reset, args.name, args.email, args.data), (False, None, None, server.DATA_FOLDER)
        )
        args = server.parse_arguments(["admin", "--reset", "--email", "a@b.c", "--data", "/tmp/d"])
        self.assertEqual((args.reset, args.email, args.data), (True, "a@b.c", "/tmp/d"))

    def test_a_wrong_command_line_is_a_usage_error(self):
        for argv in [[], ["serve", "extra"], ["admin", "--password", "x"], ["start"]]:
            with self.subTest(argv=argv), self.assertRaises(SystemExit) as stop:
                with unittest.mock.patch("sys.stderr", io.StringIO()):
                    server.parse_arguments(argv)
            self.assertEqual(stop.exception.code, 2)

    def test_what_the_arguments_cannot_do_is_refused_first(self):
        def check(argv, terminal):
            server.check_arguments(server.parse_arguments(["admin", *argv]), terminal)

        with self.assertRaisesRegex(server.Refusal, "takes no --name"):
            check(["--reset", "--name", "A"], True)
        with self.assertRaisesRegex(server.Refusal, "--email"):
            check([], False)
        check([], True)
        check(["--email", "a@b.c"], False)
        check(["--reset"], False)

    def test_a_missing_data_folder_is_said_plainly(self):
        with unittest.mock.patch("sys.stderr", io.StringIO()) as stderr:
            status = server.main(["admin", "--data", "/nonexistent/open-webui"])
        self.assertEqual(status, 1)
        self.assertIn("is Open WebUI's bundle installed?", stderr.getvalue())


class Terminal(io.StringIO):
    def isatty(self):
        return True


def questions(answers="", terminal=False, hidden=()):
    stdin = Terminal(answers) if terminal else io.StringIO(answers)
    hidden = iter(hidden)
    return server.Questions(stdin, io.StringIO(), ask_hidden=lambda prompt: next(hidden))


class QuestionsTest(unittest.TestCase):
    def test_without_a_terminal_the_first_line_is_the_password(self):
        self.assertEqual(questions(" pass word \nnext\n").password(), " pass word ")
        self.assertEqual(questions("last").password(), "last")

    def test_without_a_terminal_no_line_is_refused(self):
        with self.assertRaisesRegex(server.Refusal, "no password was given"):
            questions("").password()

    def test_an_empty_password_is_a_warning(self):
        asked = questions("\n")
        self.assertEqual(asked.password(), "")
        self.assertIn("warning: the password is empty", asked.out.getvalue())

    def test_at_a_terminal_the_password_is_asked_twice(self):
        self.assertEqual(questions(terminal=True, hidden=["a", "a"]).password(), "a")
        with self.assertRaisesRegex(server.Refusal, "differ"):
            questions(terminal=True, hidden=["a", "b"]).password()

    def test_at_a_terminal_the_name_and_email_are_asked(self):
        args = server.parse_arguments(["admin"])
        asked = questions("\nAda@Example.COM\n", terminal=True)
        self.assertEqual(server.ask_identity(args, asked), ("Admin", "ada@example.com"))
        asked = questions("Ada\nada@example.com\n", terminal=True)
        self.assertEqual(server.ask_identity(args, asked), ("Ada", "ada@example.com"))

    def test_the_arguments_are_not_asked_again(self):
        args = server.parse_arguments(["admin", "--name", "Ada", "--email", "Ada@Example.com"])
        self.assertEqual(server.ask_identity(args, questions("", terminal=True)), ("Ada", "ada@example.com"))
        args = server.parse_arguments(["admin", "--email", "ada@example.com"])
        self.assertEqual(server.ask_identity(args, questions("")), ("Admin", "ada@example.com"))


class FakeOpenWebUI:
    """Open WebUI's models, as the admin command uses them."""

    def __init__(self, *users):
        self.users = list(users)
        self.passwords = {}
        self.closed = False

    async def administrator(self):
        return next((user for user in self.users if user.role == "admin"), None)

    async def first_administrator(self):
        return await self.administrator()

    async def user_by_email(self, email):
        return next((user for user in self.users if user.email == email), None)

    def email_is_valid(self, email):
        return "@" in email

    def check_password(self, password):
        if len(password.encode()) > 72:
            raise server.Refusal("too long")

    async def create_administrator(self, name, email, password):
        self.users.append(types.SimpleNamespace(name=name, email=email, role="admin"))
        self.passwords[email] = password

    async def set_password(self, user, password):
        self.passwords[user.email] = password

    async def close(self):
        self.closed = True


def user(email, role="user"):
    return types.SimpleNamespace(name=email.split("@")[0], email=email, role=role)


class AdminTest(unittest.TestCase):
    def run_admin(self, argv, webui, answers="password\n"):
        args = server.parse_arguments(["admin", *argv])
        asked = questions(answers)
        asyncio.run(server.administer(args, asked, webui))
        self.assertTrue(webui.closed)
        return asked.out.getvalue()

    def test_the_administrator_is_made(self):
        webui = FakeOpenWebUI(user("someone@example.com"))
        said = self.run_admin(["--name", "Ada", "--email", "Ada@Example.com"], webui)
        self.assertEqual(
            webui.users[-1], types.SimpleNamespace(name="Ada", email="ada@example.com", role="admin")
        )
        self.assertEqual(webui.passwords, {"ada@example.com": "password"})
        self.assertIn("Ada (ada@example.com) is Open WebUI's administrator", said)

    def test_a_second_administrator_is_refused(self):
        webui = FakeOpenWebUI(user("ada@example.com", "admin"))
        with self.assertRaisesRegex(server.Refusal, "has an administrator, ada@example.com; .* --reset"):
            self.run_admin(["--email", "bob@example.com"], webui)
        self.assertTrue(webui.closed)
        self.assertEqual(webui.passwords, {})

    def test_a_wrong_or_taken_email_is_refused(self):
        with self.assertRaisesRegex(server.Refusal, "not an email address"):
            self.run_admin(["--email", "ada"], FakeOpenWebUI())
        with self.assertRaisesRegex(server.Refusal, "already an account's"):
            self.run_admin(["--email", "bob@example.com"], FakeOpenWebUI(user("bob@example.com")))

    def test_the_hashs_limit_is_upstreams(self):
        with self.assertRaisesRegex(server.Refusal, "too long"):
            self.run_admin(["--email", "ada@example.com"], FakeOpenWebUI(), answers="x" * 73 + "\n")

    def test_reset_sets_the_administrators_password(self):
        webui = FakeOpenWebUI(user("ada@example.com", "admin"))
        said = self.run_admin(["--reset"], webui, answers="new\n")
        self.assertEqual(webui.passwords, {"ada@example.com": "new"})
        self.assertIn("sessions are signed out", said)

    def test_reset_of_an_email_that_is_no_administrators_is_refused(self):
        webui = FakeOpenWebUI(user("ada@example.com", "admin"), user("bob@example.com"))
        with self.assertRaisesRegex(server.Refusal, "bob@example.com is not the email of an administrator"):
            self.run_admin(["--reset", "--email", "Bob@example.com"], webui)
        self.run_admin(["--reset", "--email", "ADA@example.com"], webui)
        self.assertEqual(list(webui.passwords), ["ada@example.com"])

    def test_reset_without_an_administrator_is_refused(self):
        with self.assertRaisesRegex(server.Refusal, "no administrator yet"):
            self.run_admin(["--reset"], FakeOpenWebUI(user("bob@example.com")))


class GiveBackTest(TemporaryFolder):
    def setUp(self):
        super().setUp()
        (self.folder / "uploads").mkdir()
        (self.folder / "uploads" / "file").write_text("x")
        (self.folder / "webui.db").write_text("x")
        (self.folder / "link").symlink_to("webui.db")
        self.changed = []

    def chown(self, path, owner, group):
        self.changed.append((os.path.relpath(path, self.folder), owner, group))

    def test_what_this_process_made_goes_to_the_folders_owner(self):
        uid = os.geteuid()
        server.give_back(self.folder, 1234, 5678, uid, chown=self.chown)
        self.assertEqual(
            sorted(self.changed),
            [
                ("link", 1234, 5678),
                ("uploads", 1234, 5678),
                ("uploads/file", 1234, 5678),
                ("webui.db", 1234, 5678),
            ],
        )

    def test_the_owners_own_run_changes_nothing(self):
        server.give_back(self.folder, os.geteuid(), 0, os.geteuid(), chown=self.chown)
        self.assertEqual(self.changed, [])


if __name__ == "__main__":
    unittest.main()
