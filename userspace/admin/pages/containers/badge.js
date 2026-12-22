// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The count beside "Containers" in the navigation: the containers that are in
// trouble, the person's own and, for an administrator who is unlocked, the
// machine's.

import { countsOf } from './model.js';
import { containersOf } from './read.js';

/** The badge, or null when no container is in trouble. */
export async function count(cx) {
  const trouble = countsOf((await containersOf(cx)).flatMap(({ containers }) => containers)).trouble;
  return trouble > 0 ? { count: trouble, label: 'in trouble', kind: 'bad' } : null;
}
