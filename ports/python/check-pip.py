#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""check-pip.py TREE: runs what the pip patches change, in TREE, pip's
wheel unpacked and patched.

build.sh runs it before it packs the wheel, so that a pip whose patch
applied but does nothing, or does it for another system, fails the build.
It needs nothing the build machine's Python may lack (pip itself needs
zlib and ssl, as its console output and its network code import them),
so it imports the one module of the tags that has no such import and
runs the installer's class, the option parser's and the function that
finds an index's pages from their source.
"""

import __future__
import ast
import collections
import contextlib
import optparse
import os
import platform
import stat
import sys
import sysconfig
import tempfile
import types
import unittest
import unittest.mock
import zipfile

# The tree is packed after the checks: nothing of the checks may stay in it.
sys.dont_write_bytecode = True


def load_tags(tree):
    sys.path.insert(0, tree)
    try:
        from pip._vendor.packaging import tags
    finally:
        sys.path.remove(tree)
    return tags


def defined(node):
    # The names a statement of a module defines: a function's, a class's,
    # or those a plain assignment gives values.
    if isinstance(node, (ast.FunctionDef, ast.ClassDef)):
        return {node.name}
    if isinstance(node, ast.Assign):
        return {target.id for target in node.targets if isinstance(target, ast.Name)}
    return set()


def load_names(path, wanted, namespace):
    # Runs the definitions of the module that have the names wanted, and
    # only them, so that the module's imports are not needed.
    with open(path, encoding="utf-8") as file:
        module = ast.parse(file.read(), path)
    chosen = [node for node in module.body if defined(node) & set(wanted)]
    found = set().union(*map(defined, chosen)) & set(wanted)
    if found != set(wanted):
        sys.exit(f"check-pip: {path} has no {sorted(set(wanted) - found)}")
    code = compile(ast.Module(chosen, []), path, "exec",
                   flags=__future__.annotations.compiler_flag)
    exec(code, namespace)
    return namespace


class Tags(unittest.TestCase):
    tree = None

    def tags_of(self, system, release, machine="x86_64", generic="dukovo-1.0-x86_64"):
        uname = os.uname_result(("Dukovo", "host", release, "#1", machine))
        with unittest.mock.patch.object(platform, "system", lambda: system), \
             unittest.mock.patch.object(os, "uname", lambda: uname), \
             unittest.mock.patch.object(sysconfig, "get_platform", lambda: generic):
            return list(self.module.platform_tags())

    @classmethod
    def setUpClass(cls):
        cls.module = load_tags(cls.tree)

    def test_every_release_down_to_the_first_of_the_major(self):
        self.assertEqual(
            self.tags_of("Dukovo", "1.3.2"),
            ["dukovo_1_3_x86_64", "dukovo_1_2_x86_64", "dukovo_1_1_x86_64",
             "dukovo_1_0_x86_64"])
        self.assertEqual(self.tags_of("Dukovo", "1.0.0"), ["dukovo_1_0_x86_64"])

    def test_the_major_of_the_release_is_the_wheels(self):
        self.assertEqual(
            self.tags_of("Dukovo", "2.1"),
            ["dukovo_2_1_x86_64", "dukovo_2_0_x86_64", "dukovo_1_0_x86_64"])

    def test_the_machine_is_the_systems(self):
        self.assertEqual(self.tags_of("Dukovo", "1.1", machine="aarch64", generic="dukovo-1.0-aarch64"),
                         ["dukovo_1_1_aarch64", "dukovo_1_0_aarch64"])

    def test_a_release_that_is_not_numbers_gives_the_generic_tag(self):
        for release in ("", "dev", "x.1", "1", "1.x"):
            with self.subTest(release=release):
                self.assertEqual(self.tags_of("Dukovo", release), ["dukovo_1_0_x86_64"])

    def test_a_release_with_more_after_the_minor(self):
        self.assertEqual(self.tags_of("Dukovo", "1.2.3-rc1+build.4"),
                         ["dukovo_1_2_x86_64", "dukovo_1_1_x86_64", "dukovo_1_0_x86_64"])

    def test_other_systems_have_the_generic_tag_alone(self):
        self.assertEqual(self.tags_of("Plan9", "1.7"), ["dukovo_1_0_x86_64"])

    def test_no_tag_twice(self):
        tags = self.tags_of("Dukovo", "1.5")
        self.assertEqual(len(tags), len(set(tags)))


class SharedObjects(unittest.TestCase):
    tree = None

    @classmethod
    def setUpClass(cls):
        root = os.path.join(cls.tree, "pip", "_internal")
        namespace = {"os": os, "shutil": __import__("shutil"), "stat": stat,
                     "ZipFile": zipfile.ZipFile, "ZipInfo": zipfile.ZipInfo,
                     "sys": types.SimpleNamespace(platform="radix"),
                     "set_extracted_file_to_default_mode_plus_executable":
                         lambda path: os.chmod(path, 0o755)}
        load_names(os.path.join(root, "utils", "unpacking.py"),
                   ["zip_item_is_executable"], namespace)
        load_names(os.path.join(root, "operations", "install", "wheel.py"),
                   ["ZipBackedFile"], namespace)
        cls.namespace = namespace

    def install(self, platform_name):
        # Saves a wheel's files as the installer does, and gives their modes.
        files = {"pkg/mod.so": 0o100644, "pkg/tool.so": 0o100755,
                 "pkg/mod.py": 0o100644, "pkg/run.sh": 0o100755,
                 "pkg/libx.so.1": 0o100644, "pkg/so": 0o100644}
        self.namespace["sys"].platform = platform_name
        with tempfile.TemporaryDirectory() as folder:
            archive = os.path.join(folder, "pkg.whl")
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_STORED) as wheel:
                for name, mode in files.items():
                    info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
                    info.external_attr = mode << 16
                    wheel.writestr(info, b"data\n")
            modes = collections.OrderedDict()
            with zipfile.ZipFile(archive) as wheel:
                for name in files:
                    destination = os.path.join(folder, name.replace("/", "_"))
                    # A file that is there already, as an upgrade finds it,
                    # and one that cannot be written to.
                    with open(destination, "wb") as old:
                        old.write(b"old\n")
                    os.chmod(destination, 0o444)
                    self.namespace["ZipBackedFile"](name, destination, wheel).save()
                    modes[name] = stat.S_IMODE(os.stat(destination).st_mode)
                    with open(destination, "rb") as new:
                        self.assertEqual(new.read(), b"data\n", name)
        return modes

    def test_shared_objects_cannot_be_written_to_on_radix(self):
        modes = self.install("radix")
        self.assertEqual(modes["pkg/mod.so"], 0o444)
        self.assertEqual(modes["pkg/tool.so"], 0o555)

    def test_other_files_are_as_they_were(self):
        modes = self.install("radix")
        self.assertNotEqual(modes["pkg/mod.py"], 0o444)
        self.assertEqual(modes["pkg/run.sh"], 0o755)
        # Only a name that ends in .so is a shared object here.
        self.assertNotEqual(modes["pkg/libx.so.1"], 0o444)
        self.assertNotEqual(modes["pkg/so"], 0o444)

    def test_other_systems_are_as_they_were(self):
        modes = self.install("linux")
        self.assertNotEqual(modes["pkg/mod.so"], 0o444)
        self.assertEqual(modes["pkg/tool.so"], 0o755)


class DukovoIndex(unittest.TestCase):
    tree = None
    pypi = "https://pypi.org/simple"

    @classmethod
    def setUpClass(cls):
        class Configuration:
            def __init__(self, isolated):
                pass

            def load(self):
                pass

        def strtobool(value):
            value = value.lower()
            if value in ("y", "yes", "t", "true", "on", "1"):
                return 1
            if value in ("n", "no", "f", "false", "off", "0"):
                return 0
            raise ValueError(value)

        namespace = {"optparse": optparse, "suppress": contextlib.suppress, "os": os,
                     "sys": types.SimpleNamespace(platform="radix"),
                     "Configuration": Configuration, "ConfigurationError": Exception,
                     "UNKNOWN_ERROR": 2, "strtobool": strtobool,
                     "logger": types.SimpleNamespace(debug=lambda *args: None),
                     "CustomOptionParser": optparse.OptionParser}
        load_names(os.path.join(cls.tree, "pip", "_internal", "cli", "parser.py"),
                   ["DUKOVO_INDEX", "DUKOVO_PAGES", "ConfigOptionParser"], namespace)
        cls.namespace = namespace
        cls.pages = tempfile.TemporaryDirectory()

    @classmethod
    def tearDownClass(cls):
        cls.pages.cleanup()

    def parse(self, line, configured=(), platform_name="radix", index_options=True,
              written=True):
        # What pip's install takes from the configuration files and PIP_
        # variables, `configured` in their order, and the command line,
        # with the index bundled writes there when `written`.
        self.namespace["sys"].platform = platform_name
        pages = self.pages.name if written else os.path.join(self.pages.name, "none")
        self.namespace["DUKOVO_PAGES"] = pages

        class Parser(self.namespace["ConfigOptionParser"]):
            def _get_ordered_configuration_items(self):
                yield from configured

        parser = Parser(name="install", add_help_option=False)
        if index_options:
            parser.add_option("-i", "--index-url", "--pypi-url", dest="index_url",
                              default=self.pypi)
            parser.add_option("--extra-index-url", dest="extra_index_urls",
                              action="append", default=[])
            parser.add_option("--prefer-binary", dest="prefer_binary",
                              action="store_true", default=False)
            parser.add_option("--no-index", dest="no_index", action="store_true",
                              default=False)
            parser.add_option("-f", "--find-links", dest="find_links", action="append",
                              default=[])
        parser.add_option("--quiet", dest="quiet", action="store_true", default=False)
        values, _ = parser.parse_args(line.split())
        return values

    def index(self, *args, **kwargs):
        values = self.parse(*args, **kwargs)
        return values.index_url, values.extra_index_urls, values.prefer_binary

    def test_with_nothing_of_the_persons_own_dukovos_index_is_added(self):
        dukovo = self.namespace["DUKOVO_INDEX"]
        self.assertEqual(dukovo, "file:///system/state/catalogs/dukovo/python/simple/")
        pages = load_names(os.path.join(self.tree, "pip", "_internal", "cli", "parser.py"),
                           ["DUKOVO_PAGES"], {})["DUKOVO_PAGES"]
        self.assertEqual(pages + "/", dukovo.removeprefix("file://"))
        self.assertEqual(self.index(""), (self.pypi, [dukovo], True))
        self.assertEqual(self.index("--quiet"), (self.pypi, [dukovo], True))
        self.assertEqual(self.index("--prefer-binary"), (self.pypi, [dukovo], True))

    def test_an_index_on_the_command_line_leaves_pip_as_it_is(self):
        mirror = "https://mirror.example/simple"
        self.assertEqual(self.index(f"-i {mirror}"), (mirror, [], False))
        self.assertEqual(self.index(f"--pypi-url {mirror}"), (mirror, [], False))
        self.assertEqual(self.index(f"--index-url {self.pypi}"), (self.pypi, [], False))
        self.assertEqual(self.index(f"--extra-index-url {mirror}"),
                         (self.pypi, [mirror], False))
        self.assertEqual(self.index(f"-i {mirror} --prefer-binary"), (mirror, [], True))

    def test_an_index_bundled_has_not_written_leaves_pip_as_it_is(self):
        self.assertEqual(self.index("", written=False), (self.pypi, [], False))
        self.assertEqual(self.index("--prefer-binary", written=False), (self.pypi, [], True))

    def test_no_index_leaves_the_persons_own_links_as_they_are(self):
        line = "--no-index --find-links /home/alice/wheels"
        self.assertEqual(self.index(line), (self.pypi, [], False))
        self.assertEqual(self.index("", [("no-index", "yes")]), (self.pypi, [], False))
        dukovo = self.namespace["DUKOVO_INDEX"]
        self.assertEqual(self.index("-f /home/alice/wheels"), (self.pypi, [dukovo], True))

    def test_an_index_in_the_configuration_leaves_pip_as_it_is(self):
        mirror = "https://mirror.example/simple"
        self.assertEqual(self.index("", [("index-url", mirror)]), (mirror, [], False))
        self.assertEqual(self.index("", [("extra-index-url", mirror)]),
                         (self.pypi, [mirror], False))
        self.assertEqual(self.index("", [("index-url", mirror), ("prefer-binary", "yes")]),
                         (mirror, [], True))

    def test_a_prefer_binary_of_the_persons_own_is_kept(self):
        dukovo = self.namespace["DUKOVO_INDEX"]
        self.assertEqual(self.index("", [("prefer-binary", "no")]), (self.pypi, [dukovo], False))
        self.assertEqual(self.index("", [("prefer-binary", "yes")]), (self.pypi, [dukovo], True))

    def test_other_systems_and_commands_are_as_they_were(self):
        self.assertEqual(self.index("", platform_name="linux"), (self.pypi, [], False))
        values = self.parse("", index_options=False)
        self.assertFalse(hasattr(values, "index_url"))


class DukovoPages(unittest.TestCase):
    tree = None

    def test_a_project_dukovos_index_has_no_page_of_is_said_only_with_verbose(self):
        said = []
        logger = types.SimpleNamespace(
            debug=lambda *args: said.append(("debug", args[1])),
            warning=lambda *args: said.append(("warning", args[1])))
        namespace = {"os": os, "logger": logger, "is_url": lambda url: "://" in url,
                     "url_to_path": lambda url: url.removeprefix("file://")}
        load_names(os.path.join(self.tree, "pip", "_internal", "index", "sources.py"),
                   ["DUKOVO_INDEX", "build_source"], namespace)
        dukovo = namespace["DUKOVO_INDEX"]
        self.assertEqual(dukovo, "file:///system/state/catalogs/dukovo/python/simple/")
        with tempfile.TemporaryDirectory() as empty:
            for location in [dukovo + "numpy/", f"file://{empty}/simple/numpy/"]:
                found = namespace["build_source"](
                    location, candidates_from_page=None, page_validator=None,
                    expand_dir=False, cache_link_parsing=False, project_name="numpy")
                self.assertEqual(found, (location, None))
            self.assertEqual(said, [("debug", dukovo + "numpy/"),
                                    ("warning", f"file://{empty}/simple/numpy/")])


def main(argv):
    if len(argv) != 2:
        sys.exit(__doc__)
    tree = os.path.abspath(argv[1])
    Tags.tree = SharedObjects.tree = DukovoIndex.tree = DukovoPages.tree = tree
    suite = unittest.TestSuite()
    loader = unittest.defaultTestLoader
    suite.addTests(loader.loadTestsFromTestCase(Tags))
    suite.addTests(loader.loadTestsFromTestCase(SharedObjects))
    suite.addTests(loader.loadTestsFromTestCase(DukovoIndex))
    suite.addTests(loader.loadTestsFromTestCase(DukovoPages))
    result = unittest.TextTestRunner(stream=sys.stderr, verbosity=1).run(suite)
    sys.exit(0 if result.wasSuccessful() else 1)


if __name__ == "__main__":
    main(sys.argv)
