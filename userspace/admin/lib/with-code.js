// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

import { h } from '../dom.js';

/** `words` of a program as an element's children: each command, which stands between backticks, in the code font. */
export const withCode = (words) => words.split(/`([^`]+)`/).map((part, at) => (at % 2 ? h('code', {}, part) : part));
