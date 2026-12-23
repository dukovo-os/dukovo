// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The containers that the shell's parts read (the badge, the Overview, the
// palette). Reading the machine's is an elevated command, so the parts share
// one answer for a while.

import { isUnlocked } from '../../unlock.js';
import { OWNERS } from './model.js';

/** How long one answer serves every part. */
const KEPT_MS = 30_000;

/**
 * `[{owner, containers}]` for each owner this session may read now. An owner
 * with no Podman has none. An owner that cannot be read has none either and
 * carries the error as `failed`; when none can be read, the error is thrown.
 */
export async function containersOf(cx) {
  const owners = [OWNERS.mine, ...(cx.session?.admin === true && isUnlocked() ? [OWNERS.machine] : [])];
  const read = await Promise.all(owners.map(async (owner) => {
    try {
      const list = await cx.cache(owner.base, KEPT_MS, () => cx.api.get(owner.base));
      return { owner, containers: Array.isArray(list) ? list : [] };
    } catch (error) {
      // No Podman, or none for this account, is nothing to count; the page says why.
      if (error?.id === 'CTR-101' || error?.id === 'CTR-102') return { owner, containers: [] };
      return { owner, containers: [], failed: error };
    }
  }));
  if (read.every((one) => one.failed)) throw read[0].failed;
  return read;
}
