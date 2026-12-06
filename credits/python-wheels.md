<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

Section: In the repository
| [greenlet](https://github.com/python-greenlet/greenlet) 3.5.6 by Armin Rigo, Christian Tismer and contributors | `wheels/greenlet`: `ob wheels` builds it from its sdist into a wheel for Dukovo ([ADR 0915](docs/adr/0915-ob-builds-python-packages-for-dukovo-as-wheels-from-their-sources-and-checks-them.md)) | MIT AND PSF-2.0 |
| [pydantic-core](https://github.com/pydantic/pydantic) 2.50.5 and 2.46.4 by Samuel Colvin and the Pydantic team | `wheels/pydantic-core`: the validation of Pydantic, in Rust, built into wheels with maturin; 2.46.4 is the version Open WebUI's lock pins | MIT |
| [NumPy](https://numpy.org) 2.5.5 and 2.4.6 by the NumPy developers | `wheels/numpy`: arrays and linear algebra, built into wheels with meson-python; 2.4.6 is the version Open WebUI's lock pins | BSD-3-Clause AND 0BSD AND MIT AND Zlib AND CC0-1.0 |
| [typing_extensions](https://github.com/python/typing_extensions) 4.16.0 by the Python typing community | `wheels/typing-extensions`: what pydantic-core imports, as a wheel of Python alone | PSF-2.0 |
| aiohttp 3.14.5, multidict, frozenlist, propcache, yarl, aiosignal, aiohappyeyeballs, attrs | aiohttp and what it is built from | Apache-2.0 AND MIT |
| [grpcio](https://grpc.io) 1.85.1 by the gRPC authors | `wheels/grpcio`: the core of gRPC in C++, built from its sdist with the abseil, BoringSSL, c-ares, re2, upb, xxhash, utf8_range, address_sorting and zlib it bundles, and its roots.pem (Mozilla's roots, MPL-2.0) | Apache-2.0 AND BSD-3-Clause AND BSD-2-Clause AND MIT AND MPL-2.0 AND Zlib |
| argon2-cffi-bindings, brotli, brotlicffi, hiredis, httptools, pycares, regex, websockets, wrapt, xxhash, zstandard, pyyaml, sqlalchemy | `wheels/<name>`: each built from its sdist into a wheel for Dukovo | various, in each recipe |
| lxml, pillow, google-re2, psycopg2-binary, psycopg-c, psycopg | `wheels/<name>`: the packages that link libxml2 and libxslt, libjpeg-turbo, freetype and libwebp, re2 and abseil, and libpq; the wheels keep the license files of the ports they link in `licenses/` | BSD-3-Clause AND MIT, MIT-CMU, BSD-3-Clause, LGPL-3.0-or-later (psycopg2-binary, with its exception for OpenSSL), LGPL-3.0-only |
| libxml2 | `ports/libxml2`: a static library that wheels link | MIT |
| libxslt | `ports/libxslt`: a static library that wheels link | MIT |
| libjpeg-turbo | `ports/libjpeg-turbo`: a static library that wheels link | IJG AND BSD-3-Clause AND Zlib |
| freetype | `ports/freetype`: a static library that wheels link | FTL OR GPL-2.0-or-later |
| libwebp | `ports/libwebp`: a static library that wheels link | BSD-3-Clause |
| libyaml | `ports/libyaml`: a static library that wheels link | MIT |
| abseil-cpp | `ports/abseil-cpp`: a static library that wheels link | Apache-2.0 |
| re2 | `ports/re2`: a static library that wheels link | BSD-3-Clause |
| [orjson](https://github.com/ijl/orjson) 3.11.9 by ijl | `wheels/orjson`: a fast JSON library in Rust, built into a wheel with maturin | MPL-2.0 AND (Apache-2.0 OR MIT) |
| [cryptography](https://github.com/pyca/cryptography) 48.0.1 by the Python Cryptographic Authority | `wheels/cryptography`: cryptography in Rust over OpenSSL (the openssl port, linked statically), built into a wheel for the stable ABI with maturin | Apache-2.0 OR BSD-3-Clause |
| [bcrypt](https://github.com/pyca/bcrypt) 5.0.0 by the Python Cryptographic Authority | `wheels/bcrypt`: password hashing in Rust, built into a wheel for the stable ABI with maturin (a patch moves it from setuptools-rust) | Apache-2.0 |
| [jiter](https://github.com/pydantic/jiter) 0.19.0 by Samuel Colvin and the Pydantic team | `wheels/jiter`: a fast iterable JSON parser in Rust, built into a wheel with maturin | MIT |
| [rpds-py](https://github.com/crate-py/rpds) 2026.9.1 by Julian Berman | `wheels/rpds-py`: persistent data structures in Rust, built into a wheel with maturin | MIT |
| [tiktoken](https://github.com/openai/tiktoken) 0.13.0 by OpenAI | `wheels/tiktoken`: a BPE tokenizer with a core in Rust, built into a wheel with maturin (a patch moves it from setuptools-rust) | MIT |
| [pycrdt](https://github.com/y-crdt/pycrdt) 0.14.8 by David Brochart and contributors | `wheels/pycrdt`: bindings of the Yrs CRDT library in Rust, built into a wheel with maturin | MIT |
| [watchfiles](https://github.com/samuelcolvin/watchfiles) 1.3.0 by Samuel Colvin | `wheels/watchfiles`: file watching in Rust on the notify crate, built into a wheel for the stable ABI with maturin | MIT |
| [uuid-utils](https://github.com/aminalaee/uuid-utils) 0.19.0 by Amin Alaee | `wheels/uuid-utils`: fast UUIDs in Rust, built into a wheel for the stable ABI with maturin | BSD-3-Clause |
| [psutil](https://github.com/giampaolo/psutil) 7.2.2 by Giampaolo Rodola | `wheels/psutil`: processes and system state as Python objects, with a Radix backend over /processes that ours adds ([ADR 0918](docs/adr/0918-psutil-reads-radix-s-processes.md)) | BSD-3-Clause |
| [anyio](https://github.com/agronholm/anyio) 4.16.0 by Alex Gronholm | `wheels/anyio`: what pycrdt and watchfiles import, as a wheel of Python alone | MIT |
| [idna](https://github.com/kjd/idna) 3.20 by Kim Davies and contributors | `wheels/idna`: what anyio imports, as a wheel of Python alone | BSD-3-Clause |
