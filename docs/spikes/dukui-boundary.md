<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# DukUI spike: the boundary for Python and TypeScript

The boundary spike of DukUI's design (section 45.1, row S; sections 33.3
and 38.6) measured how fast a Python or TypeScript app crosses into the
engine: building a view's elements, delivering a command, passing a
list's keys, and a full collection during a scroll. Its numbers set those
languages' rows of section 33.3 and decide how much of `_dukui` and of the
Node addon is written in C. The spike's code was thrown away after it ran;
its sources and every row's raw numbers are kept with the design's
working files (`plan/dukui/spikes/boundary/`).

## How it was measured

- **Machine.** A Linux host: an Intel Xeon at 2.1 GHz with 4 virtual
  CPUs and 15 GB, Python 3.13.18 and 3.12.3 (each with its lock), Node
  22.23.5. Runs varied by 10 to 40 percent, so a margin under 1.3 times
  is within the noise. The reference laptop's numbers come with Phase 24,
  which builds the first of these projections.
- **The engine** was a stand-in in C: it decodes the element stream,
  checks its UTF-8 and copies its strings (about 18 ns an element on its
  own), keeps a sorted list of a million 64-bit keys in chunks, and
  decodes a command in deterministic CBOR (section 27.5).
- **The view** was 50 rows of 4 or 5 elements each, with 9 or 10
  attributes a row: titles of about 25 characters and bodies of about
  100, all ASCII. The model for the collection rows held a million notes
  as objects of the language's own (an id, a title, a body and a date).

## Results

Medians, with the budget each is held to. Python's rows are for 3.13;
3.12's are within 7 percent of them.

| Row and budget | Python | TypeScript |
| --- | --- | --- |
| An element through the stream, under 150 ns | In Python, one method an attribute: 513 ns. In Python, a row packed by one `struct.pack_into`: 312 ns. **One C call an element: 102 ns** (99th percentile 215 ns). Tuples, one C call a view: 123 ns | **Into an `ArrayBuffer` kept between views, strings by `TextEncoder.encodeInto`, crossed once a view: 63 ns** (99th percentile 143 ns). One N-API call an element: 73 ns. Keys as `BigInt`: 187 ns |
| A command to an empty `run`, under 1 µs, decoding included | Decoded in Python: 3.1 µs. **Decoded in C into Python values: 0.41 µs** | **Decoded in TypeScript: 0.74 µs** (99th percentile 0.96 µs). Decoded natively into JavaScript values: 0.75 µs, since making the values is most of the cost |
| A new list of a million keys, under 5 ms | **From an `array('Q')` or a `memoryview`: 1.0 ms**, without a copy. From a list of `int`: 4.1 ms (99th percentile 7.2 ms) | **From a `BigUint64Array`: 1.1 ms**, without a copy. Filling one from `number`s first costs 33 ms |
| One note inserted, crossing as the edit, under 20 µs | 1.15 µs | 1.18 µs |
| The same insert into a flat sorted array in the engine | 120 µs: every insert moves 4 MB | The same |
| Typing: one changed row built and crossed | 0.8 µs | 0.6 µs |
| A frame of the scroll (50 rows built and crossed) | 0.044 ms | 0.036 ms |
| A full collection during the scroll, a million notes held | `gc.collect()`: 162 ms, 9 frames late. **After `gc.freeze()` at the end of loading: 0.02 ms, no frame late** | A full collection: 272 ms, 16 frames late. A minor one: 1.6 ms. V8 also made full collections of about 260 ms by itself in 3 of 5 runs |

## What it settles

- **`_dukui` writes in C**: the element writer (a call an element, made
  with vectorcall and building no Python objects), the command decoder,
  which makes the Python values `run` receives, and the entry points of
  a list's keys, which take any object with the buffer protocol
  (`array('Q')`, `memoryview`) and an edit as an index and a key. Python
  keeps the rest: building rows, the app's own code, and a writer in
  Python kept only for tests of the C one. Those three parts were about
  320 lines of C in the spike.
- **The Node addon is native only where the data is**: the call that
  hands over a view's stream, and the entry points of a list's keys,
  which hold the keys in a `BigUint64Array` that the app keeps, never
  one made afresh from `number`s. The element writer and the command
  decoder are TypeScript: the writer reached 63 ns, and a native decoder
  saved nothing, since making the JavaScript values costs more than
  decoding. Keys are written into the stream as two 32-bit halves of a
  safe integer, never as `BigInt`.
- **The engine keeps a list's keys in chunks**, in every language, Rust
  included: an insert into a flat sorted array of a million keys moves
  4 MB and takes 120 µs, six times the budget, whatever language sent it.
- **Python freezes at the end of loading**, as section 33.3 says:
  without `gc.freeze()` a full collection with a million notes stops the
  UI thread for 150 ms.
- **TypeScript cannot hold a million objects of its own and the scroll
  row.** V8's full collections of a heap of a million notes take about
  270 ms, and V8 starts them itself. So the TypeScript projection keeps a
  large model's items where the collector does not walk them: in the
  engine's stored model, reached by handles, or in typed arrays. Phase
  24's design of the TypeScript projection settles which, and its first
  measurement holds the row.

## Section 33.3's rows for Python and TypeScript

| Measure | Python | TypeScript |
| --- | --- | --- |
| Crossing the boundary, per element of a view | Under 150 ns at the median and 300 ns at the 99th percentile, through `_dukui`'s C writer | Under 150 ns at the median and 250 ns at the 99th percentile, through `encodeInto` into a kept `ArrayBuffer` |
| Crossing the boundary, per command delivered to `run` | Under 1 µs, decoded by `_dukui`'s C decoder | Under 1 µs at the median and 1.5 µs at the 99th percentile, decoded in TypeScript |
| A list's keys | An edit under 20 µs; a new list of a million keys from a buffer under 5 ms, and from a list of `int` under 8 ms | An edit under 20 µs; a new list of a million keys from a kept `BigUint64Array` under 5 ms |
| A collection during a scroll | The scrolling row holds after `gc.freeze()`, which DukUI calls once the app's stored models are loaded | The scrolling row holds with the model's items outside V8's heap (Phase 24 decides where); a model of a million objects in the heap is reported, not budgeted |

The other rows of section 33.3 keep their wording. Typing stays within
1 ms of Rust's median in both: a changed row costs under 1 µs to build
and cross.
