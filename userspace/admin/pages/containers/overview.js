// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Overview takes from the containers: each one that is in trouble,
// with how many of its owner's run and are stopped. The machine's are read
// only while the console is unlocked.

import { addressOf, countsOf, inTrouble, stateOf } from './model.js';
import { containersOf } from './read.js';

/** The things to look at, from `[{owner, containers}]`. */
export function needsOf(read) {
  return read.flatMap(({ owner, containers, failed }) => {
    if (failed) {
      return [{
        id: `containers-${owner.key}`, severity: 'warn', title: 'Containers could not be read', detail: `${owner.words}: ${failed.title}`, href: '/containers', icon: 'containers', at: null,
      }];
    }
    const { running, stopped, trouble } = countsOf(containers);
    const counts = `${owner.words}: ${running} running, ${stopped} stopped, ${trouble} in trouble.`;
    return containers.filter(inTrouble).map((container) => {
      const unhealthy = container.health === 'unhealthy' && stateOf(container).word === 'Running';
      return {
        id: `container-${owner.key}-${container.name}`,
        severity: unhealthy ? 'warn' : 'bad',
        title: unhealthy ? `The container ${container.name} is unhealthy` : `The container ${container.name} failed: ${stateOf(container).word.toLowerCase()}`,
        detail: counts,
        href: addressOf(owner, container.name),
        icon: 'containers',
        at: null,
      };
    });
  });
}

/** The things to look at, for the Overview. */
export async function needs(cx) {
  return needsOf(await containersOf(cx));
}
