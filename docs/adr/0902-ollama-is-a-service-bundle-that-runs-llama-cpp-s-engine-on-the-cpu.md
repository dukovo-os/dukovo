<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0902. Ollama is a service bundle that runs llama.cpp's engine on the CPU

- Status: Accepted
- Date: 2026-11-30

## Context

Ollama is how most people run language models on their own machines:
one command pulls a model from its library and runs it, and its API is
what editors, chat front ends and scripts talk to. A server running
Dukovo is useful for this only with it.

Ollama 0.40 is a program in Go that answers the API on port 11434 and,
for each model it loads, starts an engine, llama.cpp's `llama-server`,
as a child process listening on a port of the loopback address, which it
talks HTTP to. It builds the engine with its own CMake
(`llama/server`), from the llama.cpp release it pins, patched for its
older models, with llama.cpp and ggml as shared libraries and ggml's
backends as plug-ins. Its GPU backends (CUDA, ROCm, Vulkan, Metal) and
MLX need drivers Dukovo does not have.

## Decision

- **Ollama 0.40.19 is a bundle of the catalog, `com.ollama.ollama`, with
  a service** (ADRs 0370 and 0385), built from Ollama's source and the
  llama.cpp release it pins (b12734) as a second source of the port.
- **The engine runs on the CPU, with every one of ggml's x86-64 levels**
  (`GGML_CPU_ALL_VARIANTS`, `GGML_BACKEND_DL`): fourteen plug-ins, from
  plain x86-64 to AVX-512 with its newest extensions, of which ggml
  loads the best the processor has. Its libraries link `libc++.so.1`,
  which the bundle carries (ADR 0900); ggml finds the plug-ins beside
  `llama-server` through the path the kernel gives a program
  (`AT_EXECFN`), as Radix has no `/proc/self/exe` (patch 0002). No GPU
  backend and no MLX.
- **The program is built with cgo** (ADR 0901), as its MLX glue is C;
  patches give it Radix's termios (0003), statvfs (0004), memory from
  `/processes/meminfo` (0005, tested on the build machine as it builds),
  and no request for GNU's C++ library (0006).
- **The service runs `ollama serve` as the account ollama**, answering
  on the machine itself, 127.0.0.1:11434, until the administrator sets
  another address in `ollama.conf`, a file of `OLLAMA_NAME=value` lines
  that `ollama-service` reads without a shell's expansion. The port is
  always 11434, the one the bundle asks to listen on; another stops the
  start with a line that says so. The models are in the service's data
  folder, `models/`. It is ready once it listens, and its health check
  is `ollama ps`.
- **Ollama reads a model into memory rather than mapping it**, which it
  already does when no GPU is used: Radix maps a file that may change
  as each process's own copy of its pages (ADRs 0563, 0658), so a map
  would save nothing.

## Consequences

- `ollama pull` and `ollama run` work on any x86-64 Dukovo runs on, at
  the speed of the processor's best vector instructions.
- The bundle is about 30 MiB packed. A model takes about its file's
  size in memory, more with a long context.
- The models are in the service's data folder, so backups carry them,
  and an update of the bundle copies the folder for going back
  (`bundled`(8)): a folder for a service's cache, which neither does,
  waits in docs/deferred.md.
- The engine cannot listen on a port the system picks for it, as a
  service may listen only on the ports its manifest names (ADR 0415):
  ADR 0903.
